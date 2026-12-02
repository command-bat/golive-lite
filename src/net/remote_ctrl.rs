//! Modificacao "Controle Remoto e Transcricao ao Vivo" (`mod_controle_remoto`):
//! - Protocolo oficial de sinalizacao (`remote-control-open/request/offer/answer/state`)
//! - Wire binario `remoteControlWire` v1 (`rc-pointer` / `rc-input`) sobre WebRTC DataChannels
//! - Injecao Win32 (`SendInput`) de mouse, scroll e teclado com protecao contra clicar na propria janela + `Ctrl+Alt+Esc`
//! - Transcricao ao vivo via Whisper (`POST /transcribe`), traducao (`/transcribe/translate`), resumo (`/transcribe/summary`) e `live-transcript`.

use std::io::Read;
use std::time::Duration;

use serde_json::{json, Value};

use crate::net::auth::build_http_agent;
use crate::net::http_client::http_base;

pub const WIRE_VERSION: u8 = 1;
pub const T_MOVE: u8 = 1;
pub const T_BUTTON: u8 = 2;
pub const T_WHEEL: u8 = 3;
pub const T_KEY: u8 = 4;
pub const T_PING: u8 = 5;
pub const T_BYE: u8 = 6;
pub const T_LOCAL: u8 = 7;
pub const T_BLOCKED: u8 = 8;
pub const T_READY: u8 = 9;
pub const T_PONG: u8 = 10;
pub const T_CURSOR: u8 = 11;
pub const T_ZONE: u8 = 12;
pub const T_RELATIVE: u8 = 13;
pub const T_BUTTON_HERE: u8 = 14;
pub const T_CLIPBOARD: u8 = 15;
pub const T_PERMS: u8 = 16;
pub const T_SOUND: u8 = 17;
pub const T_POINTER: u8 = 18;

pub const PERM_MOUSE: u8 = 1;
pub const PERM_KEYBOARD: u8 = 2;
pub const PERM_CLIPBOARD: u8 = 4;
pub const PERM_SOUND: u8 = 8;

pub const BLOCKED_REASONS: [&str; 3] = ["golive", "covered", "elevated"];
pub const MAX_CLIPBOARD_BYTES: usize = 64 * 1024;

pub const OFFICIAL_CAPTION_LANGS: &[(&str, &str)] = &[
    ("pt", "Português"),
    ("en", "Inglês"),
    ("es", "Espanhol"),
    ("fr", "Francês"),
    ("de", "Alemão"),
    ("it", "Italiano"),
    ("nl", "Holandês"),
    ("pl", "Polonês"),
    ("ru", "Russo"),
    ("uk", "Ucraniano"),
    ("tr", "Turco"),
    ("ar", "Árabe"),
    ("hi", "Hindi"),
    ("ja", "Japonês"),
    ("ko", "Coreano"),
    ("zh", "Chinês"),
    ("id", "Indonésio"),
    ("vi", "Vietnamita"),
    ("sv", "Sueco"),
];

pub fn caption_lang_label(code: &str) -> &str {
    if code.is_empty() {
        return "Desligada";
    }
    if code == "auto" {
        return "Auto";
    }
    OFFICIAL_CAPTION_LANGS
        .iter()
        .find(|(c, _)| *c == code)
        .map(|(_, lbl)| *lbl)
        .unwrap_or(code)
}

#[derive(Debug, Clone)]
pub struct TranscriptLine {
    pub line_id: String,
    pub speaker: String,
    pub text: String,
    pub translated: Option<String>,
    pub lang: Option<String>,
    pub ts_ms: u64,
    pub dur_ms: u64,
}

fn fmt_srt_time(ms: u64, comma: char) -> String {
    let total_s = ms / 1000;
    let rem_ms = ms % 1000;
    let h = total_s / 3600;
    let m = (total_s % 3600) / 60;
    let s = total_s % 60;
    format!("{h:02}:{m:02}:{s:02}{comma}{rem_ms:03}")
}

fn format_line_body(line: &TranscriptLine, keep_original: bool) -> String {
    match line.translated.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(tr) if !keep_original => tr.to_string(),
        Some(tr) => format!("{} ({tr})", line.text),
        None => line.text.clone(),
    }
}

pub fn format_transcript_txt(lines: &[TranscriptLine], keep_original: bool) -> String {
    lines
        .iter()
        .map(|l| format!("{}: {}", l.speaker, format_line_body(l, keep_original)))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn format_transcript_srt(lines: &[TranscriptLine], keep_original: bool) -> String {
    let base_ts = lines.first().map(|l| l.ts_ms).unwrap_or(0);
    let mut out = String::new();
    for (idx, l) in lines.iter().enumerate() {
        let start = l.ts_ms.saturating_sub(base_ts);
        let dur = l.dur_ms.clamp(800, 30_000);
        let end = start + dur;
        out.push_str(&format!(
            "{}\n{} --> {}\n{}: {}\n\n",
            idx + 1,
            fmt_srt_time(start, ','),
            fmt_srt_time(end, ','),
            l.speaker,
            format_line_body(l, keep_original)
        ));
    }
    out
}

pub fn format_transcript_vtt(lines: &[TranscriptLine], keep_original: bool) -> String {
    let base_ts = lines.first().map(|l| l.ts_ms).unwrap_or(0);
    let mut out = String::from("WEBVTT\n\n");
    for (idx, l) in lines.iter().enumerate() {
        let start = l.ts_ms.saturating_sub(base_ts);
        let dur = l.dur_ms.clamp(800, 30_000);
        let end = start + dur;
        out.push_str(&format!(
            "{}\n{} --> {}\n<v {}>{}</v>\n\n",
            idx + 1,
            fmt_srt_time(start, '.'),
            fmt_srt_time(end, '.'),
            l.speaker,
            format_line_body(l, keep_original)
        ));
    }
    out
}

pub fn format_transcript_md(
    lines: &[TranscriptLine],
    summary: Option<&str>,
    keep_original: bool,
) -> String {
    let mut out = String::from("# Transcricao da Chamada — Go Live\n\n");
    if let Some(s) = summary.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str("## Resumo\n\n");
        out.push_str(s);
        out.push_str("\n\n");
    }
    out.push_str("## Falas\n\n");
    for l in lines {
        out.push_str(&format!("- **{}:** {}\n", l.speaker, format_line_body(l, keep_original)));
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteControlRole {
    Idle,
    Requesting {
        peer_id: String,
        peer_name: String,
    },
    IncomingRequest {
        peer_id: String,
        peer_name: String,
        from_offer: bool,
    },
    Connecting {
        peer_id: String,
        peer_name: String,
        as_host: bool,
        allow_keyboard: bool,
    },
    Controlling {
        peer_id: String,
        peer_name: String,
        rtt_ms: Option<u32>,
        allow_keyboard: bool,
    },
    BeingControlled {
        peer_id: String,
        peer_name: String,
        allow_keyboard: bool,
    },
}

// --- Sinalizacao WebSocket oficial (`server/signaling.ts`) ----------------------------------

pub fn ws_remote_open(open: bool) -> Value {
    json!({ "type": "remote-control-open", "open": open })
}

pub fn ws_remote_request(to_peer: &str) -> Value {
    json!({ "type": "remote-control-request", "to": to_peer })
}

pub fn ws_remote_offer(to_peer: &str) -> Value {
    json!({ "type": "remote-control-offer", "to": to_peer })
}

pub fn ws_remote_answer(to_peer: &str, ok: bool, reason: Option<&str>) -> Value {
    let mut v = json!({
        "type": "remote-control-answer",
        "to": to_peer,
        "ok": ok,
    });
    if let Some(r) = reason.filter(|s| !s.is_empty()) {
        v["reason"] = json!(r);
    }
    v
}

pub fn ws_remote_state(controller: Option<&str>) -> Value {
    json!({
        "type": "remote-control-state",
        "controller": controller,
    })
}

pub fn ws_rc_signal_bye(to_peer: &str) -> Value {
    json!({
        "type": "signal",
        "to": to_peer,
        "data": {
            "channel": "remote-control",
            "kind": "bye",
        }
    })
}

pub fn ws_live_transcript_status(self_id: &str, on: bool) -> Value {
    let candidates: Vec<String> = if on && !self_id.is_empty() {
        vec![format!("voice:{self_id}")]
    } else {
        Vec::new()
    };
    json!({
        "type": "live-transcript",
        "kind": "status",
        "candidates": candidates,
        "on": on,
        "live": on,
    })
}

pub fn ws_live_transcript_line(
    self_id: &str,
    line_id: &str,
    text: &str,
    lang: Option<&str>,
    dur_ms: u64,
) -> Value {
    let mut v = json!({
        "type": "live-transcript",
        "kind": "line",
        "speaker": if self_id.is_empty() { "voice:self".to_string() } else { format!("voice:{self_id}") },
        "source": "voice",
        "lineId": line_id,
        "text": text.trim().chars().take(600).collect::<String>(),
        "ageMs": 0,
        "durMs": dur_ms.min(60_000),
    });
    if let Some(l) = lang.map(str::trim).filter(|s| !s.is_empty() && *s != "auto") {
        v["lang"] = json!(l);
    }
    v
}

// --- Codec binario `remoteControlWire` v1 ---------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WirePacket {
    Move { seq: u16, x: u16, y: u16 },
    Button { button: u8, down: bool, x: u16, y: u16 },
    Wheel { dx: i16, dy: i16 },
    Key { down: bool, code: String },
    Ping { stamp: u32 },
    Bye,
    Local,
    Blocked { why: u8 },
    Ready,
    Pong { stamp: u32 },
    Cursor { shape: u8 },
    Zone { zone: u8 },
    Relative { dx: i16, dy: i16 },
    ButtonHere { button: u8, down: bool },
    Clipboard { text: String },
    Perms { bits: u8 },
    Sound { val: u8 },
    Pointer { in_pic: bool },
}

pub fn seq_newer(seq: u16, than: u16) -> bool {
    let diff = seq.wrapping_sub(than);
    diff != 0 && diff < 0x8000
}

impl WirePacket {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(16);
        out.push(WIRE_VERSION);
        match self {
            WirePacket::Move { seq, x, y } => {
                out.push(T_MOVE);
                out.extend_from_slice(&seq.to_be_bytes());
                out.extend_from_slice(&x.to_be_bytes());
                out.extend_from_slice(&y.to_be_bytes());
            }
            WirePacket::Button { button, down, x, y } => {
                out.push(T_BUTTON);
                out.push(*button);
                out.push(u8::from(*down));
                out.extend_from_slice(&x.to_be_bytes());
                out.extend_from_slice(&y.to_be_bytes());
            }
            WirePacket::Wheel { dx, dy } => {
                out.push(T_WHEEL);
                out.extend_from_slice(&(*dx).clamp(-1200, 1200).to_be_bytes());
                out.extend_from_slice(&(*dy).clamp(-1200, 1200).to_be_bytes());
            }
            WirePacket::Key { down, code } => {
                let raw = code.as_bytes();
                let len = raw.len().min(32);
                out.push(T_KEY);
                out.push(u8::from(*down));
                out.push(len as u8);
                out.extend_from_slice(&raw[..len]);
            }
            WirePacket::Ping { stamp } => {
                out.push(T_PING);
                out.extend_from_slice(&stamp.to_be_bytes());
            }
            WirePacket::Bye => out.push(T_BYE),
            WirePacket::Local => out.push(T_LOCAL),
            WirePacket::Blocked { why } => {
                out.push(T_BLOCKED);
                out.push(*why);
            }
            WirePacket::Ready => out.push(T_READY),
            WirePacket::Pong { stamp } => {
                out.push(T_PONG);
                out.extend_from_slice(&stamp.to_be_bytes());
            }
            WirePacket::Cursor { shape } => {
                out.push(T_CURSOR);
                out.push(*shape);
            }
            WirePacket::Zone { zone } => {
                out.push(T_ZONE);
                out.push(*zone);
            }
            WirePacket::Relative { dx, dy } => {
                out.push(T_RELATIVE);
                out.extend_from_slice(&(*dx).clamp(-4000, 4000).to_be_bytes());
                out.extend_from_slice(&(*dy).clamp(-4000, 4000).to_be_bytes());
            }
            WirePacket::ButtonHere { button, down } => {
                out.push(T_BUTTON_HERE);
                out.push(*button);
                out.push(u8::from(*down));
            }
            WirePacket::Clipboard { text } => {
                let raw = text.as_bytes();
                let len = raw.len().min(MAX_CLIPBOARD_BYTES);
                out.push(T_CLIPBOARD);
                out.extend_from_slice(&raw[..len]);
            }
            WirePacket::Perms { bits } => {
                out.push(T_PERMS);
                out.push(*bits);
            }
            WirePacket::Sound { val } => {
                out.push(T_SOUND);
                out.push(*val);
            }
            WirePacket::Pointer { in_pic } => {
                out.push(T_POINTER);
                out.push(u8::from(*in_pic));
            }
        }
        out
    }

    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() < 2 || data[0] != WIRE_VERSION {
            return None;
        }
        let u16_at = |i: usize| -> Option<u16> {
            data.get(i..i + 2).map(|s| u16::from_be_bytes([s[0], s[1]]))
        };
        let i16_at = |i: usize| -> Option<i16> {
            data.get(i..i + 2).map(|s| i16::from_be_bytes([s[0], s[1]]))
        };
        let u32_at = |i: usize| -> Option<u32> {
            data.get(i..i + 4)
                .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
        };
        match data[1] {
            T_MOVE if data.len() >= 8 => Some(WirePacket::Move {
                seq: u16_at(2)?,
                x: u16_at(4)?,
                y: u16_at(6)?,
            }),
            T_BUTTON if data.len() >= 8 && data[2] <= 4 => Some(WirePacket::Button {
                button: data[2],
                down: data[3] != 0,
                x: u16_at(4)?,
                y: u16_at(6)?,
            }),
            T_WHEEL if data.len() >= 6 => Some(WirePacket::Wheel {
                dx: i16_at(2)?.clamp(-1200, 1200),
                dy: i16_at(4)?.clamp(-1200, 1200),
            }),
            T_KEY if data.len() >= 4 => {
                let down = data[2] != 0;
                let len = data[3] as usize;
                if len == 0 || len > 32 || data.len() < 4 + len {
                    return None;
                }
                let raw = &data[4..4 + len];
                if !raw.iter().all(|b| b.is_ascii_alphanumeric()) {
                    return None;
                }
                let code = std::str::from_utf8(raw).ok()?.to_string();
                Some(WirePacket::Key { down, code })
            }
            T_PING => Some(WirePacket::Ping {
                stamp: u32_at(2).unwrap_or(0),
            }),
            T_BYE => Some(WirePacket::Bye),
            T_LOCAL => Some(WirePacket::Local),
            T_BLOCKED if data.len() >= 3 => Some(WirePacket::Blocked { why: data[2] }),
            T_READY => Some(WirePacket::Ready),
            T_PONG if data.len() >= 6 => Some(WirePacket::Pong { stamp: u32_at(2)? }),
            T_CURSOR if data.len() >= 3 => Some(WirePacket::Cursor { shape: data[2] }),
            T_ZONE if data.len() >= 3 => Some(WirePacket::Zone { zone: data[2] }),
            T_RELATIVE if data.len() >= 6 => Some(WirePacket::Relative {
                dx: i16_at(2)?.clamp(-4000, 4000),
                dy: i16_at(4)?.clamp(-4000, 4000),
            }),
            T_BUTTON_HERE if data.len() >= 4 && data[2] <= 4 => Some(WirePacket::ButtonHere {
                button: data[2],
                down: data[3] != 0,
            }),
            T_CLIPBOARD => {
                let slice = &data[2..data.len().min(2 + MAX_CLIPBOARD_BYTES)];
                let text = String::from_utf8_lossy(slice).to_string();
                Some(WirePacket::Clipboard { text })
            }
            T_PERMS if data.len() >= 3 => Some(WirePacket::Perms { bits: data[2] }),
            T_SOUND if data.len() >= 3 => Some(WirePacket::Sound { val: data[2] }),
            T_POINTER if data.len() >= 3 => Some(WirePacket::Pointer {
                in_pic: data[2] != 0,
            }),
            _ => None,
        }
    }
}

// --- Injecao Win32 SendInput + Protecao da propria janela -----------------------------------

#[cfg(target_os = "windows")]
fn point_hits_own_window(norm_x: u16, norm_y: u16) -> bool {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, GetWindowThreadProcessId, WindowFromPoint, SM_CXSCREEN, SM_CYSCREEN,
    };
    unsafe {
        let w = GetSystemMetrics(SM_CXSCREEN).max(1);
        let h = GetSystemMetrics(SM_CYSCREEN).max(1);
        let px = ((norm_x as i64 * w as i64) / 65535) as i32;
        let py = ((norm_y as i64 * h as i64) / 65535) as i32;
        let hwnd = WindowFromPoint(POINT { x: px, y: py });
        if hwnd.is_null() {
            return false;
        }
        let mut pid: u32 = 0;
        let _ = GetWindowThreadProcessId(hwnd, &mut pid);
        pid == std::process::id()
    }
}

#[cfg(target_os = "windows")]
fn dom_code_to_vk(code: &str) -> Option<(u16, bool)> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    if let Some(letter) = code.strip_prefix("Key") {
        let b = letter.as_bytes().first().copied()?;
        if b.is_ascii_uppercase() && letter.len() == 1 {
            return Some((b as u16, false));
        }
    }
    if let Some(digit) = code.strip_prefix("Digit") {
        let b = digit.as_bytes().first().copied()?;
        if b.is_ascii_digit() && digit.len() == 1 {
            return Some((b as u16, false));
        }
    }
    if let Some(fnum) = code.strip_prefix('F') {
        if let Ok(n) = fnum.parse::<u16>() {
            if (1..=12).contains(&n) {
                return Some((VK_F1 + (n - 1), false));
            }
        }
    }
    match code {
        "Enter" => Some((VK_RETURN, false)),
        "NumpadEnter" => Some((VK_RETURN, true)),
        "Backspace" => Some((VK_BACK, false)),
        "Tab" => Some((VK_TAB, false)),
        "Space" => Some((VK_SPACE, false)),
        "Escape" => Some((VK_ESCAPE, false)),
        "ShiftLeft" => Some((VK_LSHIFT, false)),
        "ShiftRight" => Some((VK_RSHIFT, true)),
        "ControlLeft" => Some((VK_LCONTROL, false)),
        "ControlRight" => Some((VK_RCONTROL, true)),
        "AltLeft" => Some((VK_LMENU, false)),
        "AltRight" => Some((VK_RMENU, true)),
        "CapsLock" => Some((VK_CAPITAL, false)),
        "ArrowUp" => Some((VK_UP, true)),
        "ArrowDown" => Some((VK_DOWN, true)),
        "ArrowLeft" => Some((VK_LEFT, true)),
        "ArrowRight" => Some((VK_RIGHT, true)),
        "Insert" => Some((VK_INSERT, true)),
        "Delete" => Some((VK_DELETE, true)),
        "Home" => Some((VK_HOME, true)),
        "End" => Some((VK_END, true)),
        "PageUp" => Some((VK_PRIOR, true)),
        "PageDown" => Some((VK_NEXT, true)),
        "Minus" => Some((VK_OEM_MINUS, false)),
        "Equal" => Some((VK_OEM_PLUS, false)),
        "BracketLeft" => Some((VK_OEM_4, false)),
        "BracketRight" => Some((VK_OEM_6, false)),
        "Backslash" => Some((VK_OEM_5, false)),
        "Semicolon" => Some((VK_OEM_1, false)),
        "Quote" => Some((VK_OEM_7, false)),
        "Backquote" => Some((VK_OEM_3, false)),
        "Comma" => Some((VK_OEM_COMMA, false)),
        "Period" => Some((VK_OEM_PERIOD, false)),
        "Slash" => Some((VK_OEM_2, false)),
        _ => None,
    }
}

/// Injeta um pacote `WirePacket` no Windows via `SendInput`.
/// Retorna `false` caso o ponto caia sobre a propria janela do Go Live (bloqueado por seguranca).
#[cfg(target_os = "windows")]
pub fn inject_wire_packet(pkt: &WirePacket, allow_keyboard: bool) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
        MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
        MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
        MOUSEEVENTF_XUP, MOUSEINPUT,
    };

    match pkt {
        WirePacket::Move { x, y, .. } => {
            if point_hits_own_window(*x, *y) {
                return false;
            }
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: *x as i32,
                        dy: *y as i32,
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            unsafe {
                SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
            }
            true
        }
        WirePacket::Relative { dx, dy } => {
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: *dx as i32,
                        dy: *dy as i32,
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_MOVE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            unsafe {
                SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
            }
            true
        }
        WirePacket::Button { button, down, x, y } => {
            if point_hits_own_window(*x, *y) {
                return false;
            }
            let (flag, mdata) = match (button, down) {
                (0, true) => (MOUSEEVENTF_LEFTDOWN, 0u32),
                (0, false) => (MOUSEEVENTF_LEFTUP, 0u32),
                (1, true) => (MOUSEEVENTF_RIGHTDOWN, 0u32),
                (1, false) => (MOUSEEVENTF_RIGHTUP, 0u32),
                (2, true) => (MOUSEEVENTF_MIDDLEDOWN, 0u32),
                (2, false) => (MOUSEEVENTF_MIDDLEUP, 0u32),
                (3, true) => (MOUSEEVENTF_XDOWN, 1u32),
                (3, false) => (MOUSEEVENTF_XUP, 1u32),
                (4, true) => (MOUSEEVENTF_XDOWN, 2u32),
                (4, false) => (MOUSEEVENTF_XUP, 2u32),
                _ => return true,
            };
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: *x as i32,
                        dy: *y as i32,
                        mouseData: mdata,
                        dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | flag,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            unsafe {
                SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
            }
            true
        }
        WirePacket::ButtonHere { button, down } => {
            let (flag, mdata) = match (button, down) {
                (0, true) => (MOUSEEVENTF_LEFTDOWN, 0u32),
                (0, false) => (MOUSEEVENTF_LEFTUP, 0u32),
                (1, true) => (MOUSEEVENTF_RIGHTDOWN, 0u32),
                (1, false) => (MOUSEEVENTF_RIGHTUP, 0u32),
                (2, true) => (MOUSEEVENTF_MIDDLEDOWN, 0u32),
                (2, false) => (MOUSEEVENTF_MIDDLEUP, 0u32),
                (3, true) => (MOUSEEVENTF_XDOWN, 1u32),
                (3, false) => (MOUSEEVENTF_XUP, 1u32),
                (4, true) => (MOUSEEVENTF_XDOWN, 2u32),
                (4, false) => (MOUSEEVENTF_XUP, 2u32),
                _ => return true,
            };
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: mdata,
                        dwFlags: flag,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            unsafe {
                SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
            }
            true
        }
        WirePacket::Wheel { dx, dy } => {
            if *dy != 0 {
                let input = INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx: 0,
                            dy: 0,
                            mouseData: (-*dy) as i32 as u32,
                            dwFlags: MOUSEEVENTF_WHEEL,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };
                unsafe {
                    SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
                }
            }
            if *dx != 0 {
                let input = INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx: 0,
                            dy: 0,
                            mouseData: (*dx) as i32 as u32,
                            dwFlags: MOUSEEVENTF_HWHEEL,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };
                unsafe {
                    SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
                }
            }
            true
        }
        WirePacket::Key { down, code } => {
            if !allow_keyboard {
                return true;
            }
            let Some((vk, extended)) = dom_code_to_vk(code) else {
                return true;
            };
            let mut flags = if *down { 0u32 } else { KEYEVENTF_KEYUP };
            if extended {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            unsafe {
                SendInput(1, &input, std::mem::size_of::<INPUT>() as i32);
            }
            true
        }
        _ => true,
    }
}

#[cfg(not(target_os = "windows"))]
pub fn inject_wire_packet(_pkt: &WirePacket, _allow_keyboard: bool) -> bool {
    true
}

#[cfg(target_os = "windows")]
pub fn is_emergency_stop_pressed() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_MENU,
    };
    unsafe {
        (GetAsyncKeyState(VK_CONTROL as i32) as u16 & 0x8000 != 0)
            && (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000 != 0)
            && (GetAsyncKeyState(VK_ESCAPE as i32) as u16 & 0x8000 != 0)
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_emergency_stop_pressed() -> bool {
    false
}

// --- Transcricao ao vivo (WAV 16 kHz mono -> Groq Whisper API /transcribe) ------------------

/// Empacota amostras mono PCM s16le em 16 kHz num arquivo WAV valido de 44 bytes de header.
pub fn encode_wav_16khz_mono(samples: &[i16]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    out.extend_from_slice(&1u16.to_le_bytes()); // audioFormat = PCM (1)
    out.extend_from_slice(&1u16.to_le_bytes()); // numChannels = 1
    out.extend_from_slice(&16_000u32.to_le_bytes()); // sampleRate = 16000
    out.extend_from_slice(&(16_000u32 * 2).to_le_bytes()); // byteRate
    out.extend_from_slice(&2u16.to_le_bytes()); // blockAlign
    out.extend_from_slice(&16u16.to_le_bytes()); // bitsPerSample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

pub fn post_transcribe_wav(
    token: &str,
    lang: Option<&str>,
    wav_bytes: &[u8],
) -> Result<(Option<String>, String), String> {
    let agent = build_http_agent(Duration::from_secs(20))?;
    let mut url = format!("{}/transcribe", http_base());
    if let Some(l) = lang.map(str::trim).filter(|s| !s.is_empty() && *s != "auto") {
        url.push_str(&format!("?lang={}", l));
    }
    let resp = agent
        .post(&url)
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .set("Content-Type", "audio/wav")
        .send_bytes(wav_bytes);
    match resp {
        Ok(r) => {
            let v: Value = r.into_json().map_err(|e| format!("Resposta Whisper invalida: {e}"))?;
            let det_lang = v.get("language").and_then(Value::as_str).map(str::to_string);
            let mut text = String::new();
            if let Some(segs) = v.get("segments").and_then(Value::as_array) {
                for s in segs {
                    if let Some(part) = s.get("text").and_then(Value::as_str) {
                        if !text.is_empty() {
                            text.push(' ');
                        }
                        text.push_str(part.trim());
                    }
                }
            }
            Ok((det_lang, text.trim().to_string()))
        }
        Err(ureq::Error::Status(code, r)) => {
            let txt = r.into_string().unwrap_or_default();
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                if let Some(err) = v.get("error").and_then(Value::as_str) {
                    return Err(format!("Transcrição HTTP {code}: {err}"));
                }
            }
            Err(format!("Transcrição HTTP {code}"))
        }
        Err(ureq::Error::Transport(t)) => Err(format!("Falha de rede na transcricao: {t}")),
    }
}

pub fn post_translate_texts(
    token: &str,
    texts: &[String],
    to_lang: &str,
) -> Result<Vec<String>, String> {
    let agent = build_http_agent(Duration::from_secs(15))?;
    let url = format!("{}/transcribe/translate", http_base());
    let resp = agent
        .post(&url)
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .send_json(json!({ "texts": texts, "to": to_lang }));
    match resp {
        Ok(r) => {
            let v: Value = r.into_json().map_err(|e| format!("Resposta traducao invalida: {e}"))?;
            let arr = v
                .get("texts")
                .and_then(Value::as_array)
                .ok_or_else(|| "Traducao sem campo texts".to_string())?;
            Ok(arr
                .iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect())
        }
        Err(ureq::Error::Status(code, _)) => Err(format!("Traducao HTTP {code}")),
        Err(ureq::Error::Transport(t)) => Err(format!("Falha de rede: {t}")),
    }
}

pub fn post_transcript_summary(
    token: &str,
    transcript: &str,
    lang: &str,
) -> Result<String, String> {
    let agent = build_http_agent(Duration::from_secs(25))?;
    let url = format!("{}/transcribe/summary", http_base());
    let resp = agent
        .post(&url)
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .send_json(json!({
            "transcript": transcript.chars().take(160_000).collect::<String>(),
            "language": lang,
        }));
    match resp {
        Ok(r) => {
            let mut body_s = String::new();
            let _ = r.into_reader().take(256 * 1024).read_to_string(&mut body_s);
            let v: Value = serde_json::from_str(&body_s)
                .map_err(|e| format!("Resposta resumo invalida: {e}"))?;
            Ok(v.get("summary")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string())
        }
        Err(ureq::Error::Status(code, r)) => {
            let txt = r.into_string().unwrap_or_default();
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                if let Some(err) = v.get("error").and_then(Value::as_str) {
                    return Err(format!("Resumo HTTP {code}: {err}"));
                }
            }
            Err(format!("Resumo HTTP {code}"))
        }
        Err(ureq::Error::Transport(t)) => Err(format!("Falha de rede: {t}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_official_ws_payloads() {
        let req = ws_remote_request("peer-9");
        assert_eq!(req["type"], "remote-control-request");
        assert_eq!(req["to"], "peer-9");

        let line = ws_live_transcript_line("me", "l1", "ola", Some("pt"), 2500);
        assert_eq!(line["type"], "live-transcript");
        assert_eq!(line["kind"], "line");
        assert_eq!(line["speaker"], "voice:me");
        assert_eq!(line["text"], "ola");
        assert_eq!(line["durMs"], 2500);
    }

    #[test]
    fn roundtrips_binary_wire_packets() {
        let packets = vec![
            WirePacket::Move { seq: 42, x: 32768, y: 12345 },
            WirePacket::Button { button: 2, down: true, x: 100, y: 200 },
            WirePacket::Wheel { dx: -120, dy: 240 },
            WirePacket::Key { down: true, code: "KeyA".into() },
            WirePacket::Ping { stamp: 0x1234_5678 },
            WirePacket::Pong { stamp: 0x1234_5678 },
            WirePacket::Ready,
            WirePacket::Perms { bits: PERM_MOUSE | PERM_KEYBOARD },
            WirePacket::Pointer { in_pic: true },
            WirePacket::Bye,
        ];
        for p in packets {
            let enc = p.encode();
            let dec = WirePacket::decode(&enc).expect("valid wire packet");
            assert_eq!(dec, p);
        }
        assert!(seq_newer(10, 9));
        assert!(seq_newer(1, u16::MAX));
        assert!(!seq_newer(9, 10));
    }

    #[test]
    fn encodes_valid_16khz_mono_wav_header() {
        let wav = encode_wav_16khz_mono(&[100, -100, 0, 50]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u16::from_le_bytes([wav[20], wav[21]]), 1);
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 1);
        assert_eq!(u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]), 16_000);
        assert_eq!(wav.len(), 44 + 8);
    }

    #[test]
    fn caption_languages_and_exporters_work() {
        assert_eq!(OFFICIAL_CAPTION_LANGS.len(), 19);
        assert_eq!(caption_lang_label("pt"), "Português");
        assert_eq!(caption_lang_label("ja"), "Japonês");
        let lines = vec![TranscriptLine {
            line_id: "l1".into(),
            speaker: "Ana".into(),
            text: "Hello".into(),
            translated: Some("Olá".into()),
            lang: Some("en".into()),
            ts_ms: 1_000,
            dur_ms: 2_000,
        }];
        let srt = format_transcript_srt(&lines, false);
        assert!(srt.contains("00:00:00,000 --> 00:00:02,000"));
        assert!(srt.contains("Ana: Olá"));
        let vtt = format_transcript_vtt(&lines, true);
        assert!(vtt.starts_with("WEBVTT"));
        assert!(vtt.contains("<v Ana>Hello (Olá)</v>"));
        let md = format_transcript_md(&lines, Some("Resumo teste"), true);
        assert!(md.contains("## Resumo"));
        assert!(md.contains("Ana:** Hello (Olá)"));
    }
}
