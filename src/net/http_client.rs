//! Cliente HTTP JSON leve e compartilhado pelos modulos opcionais.
//! Nenhuma alocacao ou thread permanente: usado sob demanda por evento de UI.

use std::time::Duration;

use serde_json::Value;

use crate::config::signaling_ws_url;
use crate::net::auth::build_http_agent;
use crate::net::protocol::signaling_http_base;

pub fn http_base() -> String {
    signaling_http_base(&signaling_ws_url())
}

pub fn request_json(
    method: &str,
    path_and_query: &str,
    token: Option<&str>,
    body: Option<&Value>,
) -> Result<Value, String> {
    let url = if path_and_query.starts_with("http://") || path_and_query.starts_with("https://") {
        path_and_query.to_string()
    } else {
        format!("{}{}", http_base(), path_and_query)
    };
    let agent = build_http_agent(Duration::from_secs(10))?;
    let mut req = match method {
        "POST" => agent.post(&url),
        "PUT" => agent.put(&url),
        "PATCH" => agent.request("PATCH", &url),
        "DELETE" => agent.delete(&url),
        _ => agent.get(&url),
    };
    req = req.set("Accept-Language", "pt-BR");
    if let Some(t) = token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {t}"));
    }

    let resp = match body {
        Some(v) => req.send_json(v.clone()),
        None => req.call(),
    };

    match resp {
        Ok(r) => r
            .into_json::<Value>()
            .or_else(|_| Ok(Value::Object(Default::default()))),
        Err(ureq::Error::Status(code, r)) => {
            let txt = r.into_string().unwrap_or_default();
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                if let Some(msg) = v.get("error").and_then(|e| e.as_str()) {
                    return Err(msg.to_string());
                }
            }
            Err(format!("Erro HTTP {code}"))
        }
        Err(e) => Err(format!("Sem conexao com o servidor ({e})")),
    }
}

/// `POST` de bytes crus (`application/octet-stream`), como o upload de arquivos do chat
/// (`/uploads?name=&type=&for=`). Prazo maior: um arquivo grande demora.
pub fn post_bytes(path_and_query: &str, token: &str, bytes: &[u8]) -> Result<Value, String> {
    let url = format!("{}{}", http_base(), path_and_query);
    let agent = build_http_agent(Duration::from_secs(300))?;
    let resp = agent
        .post(&url)
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .set("Content-Type", "application/octet-stream")
        .set("Accept-Language", "pt-BR")
        .send_bytes(bytes);
    match resp {
        Ok(r) => r.into_json::<Value>().map_err(|e| e.to_string()),
        Err(ureq::Error::Status(code, r)) => {
            let txt = r.into_string().unwrap_or_default();
            serde_json::from_str::<Value>(&txt)
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
                .map_or_else(|| Err(format!("Erro HTTP {code}")), Err)
        }
        Err(e) => Err(format!("Sem conexao com o servidor ({e})")),
    }
}

pub fn url_encode_component(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes()).collect()
}

/// Decodifica string base64 padrao ou URL-safe (com ou sem data URL prefix) sem crates extras.
pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let raw = input
        .split_once(",")
        .map(|(_, b)| b)
        .unwrap_or(input)
        .trim();
    let mut out = Vec::with_capacity((raw.len() * 3) / 4);
    let mut acc: u32 = 0;
    let mut bits: u8 = 0;
    for b in raw.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err("Base64 invalido".to_string()),
        };
        acc = (acc << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}
