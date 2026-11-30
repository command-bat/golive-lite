//! Camada de rede do modulo "Chat Avancado" (`mod_chat_avancado`):
//! busca de GIFs (Giphy via Go Live), emojis personalizados, upload de imagens/anexos
//! e visualizacao unica (`view-once`).

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::net::auth::build_http_agent;
use crate::net::http_client::http_base;
use crate::net::protocol::ChatReplyTo;

const BLOCKED_EXTENSIONS: &[&str] = &[
    "exe", "msi", "dll", "bat", "cmd", "com", "scr", "cpl", "pif", "hta", "vbs", "vbe", "jse",
    "wsf", "wsh", "msc", "reg", "lnk", "sys", "drv", "ps1", "apk", "xpi",
];

pub const MAX_INLINE_IMAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_INLINE_IMAGES_PER_MSG: usize = 3;
pub const MAX_ATTACHMENTS_PER_MSG: usize = 5;
pub const MAX_UPLOAD_FILE_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GifResult {
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub preview_url: String,
    pub url: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomEmojiInfo {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub animated: bool,
    #[serde(default)]
    pub url: String,
    #[serde(default = "default_true")]
    pub usable: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct CustomEmojiSource {
    pub key: String,
    pub kind: String,
    pub name: String,
    pub here: bool,
    pub emojis: Vec<CustomEmojiInfo>,
}

#[derive(Debug, Clone, Default)]
pub struct CustomEmojiSet {
    pub available: bool,
    pub sources: Vec<CustomEmojiSource>,
    pub can_custom: bool,
    pub can_external: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PickerAnswer {
    #[serde(default)]
    available: bool,
    #[serde(default)]
    group: Option<PickerHereGroup>,
    #[serde(default)]
    mine: Vec<CustomEmojiInfo>,
    #[serde(default)]
    others: Vec<PickerOtherGroup>,
    #[serde(default)]
    can: PickerCan,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PickerHereGroup {
    id: String,
    name: String,
    #[serde(default)]
    emojis: Vec<CustomEmojiInfo>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PickerOtherGroup {
    group: PickerOtherGroupMeta,
    #[serde(default)]
    emojis: Vec<CustomEmojiInfo>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PickerOtherGroupMeta {
    id: String,
    name: String,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct PickerCan {
    #[serde(default)]
    custom: bool,
    #[serde(default)]
    external: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewOnceStatus {
    #[serde(default)]
    pub available: bool,
    #[serde(default)]
    pub views: u32,
    #[serde(default)]
    pub viewed_by_me: bool,
    #[serde(default)]
    pub mine: bool,
}

#[derive(Debug, Clone)]
pub struct ViewOnceOpened {
    pub mime_type: String,
    pub bytes: Vec<u8>,
    pub watermark: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingUploadItem {
    pub path: PathBuf,
    pub name: String,
    pub mime: String,
    pub view_once: bool,
    pub watermark: bool,
}

pub fn percent_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for &b in raw.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub fn encode_base64(input: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    let mut i = 0usize;
    while i < input.len() {
        let b0 = input[i] as u32;
        let has1 = i + 1 < input.len();
        let has2 = i + 2 < input.len();
        let b1 = if has1 { input[i + 1] as u32 } else { 0 };
        let b2 = if has2 { input[i + 2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TBL[((n >> 18) & 63) as usize] as char);
        out.push(TBL[((n >> 12) & 63) as usize] as char);
        out.push(if has1 { TBL[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if has2 { TBL[(n & 63) as usize] as char } else { '=' });
        i += 3;
    }
    out
}

pub fn is_blocked_filename(name: &str) -> bool {
    let ext = file_extension_upper(name).to_ascii_lowercase();
    !ext.is_empty() && BLOCKED_EXTENSIONS.contains(&ext.as_str())
}

pub fn file_extension_upper(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, ext)) if !ext.is_empty() && ext.len() <= 10 && ext.chars().all(|c| c.is_ascii_alphanumeric()) => {
            ext.to_ascii_uppercase()
        }
        _ => String::new(),
    }
}

pub fn guess_mime_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "zip" => "application/zip",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

pub fn is_inline_image_mime(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    )
}

pub fn is_view_once_mime(mime: &str) -> bool {
    mime.starts_with("image/") || mime.starts_with("video/") || mime.starts_with("audio/")
}

pub fn format_bytes_pt(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{} B", bytes);
    }
    let units = ["KB", "MB", "GB"];
    let mut val = bytes as f64 / 1024.0;
    let mut idx = 0usize;
    while val >= 1024.0 && idx + 1 < units.len() {
        val /= 1024.0;
        idx += 1;
    }
    if val < 10.0 {
        format!("{:.1} {}", val, units[idx]).replace('.', ",")
    } else {
        format!("{:.0} {}", val, units[idx])
    }
}

pub fn custom_emoji_url(id: &str) -> String {
    format!("{}/emojis/{}", http_base(), percent_encode(id))
}

/// Extrai os IDs de tokens Discord-like `<:nome:id>` e `<a:nome:id>` presentes no texto.
pub fn extract_custom_emoji_ids(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let start = if text[i..].starts_with("<a:") {
                Some(i + 3)
            } else if text[i..].starts_with("<:") {
                Some(i + 2)
            } else {
                None
            };
            if let Some(name_start) = start {
                if let Some(colon_rel) = text[name_start..].find(':') {
                    let name = &text[name_start..name_start + colon_rel];
                    let id_start = name_start + colon_rel + 1;
                    if let Some(end_rel) = text[id_start..].find('>') {
                        let id = &text[id_start..id_start + end_rel];
                        if !name.is_empty()
                            && name.len() <= 32
                            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                            && !id.is_empty()
                            && id.len() <= 40
                            && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                        {
                            if !out.iter().any(|existing| existing == id) {
                                out.push(id.to_string());
                            }
                            i = id_start + end_rel + 1;
                            continue;
                        }
                    }
                }
            }
        }
        let ch_len = text[i..].chars().next().map(char::len_utf8).unwrap_or(1);
        i += ch_len;
    }
    out
}

fn read_ureq_error(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(code, resp) => {
            if let Ok(v) = resp.into_json::<Value>() {
                if let Some(msg) = v.get("error").and_then(Value::as_str) {
                    return msg.to_string();
                }
            }
            format!("HTTP {}", code)
        }
        ureq::Error::Transport(t) => format!("Falha de rede: {}", t),
    }
}

pub fn fetch_gifs(query: &str) -> Result<Vec<GifResult>, String> {
    let agent = build_http_agent(Duration::from_secs(9))?;
    let q = query.trim();
    let url = format!(
        "https://golive.nemtudo.me/api/giphy/search?q={}",
        percent_encode(q)
    );
    let resp = agent
        .get(&url)
        .set("Accept", "application/json")
        .call()
        .map_err(read_ureq_error)?;
    let val: Value = resp
        .into_json()
        .map_err(|e| format!("Resposta GIF invalida: {}", e))?;
    let list = val
        .get("results")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    serde_json::from_value::<Vec<GifResult>>(list)
        .map_err(|e| format!("Erro ao ler GIFs: {}", e))
}

pub fn fetch_custom_emojis(token: &str, room_handle: &str) -> Result<CustomEmojiSet, String> {
    let agent = build_http_agent(Duration::from_secs(9))?;
    let url = format!(
        "{}/emojis/picker?room={}",
        http_base(),
        percent_encode(room_handle.trim())
    );
    let resp = agent
        .get(&url)
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .call()
        .map_err(read_ureq_error)?;
    let ans: PickerAnswer = resp
        .into_json()
        .map_err(|e| format!("Resposta de emojis invalida: {}", e))?;

    let mut sources = Vec::new();
    if let Some(g) = ans.group {
        if !g.emojis.is_empty() {
            sources.push(CustomEmojiSource {
                key: format!("group:{}", g.id),
                kind: "group".to_string(),
                name: g.name,
                here: true,
                emojis: g.emojis,
            });
        }
    }
    if !ans.mine.is_empty() {
        sources.push(CustomEmojiSource {
            key: "mine".to_string(),
            kind: "mine".to_string(),
            name: "Seus emojis".to_string(),
            here: false,
            emojis: ans.mine,
        });
    }
    for other in ans.others {
        if !other.emojis.is_empty() {
            sources.push(CustomEmojiSource {
                key: format!("group:{}", other.group.id),
                kind: "group".to_string(),
                name: other.group.name,
                here: false,
                emojis: other.emojis,
            });
        }
    }
    Ok(CustomEmojiSet {
        available: ans.available,
        sources,
        can_custom: ans.can.custom,
        can_external: ans.can.external,
    })
}

pub fn upload_and_send_room_media(
    token: &str,
    room_handle: &str,
    client_id: &str,
    text: &str,
    items: Vec<PendingUploadItem>,
    reply_to: Option<ChatReplyTo>,
) -> Result<(), String> {
    if items.is_empty() {
        return Err("Nenhum arquivo selecionado.".to_string());
    }
    if client_id.trim().is_empty() {
        return Err("Conexao com a sala ainda nao concluida.".to_string());
    }
    let tok = token.trim();
    if tok.is_empty() {
        return Err("Entre em uma conta ou reconecte para enviar midia.".to_string());
    }

    let agent = build_http_agent(Duration::from_secs(45))?;
    let base = http_base();

    let mut inline_images: Vec<String> = Vec::new();
    let mut receipt_tokens: Vec<String> = Vec::new();

    for item in items {
        if is_blocked_filename(&item.name) {
            return Err(format!("Tipo de arquivo bloqueado por seguranca: {}", item.name));
        }
        let meta = fs::metadata(&item.path)
            .map_err(|e| format!("Falha ao acessar {}: {}", item.name, e))?;
        if meta.len() == 0 {
            return Err(format!("Arquivo vazio: {}", item.name));
        }
        if meta.len() > MAX_UPLOAD_FILE_BYTES {
            return Err(format!("Arquivo muito grande (max 50 MB): {}", item.name));
        }

        let data = fs::read(&item.path)
            .map_err(|e| format!("Falha ao ler {}: {}", item.name, e))?;

        let send_inline_image = !item.view_once
            && is_inline_image_mime(&item.mime)
            && inline_images.len() < MAX_INLINE_IMAGES_PER_MSG
            && data.len() <= MAX_INLINE_IMAGE_BYTES;

        if send_inline_image {
            inline_images.push(format!("data:{};base64,{}", item.mime, encode_base64(&data)));
            continue;
        }

        if receipt_tokens.len() >= MAX_ATTACHMENTS_PER_MSG {
            return Err(format!("Maximo de {} anexos por mensagem.", MAX_ATTACHMENTS_PER_MSG));
        }

        let mut upload_url = format!(
            "{}/uploads?name={}&type={}&for=chat",
            base,
            percent_encode(&item.name),
            percent_encode(&item.mime)
        );
        if item.view_once {
            upload_url.push_str("&viewOnce=1");
            if !item.watermark {
                upload_url.push_str("&watermark=0");
            }
        }
        let resp = agent
            .post(&upload_url)
            .set("Authorization", &format!("Bearer {}", tok))
            .set("Content-Type", "application/octet-stream")
            .send_bytes(&data)
            .map_err(read_ureq_error)?;
        let val: Value = resp
            .into_json()
            .map_err(|e| format!("Resposta invalida do upload: {}", e))?;
        let receipt = val
            .get("token")
            .and_then(Value::as_str)
            .ok_or_else(|| "Servidor nao retornou recibo do anexo.".to_string())?;
        receipt_tokens.push(receipt.to_string());
    }

    let post_url = format!("{}/rooms/{}/chat/images", base, percent_encode(room_handle.trim()));
    let mut body = json!({
        "clientId": client_id,
        "text": text.trim(),
        "images": inline_images,
        "attachments": receipt_tokens,
    });
    if let Some(rt) = reply_to {
        if let Ok(v) = serde_json::to_value(rt) {
            body["replyTo"] = v;
        }
    }

    agent
        .post(&post_url)
        .set("Authorization", &format!("Bearer {}", tok))
        .send_json(body)
        .map_err(read_ureq_error)?;
    Ok(())
}

pub fn fetch_view_once_status(token: &str, id: &str) -> Result<ViewOnceStatus, String> {
    let agent = build_http_agent(Duration::from_secs(9))?;
    let url = format!("{}/view-once/{}", http_base(), percent_encode(id));
    let resp = agent
        .get(&url)
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .call()
        .map_err(read_ureq_error)?;
    resp.into_json::<ViewOnceStatus>()
        .map_err(|e| format!("Erro ao consultar midia unica: {}", e))
}

pub fn open_view_once(token: &str, id: &str) -> Result<ViewOnceOpened, String> {
    let agent = build_http_agent(Duration::from_secs(25))?;
    let url = format!("{}/view-once/{}/open", http_base(), percent_encode(id));
    let resp = agent
        .post(&url)
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .call()
        .map_err(read_ureq_error)?;
    let mime_type = resp
        .header("Content-Type")
        .unwrap_or("application/octet-stream")
        .to_string();
    let watermark = resp.header("X-View-Once-Watermark").unwrap_or("1") != "0";
    let mut reader = resp.into_reader().take(55 * 1024 * 1024);
    let mut bytes = Vec::new();
    reader
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Falha ao baixar midia unica: {}", e))?;
    Ok(ViewOnceOpened {
        mime_type,
        bytes,
        watermark,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_custom_emoji_ids_cleanly() {
        let text = "oi <:kekw:abc_123> e <a:dance:gif-99> <:kekw:abc_123> <:bad!:1>";
        assert_eq!(
            extract_custom_emoji_ids(text),
            vec!["abc_123".to_string(), "gif-99".to_string()]
        );
    }

    #[test]
    fn encodes_base64_and_percent() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(percent_encode("ola mundo!"), "ola%20mundo%21");
    }

    #[test]
    fn classifies_mimes_and_formats_sizes() {
        assert_eq!(guess_mime_type(Path::new("foto.PNG")), "image/png");
        assert_eq!(guess_mime_type(Path::new("clipe.mp4")), "video/mp4");
        assert!(is_inline_image_mime("image/webp"));
        assert!(!is_inline_image_mime("application/pdf"));
        assert!(is_view_once_mime("video/mp4"));
        assert!(!is_view_once_mime("application/pdf"));
        assert!(is_blocked_filename("malware.exe"));
        assert!(!is_blocked_filename("foto.jpg"));
        assert_eq!(format_bytes_pt(800), "800 B");
        assert_eq!(format_bytes_pt(1536), "1,5 KB");
        assert_eq!(file_extension_upper("arquivo.pdf"), "PDF");
    }
}
