//! Discord Rich Presence nativo via Named Pipe Windows (`mod_discord_rpc`).
//! Protocolo idêntico a `electron/discordRpc.ts` & `lib/discordRpc.ts`.

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use crate::config::DiscordRpcSettings;

pub const DEFAULT_DISCORD_CLIENT_ID: &str = "1540460243270635600";

enum RpcCmd {
    SetActivity {
        client_id: String,
        activity: Option<Value>,
    },
    Shutdown,
}

pub struct DiscordRpcState {
    session_start_epoch: u64,
    last_fingerprint: String,
    last_attempt: Instant,
    tx: Option<Sender<RpcCmd>>,
}

impl DiscordRpcState {
    pub fn new() -> Self {
        let now_s = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(1_700_000_000);
        Self {
            session_start_epoch: now_s,
            last_fingerprint: String::new(),
            last_attempt: Instant::now() - Duration::from_secs(30),
            tx: None,
        }
    }

    fn ensure_worker(&mut self) -> &Sender<RpcCmd> {
        if self.tx.is_none() {
            let (tx, rx) = mpsc::channel::<RpcCmd>();
            let _ = std::thread::Builder::new()
                .name("golive-discord-rpc".into())
                .spawn(move || rpc_worker_loop(rx));
            self.tx = Some(tx);
        }
        self.tx.as_ref().unwrap()
    }

    pub fn shutdown(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(RpcCmd::Shutdown);
        }
        self.last_fingerprint.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync_state(
        &mut self,
        settings: &DiscordRpcSettings,
        username: Option<&str>,
        room_handle: Option<&str>,
        peer_count: usize,
        member_limit: Option<u32>,
        sharing_screen: bool,
        sharing_camera: bool,
        music_playing: bool,
        has_video_source: bool,
    ) {
        if !settings.enabled {
            if self.tx.is_some() {
                if let Some(ref tx) = self.tx {
                    let _ = tx.send(RpcCmd::SetActivity {
                        client_id: active_client_id(settings),
                        activity: None,
                    });
                }
                self.last_fingerprint = "disabled".to_string();
            }
            return;
        }

        let client_id = active_client_id(settings);
        let activity = build_activity(
            self.session_start_epoch,
            settings,
            username,
            room_handle,
            peer_count,
            member_limit,
            sharing_screen,
            sharing_camera,
            music_playing,
            has_video_source,
        );
        let fp = format!("{client_id}:{activity}");
        if fp == self.last_fingerprint && self.last_attempt.elapsed() < Duration::from_secs(60) {
            return;
        }
        self.last_fingerprint = fp;
        self.last_attempt = Instant::now();
        let tx = self.ensure_worker();
        let _ = tx.send(RpcCmd::SetActivity {
            client_id,
            activity: Some(activity),
        });
    }
}

impl Drop for DiscordRpcState {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn active_client_id(s: &DiscordRpcSettings) -> String {
    let custom = s.custom_client_id.trim();
    if custom.len() >= 16 && custom.bytes().all(|b| b.is_ascii_digit()) {
        custom.to_string()
    } else {
        DEFAULT_DISCORD_CLIENT_ID.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn build_activity(
    start_s: u64,
    settings: &DiscordRpcSettings,
    username: Option<&str>,
    room_handle: Option<&str>,
    peer_count: usize,
    member_limit: Option<u32>,
    sharing_screen: bool,
    sharing_camera: bool,
    music_playing: bool,
    has_video_source: bool,
) -> Value {
    let mut buttons: Vec<Value> = Vec::new();
    let (details, state_str, party, small_img, small_txt) = if let Some(handle) = room_handle {
        let is_private = crate::net::protocol::is_private_room_handle(handle);
        let is_group = handle.starts_with("grp-");
        let is_dm = handle.starts_with("priv-call-");
        let has_counter = !is_private || settings.show_private_counter;

        let mut act = Vec::new();
        if settings.show_activity_stats {
            if sharing_screen {
                act.push("Transmitindo tela");
            }
            if sharing_camera {
                act.push("Câmera 📹");
            }
            if music_playing {
                act.push("Ouvindo música");
            }
            if has_video_source {
                act.push("Assistindo a um vídeo");
            }
        }
        let st = if !act.is_empty() {
            act.join(" • ")
        } else if has_counter {
            format!("{peer_count} pessoa(s)")
        } else {
            "Em chamada".to_string()
        };

        let det = if is_group {
            if settings.show_group_name {
                format!("Em chamada em grupo: {handle}")
            } else {
                "Em uma chamada em grupo".to_string()
            }
        } else if is_private || is_dm {
            if !settings.hide_private_details {
                format!("Em chamada: {handle}")
            } else if is_dm {
                "Em chamada direta (DM)".to_string()
            } else {
                "Em uma sala privada".to_string()
            }
        } else if settings.show_public_room_name {
            if settings.show_join_button {
                buttons.push(json!({
                    "label": "Entrar na sala",
                    "url": format!("https://golive.nemtudo.me/watch/{handle}"),
                }));
            }
            format!("Em chamada pública: {handle}")
        } else {
            "Em uma chamada pública".to_string()
        };

        let party = has_counter.then(|| {
            let max_p = if is_dm {
                2
            } else {
                member_limit.unwrap_or(100).max(peer_count as u32)
            };
            let pid = if !is_private {
                format!("golive-{handle}")
            } else {
                "golive-private".to_string()
            };
            json!({ "id": pid, "size": [peer_count.max(1), max_p] })
        });
        let s_img = if sharing_screen { "screen_share" } else { "voice_call" };
        let s_txt = act.first().copied().unwrap_or("Em chamada");
        (det, st, party, Some(s_img), Some(s_txt))
    } else {
        let st = match (username, settings.show_account_info) {
            (Some(u), true) if !u.trim().is_empty() => format!("@{u}"),
            _ => "Online".to_string(),
        };
        ("Navegando no Go Live".to_string(), st, None, None, None)
    };

    if buttons.len() < 2 && settings.show_account_info {
        if let Some(u) = username.filter(|u| !u.trim().is_empty()) {
            buttons.push(json!({
                "label": "Ver perfil",
                "url": format!("https://golive.nemtudo.me/user/{u}"),
            }));
        }
    }
    if buttons.is_empty() {
        buttons.push(json!({
            "label": "Abrir o Go Live",
            "url": "https://golive.nemtudo.me",
        }));
    }

    let mut assets = json!({
        "large_image": "golive_logo",
        "large_text": "Go Live",
    });
    if let (Some(si), Some(st)) = (small_img, small_txt) {
        assets["small_image"] = json!(si);
        assets["small_text"] = json!(st);
    }

    let mut obj = json!({
        "type": 3,
        "details": details,
        "state": state_str,
        "timestamps": { "start": start_s },
        "assets": assets,
        "buttons": buttons,
        "instance": false,
    });
    if let Some(p) = party {
        obj["party"] = p;
    }
    obj
}

#[cfg(target_os = "windows")]
fn rpc_worker_loop(rx: Receiver<RpcCmd>) {
    use std::fs::{File, OpenOptions};
    use std::io::{Read, Write};

    fn write_frame(f: &mut File, op: i32, body: &Value) -> std::io::Result<()> {
        let s = body.to_string();
        let bytes = s.as_bytes();
        let mut pkt = Vec::with_capacity(8 + bytes.len());
        pkt.extend_from_slice(&op.to_le_bytes());
        pkt.extend_from_slice(&(bytes.len() as i32).to_le_bytes());
        pkt.extend_from_slice(bytes);
        f.write_all(&pkt)?;
        f.flush()
    }

    fn read_frame(f: &mut File) -> std::io::Result<(i32, Value)> {
        let mut hdr = [0u8; 8];
        f.read_exact(&mut hdr)?;
        let op = i32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
        let len = i32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]).clamp(0, 128 * 1024) as usize;
        let mut body = vec![0u8; len];
        f.read_exact(&mut body)?;
        let v = serde_json::from_slice(&body).unwrap_or(Value::Null);
        Ok((op, v))
    }

    fn connect_pipe(client_id: &str) -> Option<File> {
        for idx in 0..10 {
            let path = format!(r"\\.\pipe\discord-ipc-{idx}");
            if let Ok(mut f) = OpenOptions::new().read(true).write(true).open(&path) {
                if write_frame(&mut f, 0, &json!({ "v": 1, "client_id": client_id })).is_ok() {
                    if let Ok((op, _)) = read_frame(&mut f) {
                        if op == 1 {
                            return Some(f);
                        }
                    }
                }
            }
        }
        None
    }

    let mut pipe: Option<File> = None;
    let mut cur_cid = String::new();
    let mut nonce_seq: u64 = 1;

    while let Ok(cmd) = rx.recv() {
        match cmd {
            RpcCmd::Shutdown => break,
            RpcCmd::SetActivity { client_id, activity } => {
                if cur_cid != client_id {
                    pipe = None;
                    cur_cid = client_id.clone();
                }
                if pipe.is_none() && activity.is_some() {
                    pipe = connect_pipe(&cur_cid);
                }
                if let Some(ref mut f) = pipe {
                    nonce_seq += 1;
                    let mut args = json!({ "pid": std::process::id() });
                    if let Some(ref act) = activity {
                        args["activity"] = act.clone();
                    }
                    let msg = json!({
                        "cmd": "SET_ACTIVITY",
                        "args": args,
                        "nonce": format!("gl-{nonce_seq}"),
                    });
                    if write_frame(f, 1, &msg).is_err() {
                        pipe = None;
                    }
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn rpc_worker_loop(rx: Receiver<RpcCmd>) {
    while let Ok(cmd) = rx.recv() {
        if matches!(cmd, RpcCmd::Shutdown) {
            break;
        }
    }
}
