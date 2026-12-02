//! Assinatura HMAC-SHA256 e comandos WS para Modo Streamer / Fonte OBS (`mod_modo_streamer`).

use serde_json::{json, Value};

use crate::net::http_client::url_encode_component;
use crate::net::updater::sha256_bytes;

const OBS_TOKEN_SECRET: &[u8] = b"golive-obs-secure-token-secret-key-2026";
const TOKEN_TTL_SECS: u64 = 7 * 24 * 3600;

fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut k_block = [0u8; 64];
    if key.len() > 64 {
        let h = sha256_bytes(key);
        k_block[..32].copy_from_slice(&h);
    } else {
        k_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = Vec::with_capacity(64 + msg.len());
    let mut opad = Vec::with_capacity(64 + 32);
    for &b in &k_block {
        ipad.push(b ^ 0x36);
        opad.push(b ^ 0x5c);
    }
    ipad.extend_from_slice(msg);
    let inner = sha256_bytes(&ipad);
    opad.extend_from_slice(&inner);
    sha256_bytes(&opad)
}

fn b64url_nopad(data: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((data.len() * 4 + 2) / 3);
    let mut i = 0;
    while i < data.len() {
        let b0 = data[i];
        let b1 = if i + 1 < data.len() { data[i + 1] } else { 0 };
        let b2 = if i + 2 < data.len() { data[i + 2] } else { 0 };
        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(TBL[((n >> 18) & 63) as usize] as char);
        out.push(TBL[((n >> 12) & 63) as usize] as char);
        if i + 1 < data.len() {
            out.push(TBL[((n >> 6) & 63) as usize] as char);
        }
        if i + 2 < data.len() {
            out.push(TBL[(n & 63) as usize] as char);
        }
        i += 3;
    }
    out
}

pub fn mint_obs_token(room: &str, export_id: &str, author_id: &str, author_name: &str) -> String {
    let now_s = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(1_700_000_000);
    let payload = json!({
        "room": room.trim().to_ascii_lowercase(),
        "target": export_id,
        "authorId": author_id,
        "authorName": author_name,
        "iat": now_s,
        "exp": now_s + TOKEN_TTL_SECS,
    });
    let payload_b64 = b64url_nopad(payload.to_string().as_bytes());
    let sig = hmac_sha256(OBS_TOKEN_SECRET, payload_b64.as_bytes());
    let sig_b64 = b64url_nopad(&sig);
    format!("{payload_b64}.{sig_b64}")
}

pub fn build_authenticated_obs_url(
    room: &str,
    export_id: &str,
    author_id: &str,
    author_name: &str,
) -> String {
    let tok = mint_obs_token(room, export_id, author_id, author_name);
    format!(
        "https://golive.nemtudo.me/stream/{}/{}?token={}",
        url_encode_component(room),
        url_encode_component(export_id),
        url_encode_component(&tok)
    )
}

pub fn ws_streamer_mode(enabled: bool) -> Value {
    json!({
        "type": "streamer-mode",
        "enabled": enabled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obs_token_format_and_url() {
        let tok = mint_obs_token("MinhaSala", "screen:peer1", "u123", "Gui");
        let parts: Vec<&str> = tok.split('.').collect();
        assert_eq!(parts.len(), 2);
        assert!(!parts[0].contains('=') && !parts[1].contains('='));
        assert!(parts[1].len() >= 42);
        let url = build_authenticated_obs_url("MinhaSala", "screen:peer1", "u123", "Gui");
        assert!(url.starts_with("https://golive.nemtudo.me/stream/MinhaSala/"));
        assert!(url.contains("?token="));
    }
}
