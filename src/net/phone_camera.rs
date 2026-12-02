//! Cliente WebSocket + WebRTC para a modificacao "Câmera pelo Celular (QR)" (`mod_camera_celular`).
//! Conecta em `/phonecam/ws` como host (`hostId` 32-hex), gera link/QR (`https://golive.nemtudo.me/cam/<token>`),
//! valida codigo de 6 digitos e recebe audio Opus / video H.264 do celular direto para o canal `camera`/`mic`.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{mpsc, Mutex};
use tokio_tungstenite::{connect_async, tungstenite::Message};
use webrtc::data_channel::data_channel_message::DataChannelMessage;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice_transport::ice_candidate::RTCIceCandidateInit;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;
use webrtc::rtp_transceiver::rtp_codec::RTPCodecType;

use crate::app::CapturedScreenTick;
#[cfg(feature = "mod_efeitos_camera")]
fn fit_even_rgba_max(
    src: &[u8],
    sw: usize,
    sh: usize,
    max_side: usize,
    dst: &mut Vec<u8>,
) -> (usize, usize) {
    if sw.max(sh) <= max_side {
        let len = sw * sh * 4;
        if dst.len() != len {
            dst.resize(len, 255);
        }
        dst.copy_from_slice(&src[..len]);
        return (sw, sh);
    }
    let scale = max_side as f32 / sw.max(sh) as f32;
    let dw = (((sw as f32 * scale).round() as usize) & !1).max(16);
    let dh = (((sh as f32 * scale).round() as usize) & !1).max(16);
    let len = dw * dh * 4;
    if dst.len() != len {
        dst.resize(len, 255);
    }
    for y in 0..dh {
        let sy = (y * sh) / dh;
        for x in 0..dw {
            let sx = (x * sw) / dw;
            let si = (sy * sw + sx) * 4;
            let di = (y * dw + x) * 4;
            dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
        }
    }
    (dw, dh)
}

#[cfg(feature = "mod_efeitos_camera")]
use crate::media::codecs::H264VideoEncoder;
use crate::media::codecs::{H264RtpAssembler, H264VideoDecoder};
use crate::net::protocol::IceServerConfig;
use crate::net::qr_gen::{encode_qr, QrMatrix};
use crate::config::signaling_ws_url;
use crate::net::webrtc::{create_rc_peer_connection, AudioFanoutBus, VideoFanoutBus};

#[derive(Debug, Clone)]
pub struct PhoneSavedDevice {
    pub device_id: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct OnlinePhoneCam {
    pub conn: String,
    pub name: String,
    pub device_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PendingPhoneClaim {
    pub conn: String,
    pub name: String,
    pub mode: String,
    pub attempts_left: Option<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct PhoneTelemetryState {
    pub facing: String,
    pub torch: bool,
    pub torch_supported: bool,
    pub camera_on: bool,
    pub mic_on: bool,
    pub sending_camera: bool,
    pub sending_mic: bool,
    pub mic_muted: bool,
    pub battery: Option<u8>,
}

enum WsOutCmd {
    Json(Value),
    Ctrl(Value),
    DisconnectStream,
    Shutdown,
}

enum PhoneEv {
    Connected,
    Disconnected(String),
    Replaced,
    LinkToken { token: String, mode: String },
    Devices(Vec<PhoneSavedDevice>),
    Claim(PendingPhoneClaim),
    ClaimGone(String),
    CodeWrong(u8),
    Paired { conn: String, name: String, device_id: Option<String> },
    CamOnline(OnlinePhoneCam),
    CamOffline(String),
    StreamActive { conn: String, active: bool },
    PhoneState(PhoneTelemetryState),
    Notice(String),
    Error(String),
}

pub fn ensure_valid_host_id(cur: &mut String) -> String {
    let valid = cur.len() == 32 && cur.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !valid {
        let mut out = String::with_capacity(32);
        let t1 = crate::net::signaling::now_epoch_ms();
        let pid = std::process::id() as u64;
        let ptr = (cur as *const String as usize) as u64;
        let mut s = t1 ^ (pid.wrapping_mul(0x9E37_79B9_7F4A_7C15)) ^ ptr;
        for _ in 0..4 {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            out.push_str(&format!("{:08x}", (s & 0xFFFF_FFFF) as u32));
        }
        *cur = out;
    }
    cur.clone()
}

pub struct PhoneCamModState {
    pub open: bool,
    pub ws_connected: bool,
    pub replaced: bool,
    pub host_id: String,
    pub link_mode: String, // "once" | "save"
    pub qr_url: Option<String>,
    pub qr_matrix: Option<QrMatrix>,
    pub saved_devices: Vec<PhoneSavedDevice>,
    pub online_cams: Vec<OnlinePhoneCam>,
    pub pending_claim: Option<PendingPhoneClaim>,
    pub claim_code_input: String,
    pub active_conn: Option<String>,
    pub stream_active: bool,
    pub want_camera: bool,
    pub want_mic: bool,
    want_camera_flag: Arc<AtomicBool>,
    want_mic_flag: Arc<AtomicBool>,
    pub telemetry: PhoneTelemetryState,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,
    cmd_tx: Option<mpsc::UnboundedSender<WsOutCmd>>,
    ev_tx: mpsc::UnboundedSender<PhoneEv>,
    ev_rx: mpsc::UnboundedReceiver<PhoneEv>,
    stop_flag: Option<Arc<AtomicBool>>,
}

impl PhoneCamModState {
    pub fn new() -> Self {
        let (ev_tx, ev_rx) = mpsc::unbounded_channel();
        Self {
            open: false,
            ws_connected: false,
            replaced: false,
            host_id: String::new(),
            link_mode: "save".to_string(),
            qr_url: None,
            qr_matrix: None,
            saved_devices: Vec::new(),
            online_cams: Vec::new(),
            pending_claim: None,
            claim_code_input: String::new(),
            active_conn: None,
            stream_active: false,
            want_camera: true,
            want_mic: false,
            want_camera_flag: Arc::new(AtomicBool::new(true)),
            want_mic_flag: Arc::new(AtomicBool::new(false)),
            telemetry: PhoneTelemetryState::default(),
            status_msg: None,
            error_msg: None,
            cmd_tx: None,
            ev_tx,
            ev_rx,
            stop_flag: None,
        }
    }

    pub fn is_streaming_camera(&self) -> bool {
        self.stream_active && self.want_camera
    }

    pub fn is_streaming_mic(&self) -> bool {
        self.stream_active && self.want_mic
    }

    pub fn disconnect(&mut self) {
        if let Some(tx) = self.cmd_tx.take() {
            let _ = tx.send(WsOutCmd::Shutdown);
        }
        if let Some(flag) = self.stop_flag.take() {
            flag.store(true, Ordering::Release);
        }
        self.ws_connected = false;
        self.stream_active = false;
        self.active_conn = None;
        self.pending_claim = None;
        self.online_cams.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ensure_connected(
        &mut self,
        host_id: String,
        ice_servers: Vec<IceServerConfig>,
        video_bus: VideoFanoutBus,
        audio_bus: AudioFanoutBus,
        preview_mb: Arc<std::sync::Mutex<std::collections::HashMap<String, CapturedScreenTick>>>,
        camera_active_flag: Arc<AtomicBool>,
        mic_active_flag: Arc<AtomicBool>,
        #[cfg(feature = "mod_efeitos_camera")]
        camera_effects: Option<
            Arc<std::sync::Mutex<crate::media::camera_effects::CameraEffectsProcessor>>,
        >,
        rt: &Arc<tokio::runtime::Runtime>,
        ctx: egui::Context,
    ) {
        self.host_id = host_id.clone();
        if self.cmd_tx.is_some() {
            return;
        }
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<WsOutCmd>();
        self.cmd_tx = Some(cmd_tx);
        let stop = Arc::new(AtomicBool::new(false));
        self.stop_flag = Some(stop.clone());
        let ev_tx = self.ev_tx.clone();
        let ws_base = signaling_ws_url();
        let ws_url = phone_camera_socket_url(&ws_base);
        let init_mode = self.link_mode.clone();
        let want_cam_flag = self.want_camera_flag.clone();
        let want_mic_flag = self.want_mic_flag.clone();

        rt.spawn(async move {
            let mut req = match tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(ws_url.as_str()) {
                Ok(req) => req,
                Err(e) => {
                    let _ = ev_tx.send(PhoneEv::Error(format!("URL invalida ({ws_url}): {e}")));
                    let _ = ev_tx.send(PhoneEv::Disconnected("URL invalida para /phonecam/ws.".into()));
                    ctx.request_repaint();
                    return;
                }
            };
            if let Ok(ua) = tokio_tungstenite::tungstenite::http::HeaderValue::from_str(
                &crate::config::desktop_user_agent(),
            ) {
                req.headers_mut().insert(
                    tokio_tungstenite::tungstenite::http::header::USER_AGENT,
                    ua,
                );
            }
            let (ws_stream, _) = match connect_async(req).await {
                Ok(pair) => pair,
                Err(e) => {
                    let _ = ev_tx.send(PhoneEv::Error(format!("Falha ao conectar em {ws_url}: {e}")));
                    let _ = ev_tx.send(PhoneEv::Disconnected("Nao foi possivel conectar ao servidor de camera do celular.".into()));
                    ctx.request_repaint();
                    return;
                }
            };
            let _ = ev_tx.send(PhoneEv::Connected);
            ctx.request_repaint();

            let (mut ws_write, mut ws_read) = ws_stream.split();
            let _ = ws_write
                .send(Message::Text(json!({ "t": "host", "hostId": host_id }).to_string()))
                .await;
            let _ = ws_write
                .send(Message::Text(json!({ "t": "link", "mode": init_mode }).to_string()))
                .await;

            struct PhoneRtcSession {
                conn: String,
                pc: Arc<webrtc::peer_connection::RTCPeerConnection>,
                pending_ice: VecDeque<RTCIceCandidateInit>,
                has_remote: bool,
                ctrl_dc: Arc<Mutex<Option<Arc<RTCDataChannel>>>>,
            }

            let (sig_out_tx, mut sig_out_rx) = mpsc::unbounded_channel::<Value>();
            let mut rtc: Option<PhoneRtcSession> = None;
            let mut ping_iv = tokio::time::interval(Duration::from_secs(20));

            loop {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                tokio::select! {
                    _ = ping_iv.tick() => {
                        let _ = ws_write.send(Message::Ping(Vec::new())).await;
                    }
                    Some(msg_val) = sig_out_rx.recv() => {
                        let _ = ws_write.send(Message::Text(msg_val.to_string())).await;
                    }
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            WsOutCmd::Json(v) => {
                                let _ = ws_write.send(Message::Text(v.to_string())).await;
                            }
                            WsOutCmd::Ctrl(v) => {
                                if let Some(ref sess) = rtc {
                                    if let Some(ref dc) = *sess.ctrl_dc.lock().await {
                                        let _ = dc.send_text(v.to_string()).await;
                                    }
                                }
                            }
                            WsOutCmd::DisconnectStream => {
                                if let Some(sess) = rtc.take() {
                                    let _ = ws_write.send(Message::Text(json!({ "t": "stop", "conn": sess.conn }).to_string())).await;
                                    let _ = sess.pc.close().await;
                                }
                                let _ = ev_tx.send(PhoneEv::StreamActive { conn: String::new(), active: false });
                                ctx.request_repaint();
                            }
                            WsOutCmd::Shutdown => {
                                if let Some(sess) = rtc.take() {
                                    let _ = ws_write.send(Message::Text(json!({ "t": "stop", "conn": sess.conn }).to_string())).await;
                                    let _ = sess.pc.close().await;
                                }
                                break;
                            }
                        }
                    }
                    incoming = ws_read.next() => {
                        match incoming {
                            Some(Ok(Message::Text(txt))) => {
                                let Ok(v) = serde_json::from_str::<Value>(&txt) else { continue };
                                let t = v.get("t").and_then(Value::as_str).unwrap_or_default();
                                match t {
                                    "host-ok" => {
                                        let devs = parse_saved_devices(&v);
                                        let _ = ev_tx.send(PhoneEv::Devices(devs));
                                    }
                                    "devices" => {
                                        let devs = parse_saved_devices(&v);
                                        let _ = ev_tx.send(PhoneEv::Devices(devs));
                                    }
                                    "link" => {
                                        if let Some(tok) = v.get("token").and_then(Value::as_str) {
                                            let mode = v.get("mode").and_then(Value::as_str).unwrap_or("once").to_string();
                                            let _ = ev_tx.send(PhoneEv::LinkToken { token: tok.to_string(), mode });
                                        }
                                    }
                                    "replaced" => {
                                        let _ = ev_tx.send(PhoneEv::Replaced);
                                    }
                                    "claim" => {
                                        if let Some(conn) = v.get("conn").and_then(Value::as_str) {
                                            let name = v.get("name").and_then(Value::as_str).unwrap_or("Celular").to_string();
                                            let mode = v.get("mode").and_then(Value::as_str).unwrap_or("once").to_string();
                                            let _ = ev_tx.send(PhoneEv::Claim(PendingPhoneClaim {
                                                conn: conn.to_string(),
                                                name,
                                                mode,
                                                attempts_left: None,
                                            }));
                                        }
                                    }
                                    "claim-gone" => {
                                        if let Some(conn) = v.get("conn").and_then(Value::as_str) {
                                            let _ = ev_tx.send(PhoneEv::ClaimGone(conn.to_string()));
                                        }
                                    }
                                    "code-wrong" => {
                                        let left = v.get("left").and_then(Value::as_u64).unwrap_or(0) as u8;
                                        let _ = ev_tx.send(PhoneEv::CodeWrong(left));
                                    }
                                    "paired" => {
                                        if let Some(conn) = v.get("conn").and_then(Value::as_str) {
                                            let name = v.get("name").and_then(Value::as_str).unwrap_or("Celular").to_string();
                                            let dev_id = v.get("device").and_then(|d| d.get("deviceId")).and_then(Value::as_str).map(str::to_string);
                                            let _ = ev_tx.send(PhoneEv::Paired { conn: conn.to_string(), name, device_id: dev_id });
                                        }
                                    }
                                    "cam" | "cam-online" => {
                                        if let Some(conn) = v.get("conn").and_then(Value::as_str) {
                                            let online = v.get("online").and_then(Value::as_bool).unwrap_or(true);
                                            if online {
                                                let name = v.get("name").and_then(Value::as_str).unwrap_or("Celular").to_string();
                                                let dev_id = v.get("deviceId").and_then(Value::as_str).map(str::to_string);
                                                let _ = ev_tx.send(PhoneEv::CamOnline(OnlinePhoneCam {
                                                    conn: conn.to_string(),
                                                    name,
                                                    device_id: dev_id,
                                                }));
                                            } else {
                                                let _ = ev_tx.send(PhoneEv::CamOffline(conn.to_string()));
                                            }
                                        }
                                    }
                                    "cam-offline" | "cam-gone" => {
                                        if let Some(conn) = v.get("conn").and_then(Value::as_str) {
                                            if rtc.as_ref().is_some_and(|s| s.conn == conn) {
                                                if let Some(sess) = rtc.take() {
                                                    let _ = sess.pc.close().await;
                                                }
                                                let _ = ev_tx.send(PhoneEv::StreamActive { conn: conn.to_string(), active: false });
                                            }
                                            let _ = ev_tx.send(PhoneEv::CamOffline(conn.to_string()));
                                        }
                                    }
                                    "declined" | "stopped" => {
                                        let conn_str = v.get("conn").and_then(Value::as_str).unwrap_or("").to_string();
                                        if let Some(sess) = rtc.take() {
                                            let _ = sess.pc.close().await;
                                        }
                                        let _ = ev_tx.send(PhoneEv::StreamActive { conn: conn_str, active: false });
                                        let _ = ev_tx.send(PhoneEv::Notice(if t == "declined" {
                                            "O celular recusou o pedido de camera.".into()
                                        } else {
                                            "Celular encerrou a transmissao.".into()
                                        }));
                                    }
                                    "state" => {
                                        if let Some(st) = v.get("state") {
                                            let _ = ev_tx.send(PhoneEv::PhoneState(parse_telemetry(st)));
                                        }
                                    }
                                    "signal" => {
                                        let conn_id = v.get("conn").and_then(Value::as_str).unwrap_or("").to_string();
                                        let Some(data) = v.get("data") else { continue };
                                        let sig_type = data.get("type").or_else(|| data.get("kind")).and_then(Value::as_str);
                                        if sig_type == Some("offer") {
                                            if let Some(old) = rtc.take() {
                                                let _ = old.pc.close().await;
                                            }
                                            if let Some(sdp) = data.get("sdp").and_then(Value::as_str) {
                                                if let Some(pc) = create_rc_peer_connection(&ice_servers).await {
                                                    let ctrl_dc: Arc<Mutex<Option<Arc<RTCDataChannel>>>> = Arc::new(Mutex::new(None));
                                                    let ctrl_dc_cb = ctrl_dc.clone();
                                                    let ev_dc = ev_tx.clone();
                                                    let ctx_dc = ctx.clone();
                                                    let wc_dc = want_cam_flag.clone();
                                                    let wm_dc = want_mic_flag.clone();
                                                    pc.on_data_channel(Box::new(move |dc: Arc<RTCDataChannel>| {
                                                        let slot = ctrl_dc_cb.clone();
                                                        let ev_i = ev_dc.clone();
                                                        let ctx_i = ctx_dc.clone();
                                                        let wc_i = wc_dc.clone();
                                                        let wm_i = wm_dc.clone();
                                                        Box::pin(async move {
                                                            if dc.label() == "control" {
                                                                *slot.lock().await = Some(dc.clone());
                                                                let dc_open = dc.clone();
                                                                dc.on_open(Box::new(move || {
                                                                    let dc_send = dc_open.clone();
                                                                    let use_cam = wc_i.load(Ordering::Relaxed);
                                                                    let use_mic = wm_i.load(Ordering::Relaxed);
                                                                    Box::pin(async move {
                                                                        let msg = json!({
                                                                            "t": "use",
                                                                            "camera": use_cam,
                                                                            "mic": use_mic
                                                                        });
                                                                        let _ = dc_send.send_text(msg.to_string()).await;
                                                                    })
                                                                }));
                                                                dc.on_message(Box::new(move |m: DataChannelMessage| {
                                                                    let ev_m = ev_i.clone();
                                                                    let ctx_m = ctx_i.clone();
                                                                    Box::pin(async move {
                                                                        if let Ok(val) = serde_json::from_slice::<Value>(&m.data) {
                                                                            if val.get("t").and_then(Value::as_str) == Some("state") {
                                                                                let _ = ev_m.send(PhoneEv::PhoneState(parse_telemetry(&val)));
                                                                                ctx_m.request_repaint();
                                                                            }
                                                                        }
                                                                    })
                                                                }));
                                                            }
                                                        })
                                                    }));

                                                    let sig_ice = sig_out_tx.clone();
                                                    let conn_ice = conn_id.clone();
                                                    pc.on_ice_candidate(Box::new(move |cand| {
                                                        let stx = sig_ice.clone();
                                                        let cid = conn_ice.clone();
                                                        Box::pin(async move {
                                                            if let Some(c) = cand {
                                                                if let Ok(init) = c.to_json() {
                                                                    if let Ok(cv) = serde_json::to_value(init) {
                                                                        let _ = stx.send(json!({
                                                                            "t": "signal",
                                                                            "conn": cid,
                                                                            "data": { "candidate": cv }
                                                                        }));
                                                                    }
                                                                }
                                                            }
                                                        })
                                                    }));

                                                    let ev_st = ev_tx.clone();
                                                    let ctx_st = ctx.clone();
                                                    let conn_st = conn_id.clone();
                                                    pc.on_peer_connection_state_change(Box::new(move |s| {
                                                        if matches!(s, RTCPeerConnectionState::Connected) {
                                                            let _ = ev_st.send(PhoneEv::StreamActive { conn: conn_st.clone(), active: true });
                                                            ctx_st.request_repaint();
                                                        } else if matches!(s, RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed) {
                                                            let _ = ev_st.send(PhoneEv::StreamActive { conn: conn_st.clone(), active: false });
                                                            ctx_st.request_repaint();
                                                        }
                                                        Box::pin(async {})
                                                    }));

                                                    let vbus = video_bus.clone();
                                                    let abus = audio_bus.clone();
                                                    let pmb = preview_mb.clone();
                                                    let cam_on = camera_active_flag.clone();
                                                    let mic_on = mic_active_flag.clone();
                                                    let ctx_tr = ctx.clone();
                                                    #[cfg(feature = "mod_efeitos_camera")]
                                                    let fx_tr = camera_effects.clone();
                                                    pc.on_track(Box::new(move |track, _, _| {
                                                        let vbus_t = vbus.clone();
                                                        let abus_t = abus.clone();
                                                        let pmb_t = pmb.clone();
                                                        let cam_flag = cam_on.clone();
                                                        let mic_flag = mic_on.clone();
                                                        let ctx_t = ctx_tr.clone();
                                                        #[cfg(feature = "mod_efeitos_camera")]
                                                        let fx_t = fx_tr.clone();
                                                        Box::pin(async move {
                                                            match track.kind() {
                                                                RTPCodecType::Video => {
                                                                    let mut assembler = H264RtpAssembler::new();
                                                                    let mut dec = H264VideoDecoder::new().ok();
                                                                    let mut rgba_buf = Vec::new();
                                                                    #[cfg(feature = "mod_efeitos_camera")]
                                                                    let mut fx_rgba_buf = Vec::new();
                                                                    #[cfg(feature = "mod_efeitos_camera")]
                                                                    let mut bgra_buf = Vec::new();
                                                                    #[cfg(feature = "mod_efeitos_camera")]
                                                                    let mut fx_enc: Option<H264VideoEncoder> = None;
                                                                    #[cfg(feature = "mod_efeitos_camera")]
                                                                    let mut prev_fx_active = false;
                                                                    #[cfg(feature = "mod_efeitos_camera")]
                                                                    let mut fx_frame_idx: u64 = 0;
                                                                    #[cfg(feature = "mod_efeitos_camera")]
                                                                    let mut last_fx_dims: (usize, usize) = (0, 0);
                                                                    let start = Instant::now();
                                                                    let mut last_prev = Instant::now() - Duration::from_secs(1);
                                                                    let mut last_fx_frame = Instant::now() - Duration::from_secs(1);
                                                                    while let Ok((pkt, _)) = track.read_rtp().await {
                                                                        if !cam_flag.load(Ordering::Relaxed) {
                                                                            continue;
                                                                        }
                                                                        let (maybe_au, _) = assembler.push_packet(&pkt);
                                                                        if let Some(au) = maybe_au {
                                                                            let is_kf = contains_idr(&au);
                                                                            #[cfg(feature = "mod_efeitos_camera")]
                                                                            let fx_active = fx_t
                                                                                .as_ref()
                                                                                .and_then(|m| m.lock().ok().map(|g| g.is_effect_active()))
                                                                                .unwrap_or(false);
                                                                            #[cfg(not(feature = "mod_efeitos_camera"))]
                                                                            let fx_active = false;

                                                                            if fx_active {
                                                                                #[cfg(feature = "mod_efeitos_camera")]
                                                                                {
                                                                                    if let (Some(ref mut d), Some(ref fx_arc)) = (&mut dec, &fx_t) {
                                                                                        if let Ok(Some((pw, ph))) = d.decode_annex_b(&au, &mut rgba_buf) {
                                                                                            // Limita a 24 fps e <= 640px quando efeito ativo para zero travamento RTP
                                                                                            if last_fx_frame.elapsed() >= Duration::from_millis(38) {
                                                                                                last_fx_frame = Instant::now();
                                                                                                let (fw, fh) = fit_even_rgba_max(&rgba_buf, pw, ph, 640, &mut fx_rgba_buf);
                                                                                                if let Ok(mut fx) = fx_arc.lock() {
                                                                                                    fx.process_rgba_in_place(&mut fx_rgba_buf, fw, fh);
                                                                                                }
                                                                                                let px_len = fw * fh * 4;
                                                                                                if bgra_buf.len() != px_len {
                                                                                                    bgra_buf.resize(px_len, 255);
                                                                                                }
                                                                                                for (s, dst) in fx_rgba_buf.chunks_exact(4).zip(bgra_buf.chunks_exact_mut(4)) {
                                                                                                    dst[0] = s[2];
                                                                                                    dst[1] = s[1];
                                                                                                    dst[2] = s[0];
                                                                                                    dst[3] = 255;
                                                                                                }
                                                                                                if last_fx_dims != (fw, fh) {
                                                                                                    fx_enc = None;
                                                                                                    last_fx_dims = (fw, fh);
                                                                                                    fx_frame_idx = 0;
                                                                                                }
                                                                                                let force_kf = !prev_fx_active || fx_frame_idx % 48 == 0;
                                                                                                fx_frame_idx = fx_frame_idx.wrapping_add(1);
                                                                                                let enc = fx_enc.get_or_insert_with(|| H264VideoEncoder::new(false));
                                                                                                if let Some((out_au, out_kf)) = enc.encode_bgra_with_keyframe(
                                                                                                    &bgra_buf,
                                                                                                    fw,
                                                                                                    fh,
                                                                                                    900_000,
                                                                                                    24,
                                                                                                    force_kf,
                                                                                                ) {
                                                                                                    vbus_t.send_encoded_video("camera", out_au, out_kf, start.elapsed());
                                                                                                }
                                                                                                if last_prev.elapsed() >= Duration::from_millis(45) {
                                                                                                    if let Ok(mut g) = pmb_t.lock() {
                                                                                                        g.insert(
                                                                                                            "camera".to_string(),
                                                                                                            CapturedScreenTick {
                                                                                                                slot: "camera".to_string(),
                                                                                                                width: fw,
                                                                                                                height: fh,
                                                                                                                rgba: fx_rgba_buf.clone(),
                                                                                                            },
                                                                                                        );
                                                                                                    }
                                                                                                    ctx_t.request_repaint();
                                                                                                    last_prev = Instant::now();
                                                                                                }
                                                                                            }
                                                                                        }
                                                                                    }
                                                                                    prev_fx_active = true;
                                                                                }
                                                                            } else {
                                                                                #[cfg(feature = "mod_efeitos_camera")]
                                                                                {
                                                                                    if prev_fx_active {
                                                                                        fx_enc = None;
                                                                                        fx_frame_idx = 0;
                                                                                        prev_fx_active = false;
                                                                                    }
                                                                                }
                                                                                vbus_t.send_encoded_video("camera", au.clone(), is_kf, start.elapsed());
                                                                                if last_prev.elapsed() >= Duration::from_millis(45) {
                                                                                    if let Some(ref mut d) = dec {
                                                                                        if let Ok(Some((pw, ph))) = d.decode_annex_b(&au, &mut rgba_buf) {
                                                                                            if let Ok(mut g) = pmb_t.lock() {
                                                                                                g.insert(
                                                                                                    "camera".to_string(),
                                                                                                    CapturedScreenTick {
                                                                                                        slot: "camera".to_string(),
                                                                                                        width: pw,
                                                                                                        height: ph,
                                                                                                        rgba: rgba_buf.clone(),
                                                                                                    },
                                                                                                );
                                                                                            }
                                                                                            ctx_t.request_repaint();
                                                                                            last_prev = Instant::now();
                                                                                        }
                                                                                    }
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                                RTPCodecType::Audio => {
                                                                    let mut seq: u64 = 0;
                                                                    while let Ok((pkt, _)) = track.read_rtp().await {
                                                                        if mic_flag.load(Ordering::Relaxed) && !pkt.payload.is_empty() {
                                                                            abus_t.send_encoded_audio(
                                                                                "mic",
                                                                                Bytes::copy_from_slice(&pkt.payload),
                                                                                seq,
                                                                                seq == 0,
                                                                            );
                                                                            seq = seq.wrapping_add(1);
                                                                        }
                                                                    }
                                                                }
                                                                _ => {}
                                                            }
                                                        })
                                                    }));

                                                    if let Ok(desc) = RTCSessionDescription::offer(sdp.to_string()) {
                                                        if pc.set_remote_description(desc).await.is_ok() {
                                                            if let Ok(ans) = pc.create_answer(None).await {
                                                                if pc.set_local_description(ans.clone()).await.is_ok() {
                                                                    let _ = ws_write.send(Message::Text(json!({
                                                                        "t": "signal",
                                                                        "conn": conn_id,
                                                                        "data": { "type": "answer", "sdp": ans.sdp }
                                                                    }).to_string())).await;
                                                                }
                                                            }
                                                        }
                                                    }
                                                    rtc = Some(PhoneRtcSession {
                                                        conn: conn_id,
                                                        pc,
                                                        pending_ice: VecDeque::new(),
                                                        has_remote: true,
                                                        ctrl_dc,
                                                    });
                                                }
                                            }
                                        } else if let Some(cand_val) = data.get("candidate") {
                                            if let Some(ref mut sess) = rtc {
                                                if let Ok(ic) = serde_json::from_value::<RTCIceCandidateInit>(cand_val.clone()) {
                                                    if sess.has_remote {
                                                        let _ = sess.pc.add_ice_candidate(ic).await;
                                                    } else {
                                                        sess.pending_ice.push_back(ic);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                                ctx.request_repaint();
                            }
                            Some(Ok(Message::Ping(d))) => {
                                let _ = ws_write.send(Message::Pong(d)).await;
                            }
                            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                            _ => {}
                        }
                    }
                }
            }

            let _ = ev_tx.send(PhoneEv::Disconnected("Conexao com /phonecam/ws encerrada.".into()));
            ctx.request_repaint();
        });
    }

    pub fn request_new_link(&mut self, mode: &str) {
        self.link_mode = if mode == "save" { "save" } else { "once" }.to_string();
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(WsOutCmd::Json(json!({
                "t": "link",
                "mode": self.link_mode,
                "fresh": true
            })));
        }
    }

    pub fn submit_claim_code(&mut self) {
        let code: String = self.claim_code_input.chars().filter(|c| c.is_ascii_digit()).collect();
        let Some(ref cl) = self.pending_claim else { return };
        if code.len() < 4 {
            self.error_msg = Some("Digite o codigo mostrado no celular.".into());
            return;
        }
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(WsOutCmd::Json(json!({
                "t": "code",
                "conn": cl.conn,
                "code": code
            })));
        }
    }

    pub fn reject_claim(&mut self) {
        if let Some(cl) = self.pending_claim.take() {
            if let Some(ref tx) = self.cmd_tx {
                let _ = tx.send(WsOutCmd::Json(json!({
                    "t": "reject",
                    "conn": cl.conn
                })));
            }
        }
    }

    pub fn start_phone_stream(&mut self, conn: &str, camera: bool, mic: bool) {
        self.active_conn = Some(conn.to_string());
        self.want_camera = camera;
        self.want_mic = mic;
        self.want_camera_flag.store(camera, Ordering::Relaxed);
        self.want_mic_flag.store(mic, Ordering::Relaxed);
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(WsOutCmd::Json(json!({
                "t": "request",
                "conn": conn,
                "data": { "camera": camera, "mic": mic }
            })));
        }
    }

    pub fn stop_phone_stream(&mut self) {
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(WsOutCmd::DisconnectStream);
        }
        self.stream_active = false;
        self.active_conn = None;
    }

    pub fn send_phone_cmd(&self, action: &str) {
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(WsOutCmd::Ctrl(json!({ "t": "cmd", "action": action })));
        }
    }

    pub fn send_use_flags(&mut self, camera: bool, mic: bool) {
        self.want_camera = camera;
        self.want_mic = mic;
        self.want_camera_flag.store(camera, Ordering::Relaxed);
        self.want_mic_flag.store(mic, Ordering::Relaxed);
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(WsOutCmd::Ctrl(json!({ "t": "use", "camera": camera, "mic": mic })));
        }
    }

    pub fn remove_saved_device(&self, device_id: &str) {
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(WsOutCmd::Json(json!({ "t": "remove", "deviceId": device_id })));
        }
    }

    pub fn take_host_back(&mut self) {
        self.replaced = false;
        if let Some(ref tx) = self.cmd_tx {
            let _ = tx.send(WsOutCmd::Json(json!({ "t": "take" })));
        }
    }

    /// Drena eventos do socket e retorna `true` se o estado de transmissao (`stream_active`) mudou.
    pub fn poll_events(&mut self) -> bool {
        let prev_active = self.stream_active;
        while let Ok(ev) = self.ev_rx.try_recv() {
            match ev {
                PhoneEv::Connected => {
                    self.ws_connected = true;
                    self.error_msg = None;
                }
                PhoneEv::Disconnected(msg) => {
                    self.ws_connected = false;
                    self.cmd_tx = None;
                    self.stream_active = false;
                    self.online_cams.clear();
                    self.status_msg = Some(msg);
                }
                PhoneEv::Replaced => {
                    self.replaced = true;
                }
                PhoneEv::LinkToken { token, mode } => {
                    self.link_mode = mode;
                    let url = format!("https://golive.nemtudo.me/cam/{token}");
                    self.qr_matrix = encode_qr(&url).ok();
                    self.qr_url = Some(url);
                }
                PhoneEv::Devices(devs) => {
                    self.saved_devices = devs;
                }
                PhoneEv::Claim(cl) => {
                    self.pending_claim = Some(cl);
                    self.claim_code_input.clear();
                    self.error_msg = None;
                }
                PhoneEv::ClaimGone(conn) => {
                    if self.pending_claim.as_ref().is_some_and(|c| c.conn == conn) {
                        self.pending_claim = None;
                    }
                }
                PhoneEv::CodeWrong(left) => {
                    self.error_msg = Some(format!("Codigo incorreto ({left} tentativa(s) restante(s))."));
                }
                PhoneEv::Paired { conn, name, device_id } => {
                    self.pending_claim = None;
                    self.claim_code_input.clear();
                    if !self.online_cams.iter().any(|c| c.conn == conn) {
                        self.online_cams.push(OnlinePhoneCam {
                            conn: conn.clone(),
                            name: name.clone(),
                            device_id,
                        });
                    }
                    self.status_msg = Some(format!("{name} pareado! Iniciando stream..."));
                    let cam = self.want_camera;
                    let mic = self.want_mic;
                    self.start_phone_stream(&conn, cam, mic);
                }
                PhoneEv::CamOnline(cam) => {
                    if let Some(existing) = self.online_cams.iter_mut().find(|c| c.conn == cam.conn) {
                        *existing = cam;
                    } else {
                        self.online_cams.push(cam);
                    }
                }
                PhoneEv::CamOffline(conn) => {
                    self.online_cams.retain(|c| c.conn != conn);
                    if self.active_conn.as_deref() == Some(conn.as_str()) {
                        self.active_conn = None;
                        self.stream_active = false;
                    }
                }
                PhoneEv::StreamActive { conn, active } => {
                    if !conn.is_empty() {
                        self.active_conn = active.then_some(conn);
                    } else if !active {
                        self.active_conn = None;
                    }
                    self.stream_active = active;
                }
                PhoneEv::PhoneState(ts) => {
                    self.telemetry = ts;
                }
                PhoneEv::Notice(m) => {
                    self.status_msg = Some(m);
                }
                PhoneEv::Error(e) => {
                    self.error_msg = Some(e);
                }
            }
        }
        self.stream_active != prev_active
    }
}

fn contains_idr(annex_b: &[u8]) -> bool {
    let mut i = 0usize;
    while i + 4 < annex_b.len() {
        if annex_b[i] == 0 && annex_b[i + 1] == 0 {
            if annex_b[i + 2] == 1 && (annex_b[i + 3] & 0x1F) == 5 {
                return true;
            }
            if annex_b[i + 2] == 0 && annex_b[i + 3] == 1 && i + 4 < annex_b.len() && (annex_b[i + 4] & 0x1F) == 5 {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn parse_saved_devices(v: &Value) -> Vec<PhoneSavedDevice> {
    v.get("devices")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|d| {
                    let id = d.get("deviceId").and_then(Value::as_str)?.to_string();
                    let name = d
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("Celular")
                        .to_string();
                    Some(PhoneSavedDevice {
                        device_id: id,
                        name,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_telemetry(v: &Value) -> PhoneTelemetryState {
    PhoneTelemetryState {
        facing: v
            .get("facing")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        torch: v.get("torch").and_then(Value::as_bool).unwrap_or(false),
        torch_supported: v
            .get("torchSupported")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        camera_on: v.get("camera").and_then(Value::as_bool).unwrap_or(true),
        mic_on: v.get("mic").and_then(Value::as_bool).unwrap_or(false),
        sending_camera: v
            .get("sendingCamera")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        sending_mic: v
            .get("sendingMic")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        mic_muted: v
            .get("micMuted")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        battery: v
            .get("battery")
            .and_then(Value::as_u64)
            .map(|b| b.min(100) as u8),
    }
}

/// Constrói a URL WebSocket do relay `/phonecam/ws` a partir da URL base de sinalização
/// (removendo `/ws` final quando presente, igual ao site Go Live).
pub fn phone_camera_socket_url(signaling_url: &str) -> String {
    let trimmed = signaling_url.trim().trim_end_matches('/');
    let base = trimmed.strip_suffix("/ws").unwrap_or(trimmed);
    format!("{base}/phonecam/ws")
}

#[cfg(test)]
mod tests {
    use super::phone_camera_socket_url;

    #[test]
    fn phone_camera_socket_url_strips_ws_suffix() {
        assert_eq!(
            phone_camera_socket_url("wss://apigolive.nemtudo.me/ws"),
            "wss://apigolive.nemtudo.me/phonecam/ws"
        );
        assert_eq!(
            phone_camera_socket_url("wss://apigolive.nemtudo.me/ws/"),
            "wss://apigolive.nemtudo.me/phonecam/ws"
        );
        assert_eq!(
            phone_camera_socket_url("wss://custom.example.com"),
            "wss://custom.example.com/phonecam/ws"
        );
    }
}
