use serde::Deserialize;
use std::sync::Arc;
use std::time::Duration;

use crate::net::protocol::{
    is_safe_http_url, signaling_http_base, IceServerConfig, PartnerCardData, SiteStatus,
};

pub const SITE_STATUS_URL: &str = "https://bin.nemtudo.me/raw/golive-status";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    pub id: String,
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub points: u64,
    #[serde(default)]
    pub equipped_name_color: Option<String>,
    #[serde(default)]
    pub equipped_profile_color: Option<String>,
    #[serde(default)]
    pub equipped_avatar_decoration: Option<String>,
    #[serde(default)]
    pub room_theme_id: Option<String>,
    #[serde(default)]
    pub profile_theme: Option<serde_json::Value>,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(default)]
    pub banner_url: Option<String>,
    #[serde(default)]
    pub call_seconds: u64,
    #[serde(default)]
    pub mic_seconds: u64,
    #[serde(default)]
    pub share_seconds: u64,
    #[serde(default)]
    pub profile_links: Vec<crate::net::protocol::ProfileLink>,
    #[serde(default)]
    pub pronouns: Option<String>,
    #[serde(default)]
    pub badges: Vec<String>,
    #[serde(default)]
    pub profile_song: Option<serde_json::Value>,
    #[serde(default)]
    pub profile_group_id: Option<String>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub bot: bool,
}

#[cfg(feature = "mod_perfil")]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileBadgeInfo {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub icon_url: Option<String>,
}

#[cfg(feature = "mod_perfil")]
#[derive(Debug, Clone)]
pub struct ProfileGroupSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub member_count: u64,
    pub member: bool,
}

#[cfg(feature = "mod_perfil")]
#[derive(Debug, Clone)]
pub struct ProfileComment {
    pub id: String,
    pub author_id: String,
    pub author_name: String,
    pub author_username: String,
    pub author_avatar: Option<String>,
    pub text: String,
    pub created_at: u64,
    pub likes: usize,
    pub liked_by_me: bool,
}

#[cfg(feature = "mod_perfil")]
#[derive(Debug, Clone)]
pub struct UserProfileData {
    pub account: AccountInfo,
    pub live_room: Option<(String, u64)>,
    pub group_count: Option<u64>,
    pub profile_group: Option<ProfileGroupSummary>,
    pub comments: Vec<ProfileComment>,
}

#[cfg(feature = "mod_perfil")]
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserProfileLiveRaw {
    room: String,
    people_count: u64,
}

#[cfg(feature = "mod_perfil")]
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserProfileResponse {
    account: AccountInfo,
    #[serde(default)]
    live: Option<UserProfileLiveRaw>,
    #[serde(default)]
    group_count: Option<u64>,
    #[serde(default)]
    profile_group: Option<serde_json::Value>,
    #[serde(default)]
    comments: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct AuthResponse {
    token: String,
    account: AccountInfo,
}

#[derive(Debug, Deserialize)]
struct MeResponse {
    account: AccountInfo,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IceServersResponse {
    #[serde(default)]
    ice_servers: Vec<IceServerConfig>,
    #[serde(default)]
    locked: bool,
    #[serde(default)]
    own: Option<OwnIceWrapper>,
    #[serde(default)]
    audio: Option<AudioIceWrapper>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnIceWrapper {
    #[serde(default)]
    ice_servers: Vec<IceServerConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AudioIceWrapper {
    #[serde(default)]
    own: Option<OwnIceWrapper>,
}

/// Constroi agente HTTP ureq com backend TLS nativo do sistema operacional (Schannel no Windows).
pub fn build_http_agent(timeout: Duration) -> Result<ureq::Agent, String> {
    let tls = native_tls::TlsConnector::new()
        .map_err(|e| format!("Falha ao inicializar TLS nativo: {}", e))?;
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .user_agent(&crate::config::desktop_user_agent())
        .timeout(timeout)
        .build())
}

pub fn login_account(
    ws_url: &str,
    username: &str,
    password: &str,
) -> Result<(String, AccountInfo), String> {
    let base = signaling_http_base(ws_url);
    let url = format!("{}/auth/login", base);
    let agent = build_http_agent(Duration::from_secs(10))?;
    let resp = agent
        .post(&url)
        .set("Accept-Language", "pt-BR")
        .send_json(ureq::json!({
            "username": username.trim(),
            "password": password,
            "turnstileToken": null
        }))
        .map_err(|e| match e {
            ureq::Error::Status(_, r) => {
                if let Ok(v) = r.into_json::<serde_json::Value>() {
                    v.get("error")
                        .and_then(|s| s.as_str())
                        .unwrap_or("Usuario ou senha invalidos.")
                        .to_string()
                } else {
                    "Usuario ou senha invalidos.".to_string()
                }
            }
            ureq::Error::Transport(t) => format!("Erro de rede: {}", t),
        })?;

    let data: AuthResponse = resp
        .into_json()
        .map_err(|e| format!("Resposta invalida: {}", e))?;
    Ok((data.token, data.account))
}

/// Cria a conta (mesmo `POST /auth/register` do `CreateAccountForm` do site). Sem token do
/// Turnstile, como o login: a API so cobra o captcha quando `TURNSTILE_ENFORCE` esta ligado.
pub fn register_account(
    ws_url: &str,
    username: &str,
    display_name: &str,
    password: &str,
    email: &str,
) -> Result<(String, AccountInfo), String> {
    let base = signaling_http_base(ws_url);
    let url = format!("{}/auth/register", base);
    let agent = build_http_agent(Duration::from_secs(12))?;
    let resp = agent
        .post(&url)
        .set("Accept-Language", "pt-BR")
        .send_json(ureq::json!({
            "username": username.trim(),
            "displayName": display_name.trim(),
            "password": password,
            "email": email.trim().to_lowercase(),
            "turnstileToken": null
        }))
        .map_err(|e| match e {
            ureq::Error::Status(_, r) => r
                .into_json::<serde_json::Value>()
                .ok()
                .and_then(|v| v.get("error").and_then(|s| s.as_str()).map(register_error_pt))
                .unwrap_or_else(|| "Falha ao criar conta.".to_string()),
            ureq::Error::Transport(t) => format!("Erro de rede: {}", t),
        })?;
    let data: AuthResponse = resp
        .into_json()
        .map_err(|e| format!("Resposta invalida: {}", e))?;
    Ok((data.token, data.account))
}

/// As mensagens da API vem em ingles; as conhecidas viram o texto do site em pt.
fn register_error_pt(raw: &str) -> String {
    let l = raw.to_ascii_lowercase();
    let pt = if l.contains("invalid username") {
        "Usuário deve ter 3 a 20 letras, números ou _."
    } else if l.contains("display name") {
        "Escolha um nome de exibição."
    } else if l.contains("password must") {
        "Senha deve ter ao menos 6 caracteres."
    } else if l.contains("email is already") {
        "Esse e-mail já está em uso."
    } else if l.contains("valid email") {
        "Informe um e-mail válido."
    } else if l.contains("username") && (l.contains("taken") || l.contains("in use") || l.contains("exists")) {
        "Esse usuário já está em uso."
    } else if l.contains("security check") {
        "Não foi possível concluir a verificação de segurança. Tente de novo em instantes."
    } else {
        return raw.to_string();
    };
    pt.to_string()
}

/// `GET /auth/username-available`: `Some((valido, livre))`, ou `None` se nao deu para saber.
pub fn check_username_available(ws_url: &str, username: &str) -> Option<(bool, bool)> {
    #[derive(Deserialize)]
    struct Check {
        #[serde(default)]
        valid: bool,
        #[serde(default)]
        available: bool,
    }
    let base = signaling_http_base(ws_url);
    let agent = build_http_agent(Duration::from_secs(6)).ok()?;
    let c: Check = agent
        .get(&format!("{}/auth/username-available", base))
        .query("username", username.trim())
        .call()
        .ok()?
        .into_json()
        .ok()?;
    Some((c.valid, c.available))
}

pub fn fetch_me(ws_url: &str, token: &str) -> Result<AccountInfo, String> {
    let base = signaling_http_base(ws_url);
    let url = format!("{}/auth/me", base);
    let agent = build_http_agent(Duration::from_secs(8))?;
    let resp = agent
        .get(&url)
        .set("Authorization", &format!("Bearer {}", token))
        .call()
        .map_err(|e| format!("Sessao expirada ou indisponivel: {}", e))?;

    let data: MeResponse = resp
        .into_json()
        .map_err(|e| format!("Resposta invalida: {}", e))?;
    Ok(data.account)
}

#[cfg(feature = "mod_perfil")]
fn parse_comment_value(v: &serde_json::Value) -> Option<ProfileComment> {
    let id = v.get("id").and_then(|x| x.as_str())?.to_string();
    let author = v.get("author");
    let author_id = v
        .get("authorId")
        .or_else(|| author.and_then(|a| a.get("id")))
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();
    let author_name = author
        .and_then(|a| a.get("displayName").or_else(|| a.get("username")))
        .or_else(|| v.get("authorName"))
        .and_then(|x| x.as_str())
        .unwrap_or("Usuário")
        .to_string();
    let author_username = author
        .and_then(|a| a.get("username"))
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();
    let author_avatar = author
        .and_then(|a| a.get("avatarUrl"))
        .and_then(|x| x.as_str())
        .map(str::to_string);
    let text = v
        .get("text")
        .or_else(|| v.get("content"))
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_string();
    let created_at = v
        .get("createdAt")
        .or_else(|| v.get("ts"))
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let likes = v
        .get("reactions")
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .map(|item| {
                    item.get("count")
                        .and_then(|c| c.as_u64())
                        .or_else(|| item.get("users").and_then(|u| u.as_array()).map(|u| u.len() as u64))
                        .unwrap_or(0) as usize
                })
                .sum()
        })
        .or_else(|| v.get("likes").and_then(|x| x.as_u64()).map(|n| n as usize))
        .unwrap_or(0);
    let liked_by_me = v
        .get("likedByMe")
        .and_then(|x| x.as_bool())
        .or_else(|| {
            v.get("reactions")
                .and_then(|r| r.as_array())
                .map(|arr| arr.iter().any(|item| item.get("me").and_then(|m| m.as_bool()) == Some(true)))
        })
        .unwrap_or(false);
    Some(ProfileComment {
        id,
        author_id,
        author_name,
        author_username,
        author_avatar,
        text,
        created_at,
        likes,
        liked_by_me,
    })
}

#[cfg(feature = "mod_perfil")]
fn extract_profile_comments(raw: Option<&serde_json::Value>) -> Vec<ProfileComment> {
    match raw {
        Some(serde_json::Value::Array(arr)) => arr.iter().filter_map(parse_comment_value).collect(),
        Some(serde_json::Value::Object(map)) => map
            .get("comments")
            .or_else(|| map.get("items"))
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(parse_comment_value).collect())
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

#[cfg(feature = "mod_perfil")]
pub fn fetch_user_profile(
    ws_url: &str,
    user_id: &str,
    token: Option<&str>,
) -> Result<UserProfileData, String> {
    let base = signaling_http_base(ws_url);
    let url = format!("{}/users/{}?with=comments", base, encode_query_component(user_id.trim()));
    let agent = build_http_agent(Duration::from_secs(8))?;
    let mut req = agent.get(&url);
    if let Some(tok) = token {
        if !tok.trim().is_empty() {
            req = req.set("Authorization", &format!("Bearer {}", tok));
        }
    }
    let resp = req
        .call()
        .map_err(|e| format!("Perfil indisponivel: {}", e))?;
    let parsed: UserProfileResponse = resp
        .into_json()
        .map_err(|e| format!("Resposta de perfil invalida: {}", e))?;
    let profile_group = parsed.profile_group.and_then(|g| {
        let id = g.get("id").and_then(|x| x.as_str())?.to_string();
        Some(ProfileGroupSummary {
            id,
            name: g.get("name").and_then(|x| x.as_str()).unwrap_or("Grupo").to_string(),
            description: g.get("description").and_then(|x| x.as_str()).unwrap_or_default().to_string(),
            icon_url: g.get("iconUrl").and_then(|x| x.as_str()).map(str::to_string),
            member_count: g.get("memberCount").and_then(|x| x.as_u64()).unwrap_or(0),
            member: g.get("member").and_then(|x| x.as_bool()).unwrap_or(false),
        })
    });
    let comments = extract_profile_comments(parsed.comments.as_ref());
    Ok(UserProfileData {
        account: parsed.account,
        live_room: parsed.live.map(|l| (l.room, l.people_count)),
        group_count: parsed.group_count,
        profile_group,
        comments,
    })
}

#[cfg(feature = "mod_perfil")]
fn profile_json_req(
    method: &str,
    ws_url: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let url = format!("{}{}", signaling_http_base(ws_url), path);
    let agent = build_http_agent(Duration::from_secs(8))?;
    let mut req = match method {
        "POST" => agent.post(&url),
        "PATCH" => agent.request("PATCH", &url),
        "PUT" => agent.put(&url),
        "DELETE" => agent.delete(&url),
        _ => agent.get(&url),
    };
    if let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty()) {
        req = req.set("Authorization", &format!("Bearer {tok}"));
    }
    let resp = match body {
        Some(b) => req.send_json(b.clone()),
        None => req.call(),
    };
    match resp {
        Ok(r) => r.into_json::<serde_json::Value>().or_else(|_| Ok(serde_json::json!({}))),
        Err(ureq::Error::Status(code, r)) => {
            let txt = r.into_string().unwrap_or_default();
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                if let Some(e) = v.get("error").and_then(|x| x.as_str()) {
                    return Err(e.to_string());
                }
            }
            Err(format!("HTTP {code}"))
        }
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(feature = "mod_perfil")]
pub fn fetch_badges_catalog(ws_url: &str, token: Option<&str>) -> Result<Vec<ProfileBadgeInfo>, String> {
    let v = profile_json_req("GET", ws_url, "/badges", token, None)?;
    let arr = v.get("badges").cloned().unwrap_or(v);
    serde_json::from_value::<Vec<ProfileBadgeInfo>>(arr).map_err(|e| format!("Badges: {e}"))
}

#[cfg(feature = "mod_perfil")]
pub fn post_profile_comment(ws_url: &str, user_id: &str, text: &str, token: &str) -> Result<(), String> {
    let path = format!("/users/{}/comments", encode_query_component(user_id));
    profile_json_req("POST", ws_url, &path, Some(token), Some(&serde_json::json!({ "text": text.trim() }))).map(|_| ())
}

#[cfg(feature = "mod_perfil")]
pub fn delete_profile_comment(ws_url: &str, user_id: &str, comment_id: &str, token: &str) -> Result<(), String> {
    let path = format!("/users/{}/comments/{}", encode_query_component(user_id), encode_query_component(comment_id));
    profile_json_req("DELETE", ws_url, &path, Some(token), None).map(|_| ())
}

#[cfg(feature = "mod_perfil")]
pub fn toggle_profile_comment_reaction(ws_url: &str, user_id: &str, comment_id: &str, on: bool, token: &str) -> Result<(), String> {
    let path = format!("/users/{}/comments/{}/reactions", encode_query_component(user_id), encode_query_component(comment_id));
    profile_json_req("POST", ws_url, &path, Some(token), Some(&serde_json::json!({ "emoji": "❤️", "on": on }))).map(|_| ())
}

#[cfg(feature = "mod_perfil")]
pub fn block_profile_commenter(ws_url: &str, blocker_user_id: &str, token: &str) -> Result<(), String> {
    let path = format!("/account/profile-comments/blocks/{}", encode_query_component(blocker_user_id));
    profile_json_req("POST", ws_url, &path, Some(token), Some(&serde_json::json!({}))).map(|_| ())
}

#[cfg(feature = "mod_perfil")]
pub fn get_profile_comment_privacy(ws_url: &str, token: &str) -> Result<String, String> {
    let v = profile_json_req("GET", ws_url, "/account/profile-comments", Some(token), None)?;
    Ok(v.get("allowFrom").or_else(|| v.get("privacy")).and_then(|x| x.as_str()).unwrap_or("everyone").to_string())
}

#[cfg(feature = "mod_perfil")]
pub fn set_profile_comment_privacy(ws_url: &str, allow_from: &str, token: &str) -> Result<String, String> {
    profile_json_req("PATCH", ws_url, "/account/profile-comments", Some(token), Some(&serde_json::json!({ "allowFrom": allow_from })))?;
    Ok(allow_from.to_string())
}

#[cfg(feature = "mod_perfil")]
pub fn join_profile_group(ws_url: &str, user_id: &str, token: &str) -> Result<(), String> {
    let path = format!("/users/{}/profile-group/join", encode_query_component(user_id));
    profile_json_req("POST", ws_url, &path, Some(token), Some(&serde_json::json!({}))).map(|_| ())
}

#[cfg(feature = "mod_perfil")]
pub fn patch_self_profile(
    ws_url: &str,
    display_name: &str,
    bio: &str,
    pronouns: &str,
    avatar_shape: &str,
    token: &str,
) -> Result<(), String> {
    let body = serde_json::json!({
        "displayName": display_name.trim(),
        "bio": bio.trim(),
        "pronouns": pronouns.trim(),
        "avatarShape": avatar_shape,
    });
    profile_json_req("PATCH", ws_url, "/account/profile", Some(token), Some(&body)).map(|_| ())
}

#[cfg(feature = "mod_perfil")]
pub fn patch_self_username(ws_url: &str, username: &str, token: &str) -> Result<(), String> {
    let body = serde_json::json!({ "username": username.trim().trim_start_matches('@') });
    profile_json_req("PATCH", ws_url, "/account/username", Some(token), Some(&body)).map(|_| ())
}

pub fn fetch_ice_servers(ws_url: &str, token: Option<&str>) -> Vec<IceServerConfig> {
    let mut servers = vec![
        IceServerConfig {
            urls: vec!["stun:stun.l.google.com:19302".to_string()],
            username: None,
            credential: None,
        },
        IceServerConfig {
            urls: vec!["stun:stun.cloudflare.com:3478".to_string()],
            username: None,
            credential: None,
        },
    ];

    let base = signaling_http_base(ws_url);
    let url = format!("{}/ice-servers?audio=1", base);
    let Ok(agent) = build_http_agent(Duration::from_secs(5)) else {
        return servers;
    };
    let mut req = agent.get(&url);
    if let Some(tok) = token {
        req = req.set("Authorization", &format!("Bearer {}", tok));
    }
    if let Ok(resp) = req.call() {
        if let Ok(body) = resp.into_json::<IceServersResponse>() {
            if !body.locked {
                for s in body.ice_servers {
                    if !s.urls.is_empty() {
                        servers.push(s);
                    }
                }
            }
            if let Some(own) = body.own {
                for s in own.ice_servers {
                    if !s.urls.is_empty() {
                        servers.push(s);
                    }
                }
            }
            if let Some(audio) = body.audio {
                if let Some(own_audio) = audio.own {
                    for s in own_audio.ice_servers {
                        if !s.urls.is_empty() {
                            servers.push(s);
                        }
                    }
                }
            }
        }
    }
    servers
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatsResponse {
    #[serde(default)]
    people_online: Option<u64>,
}

/// Parses raw JSON returned by `SITE_STATUS_URL`. Returns `None` on malformed JSON.
pub fn parse_site_status_json(raw: &str) -> Option<SiteStatus> {
    serde_json::from_str::<SiteStatus>(raw).ok()
}

pub fn fetch_site_status(agent: &ureq::Agent) -> Option<SiteStatus> {
    let resp = agent.get(SITE_STATUS_URL).call().ok()?;
    let body = resp.into_string().ok()?;
    parse_site_status_json(&body)
}

pub fn fetch_people_online(agent: &ureq::Agent, http_base: &str) -> Option<u64> {
    let url = format!("{}/stats", http_base.trim_end_matches('/'));
    let resp = agent.get(&url).call().ok()?;
    let body = resp.into_json::<StatsResponse>().ok()?;
    body.people_online
}

pub fn fetch_guest_points(agent: &ureq::Agent, http_base: &str, guest_token: &str) -> Option<u64> {
    let tok = guest_token.trim();
    if tok.is_empty() {
        return None;
    }
    let url = format!("{}/guest/points", http_base.trim_end_matches('/'));
    let resp = agent
        .get(&url)
        .set("Authorization", &format!("Bearer {}", tok))
        .call()
        .ok()?;
    let val = resp.into_json::<serde_json::Value>().ok()?;
    val.get("points").and_then(|v| v.as_u64())
}

pub fn encode_query_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                out.push('%');
                out.push_str(&format!("{:02X}", b));
            }
        }
    }
    out
}

pub fn fetch_partner_ad(
    agent: &ureq::Agent,
    http_base: &str,
    current_id: Option<&str>,
) -> Option<Option<PartnerCardData>> {
    let base = http_base.trim_end_matches('/');
    let url = match current_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => format!("{}/partner?current={}", base, encode_query_component(id)),
        None => format!("{}/partner", base),
    };
    let resp = agent.get(&url).call().ok()?;
    let val = resp.into_json::<serde_json::Value>().ok()?;
    if val.is_null() {
        return Some(None);
    }
    if let Some(inner) = val.get("partner") {
        if inner.is_null() {
            return Some(None);
        }
        return Some(serde_json::from_value::<PartnerCardData>(inner.clone()).ok());
    }
    if let Ok(parsed) = serde_json::from_value::<PartnerCardData>(val) {
        if !parsed.id.trim().is_empty() || !parsed.title.trim().is_empty() {
            return Some(Some(parsed));
        }
    }
    Some(None)
}

pub fn fetch_image_bytes(agent: &ureq::Agent, url: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    if !is_safe_http_url(url) {
        return Err("URL de imagem insegura".to_string());
    }
    let resp = agent
        .get(url.trim())
        .call()
        .map_err(|e| format!("falha HTTP ao baixar imagem: {e}"))?;
    let mut reader = resp.into_reader().take(10 * 1024 * 1024 + 1);
    let mut buf = Vec::new();
    reader
        .read_to_end(&mut buf)
        .map_err(|e| format!("falha ao ler bytes da imagem: {e}"))?;
    if buf.len() > 10 * 1024 * 1024 {
        return Err("imagem remota excede 10 MB".to_string());
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_http_agent_with_native_tls() {
        let agent = build_http_agent(Duration::from_secs(5));
        assert!(agent.is_ok(), "TLS connector must initialize cleanly");
    }

    #[test]
    fn test_parse_site_status_json_handles_outage_and_safe_urls() {
        let raw = r#"{
            "api_error": true,
            "message": "Servidores em manutencao programada.",
            "button": {
                "enabled": true,
                "label": "Ver status",
                "href": "https://status.nemtudo.me",
                "target": "_blank"
            }
        }"#;
        let st = parse_site_status_json(raw).expect("valid status JSON");
        assert!(st.should_display());
        assert_eq!(st.message, "Servidores em manutencao programada.");
        let btn = st.button.expect("button present");
        assert!(btn.enabled);
        assert!(is_safe_http_url(&btn.href));

        let cleared = parse_site_status_json(r#"{"api_error": false, "message": ""}"#).unwrap();
        assert!(!cleared.should_display());
    }

    #[test]
    fn test_account_info_deserializes_banner_color_and_profile_theme() {
        let raw = r##"{
            "id": "u1",
            "username": "alice",
            "displayName": "Alice",
            "flags": ["PRO_MAX"],
            "points": 1250,
            "equippedProfileColor": "#22c55e",
            "profileTheme": { "from": "#102030", "to": "#204060" }
        }"##;
        let acc: AccountInfo = serde_json::from_str(raw).expect("AccountInfo JSON");
        assert_eq!(acc.equipped_profile_color.as_deref(), Some("#22c55e"));
        assert_eq!(
            acc.profile_theme
                .as_ref()
                .and_then(|t| t.get("from"))
                .and_then(|v| v.as_str()),
            Some("#102030")
        );
    }
}

// --- Login social (Google, Discord, Apple), igual ao `OAuthButtons` do site -------------------
//
// O vai-e-volta com o provedor e todo da API (`server/oauthRoutes.ts`); o Lite so abre
// `/auth/oauth/<provedor>/start` no navegador do sistema e espera o resultado voltar por
// `golive-lite://oauth#...` (ver `win_tray.rs`). O `returnTo` leva um caminho-marcador com um
// nonce, que a pagina `/oauth/callback` do site reconhece; so um nonce que o app esta esperando
// e aceito, porque qualquer programa pode chamar o protocolo.

/// Caminho-marcador do Lite no `returnTo` (o do app Electron e `/desktop/oauth/`).
pub const LITE_OAUTH_RETURN_PREFIX: &str = "/desktop/oauth-lite/";
/// Site onde fica a pagina `/oauth/callback` (precisa estar em `WEB_ORIGINS` da API).
const WEB_ORIGIN: &str = "https://golive.nemtudo.me";

/// Provedores que a API oferece (`GET /auth/oauth/providers`) e se a Apple esta liberada no
/// admin do site (feature `apple-login`, que no site decide se o botao aparece).
pub fn fetch_oauth_providers(ws_url: &str) -> (Vec<(String, String)>, bool) {
    let base = signaling_http_base(ws_url);
    let Ok(agent) = build_http_agent(Duration::from_secs(8)) else {
        return (Vec::new(), false);
    };
    let providers = agent
        .get(&format!("{base}/auth/oauth/providers"))
        .call()
        .ok()
        .and_then(|r| r.into_json::<serde_json::Value>().ok())
        .and_then(|v| v.get("providers").and_then(|p| p.as_array()).cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| {
            let id = p.get("id")?.as_str()?.to_string();
            let label = p.get("label").and_then(|l| l.as_str()).unwrap_or(&id).to_string();
            matches!(id.as_str(), "discord" | "google" | "apple").then_some((id, label))
        })
        .collect();
    // Sem o motor de experimentos do site: a Apple aparece quando a feature esta ligada para
    // todo mundo (100%, convidados inclusos, sem flag exigida); rollout parcial fica escondido.
    let apple_on = agent
        .get(&format!("{base}/features"))
        .call()
        .ok()
        .and_then(|r| r.into_json::<serde_json::Value>().ok())
        .and_then(|v| {
            let list = v.get("features").cloned().unwrap_or(v);
            list.as_array()?
                .iter()
                .find(|f| f.get("key").and_then(|k| k.as_str()) == Some("apple-login"))
                .cloned()
        })
        .is_some_and(|f| {
            let empty = |k: &str| f.get(k).and_then(|x| x.as_array()).map_or(true, |a| a.is_empty());
            f.get("enabled").and_then(|x| x.as_bool()).unwrap_or(false)
                && f.get("rolloutBp").and_then(|x| x.as_u64()).unwrap_or(0) >= 10_000
                && f.get("includeGuests").and_then(|x| x.as_bool()).unwrap_or(false)
                && empty("requiredFlags")
                && empty("platforms")
        });
    (providers, apple_on)
}

/// Nonce de 48 hex para amarrar o retorno ao pedido (`RandomState` usa a semente aleatoria do SO).
pub fn new_oauth_nonce() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::with_capacity(48);
    for i in 0..3u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        );
        h.write_u32(std::process::id());
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// `GET /auth/oauth/<provedor>/start?returnTo=<site>/desktop/oauth-lite/<nonce>`.
pub fn oauth_start_url(ws_url: &str, provider: &str, nonce: &str) -> String {
    let base = signaling_http_base(ws_url);
    let return_to = format!("{WEB_ORIGIN}{LITE_OAUTH_RETURN_PREFIX}{nonce}");
    format!(
        "{base}/auth/oauth/{provider}/start?returnTo={}",
        crate::net::http_client::url_encode_component(&return_to)
    )
}

/// Resultado do retorno `golive-lite://oauth#...` (mesmo formato do `parseOAuthFragment` do site).
#[derive(Debug, Clone, PartialEq)]
pub enum OAuthOutcome {
    Token(String),
    Ticket {
        ticket: String,
        provider: String,
        username: String,
        display_name: String,
    },
    Error(String),
}

fn valid_nonce(n: &str) -> bool {
    (8..=128).contains(&n.len()) && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Le o fragmento e devolve `(nonce, resultado)`; `None` se nao for um retorno do Lite.
pub fn parse_oauth_deep_link(url: &str) -> Option<(String, OAuthOutcome)> {
    if !url.to_ascii_lowercase().starts_with("golive-lite://oauth") {
        return None;
    }
    let frag = url.split_once('#')?.1;
    let mut map = std::collections::HashMap::new();
    for (k, v) in url::form_urlencoded::parse(frag.as_bytes()) {
        map.insert(k.into_owned(), v.into_owned());
    }
    let next = map.get("next").cloned().unwrap_or_default();
    let nonce = next.strip_prefix(LITE_OAUTH_RETURN_PREFIX)?.trim_end_matches('/').to_string();
    if !valid_nonce(&nonce) {
        return None;
    }
    let outcome = if let Some(err) = map.get("error") {
        OAuthOutcome::Error(err.clone())
    } else if let Some(tok) = map.get("token").filter(|t| !t.is_empty()) {
        OAuthOutcome::Token(tok.clone())
    } else if let (Some(ticket), Some(provider)) = (map.get("ticket"), map.get("provider")) {
        if !matches!(provider.as_str(), "discord" | "google" | "apple") {
            return None;
        }
        OAuthOutcome::Ticket {
            ticket: ticket.clone(),
            provider: provider.clone(),
            username: map.get("suggestedUsername").cloned().unwrap_or_default(),
            display_name: map.get("suggestedDisplayName").cloned().unwrap_or_default(),
        }
    } else {
        OAuthOutcome::Error("unknown".into())
    };
    Some((nonce, outcome))
}

/// Mensagem de cada codigo de erro (`oauthErrorMessage` do site).
pub fn oauth_error_message(code: &str) -> &'static str {
    match code {
        "cancelled" => "Login cancelado.",
        "state_mismatch" => "A sessão de login expirou ou os cookies estão bloqueados. Tente novamente.",
        "provider_failed" => "Não foi possível falar com o provedor. Tente de novo em instantes.",
        "identity_taken" => "Essa conta já está vinculada a outro usuário do Go Live.",
        "account_gone" => "Sua conta não foi encontrada. Entre novamente.",
        _ => "Falha no login. Tente novamente.",
    }
}

fn post_auth(ws_url: &str, path: &str, body: serde_json::Value, fallback: &str) -> Result<(String, AccountInfo), String> {
    let base = signaling_http_base(ws_url);
    let agent = build_http_agent(Duration::from_secs(12))?;
    let resp = agent
        .post(&format!("{base}{path}"))
        .set("Accept-Language", "pt-BR")
        .send_json(body)
        .map_err(|e| match e {
            ureq::Error::Status(_, r) => r
                .into_json::<serde_json::Value>()
                .ok()
                .and_then(|v| v.get("error").and_then(|s| s.as_str()).map(str::to_string))
                .unwrap_or_else(|| fallback.to_string()),
            ureq::Error::Transport(t) => format!("Erro de rede: {t}"),
        })?;
    let data: AuthResponse = resp.into_json().map_err(|e| format!("Resposta invalida: {e}"))?;
    Ok((data.token, data.account))
}

/// Primeiro login com o provedor: cria a conta (`POST /auth/oauth/complete`).
pub fn oauth_complete_signup(ws_url: &str, ticket: &str, username: &str, display_name: &str) -> Result<(String, AccountInfo), String> {
    post_auth(
        ws_url,
        "/auth/oauth/complete",
        serde_json::json!({ "ticket": ticket, "username": username, "displayName": display_name, "turnstileToken": null }),
        "Falha ao criar conta.",
    )
}

/// Ja tem conta: liga o provedor a ela com a senha (`POST /auth/oauth/link-existing`).
pub fn oauth_link_existing(ws_url: &str, ticket: &str, username: &str, password: &str) -> Result<(String, AccountInfo), String> {
    post_auth(
        ws_url,
        "/auth/oauth/link-existing",
        serde_json::json!({ "ticket": ticket, "username": username, "password": password, "turnstileToken": null }),
        "Usuário ou senha inválidos.",
    )
}

#[cfg(test)]
mod oauth_tests {
    use super::*;

    #[test]
    fn parses_token_ticket_and_error_returns() {
        let n = "abcdef0123456789";
        let tok = format!("golive-lite://oauth#token=xyz&next=%2Fdesktop%2Foauth-lite%2F{n}");
        assert_eq!(parse_oauth_deep_link(&tok), Some((n.to_string(), OAuthOutcome::Token("xyz".into()))));
        let tk = format!(
            "golive-lite://oauth#ticket=T1&provider=google&suggestedUsername=ana&suggestedDisplayName=Ana%20B&next=/desktop/oauth-lite/{n}"
        );
        assert_eq!(
            parse_oauth_deep_link(&tk),
            Some((
                n.to_string(),
                OAuthOutcome::Ticket {
                    ticket: "T1".into(),
                    provider: "google".into(),
                    username: "ana".into(),
                    display_name: "Ana B".into()
                }
            ))
        );
        let er = format!("golive-lite://oauth/#error=identity_taken&next=/desktop/oauth-lite/{n}");
        assert_eq!(parse_oauth_deep_link(&er), Some((n.to_string(), OAuthOutcome::Error("identity_taken".into()))));
        // Retorno do app Electron, sem nonce ou de outro protocolo: ignorado.
        assert_eq!(parse_oauth_deep_link(&format!("golive-lite://oauth#token=x&next=/desktop/oauth/{n}")), None);
        assert_eq!(parse_oauth_deep_link("golive-lite://oauth#token=x"), None);
        assert_eq!(parse_oauth_deep_link(&format!("golive://oauth#token=x&next=/desktop/oauth-lite/{n}")), None);
    }

    #[test]
    fn start_url_carries_marker_path() {
        let u = oauth_start_url("wss://apigolive.nemtudo.me/ws", "discord", "n0nce1234");
        assert!(u.starts_with("https://apigolive.nemtudo.me/auth/oauth/discord/start?returnTo="));
        assert!(u.contains("%2Fdesktop%2Foauth-lite%2Fn0nce1234"));
        assert_eq!(new_oauth_nonce().len(), 48);
    }
}

#[cfg(all(test, feature = "mod_perfil"))]
mod profile_tests {
    use super::*;

    #[test]
    fn user_profile_response_accepts_paginated_comments_object_and_legacy_array() {
        let base_acc = r#"{
            "id": "u1",
            "username": "ana",
            "displayName": "Ana",
            "points": 10
        }"#;

        let paginated = format!(
            r#"{{
                "account": {base_acc},
                "live": null,
                "comments": {{
                    "available": true,
                    "enabled": true,
                    "isOwner": false,
                    "canModerate": false,
                    "canComment": true,
                    "reason": null,
                    "comments": [
                        {{
                            "id": "c1",
                            "text": "Oi!",
                            "ts": 1700000000000,
                            "reactions": [{{"emoji": "❤️", "count": 2, "me": true, "names": ["Ana"]}}],
                            "author": {{"id": "u2", "username": "bia", "displayName": "Bia", "avatarUrl": null}}
                        }}
                    ],
                    "hasMore": false
                }}
            }}"#
        );
        let parsed: UserProfileResponse = serde_json::from_str(&paginated).unwrap();
        let comments = extract_profile_comments(parsed.comments.as_ref());
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].id, "c1");
        assert_eq!(comments[0].likes, 2);
        assert!(comments[0].liked_by_me);

        let disabled = format!(r#"{{"account": {base_acc}, "comments": {{"available": false}}}}"#);
        let parsed_dis: UserProfileResponse = serde_json::from_str(&disabled).unwrap();
        assert!(extract_profile_comments(parsed_dis.comments.as_ref()).is_empty());

        let legacy_arr = format!(r#"{{"account": {base_acc}, "comments": []}}"#);
        let parsed_arr: UserProfileResponse = serde_json::from_str(&legacy_arr).unwrap();
        assert!(extract_profile_comments(parsed_arr.comments.as_ref()).is_empty());

        let null_comments = format!(r#"{{"account": {base_acc}, "comments": null}}"#);
        let parsed_null: UserProfileResponse = serde_json::from_str(&null_comments).unwrap();
        assert!(extract_profile_comments(parsed_null.comments.as_ref()).is_empty());
    }
}
