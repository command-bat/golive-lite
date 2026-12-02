//! Modificacao "Mensagens Diretas e Chamadas 1:1": API REST /dm e /calls.

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::net::auth::build_http_agent;
use crate::net::http_client::{http_base, request_json, url_encode_component};

/// Uma conversa de `GET /dm`: `{ user: {id, username, displayName, avatarUrl}, lastMessage, unread }`.
#[derive(Debug, Clone)]
pub struct DmThread {
    pub user_id: String,
    pub username: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub last_message: Option<String>,
    /// Quem mandou a ultima mensagem (para o "Voce: ..." da lista).
    pub last_from: String,
    pub unread_count: u64,
    pub updated_at: u64,
    pub pinned: bool,
    pub active_call_room: Option<String>,
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string()
}

fn conversation_from(v: &Value) -> Option<DmThread> {
    let user = v.get("user")?;
    let last = v.get("lastMessage");
    let preview = last.and_then(|m| {
        let text = str_of(m, "text");
        if !text.is_empty() {
            return Some(text);
        }
        match m.get("kind").and_then(|k| k.as_str()) {
            Some("gif") => Some("GIF".to_string()),
            Some("image") => Some("Imagem".to_string()),
            Some("call") => Some("Chamada".to_string()),
            _ => None,
        }
    });
    let active_call_room = last.and_then(|m| {
        if m.get("kind").and_then(Value::as_str) != Some("call") {
            return None;
        }
        let call = m.get("call")?;
        if call.get("state").and_then(Value::as_str) == Some("ongoing") {
            call.get("roomHandle")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        } else {
            None
        }
    });
    Some(DmThread {
        user_id: str_of(user, "id"),
        username: str_of(user, "username"),
        display_name: str_of(user, "displayName"),
        avatar_url: user.get("avatarUrl").and_then(|x| x.as_str()).map(str::to_string),
        last_message: preview,
        last_from: last.map(|m| str_of(m, "from")).unwrap_or_default(),
        unread_count: v.get("unread").and_then(|x| x.as_u64()).unwrap_or(0),
        updated_at: last.and_then(|m| m.get("ts")).and_then(|x| x.as_u64()).unwrap_or(0),
        pinned: v.get("pinned").and_then(|x| x.as_bool()).unwrap_or(false),
        active_call_room,
    })
    .filter(|t| !t.user_id.is_empty())
}

/// `{ emoji, users: [ids] }` na API; `count` e `users` saem daqui.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DmReaction {
    #[serde(default)]
    pub emoji: String,
    #[serde(default)]
    pub users: Vec<String>,
}

impl DmReaction {
    pub fn count(&self) -> usize {
        self.users.len()
    }
    pub fn has(&self, user_id: &str) -> bool {
        self.users.iter().any(|u| u == user_id)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DmReplyRef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub text: String,
}

fn de_bool_lenient<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    Ok(match val {
        Value::Bool(b) => b,
        Value::Number(n) => n.as_i64().is_some_and(|i| i != 0) || n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => {
            let t = s.trim();
            !t.is_empty() && !t.eq_ignore_ascii_case("false") && t != "0"
        }
        Value::Null => false,
        Value::Array(_) | Value::Object(_) => true,
    })
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DmAttachment {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub mime: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default, deserialize_with = "de_bool_lenient")]
    pub view_once: bool,
    #[serde(default, deserialize_with = "de_bool_lenient")]
    pub viewed: bool,
    #[serde(default, deserialize_with = "de_bool_lenient")]
    pub watermark: bool,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DmLinkPreview {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub site_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DmSearchHit {
    #[serde(default, alias = "otherId", alias = "withUserId")]
    pub user_id: String,
    #[serde(default)]
    pub peer_name: String,
    #[serde(default)]
    pub peer_avatar: Option<String>,
    #[serde(default, alias = "id", alias = "messageId")]
    pub message_id: String,
    #[serde(default, alias = "body")]
    pub text: String,
    #[serde(default, alias = "createdAt")]
    pub ts: u64,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DmCallInfo {
    #[serde(default)]
    pub call_id: String,
    #[serde(default)]
    pub room_handle: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub started_at: Option<u64>,
    #[serde(default)]
    pub ended_at: Option<u64>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DmMessage {
    pub id: String,
    /// `from` na API (`DirectMessage`).
    #[serde(default, alias = "from", alias = "fromUserId")]
    pub sender_id: String,
    #[serde(default)]
    pub sender_name: String,
    #[serde(default, alias = "text", alias = "content")]
    pub body: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub call: Option<DmCallInfo>,
    #[serde(default, alias = "ts")]
    pub created_at: u64,
    #[serde(default)]
    pub edited_at: Option<u64>,
    /// A API manda `pinnedAt` (epoch ms) quando a mensagem esta fixada.
    #[serde(default)]
    pub pinned_at: Option<u64>,
    #[serde(default)]
    pub reactions: Vec<DmReaction>,
    #[serde(default)]
    pub reply_to: Option<DmReplyRef>,
    #[serde(default)]
    pub attachments: Vec<DmAttachment>,
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub url: Option<String>,
}

impl DmMessage {
    pub fn pinned(&self) -> bool {
        self.pinned_at.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct CallSession {
    pub call_id: String,
    pub room_name: String,
    pub peer_id: String,
    pub peer_name: String,
    pub peer_avatar: Option<String>,
    pub incoming: bool,
    pub status: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DmPageData {
    pub messages: Vec<DmMessage>,
    pub peer: Option<DmPeer>,
    pub seen_ts: u64,
    pub read_ts: u64,
    pub has_more: bool,
}

pub enum DmEvent {
    ThreadsLoaded(Result<Vec<DmThread>, String>),
    MessagesLoaded {
        user_id: String,
        before: Option<u64>,
        res: Result<DmPageData, String>,
    },
    MessageSent {
        user_id: String,
        res: Result<DmMessage, String>,
    },
    AttachmentUploaded {
        user_id: String,
        res: Result<DmAttachment, String>,
    },
    PinsLoaded {
        user_id: String,
        res: Result<Vec<DmMessage>, String>,
    },
    SearchLoaded {
        query: String,
        res: Result<Vec<DmSearchHit>, String>,
    },
    LinkPreviewLoaded {
        url: String,
        preview: Option<DmLinkPreview>,
    },
    ActiveCallSynced(Option<CallSession>),
    Mutated(Result<String, String>),
    CallCreated(Result<CallSession, String>),
    CallUpdated(Result<(String, Option<String>), String>),
    /// `(readReceipts, allowFrom)` de `GET /dm/settings`.
    SettingsLoaded(Result<(bool, String), String>),
}

/// A pessoa da conversa, como `GET /dm/:id` devolve em `user`.
#[derive(Debug, Clone, Default)]
pub struct DmPeer {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
}

pub fn spawn_load_threads(token: String, tx: mpsc::UnboundedSender<DmEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-dm-list".into())
        .spawn(move || {
            let res = request_json("GET", "/dm", Some(&token), None).map(|v| {
                v.get("conversations")
                    .and_then(|c| c.as_array())
                    .map(|arr| arr.iter().filter_map(conversation_from).collect::<Vec<_>>())
                    .unwrap_or_default()
            });
            let _ = tx.send(DmEvent::ThreadsLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_load_messages(
    user_id: String,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    spawn_load_messages_page(user_id, None, token, tx, ctx);
}

pub fn spawn_load_messages_page(
    user_id: String,
    before: Option<u64>,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-msgs".into())
        .spawn(move || {
            let base_path = format!("/dm/{}", url_encode_component(&user_id));
            let path = match before {
                Some(ts) => format!("{base_path}?before={ts}"),
                None => base_path.clone(),
            };
            let res = request_json("GET", &path, Some(&token), None).and_then(|v| {
                let peer = v.get("user").map(|u| DmPeer {
                    id: str_of(u, "id"),
                    username: str_of(u, "username"),
                    display_name: str_of(u, "displayName"),
                    avatar_url: u.get("avatarUrl").and_then(|x| x.as_str()).map(str::to_string),
                });
                let seen_ts = v.get("seenTs").and_then(Value::as_u64).unwrap_or(0);
                let read_ts = v.get("readTs").and_then(Value::as_u64).unwrap_or(0);
                let arr = v.get("messages").cloned().unwrap_or_else(|| json!([]));
                let msgs = serde_json::from_value::<Vec<DmMessage>>(arr)
                    .map_err(|e| format!("Falha ao ler mensagens: {e}"))?;
                let has_more = v
                    .get("hasMore")
                    .and_then(Value::as_bool)
                    .unwrap_or_else(|| msgs.len() >= 40);
                Ok(DmPageData {
                    messages: msgs,
                    peer,
                    seen_ts,
                    read_ts,
                    has_more,
                })
            });
            if before.is_none() {
                let _ = request_json("POST", &format!("{base_path}/read"), Some(&token), Some(&json!({})));
            }
            let _ = tx.send(DmEvent::MessagesLoaded { user_id, before, res });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_send_dm(
    user_id: String,
    body_text: String,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    spawn_send_dm_rich(user_id, body_text, None, None, Vec::new(), Vec::new(), token, tx, ctx);
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_send_dm_rich(
    user_id: String,
    body_text: String,
    reply_to_id: Option<String>,
    url_field: Option<String>,
    images: Vec<String>,
    attachments: Vec<DmAttachment>,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-send".into())
        .spawn(move || {
            let path = format!("/dm/{}", url_encode_component(&user_id));
            let mut payload = serde_json::Map::new();
            let trimmed = body_text.trim();
            if !trimmed.is_empty() {
                payload.insert("text".into(), json!(trimmed));
            }
            if let Some(ref u) = url_field {
                if !u.trim().is_empty() {
                    payload.insert("url".into(), json!(u.trim()));
                }
            }
            if !images.is_empty() {
                payload.insert("images".into(), json!(images));
            }
            if !attachments.is_empty() {
                let tokens: Vec<String> = attachments
                    .iter()
                    .filter_map(|a| a.token.clone().or_else(|| (!a.id.is_empty()).then(|| a.id.clone())))
                    .collect();
                if !tokens.is_empty() {
                    payload.insert("attachments".into(), json!(tokens));
                }
            }
            if let Some(ref rid) = reply_to_id {
                if !rid.trim().is_empty() {
                    payload.insert("replyTo".into(), json!(rid.trim()));
                }
            }
            let res = request_json("POST", &path, Some(&token), Some(&Value::Object(payload))).and_then(|v| {
                let msg_val = v.get("message").cloned().unwrap_or(v);
                serde_json::from_value::<DmMessage>(msg_val)
                    .map_err(|e| format!("Falha ao enviar DM: {e}"))
            });
            let _ = tx.send(DmEvent::MessageSent { user_id, res });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_edit_dm(
    user_id: String,
    msg_id: String,
    text: String,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-edit".into())
        .spawn(move || {
            let path = format!(
                "/dm/{}/messages/{}",
                url_encode_component(&user_id),
                url_encode_component(&msg_id)
            );
            let res = request_json("PATCH", &path, Some(&token), Some(&json!({ "text": text.trim() })))
                .map(|_| String::new());
            let _ = tx.send(DmEvent::Mutated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_delete_dm(
    user_id: String,
    msg_id: String,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-del".into())
        .spawn(move || {
            let path = format!(
                "/dm/{}/messages/{}",
                url_encode_component(&user_id),
                url_encode_component(&msg_id)
            );
            let res = request_json("DELETE", &path, Some(&token), None)
                .map(|_| String::new());
            let _ = tx.send(DmEvent::Mutated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_toggle_dm_reaction(
    user_id: String,
    msg_id: String,
    emoji: String,
    on: bool,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-react".into())
        .spawn(move || {
            let path = format!(
                "/dm/{}/messages/{}/reactions",
                url_encode_component(&user_id),
                url_encode_component(&msg_id)
            );
            let res = request_json("POST", &path, Some(&token), Some(&json!({ "emoji": emoji, "on": on })))
                .map(|_| String::new());
            let _ = tx.send(DmEvent::Mutated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_pin_dm(
    user_id: String,
    msg_id: String,
    pinned: bool,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-pin".into())
        .spawn(move || {
            let path = format!(
                "/dm/{}/messages/{}/pin",
                url_encode_component(&user_id),
                url_encode_component(&msg_id)
            );
            let res = request_json("POST", &path, Some(&token), Some(&json!({ "pinned": pinned })))
                .map(|_| String::new());
            let _ = tx.send(DmEvent::Mutated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_start_call(
    target_user_id: String,
    peer_name: String,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-call-start".into())
        .spawn(move || {
            let res = request_json(
                "POST",
                "/calls",
                Some(&token),
                Some(&json!({ "to": target_user_id })),
            )
            .and_then(|v| {
                let c = v.get("call").unwrap_or(&v);
                let call_id = c
                    .get("id")
                    .or_else(|| c.get("callId"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let room_name = c
                    .get("roomHandle")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if call_id.is_empty() {
                    return Err("Resposta de chamada invalida".to_string());
                }
                Ok(CallSession {
                    call_id,
                    room_name,
                    peer_id: target_user_id,
                    peer_avatar: c
                        .get("to")
                        .and_then(|t| t.get("avatarUrl"))
                        .and_then(Value::as_str)
                        .map(str::to_string),
                    peer_name,
                    incoming: false,
                    status: "ringing".to_string(),
                    note: None,
                })
            });
            let _ = tx.send(DmEvent::CallCreated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_call_action(
    call_id: String,
    action: &'static str,
    note: Option<String>,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-call-act".into())
        .spawn(move || {
            let path = format!("/calls/{}/{action}", url_encode_component(&call_id));
            let body = note
                .filter(|n| !n.trim().is_empty())
                .map(|n| json!({ "reason": n }))
                .unwrap_or_else(|| json!({}));
            let res = request_json("POST", &path, Some(&token), Some(&body)).map(|v| {
                let room = v
                    .get("roomHandle")
                    .or_else(|| v.get("call").and_then(|c| c.get("roomHandle")))
                    .and_then(Value::as_str)
                    .map(str::to_string);
                (action.to_string(), room)
            });
            let _ = tx.send(DmEvent::CallUpdated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_load_dm_settings(token: String, tx: mpsc::UnboundedSender<DmEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-dm-cfg-get".into())
        .spawn(move || {
            let res = request_json("GET", "/dm/settings", Some(&token), None).map(|v| {
                let receipts = v.get("readReceipts").and_then(Value::as_bool).unwrap_or(true);
                let allow = v.get("allowFrom").and_then(Value::as_str).unwrap_or("everyone").to_string();
                (receipts, allow)
            });
            let _ = tx.send(DmEvent::SettingsLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

/// `PUT /dm/settings`: `readReceipts` e obrigatorio; `allowFrom` e "everyone" ou "friends".
pub fn spawn_save_dm_settings(
    read_receipts: bool,
    allow_from: String,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-cfg-put".into())
        .spawn(move || {
            let res = request_json(
                "PUT",
                "/dm/settings",
                Some(&token),
                Some(&json!({ "readReceipts": read_receipts, "allowFrom": allow_from })),
            )
            .map(|_| String::new());
            let _ = tx.send(DmEvent::Mutated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_dm_typing(user_id: String, token: String, typing: bool) {
    std::thread::Builder::new()
        .name("golive-dm-type".into())
        .spawn(move || {
            let path = format!("/dm/{}/typing", url_encode_component(&user_id));
            let _ = request_json("POST", &path, Some(&token), Some(&json!({ "typing": typing })));
        })
        .ok();
}

pub fn spawn_pin_conversation(
    user_id: String,
    pinned: bool,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-convo-pin".into())
        .spawn(move || {
            let path = format!("/dm/{}/pin", url_encode_component(&user_id));
            let res = request_json("PUT", &path, Some(&token), Some(&json!({ "pinned": pinned })))
                .map(|_| String::new());
            let _ = tx.send(DmEvent::Mutated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_mark_dm_unread(
    user_id: String,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-unread".into())
        .spawn(move || {
            let path = format!("/dm/{}/unread", url_encode_component(&user_id));
            let res = request_json("POST", &path, Some(&token), Some(&json!({})))
                .map(|_| String::new());
            let _ = tx.send(DmEvent::Mutated(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_load_dm_pins(
    user_id: String,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-pins".into())
        .spawn(move || {
            let path = format!("/dm/{}/pins", url_encode_component(&user_id));
            let res = request_json("GET", &path, Some(&token), None).and_then(|v| {
                let arr = v.get("messages").or_else(|| v.get("pins")).cloned().unwrap_or_else(|| json!([]));
                serde_json::from_value::<Vec<DmMessage>>(arr)
                    .map_err(|e| format!("Falha ao ler fixadas: {e}"))
            });
            let _ = tx.send(DmEvent::PinsLoaded { user_id, res });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_search_dms(
    query: String,
    with_user: Option<String>,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-search".into())
        .spawn(move || {
            let mut path = format!("/dm/search?q={}", url_encode_component(query.trim()));
            if let Some(ref w) = with_user {
                if !w.trim().is_empty() {
                    path.push_str("&with=");
                    path.push_str(&url_encode_component(w.trim()));
                }
            }
            let res = request_json("GET", &path, Some(&token), None).map(|v| {
                v.get("results")
                    .or_else(|| v.get("messages"))
                    .or_else(|| v.get("hits"))
                    .and_then(|a| a.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|item| {
                                let msg = item.get("message").unwrap_or(item);
                                let peer = item.get("user").or_else(|| item.get("peer"));
                                let user_id = item
                                    .get("otherId")
                                    .or_else(|| peer.and_then(|p| p.get("id")))
                                    .or_else(|| msg.get("from"))
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_string();
                                let peer_name = peer
                                    .and_then(|p| p.get("displayName").or_else(|| p.get("username")))
                                    .and_then(Value::as_str)
                                    .unwrap_or("Conversa")
                                    .to_string();
                                let peer_avatar = peer
                                    .and_then(|p| p.get("avatarUrl"))
                                    .and_then(Value::as_str)
                                    .map(str::to_string);
                                let message_id = msg.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                                let text = msg
                                    .get("text")
                                    .or_else(|| msg.get("body"))
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .to_string();
                                let ts = msg.get("ts").or_else(|| msg.get("createdAt")).and_then(Value::as_u64).unwrap_or(0);
                                if user_id.is_empty() || text.is_empty() {
                                    None
                                } else {
                                    Some(DmSearchHit {
                                        user_id,
                                        peer_name,
                                        peer_avatar,
                                        message_id,
                                        text,
                                        ts,
                                    })
                                }
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            });
            let _ = tx.send(DmEvent::SearchLoaded { query, res });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_upload_dm_attachment(
    user_id: String,
    path: PathBuf,
    name: String,
    mime: String,
    view_once: bool,
    watermark: bool,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-upload".into())
        .spawn(move || {
            let res = (|| -> Result<DmAttachment, String> {
                let bytes = std::fs::read(&path).map_err(|e| format!("Falha ao ler arquivo: {e}"))?;
                if bytes.is_empty() || bytes.len() > 25 * 1024 * 1024 {
                    return Err("Arquivo vazio ou maior que 25 MB.".to_string());
                }
                let url = format!(
                    "{}/uploads?for=dms&name={}&type={}&viewOnce={}&watermark={}",
                    http_base(),
                    url_encode_component(&name),
                    url_encode_component(&mime),
                    if view_once { "1" } else { "0" },
                    if watermark { "1" } else { "0" },
                );
                let agent = build_http_agent(Duration::from_secs(30))?;
                let resp = agent
                    .post(&url)
                    .set("Authorization", &format!("Bearer {}", token.trim()))
                    .set("Content-Type", "application/octet-stream")
                    .send_bytes(&bytes);
                let val = match resp {
                    Ok(r) => r.into_json::<Value>().map_err(|e| format!("JSON invalido: {e}"))?,
                    Err(ureq::Error::Status(code, r)) => {
                        let txt = r.into_string().unwrap_or_default();
                        return Err(format!("Upload falhou (HTTP {code}): {txt}"));
                    }
                    Err(e) => return Err(format!("Upload falhou: {e}")),
                };
                let att_val = val.get("attachment").cloned().unwrap_or_else(|| val.clone());
                let mut att = serde_json::from_value::<DmAttachment>(att_val)
                    .map_err(|e| format!("Resposta de upload invalida: {e}"))?;
                if att.token.is_none() {
                    att.token = val.get("token").and_then(Value::as_str).map(str::to_string);
                }
                Ok(att)
            })();
            let _ = tx.send(DmEvent::AttachmentUploaded { user_id, res });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_dm_link_preview(
    url_str: String,
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-dm-preview".into())
        .spawn(move || {
            let full = format!("{}/dm/preview?url={}", http_base(), url_encode_component(&url_str));
            let preview = build_http_agent(Duration::from_secs(6))
                .ok()
                .and_then(|agent| {
                    agent
                        .get(&full)
                        .set("Authorization", &format!("Bearer {}", token.trim()))
                        .call()
                        .ok()
                })
                .filter(|r| r.status() == 200)
                .and_then(|r| r.into_json::<Value>().ok())
                .and_then(|v| {
                    let pv = v.get("preview").cloned().unwrap_or(v);
                    serde_json::from_value::<DmLinkPreview>(pv).ok()
                })
                .filter(|p| p.title.is_some() || p.description.is_some());
            let _ = tx.send(DmEvent::LinkPreviewLoaded {
                url: url_str,
                preview,
            });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_sync_active_calls(
    token: String,
    tx: mpsc::UnboundedSender<DmEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-calls-sync".into())
        .spawn(move || {
            let sess = request_json("GET", "/calls", Some(&token), None)
                .ok()
                .and_then(|v| {
                    if let Some(c) = v.get("incoming").and_then(|x| x.as_array()).and_then(|a| a.first()).or_else(|| v.get("incoming").filter(|x| x.is_object())) {
                        let call_id = c.get("id").or_else(|| c.get("callId")).and_then(Value::as_str).unwrap_or_default().to_string();
                        if call_id.is_empty() {
                            return None;
                        }
                        let from = c.get("from");
                        return Some(CallSession {
                            call_id,
                            room_name: c.get("roomHandle").and_then(Value::as_str).unwrap_or_default().to_string(),
                            peer_id: from.and_then(|f| f.get("id")).and_then(Value::as_str).unwrap_or_default().to_string(),
                            peer_name: from.and_then(|f| f.get("displayName")).and_then(Value::as_str).unwrap_or("Alguem").to_string(),
                            peer_avatar: from.and_then(|f| f.get("avatarUrl")).and_then(Value::as_str).map(str::to_string),
                            incoming: true,
                            status: "ringing".to_string(),
                            note: None,
                        });
                    }
                    None
                });
            let _ = tx.send(DmEvent::ActiveCallSynced(sess));
            ctx.request_repaint();
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_dm_attachment_with_string_view_once_token() {
        let raw = json!({
            "id": "m1",
            "from": "u1",
            "text": "foto",
            "ts": 1700000000000u64,
            "attachments": [{
                "id": "att1",
                "url": "/api/files/att1",
                "name": "foto.png",
                "mime": "image/png",
                "size": 1234,
                "viewOnce": "792586c6ef72e3204c97d5530bd27015",
                "viewed": "false",
                "watermark": 1
            }]
        });
        let msg: DmMessage = serde_json::from_value(raw).expect("parse DmMessage");
        assert_eq!(msg.attachments.len(), 1);
        assert!(msg.attachments[0].view_once);
        assert!(!msg.attachments[0].viewed);
        assert!(msg.attachments[0].watermark);
    }

    #[test]
    fn deserializes_dm_ongoing_call_info() {
        let raw = json!({
            "id": "callmsg1",
            "from": "peer1",
            "text": "",
            "kind": "call",
            "ts": 1700000005000u64,
            "call": {
                "callId": "c1",
                "roomHandle": "dm-room-123",
                "state": "ongoing",
                "startedAt": 1700000000000u64,
                "durationMs": 45000
            }
        });
        let msg: DmMessage = serde_json::from_value(raw).expect("parse DmMessage call");
        assert_eq!(msg.kind.as_deref(), Some("call"));
        let c = msg.call.expect("DmCallInfo");
        assert_eq!(c.state, "ongoing");
        assert_eq!(c.room_handle, "dm-room-123");
        assert_eq!(c.duration_ms, Some(45000));
    }
}
