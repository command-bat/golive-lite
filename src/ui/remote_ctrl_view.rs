//! Interface, sessao WebRTC P2P (`rc-pointer`/`rc-input`) e Transcricao Whisper
//! da modificacao "Controle Remoto e Transcricao ao Vivo" (`mod_controle_remoto`).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use egui::{pos2, vec2, Align2, Color32, RichText, Rounding, Sense, Stroke, Vec2};
use serde_json::Value;
use tokio::sync::{mpsc, Mutex};
use webrtc::data_channel::data_channel_init::RTCDataChannelInit;
use webrtc::data_channel::data_channel_message::DataChannelMessage;
use webrtc::data_channel::RTCDataChannel;
use webrtc::ice_transport::ice_candidate::RTCIceCandidateInit;
use webrtc::peer_connection::peer_connection_state::RTCPeerConnectionState;
use webrtc::peer_connection::sdp::session_description::RTCSessionDescription;

use crate::app::GoLiveLiteApp;
use crate::net::protocol::{IceServerConfig, SignalData};
use crate::net::remote_ctrl::{
    caption_lang_label, encode_wav_16khz_mono, format_transcript_md, format_transcript_srt,
    format_transcript_txt, format_transcript_vtt, inject_wire_packet, is_emergency_stop_pressed,
    post_transcribe_wav, post_transcript_summary, post_translate_texts, ws_live_transcript_line,
    ws_live_transcript_status, ws_rc_signal_bye, ws_remote_answer, ws_remote_offer,
    ws_remote_open, ws_remote_request, ws_remote_state, RemoteControlRole, TranscriptLine,
    WirePacket, OFFICIAL_CAPTION_LANGS, PERM_KEYBOARD, PERM_MOUSE,
};
use crate::net::signaling::SignalingCommand;
use crate::net::webrtc::create_rc_peer_connection;
use crate::ui::theme::{
    centered_movable_window, SemiBoldExt, BG_ELEVATED, BG_SURFACE, BORDER_SUBTLE, EMERALD,
    EMERALD_BRIGHT, GOLD, INDIGO, RED, TEXT_MUTED, TEXT_PRIMARY,
};

enum RcCmd {
    Signal { data: SignalData },
    SendPacket { unreliable: bool, pkt: WirePacket },
    Close { notify_bye: bool },
}

enum RcEv {
    ControllerReady { session_id: u64, allow_keyboard: bool },
    ControllerPerms { session_id: u64, allow_keyboard: bool },
    RttUpdated { session_id: u64, rtt_ms: u32 },
    HostInputOpen { session_id: u64, peer_id: String },
    Notice { session_id: u64, msg: String },
    Closed { session_id: u64, msg: Option<String> },
    SttLine {
        text: String,
        translated: Option<String>,
        lang: Option<String>,
        dur_ms: u64,
    },
    LineTranslated {
        line_id: String,
        translated: String,
    },
    SttError(String),
    SummaryLoaded(Result<String, String>),
}

pub struct RemoteCtrlModState {
    pub open: bool,
    pub accepting_requests: bool,
    pub captions_overlay: bool,
    pub keep_original: bool,
    pub allow_keyboard_on_accept: bool,
    pub role: RemoteControlRole,
    pub transcripts: Vec<TranscriptLine>,
    pub manual_caption_draft: String,
    pub selected_target_peer_id: Option<String>,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,
    // WebRTC P2P session
    session_seq: u64,
    rc_cmd_tx: Option<mpsc::UnboundedSender<RcCmd>>,
    move_seq: u16,
    last_move_sent: Instant,
    // Whisper STT
    pub stt_enabled: bool,
    pub stt_lang: String,
    pub translate_to: String,
    pub account_token_cache: Option<String>,
    pub summary_text: Option<String>,
    pub summary_loading: bool,
    stt_stop: Option<Arc<AtomicBool>>,
    last_status_ws: Instant,
    line_seq: u64,
    ev_tx: mpsc::UnboundedSender<RcEv>,
    ev_rx: mpsc::UnboundedReceiver<RcEv>,
}

impl RemoteCtrlModState {
    pub fn new() -> Self {
        let (ev_tx, ev_rx) = mpsc::unbounded_channel();
        Self {
            open: false,
            accepting_requests: true,
            captions_overlay: false,
            keep_original: true,
            allow_keyboard_on_accept: true,
            role: RemoteControlRole::Idle,
            transcripts: Vec::new(),
            manual_caption_draft: String::new(),
            selected_target_peer_id: None,
            status_msg: None,
            error_msg: None,
            session_seq: 0,
            rc_cmd_tx: None,
            move_seq: 0,
            last_move_sent: Instant::now() - Duration::from_secs(1),
            stt_enabled: false,
            stt_lang: "auto".to_string(),
            translate_to: String::new(),
            account_token_cache: None,
            summary_text: None,
            summary_loading: false,
            stt_stop: None,
            last_status_ws: Instant::now() - Duration::from_secs(10),
            line_seq: 0,
            ev_tx,
            ev_rx,
        }
    }

    pub fn stop_session(&mut self, sig_tx: &mpsc::UnboundedSender<SignalingCommand>) {
        let prev_peer = match &self.role {
            RemoteControlRole::Requesting { peer_id, .. }
            | RemoteControlRole::Connecting { peer_id, .. }
            | RemoteControlRole::Controlling { peer_id, .. }
            | RemoteControlRole::BeingControlled { peer_id, .. } => Some(peer_id.clone()),
            _ => None,
        };
        let was_host = matches!(
            self.role,
            RemoteControlRole::BeingControlled { .. }
                | RemoteControlRole::Connecting { as_host: true, .. }
        );
        if let Some(tx) = self.rc_cmd_tx.take() {
            let _ = tx.send(RcCmd::Close { notify_bye: true });
        }
        if let Some(pid) = prev_peer {
            let _ = sig_tx.send(SignalingCommand::SendRawJson(ws_rc_signal_bye(&pid)));
        }
        if was_host {
            let _ = sig_tx.send(SignalingCommand::SendRawJson(ws_remote_state(None)));
        }
        self.role = RemoteControlRole::Idle;
    }

    pub fn stop_stt(&mut self, mic: &crate::media::audio::MicCapture) {
        if let Some(flag) = self.stt_stop.take() {
            flag.store(true, Ordering::Release);
        }
        mic.set_transcript_tap(None);
        self.stt_enabled = false;
    }

    pub fn leave_room_cleanup(
        &mut self,
        sig_tx: &mpsc::UnboundedSender<SignalingCommand>,
        mic: &crate::media::audio::MicCapture,
    ) {
        self.stop_session(sig_tx);
        self.stop_stt(mic);
        self.transcripts.clear();
        self.transcripts.shrink_to_fit();
        self.summary_text = None;
        self.error_msg = None;
        self.status_msg = None;
    }

    pub fn start_stt(
        &mut self,
        mic: &crate::media::audio::MicCapture,
        token: Option<String>,
        ctx: egui::Context,
    ) {
        self.stop_stt(mic);
        let Some(tok) = token.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) else {
            self.error_msg = Some("Entre em uma conta Pro Max/Ultra para usar transcricao Whisper.".to_string());
            return;
        };
        let (pcm_tx, pcm_rx) = std::sync::mpsc::sync_channel::<Vec<i16>>(160);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_c = stop_flag.clone();
        let ev_tx = self.ev_tx.clone();
        let lang_opt = (!self.stt_lang.is_empty() && self.stt_lang != "auto")
            .then(|| self.stt_lang.clone());
        let tr_to = (!self.translate_to.is_empty()).then(|| self.translate_to.clone());

        mic.set_transcript_tap(Some(pcm_tx));
        self.stt_stop = Some(stop_flag);
        self.stt_enabled = true;
        self.captions_overlay = true;
        self.error_msg = None;

        std::thread::Builder::new()
            .name("golive-whisper-stt".into())
            .spawn(move || {
                // Acumula PCM 16 kHz mono: envia apos 650 ms de silencio ou 6 s de fala continua.
                let mut buf: Vec<i16> = Vec::with_capacity(16_000 * 6);
                let mut last_voice_at = Instant::now();
                let mut has_voice = false;
                while !stop_c.load(Ordering::Acquire) {
                    match pcm_rx.recv_timeout(Duration::from_millis(180)) {
                        Ok(chunk) => {
                            let rms = if chunk.is_empty() {
                                0.0
                            } else {
                                let sum: f64 = chunk.iter().map(|&s| (s as f64) * (s as f64)).sum();
                                (sum / chunk.len() as f64).sqrt() / 32768.0
                            };
                            if rms > 0.008 {
                                has_voice = true;
                                last_voice_at = Instant::now();
                            }
                            if buf.len() + chunk.len() <= 16_000 * 7 {
                                buf.extend_from_slice(&chunk);
                            }
                            let dur_ms = (buf.len() as u64 * 1000) / 16_000;
                            let silence_flush =
                                has_voice && dur_ms >= 550 && last_voice_at.elapsed() >= Duration::from_millis(650);
                            let max_flush = has_voice && dur_ms >= 6_000;
                            if silence_flush || max_flush {
                                flush_whisper_chunk(
                                    &buf,
                                    dur_ms,
                                    &tok,
                                    lang_opt.as_deref(),
                                    tr_to.as_deref(),
                                    &ev_tx,
                                    &ctx,
                                );
                                buf.clear();
                                has_voice = false;
                            } else if !has_voice && buf.len() > 16_000 {
                                // Nao acumula silencio indefinido em RAM
                                let keep = 3_200;
                                let drop_n = buf.len().saturating_sub(keep);
                                buf.drain(0..drop_n);
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            let dur_ms = (buf.len() as u64 * 1000) / 16_000;
                            if has_voice && dur_ms >= 450 && last_voice_at.elapsed() >= Duration::from_millis(700) {
                                flush_whisper_chunk(
                                    &buf,
                                    dur_ms,
                                    &tok,
                                    lang_opt.as_deref(),
                                    tr_to.as_deref(),
                                    &ev_tx,
                                    &ctx,
                                );
                                buf.clear();
                                has_voice = false;
                            }
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                }
            })
            .ok();
    }

    pub fn request_control(
        &mut self,
        peer_id: &str,
        peer_name: &str,
        sig_tx: &mpsc::UnboundedSender<SignalingCommand>,
    ) {
        self.stop_session(sig_tx);
        self.error_msg = None;
        self.role = RemoteControlRole::Requesting {
            peer_id: peer_id.to_string(),
            peer_name: peer_name.to_string(),
        };
        let _ = sig_tx.send(SignalingCommand::SendRawJson(ws_remote_request(peer_id)));
    }

    fn spawn_controller_session(
        &mut self,
        peer_id: String,
        peer_name: String,
        ice_servers: Vec<IceServerConfig>,
        sig_tx: mpsc::UnboundedSender<SignalingCommand>,
        rt: &Arc<tokio::runtime::Runtime>,
        ctx: egui::Context,
    ) {
        if let Some(tx) = self.rc_cmd_tx.take() {
            let _ = tx.send(RcCmd::Close { notify_bye: false });
        }
        self.session_seq = self.session_seq.wrapping_add(1);
        let sid = self.session_seq;
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<RcCmd>();
        self.rc_cmd_tx = Some(cmd_tx);
        self.role = RemoteControlRole::Connecting {
            peer_id: peer_id.clone(),
            peer_name,
            as_host: false,
            allow_keyboard: false,
        };
        let ev_tx = self.ev_tx.clone();

        rt.spawn(async move {
            let Some(pc) = create_rc_peer_connection(&ice_servers).await else {
                let _ = ev_tx.send(RcEv::Closed {
                    session_id: sid,
                    msg: Some("Falha ao criar PeerConnection P2P de controle remoto.".into()),
                });
                ctx.request_repaint();
                return;
            };

            let dc_pointer = pc
                .create_data_channel(
                    "rc-pointer",
                    Some(RTCDataChannelInit {
                        ordered: Some(false),
                        max_retransmits: Some(0),
                        ..Default::default()
                    }),
                )
                .await
                .ok();
            let dc_input = pc
                .create_data_channel("rc-input", Some(RTCDataChannelInit::default()))
                .await
                .ok();

            let Some(dc_input) = dc_input else {
                let _ = pc.close().await;
                let _ = ev_tx.send(RcEv::Closed {
                    session_id: sid,
                    msg: Some("Falha ao abrir DataChannel rc-input.".into()),
                });
                ctx.request_repaint();
                return;
            };

            let sig_ice = sig_tx.clone();
            let peer_ice = peer_id.clone();
            pc.on_ice_candidate(Box::new(move |cand| {
                let sig_c = sig_ice.clone();
                let pid = peer_ice.clone();
                Box::pin(async move {
                    if let Some(c) = cand {
                        if let Ok(init) = c.to_json() {
                            if let Ok(val) = serde_json::to_value(init) {
                                let _ = sig_c.send(SignalingCommand::SendSignal {
                                    to: pid,
                                    data: SignalData {
                                        channel: Some("remote-control".into()),
                                        kind: Some("ice".into()),
                                        candidate: Some(val),
                                        ..Default::default()
                                    },
                                });
                            }
                        }
                    }
                })
            }));

            let ev_state = ev_tx.clone();
            let ctx_state = ctx.clone();
            pc.on_peer_connection_state_change(Box::new(move |s| {
                if matches!(
                    s,
                    RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed
                ) {
                    let _ = ev_state.send(RcEv::Closed {
                        session_id: sid,
                        msg: None,
                    });
                    ctx_state.request_repaint();
                }
                Box::pin(async {})
            }));

            let ev_msg = ev_tx.clone();
            let ctx_msg = ctx.clone();
            dc_input.on_message(Box::new(move |msg: DataChannelMessage| {
                if let Some(pkt) = WirePacket::decode(&msg.data) {
                    match pkt {
                        WirePacket::Ready => {
                            let _ = ev_msg.send(RcEv::ControllerReady {
                                session_id: sid,
                                allow_keyboard: false,
                            });
                            ctx_msg.request_repaint();
                        }
                        WirePacket::Perms { bits } => {
                            let _ = ev_msg.send(RcEv::ControllerPerms {
                                session_id: sid,
                                allow_keyboard: (bits & PERM_KEYBOARD) != 0,
                            });
                            ctx_msg.request_repaint();
                        }
                        WirePacket::Pong { stamp } => {
                            let now32 = (crate::net::signaling::now_epoch_ms() & 0xFFFF_FFFF) as u32;
                            let rtt = now32.wrapping_sub(stamp).min(9999);
                            let _ = ev_msg.send(RcEv::RttUpdated {
                                session_id: sid,
                                rtt_ms: rtt,
                            });
                            ctx_msg.request_repaint();
                        }
                        WirePacket::Blocked { why } => {
                            let reason = crate::net::remote_ctrl::BLOCKED_REASONS
                                .get(why as usize)
                                .copied()
                                .unwrap_or("protected");
                            let _ = ev_msg.send(RcEv::Notice {
                                session_id: sid,
                                msg: format!("Interacao bloqueada na janela remota ({reason})."),
                            });
                            ctx_msg.request_repaint();
                        }
                        WirePacket::Bye => {
                            let _ = ev_msg.send(RcEv::Closed {
                                session_id: sid,
                                msg: Some("Controle remoto encerrado pelo anfitriao.".into()),
                            });
                            ctx_msg.request_repaint();
                        }
                        _ => {}
                    }
                }
                Box::pin(async {})
            }));

            if let Ok(offer) = pc.create_offer(None).await {
                if pc.set_local_description(offer.clone()).await.is_ok() {
                    let _ = sig_tx.send(SignalingCommand::SendSignal {
                        to: peer_id.clone(),
                        data: SignalData {
                            channel: Some("remote-control".into()),
                            kind: Some("offer".into()),
                            sdp: Some(Value::String(offer.sdp)),
                            ..Default::default()
                        },
                    });
                }
            }

            let mut ping_iv = tokio::time::interval(Duration::from_secs(1));
            let mut pending_ice: VecDeque<RTCIceCandidateInit> = VecDeque::new();
            let mut has_remote_desc = false;

            loop {
                tokio::select! {
                    maybe_cmd = cmd_rx.recv() => {
                        let Some(cmd) = maybe_cmd else { break; };
                        match cmd {
                            RcCmd::Signal { data } => {
                                match data.kind.as_deref() {
                                    Some("answer") => {
                                        if let Some(sdp) = extract_sdp_string(&data.sdp) {
                                            if let Ok(desc) = RTCSessionDescription::answer(sdp) {
                                                if pc.set_remote_description(desc).await.is_ok() {
                                                    has_remote_desc = true;
                                                    while let Some(ic) = pending_ice.pop_front() {
                                                        let _ = pc.add_ice_candidate(ic).await;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    Some("ice") => {
                                        if let Some(cval) = data.candidate {
                                            if let Ok(ic) = serde_json::from_value::<RTCIceCandidateInit>(cval) {
                                                if has_remote_desc {
                                                    let _ = pc.add_ice_candidate(ic).await;
                                                } else {
                                                    pending_ice.push_back(ic);
                                                }
                                            }
                                        }
                                    }
                                    Some("bye") => {
                                        let _ = ev_tx.send(RcEv::Closed {
                                            session_id: sid,
                                            msg: Some("Controle remoto encerrado.".into()),
                                        });
                                        ctx.request_repaint();
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                            RcCmd::SendPacket { unreliable, pkt } => {
                                let raw = Bytes::from(pkt.encode());
                                if unreliable {
                                    if let Some(ref dcp) = dc_pointer {
                                        if dcp.buffered_amount().await <= 1024 {
                                            let _ = dcp.send(&raw).await;
                                        }
                                    }
                                } else {
                                    let _ = dc_input.send(&raw).await;
                                }
                            }
                            RcCmd::Close { notify_bye } => {
                                if notify_bye {
                                    let _ = dc_input.send(&Bytes::from(WirePacket::Bye.encode())).await;
                                }
                                break;
                            }
                        }
                    }
                    _ = ping_iv.tick() => {
                        let stamp = (crate::net::signaling::now_epoch_ms() & 0xFFFF_FFFF) as u32;
                        let _ = dc_input.send(&Bytes::from(WirePacket::Ping { stamp }.encode())).await;
                    }
                }
            }
            let _ = pc.close().await;
        });
    }

    fn spawn_host_session(
        &mut self,
        peer_id: String,
        peer_name: String,
        allow_keyboard: bool,
        ice_servers: Vec<IceServerConfig>,
        sig_tx: mpsc::UnboundedSender<SignalingCommand>,
        rt: &Arc<tokio::runtime::Runtime>,
        ctx: egui::Context,
    ) {
        self.stop_session(&sig_tx);
        self.session_seq = self.session_seq.wrapping_add(1);
        let sid = self.session_seq;
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<RcCmd>();
        self.rc_cmd_tx = Some(cmd_tx);
        self.role = RemoteControlRole::Connecting {
            peer_id: peer_id.clone(),
            peer_name,
            as_host: true,
            allow_keyboard,
        };
        let ev_tx = self.ev_tx.clone();

        rt.spawn(async move {
            let Some(pc) = create_rc_peer_connection(&ice_servers).await else {
                let _ = ev_tx.send(RcEv::Closed {
                    session_id: sid,
                    msg: Some("Falha ao criar PeerConnection P2P do anfitriao.".into()),
                });
                ctx.request_repaint();
                return;
            };

            let input_dc_slot: Arc<Mutex<Option<Arc<RTCDataChannel>>>> = Arc::new(Mutex::new(None));

            let sig_ice = sig_tx.clone();
            let peer_ice = peer_id.clone();
            pc.on_ice_candidate(Box::new(move |cand| {
                let sig_c = sig_ice.clone();
                let pid = peer_ice.clone();
                Box::pin(async move {
                    if let Some(c) = cand {
                        if let Ok(init) = c.to_json() {
                            if let Ok(val) = serde_json::to_value(init) {
                                let _ = sig_c.send(SignalingCommand::SendSignal {
                                    to: pid,
                                    data: SignalData {
                                        channel: Some("remote-control".into()),
                                        kind: Some("ice".into()),
                                        candidate: Some(val),
                                        ..Default::default()
                                    },
                                });
                            }
                        }
                    }
                })
            }));

            let ev_state = ev_tx.clone();
            let ctx_state = ctx.clone();
            pc.on_peer_connection_state_change(Box::new(move |s| {
                if matches!(
                    s,
                    RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed
                ) {
                    let _ = ev_state.send(RcEv::Closed {
                        session_id: sid,
                        msg: None,
                    });
                    ctx_state.request_repaint();
                }
                Box::pin(async {})
            }));

            let ev_dc_root = ev_tx.clone();
            let ctx_dc_root = ctx.clone();
            let pid_dc_root = peer_id.clone();
            let slot_dc = input_dc_slot.clone();
            pc.on_data_channel(Box::new(move |dc: Arc<RTCDataChannel>| {
                let label = dc.label().to_string();
                let ev_dc = ev_dc_root.clone();
                let ctx_dc = ctx_dc_root.clone();
                let pid_open = pid_dc_root.clone();
                let slot_ref = slot_dc.clone();
                Box::pin(async move {
                    if label == "rc-input" {
                        {
                            let mut guard = slot_ref.lock().await;
                            *guard = Some(dc.clone());
                        }
                        let dc_open = dc.clone();
                        let ev_open = ev_dc.clone();
                        let ctx_open = ctx_dc.clone();
                        let pid_o = pid_open.clone();
                        dc.on_open(Box::new(move || {
                            let dc_w = dc_open.clone();
                            let ev_w = ev_open.clone();
                            let ctx_w = ctx_open.clone();
                            let pid_w = pid_o.clone();
                            Box::pin(async move {
                                let perms =
                                    PERM_MOUSE | if allow_keyboard { PERM_KEYBOARD } else { 0 };
                                let _ = dc_w.send(&Bytes::from(WirePacket::Ready.encode())).await;
                                let _ = dc_w
                                    .send(&Bytes::from(WirePacket::Perms { bits: perms }.encode()))
                                    .await;
                                let _ = dc_w
                                    .send(&Bytes::from(
                                        WirePacket::Pointer { in_pic: true }.encode(),
                                    ))
                                    .await;
                                let _ = ev_w.send(RcEv::HostInputOpen {
                                    session_id: sid,
                                    peer_id: pid_w,
                                });
                                ctx_w.request_repaint();
                            })
                        }));
                    }

                    let slot_msg = slot_ref.clone();
                    let ev_msg = ev_dc.clone();
                    let ctx_msg = ctx_dc.clone();
                    let last_move_seq = Arc::new(std::sync::atomic::AtomicU16::new(u16::MAX));
                    dc.on_message(Box::new(move |msg: DataChannelMessage| {
                        let slot_inner = slot_msg.clone();
                        let ev_inner = ev_msg.clone();
                        let ctx_inner = ctx_msg.clone();
                        let seq_track = last_move_seq.clone();
                        Box::pin(async move {
                            let Some(pkt) = WirePacket::decode(&msg.data) else {
                                return;
                            };
                            match pkt {
                                WirePacket::Ping { stamp } => {
                                    if let Some(ref dci) = *slot_inner.lock().await {
                                        let _ = dci
                                            .send(&Bytes::from(WirePacket::Pong { stamp }.encode()))
                                            .await;
                                    }
                                }
                                WirePacket::Bye => {
                                    let _ = ev_inner.send(RcEv::Closed {
                                        session_id: sid,
                                        msg: Some("Controle remoto encerrado.".into()),
                                    });
                                    ctx_inner.request_repaint();
                                }
                                WirePacket::Move { seq, .. } => {
                                    let prev = seq_track.load(Ordering::Relaxed);
                                    if prev != u16::MAX
                                        && !crate::net::remote_ctrl::seq_newer(seq, prev)
                                    {
                                        return;
                                    }
                                    seq_track.store(seq, Ordering::Relaxed);
                                    if !inject_wire_packet(&pkt, allow_keyboard) {
                                        if let Some(ref dci) = *slot_inner.lock().await {
                                            let _ = dci
                                                .send(&Bytes::from(
                                                    WirePacket::Blocked { why: 0 }.encode(),
                                                ))
                                                .await;
                                        }
                                    }
                                }
                                _ => {
                                    if !inject_wire_packet(&pkt, allow_keyboard) {
                                        if let Some(ref dci) = *slot_inner.lock().await {
                                            let _ = dci
                                                .send(&Bytes::from(
                                                    WirePacket::Blocked { why: 0 }.encode(),
                                                ))
                                                .await;
                                        }
                                    }
                                }
                            }
                        })
                    }));
                })
            }));

            let mut pending_ice: VecDeque<RTCIceCandidateInit> = VecDeque::new();
            let mut has_remote_desc = false;

            while let Some(cmd) = cmd_rx.recv().await {
                match cmd {
                    RcCmd::Signal { data } => match data.kind.as_deref() {
                        Some("offer") => {
                            if let Some(sdp) = extract_sdp_string(&data.sdp) {
                                if let Ok(desc) = RTCSessionDescription::offer(sdp) {
                                    if pc.set_remote_description(desc).await.is_ok() {
                                        has_remote_desc = true;
                                        while let Some(ic) = pending_ice.pop_front() {
                                            let _ = pc.add_ice_candidate(ic).await;
                                        }
                                        if let Ok(ans) = pc.create_answer(None).await {
                                            if pc.set_local_description(ans.clone()).await.is_ok() {
                                                let _ = sig_tx.send(SignalingCommand::SendSignal {
                                                    to: peer_id.clone(),
                                                    data: SignalData {
                                                        channel: Some("remote-control".into()),
                                                        kind: Some("answer".into()),
                                                        sdp: Some(Value::String(ans.sdp)),
                                                        ..Default::default()
                                                    },
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Some("ice") => {
                            if let Some(cval) = data.candidate {
                                if let Ok(ic) = serde_json::from_value::<RTCIceCandidateInit>(cval) {
                                    if has_remote_desc {
                                        let _ = pc.add_ice_candidate(ic).await;
                                    } else {
                                        pending_ice.push_back(ic);
                                    }
                                }
                            }
                        }
                        Some("bye") => {
                            let _ = ev_tx.send(RcEv::Closed {
                                session_id: sid,
                                msg: Some("Controle remoto encerrado.".into()),
                            });
                            ctx.request_repaint();
                            break;
                        }
                        _ => {}
                    },
                    RcCmd::Close { notify_bye } => {
                        if notify_bye {
                            if let Some(ref dci) = *input_dc_slot.lock().await {
                                let _ = dci.send(&Bytes::from(WirePacket::Bye.encode())).await;
                            }
                        }
                        break;
                    }
                    RcCmd::SendPacket { .. } => {}
                }
            }
            let _ = pc.close().await;
        });
    }

    pub fn handle_webrtc_signal(
        &mut self,
        from: &str,
        data: SignalData,
        sig_tx: &mpsc::UnboundedSender<SignalingCommand>,
    ) {
        let active_peer = match &self.role {
            RemoteControlRole::Connecting { peer_id, .. }
            | RemoteControlRole::Controlling { peer_id, .. }
            | RemoteControlRole::BeingControlled { peer_id, .. } => Some(peer_id.as_str()),
            _ => None,
        };
        if active_peer != Some(from) {
            return;
        }
        if data.kind.as_deref() == Some("bye") {
            self.stop_session(sig_tx);
            self.status_msg = Some("Sessao de controle remoto encerrada.".to_string());
            return;
        }
        if let Some(ref tx) = self.rc_cmd_tx {
            let _ = tx.send(RcCmd::Signal { data });
        }
    }

    pub fn spawn_translate_batch(&self, items: Vec<(String, String)>, ctx: &egui::Context) {
        let to = self.translate_to.trim().to_string();
        if to.is_empty() || items.is_empty() {
            return;
        }
        let Some(tok) = self
            .account_token_cache
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
        else {
            return;
        };
        let ev_tx = self.ev_tx.clone();
        let ctx_s = ctx.clone();
        std::thread::Builder::new()
            .name("golive-tr-lines".into())
            .spawn(move || {
                let texts: Vec<String> = items.iter().map(|(_, t)| t.clone()).collect();
                if let Ok(translated_list) = post_translate_texts(&tok, &texts, &to) {
                    for ((line_id, _), tr) in items.into_iter().zip(translated_list.into_iter()) {
                        let tr_clean = tr.trim().to_string();
                        if !tr_clean.is_empty() {
                            let _ = ev_tx.send(RcEv::LineTranslated {
                                line_id,
                                translated: tr_clean,
                            });
                        }
                    }
                    ctx_s.request_repaint();
                }
            })
            .ok();
    }

    pub fn handle_ws_event(
        &mut self,
        ev: Value,
        peers: &[crate::net::protocol::PeerInfo],
        transcript_allowed: bool,
        ice_servers: &[IceServerConfig],
        sig_tx: &mpsc::UnboundedSender<SignalingCommand>,
        rt: &Arc<tokio::runtime::Runtime>,
        ctx: &egui::Context,
    ) {
        let kind = ev.get("type").and_then(Value::as_str).unwrap_or_default();
        match kind {
            "live-transcript" => {
                if !transcript_allowed {
                    return;
                }
                if ev.get("kind").and_then(Value::as_str) != Some("line") {
                    return;
                }
                let text = ev
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if text.is_empty() {
                    return;
                }
                let speaker_id = ev
                    .get("speaker")
                    .and_then(Value::as_str)
                    .and_then(|s| s.split(':').nth(1))
                    .or_else(|| ev.get("from").and_then(Value::as_str))
                    .unwrap_or_default();
                let speaker = ev
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| peers.iter().find(|p| p.id == speaker_id).map(|p| p.name.clone()))
                    .unwrap_or_else(|| "Participante".to_string());
                self.line_seq = self.line_seq.wrapping_add(1);
                let line_id = ev
                    .get("lineId")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("peer-{}", self.line_seq));
                let src_lang = ev
                    .get("lang")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let dur_ms = ev
                    .get("durMs")
                    .and_then(Value::as_u64)
                    .unwrap_or(2500);
                let translated = ev
                    .get("translatedText")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);

                let needs_translate = translated.is_none()
                    && !self.translate_to.is_empty()
                    && src_lang.as_deref() != Some(self.translate_to.as_str());

                if let Some(existing) = self.transcripts.iter_mut().find(|l| l.line_id == line_id) {
                    existing.text = text.clone();
                    if translated.is_some() {
                        existing.translated = translated.clone();
                    }
                    if src_lang.is_some() {
                        existing.lang = src_lang;
                    }
                    existing.dur_ms = dur_ms;
                } else {
                    self.transcripts.push(TranscriptLine {
                        line_id: line_id.clone(),
                        speaker,
                        text: text.clone(),
                        translated,
                        lang: src_lang,
                        ts_ms: crate::net::signaling::now_epoch_ms(),
                        dur_ms,
                    });
                    if self.transcripts.len() > 200 {
                        let excess = self.transcripts.len() - 200;
                        self.transcripts.drain(0..excess);
                    }
                }
                if needs_translate {
                    self.spawn_translate_batch(vec![(line_id, text)], ctx);
                }
            }
            "remote-control-requested" | "remote-control-offered" => {
                let from = ev
                    .get("from")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if from.is_empty() {
                    return;
                }
                let from_name = ev
                    .get("fromName")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| peers.iter().find(|p| p.id == from).map(|p| p.name.clone()))
                    .unwrap_or_else(|| "Participante".to_string());
                if !self.accepting_requests && kind == "remote-control-requested" {
                    let _ = sig_tx.send(SignalingCommand::SendRawJson(ws_remote_answer(
                        &from,
                        false,
                        Some("declined"),
                    )));
                    return;
                }
                self.error_msg = None;
                self.role = RemoteControlRole::IncomingRequest {
                    peer_id: from,
                    peer_name: from_name,
                    from_offer: kind == "remote-control-offered",
                };
            }
            "remote-control-result" => {
                let ok = ev.get("ok").and_then(Value::as_bool).unwrap_or(false);
                if !ok {
                    let reason = ev
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or("unavailable");
                    let msg = match reason {
                        "not_sharing" => "Esse participante nao esta compartilhando tela.".to_string(),
                        "closed" => "Esse participante nao esta aceitando pedidos de controle.".to_string(),
                        "busy" => "Ja existe outra sessao de controle ativa.".to_string(),
                        "cooldown" => "Aguarde alguns segundos antes de pedir novamente.".to_string(),
                        _ => "Controle remoto indisponivel para este participante.".to_string(),
                    };
                    self.error_msg = Some(msg);
                    if matches!(self.role, RemoteControlRole::Requesting { .. }) {
                        self.role = RemoteControlRole::Idle;
                    }
                }
            }
            "remote-control-answer" => {
                let from = ev.get("from").and_then(Value::as_str).unwrap_or_default();
                let ok = ev.get("ok").and_then(Value::as_bool).unwrap_or(false);
                if let RemoteControlRole::Requesting { peer_id, peer_name } = self.role.clone() {
                    if peer_id == from {
                        if ok {
                            self.spawn_controller_session(
                                peer_id,
                                peer_name,
                                ice_servers.to_vec(),
                                sig_tx.clone(),
                                rt,
                                ctx.clone(),
                            );
                        } else {
                            self.role = RemoteControlRole::Idle;
                            self.error_msg =
                                Some("Pedido de controle remoto recusado.".to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }

    pub fn drain_internal_events(
        &mut self,
        sig_tx: &mpsc::UnboundedSender<SignalingCommand>,
        self_id: Option<&str>,
        self_name: &str,
        ctx: &egui::Context,
    ) {
        while let Ok(ev) = self.ev_rx.try_recv() {
            match ev {
                RcEv::ControllerReady {
                    session_id,
                    allow_keyboard,
                } => {
                    if session_id == self.session_seq {
                        if let RemoteControlRole::Connecting {
                            peer_id,
                            peer_name,
                            as_host: false,
                            allow_keyboard: prev_kb,
                        } = self.role.clone()
                        {
                            self.role = RemoteControlRole::Controlling {
                                peer_id,
                                peer_name,
                                rtt_ms: None,
                                allow_keyboard: prev_kb || allow_keyboard,
                            };
                            self.status_msg = Some("Controle remoto P2P conectado!".to_string());
                        }
                    }
                }
                RcEv::ControllerPerms {
                    session_id,
                    allow_keyboard,
                } => {
                    if session_id == self.session_seq {
                        if let RemoteControlRole::Controlling {
                            allow_keyboard: ref mut kb,
                            ..
                        }
                        | RemoteControlRole::Connecting {
                            allow_keyboard: ref mut kb,
                            ..
                        } = self.role
                        {
                            *kb = allow_keyboard;
                        }
                    }
                }
                RcEv::RttUpdated { session_id, rtt_ms } => {
                    if session_id == self.session_seq {
                        if let RemoteControlRole::Controlling {
                            rtt_ms: ref mut slot,
                            ..
                        } = self.role
                        {
                            *slot = Some(rtt_ms);
                        }
                    }
                }
                RcEv::HostInputOpen {
                    session_id,
                    peer_id,
                } => {
                    if session_id == self.session_seq {
                        if let RemoteControlRole::Connecting {
                            peer_name,
                            as_host: true,
                            allow_keyboard,
                            ..
                        } = self.role.clone()
                        {
                            self.role = RemoteControlRole::BeingControlled {
                                peer_id: peer_id.clone(),
                                peer_name,
                                allow_keyboard,
                            };
                            let _ = sig_tx.send(SignalingCommand::SendRawJson(ws_remote_state(Some(
                                &peer_id,
                            ))));
                        }
                    }
                }
                RcEv::Notice { session_id, msg } => {
                    if session_id == self.session_seq {
                        self.status_msg = Some(msg);
                    }
                }
                RcEv::Closed { session_id, msg } => {
                    if session_id == self.session_seq {
                        self.stop_session(sig_tx);
                        if let Some(m) = msg {
                            self.status_msg = Some(m);
                        }
                    }
                }
                RcEv::SttLine {
                    text,
                    translated,
                    lang,
                    dur_ms,
                } => {
                    self.line_seq = self.line_seq.wrapping_add(1);
                    let sid = self_id.unwrap_or_default();
                    let lid = format!("{}-{}", if sid.is_empty() { "lite" } else { sid }, self.line_seq);
                    let _ = sig_tx.send(SignalingCommand::SendRawJson(ws_live_transcript_line(
                        sid,
                        &lid,
                        &text,
                        lang.as_deref(),
                        dur_ms,
                    )));
                    let needs_tr = translated.is_none()
                        && !self.translate_to.is_empty()
                        && lang.as_deref() != Some(self.translate_to.as_str());
                    self.transcripts.push(TranscriptLine {
                        line_id: lid.clone(),
                        speaker: self_name.to_string(),
                        text: text.clone(),
                        translated,
                        lang,
                        ts_ms: crate::net::signaling::now_epoch_ms(),
                        dur_ms,
                    });
                    if self.transcripts.len() > 200 {
                        let excess = self.transcripts.len() - 200;
                        self.transcripts.drain(0..excess);
                    }
                    if needs_tr {
                        self.spawn_translate_batch(vec![(lid, text)], ctx);
                    }
                }
                RcEv::LineTranslated {
                    line_id,
                    translated,
                } => {
                    if let Some(line) = self.transcripts.iter_mut().find(|l| l.line_id == line_id) {
                        line.translated = Some(translated);
                    }
                }
                RcEv::SttError(e) => {
                    self.error_msg = Some(e);
                }
                RcEv::SummaryLoaded(res) => {
                    self.summary_loading = false;
                    match res {
                        Ok(s) => self.summary_text = Some(s),
                        Err(e) => self.error_msg = Some(e),
                    }
                }
            }
        }
        if self.stt_enabled && self.last_status_ws.elapsed() >= Duration::from_secs(5) {
            self.last_status_ws = Instant::now();
            let sid = self_id.unwrap_or_default();
            let _ = sig_tx.send(SignalingCommand::SendRawJson(ws_live_transcript_status(
                sid, true,
            )));
        }
    }

    pub fn send_packet(&self, unreliable: bool, pkt: WirePacket) {
        if let Some(ref tx) = self.rc_cmd_tx {
            let _ = tx.send(RcCmd::SendPacket { unreliable, pkt });
        }
    }

    pub fn send_pointer_move(&mut self, nx: f32, ny: f32) {
        if self.last_move_sent.elapsed() < Duration::from_millis(16) {
            return;
        }
        self.last_move_sent = Instant::now();
        self.move_seq = self.move_seq.wrapping_add(1);
        let x = (nx.clamp(0.0, 1.0) * 65535.0).round() as u16;
        let y = (ny.clamp(0.0, 1.0) * 65535.0).round() as u16;
        self.send_packet(
            true,
            WirePacket::Move {
                seq: self.move_seq,
                x,
                y,
            },
        );
    }
}

fn extract_sdp_string(v: &Option<Value>) -> Option<String> {
    let val = v.as_ref()?;
    if let Some(s) = val.as_str() {
        return Some(s.to_string());
    }
    val.get("sdp").and_then(Value::as_str).map(str::to_string)
}

fn flush_whisper_chunk(
    samples: &[i16],
    dur_ms: u64,
    token: &str,
    lang: Option<&str>,
    translate_to: Option<&str>,
    ev_tx: &mpsc::UnboundedSender<RcEv>,
    ctx: &egui::Context,
) {
    let wav = encode_wav_16khz_mono(samples);
    match post_transcribe_wav(token, lang, &wav) {
        Ok((det_lang, text)) => {
            if text.is_empty() {
                return;
            }
            let translated = translate_to.and_then(|to| {
                post_translate_texts(token, std::slice::from_ref(&text), to)
                    .ok()
                    .and_then(|v| v.into_iter().next())
            });
            let _ = ev_tx.send(RcEv::SttLine {
                text,
                translated,
                lang: det_lang,
                dur_ms,
            });
            ctx.request_repaint();
        }
        Err(e) => {
            let _ = ev_tx.send(RcEv::SttError(e));
            ctx.request_repaint();
        }
    }
}

/// Captura ponteiro, cliques, roda e teclado diretamente sobre o tile controlado e desenha barra de controle.
pub fn handle_controlled_tile_input(
    app: &mut GoLiveLiteApp,
    ui: &mut egui::Ui,
    peer_id: &str,
    video_rect: egui::Rect,
) {
    let sig_tx = app.sig_sender();
    let Some(ref mut st) = app.remote_ctrl_mod else {
        return;
    };
    let (peer_name, rtt_ms, allow_kb) = match &st.role {
        RemoteControlRole::Controlling {
            peer_id: pid,
            peer_name,
            rtt_ms,
            allow_keyboard,
        } if pid == peer_id => (peer_name.clone(), *rtt_ms, *allow_keyboard),
        _ => return,
    };

    if !video_rect.is_positive() || video_rect.width() < 40.0 || video_rect.height() < 40.0 {
        return;
    }

    // Barra compacta superior indicando sessao ativa no tile
    let bar = egui::Rect::from_min_size(
        pos2(video_rect.left() + 8.0, video_rect.top() + 8.0),
        vec2((video_rect.width() - 16.0).min(360.0), 26.0),
    );
    ui.painter().rect(
        bar,
        Rounding::same(8.0),
        Color32::from_rgba_unmultiplied(12, 16, 22, 220),
        Stroke::new(1.0_f32, EMERALD),
    );
    let rtt_txt = rtt_ms
        .map(|m| format!(" • {m} ms"))
        .unwrap_or_default();
    let kb_txt = if allow_kb { " • Teclado ON" } else { " • Só mouse" };
    ui.painter().text(
        pos2(bar.left() + 10.0, bar.center().y),
        Align2::LEFT_CENTER,
        format!("Controlando {peer_name}{rtt_txt}{kb_txt}"),
        egui::FontId::proportional(11.5),
        EMERALD_BRIGHT,
    );
    let stop_btn_r = egui::Rect::from_min_size(
        pos2(bar.right() - 62.0, bar.top() + 3.0),
        vec2(56.0, 20.0),
    );
    let stop_resp = ui.interact(stop_btn_r, ui.id().with(("rc_tile_stop", peer_id)), Sense::click());
    ui.painter().rect_filled(
        stop_btn_r,
        Rounding::same(6.0),
        if stop_resp.hovered() { Color32::from_rgb(185, 28, 28) } else { RED },
    );
    ui.painter().text(
        stop_btn_r.center(),
        Align2::CENTER_CENTER,
        "Soltar",
        egui::FontId::proportional(11.0),
        Color32::WHITE,
    );
    if stop_resp.clicked() {
        st.stop_session(&sig_tx);
        return;
    }

    // Area de captura de input (abaixo da barra superior do tile e evitando botoes inferiores)
    let capture_r = egui::Rect::from_min_max(
        pos2(video_rect.left(), video_rect.top() + 40.0),
        pos2(video_rect.right(), (video_rect.bottom() - 44.0).max(video_rect.top() + 50.0)),
    );
    let resp = ui.interact(
        capture_r,
        ui.id().with(("rc_tile_cap", peer_id)),
        Sense::click_and_drag(),
    );
    if resp.clicked() || resp.drag_started() {
        resp.request_focus();
    }
    let pointer_pos = resp.hover_pos().or_else(|| resp.interact_pointer_pos());
    if let Some(pos) = pointer_pos {
        // Indicador visual do ponteiro remoto para garantir visibilidade mesmo se a captura do cursor variar
        ui.painter().circle_stroke(pos, 7.5, Stroke::new(1.5_f32, Color32::WHITE));
        ui.painter().circle_filled(pos, 3.0, EMERALD_BRIGHT);

        let nx = ((pos.x - video_rect.left()) / video_rect.width()).clamp(0.0, 1.0);
        let ny = ((pos.y - video_rect.top()) / video_rect.height()).clamp(0.0, 1.0);
        let x = (nx * 65535.0).round() as u16;
        let y = (ny * 65535.0).round() as u16;

        st.send_pointer_move(nx, ny);

        let events = ui.input(|i| i.events.clone());
        for ev in events {
            match ev {
                egui::Event::PointerButton {
                    button,
                    pressed,
                    ..
                } => {
                    let b = match button {
                        egui::PointerButton::Primary => Some(0u8),
                        egui::PointerButton::Secondary => Some(1u8),
                        egui::PointerButton::Middle => Some(2u8),
                        egui::PointerButton::Extra1 => Some(3u8),
                        egui::PointerButton::Extra2 => Some(4u8),
                    };
                    if let Some(btn) = b {
                        st.send_packet(false, WirePacket::Button { button: btn, down: pressed, x, y });
                    }
                }
                egui::Event::MouseWheel { delta, .. } => {
                    let dx = (delta.x * 120.0).round().clamp(-1200.0, 1200.0) as i16;
                    let dy = (delta.y * 120.0).round().clamp(-1200.0, 1200.0) as i16;
                    if dx != 0 || dy != 0 {
                        st.send_packet(false, WirePacket::Wheel { dx, dy });
                    }
                }
                _ => {}
            }
        }
    }

    if allow_kb && (resp.hovered() || resp.has_focus()) {
        let events = ui.input(|i| i.events.clone());
        for ev in events {
            if let egui::Event::Key { key, pressed, repeat, .. } = ev {
                if !repeat {
                    if let Some(code) = egui_key_to_dom_code(key) {
                        st.send_packet(
                            false,
                            WirePacket::Key {
                                down: pressed,
                                code: code.to_string(),
                            },
                        );
                    }
                }
            }
        }
    }
}

fn egui_key_to_dom_code(k: egui::Key) -> Option<&'static str> {
    use egui::Key::*;
    Some(match k {
        A => "KeyA", B => "KeyB", C => "KeyC", D => "KeyD", E => "KeyE",
        F => "KeyF", G => "KeyG", H => "KeyH", I => "KeyI", J => "KeyJ",
        K => "KeyK", L => "KeyL", M => "KeyM", N => "KeyN", O => "KeyO",
        P => "KeyP", Q => "KeyQ", R => "KeyR", S => "KeyS", T => "KeyT",
        U => "KeyU", V => "KeyV", W => "KeyW", X => "KeyX", Y => "KeyY",
        Z => "KeyZ",
        Num0 => "Digit0", Num1 => "Digit1", Num2 => "Digit2", Num3 => "Digit3", Num4 => "Digit4",
        Num5 => "Digit5", Num6 => "Digit6", Num7 => "Digit7", Num8 => "Digit8", Num9 => "Digit9",
        Enter => "Enter",
        Backspace => "Backspace",
        Tab => "Tab",
        Space => "Space",
        Escape => "Escape",
        ArrowUp => "ArrowUp",
        ArrowDown => "ArrowDown",
        ArrowLeft => "ArrowLeft",
        ArrowRight => "ArrowRight",
        Insert => "Insert",
        Delete => "Delete",
        Home => "Home",
        End => "End",
        PageUp => "PageUp",
        PageDown => "PageDown",
        F1 => "F1", F2 => "F2", F3 => "F3", F4 => "F4", F5 => "F5", F6 => "F6",
        F7 => "F7", F8 => "F8", F9 => "F9", F10 => "F10", F11 => "F11", F12 => "F12",
        Minus => "Minus",
        Equals => "Equal",
        Comma => "Comma",
        Period => "Period",
        Slash => "Slash",
        Backslash => "Backslash",
        Semicolon => "Semicolon",
        Quote => "Quote",
        OpenBracket => "BracketLeft",
        CloseBracket => "BracketRight",
        Backtick => "Backquote",
        _ => return None,
    })
}

pub fn render_remote_ctrl_modal_and_overlay(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_CONTROLE_REMOTO) {
        return;
    }

    let sig_tx = app.sig_sender();
    let ice_servers = app.ice_servers_snapshot();
    let rt = app.rt.clone();
    let self_id = app.self_id.clone();
    let self_name = app.effective_name().to_string();
    let in_room = app.current_room.is_some();
    let can_transcript = app.is_room_manager() || app.room_permissions.transcript;
    let peers: Vec<(String, String, bool)> = app
        .peers
        .iter()
        .map(|p| {
            (
                p.id.clone(),
                p.name.clone(),
                p.desktop_app_os.is_some() || p.lite_app.unwrap_or(false),
            )
        })
        .collect();

    let acc_tok = app.config.account_token.clone();
    if let Some(ref mut st) = app.remote_ctrl_mod {
        st.account_token_cache = acc_tok.clone();
        st.drain_internal_events(&sig_tx, self_id.as_deref(), &self_name, ctx);

        if let RemoteControlRole::BeingControlled { .. } | RemoteControlRole::Controlling { .. } =
            st.role
        {
            if is_emergency_stop_pressed() {
                st.stop_session(&sig_tx);
                st.status_msg = Some("Controle remoto encerrado via Ctrl+Alt+Esc.".to_string());
            }
        }
    }

    // Banner de consentimento / sessao ativa no topo
    if let Some(role) = app.remote_ctrl_mod.as_ref().map(|s| s.role.clone()) {
        match role {
            RemoteControlRole::IncomingRequest {
                peer_id,
                peer_name,
                from_offer,
            } => {
                let screen = ctx.screen_rect();
                egui::Area::new(egui::Id::new("remote_ctrl_consent_toast"))
                    .fixed_pos(pos2((screen.center().x - 190.0).max(12.0), 58.0))
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(BG_SURFACE)
                            .stroke(Stroke::new(1.5_f32, GOLD))
                            .rounding(Rounding::same(12.0))
                            .inner_margin(egui::Margin::same(12.0))
                            .show(ui, |ui| {
                                ui.set_width(360.0);
                                let Some(ref mut st) = app.remote_ctrl_mod else { return };
                                let title = if from_offer {
                                    format!("{peer_name} ofereceu controle da tela")
                                } else {
                                    format!("{peer_name} pediu controle remoto desta tela")
                                };
                                ui.label(RichText::new(title).size(13.0).semibold().color(TEXT_PRIMARY));
                                if !from_offer {
                                    ui.checkbox(
                                        &mut st.allow_keyboard_on_accept,
                                        "Permitir teclado tambem (opcional)",
                                    );
                                }
                                ui.horizontal(|ui| {
                                    if ui.add(egui::Button::new("Aceitar").fill(EMERALD)).clicked() {
                                        let _ = sig_tx.send(SignalingCommand::SendRawJson(
                                            ws_remote_answer(&peer_id, true, None),
                                        ));
                                        if from_offer {
                                            st.spawn_controller_session(
                                                peer_id.clone(),
                                                peer_name.clone(),
                                                ice_servers.clone(),
                                                sig_tx.clone(),
                                                &rt,
                                                ctx.clone(),
                                            );
                                        } else {
                                            let kb = st.allow_keyboard_on_accept;
                                            st.spawn_host_session(
                                                peer_id.clone(),
                                                peer_name.clone(),
                                                kb,
                                                ice_servers.clone(),
                                                sig_tx.clone(),
                                                &rt,
                                                ctx.clone(),
                                            );
                                        }
                                    }
                                    if ui.add(egui::Button::new("Recusar").fill(RED)).clicked() {
                                        let _ = sig_tx.send(SignalingCommand::SendRawJson(
                                            ws_remote_answer(&peer_id, false, Some("declined")),
                                        ));
                                        st.role = RemoteControlRole::Idle;
                                    }
                                });
                            });
                    });
            }
            RemoteControlRole::BeingControlled { peer_name, .. } => {
                let screen = ctx.screen_rect();
                egui::Area::new(egui::Id::new("remote_ctrl_active_bar"))
                    .fixed_pos(pos2((screen.center().x - 210.0).max(12.0), 46.0))
                    .order(egui::Order::Foreground)
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(Color32::from_rgb(80, 20, 24))
                            .stroke(Stroke::new(1.2_f32, RED))
                            .rounding(Rounding::same(10.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 6.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "Controle remoto ativo por {peer_name} • Ctrl+Alt+Esc encerra"
                                        ))
                                        .size(12.0)
                                        .semibold()
                                        .color(Color32::WHITE),
                                    );
                                    if ui.add(egui::Button::new("Encerrar agora").fill(RED)).clicked()
                                    {
                                        if let Some(ref mut st) = app.remote_ctrl_mod {
                                            st.stop_session(&sig_tx);
                                        }
                                    }
                                });
                            });
                    });
            }
            _ => {}
        }
    }

    // Legendas flutuantes na base do palco se ativado
    if let Some(ref st) = app.remote_ctrl_mod {
        if st.captions_overlay && in_room && !st.transcripts.is_empty() {
            let screen = ctx.screen_rect();
            egui::Area::new(egui::Id::new("live_captions_overlay"))
                .fixed_pos(pos2(
                    (screen.center().x - 260.0).max(12.0),
                    (screen.bottom() - 126.0).max(80.0),
                ))
                .order(egui::Order::Foreground)
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(Color32::from_rgba_unmultiplied(12, 16, 22, 225))
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                        .show(ui, |ui| {
                        ui.set_max_width(520.0);
                        for line in st.transcripts.iter().rev().take(3).rev() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!("{}:", line.speaker))
                                        .size(12.0)
                                        .semibold()
                                        .color(INDIGO),
                                );
                                match line.translated.as_deref().filter(|s| !s.trim().is_empty()) {
                                    Some(tr) if !st.keep_original => {
                                        ui.label(
                                            RichText::new(tr).size(12.0).color(EMERALD_BRIGHT),
                                        );
                                    }
                                    Some(tr) => {
                                        ui.label(
                                            RichText::new(&line.text).size(12.0).color(TEXT_PRIMARY),
                                        );
                                        ui.label(
                                            RichText::new(format!("({tr})"))
                                                .size(11.5)
                                                .color(EMERALD_BRIGHT),
                                        );
                                    }
                                    None => {
                                        ui.label(
                                            RichText::new(&line.text).size(12.0).color(TEXT_PRIMARY),
                                        );
                                    }
                                }
                            });
                        }
                        });
                });
        }
    }

    let is_open = app.remote_ctrl_mod.as_ref().is_some_and(|s| s.open);
    if !is_open {
        return;
    }

    let mut open = true;
    centered_movable_window(
        "Controle Remoto e Transcricao",
        "golive_remote_ctrl_modal",
        ctx,
        Vec2::new(580.0, 540.0),
    )
    .open(&mut open)
    .resizable(true)
    .default_size(Vec2::new(580.0, 540.0))
    .frame(
        egui::Frame::window(&ctx.style())
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(14.0))
            .inner_margin(egui::Margin::same(14.0)),
    )
    .show(ctx, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        if !in_room {
            ui.label(
                RichText::new("Entre em uma sala para usar Controle Remoto e Transcricao.")
                    .size(12.5)
                    .color(GOLD),
            );
            return;
        }

        let acc_tok = app.config.account_token.clone();
        let mic_enabled = app.mic.state.enabled.load(Ordering::Relaxed);
        let mut toggle_stt_now: Option<bool> = None;

        {
            let Some(ref mut st) = app.remote_ctrl_mod else {
                return;
            };
            if let Some(ref msg) = st.status_msg {
                ui.label(RichText::new(msg).size(11.5).color(EMERALD_BRIGHT));
            }
            if let Some(ref err) = st.error_msg {
                ui.label(RichText::new(err).size(11.5).color(RED));
            }

            // Bloco 1: Controle Remoto P2P
            egui::Frame::none()
                .fill(BG_ELEVATED)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::same(10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Controle Remoto Consentido (WebRTC P2P)")
                                .size(13.0)
                                .semibold()
                                .color(TEXT_PRIMARY),
                        );
                        if ui
                            .checkbox(&mut st.accepting_requests, "Aceitar pedidos na minha tela")
                            .changed()
                        {
                            let _ = sig_tx.send(SignalingCommand::SendRawJson(ws_remote_open(
                                st.accepting_requests,
                            )));
                        }
                    });

                    match st.role.clone() {
                        RemoteControlRole::Idle => {
                            ui.horizontal(|ui| {
                                let cur_name = st
                                    .selected_target_peer_id
                                    .as_deref()
                                    .and_then(|id| peers.iter().find(|(pid, _, _)| pid == id))
                                    .map(|(_, n, _)| n.as_str())
                                    .unwrap_or("Escolher participante...");
                                egui::ComboBox::from_id_salt("rc_peer_combo")
                                    .selected_text(cur_name)
                                    .show_ui(ui, |ui| {
                                        for (pid, pname, _) in &peers {
                                            if ui
                                                .selectable_label(
                                                    st.selected_target_peer_id.as_deref()
                                                        == Some(pid.as_str()),
                                                    pname,
                                                )
                                                .clicked()
                                            {
                                                st.selected_target_peer_id = Some(pid.clone());
                                            }
                                        }
                                    });
                                if let Some(ref pid) = st.selected_target_peer_id.clone() {
                                    let pname = peers
                                        .iter()
                                        .find(|(id, _, _)| id == pid)
                                        .map(|(_, n, _)| n.clone())
                                        .unwrap_or_else(|| "Participante".into());
                                    if ui.add(egui::Button::new("Pedir controle").fill(EMERALD)).clicked()
                                    {
                                        st.request_control(pid, &pname, &sig_tx);
                                    }
                                    if ui.small_button("Oferecer minha tela").clicked() {
                                        let _ = sig_tx.send(SignalingCommand::SendRawJson(
                                            ws_remote_offer(pid),
                                        ));
                                        st.spawn_host_session(
                                            pid.clone(),
                                            pname,
                                            st.allow_keyboard_on_accept,
                                            ice_servers.clone(),
                                            sig_tx.clone(),
                                            &rt,
                                            ctx.clone(),
                                        );
                                    }
                                }
                            });
                        }
                        RemoteControlRole::Requesting { peer_name, .. }
                        | RemoteControlRole::Connecting { peer_name, .. } => {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Conectando P2P com {peer_name}..."))
                                        .size(12.0)
                                        .color(GOLD),
                                );
                                if ui.small_button("Cancelar").clicked() {
                                    st.stop_session(&sig_tx);
                                }
                            });
                        }
                        RemoteControlRole::Controlling {
                            peer_name,
                            rtt_ms,
                            allow_keyboard,
                            ..
                        } => {
                            ui.horizontal(|ui| {
                                let rtt = rtt_ms.map(|m| format!(" ({m} ms)")).unwrap_or_default();
                                let kb = if allow_keyboard { " • Teclado ON" } else { "" };
                                ui.label(
                                    RichText::new(format!(
                                        "Controlando tela de {peer_name}{rtt}{kb} diretamente no tile de video"
                                    ))
                                    .size(12.0)
                                    .semibold()
                                    .color(EMERALD_BRIGHT),
                                );
                                if ui.add(egui::Button::new("Parar controle").fill(RED)).clicked() {
                                    st.stop_session(&sig_tx);
                                }
                            });
                        }
                        _ => {}
                    }
                });

            // Bloco 2: Transcricao Whisper + Traducao + Resumo
            egui::Frame::none()
                .fill(BG_ELEVATED)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::same(10.0))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let mut stt_on = st.stt_enabled;
                        if ui
                            .add_enabled(
                                can_transcript,
                                egui::Checkbox::new(&mut stt_on, "Transcrever meu microfone (Whisper)"),
                            )
                            .changed()
                        {
                            toggle_stt_now = Some(stt_on);
                        }
                        ui.checkbox(&mut st.captions_overlay, "Legendas sobre o palco");
                    });
                    if st.stt_enabled && !mic_enabled {
                        ui.label(
                            RichText::new("Ligue seu microfone para capturar audio para a transcricao.")
                                .size(11.0)
                                .color(GOLD),
                        );
                    }
                    let prev_translate_to = st.translate_to.clone();
                    let mut retranslate_all = false;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Idioma:").size(11.5).color(TEXT_MUTED));
                        egui::ComboBox::from_id_salt("stt_lang_cb")
                            .width(105.0)
                            .selected_text(caption_lang_label(&st.stt_lang))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut st.stt_lang, "auto".to_string(), "Auto");
                                for &(code, label) in OFFICIAL_CAPTION_LANGS {
                                    ui.selectable_value(&mut st.stt_lang, code.to_string(), label);
                                }
                            });

                        ui.label(RichText::new("Traduzir:").size(11.5).color(TEXT_MUTED));
                        egui::ComboBox::from_id_salt("stt_tr_cb")
                            .width(115.0)
                            .selected_text(caption_lang_label(&st.translate_to))
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_value(&mut st.translate_to, String::new(), "Desligada")
                                    .clicked()
                                {
                                    for l in &mut st.transcripts {
                                        l.translated = None;
                                    }
                                }
                                for &(code, label) in OFFICIAL_CAPTION_LANGS {
                                    if ui
                                        .selectable_value(&mut st.translate_to, code.to_string(), label)
                                        .clicked()
                                    {
                                        retranslate_all = true;
                                    }
                                }
                            });
                        ui.checkbox(&mut st.keep_original, "Manter original");
                    });
                    if retranslate_all
                        && st.translate_to != prev_translate_to
                        && !st.translate_to.is_empty()
                    {
                        for l in &mut st.transcripts {
                            l.translated = None;
                        }
                        let items: Vec<(String, String)> = st
                            .transcripts
                            .iter()
                            .rev()
                            .take(20)
                            .map(|l| (l.line_id.clone(), l.text.clone()))
                            .collect();
                        st.spawn_translate_batch(items, ctx);
                    }

                    ui.horizontal_wrapped(|ui| {
                        let resp = ui.add_enabled(
                            can_transcript,
                            egui::TextEdit::singleline(&mut st.manual_caption_draft)
                                .desired_width(230.0)
                                .hint_text("Enviar fala/legenda manual..."),
                        );
                        let enter =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui
                            .add_enabled(can_transcript, egui::Button::new("Transmitir").fill(EMERALD))
                            .clicked()
                            || enter)
                            && !st.manual_caption_draft.trim().is_empty()
                        {
                            let txt = st.manual_caption_draft.trim().to_string();
                            st.manual_caption_draft.clear();
                            let _ = st.ev_tx.send(RcEv::SttLine {
                                text: txt,
                                translated: None,
                                lang: Some(st.stt_lang.clone()),
                                dur_ms: 2500,
                            });
                        }
                        if !st.transcripts.is_empty() {
                            if ui.small_button("Copiar .txt").clicked() {
                                let dump = format_transcript_txt(&st.transcripts, st.keep_original);
                                ctx.copy_text(dump);
                                st.status_msg = Some(
                                    "Transcricao (.txt) copiada para a area de transferencia."
                                        .into(),
                                );
                            }
                            if ui.small_button("Salvar .srt").clicked() {
                                let body = format_transcript_srt(&st.transcripts, st.keep_original);
                                match save_transcript_file("legenda-golive.srt", &body) {
                                    Ok(p) => st.status_msg = Some(format!("Salvo em {p}")),
                                    Err(e) => st.error_msg = Some(e),
                                }
                            }
                            if ui.small_button("Salvar .vtt").clicked() {
                                let body = format_transcript_vtt(&st.transcripts, st.keep_original);
                                match save_transcript_file("legenda-golive.vtt", &body) {
                                    Ok(p) => st.status_msg = Some(format!("Salvo em {p}")),
                                    Err(e) => st.error_msg = Some(e),
                                }
                            }
                            if ui.small_button("Salvar .md").clicked() {
                                let body = format_transcript_md(
                                    &st.transcripts,
                                    st.summary_text.as_deref(),
                                    st.keep_original,
                                );
                                match save_transcript_file("transcricao-golive.md", &body) {
                                    Ok(p) => st.status_msg = Some(format!("Salvo em {p}")),
                                    Err(e) => st.error_msg = Some(e),
                                }
                            }
                        }
                        if !st.transcripts.is_empty() && !st.summary_loading && acc_tok.is_some() {
                            if ui.small_button("Resumir").clicked() {
                                if let Some(tok) = acc_tok.clone() {
                                    st.summary_loading = true;
                                    let dump =
                                        format_transcript_txt(&st.transcripts, st.keep_original);
                                    let lang = if !st.translate_to.is_empty() {
                                        st.translate_to.clone()
                                    } else if st.stt_lang == "auto" {
                                        "pt".to_string()
                                    } else {
                                        st.stt_lang.clone()
                                    };
                                    let ev_tx = st.ev_tx.clone();
                                    let ctx_s = ctx.clone();
                                    std::thread::Builder::new()
                                        .name("golive-stt-sum".into())
                                        .spawn(move || {
                                            let res = post_transcript_summary(&tok, &dump, &lang);
                                            let _ = ev_tx.send(RcEv::SummaryLoaded(res));
                                            ctx_s.request_repaint();
                                        })
                                        .ok();
                                }
                            }
                        }
                    });
                });

            if let Some(ref sum) = st.summary_text {
                egui::Frame::none()
                    .fill(BG_ELEVATED)
                    .stroke(Stroke::new(1.0_f32, INDIGO))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new("Resumo da chamada").size(12.0).semibold().color(INDIGO));
                        ui.label(RichText::new(sum).size(11.5).color(TEXT_PRIMARY));
                    });
            }

            egui::ScrollArea::vertical()
                .id_salt("live_transcript_scroll")
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in &st.transcripts {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("{}:", line.speaker))
                                    .size(12.0)
                                    .semibold()
                                    .color(INDIGO),
                            );
                            match line.translated.as_deref().filter(|s| !s.trim().is_empty()) {
                                Some(tr) if !st.keep_original => {
                                    ui.label(
                                        RichText::new(tr).size(12.0).color(EMERALD_BRIGHT),
                                    );
                                }
                                Some(tr) => {
                                    ui.label(
                                        RichText::new(&line.text).size(12.0).color(TEXT_PRIMARY),
                                    );
                                    ui.label(
                                        RichText::new(format!("({tr})"))
                                            .size(11.5)
                                            .color(EMERALD_BRIGHT),
                                    );
                                }
                                None => {
                                    ui.label(
                                        RichText::new(&line.text).size(12.0).color(TEXT_PRIMARY),
                                    );
                                }
                            }
                        });
                    }
                });
        }

        if let Some(enable) = toggle_stt_now {
            if let Some(ref mut st) = app.remote_ctrl_mod {
                if enable {
                    st.start_stt(&app.mic, app.config.account_token.clone(), ctx.clone());
                } else {
                    st.stop_stt(&app.mic);
                }
            }
        }
    });

    if let Some(ref mut st) = app.remote_ctrl_mod {
        if !open {
            st.open = false;
        }
    }
}

fn save_transcript_file(default_name: &str, content: &str) -> Result<String, String> {
    let dir = std::env::var_os("USERPROFILE")
        .map(std::path::PathBuf::from)
        .map(|p| {
            let dl = p.join("Downloads");
            if dl.is_dir() { dl } else { p }
        })
        .unwrap_or_else(std::env::temp_dir);
    let stamp = crate::net::signaling::now_epoch_ms() / 1000;
    let file_name = format!("{stamp}-{default_name}");
    let path = dir.join(file_name);
    std::fs::write(&path, content.as_bytes())
        .map_err(|e| format!("Falha ao salvar arquivo: {e}"))?;
    Ok(path.display().to_string())
}
