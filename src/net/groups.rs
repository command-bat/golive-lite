//! Modificacao "Grupos e Comunidades": API REST /groups, /invites e canais.
//!
//! Os formatos seguem `group-sharescreen-api/server/groupRoutes.ts`: `GET /groups` (a lista do
//! trilho), `GET /groups/:id` (grupo, categorias, salas e quem esta em cada sala de voz),
//! `GET /groups/:id/members` e `GET /groups/:id/channels/:cid/messages` (`{ messages, authors }`).

use std::collections::HashMap;

use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::net::http_client::{request_json, url_encode_component};

/// `null` vira o valor padrao (um campo nulo nao derruba a lista inteira).
fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Um grupo do trilho (`GET /groups`) ou do diretorio publico.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupSummary {
    pub id: String,
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub icon_url: Option<String>,
    #[serde(default)]
    pub public: bool,
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub member_count: u64,
    #[serde(default)]
    pub online_count: u64,
    #[serde(default)]
    pub owner_id: Option<String>,
    #[serde(default)]
    pub unread: bool,
    #[serde(default)]
    pub mentions: u64,
    /// "screen" | "camera" | "voice": o selinho no icone quando ha gente em chamada.
    #[serde(default)]
    pub voice_activity: Option<String>,
    #[serde(default)]
    pub suspended: bool,
    #[serde(default)]
    pub member: bool,
}

/// Uma sala do grupo (`kind`: "text" | "voice").
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupChannel {
    pub id: String,
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default, alias = "type")]
    pub kind: String,
    #[serde(default)]
    pub category_id: Option<String>,
    #[serde(default)]
    pub position: f64,
    #[serde(default)]
    pub topic: Option<String>,
    #[serde(default)]
    pub unread: bool,
    #[serde(default)]
    pub mentions: u64,
    #[serde(default)]
    pub user_limit: u64,
    #[serde(default)]
    pub muted: bool,
    // Campos antigos do Lite (sem uso na API atual).
    #[serde(default)]
    pub category_name: Option<String>,
    #[serde(default)]
    pub room_name: Option<String>,
    #[serde(default)]
    pub voice_count: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupCategory {
    pub id: String,
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default)]
    pub position: f64,
}

/// Quem esta numa sala de voz (`GroupVoiceParticipant`).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupVoicePerson {
    #[serde(default)]
    pub user_id: String,
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub mic: bool,
    #[serde(default)]
    pub deafened: bool,
    #[serde(default)]
    pub camera: bool,
    #[serde(default)]
    pub screen: bool,
    #[serde(default)]
    pub sharing: bool,
    #[serde(default)]
    pub silenced: bool,
}

/// O cabecalho do grupo (`publicGroup`).
#[derive(Debug, Clone, Default)]
pub struct GroupInfo {
    pub name: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub banner_url: Option<String>,
    pub owner_id: String,
    pub member_count: u64,
    pub visibility: String,
    pub custom_invite: Option<String>,
    pub aura_count: u64,
    pub aura_level: u32,
    pub aura_channel_id: Option<String>,
    pub my_permissions: Vec<String>,
    /// Os cargos do grupo, do mais alto para o mais baixo (`rolesInOrder`).
    pub roles: Vec<GroupRole>,
}

#[derive(Debug, Clone, Default)]
pub struct GroupInviteItem {
    pub code: String,
    pub created_by_name: String,
    pub uses: u64,
    pub max_uses: Option<u64>,
    pub expires_at: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct GroupBanItem {
    pub user_id: String,
    pub name: String,
    pub username: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct GroupAuraState {
    pub count: u64,
    pub level: u32,
    pub active_by_me: bool,
    pub channel_id: Option<String>,
}

/// Um cargo (`GroupRoleInfo`): `hoist` = "Exibir separadamente" na lista de membros.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupRole {
    #[serde(default)]
    pub id: String,
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub hoist: bool,
}

/// O autor de uma mensagem (`GroupUser` em `authors`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupAuthor {
    #[serde(default)]
    pub id: String,
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub name_color: Option<String>,
    #[serde(default)]
    pub bot: bool,
    #[serde(default)]
    pub guest: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupMessage {
    pub id: String,
    /// `from` na API (`ChannelMessageDoc`).
    #[serde(default, alias = "from")]
    pub author_id: String,
    #[serde(default, alias = "fromName", alias = "displayName", alias = "username", deserialize_with = "nullable")]
    pub author_name: String,
    #[serde(default, alias = "content", alias = "text", deserialize_with = "nullable")]
    pub body: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default, alias = "ts")]
    pub created_at: u64,
    #[serde(default)]
    pub edited_at: Option<u64>,
    #[serde(default)]
    pub channel_id: String,
    #[serde(default)]
    pub attachments: Vec<ChatAttachment>,
    #[serde(default)]
    pub reply_to: Option<GroupReplyTo>,
    /// Quem a mensagem menciona (ids), ja resolvido pelo servidor.
    #[serde(default)]
    pub mentions: Vec<String>,
    /// `{ emoji: [ids] }`
    #[serde(default)]
    pub reactions: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub embeds: Vec<MessageEmbed>,
    #[serde(default)]
    pub pinned_at: Option<u64>,
}

/// Um arquivo anexado (`ChatAttachment`): `kind` "image" | "video" | "audio" | "file".
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatAttachment {
    #[serde(default)]
    pub url: String,
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default, rename = "type")]
    pub mime: String,
    #[serde(default)]
    pub kind: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupReplyTo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub from: String,
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default, deserialize_with = "nullable")]
    pub text: String,
    #[serde(default)]
    pub kind: Option<String>,
}

/// O cartao de um bot (`MessageEmbed`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageEmbed {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub color: Option<u32>,
    #[serde(default)]
    pub author: Option<EmbedText>,
    #[serde(default)]
    pub footer: Option<EmbedText>,
    #[serde(default)]
    pub fields: Vec<EmbedField>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedText {
    #[serde(default, alias = "text", deserialize_with = "nullable")]
    pub name: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedField {
    #[serde(default, deserialize_with = "nullable")]
    pub name: String,
    #[serde(default, deserialize_with = "nullable")]
    pub value: String,
    #[serde(default)]
    pub inline: bool,
}

/// O cartao de um link (`GET /dm/preview?url=`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkPreview {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub site_name: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupMember {
    #[serde(default, alias = "userId")]
    pub id: String,
    /// `null` para webhooks e convidados.
    #[serde(default, deserialize_with = "nullable")]
    pub username: String,
    /// `name` na API (`GroupUser`).
    #[serde(default, alias = "name", deserialize_with = "nullable")]
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
    #[serde(default)]
    pub name_color: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub bot: bool,
    #[serde(default)]
    pub guest: bool,
    #[serde(default)]
    pub role_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupAura {
    #[serde(default)]
    pub id: String,
    #[serde(default, deserialize_with = "nullable")]
    pub user_name: String,
    #[serde(default, alias = "note", alias = "content", deserialize_with = "nullable")]
    pub text: String,
}

pub type VoiceMap = HashMap<String, Vec<GroupVoicePerson>>;

pub enum GroupsEvent {
    MyGroupsLoaded(Result<Vec<GroupSummary>, String>),
    PublicGroupsLoaded(Result<Vec<GroupSummary>, String>),
    GroupDetailLoaded {
        group_id: String,
        info: GroupInfo,
        categories: Vec<GroupCategory>,
        channels: Vec<GroupChannel>,
        voice: VoiceMap,
        members: Vec<GroupMember>,
        auras: Vec<GroupAura>,
    },
    ChannelMessagesLoaded {
        channel_id: String,
        res: Result<(Vec<GroupMessage>, HashMap<String, GroupAuthor>), String>,
    },
    Mutated {
        msg: Result<String, String>,
        refresh_group: Option<String>,
    },
    /// Mensagem enviada, editada, apagada ou reagida: le a conversa de novo.
    MessagesChanged(Result<(), String>),
    /// Um arquivo subiu: (id local, token, anexo).
    Uploaded { local_id: u64, res: Result<(String, ChatAttachment), String> },
    LinkPreviewLoaded { url: String, preview: Option<LinkPreview> },
    InvitesLoaded(Result<Vec<GroupInviteItem>, String>),
    BansLoaded(Result<Vec<GroupBanItem>, String>),
    AuraLoaded(Result<GroupAuraState, String>),
    PinsLoaded { channel_id: String, res: Result<Vec<GroupMessage>, String> },
    SearchLoaded(Result<Vec<GroupMessage>, String>),
}

fn msg_path(group_id: &str, channel_id: &str, message_id: Option<&str>) -> String {
    let base = format!("/groups/{}/channels/{}/messages", url_encode_component(group_id), url_encode_component(channel_id));
    match message_id {
        Some(m) => format!("{base}/{}", url_encode_component(m)),
        None => base,
    }
}

/// Envia uma mensagem com texto, arquivos (tokens do upload) e a mensagem respondida.
#[allow(clippy::too_many_arguments)]
pub fn spawn_send_group_message(
    group_id: String,
    channel_id: String,
    text: String,
    attachments: Vec<String>,
    reply_to: Option<String>,
    mentions: Vec<String>,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-send".into())
        .spawn(move || {
            let mut body = json!({ "text": text.trim() });
            if !mentions.is_empty() {
                body["mentions"] = json!(mentions);
            }
            if !attachments.is_empty() {
                body["attachments"] = json!(attachments);
            }
            if let Some(r) = reply_to {
                body["replyTo"] = json!(r);
            }
            let res = request_json("POST", &msg_path(&group_id, &channel_id, None), Some(&token), Some(&body)).map(|_| ());
            let _ = tx.send(GroupsEvent::MessagesChanged(res));
            ctx.request_repaint();
        })
        .ok();
}

/// `PATCH` (editar, `{ text }`) ou `DELETE` de uma mensagem.
pub fn spawn_edit_or_delete_group_message(
    group_id: String,
    channel_id: String,
    message_id: String,
    new_text: Option<String>,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-edit".into())
        .spawn(move || {
            let path = msg_path(&group_id, &channel_id, Some(&message_id));
            let res = match new_text {
                Some(t) => request_json("PATCH", &path, Some(&token), Some(&json!({ "text": t.trim() }))),
                None => request_json("DELETE", &path, Some(&token), None),
            }
            .map(|_| ());
            let _ = tx.send(GroupsEvent::MessagesChanged(res));
            ctx.request_repaint();
        })
        .ok();
}

/// Reagir (`POST .../reactions { emoji }`) ou tirar a reacao (`DELETE ...?emoji=`).
#[allow(clippy::too_many_arguments)]
pub fn spawn_toggle_group_reaction(
    group_id: String,
    channel_id: String,
    message_id: String,
    emoji: String,
    on: bool,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-react".into())
        .spawn(move || {
            let path = format!("{}/reactions", msg_path(&group_id, &channel_id, Some(&message_id)));
            let res = if on {
                request_json("POST", &path, Some(&token), Some(&json!({ "emoji": emoji })))
            } else {
                request_json("DELETE", &format!("{path}?emoji={}", url_encode_component(&emoji)), Some(&token), None)
            }
            .map(|_| ());
            let _ = tx.send(GroupsEvent::MessagesChanged(res));
            ctx.request_repaint();
        })
        .ok();
}

/// Sobe um arquivo para o chat do grupo (`POST /uploads?for=groups`) e devolve o token do anexo.
pub fn spawn_upload_attachment(
    local_id: u64,
    path: std::path::PathBuf,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-upload".into())
        .spawn(move || {
            let res = (|| -> Result<(String, ChatAttachment), String> {
                let bytes = std::fs::read(&path).map_err(|e| format!("Nao foi possivel ler o arquivo: {e}"))?;
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "arquivo".into());
                let mime = mime_for(&name);
                let q = format!("/uploads?name={}&type={}&for=groups", url_encode_component(&name), url_encode_component(mime));
                let v = crate::net::http_client::post_bytes(&q, &token, &bytes)?;
                let tok = v
                    .get("token")
                    .and_then(|t| t.as_str())
                    .ok_or_else(|| "Resposta do envio sem token".to_string())?
                    .to_string();
                let att = v
                    .get("attachment")
                    .cloned()
                    .and_then(|a| serde_json::from_value::<ChatAttachment>(a).ok())
                    .unwrap_or(ChatAttachment { name, size: bytes.len() as u64, mime: mime.to_string(), ..Default::default() });
                Ok((tok, att))
            })();
            let _ = tx.send(GroupsEvent::Uploaded { local_id, res });
            ctx.request_repaint();
        })
        .ok();
}

/// O tipo do arquivo pela extensao (o servidor confere de novo).
pub fn mime_for(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "pdf" => "application/pdf",
        "txt" => "text/plain",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// O cartao de um link (`GET /dm/preview?url=`); `None` quando o link nao tem cartao.
pub fn spawn_link_preview(url: String, token: Option<String>, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-link-preview".into())
        .spawn(move || {
            let path = format!("/dm/preview?url={}", url_encode_component(&url));
            let preview = request_json("GET", &path, token.as_deref(), None)
                .ok()
                .and_then(|v| v.get("preview").cloned())
                .and_then(|p| serde_json::from_value::<LinkPreview>(p).ok())
                .filter(|p| p.title.as_deref().is_some_and(|t| !t.is_empty()));
            let _ = tx.send(GroupsEvent::LinkPreviewLoaded { url, preview });
            ctx.request_repaint();
        })
        .ok();
}


/// `voice: { channelId: [pessoas] }` de `GET /groups/:id` ou do evento `group-voice`.
pub fn parse_voice_map(v: Option<&Value>) -> VoiceMap {
    let mut out = VoiceMap::new();
    if let Some(obj) = v.and_then(|x| x.as_object()) {
        for (cid, people) in obj {
            if let Ok(list) = serde_json::from_value::<Vec<GroupVoicePerson>>(people.clone()) {
                out.insert(cid.clone(), list);
            }
        }
    }
    out
}

pub fn spawn_load_my_groups(token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-mine".into())
        .spawn(move || {
            let res = request_json("GET", "/groups", Some(&token), None).and_then(|v| {
                let arr = if v.is_array() { v } else { v.get("groups").cloned().unwrap_or_else(|| json!([])) };
                serde_json::from_value::<Vec<GroupSummary>>(arr).map_err(|e| format!("Falha ao ler grupos: {e}"))
            });
            let _ = tx.send(GroupsEvent::MyGroupsLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_load_public_groups(
    query: String,
    token: Option<String>,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-pub".into())
        .spawn(move || {
            let path = format!("/groups/public?q={}", url_encode_component(query.trim()));
            let res = request_json("GET", &path, token.as_deref(), None).and_then(|v| {
                let arr = if v.is_array() {
                    v
                } else {
                    v.get("groups").cloned().unwrap_or_else(|| json!([]))
                };
                serde_json::from_value::<Vec<GroupSummary>>(arr)
                    .map_err(|e| format!("Falha ao buscar grupos publicos: {e}"))
            });
            let _ = tx.send(GroupsEvent::PublicGroupsLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_load_group_detail(
    group_id: String,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-detail".into())
        .spawn(move || {
            let enc = url_encode_component(&group_id);
            // `GET /groups/:id`: o grupo, as categorias, as salas e quem esta em cada sala de voz.
            let detail = request_json("GET", &format!("/groups/{enc}"), Some(&token), None).ok();
            let mut info = GroupInfo::default();
            let mut categories = Vec::new();
            let mut channels = Vec::new();
            let mut voice = VoiceMap::new();
            if let Some(v) = detail.as_ref() {
                if let Some(g) = v.get("group") {
                    let s = |k: &str| g.get(k).and_then(|x| x.as_str()).map(str::to_string);
                    let my_perms = v
                        .get("me")
                        .and_then(|m| m.get("permissions"))
                        .and_then(|p| p.as_array())
                        .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
                        .unwrap_or_default();
                    info = GroupInfo {
                        name: s("name").unwrap_or_default(),
                        description: s("description").unwrap_or_default(),
                        icon_url: s("iconUrl"),
                        banner_url: s("bannerUrl"),
                        owner_id: s("ownerId").unwrap_or_default(),
                        member_count: g.get("memberCount").and_then(|x| x.as_u64()).unwrap_or(0),
                        visibility: s("visibility").unwrap_or_else(|| "private".to_string()),
                        custom_invite: s("customInvite"),
                        aura_count: g.get("auraCount").and_then(|x| x.as_u64()).unwrap_or(0),
                        aura_level: g.get("auraLevel").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                        aura_channel_id: s("auraChannelId"),
                        my_permissions: my_perms,
                        roles: {
                            let mut r: Vec<GroupRole> = g
                                .get("roles")
                                .and_then(|x| x.as_array())
                                .map(|a| a.iter().filter_map(|x| serde_json::from_value::<GroupRole>(x.clone()).ok()).collect())
                                .unwrap_or_default();
                            r.sort_by(|a, b| b.position.cmp(&a.position));
                            r
                        },
                    };
                }
                categories = v
                    .get("categories")
                    .cloned()
                    .and_then(|c| serde_json::from_value::<Vec<GroupCategory>>(c).ok())
                    .unwrap_or_default();
                channels = v
                    .get("channels")
                    .and_then(|c| c.as_array())
                    .map(|a| a.iter().filter_map(|c| serde_json::from_value::<GroupChannel>(c.clone()).ok()).collect())
                    .unwrap_or_default();
                voice = parse_voice_map(v.get("voice"));
            }
            let members = request_json("GET", &format!("/groups/{enc}/members"), Some(&token), None)
                .ok()
                .and_then(|v| {
                    let arr = if v.is_array() { v } else { v.get("members").cloned()? };
                    arr.as_array().map(|a| a.iter().filter_map(|m| serde_json::from_value::<GroupMember>(m.clone()).ok()).collect())
                })
                .unwrap_or_default();
            let _ = tx.send(GroupsEvent::GroupDetailLoaded {
                group_id,
                info,
                categories,
                channels,
                voice,
                members,
                auras: Vec::new(),
            });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_load_channel_messages(
    group_id: String,
    channel_id: String,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-msgs".into())
        .spawn(move || {
            let path = format!(
                "/groups/{}/channels/{}/messages",
                url_encode_component(&group_id),
                url_encode_component(&channel_id)
            );
            let res = request_json("GET", &path, Some(&token), None).map(|v| {
                let messages = v
                    .get("messages")
                    .and_then(|m| m.as_array())
                    .map(|a| a.iter().filter_map(|m| serde_json::from_value::<GroupMessage>(m.clone()).ok()).collect())
                    .unwrap_or_default();
                let authors = v
                    .get("authors")
                    .and_then(|a| a.as_object())
                    .map(|o| {
                        o.iter()
                            .filter_map(|(id, u)| serde_json::from_value::<GroupAuthor>(u.clone()).ok().map(|a| (id.clone(), a)))
                            .collect()
                    })
                    .unwrap_or_default();
                (messages, authors)
            });
            let _ = tx.send(GroupsEvent::ChannelMessagesLoaded { channel_id, res });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_send_channel_message(
    group_id: String,
    channel_id: String,
    body_text: String,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-send".into())
        .spawn(move || {
            let path = format!(
                "/groups/{}/channels/{}/messages",
                url_encode_component(&group_id),
                url_encode_component(&channel_id)
            );
            let res = request_json(
                "POST",
                &path,
                Some(&token),
                Some(&json!({ "text": body_text.trim() })),
            )
            .map(|_| String::new());
            let _ = tx.send(GroupsEvent::Mutated {
                msg: res,
                refresh_group: Some(group_id),
            });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_create_group(
    name: String,
    description: String,
    public: bool,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-new".into())
        .spawn(move || {
            let res = request_json(
                "POST",
                "/groups",
                Some(&token),
                Some(&json!({
                    "name": name.trim(),
                    "description": description.trim(),
                    "visibility": if public { "public" } else { "private" },
                })),
            )
            .map(|_| "Grupo criado!".to_string());
            let _ = tx.send(GroupsEvent::Mutated {
                msg: res,
                refresh_group: None,
            });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_join_group(
    group_id: String,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-join".into())
        .spawn(move || {
            let path = format!("/groups/{}/join", url_encode_component(&group_id));
            let res = request_json("POST", &path, Some(&token), Some(&json!({})))
                .map(|_| "Voce entrou no grupo!".to_string());
            let _ = tx.send(GroupsEvent::Mutated {
                msg: res,
                refresh_group: Some(group_id),
            });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_leave_group(
    group_id: String,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-leave".into())
        .spawn(move || {
            let path = format!("/groups/{}/leave", url_encode_component(&group_id));
            let res = request_json("POST", &path, Some(&token), Some(&json!({})))
                .map(|_| "Voce saiu do grupo.".to_string());
            let _ = tx.send(GroupsEvent::Mutated {
                msg: res,
                refresh_group: None,
            });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_accept_invite(
    code: String,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-inv".into())
        .spawn(move || {
            let clean = code
                .trim()
                .rsplit('/')
                .next()
                .unwrap_or(code.trim());
            let path = format!("/invites/{}/accept", url_encode_component(clean));
            let res = request_json("POST", &path, Some(&token), Some(&json!({})))
                .map(|_| "Convite aceito!".to_string());
            let _ = tx.send(GroupsEvent::Mutated {
                msg: res,
                refresh_group: None,
            });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_create_channel(
    group_id: String,
    name: String,
    kind: &'static str,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-ch".into())
        .spawn(move || {
            let path = format!("/groups/{}/channels", url_encode_component(&group_id));
            let res = request_json(
                "POST",
                &path,
                Some(&token),
                Some(&json!({ "name": name.trim(), "kind": kind })),
            )
            .map(|_| "Canal criado!".to_string());
            let _ = tx.send(GroupsEvent::Mutated {
                msg: res,
                refresh_group: Some(group_id),
            });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_load_aura(group_id: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-aura-get".into())
        .spawn(move || {
            let path = format!("/groups/{}/aura", url_encode_component(&group_id));
            let res = request_json("GET", &path, Some(&token), None).map(|v| GroupAuraState {
                count: v.get("count").or_else(|| v.get("auraCount")).and_then(|x| x.as_u64()).unwrap_or(0),
                level: v.get("level").or_else(|| v.get("auraLevel")).and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                active_by_me: v.get("activeByMe").or_else(|| v.get("mine")).and_then(|x| x.as_bool()).unwrap_or(false),
                channel_id: v.get("channelId").and_then(|x| x.as_str()).map(str::to_string),
            });
            let _ = tx.send(GroupsEvent::AuraLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_apply_aura(group_id: String, on: bool, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-aura-set".into())
        .spawn(move || {
            let path = format!("/groups/{}/aura", url_encode_component(&group_id));
            let res = if on {
                request_json("POST", &path, Some(&token), Some(&json!({}))).map(|_| "Aura ativada neste grupo!".to_string())
            } else {
                request_json("DELETE", &path, Some(&token), None).map(|_| "Aura removida do grupo.".to_string())
            };
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_set_aura_channel(group_id: String, channel_id: Option<String>, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-aura-ch".into())
        .spawn(move || {
            let path = format!("/groups/{}/aura/channel", url_encode_component(&group_id));
            let res = request_json("PUT", &path, Some(&token), Some(&json!({ "channelId": channel_id })))
                .map(|_| "Canal da Aura atualizado!".to_string());
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_update_group_settings(
    group_id: String,
    name: String,
    description: String,
    visibility: String,
    custom_invite: String,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-settings".into())
        .spawn(move || {
            let enc = url_encode_component(&group_id);
            let mut res = request_json(
                "PATCH",
                &format!("/groups/{enc}"),
                Some(&token),
                Some(&json!({ "name": name.trim(), "description": description.trim() })),
            )
            .map(|_| ());
            if res.is_ok() {
                res = request_json(
                    "PUT",
                    &format!("/groups/{enc}/visibility"),
                    Some(&token),
                    Some(&json!({ "visibility": visibility })),
                )
                .map(|_| ());
            }
            if res.is_ok() && !custom_invite.trim().is_empty() {
                res = request_json(
                    "PUT",
                    &format!("/groups/{enc}/custom-invite"),
                    Some(&token),
                    Some(&json!({ "code": custom_invite.trim() })),
                )
                .map(|_| ());
            }
            let _ = tx.send(GroupsEvent::Mutated {
                msg: res.map(|_| "Configurações do grupo salvas!".to_string()),
                refresh_group: Some(group_id),
            });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_delete_group(group_id: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-del".into())
        .spawn(move || {
            let path = format!("/groups/{}", url_encode_component(&group_id));
            let res = request_json("DELETE", &path, Some(&token), None).map(|_| "Grupo excluído.".to_string());
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: None });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_transfer_group(group_id: String, user_id: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-xfer".into())
        .spawn(move || {
            let path = format!("/groups/{}/transfer", url_encode_component(&group_id));
            let res = request_json("POST", &path, Some(&token), Some(&json!({ "userId": user_id })))
                .map(|_| "Posse transferida!".to_string());
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_create_role(group_id: String, name: String, color: String, hoist: bool, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-role-add".into())
        .spawn(move || {
            let path = format!("/groups/{}/roles", url_encode_component(&group_id));
            let res = request_json("POST", &path, Some(&token), Some(&json!({ "name": name.trim(), "color": color, "hoist": hoist })))
                .map(|_| "Cargo criado!".to_string());
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_delete_role(group_id: String, role_id: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-role-del".into())
        .spawn(move || {
            let path = format!("/groups/{}/roles/{}", url_encode_component(&group_id), url_encode_component(&role_id));
            let res = request_json("DELETE", &path, Some(&token), None).map(|_| "Cargo removido.".to_string());
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_set_member_roles(group_id: String, user_id: String, role_ids: Vec<String>, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-mroles".into())
        .spawn(move || {
            let path = format!("/groups/{}/members/{}/roles", url_encode_component(&group_id), url_encode_component(&user_id));
            let res = request_json("PUT", &path, Some(&token), Some(&json!({ "roleIds": role_ids })))
                .map(|_| "Cargos atualizados!".to_string());
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_kick_or_ban(group_id: String, user_id: String, ban_reason: Option<String>, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-mod".into())
        .spawn(move || {
            let enc_g = url_encode_component(&group_id);
            let enc_u = url_encode_component(&user_id);
            let res = if let Some(reason) = ban_reason {
                request_json("POST", &format!("/groups/{enc_g}/bans/{enc_u}"), Some(&token), Some(&json!({ "reason": reason.trim() })))
                    .map(|_| "Membro banido.".to_string())
            } else {
                request_json("POST", &format!("/groups/{enc_g}/members/{enc_u}/kick"), Some(&token), Some(&json!({})))
                    .map(|_| "Membro expulso.".to_string())
            };
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_load_bans(group_id: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-bans".into())
        .spawn(move || {
            let path = format!("/groups/{}/bans", url_encode_component(&group_id));
            let res = request_json("GET", &path, Some(&token), None).map(|v| {
                v.get("bans")
                    .and_then(|a| a.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|b| {
                                let uid = b.get("userId").or_else(|| b.get("id")).and_then(|x| x.as_str())?.to_string();
                                Some(GroupBanItem {
                                    user_id: uid,
                                    name: b.get("name").or_else(|| b.get("displayName")).and_then(|x| x.as_str()).unwrap_or("Usuário").to_string(),
                                    username: b.get("username").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                    reason: b.get("reason").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            });
            let _ = tx.send(GroupsEvent::BansLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_unban_member(group_id: String, user_id: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-unban".into())
        .spawn(move || {
            let path = format!("/groups/{}/bans/{}", url_encode_component(&group_id), url_encode_component(&user_id));
            let res = request_json("DELETE", &path, Some(&token), None).map(|_| "Banimento removido.".to_string());
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_load_invites(group_id: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-invs".into())
        .spawn(move || {
            let path = format!("/groups/{}/invites", url_encode_component(&group_id));
            let res = request_json("GET", &path, Some(&token), None).map(|v| {
                v.get("invites")
                    .and_then(|a| a.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|i| {
                                Some(GroupInviteItem {
                                    code: i.get("code")?.as_str()?.to_string(),
                                    created_by_name: i.get("createdByName").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                    uses: i.get("uses").and_then(|x| x.as_u64()).unwrap_or(0),
                                    max_uses: i.get("maxUses").and_then(|x| x.as_u64()),
                                    expires_at: i.get("expiresAt").and_then(|x| x.as_u64()),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            });
            let _ = tx.send(GroupsEvent::InvitesLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_create_invite(group_id: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-inv-new".into())
        .spawn(move || {
            let path = format!("/groups/{}/invites", url_encode_component(&group_id));
            let res = request_json("POST", &path, Some(&token), Some(&json!({}))).map(|_| "Convite criado!".to_string());
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_revoke_invite(group_id: String, code: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-inv-del".into())
        .spawn(move || {
            let path = format!("/groups/{}/invites/{}", url_encode_component(&group_id), url_encode_component(&code));
            let res = request_json("DELETE", &path, Some(&token), None).map(|_| "Convite revogado.".to_string());
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_manage_cat_or_channel(
    group_id: String,
    method: &'static str,
    subpath: String,
    body: Option<Value>,
    msg: &'static str,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    std::thread::Builder::new()
        .name("golive-grp-cat-ch".into())
        .spawn(move || {
            let path = format!("/groups/{}/{}", url_encode_component(&group_id), subpath);
            let res = request_json(method, &path, Some(&token), body.as_ref()).map(|_| msg.to_string());
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_mark_channel_read(group_id: String, channel_id: String, token: String) {
    std::thread::Builder::new()
        .name("golive-grp-read".into())
        .spawn(move || {
            let path = format!("/groups/{}/channels/{}/read", url_encode_component(&group_id), url_encode_component(&channel_id));
            let _ = request_json("POST", &path, Some(&token), Some(&json!({})));
        })
        .ok();
}

pub fn spawn_group_typing(group_id: String, channel_id: String, token: String) {
    std::thread::Builder::new()
        .name("golive-grp-typing".into())
        .spawn(move || {
            let path = format!("/groups/{}/channels/{}/typing", url_encode_component(&group_id), url_encode_component(&channel_id));
            let _ = request_json("POST", &path, Some(&token), Some(&json!({})));
        })
        .ok();
}

pub fn spawn_load_pins(group_id: String, channel_id: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-pins".into())
        .spawn(move || {
            let path = format!("/groups/{}/channels/{}/pins", url_encode_component(&group_id), url_encode_component(&channel_id));
            let res = request_json("GET", &path, Some(&token), None).map(|v| {
                v.get("messages")
                    .or_else(|| v.get("pins"))
                    .and_then(|a| a.as_array())
                    .map(|arr| arr.iter().filter_map(|m| serde_json::from_value::<GroupMessage>(m.clone()).ok()).collect())
                    .unwrap_or_default()
            });
            let _ = tx.send(GroupsEvent::PinsLoaded { channel_id, res });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_pin_message(group_id: String, channel_id: String, message_id: String, pinned: bool, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-pin".into())
        .spawn(move || {
            let path = format!(
                "/groups/{}/channels/{}/messages/{}/pin",
                url_encode_component(&group_id),
                url_encode_component(&channel_id),
                url_encode_component(&message_id)
            );
            let res = request_json("POST", &path, Some(&token), Some(&json!({ "pinned": pinned }))).map(|_| ());
            let _ = tx.send(GroupsEvent::MessagesChanged(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_search_group(group_id: String, query: String, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-search".into())
        .spawn(move || {
            let path = format!("/groups/{}/search?q={}", url_encode_component(&group_id), url_encode_component(query.trim()));
            let res = request_json("GET", &path, Some(&token), None).map(|v| {
                v.get("messages")
                    .and_then(|a| a.as_array())
                    .map(|arr| arr.iter().filter_map(|m| serde_json::from_value::<GroupMessage>(m.clone()).ok()).collect())
                    .unwrap_or_default()
            });
            let _ = tx.send(GroupsEvent::SearchLoaded(res));
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_mute_channel(group_id: String, channel_id: String, muted: bool, token: String, tx: mpsc::UnboundedSender<GroupsEvent>, ctx: egui::Context) {
    std::thread::Builder::new()
        .name("golive-grp-mute".into())
        .spawn(move || {
            let path = format!("/groups/{}/channels/{}/mute", url_encode_component(&group_id), url_encode_component(&channel_id));
            let res = request_json("PUT", &path, Some(&token), Some(&json!({ "muted": muted })))
                .map(|_| if muted { "Canal silenciado.".into() } else { "Notificações do canal reativadas.".into() });
            let _ = tx.send(GroupsEvent::Mutated { msg: res, refresh_group: Some(group_id) });
            ctx.request_repaint();
        })
        .ok();
}

pub fn spawn_post_aura(
    group_id: String,
    text: String,
    token: String,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    ctx: egui::Context,
) {
    let _ = text;
    spawn_apply_aura(group_id, true, token, tx, ctx);
}

pub fn build_group_voice_room_name(channel_id: &str, room_name: Option<&str>) -> String {
    if let Some(rn) = room_name.map(str::trim).filter(|s| !s.is_empty()) {
        rn.to_string()
    } else {
        format!("grp-{channel_id}")
    }
}

#[cfg(test)]
mod tests {
    use super::build_group_voice_room_name;

    #[test]
    fn formats_group_voice_room_handle() {
        assert_eq!(build_group_voice_room_name("abc123", None), "grp-abc123");
        assert_eq!(
            build_group_voice_room_name("abc123", Some("sala-x")),
            "sala-x"
        );
    }
}
