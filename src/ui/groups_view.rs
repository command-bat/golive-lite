//! Interface da modificacao "Grupos e Comunidades" (`mod_grupos`).
//!
//! Copia do layout de desktop do site (`components/groups/GroupAppShell.tsx`): a barra de cima
//! (casinha, divisor), e embaixo, em cartoes `rounded-xl border-zinc-800 bg-zinc-950` com `p-3 gap-3`:
//! o trilho de grupos (`GroupRail`, 70 px, icones 40 `rounded-xl`, a barrinha verde do aberto),
//! as salas do grupo (`GroupRoomsPanel`: categorias, salas de texto e de voz com quem esta nelas),
//! a sala de texto (`TextChannelView`: mensagens com os emojis personalizados `<:nome:id>`) e os
//! membros (`GroupMembersPanel`: Online / Offline).

use std::collections::{HashMap, HashSet};

use egui::{pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Layout, Pos2, Rect, RichText, Rounding, Sense, Stroke, Vec2};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use crate::app::GoLiveLiteApp;
use crate::net::groups::{
    build_group_voice_room_name, parse_voice_map, spawn_accept_invite, spawn_apply_aura,
    spawn_create_channel, spawn_create_group, spawn_create_invite, spawn_create_role,
    spawn_delete_group, spawn_delete_role, spawn_edit_or_delete_group_message, spawn_group_typing,
    spawn_join_group, spawn_kick_or_ban, spawn_leave_group, spawn_link_preview, spawn_load_aura,
    spawn_load_bans, spawn_load_channel_messages, spawn_load_group_detail, spawn_load_invites,
    spawn_load_my_groups, spawn_load_pins, spawn_load_public_groups, spawn_manage_cat_or_channel,
    spawn_mark_channel_read, spawn_mute_channel, spawn_pin_message, spawn_revoke_invite,
    spawn_search_group, spawn_send_channel_message, spawn_send_group_message,
    spawn_set_aura_channel, spawn_set_member_roles, spawn_toggle_group_reaction,
    spawn_transfer_group, spawn_unban_member, spawn_update_group_settings, spawn_upload_attachment,
    GroupAuraState, GroupAuthor, GroupBanItem, GroupCategory, GroupChannel, GroupInfo,
    GroupInviteItem, GroupMember, GroupMessage, GroupSummary, GroupsEvent, LinkPreview, VoiceMap,
};
use crate::ui::svg_icon;
use crate::ui::theme::SemiBoldExt;

// Paleta da sala nova do site.
const PAGE: Color32 = Color32::from_rgb(13, 17, 23);
const Z950: Color32 = Color32::from_rgb(22, 27, 34);
const Z900: Color32 = Color32::from_rgb(28, 34, 43);
const Z800: Color32 = Color32::from_rgb(42, 49, 60);
const Z700: Color32 = Color32::from_rgb(58, 66, 78);
const Z600: Color32 = Color32::from_rgb(82, 82, 91);
const Z500: Color32 = Color32::from_rgb(113, 113, 122);
const Z400: Color32 = Color32::from_rgb(161, 161, 170);
const Z300: Color32 = Color32::from_rgb(212, 212, 216);
const Z200: Color32 = Color32::from_rgb(228, 228, 231);
const Z100: Color32 = Color32::from_rgb(244, 244, 245);
const Z50: Color32 = Color32::from_rgb(250, 250, 250);
const EMERALD_500: Color32 = Color32::from_rgb(16, 185, 129);
const EMERALD_600: Color32 = Color32::from_rgb(5, 150, 105);
const RED_500: Color32 = Color32::from_rgb(239, 68, 68);
const RED_600: Color32 = Color32::from_rgb(220, 38, 38);
const BLUE_400: Color32 = Color32::from_rgb(96, 165, 250);
const GROUP_GAP_MS: u64 = 5 * 60 * 1000;

/// As cores do `GroupIcon` (pela id do grupo, para renomear nao mudar a cor).
const ICON_PALETTE: [Color32; 9] = [
    Color32::from_rgb(225, 29, 72),
    Color32::from_rgb(234, 88, 12),
    Color32::from_rgb(217, 119, 6),
    Color32::from_rgb(5, 150, 105),
    Color32::from_rgb(13, 148, 136),
    Color32::from_rgb(2, 132, 199),
    Color32::from_rgb(79, 70, 229),
    Color32::from_rgb(124, 58, 237),
    Color32::from_rgb(192, 38, 211),
];

fn icon_color(seed: &str) -> Color32 {
    let mut h: u32 = 0;
    for ch in seed.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(ch as u32);
    }
    ICON_PALETTE[(h % ICON_PALETTE.len() as u32) as usize]
}

/// `groupInitials`: as iniciais das duas primeiras palavras.
fn initials(name: &str) -> String {
    let s: String = name.split_whitespace().take(2).filter_map(|w| w.chars().next()).collect();
    if s.is_empty() { "?".into() } else { s.to_uppercase() }
}

fn semibold(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into()))
}
fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub struct GroupsModState {
    pub overlay_open: bool,
    pub show_dms: bool,
    pub show_explore: bool,
    pub show_create_group: bool,
    pub my_groups: Vec<GroupSummary>,
    pub public_groups: Vec<GroupSummary>,
    pub selected_group_id: Option<String>,
    pub info: GroupInfo,
    pub categories: Vec<GroupCategory>,
    pub channels: Vec<GroupChannel>,
    pub voice: VoiceMap,
    pub members: Vec<GroupMember>,
    pub active_channel_id: Option<String>,
    pub messages: Vec<GroupMessage>,
    pub authors: HashMap<String, GroupAuthor>,
    pub messages_loaded: bool,
    pub detail_loaded: bool,
    pub draft: String,
    pub invite_input: String,
    pub search_public: String,
    pub new_group_name: String,
    pub new_group_desc: String,
    pub new_group_public: bool,
    /// Criando uma sala nova ("text" | "voice") no grupo aberto.
    pub creating_channel: Option<&'static str>,
    pub new_chan_name: String,
    pub collapsed: HashSet<String>,
    /// A mensagem sendo respondida, a sendo editada e os arquivos da proxima mensagem.
    pub reply_to: Option<GroupMessage>,
    pub editing_id: Option<String>,
    pub pending: Vec<PendingFile>,
    next_local: u64,
    pick_rx: Option<std::sync::mpsc::Receiver<Vec<std::path::PathBuf>>>,
    /// Cartoes de link (`None`: o link nao tem cartao).
    pub previews: HashMap<String, Option<LinkPreview>>,
    previews_requested: HashSet<String>,
    pub mention_sel: usize,
    /// Nomes escolhidos nas sugestoes e o id de cada um: viram `<@id>` ao enviar.
    mention_map: Vec<(String, String)>,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,
    // Configuracoes / Aura / Fixadas / Busca / Typing
    pub settings_open: bool,
    pub settings_tab: u8,
    pub set_name: String,
    pub set_desc: String,
    pub set_public: bool,
    pub set_custom_invite: String,
    pub new_role_name: String,
    pub new_role_color: String,
    pub new_role_hoist: bool,
    pub new_cat_name: String,
    pub transfer_uid: String,
    pub invites: Vec<GroupInviteItem>,
    pub bans: Vec<GroupBanItem>,
    pub aura_state: GroupAuraState,
    pub pins_open: bool,
    pub pinned_messages: Vec<GroupMessage>,
    pub search_open: bool,
    pub search_query_group: String,
    pub search_results: Vec<GroupMessage>,
    pub emoji_picker_open: bool,
    pub typing_users: HashMap<String, (String, std::time::Instant)>,
    pub last_typing_sent: Option<std::time::Instant>,
    loaded_once: bool,
    tx: mpsc::UnboundedSender<GroupsEvent>,
    rx: mpsc::UnboundedReceiver<GroupsEvent>,
}

impl GroupsModState {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            overlay_open: false,
            show_dms: false,
            show_explore: false,
            show_create_group: false,
            my_groups: Vec::new(),
            public_groups: Vec::new(),
            selected_group_id: None,
            info: GroupInfo::default(),
            categories: Vec::new(),
            channels: Vec::new(),
            voice: VoiceMap::new(),
            members: Vec::new(),
            active_channel_id: None,
            messages: Vec::new(),
            authors: HashMap::new(),
            messages_loaded: false,
            detail_loaded: false,
            draft: String::new(),
            invite_input: String::new(),
            search_public: String::new(),
            new_group_name: String::new(),
            new_group_desc: String::new(),
            new_group_public: false,
            creating_channel: None,
            new_chan_name: String::new(),
            collapsed: HashSet::new(),
            reply_to: None,
            editing_id: None,
            pending: Vec::new(),
            next_local: 1,
            pick_rx: None,
            previews: HashMap::new(),
            previews_requested: HashSet::new(),
            mention_sel: 0,
            mention_map: Vec::new(),
            status_msg: None,
            error_msg: None,
            settings_open: false,
            settings_tab: 0,
            set_name: String::new(),
            set_desc: String::new(),
            set_public: false,
            set_custom_invite: String::new(),
            new_role_name: String::new(),
            new_role_color: "#10b981".to_string(),
            new_role_hoist: true,
            new_cat_name: String::new(),
            transfer_uid: String::new(),
            invites: Vec::new(),
            bans: Vec::new(),
            aura_state: GroupAuraState::default(),
            pins_open: false,
            pinned_messages: Vec::new(),
            search_open: false,
            search_query_group: String::new(),
            search_results: Vec::new(),
            emoji_picker_open: false,
            typing_users: HashMap::new(),
            last_typing_sent: None,
            loaded_once: false,
            tx,
            rx,
        }
    }

    pub fn open_group_by_id(&mut self, gid: &str, token: Option<String>, ctx: &egui::Context) {
        self.open_group(gid, token, ctx);
    }

    pub fn ensure_loaded(&mut self, token: Option<String>, ctx: &egui::Context) {
        if !self.loaded_once {
            if let Some(tok) = token {
                self.loaded_once = true;
                spawn_load_my_groups(tok, self.tx.clone(), ctx.clone());
            }
        }
    }

    pub fn open_messages(&mut self) {
        self.overlay_open = true;
        self.show_dms = true;
        self.show_explore = false;
        self.show_create_group = false;
    }

    fn open_group(&mut self, gid: &str, token: Option<String>, ctx: &egui::Context) {
        if self.selected_group_id.as_deref() != Some(gid) {
            self.selected_group_id = Some(gid.to_string());
            self.active_channel_id = None;
            self.messages.clear();
            self.authors.clear();
            self.channels.clear();
            self.categories.clear();
            self.voice.clear();
            self.members.clear();
            self.info = GroupInfo::default();
            self.detail_loaded = false;
            self.messages_loaded = false;
            self.creating_channel = None;
        }
        self.overlay_open = true;
        self.show_dms = false;
        self.show_explore = false;
        if let Some(tok) = token {
            spawn_load_group_detail(gid.to_string(), tok, self.tx.clone(), ctx.clone());
        }
    }

    fn open_channel(&mut self, cid: &str, token: Option<String>, ctx: &egui::Context) {
        if self.active_channel_id.as_deref() != Some(cid) {
            self.active_channel_id = Some(cid.to_string());
            self.messages.clear();
            self.messages_loaded = false;
            self.draft.clear();
            self.reply_to = None;
            self.editing_id = None;
            self.pending.clear();
        }
        if let (Some(gid), Some(tok)) = (self.selected_group_id.clone(), token) {
            self.pins_open = false;
            self.search_open = false;
            spawn_load_channel_messages(gid.clone(), cid.to_string(), tok.clone(), self.tx.clone(), ctx.clone());
            spawn_mark_channel_read(gid, cid.to_string(), tok);
        }
    }

    pub fn handle_ws_event(&mut self, ev: Value, token: Option<String>, ctx: &egui::Context) {
        let kind = ev.get("type").and_then(Value::as_str).unwrap_or_default();
        let gid_of = |v: &Value| v.get("groupId").and_then(Value::as_str).map(str::to_string);
        match kind {
            // Quem esta em cada sala de voz, ao vivo.
            "group-voice" => {
                if gid_of(&ev).as_deref() == self.selected_group_id.as_deref() && self.selected_group_id.is_some() {
                    self.voice = parse_voice_map(ev.get("voice"));
                }
                if let Some(tok) = token {
                    spawn_load_my_groups(tok, self.tx.clone(), ctx.clone());
                }
            }
            // Mensagem nova: entra direto na conversa aberta.
            "group-message" => {
                let msg = ev.get("message");
                let channel = msg.and_then(|m| m.get("channelId")).and_then(Value::as_str);
                if channel.is_some() && channel == self.active_channel_id.as_deref() {
                    if let Some(m) = msg.and_then(|m| serde_json::from_value::<GroupMessage>(m.clone()).ok()) {
                        if !self.messages.iter().any(|x| x.id == m.id) {
                            if let Some(a) = ev.get("author").and_then(|a| serde_json::from_value::<GroupAuthor>(a.clone()).ok()) {
                                self.authors.insert(m.author_id.clone(), a);
                            }
                            self.messages.push(m);
                        }
                    }
                } else if let Some(tok) = token {
                    spawn_load_my_groups(tok, self.tx.clone(), ctx.clone());
                }
            }
            "group-message-deleted" | "group-message-updated" | "group-message-reactions" => {
                if let (Some(gid), Some(cid), Some(tok)) = (self.selected_group_id.clone(), self.active_channel_id.clone(), token) {
                    if self.overlay_open {
                        spawn_load_channel_messages(gid, cid, tok, self.tx.clone(), ctx.clone());
                    }
                }
            }
            "group-typing" => {
                let cid = ev.get("channelId").and_then(Value::as_str);
                let uid = ev.get("userId").and_then(Value::as_str).unwrap_or("");
                let name = ev.get("name").or_else(|| ev.get("displayName")).and_then(Value::as_str).unwrap_or("Alguém");
                if cid == self.active_channel_id.as_deref() && !uid.is_empty() {
                    self.typing_users.insert(uid.to_string(), (name.to_string(), std::time::Instant::now()));
                }
            }
            "group-read" => {}
            _ if kind.starts_with("group-") || kind.starts_with("room-") => {
                if let Some(tok) = token {
                    spawn_load_my_groups(tok.clone(), self.tx.clone(), ctx.clone());
                    if let Some(gid) = self.selected_group_id.clone().filter(|_| self.overlay_open) {
                        spawn_load_group_detail(gid, tok, self.tx.clone(), ctx.clone());
                    }
                }
            }
            _ => {}
        }
    }

    pub fn drain_events(&mut self, token: Option<String>, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                GroupsEvent::MyGroupsLoaded(Ok(list)) => self.my_groups = list,
                GroupsEvent::MyGroupsLoaded(Err(e)) => self.error_msg = Some(e),
                GroupsEvent::PublicGroupsLoaded(Ok(list)) => self.public_groups = list,
                GroupsEvent::PublicGroupsLoaded(Err(e)) => self.error_msg = Some(e),
                GroupsEvent::GroupDetailLoaded { group_id, info, categories, channels, voice, members, .. } => {
                    if self.selected_group_id.as_deref() == Some(group_id.as_str()) {
                        self.info = info;
                        self.categories = categories;
                        self.channels = channels;
                        self.voice = voice;
                        self.members = members;
                        self.detail_loaded = true;
                        // Abre na primeira sala de texto, como o site.
                        let still_there = self.active_channel_id.as_ref().is_some_and(|c| self.channels.iter().any(|x| &x.id == c));
                        if !still_there {
                            if let Some(first) = self.channels.iter().find(|c| c.kind != "voice").map(|c| c.id.clone()) {
                                self.open_channel(&first, token.clone(), ctx);
                            }
                        }
                    }
                }
                GroupsEvent::ChannelMessagesLoaded { channel_id, res } => {
                    if self.active_channel_id.as_deref() == Some(channel_id.as_str()) {
                        self.messages_loaded = true;
                        match res {
                            Ok((list, authors)) => {
                                self.messages = list;
                                self.authors.extend(authors);
                            }
                            Err(e) => self.error_msg = Some(e),
                        }
                    }
                }
                GroupsEvent::Mutated { msg, refresh_group } => match msg {
                    Ok(m) => {
                        if !m.is_empty() {
                            self.status_msg = Some(m);
                        }
                        self.error_msg = None;
                        if let Some(tok) = token.clone() {
                            spawn_load_my_groups(tok.clone(), self.tx.clone(), ctx.clone());
                            if let Some(gid) = refresh_group {
                                spawn_load_group_detail(gid, tok, self.tx.clone(), ctx.clone());
                            }
                        }
                    }
                    Err(e) => self.error_msg = Some(e),
                },
                GroupsEvent::MessagesChanged(res) => match res {
                    Ok(()) => {
                        self.error_msg = None;
                        if let (Some(gid), Some(cid), Some(tok)) = (self.selected_group_id.clone(), self.active_channel_id.clone(), token.clone()) {
                            spawn_load_channel_messages(gid, cid, tok, self.tx.clone(), ctx.clone());
                        }
                    }
                    Err(e) => self.error_msg = Some(e),
                },
                GroupsEvent::Uploaded { local_id, res } => {
                    if let Some(p) = self.pending.iter_mut().find(|p| p.local_id == local_id) {
                        match res {
                            Ok((tok, att)) => {
                                p.token = Some(tok);
                                if att.size > 0 {
                                    p.size = att.size;
                                }
                            }
                            Err(e) => p.error = Some(e),
                        }
                    }
                }
                GroupsEvent::LinkPreviewLoaded { url, preview } => {
                    self.previews.insert(url, preview);
                }
                GroupsEvent::InvitesLoaded(Ok(list)) => self.invites = list,
                GroupsEvent::InvitesLoaded(Err(e)) => self.error_msg = Some(e),
                GroupsEvent::BansLoaded(Ok(list)) => self.bans = list,
                GroupsEvent::BansLoaded(Err(e)) => self.error_msg = Some(e),
                GroupsEvent::AuraLoaded(Ok(a)) => self.aura_state = a,
                GroupsEvent::AuraLoaded(Err(e)) => self.error_msg = Some(e),
                GroupsEvent::PinsLoaded { channel_id, res } => {
                    if self.active_channel_id.as_deref() == Some(channel_id.as_str()) {
                        match res {
                            Ok(list) => self.pinned_messages = list,
                            Err(e) => self.error_msg = Some(e),
                        }
                    }
                }
                GroupsEvent::SearchLoaded(res) => match res {
                    Ok(list) => self.search_results = list,
                    Err(e) => self.error_msg = Some(e),
                },
            }
        }
    }
}

// --- Texto com emojis personalizados (`splitEmojiTokens` do site) ---------------------------------

enum Seg<'a> {
    Text(&'a str),
    Emoji { id: &'a str, name: &'a str },
}

/// Separa `<:nome:id>` / `<a:nome:id>` do texto.
fn split_emoji_tokens(text: &str) -> Vec<Seg<'_>> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let body = after.strip_prefix("a:").or_else(|| after.strip_prefix(':'));
        let parsed = body.and_then(|b| {
            let end = b.find('>')?;
            let inner = &b[..end];
            let (name, id) = inner.split_once(':')?;
            let ok_name = !name.is_empty() && name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            let ok_id = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric());
            (ok_name && ok_id).then(|| (name, id, (after.len() - b.len()) + end + 1))
        });
        match parsed {
            Some((name, id, len)) => {
                if start > 0 {
                    out.push(Seg::Text(&rest[..start]));
                }
                out.push(Seg::Emoji { id, name });
                rest = &rest[start + 1 + len..];
            }
            None => {
                out.push(Seg::Text(&rest[..start + 1]));
                rest = &rest[start + 1..];
            }
        }
    }
    if !rest.is_empty() {
        out.push(Seg::Text(rest));
    }
    out
}

/// Os ids de emoji de um texto (para carregar as imagens antes de desenhar).
fn emoji_ids(text: &str, out: &mut Vec<String>) {
    for s in split_emoji_tokens(text) {
        if let Seg::Emoji { id, .. } = s {
            out.push(id.to_string());
        }
    }
}

// --- Pecas de desenho ------------------------------------------------------------------------------

/// `GroupIcon`: a foto do grupo, ou as iniciais na cor do grupo.
fn paint_group_icon(p: &egui::Painter, r: Rect, name: &str, seed: &str, tex: Option<egui::TextureId>, rounding: f32) {
    if let Some(t) = tex {
        // Cantos arredondados: um retangulo arredondado preenchido com a textura.
        p.add(egui::Shape::Rect(egui::epaint::RectShape {
            rect: r,
            rounding: Rounding::same(rounding),
            fill: Color32::WHITE,
            stroke: Stroke::NONE,
            blur_width: 0.0,
            fill_texture_id: t,
            uv: Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        }));
    } else {
        p.rect_filled(r, Rounding::same(rounding), icon_color(seed));
        let size = (r.width() * 0.36).max(11.0);
        p.text(r.center(), Align2::CENTER_CENTER, initials(name), semibold(size), Color32::WHITE);
    }
}

fn paint_avatar(p: &egui::Painter, r: Rect, tex: Option<egui::TextureId>, name: &str) {
    if let Some(t) = tex {
        crate::ui::icons::paint_circular_avatar(p, r, t, Stroke::NONE);
    } else {
        p.circle_filled(r.center(), r.width() / 2.0, Z800);
        p.text(r.center(), Align2::CENTER_CENTER, name.chars().next().unwrap_or('?').to_uppercase().to_string(), semibold(r.width() * 0.45), Z300);
    }
}

fn truncated(ui: &egui::Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(1.0));
    ui.fonts(|f| f.layout_job(job))
}

fn card(ui: &mut egui::Ui, r: Rect) {
    ui.painter().rect(r, Rounding::same(12.0), Z950, Stroke::new(1.0_f32, Z800));
}

/// `hh:mm` no fuso do computador.
fn time_label(ts: u64) -> String {
    let off = local_offset_minutes();
    let mins = ((ts as i64 / 60_000) + off).rem_euclid(1440);
    format!("{:02}:{:02}", mins / 60, mins % 60)
}

fn local_offset_minutes() -> i64 {
    #[repr(C)]
    struct St {
        y: u16,
        mo: u16,
        dw: u16,
        d: u16,
        h: u16,
        mi: u16,
        s: u16,
        ms: u16,
    }
    #[cfg(target_os = "windows")]
    extern "system" {
        fn GetLocalTime(t: *mut St);
        fn GetSystemTime(t: *mut St);
    }
    #[cfg(target_os = "windows")]
    unsafe {
        let mut l: St = std::mem::zeroed();
        let mut u: St = std::mem::zeroed();
        GetLocalTime(&mut l);
        GetSystemTime(&mut u);
        let mut diff = (l.h as i64 * 60 + l.mi as i64) - (u.h as i64 * 60 + u.mi as i64);
        if l.d != u.d {
            let ahead = (l.d > u.d && !(u.d > 27 && l.d == 1)) || (l.d == 1 && u.d > 27);
            diff += if ahead { 1440 } else { -1440 };
        }
        diff
    }
    #[cfg(not(target_os = "windows"))]
    {
        0
    }
}

#[derive(Default)]
struct Clicks {
    close: bool,
    /// Voltar para a chamada (o quadrado verde do trilho).
    back_to_room: bool,
    next_mention: bool,
    /// "Buscar em grupos publicos" com o texto da busca do trilho.
    search_public_groups: Option<String>,
    open_group: Option<String>,
    open_dms: bool,
    select_dm: Option<(String, String)>,
    explore: bool,
    create: bool,
    open_channel: Option<String>,
    join_voice: Option<(String, String)>,
    send: Option<(String, String, String)>,
    leave: Option<String>,
    profile: Option<String>,
    new_channel: Option<(String, String, &'static str)>,
    join_public: Option<String>,
    search_public: bool,
    send_full: Option<(String, String, String, Vec<String>, Option<String>, bool)>,
    edit_msg: Option<(String, String, String, String)>,
    delete_msg: Option<(String, String, String)>,
    react: Option<(String, String, String, String, bool)>,
    attach: bool,
    open_settings: Option<String>,
    load_pins: Option<(String, String)>,
    pin_msg: Option<(String, String, String, bool)>,
    search_group: Option<(String, String)>,
    mute_channel: Option<(String, String, bool)>,
    kick_ban: Option<(String, String, Option<String>)>,
    set_member_roles: Option<(String, String, Vec<String>)>,
    dm_user: Option<(String, String)>,
    typing: Option<(String, String)>,
    call_mic: bool,
    call_deafen: bool,
    call_screen: bool,
    call_camera: bool,
    call_hangup: bool,
}

/// Um item do trilho (`tileBase`): `h-12 rounded-xl px-1`, fundo zinc-900 no aberto, a barrinha
/// verde na borda direita e os selinhos do icone.
#[allow(clippy::too_many_arguments)]
/// `border-dashed`: o contorno tracejado de um retangulo.
fn dashed_rect(p: &egui::Painter, r: Rect, col: Color32) {
    let st = Stroke::new(1.0_f32, col);
    let r = r.shrink(0.5);
    for (a, b) in [(r.left_top(), r.right_top()), (r.right_top(), r.right_bottom()), (r.right_bottom(), r.left_bottom()), (r.left_bottom(), r.left_top())] {
        p.extend(egui::Shape::dashed_line(&[a, b], st, 4.0, 3.0));
    }
}

fn rail_tile(
    ui: &mut egui::Ui,
    rail_w: f32,
    active: bool,
    tip: &str,
    paint: impl FnOnce(&egui::Painter, Rect),
) -> bool {
    let (row, resp) = ui.allocate_exact_size(vec2(rail_w - 14.0, 48.0), Sense::click());
    if active {
        ui.painter().rect_filled(row, Rounding::same(12.0), Z900);
    } else if resp.hovered() {
        ui.painter().rect_filled(row, Rounding::same(12.0), Z900.gamma_multiply(0.7));
    }
    let face = Rect::from_min_size(pos2(row.left() + 4.0, row.center().y - 20.0), vec2(40.0, 40.0));
    paint(ui.painter(), face);
    if active {
        let bar = Rect::from_min_max(pos2(row.right() + 7.0 - 4.0, row.center().y - 14.0), pos2(row.right() + 7.0, row.center().y + 14.0));
        ui.painter().rect_filled(bar, Rounding { nw: 2.0, sw: 2.0, ne: 0.0, se: 0.0 }, EMERALD_500);
    }
    resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// O trilho de grupos (`GroupRail`, 70 px): Explorar, Seus grupos, e o "+" de criar/entrar.
#[allow(clippy::too_many_arguments)]
fn render_rail_inner(
    ui: &mut egui::Ui,
    rect: Rect,
    st: &GroupsModState,
    icons: &HashMap<String, egui::TextureId>,
    in_call_group: Option<&str>,
    page_open: bool,
    room_call: Option<(&str, bool)>,
    dm_badge: Option<u64>,
    c: &mut Clicks,
) {
    card(ui, rect);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(vec2(7.0, 7.0))).layout(Layout::top_down(Align::Min)));
    ui.spacing_mut().item_spacing.y = 6.0;
    let rail_w = rect.width();
    // A busca (`RailSearch`): a lupa abre o campo ao lado do trilho.
    let search_open_id = egui::Id::new("grp_rail_search_open");
    let query_id = egui::Id::new("grp_rail_query");
    let mut search_open = ui.data(|d| d.get_temp::<bool>(search_open_id)).unwrap_or(false);
    let mut query = ui.data(|d| d.get_temp::<String>(query_id)).unwrap_or_default();
    let search_top = ui.cursor().top();
    if rail_tile(&mut ui, rail_w, search_open, "Buscar seus grupos", |p, f| {
        if !search_open {
            p.rect_filled(f, Rounding::same(12.0), Z900);
        }
        svg_icon::paint(p, "md_search", svg_icon::MD_SEARCH, f.center(), 20.0, if search_open { Z100 } else { Z400 });
    }) {
        search_open = !search_open;
        if !search_open {
            query.clear();
        }
    }
    // Mensagens diretas (atalho `/groups/messages/`)
    if let Some(unread) = dm_badge {
        let active_dm = page_open && st.show_dms;
        if rail_tile(&mut ui, rail_w, active_dm, "Mensagens diretas", |p, f| {
            if !active_dm {
                p.rect_filled(f, Rounding::same(12.0), Z900);
            }
            svg_icon::paint(
                p,
                "md_chat_bubble_outline",
                svg_icon::MD_CHAT_BUBBLE_OUTLINE,
                f.center(),
                20.0,
                if active_dm { EMERALD_500 } else { Z300 },
            );
            if unread > 0 {
                let label = if unread > 99 { "99+".to_string() } else { unread.to_string() };
                let gal = p.layout_no_wrap(label, semibold(10.0), Color32::WHITE);
                let w = (gal.size().x + 8.0).max(18.0);
                let b = Rect::from_min_size(pos2(f.right() + 6.0 - w, f.top() - 6.0), vec2(w, 18.0));
                p.rect(b, Rounding::same(9.0), EMERALD_600, Stroke::new(2.0_f32, Z950));
                p.galley(b.center() - gal.size() / 2.0, gal, Color32::WHITE);
            }
        }) {
            c.open_dms = true;
        }
    }
    // Explorar grupos (o globo)
    if rail_tile(&mut ui, rail_w, page_open && !st.show_dms && st.show_explore, "Explorar grupos", |p, f| {
        p.rect_filled(f, Rounding::same(12.0), Z900);
        crate::ui::icons::paint_globe(p, f.center(), 20.0, Z300);
    }) {
        c.explore = true;
    }
    // A chamada em que a pessoa esta (`bg-emerald-600`, a inicial e o alto-falante no canto)
    if let Some((name, active)) = room_call {
        let initial = name.chars().next().map(|ch| ch.to_uppercase().to_string()).unwrap_or_default();
        if rail_tile(&mut ui, rail_w, active, &format!("{name}\nVocê está nesta sala"), |p, f| {
            p.rect_filled(f, Rounding::same(12.0), EMERALD_600);
            if initial.is_empty() {
                svg_icon::paint(p, "md_volume_up", svg_icon::MD_VOLUME_UP, f.center(), 20.0, Color32::WHITE);
            } else {
                p.text(f.center(), Align2::CENTER_CENTER, &initial, semibold(16.0), Color32::WHITE);
            }
            let b = pos2(f.right() + 4.0 - 9.0, f.bottom() + 4.0 - 9.0);
            p.circle(b, 9.0, Z950, Stroke::new(2.0_f32, Z950));
            svg_icon::paint(p, "md_volume_up", svg_icon::MD_VOLUME_UP, b, 12.0, Color32::from_rgb(52, 211, 153));
        }) {
            c.back_to_room = true;
        }
    }
    // Ir para a proxima mencao (`bg-red-600`, o @ e o total no canto)
    let total_mentions: u64 = st.my_groups.iter().filter(|g| !g.suspended).map(|g| g.mentions).sum();
    if total_mentions > 0 {
        let label = if total_mentions == 1 { "1 menção".to_string() } else { format!("{total_mentions} menções") };
        if rail_tile(&mut ui, rail_w, false, &format!("Ir para a próxima menção\n{label}"), |p, f| {
            p.rect_filled(f, Rounding::same(12.0), RED_600);
            svg_icon::paint(p, "md_alternate_email", svg_icon::MD_ALTERNATE_EMAIL, f.center(), 20.0, Color32::WHITE);
            let n = if total_mentions > 99 { "99+".to_string() } else { total_mentions.to_string() };
            let gal = p.layout_no_wrap(n, semibold(10.0), RED_600);
            let w = (gal.size().x + 8.0).max(18.0);
            let b = Rect::from_min_size(pos2(f.right() + 6.0 - w, f.top() - 6.0), vec2(w, 18.0));
            p.rect(b, Rounding::same(9.0), Z950, Stroke::new(2.0_f32, Z950));
            p.galley(b.center() - gal.size() / 2.0, gal, RED_600);
        }) {
            c.next_mention = true;
        }
    }
    // Os grupos que batem com a busca (todas as palavras no nome)
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    let filtering = search_open && !words.is_empty();
    let matches = |name: &str| {
        let n = name.to_lowercase();
        words.iter().all(|w| n.contains(w.as_str()))
    };
    if search_open {
        let first_match = st.my_groups.iter().find(|g| matches(&g.name)).map(|g| g.id.clone());
        let any_match = first_match.is_some();
        egui::Area::new(egui::Id::new("grp_rail_search_box"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(rect.right() + 8.0, search_top))
            .show(ui.ctx(), |ui| {
                egui::Frame::none()
                    .fill(Z950)
                    .stroke(Stroke::new(1.0_f32, Z700))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::same(8.0))
                    .show(ui, |ui| {
                        ui.set_width(232.0);
                        let te = ui.add(
                            egui::TextEdit::singleline(&mut query)
                                .hint_text(RichText::new("Buscar seus grupos").color(Z500))
                                .font(regular(14.0))
                                .text_color(Z50)
                                .frame(false)
                                .char_limit(100)
                                .desired_width(232.0),
                        );
                        let enter = te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if !te.has_focus() && !enter {
                            te.request_focus();
                        }
                        if enter {
                            if let Some(id) = first_match.clone() {
                                c.open_group = Some(id);
                                search_open = false;
                                query.clear();
                            }
                        }
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            if query.is_empty() {
                                search_open = false;
                            } else {
                                query.clear();
                            }
                        }
                        if !query.trim().is_empty() {
                            ui.add_space(6.0);
                            if !any_match {
                                ui.label(RichText::new("Nenhum dos seus grupos").size(12.0).color(Z400));
                                ui.add_space(4.0);
                            }
                            // `border border-dashed rounded-lg px-2.5 py-2 text-xs`
                            let (r, resp) = ui.allocate_exact_size(vec2(232.0, 34.0), Sense::click());
                            if resp.hovered() {
                                ui.painter().rect_filled(r, Rounding::same(8.0), Z900);
                            }
                            dashed_rect(ui.painter(), r, if resp.hovered() { Z500 } else { Z700 });
                            svg_icon::paint(ui.painter(), "md_search", svg_icon::MD_SEARCH, pos2(r.left() + 18.0, r.center().y), 16.0, Z400);
                            ui.painter().text(pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, "Buscar em grupos públicos", semibold(12.0), if resp.hovered() { Z100 } else { Z400 });
                            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                                c.search_public_groups = Some(query.trim().to_string());
                                search_open = false;
                                query.clear();
                            }
                        }
                    });
            });
    }
    ui.data_mut(|d| {
        d.insert_temp(search_open_id, search_open);
        d.insert_temp(query_id, query.clone());
    });
    let y = ui.cursor().top() + 2.0;
    ui.painter().hline((rect.left() + 12.0)..=(rect.right() - 12.0), y, Stroke::new(1.0_f32, Z800));
    ui.add_space(6.0);
    let list_h = (rect.bottom() - ui.cursor().top() - 7.0 - 60.0).max(48.0);
    egui::ScrollArea::vertical()
        .id_salt("group_rail_scroll")
        .max_height(list_h)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .show(&mut ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for g in st.my_groups.iter().filter(|g| !filtering || matches(&g.name)) {
                let active = page_open && !st.show_dms && !st.show_explore && st.selected_group_id.as_deref() == Some(g.id.as_str());
                let tex = icons.get(&g.id).copied();
                let in_call = in_call_group == Some(g.id.as_str());
                if rail_tile(ui, rail_w, active, &g.name, |p, f| {
                    paint_group_icon(p, f, &g.name, &g.id, tex, 12.0);
                    // Menções (vermelho) ou nao lidas (o pontinho)
                    if g.mentions > 0 {
                        let label = if g.mentions > 99 { "99+".to_string() } else { g.mentions.to_string() };
                        let gal = p.layout_no_wrap(label, semibold(10.0), Color32::WHITE);
                        let w = (gal.size().x + 8.0).max(18.0);
                        let b = Rect::from_min_size(pos2(f.right() + 6.0 - w, f.bottom() - 14.0), vec2(w, 18.0));
                        p.rect(b, Rounding::same(9.0), RED_600, Stroke::new(2.0_f32, Z950));
                        p.galley(b.center() - gal.size() / 2.0, gal, Color32::WHITE);
                    } else if g.unread {
                        p.circle(pos2(f.right() + 1.0, f.top() + 1.0), 5.0, Z50, Stroke::new(2.0_f32, Z950));
                    }
                    // Em chamada: o fone verde no canto
                    if in_call || g.voice_activity.is_some() {
                        let b = Rect::from_center_size(pos2(f.left() + 3.0, f.bottom() - 3.0), vec2(18.0, 18.0));
                        let bg = match g.voice_activity.as_deref() {
                            Some("screen") => RED_600,
                            _ => EMERALD_600,
                        };
                        p.circle(b.center(), 9.0, bg, Stroke::new(2.0_f32, Z950));
                        svg_icon::paint(p, "md_volume_up", svg_icon::MD_VOLUME_UP, b.center(), 12.0, Color32::WHITE);
                    }
                }) {
                    c.open_group = Some(g.id.clone());
                }
            }
        });
    // Embaixo: criar ou entrar num grupo
    let y = rect.bottom() - 7.0 - 48.0 - 6.0;
    ui.painter().hline((rect.left() + 12.0)..=(rect.right() - 12.0), y, Stroke::new(1.0_f32, Z800));
    let mut bottom = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(rect.left() + 7.0, y + 6.0), pos2(rect.right() - 7.0, rect.bottom() - 7.0))));
    if rail_tile(&mut bottom, rail_w, page_open && st.show_create_group, "Criar ou entrar em um grupo", |p, f| {
        p.rect_filled(f, Rounding::same(12.0), Z900);
        svg_icon::paint(p, "md_add", svg_icon::MD_ADD, f.center(), 22.0, EMERALD_500);
    }) {
        c.create = true;
    }
}

/// O trilho na tela inicial e na sala (o mesmo do site dentro do shell de grupos).
pub fn render_group_rail(app: &mut GoLiveLiteApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_GRUPOS) {
        return;
    }
    let token = app.config.account_token.clone();
    let icons = group_icons(app);
    let in_call = in_call_group(app);
    let room_call = room_call_of(app);
    #[cfg(feature = "mod_mensagens")]
    let dm_badge = if app.has_modification(crate::config::MOD_MENSAGENS) && app.logged_account.is_some() {
        Some(app.dm_mod.as_ref().map_or(0, |d| d.total_unread))
    } else {
        None
    };
    #[cfg(not(feature = "mod_mensagens"))]
    let dm_badge: Option<u64> = None;
    #[cfg(feature = "mod_mensagens")]
    let is_dm_call = app
        .dm_mod
        .as_ref()
        .is_some_and(|d| d.ongoing_dm_call.is_some());
    #[cfg(not(feature = "mod_mensagens"))]
    let is_dm_call = false;
    let Some(st) = app.groups_mod.as_mut() else { return };
    st.ensure_loaded(token.clone(), ctx);
    st.drain_events(token.clone(), ctx);
    let mut c = Clicks::default();
    let rect = ui.max_rect();
    let page_open = st.overlay_open;
    render_rail_inner(ui, rect, st, &icons, in_call.as_deref(), page_open, room_call.as_ref().map(|(n, a)| (n.as_str(), *a)), dm_badge, &mut c);
    if apply_rail_clicks(st, c, token, ctx) {
        if is_dm_call {
            st.open_messages();
        } else {
            app.room_docked = false;
        }
    }
}

/// Aplica os cliques do trilho; devolve se a pessoa pediu para voltar a chamada.
fn apply_rail_clicks(st: &mut GroupsModState, c: Clicks, token: Option<String>, ctx: &egui::Context) -> bool {
    let mut open_group = c.open_group;
    if c.next_mention {
        // O proximo grupo com mencao depois do aberto, dando a volta no fim
        let active = st.selected_group_id.as_deref().and_then(|id| st.my_groups.iter().position(|g| g.id == id));
        let holds = |g: &GroupSummary| !g.suspended && g.mentions > 0;
        let next = st
            .my_groups
            .iter()
            .enumerate()
            .find(|(i, g)| active.map_or(true, |a| *i > a) && holds(g))
            .or_else(|| st.my_groups.iter().enumerate().find(|(_, g)| holds(g)))
            .map(|(_, g)| g.id.clone());
        if next.is_some() {
            open_group = next;
        }
    }
    if let Some(q) = c.search_public_groups {
        st.search_public = q;
        st.overlay_open = true;
        st.show_dms = false;
        st.show_explore = true;
        st.show_create_group = false;
        spawn_load_public_groups(st.search_public.clone(), token.clone(), st.tx.clone(), ctx.clone());
    }
    if c.open_dms {
        st.open_messages();
    }
    if let Some(gid) = open_group {
        st.show_create_group = false;
        st.open_group(&gid, token.clone(), ctx);
    }
    if c.explore {
        st.overlay_open = true;
        st.show_dms = false;
        st.show_explore = true;
        st.show_create_group = false;
        spawn_load_public_groups(st.search_public.clone(), token, st.tx.clone(), ctx.clone());
    } else if c.create {
        st.show_create_group = !st.show_create_group;
    }
    if c.back_to_room {
        st.overlay_open = false;
        st.show_dms = false;
        st.show_explore = false;
    }
    c.back_to_room
}

/// A sala em que a pessoa esta (fora das salas de voz de grupo) e se ela esta na tela agora.
fn room_call_of(app: &GoLiveLiteApp) -> Option<(String, bool)> {
    let room = app.current_room.as_deref()?;
    if room.starts_with("grp-") {
        return None;
    }
    let name = app
        .call_dock_label
        .clone()
        .unwrap_or_else(|| crate::net::protocol::split_private_room_handle(room).map(|(n, _)| n.to_string()).unwrap_or_else(|| room.to_string()));
    let on_screen = !app.room_docked && !app.groups_mod.as_ref().is_some_and(|s| s.overlay_open);
    Some((name, on_screen))
}

fn group_icons(app: &mut GoLiveLiteApp) -> HashMap<String, egui::TextureId> {
    let wanted: Vec<(String, String)> = app
        .groups_mod
        .as_ref()
        .map(|st| {
            st.my_groups
                .iter()
                .filter_map(|g| g.icon_url.clone().map(|u| (g.id.clone(), u)))
                .chain(st.public_groups.iter().filter_map(|g| g.icon_url.clone().map(|u| (g.id.clone(), u))))
                .take(80)
                .collect()
        })
        .unwrap_or_default();
    let mut out = HashMap::new();
    for (id, url) in wanted {
        if let Some(t) = app.resolve_and_load_image(&url, 96) {
            out.insert(id, t);
        }
    }
    out
}

/// O grupo da chamada atual (sala de voz `grp-<canal>` de um grupo carregado).
fn in_call_group(app: &GoLiveLiteApp) -> Option<String> {
    let room = app.current_room.as_deref()?;
    let cid = room.strip_prefix("grp-")?;
    let st = app.groups_mod.as_ref()?;
    st.channels.iter().any(|c| c.id == cid).then(|| st.selected_group_id.clone()).flatten()
}

/// A pagina de grupos (o shell do site). Por cima da tela inicial ou da sala.
pub fn render_groups_overlay(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_GRUPOS) {
        return;
    }
    let token = app.config.account_token.clone();
    if let Some(st) = app.groups_mod.as_mut() {
        st.drain_events(token.clone(), ctx);
    }
    // O "+" do trilho abre o dialogo mesmo com a pagina fechada.
    if app.groups_mod.as_ref().is_some_and(|s| s.show_create_group) {
        render_create_dialog(app, ctx);
    }
    if !app.groups_mod.as_ref().is_some_and(|s| s.overlay_open) {
        return;
    }
    // Nao cobre a chamada: na sala, a pagina de grupos so aparece com a chamada encaixada.
    if app.current_room.is_some() && !app.room_docked {
        #[cfg(feature = "mod_paginas_golive")]
        if app.has_modification(crate::config::MOD_PAGINAS_GOLIVE) {
            app.room_docked = true;
        }
    }
    let logged_in = token.is_some() && app.logged_account.is_some();
    let my_id = app.self_user_id.clone().unwrap_or_default();
    #[cfg(feature = "mod_chat_avancado")]
    let has_chat_adv = app.has_modification(crate::config::MOD_CHAT_AVANCADO);
    #[cfg(not(feature = "mod_chat_avancado"))]
    let has_chat_adv = false;
    let icons = group_icons(app);
    let in_call = in_call_group(app);
    let room_call = room_call_of(app);
    let current_room = app.current_room.clone();

    // Fotos (autores, membros, quem esta na chamada) e emojis das mensagens visiveis.
    let (avatar_urls, emoji_list, banner): (Vec<(String, Option<String>)>, Vec<String>, Option<String>) = app
        .groups_mod
        .as_ref()
        .map(|st| {
            let mut v: Vec<(String, Option<String>)> = st.authors.iter().map(|(id, a)| (id.clone(), a.avatar_url.clone())).collect();
            v.extend(st.members.iter().take(60).map(|m| (m.id.clone(), m.avatar_url.clone())));
            for people in st.voice.values() {
                v.extend(people.iter().map(|p| (p.user_id.clone(), p.avatar_url.clone())));
            }
            let mut e = Vec::new();
            for m in st.messages.iter().rev().take(80) {
                emoji_ids(&m.body, &mut e);
                for k in m.reactions.keys() {
                    emoji_ids(k, &mut e);
                }
            }
            e.sort();
            e.dedup();
            e.truncate(60);
            (v, e, st.info.banner_url.clone())
        })
        .unwrap_or_default();
    let mut avatars: HashMap<String, egui::TextureId> = HashMap::new();
    for (id, url) in avatar_urls {
        if avatars.contains_key(&id) {
            continue;
        }
        if let Some(t) = app.resolve_and_load_avatar(url.as_deref()) {
            avatars.insert(id, t);
        }
    }
    let base = crate::net::http_client::http_base();
    let mut emojis: HashMap<String, egui::TextureId> = HashMap::new();
    for id in emoji_list {
        if let Some(t) = app.resolve_and_load_image(&format!("{}/emojis/{}", base.trim_end_matches('/'), id), 96) {
            emojis.insert(id, t);
        }
    }
    let banner_tex = banner.and_then(|u| app.resolve_and_load_image(&u, 480));
    // Imagens das mensagens visiveis (fotos, GIFs, embeds, cartoes de link), com o tamanho.
    let pic_urls: Vec<String> = app
        .groups_mod
        .as_ref()
        .map(|st| {
            let mut v = Vec::new();
            for m in st.messages.iter().rev().take(60) {
                if m.kind.as_deref() == Some("gif") {
                    v.extend(m.url.clone());
                }
                v.extend(m.images.iter().cloned());
                v.extend(m.attachments.iter().filter(|a| a.kind == "image" || a.mime.starts_with("image/")).map(|a| a.url.clone()));
                for e in &m.embeds {
                    v.extend(e.image.clone().or_else(|| e.thumbnail.clone()));
                }
                if let Some(Some(p)) = first_url(&m.body).and_then(|u| st.previews.get(&u)) {
                    v.extend(p.image.clone());
                }
            }
            v.truncate(60);
            v
        })
        .unwrap_or_default();
    let mut images: HashMap<String, (egui::TextureId, Vec2)> = HashMap::new();
    for u in pic_urls {
        if let Some(t) = app.resolve_image_sized(&u, 480) {
            images.insert(u, t);
        }
    }

    #[cfg(feature = "mod_mensagens")]
    let has_dm_mod = app.has_modification(crate::config::MOD_MENSAGENS) && logged_in;
    #[cfg(not(feature = "mod_mensagens"))]
    let has_dm_mod = false;

    #[cfg(feature = "mod_mensagens")]
    let (dm_badge, dm_quick, active_dm_uid): (Option<u64>, Vec<(String, String, u64)>, Option<String>) = if has_dm_mod {
        if let Some(tok) = token.clone() {
            let dm = app
                .dm_mod
                .get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()));
            dm.sync_on_login(tok, ctx);
        }
        let (unread, active_uid, wanted) = app
            .dm_mod
            .as_ref()
            .map(|dm| {
                let mut rows = dm.threads.iter().collect::<Vec<_>>();
                rows.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.updated_at.cmp(&a.updated_at)));
                let list = rows
                    .into_iter()
                    .take(6)
                    .map(|t| {
                        let lbl = if t.display_name.is_empty() {
                            t.username.clone()
                        } else {
                            t.display_name.clone()
                        };
                        (t.user_id.clone(), lbl, t.avatar_url.clone(), t.unread_count)
                    })
                    .collect::<Vec<_>>();
                (Some(dm.total_unread), dm.active_user_id.clone(), list)
            })
            .unwrap_or((Some(0), None, Vec::new()));
        let mut quick = Vec::with_capacity(wanted.len());
        for (uid, lbl, av_url, u_cnt) in wanted {
            if let Some(tex) = app.resolve_and_load_avatar(av_url.as_deref()) {
                avatars.entry(uid.clone()).or_insert(tex);
            }
            quick.push((uid, lbl, u_cnt));
        }
        (unread, quick, active_uid)
    } else {
        (None, Vec::new(), None)
    };
    #[cfg(not(feature = "mod_mensagens"))]
    let (dm_badge, dm_quick, active_dm_uid): (Option<u64>, Vec<(String, String, u64)>, Option<String>) =
        (None, Vec::new(), None);

    let mic_on = app.mic.state.enabled.load(std::sync::atomic::Ordering::Relaxed);
    let deafened = app.mixer.deafened.load(std::sync::atomic::Ordering::Relaxed);
    let sharing = !app.active_screen_slots.is_empty();
    let cam_on = app.camera_active;
    let docked_call_name = current_room.as_deref().map(|r| {
        app.call_dock_label.clone().unwrap_or_else(|| {
            crate::net::protocol::split_private_room_handle(r)
                .map(|(n, _)| n.to_string())
                .unwrap_or_else(|| r.to_string())
        })
    });

    let mut c = Clicks::default();
    let screen = ctx.screen_rect();
    let dock_space = 0.0_f32;

    egui::Area::new(egui::Id::new("golive_groups_page"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (full, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(full, Rounding::ZERO, PAGE);

            let dm_area_rect: Option<Rect> = {
                let Some(st) = app.groups_mod.as_mut() else { return };

                // --- Barra de cima: `border-b border-white/10 bg-zinc-950 px-4 py-2` ---
                let hdr = Rect::from_min_size(full.min, vec2(full.width(), 52.0));
                ui.painter().rect_filled(hdr, Rounding::ZERO, Z950);
                ui.painter().hline(hdr.x_range(), hdr.bottom() - 0.5, Stroke::new(1.0_f32, Color32::from_white_alpha(26)));
                let home = Rect::from_center_size(pos2(hdr.left() + 16.0 + 16.0, hdr.center().y), vec2(32.0, 32.0));
                let hresp = ui.interact(home, ui.id().with("grp_home"), Sense::click());
                if hresp.hovered() {
                    ui.painter().rect_filled(home, Rounding::same(8.0), Z900);
                }
                svg_icon::paint(ui.painter(), "md_home", svg_icon::MD_HOME, home.center(), 20.0, if hresp.hovered() { Z50 } else { Z400 });
                if hresp.on_hover_text("Voltar ao início").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    c.close = true;
                }

                let mut x = home.right() + 10.0;
                ui.painter().vline(x, (hdr.center().y - 12.0)..=(hdr.center().y + 12.0), Stroke::new(1.0_f32, Z800));
                x += 10.0;

                if has_dm_mod {
                    let dm_btn = Rect::from_center_size(pos2(x + 16.0, hdr.center().y), vec2(34.0, 32.0));
                    let dresp = ui.interact(dm_btn, ui.id().with("grp_top_dms"), Sense::click());
                    let dm_active = st.show_dms;
                    ui.painter().rect(
                        dm_btn,
                        Rounding::same(8.0),
                        if dm_active || dresp.hovered() { Z900 } else { Color32::TRANSPARENT },
                        Stroke::new(1.0_f32, if dm_active { EMERALD_500 } else { Color32::TRANSPARENT }),
                    );
                    svg_icon::paint(
                        ui.painter(),
                        "md_chat_bubble_outline",
                        svg_icon::MD_CHAT_BUBBLE_OUTLINE,
                        dm_btn.center(),
                        18.0,
                        if dm_active { EMERALD_500 } else { Z300 },
                    );
                    if let Some(unread) = dm_badge.filter(|&n| n > 0) {
                        let lbl = if unread > 99 { "99+".to_string() } else { unread.to_string() };
                        let g = ui.painter().layout_no_wrap(lbl, semibold(9.5), Color32::WHITE);
                        let bw = (g.size().x + 6.0).max(15.0);
                        let br = Rect::from_min_size(pos2(dm_btn.right() - bw + 4.0, dm_btn.top() - 3.0), vec2(bw, 15.0));
                        ui.painter().rect_filled(br, Rounding::same(7.5), EMERALD_600);
                        ui.painter().galley(br.center() - g.size() / 2.0, g, Color32::WHITE);
                    }
                    if dresp
                        .on_hover_text("Mensagens diretas (/groups/messages/)")
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .clicked()
                    {
                        c.open_dms = true;
                    }
                    x = dm_btn.right() + 8.0;

                    for (uid, lbl, u_cnt) in &dm_quick {
                        let av = Rect::from_center_size(pos2(x + 14.0, hdr.center().y), vec2(28.0, 28.0));
                        let aresp = ui.interact(av, ui.id().with(("grp_top_dm_av", uid)), Sense::click());
                        let is_sel = st.show_dms && active_dm_uid.as_deref() == Some(uid.as_str());
                        paint_avatar(ui.painter(), av, avatars.get(uid).copied(), lbl);
                        if is_sel || aresp.hovered() {
                            ui.painter().circle_stroke(
                                av.center(),
                                15.0,
                                Stroke::new(1.5_f32, if is_sel { EMERALD_500 } else { Z400 }),
                            );
                        }
                        if *u_cnt > 0 {
                            ui.painter().circle(
                                pos2(av.right() - 2.0, av.bottom() - 2.0),
                                4.5,
                                EMERALD_500,
                                Stroke::new(1.5_f32, Z950),
                            );
                        }
                        if aresp
                            .on_hover_text(format!("Mensagem direta com {lbl}"))
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            c.select_dm = Some((uid.clone(), lbl.clone()));
                        }
                        x = av.right() + 6.0;
                    }
                    ui.painter().vline(x + 2.0, (hdr.center().y - 12.0)..=(hdr.center().y + 12.0), Stroke::new(1.0_f32, Z800));
                    x += 12.0;
                }

                let title = if st.show_dms {
                    "Mensagens diretas".to_string()
                } else if st.show_explore {
                    "Explorar grupos".to_string()
                } else {
                    st.info.name.clone()
                };

                // Controles centralizados da chamada na barra superior (quando está em ligação em qualquer tela do shell).
                if let Some(ref call_lbl) = docked_call_name {
                    let show_back = !st.show_dms;
                    let btns_w = 5.0 * 36.0 + 4.0 * 4.0 + 16.0;
                    let label_w = if show_back {
                        let g = ui.fonts(|f| f.layout_no_wrap(call_lbl.clone(), semibold(13.0), Z100));
                        (g.size().x + 36.0).clamp(90.0, 190.0) + 6.0
                    } else {
                        0.0
                    };
                    let pill_w = label_w + btns_w;
                    let pill_r = Rect::from_center_size(hdr.center(), vec2(pill_w, 38.0));
                    let max_title_w = pill_r.left() - x - 14.0;
                    if !st.show_dms && max_title_w > 70.0 {
                        let mut job = egui::text::LayoutJob::simple_singleline(title, semibold(14.0), Z100);
                        job.wrap = egui::text::TextWrapping::truncate_at_width(max_title_w);
                        let g = ui.fonts(|f| f.layout_job(job));
                        ui.painter().galley(pos2(x, hdr.center().y - g.size().y / 2.0), g, Z100);
                    }
                    ui.painter().rect(
                        pill_r,
                        Rounding::same(10.0),
                        Z900,
                        Stroke::new(1.0_f32, Z800),
                    );
                    let mut bar_ui = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(pill_r.shrink2(vec2(8.0, 3.0)))
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    bar_ui.spacing_mut().item_spacing.x = 4.0;
                    if show_back {
                        let (r, resp) = bar_ui.allocate_exact_size(vec2(label_w - 6.0, 32.0), Sense::click());
                        if resp.hovered() {
                            bar_ui.painter().rect_filled(r, Rounding::same(8.0), Z800);
                        }
                        let t = bar_ui.input(|i| i.time);
                        let pulse = 0.55 + 0.45 * ((t * std::f64::consts::PI).cos() as f32).abs();
                        bar_ui.ctx().request_repaint_after(std::time::Duration::from_millis(120));
                        bar_ui.painter().circle_filled(
                            pos2(r.left() + 12.0, r.center().y),
                            4.0,
                            EMERALD_500.gamma_multiply(pulse),
                        );
                        let mut job = egui::text::LayoutJob::simple_singleline(call_lbl.clone(), semibold(13.0), Z100);
                        job.wrap = egui::text::TextWrapping::truncate_at_width((r.width() - 28.0).max(24.0));
                        let g = bar_ui.fonts(|f| f.layout_job(job));
                        bar_ui.painter().galley(pos2(r.left() + 22.0, r.center().y - g.size().y / 2.0), g, Z100);
                        if resp
                            .on_hover_text("Voltar para a chamada")
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .clicked()
                        {
                            c.back_to_room = true;
                        }
                    }
                    let top_call_btn = |ui: &mut egui::Ui,
                                        tip: &str,
                                        fill: Color32,
                                        hover: Color32,
                                        paint: &dyn Fn(&egui::Painter, egui::Pos2, Color32)| {
                        let (r, resp) = ui.allocate_exact_size(vec2(36.0, 32.0), Sense::click());
                        ui.painter().rect_filled(r, Rounding::same(8.0), if resp.hovered() { hover } else { fill });
                        paint(ui.painter(), r.center(), Color32::WHITE);
                        resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked()
                    };
                    if top_call_btn(
                        &mut bar_ui,
                        if mic_on { "Desligar microfone" } else { "Ligar microfone" },
                        if mic_on { Z800 } else { RED_600 },
                        if mic_on { Z700 } else { Color32::from_rgb(239, 68, 68) },
                        &|p, ctr, col| crate::ui::icons::paint_mic(p, ctr, 18.0, col, !mic_on),
                    ) {
                        c.call_mic = true;
                    }
                    if top_call_btn(
                        &mut bar_ui,
                        if deafened { "Ativar áudio" } else { "Desativar áudio" },
                        if deafened { RED_600 } else { Z800 },
                        if deafened { Color32::from_rgb(239, 68, 68) } else { Z700 },
                        &|p, ctr, col| crate::ui::icons::paint_headphones(p, ctr, 18.0, col, deafened),
                    ) {
                        c.call_deafen = true;
                    }
                    if top_call_btn(
                        &mut bar_ui,
                        if sharing { "Parar compartilhamento" } else { "Compartilhar tela" },
                        if sharing { EMERALD_600 } else { Z800 },
                        if sharing { EMERALD_500 } else { Z700 },
                        &|p, ctr, col| crate::ui::icons::paint_screen(p, ctr, 18.0, col),
                    ) {
                        c.call_screen = true;
                    }
                    if top_call_btn(
                        &mut bar_ui,
                        if cam_on { "Desligar câmera" } else { "Ligar câmera" },
                        if cam_on { EMERALD_600 } else { Z800 },
                        if cam_on { EMERALD_500 } else { Z700 },
                        &|p, ctr, col| crate::ui::icons::paint_camera(p, ctr, 18.0, col),
                    ) {
                        c.call_camera = true;
                    }
                    if top_call_btn(
                        &mut bar_ui,
                        "Encerrar chamada",
                        RED_600,
                        Color32::from_rgb(239, 68, 68),
                        &|p, ctr, col| crate::ui::icons::paint_hangup(p, ctr, 16.0, col),
                    ) {
                        c.call_hangup = true;
                    }
                } else {
                    ui.painter().text(pos2(x, hdr.center().y), Align2::LEFT_CENTER, title, semibold(14.0), Z100);
                }

                // --- Corpo: `flex gap-3 p-3` ---
                let body = Rect::from_min_max(pos2(full.left() + 12.0, hdr.bottom() + 12.0), pos2(full.right() - 12.0, full.bottom() - 12.0 - dock_space));
                let rail = Rect::from_min_size(body.min, vec2(70.0, body.height()));
                render_rail_inner(ui, rail, st, &icons, in_call.as_deref(), true, room_call.as_ref().map(|(n, a)| (n.as_str(), *a)), dm_badge, &mut c);

                let rest = Rect::from_min_max(pos2(rail.right() + 12.0, body.top()), body.max);
                if st.show_dms && has_dm_mod {
                    Some(rest)
                } else if !logged_in {
                    card(ui, rest);
                    ui.painter().text(rest.center(), Align2::CENTER_CENTER, "Entre na sua conta para usar os grupos.", regular(14.0), Z400);
                    None
                } else if st.show_explore {
                    render_explore(ui, rest, st, &icons, &mut c);
                    None
                } else if let Some(gid) = st.selected_group_id.clone() {
                    let wide = rest.width() >= 900.0;
                    let rooms_w = 248.0;
                    let members_w = if wide { 240.0 } else { 0.0 };
                    let rooms = Rect::from_min_size(rest.min, vec2(rooms_w, rest.height()));
                    render_rooms_panel(ui, rooms, st, &gid, &avatars, banner_tex, current_room.as_deref(), &mut c);
                    let mid_right = if wide { rest.right() - members_w - 12.0 } else { rest.right() };
                    let mid = Rect::from_min_max(pos2(rooms.right() + 12.0, rest.top()), pos2(mid_right, rest.bottom()));
                    render_text_channel(ui, mid, st, &gid, &my_id, has_chat_adv, &avatars, &emojis, &images, &mut c);
                    if wide {
                        let mem = Rect::from_min_max(pos2(mid.right() + 12.0, rest.top()), rest.max);
                        render_members(ui, mem, st, &avatars, &my_id, &mut c);
                    }
                    None
                } else {
                    card(ui, rest);
                    ui.painter().text(rest.center(), Align2::CENTER_CENTER, "Escolha um grupo no trilho ou abra Mensagens.", regular(14.0), Z400);
                    None
                }
            };

            if let Some(dm_r) = dm_area_rect {
                #[cfg(feature = "mod_mensagens")]
                crate::ui::dm_view::render_dm_two_column_shell(app, ui, ctx, dm_r);
                #[cfg(not(feature = "mod_mensagens"))]
                let _ = dm_r;
            }
        });

    let Some(st) = app.groups_mod.as_mut() else { return };
    let rail_search_open = ctx.data(|d| d.get_temp::<bool>(egui::Id::new("grp_rail_search_open"))).unwrap_or(false);
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !st.show_create_group && !rail_search_open {
        c.close = true;
    }

    // --- Efeitos ---
    if c.close {
        st.overlay_open = false;
        st.show_dms = false;
        st.show_explore = false;
    }
    if let Some(cid) = c.open_channel.clone() {
        st.open_channel(&cid, token.clone(), ctx);
    }
    if c.search_public {
        spawn_load_public_groups(st.search_public.clone(), token.clone(), st.tx.clone(), ctx.clone());
    }
    if let Some(tok) = token.clone() {
        if let Some((g, cid, text)) = c.send.clone() {
            spawn_send_channel_message(g, cid, text, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some(g) = c.leave.clone() {
            st.selected_group_id = None;
            st.overlay_open = false;
            spawn_leave_group(g, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, name, kind)) = c.new_channel.clone() {
            spawn_create_channel(g, name, kind, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some(g) = c.join_public.clone() {
            spawn_join_group(g.clone(), tok.clone(), st.tx.clone(), ctx.clone());
            st.open_group(&g, Some(tok.clone()), ctx);
        }
    }
    if let Some(tok) = token.clone() {
        if let Some((g, cid, text, files, reply, everyone)) = c.send_full.take() {
            let mentions = if everyone { vec!["@everyone".to_string()] } else { Vec::new() };
            spawn_send_group_message(g, cid, text, files, reply, mentions, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, cid, mid, text)) = c.edit_msg.take() {
            spawn_edit_or_delete_group_message(g, cid, mid, Some(text), tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, cid, mid)) = c.delete_msg.take() {
            spawn_edit_or_delete_group_message(g, cid, mid, None, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, cid, mid, emoji, on)) = c.react.take() {
            spawn_toggle_group_reaction(g, cid, mid, emoji, on, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some(g) = c.open_settings.take() {
            st.settings_open = true;
            st.set_name = st.info.name.clone();
            st.set_desc = st.info.description.clone();
            st.set_public = st.info.visibility == "public";
            st.set_custom_invite = st.info.custom_invite.clone().unwrap_or_default();
            spawn_load_aura(g.clone(), tok.clone(), st.tx.clone(), ctx.clone());
            spawn_load_invites(g.clone(), tok.clone(), st.tx.clone(), ctx.clone());
            spawn_load_bans(g, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, cid)) = c.load_pins.take() {
            spawn_load_pins(g, cid, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, cid, mid, pinned)) = c.pin_msg.take() {
            spawn_pin_message(g, cid, mid, pinned, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, q)) = c.search_group.take() {
            spawn_search_group(g, q, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, cid, muted)) = c.mute_channel.take() {
            spawn_mute_channel(g, cid, muted, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, uid, reason)) = c.kick_ban.take() {
            spawn_kick_or_ban(g, uid, reason, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, uid, roles)) = c.set_member_roles.take() {
            spawn_set_member_roles(g, uid, roles, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((g, cid)) = c.typing.take() {
            spawn_group_typing(g, cid, tok.clone());
        }
        // O seletor de arquivos numa thread propria (o dialogo do Windows e modal so para ela).
        if c.attach && st.pick_rx.is_none() {
            let (ptx, prx) = std::sync::mpsc::channel();
            let rctx = ctx.clone();
            std::thread::Builder::new()
                .name("golive-pick-files".into())
                .spawn(move || {
                    let files = crate::ui::file_pick::pick_files_blocking("Enviar arquivos");
                    let _ = ptx.send(files);
                    rctx.request_repaint();
                })
                .ok();
            st.pick_rx = Some(prx);
        }
        if let Some(rx) = st.pick_rx.as_ref() {
            if let Ok(files) = rx.try_recv() {
                st.pick_rx = None;
                for path in files.into_iter().take(5usize.saturating_sub(st.pending.len())) {
                    let local_id = st.next_local;
                    st.next_local += 1;
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                    st.pending.push(PendingFile { local_id, name, size, token: None, error: None });
                    spawn_upload_attachment(local_id, path, tok.clone(), st.tx.clone(), ctx.clone());
                }
            }
        }
        // Cartoes de link das mensagens visiveis (uma vez por link)
        let wanted: Vec<String> = st.messages.iter().rev().take(40).filter(|m| m.embeds.is_empty()).filter_map(|m| first_url(&m.body)).collect();
        for u in wanted {
            if st.previews_requested.len() < 200 && st.previews_requested.insert(u.clone()) {
                spawn_link_preview(u, Some(tok.clone()), st.tx.clone(), ctx.clone());
            }
        }
    }
    let rail_clicks = Clicks {
        open_group: c.open_group.take(),
        open_dms: c.open_dms,
        explore: c.explore,
        create: c.create,
        back_to_room: c.back_to_room,
        next_mention: c.next_mention,
        search_public_groups: c.search_public_groups.take(),
        ..Default::default()
    };
    #[cfg(feature = "mod_mensagens")]
    let is_dm_call = app
        .dm_mod
        .as_ref()
        .is_some_and(|d| d.ongoing_dm_call.is_some());
    #[cfg(not(feature = "mod_mensagens"))]
    let is_dm_call = false;
    if apply_rail_clicks(st, rail_clicks, token.clone(), ctx) {
        if is_dm_call {
            st.open_messages();
        } else {
            app.room_docked = false;
        }
    }
    let join_voice = c.join_voice.take();
    let profile = c.profile.take();
    let dm_user = c.dm_user.take();
    let select_dm = c.select_dm.take();
    let show_settings = app.groups_mod.as_ref().is_some_and(|s| s.settings_open);
    if show_settings {
        render_group_settings_modal(app, ctx);
    }
    if let Some((uid, dname)) = select_dm {
        #[cfg(feature = "mod_mensagens")]
        if app.has_modification(crate::config::MOD_MENSAGENS) {
            let tok = app.config.account_token.clone();
            let dm = app
                .dm_mod
                .get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()));
            dm.open = false;
            dm.select_for_call(&uid, &dname, tok, ctx);
            if let Some(st) = app.groups_mod.as_mut() {
                st.open_messages();
            }
        }
        #[cfg(not(feature = "mod_mensagens"))]
        let _ = (uid, dname);
    }
    if let Some((uid, dname)) = dm_user {
        #[cfg(feature = "mod_mensagens")]
        if app.has_modification(crate::config::MOD_MENSAGENS) {
            app.open_dm_thread_route(&uid, &dname, ctx);
        }
        #[cfg(not(feature = "mod_mensagens"))]
        let _ = (uid, dname);
    }
    if c.call_mic {
        app.toggle_mic();
    }
    if c.call_deafen {
        app.toggle_deafen();
    }
    if c.call_screen {
        if !app.active_screen_slots.is_empty() {
            app.stop_all_screen_shares();
        } else {
            if !is_dm_call {
                app.room_docked = false;
                if let Some(st) = app.groups_mod.as_mut() {
                    st.overlay_open = false;
                    st.show_dms = false;
                }
            }
            app.open_share_picker();
        }
    }
    if c.call_camera {
        app.toggle_camera();
    }
    if c.call_hangup {
        app.leave_room();
    }
    if let Some((handle, label)) = join_voice {
        if app.current_room.as_deref() == Some(handle.as_str()) {
            app.room_docked = false;
        } else {
            app.join_room_by_handle(&handle);
            app.call_dock_label = Some(label);
        }
        if let Some(st) = app.groups_mod.as_mut() {
            st.overlay_open = false;
        }
    }
    if let Some(uid) = profile {
        #[cfg(feature = "mod_perfil")]
        if app.has_modification(crate::config::MOD_PERFIL) {
            app.open_profile_account(uid);
        }
        #[cfg(not(feature = "mod_perfil"))]
        let _ = uid;
    }
}

/// `GroupRoomsPanel`: o banner (se houver), o nome do grupo, e as salas por categoria. As salas de
/// voz mostram quem esta nelas (`VoicePersonRow`), e a sua com "Você está aqui".
#[allow(clippy::too_many_arguments)]
fn render_rooms_panel(
    ui: &mut egui::Ui,
    rect: Rect,
    st: &mut GroupsModState,
    gid: &str,
    avatars: &HashMap<String, egui::TextureId>,
    banner: Option<egui::TextureId>,
    current_room: Option<&str>,
    c: &mut Clicks,
) {
    card(ui, rect);
    let mut top = rect.top();
    if let Some(b) = banner {
        let br = Rect::from_min_size(rect.min, vec2(rect.width(), 96.0));
        ui.painter().add(egui::Shape::Rect(egui::epaint::RectShape {
            rect: br.shrink(1.0),
            rounding: Rounding { nw: 11.0, ne: 11.0, sw: 0.0, se: 0.0 },
            fill: Color32::WHITE,
            stroke: Stroke::NONE,
            blur_width: 0.0,
            fill_texture_id: b,
            uv: Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        }));
        ui.painter().hline(br.x_range(), br.bottom(), Stroke::new(1.0_f32, Z800));
        top = br.bottom();
    }
    // Nome do grupo (`px-3 py-2 text-sm font-semibold`) + criar sala + sair
    let head = Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), 44.0));
    let name = if st.info.name.is_empty() {
        st.my_groups.iter().find(|g| g.id == gid).map(|g| g.name.clone()).unwrap_or_default()
    } else {
        st.info.name.clone()
    };
    let g = truncated(ui, &name, semibold(14.0), Z50, head.width() - 24.0 - 94.0);
    ui.painter().galley(pos2(head.left() + 12.0, head.center().y - g.size().y / 2.0), g, Z50);
    let small_btn = |ui: &mut egui::Ui, r: Rect, key: &'static str, paths: &[&str], tip: &str, id: &str| -> bool {
        let resp = ui.interact(r, ui.id().with(("rooms_hdr", id)), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(r, Rounding::same(6.0), Z900);
        }
        svg_icon::paint(ui.painter(), key, paths, r.center(), 16.0, if resp.hovered() { Z100 } else { Z400 });
        resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked()
    };
    let leave_r = Rect::from_center_size(pos2(head.right() - 22.0, head.center().y), vec2(26.0, 26.0));
    if small_btn(ui, leave_r, "md_logout", svg_icon::MD_LOGOUT, "Sair do grupo", "leave") {
        c.leave = Some(gid.to_string());
    }
    let add_r = Rect::from_center_size(pos2(leave_r.left() - 16.0, head.center().y), vec2(26.0, 26.0));
    if small_btn(ui, add_r, "md_add", svg_icon::MD_ADD, "Criar sala", "add") {
        st.creating_channel = Some(if st.creating_channel == Some("text") { "voice" } else { "text" });
    }
    let gear_r = Rect::from_center_size(pos2(add_r.left() - 16.0, head.center().y), vec2(26.0, 26.0));
    if small_btn(ui, gear_r, "md_settings", svg_icon::MD_SETTINGS, "Configurações & Aura do grupo", "settings") {
        c.open_settings = Some(gid.to_string());
    }

    let list = Rect::from_min_max(pos2(rect.left() + 8.0, head.bottom()), pos2(rect.right() - 8.0, rect.bottom() - 8.0));
    let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt(("rooms_scroll", gid.to_string())).auto_shrink([false, false]).show(&mut lui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        let w = list.width();
        // Criar sala: `rounded-lg border bg-zinc-900 p-2`
        if let Some(kind) = st.creating_channel {
            egui::Frame::none()
                .fill(Z900)
                .stroke(Stroke::new(1.0_f32, Z800))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::same(8.0))
                .show(ui, |ui| {
                    ui.set_width(w - 18.0);
                    ui.horizontal(|ui| {
                        for (k, label) in [("text", "Sala de texto"), ("voice", "Sala de voz")] {
                            if ui.selectable_label(kind == k, RichText::new(label).size(12.0)).clicked() {
                                st.creating_channel = Some(if k == "text" { "text" } else { "voice" });
                            }
                        }
                    });
                    ui.add_space(6.0);
                    let resp = ui.add(egui::TextEdit::singleline(&mut st.new_chan_name).hint_text("Nome da sala").desired_width(w - 18.0));
                    let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if (ui.button("Criar").clicked() || enter) && !st.new_chan_name.trim().is_empty() {
                            c.new_channel = Some((gid.to_string(), st.new_chan_name.trim().to_string(), kind));
                            st.new_chan_name.clear();
                            st.creating_channel = None;
                        }
                        if ui.button("Cancelar").clicked() {
                            st.creating_channel = None;
                        }
                    });
                });
            ui.add_space(8.0);
        }
        if !st.detail_loaded {
            for _ in 0..3 {
                let (r, _) = ui.allocate_exact_size(vec2(w, 48.0), Sense::hover());
                ui.painter().rect_filled(r.shrink2(vec2(0.0, 2.0)), Rounding::same(8.0), Z900);
            }
            return;
        }
        if st.channels.is_empty() {
            ui.label(RichText::new("Nenhuma sala.").size(12.0).color(Z500));
            return;
        }
        // Sem categoria primeiro, depois cada categoria; dentro, voz e depois texto.
        let mut sections: Vec<(Option<GroupCategory>, Vec<GroupChannel>)> = Vec::new();
        let loose: Vec<GroupChannel> = st.channels.iter().filter(|c| c.category_id.is_none()).cloned().collect();
        if !loose.is_empty() {
            sections.push((None, loose));
        }
        let mut cats = st.categories.clone();
        cats.sort_by(|a, b| a.position.partial_cmp(&b.position).unwrap_or(std::cmp::Ordering::Equal));
        for cat in cats {
            let chans: Vec<GroupChannel> = st.channels.iter().filter(|c| c.category_id.as_deref() == Some(cat.id.as_str())).cloned().collect();
            sections.push((Some(cat), chans));
        }
        for (cat, chans) in sections {
            if let Some(cat) = cat.as_ref() {
                // `text-[11px] font-semibold uppercase tracking-wide text-zinc-400` com a setinha
                ui.add_space(8.0);
                let collapsed = st.collapsed.contains(&cat.id);
                let (r, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
                let col = if resp.hovered() { Z200 } else { Z400 };
                let center = pos2(r.left() + 10.0, r.center().y);
                if collapsed {
                    svg_icon::paint(ui.painter(), "md_chevron_right", svg_icon::MD_CHEVRON_RIGHT, center, 14.0, col);
                } else {
                    svg_icon::paint(ui.painter(), "md_expand_more", svg_icon::MD_EXPAND_MORE, center, 14.0, col);
                }
                let g = truncated(ui, &cat.name.to_uppercase(), semibold(11.0), col, w - 24.0);
                ui.painter().galley(pos2(r.left() + 20.0, r.center().y - g.size().y / 2.0), g, col);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    if collapsed {
                        st.collapsed.remove(&cat.id);
                    } else {
                        st.collapsed.insert(cat.id.clone());
                    }
                }
                if collapsed {
                    continue;
                }
            }
            let mut ordered = chans;
            ordered.sort_by(|a, b| {
                (a.kind != "voice")
                    .cmp(&(b.kind != "voice"))
                    .then(a.position.partial_cmp(&b.position).unwrap_or(std::cmp::Ordering::Equal))
            });
            for ch in ordered {
                if ch.kind == "voice" {
                    let handle = build_group_voice_room_name(&ch.id, None);
                    let connected = current_room == Some(handle.as_str());
                    let people = st.voice.get(&ch.id).cloned().unwrap_or_default();
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
                    let hov = resp.hovered();
                    if hov {
                        ui.painter().rect_filled(r, Rounding::same(8.0), Z900);
                    }
                    let fg = if hov { Z100 } else { Z400 };
                    svg_icon::paint(ui.painter(), "md_volume_up", svg_icon::MD_VOLUME_UP, pos2(r.left() + 18.0, r.center().y), 16.0, if connected { EMERALD_600 } else { fg.gamma_multiply(0.6) });
                    // A direita: "Voce esta aqui", o limite (n/limite) ou "vazia"
                    let (badge, bfill, bfg) = if connected {
                        (Some("Você está aqui".to_string()), EMERALD_600, Color32::WHITE)
                    } else if ch.user_limit > 0 {
                        let full = people.len() as u64 >= ch.user_limit;
                        (
                            Some(format!("{}/{}", people.len(), ch.user_limit)),
                            if full { Color32::from_rgba_unmultiplied(239, 68, 68, 38) } else { Z800 },
                            if full { Color32::from_rgb(248, 113, 113) } else { Z400 },
                        )
                    } else {
                        (None, Color32::TRANSPARENT, Z500)
                    };
                    let mut right = r.right() - 8.0;
                    if let Some(b) = badge {
                        let gal = ui.painter().layout_no_wrap(b, semibold(11.0), bfg);
                        let bw = gal.size().x + 14.0;
                        let br = Rect::from_min_size(pos2(right - bw, r.center().y - 10.0), vec2(bw, 20.0));
                        ui.painter().rect_filled(br, Rounding::same(10.0), bfill);
                        ui.painter().galley(br.center() - gal.size() / 2.0, gal, bfg);
                        right = br.left() - 6.0;
                    } else if people.is_empty() {
                        let gal = ui.painter().layout_no_wrap("vazia".into(), regular(12.0), Z500);
                        right -= gal.size().x;
                        ui.painter().galley(pos2(right, r.center().y - gal.size().y / 2.0), gal, Z500);
                        right -= 6.0;
                    }
                    let g = truncated(ui, &ch.name, if connected { semibold(14.0) } else { regular(14.0) }, fg, right - (r.left() + 34.0));
                    ui.painter().galley(pos2(r.left() + 34.0, r.center().y - g.size().y / 2.0), g, if connected { Z50 } else { fg });
                    if resp.on_hover_text("Entrar na sala de voz").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        c.join_voice = Some((handle.clone(), format!("{} · {}", ch.name, st.info.name)));
                    }
                    // Quem esta nela: `pl-5`, foto 18 + nome `text-xs` + os icones
                    for p in &people {
                        let (pr, presp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
                        let pr = Rect::from_min_max(pos2(pr.left() + 20.0, pr.top()), pr.max);
                        let ph = presp.hovered();
                        if ph {
                            ui.painter().rect_filled(pr, Rounding::same(6.0), Z900);
                        }
                        let av = Rect::from_min_size(pos2(pr.left() + 6.0, pr.center().y - 9.0), vec2(18.0, 18.0));
                        paint_avatar(ui.painter(), av, avatars.get(&p.user_id).copied(), &p.name);
                        let mut icons_w = 0.0;
                        let mut ix = pr.right() - 6.0;
                        let mut icon = |ui: &mut egui::Ui, key: &'static str, paths: &[&str], col: Color32| {
                            ix -= 14.0;
                            svg_icon::paint(ui.painter(), key, paths, pos2(ix + 7.0, pr.center().y), 14.0, col);
                            ix -= 3.0;
                            icons_w += 17.0;
                        };
                        if p.deafened {
                            icon(ui, "md_headset_off", svg_icon::MD_HEADSET_OFF, Z400.gamma_multiply(0.8));
                        }
                        if p.silenced {
                            icon(ui, "md_mic_off", svg_icon::MD_MIC_OFF, RED_500);
                        } else if !p.mic {
                            icon(ui, "md_mic_off", svg_icon::MD_MIC_OFF, Z400.gamma_multiply(0.8));
                        }
                        if p.camera {
                            icon(ui, "md_videocam", svg_icon::MD_VIDEOCAM, Z400);
                        }
                        if p.screen || p.sharing {
                            // "Ao vivo": `rounded bg-red-600 px-1 text-[9px] font-bold uppercase`
                            let gal = ui.painter().layout_no_wrap("AO VIVO".into(), semibold(9.0), Color32::WHITE);
                            let lw = gal.size().x + 8.0;
                            ix -= lw;
                            let lr = Rect::from_min_size(pos2(ix, pr.center().y - 7.0), vec2(lw, 14.0));
                            ui.painter().rect_filled(lr, Rounding::same(3.0), RED_600);
                            ui.painter().galley(lr.center() - gal.size() / 2.0, gal, Color32::WHITE);
                            ix -= 3.0;
                        }
                        let ng = truncated(ui, &p.name, regular(12.0), if ph { Z100 } else { Z400 }, ix - (av.right() + 8.0));
                        ui.painter().galley(pos2(av.right() + 8.0, pr.center().y - ng.size().y / 2.0), ng, Z400);
                        if presp.on_hover_text("Ver perfil").on_hover_cursor(CursorIcon::PointingHand).clicked() && !p.user_id.starts_with("guest:") {
                            c.profile = Some(p.user_id.clone());
                        }
                    }
                } else {
                    let active = st.active_channel_id.as_deref() == Some(ch.id.as_str());
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
                    let hov = resp.hovered();
                    if active || hov {
                        ui.painter().rect_filled(r, Rounding::same(8.0), Z900);
                    }
                    let strong = active || ch.unread;
                    let fg = if active || ch.unread { Z50 } else if hov { Z100 } else { Z400 };
                    svg_icon::paint(ui.painter(), "md_chat_bubble_outline", svg_icon::MD_CHAT_BUBBLE_OUTLINE, pos2(r.left() + 18.0, r.center().y), 16.0, fg.gamma_multiply(0.6));
                    let mut right = r.right() - 8.0;
                    if ch.mentions > 0 {
                        let gal = ui.painter().layout_no_wrap(ch.mentions.to_string(), semibold(10.0), Color32::WHITE);
                        let bw = (gal.size().x + 8.0).max(16.0);
                        let br = Rect::from_min_size(pos2(right - bw, r.center().y - 8.0), vec2(bw, 16.0));
                        ui.painter().rect_filled(br, Rounding::same(8.0), RED_600);
                        ui.painter().galley(br.center() - gal.size() / 2.0, gal, Color32::WHITE);
                        right = br.left() - 6.0;
                    } else if ch.unread && !active {
                        ui.painter().circle_filled(pos2(right - 4.0, r.center().y), 4.0, Z50);
                        right -= 14.0;
                    }
                    let g = truncated(ui, &ch.name, if strong { semibold(14.0) } else { regular(14.0) }, fg, right - (r.left() + 34.0));
                    ui.painter().galley(pos2(r.left() + 34.0, r.center().y - g.size().y / 2.0), g, fg);
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        c.open_channel = Some(ch.id.clone());
                    }
                }
            }
        }
        ui.add_space(8.0);
    });
}

/// Um arquivo escolhido para a proxima mensagem: subindo, pronto (com o token) ou com erro.
pub struct PendingFile {
    pub local_id: u64,
    pub name: String,
    pub size: u64,
    pub token: Option<String>,
    pub error: Option<String>,
}

/// O que a sala de texto pede para fazer neste quadro.
#[derive(Default)]
struct ChatClicks {
    open_url: Option<String>,
    reply: Option<String>,
    edit: Option<(String, String)>,
    delete: Option<String>,
    react: Option<(String, String, bool)>,
    attach: bool,
    remove_pending: Option<u64>,
    cancel_reply: bool,
    cancel_edit: bool,
    insert_mention: Option<(String, String)>,
    pin: Option<(String, bool)>,
}

const QUICK_REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

fn human_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{bytes} B")
    }
}

/// O primeiro link do texto (para o cartao de previa, `LinkPreviewCard`).
pub fn first_url(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|w| w.starts_with("http://") || w.starts_with("https://"))
        .map(|w| w.trim_end_matches(|c: char| matches!(c, '.' | ',' | ')' | '!' | '?' | ';' | ':')).to_string())
}

/// O texto de uma mensagem com o markdown do site (negrito, italico, citacoes, codigo...):
/// emojis personalizados como imagem, `@nome` e `@todos` em azul (as mencoes do site) e links
/// em azul clicaveis. Devolve o link clicado, se houver.
fn paint_message_text(
    ui: &mut egui::Ui,
    text: &str,
    max_w: f32,
    color: Color32,
    emojis: &HashMap<String, egui::TextureId>,
    mention_names: &HashSet<String>,
) -> Option<String> {
    let is_mention = |w: &str| -> bool {
        let rest = &w[1..];
        let name = rest.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '.').to_lowercase();
        name == "todos" || name == "everyone" || mention_names.contains(&name)
    };
    let style = crate::ui::chat_markdown::MdStyle::chat(14.0, color);
    crate::ui::chat_markdown::show(ui, text, &style, max_w, Some(emojis), Some(&is_mention))
}

/// Uma imagem do chat (`max-h-48 rounded-lg object-contain`), clicavel para abrir.
fn chat_image(ui: &mut egui::Ui, tex: Option<(egui::TextureId, Vec2)>, max_w: f32, id: &str) -> bool {
    let (size, tex) = match tex {
        Some((t, s)) if s.x > 0.0 && s.y > 0.0 => {
            let scale = (max_w.min(400.0) / s.x).min(192.0 / s.y).min(1.0);
            (s * scale, Some(t))
        }
        _ => (vec2(max_w.min(240.0), 135.0), None),
    };
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    match tex {
        Some(t) => {
            ui.painter().add(egui::Shape::Rect(egui::epaint::RectShape {
                rect: r,
                rounding: Rounding::same(8.0),
                fill: Color32::WHITE,
                stroke: Stroke::NONE,
                blur_width: 0.0,
                fill_texture_id: t,
                uv: Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            }));
        }
        None => {
            ui.painter().rect_filled(r, Rounding::same(8.0), Z900);
        }
    }
    let _ = id;
    resp.on_hover_text("Abrir").on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// A sala de texto (`TextChannelView` + `GroupMessageComposer`).
#[allow(clippy::too_many_arguments)]
fn render_text_channel(
    ui: &mut egui::Ui,
    rect: Rect,
    st: &mut GroupsModState,
    gid: &str,
    my_id: &str,
    has_chat_adv: bool,
    avatars: &HashMap<String, egui::TextureId>,
    emojis: &HashMap<String, egui::TextureId>,
    images: &HashMap<String, (egui::TextureId, Vec2)>,
    c: &mut Clicks,
) {
    card(ui, rect);
    let Some(cid) = st.active_channel_id.clone() else {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, "Escolha uma sala de texto.", regular(14.0), Z400);
        return;
    };
    let mut cc = ChatClicks::default();
    let ch = st.channels.iter().find(|x| x.id == cid).cloned();
    let name = ch.as_ref().map(|x| x.name.clone()).unwrap_or_default();
    let mention_names: HashSet<String> = st
        .members
        .iter()
        .flat_map(|m| {
            let n = if m.display_name.is_empty() { m.username.clone() } else { m.display_name.clone() };
            let first = n.split_whitespace().next().unwrap_or("").to_lowercase();
            [n.to_lowercase().replace(' ', ""), first, m.username.to_lowercase()]
        })
        .filter(|s| !s.is_empty())
        .collect();

    // --- Cabecalho `border-b px-3 py-2` ---
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), 40.0));
    ui.painter().hline((rect.left() + 1.0)..=(rect.right() - 1.0), head.bottom(), Stroke::new(1.0_f32, Z800));
    svg_icon::paint(ui.painter(), "md_chat_bubble_outline", svg_icon::MD_CHAT_BUBBLE_OUTLINE, pos2(head.left() + 20.0, head.center().y), 16.0, Z500);
    let g = truncated(ui, &name, semibold(14.0), Z300, head.width() * 0.4);
    let nw = g.size().x;
    ui.painter().galley(pos2(head.left() + 34.0, head.center().y - g.size().y / 2.0), g, Z300);
    if let Some(topic) = ch.as_ref().and_then(|x| x.topic.clone()).filter(|t| !t.trim().is_empty()) {
        let x = head.left() + 34.0 + nw + 10.0;
        ui.painter().vline(x, (head.center().y - 8.0)..=(head.center().y + 8.0), Stroke::new(1.0_f32, Z700));
        let tg = truncated(ui, &topic, regular(12.0), Z400, (head.right() - x - 210.0).max(20.0));
        ui.painter().galley(pos2(x + 10.0, head.center().y - tg.size().y / 2.0), tg, Z400);
    }
    let ch_muted = ch.as_ref().is_some_and(|x| x.muted);
    let h_btns = Rect::from_min_max(pos2(head.right() - 205.0, head.top() + 4.0), pos2(head.right() - 8.0, head.bottom() - 4.0));
    let mut hui = ui.new_child(egui::UiBuilder::new().max_rect(h_btns).layout(Layout::right_to_left(Align::Center)));
    hui.spacing_mut().item_spacing.x = 6.0;
    if hui.selectable_label(ch_muted, RichText::new(if ch_muted { "Silenciado" } else { "Silenciar" }).size(11.5)).clicked() {
        c.mute_channel = Some((gid.to_string(), cid.clone(), !ch_muted));
    }
    if hui.selectable_label(st.search_open, RichText::new("Buscar").size(11.5)).clicked() {
        st.search_open = !st.search_open;
        if st.search_open {
            st.pins_open = false;
        }
    }
    if hui.selectable_label(st.pins_open, RichText::new("Fixadas").size(11.5)).clicked() {
        st.pins_open = !st.pins_open;
        if st.pins_open {
            st.search_open = false;
            c.load_pins = Some((gid.to_string(), cid.clone()));
        }
    }

    // --- Caixa de mensagem (de baixo para cima: caixa, arquivos, resposta/edicao, sugestoes) ---
    let input_id = egui::Id::new(("grp_composer", cid.clone()));
    let emoji_w = if has_chat_adv { 30.0 } else { 0.0 };
    let text_w = rect.width() - 24.0 - 26.0 - 40.0 - emoji_w;
    let text_h = ui.fonts(|f| f.layout(st.draft.clone(), regular(14.0), Z50, text_w).size().y).clamp(20.0, 120.0);
    let box_h = (text_h + 26.0).max(48.0);
    let comp = Rect::from_min_max(pos2(rect.left() + 12.0, rect.bottom() - 12.0 - box_h), pos2(rect.right() - 12.0, rect.bottom() - 12.0));
    let focused = ui.memory(|m| m.has_focus(input_id));
    ui.painter().rect(comp, Rounding::same(8.0), Z900, Stroke::new(1.0_f32, if focused { Z500 } else { Z700 }));
    // "+" (anexar arquivos)
    let plus = Rect::from_center_size(pos2(comp.left() + 22.0, comp.bottom() - 24.0), vec2(28.0, 28.0));
    let presp = ui.interact(plus, ui.id().with(("grp_attach", cid.clone())), Sense::click());
    ui.painter().circle_filled(plus.center(), 11.0, if presp.hovered() { Z300 } else { Z400 });
    svg_icon::paint(ui.painter(), "md_add", svg_icon::MD_ADD, plus.center(), 16.0, Z900);
    if presp.on_hover_text("Enviar arquivo").on_hover_cursor(CursorIcon::PointingHand).clicked() && st.editing_id.is_none() {
        cc.attach = true;
    }
    if has_chat_adv {
        let er = Rect::from_center_size(pos2(comp.right() - 20.0, comp.bottom() - 24.0), vec2(24.0, 24.0));
        let eresp = ui.interact(er, ui.id().with(("grp_emoji_btn", cid.clone())), Sense::click());
        if st.emoji_picker_open || eresp.hovered() {
            ui.painter().rect_filled(er, Rounding::same(6.0), Z800);
        }
        ui.painter().text(er.center(), Align2::CENTER_CENTER, "☺", regular(15.0), Z200);
        if eresp.on_hover_text("Emojis").on_hover_cursor(CursorIcon::PointingHand).clicked() {
            st.emoji_picker_open = !st.emoji_picker_open;
        }
    }
    let mut submit = false;
    let suggestions: Vec<(String, String)> = mention_query(&st.draft)
        .map(|q| {
            let q = q.to_lowercase();
            let mut out: Vec<(String, String)> = Vec::new();
            for m in &st.members {
                let n = if m.display_name.is_empty() { m.username.clone() } else { m.display_name.clone() };
                if n.to_lowercase().contains(&q) || m.username.to_lowercase().starts_with(&q) {
                    out.push((m.id.clone(), n));
                }
                if out.len() >= 6 {
                    break;
                }
            }
            if "todos".starts_with(&q) {
                out.push((String::new(), "todos".into()));
            }
            out
        })
        .unwrap_or_default();
    if focused {
        ui.input_mut(|i| {
            if !suggestions.is_empty() {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    st.mention_sel = (st.mention_sel + 1) % suggestions.len();
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    st.mention_sel = (st.mention_sel + suggestions.len() - 1) % suggestions.len();
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::Tab) || i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                    let pick = suggestions[st.mention_sel.min(suggestions.len() - 1)].clone();
                    cc.insert_mention = Some(pick);
                }
            } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                submit = true;
            }
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                if st.editing_id.is_some() {
                    cc.cancel_edit = true;
                } else if st.reply_to.is_some() {
                    cc.cancel_reply = true;
                }
            }
        });
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(comp.left() + 42.0, comp.top() + 13.0), pos2(comp.right() - 12.0 - emoji_w, comp.bottom() - 13.0))));
    let placeholder = if st.editing_id.is_some() { "Editar mensagem".to_string() } else { format!("Mensagem em {name}") };
    let mut draft_changed = false;
    egui::ScrollArea::vertical().id_salt(("grp_comp_scroll", cid.clone())).max_height(text_h).show(&mut child, |ui| {
        let te = ui.add(
            egui::TextEdit::multiline(&mut st.draft)
                .id(input_id)
                .frame(false)
                .desired_rows(1)
                .char_limit(4000)
                .font(regular(14.0))
                .text_color(Z50)
                .hint_text(RichText::new(placeholder).color(Z500))
                .desired_width(text_w),
        );
        if te.changed() {
            draft_changed = true;
        }
    });
    if draft_changed && !st.draft.trim().is_empty() {
        let due = st.last_typing_sent.is_none_or(|t| t.elapsed().as_secs() >= 3);
        if due {
            st.last_typing_sent = Some(std::time::Instant::now());
            c.typing = Some((gid.to_string(), cid.clone()));
        }
    }
    #[cfg(feature = "mod_chat_avancado")]
    if has_chat_adv && st.emoji_picker_open {
        let er = Rect::from_min_max(pos2((comp.right() - 280.0).max(comp.left()), (comp.top() - 210.0).max(head.bottom() + 4.0)), pos2(comp.right(), comp.top() - 6.0));
        ui.painter().rect(er, Rounding::same(10.0), Z950, Stroke::new(1.0_f32, Z700));
        let mut eui = ui.new_child(egui::UiBuilder::new().max_rect(er.shrink(8.0)).layout(Layout::top_down(Align::Min)));
        egui::ScrollArea::vertical().id_salt("grp_emoji_pop").show(&mut eui, |ui| {
            for (gname, list) in crate::ui::chat_adv_view::UNICODE_EMOJI_GROUPS {
                ui.label(RichText::new(*gname).size(10.5).color(Z400));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                    for &(em, _short) in *list {
                        if ui.button(RichText::new(em).size(15.0)).clicked() {
                            st.draft.push_str(em);
                        }
                    }
                });
            }
        });
    }
    st.typing_users.retain(|uid, (_, at)| uid != my_id && at.elapsed().as_secs() < 5);

    let mut bottom = comp.top() - 8.0;
    if !st.typing_users.is_empty() {
        let names: Vec<String> = st.typing_users.values().take(3).map(|(n, _)| n.clone()).collect();
        let line = if names.len() == 1 {
            format!("{} está digitando…", names[0])
        } else {
            format!("{} estão digitando…", names.join(", "))
        };
        ui.painter().text(pos2(rect.left() + 16.0, bottom - 8.0), Align2::LEFT_CENTER, line, regular(11.0), Z400);
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        bottom -= 18.0;
    }
    // Arquivos escolhidos (`AttachmentTray`)
    if !st.pending.is_empty() {
        let tray = Rect::from_min_max(pos2(rect.left() + 12.0, bottom - 40.0), pos2(rect.right() - 12.0, bottom));
        let mut x = tray.left();
        for p in &st.pending {
            let label = match (&p.token, &p.error) {
                (_, Some(e)) => format!("{} · {}", p.name, e),
                (Some(_), _) => format!("{} · {}", p.name, human_size(p.size)),
                (None, None) => format!("{} · enviando…", p.name),
            };
            let col = if p.error.is_some() { RED_500 } else { Z300 };
            let g = truncated(ui, &label, regular(12.0), col, 240.0);
            let w = g.size().x + 20.0 + 24.0;
            let chip = Rect::from_min_size(pos2(x, tray.top() + 4.0), vec2(w, 32.0));
            if chip.right() > tray.right() {
                break;
            }
            ui.painter().rect(chip, Rounding::same(8.0), Z900, Stroke::new(1.0_f32, Z800));
            ui.painter().galley(pos2(chip.left() + 10.0, chip.center().y - g.size().y / 2.0), g, col);
            let xr = Rect::from_center_size(pos2(chip.right() - 14.0, chip.center().y), vec2(20.0, 20.0));
            let xresp = ui.interact(xr, ui.id().with(("pend_x", p.local_id)), Sense::click());
            svg_icon::paint(ui.painter(), "md_close", svg_icon::MD_CLOSE, xr.center(), 14.0, if xresp.hovered() { Z100 } else { Z400 });
            if xresp.on_hover_text("Remover").clicked() {
                cc.remove_pending = Some(p.local_id);
            }
            x = chip.right() + 6.0;
        }
        bottom = tray.top() - 4.0;
    }
    // Respondendo / editando
    let bar = |ui: &mut egui::Ui, bottom: &mut f32, text: String, amber: bool, cancel: &mut bool| {
        let r = Rect::from_min_max(pos2(rect.left() + 12.0, *bottom - 32.0), pos2(rect.right() - 12.0, *bottom));
        let (bg, fg) = if amber {
            (Color32::from_rgba_unmultiplied(245, 158, 11, 26), Color32::from_rgb(252, 211, 77))
        } else {
            (Z900, Z300)
        };
        ui.painter().rect_filled(r, Rounding::same(8.0), bg);
        let g = truncated(ui, &text, regular(12.0), fg, r.width() - 40.0);
        ui.painter().galley(pos2(r.left() + 10.0, r.center().y - g.size().y / 2.0), g, fg);
        let xr = Rect::from_center_size(pos2(r.right() - 14.0, r.center().y), vec2(20.0, 20.0));
        let xresp = ui.interact(xr, ui.id().with(("bar_x", amber)), Sense::click());
        svg_icon::paint(ui.painter(), "md_close", svg_icon::MD_CLOSE, xr.center(), 14.0, if xresp.hovered() { Z100 } else { fg });
        if xresp.clicked() {
            *cancel = true;
        }
        *bottom = r.top() - 4.0;
    };
    if st.editing_id.is_some() {
        bar(ui, &mut bottom, "Editando mensagem · Esc para cancelar · Enter para salvar".into(), true, &mut cc.cancel_edit);
    } else if let Some(r) = st.reply_to.clone() {
        let who = st.authors.get(&r.author_id).map(|a| a.name.clone()).unwrap_or(r.author_name.clone());
        bar(ui, &mut bottom, format!("Respondendo a {who}"), false, &mut cc.cancel_reply);
    }
    if let Some(err) = st.error_msg.clone() {
        let g = truncated(ui, &err, regular(12.0), RED_500, rect.width() - 24.0);
        ui.painter().galley(pos2(rect.left() + 14.0, bottom - g.size().y), g, RED_500);
        bottom -= 20.0;
    }

    // --- Mensagens (+ paineis Fixadas / Busca no topo) ---
    let mut msgs_top = head.bottom() + 1.0;
    if st.pins_open {
        let pr = Rect::from_min_max(pos2(rect.left() + 8.0, msgs_top + 4.0), pos2(rect.right() - 8.0, (msgs_top + 140.0).min(bottom - 40.0)));
        ui.painter().rect(pr, Rounding::same(8.0), Z900, Stroke::new(1.0_f32, Z700));
        let mut pui = ui.new_child(egui::UiBuilder::new().max_rect(pr.shrink(8.0)).layout(Layout::top_down(Align::Min)));
        pui.label(RichText::new(format!("Mensagens fixadas ({})", st.pinned_messages.len())).size(12.0).semibold().color(Z100));
        egui::ScrollArea::vertical().id_salt("grp_pins_scroll").max_height(96.0).show(&mut pui, |ui| {
            if st.pinned_messages.is_empty() {
                ui.label(RichText::new("Nenhuma mensagem fixada neste canal.").size(11.5).color(Z500));
            }
            for pm in &st.pinned_messages {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{}: {}", pm.author_name, pm.body)).size(11.5).color(Z300));
                });
            }
        });
        msgs_top = pr.bottom() + 4.0;
    } else if st.search_open {
        let sr = Rect::from_min_max(pos2(rect.left() + 8.0, msgs_top + 4.0), pos2(rect.right() - 8.0, (msgs_top + 150.0).min(bottom - 40.0)));
        ui.painter().rect(sr, Rounding::same(8.0), Z900, Stroke::new(1.0_f32, Z700));
        let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(sr.shrink(8.0)).layout(Layout::top_down(Align::Min)));
        sui.horizontal(|ui| {
            let te = ui.add(egui::TextEdit::singleline(&mut st.search_query_group).desired_width((sr.width() - 110.0).max(120.0)).hint_text("Buscar mensagens no grupo..."));
            if (ui.button("Buscar").clicked() || (te.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))) && !st.search_query_group.trim().is_empty() {
                c.search_group = Some((gid.to_string(), st.search_query_group.clone()));
            }
        });
        egui::ScrollArea::vertical().id_salt("grp_search_scroll").max_height(92.0).show(&mut sui, |ui| {
            for sm in &st.search_results {
                ui.label(RichText::new(format!("{}: {}", sm.author_name, sm.body)).size(11.5).color(Z300));
            }
        });
        msgs_top = sr.bottom() + 4.0;
    }

    let msgs = Rect::from_min_max(pos2(rect.left() + 1.0, msgs_top), pos2(rect.right() - 1.0, bottom));
    let mut mui = ui.new_child(egui::UiBuilder::new().max_rect(msgs).layout(Layout::top_down(Align::Min)));
    if !st.messages_loaded {
        mui.add_space(24.0);
        mui.vertical_centered(|ui| ui.label(RichText::new("Carregando…").size(14.0).color(Z400)));
    } else {
        egui::ScrollArea::vertical()
            .id_salt(("grp_msgs", cid.clone()))
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(&mut mui, |ui| {
                let w = msgs.width() - 24.0;
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(32.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(format!("Começo de {name}")).size(14.0).semibold().color(Z300));
                    ui.add_space(2.0);
                    ui.label(RichText::new("O que for dito aqui fica salvo para todo mundo do grupo.").size(12.0).color(Z400));
                });
                ui.add_space(12.0);
                let mut prev: Option<&GroupMessage> = None;
                for m in &st.messages {
                    let grouped = m.reply_to.is_none()
                        && prev.is_some_and(|p| p.author_id == m.author_id && m.created_at.saturating_sub(p.created_at) < GROUP_GAP_MS);
                    ui.add_space(if grouped { 0.0 } else { 10.0 });
                    let mentions_me = !my_id.is_empty() && m.mentions.iter().any(|x| x == my_id);
                    let start = ui.cursor().top();
                    let row_bg_idx = ui.painter().add(egui::Shape::Noop);
                    let row = ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            ui.spacing_mut().item_spacing.y = 3.0;
                            render_one_message(ui, st, m, grouped, w, my_id, avatars, emojis, images, &mention_names, c, &mut cc);
                        });
                    });
                    let rr = Rect::from_min_max(pos2(msgs.left() + 4.0, start - 2.0), pos2(msgs.right() - 4.0, row.response.rect.bottom() + 2.0));
                    let hovered = ui.rect_contains_pointer(rr);
                    if mentions_me {
                        ui.painter().set(row_bg_idx, egui::Shape::rect_filled(rr, Rounding::same(8.0), Color32::from_rgba_unmultiplied(59, 130, 246, 64)));
                    } else if hovered {
                        ui.painter().set(row_bg_idx, egui::Shape::rect_filled(rr, Rounding::same(8.0), Z900.gamma_multiply(0.7)));
                    }
                    // O menu da mensagem (botao direito), como as acoes do site
                    let menu = ui.interact(rr, ui.id().with(("msg_menu", &m.id)), Sense::click());
                    menu.context_menu(|ui| {
                        ui.set_min_width(190.0);
                        ui.label(RichText::new("Reagir").size(11.0).color(Z400));
                        ui.horizontal(|ui| {
                            for em in QUICK_REACTIONS {
                                let on = m.reactions.get(em).is_some_and(|u| u.iter().any(|x| x == my_id));
                                if ui.selectable_label(on, RichText::new(em).size(16.0)).clicked() {
                                    cc.react = Some((m.id.clone(), em.to_string(), !on));
                                    ui.close_menu();
                                }
                            }
                        });
                        ui.separator();
                        if ui.button("Responder").clicked() {
                            cc.reply = Some(m.id.clone());
                            ui.close_menu();
                        }
                        if !m.body.is_empty() && ui.button("Copiar texto").clicked() {
                            ui.ctx().copy_text(m.body.clone());
                            ui.close_menu();
                        }
                        let pin_lbl = if m.pinned_at.is_some() { "Desafixar" } else { "Fixar mensagem" };
                        if ui.button(pin_lbl).clicked() {
                            cc.pin = Some((m.id.clone(), m.pinned_at.is_none()));
                            ui.close_menu();
                        }
                        if m.author_id == my_id {
                            if !m.body.is_empty() && ui.button("Editar").clicked() {
                                cc.edit = Some((m.id.clone(), m.body.clone()));
                                ui.close_menu();
                            }
                            if ui.button(RichText::new("Apagar").color(Color32::from_rgb(248, 113, 113))).clicked() {
                                cc.delete = Some(m.id.clone());
                                ui.close_menu();
                            }
                        }
                    });
                    prev = Some(m);
                }
                ui.add_space(8.0);
            });
    }

    // Sugestoes de mencao por cima das mensagens, logo acima da caixa
    if !suggestions.is_empty() && focused {
        let h = suggestions.len() as f32 * 34.0 + 12.0;
        let r = Rect::from_min_max(pos2(comp.left(), comp.top() - 8.0 - h), pos2(comp.left() + 280.0_f32.min(comp.width()), comp.top() - 8.0));
        ui.painter().rect(r, Rounding::same(12.0), Z950, Stroke::new(1.0_f32, Z800));
        for (i, (uid, n)) in suggestions.iter().enumerate() {
            let rr = Rect::from_min_size(pos2(r.left() + 6.0, r.top() + 6.0 + i as f32 * 34.0), vec2(r.width() - 12.0, 32.0));
            let resp = ui.interact(rr, ui.id().with(("mention_sug", i)), Sense::click());
            if resp.hovered() || i == st.mention_sel.min(suggestions.len() - 1) {
                ui.painter().rect_filled(rr, Rounding::same(8.0), Z900);
            }
            let av = Rect::from_min_size(pos2(rr.left() + 6.0, rr.center().y - 11.0), vec2(22.0, 22.0));
            if uid.is_empty() {
                ui.painter().circle_filled(av.center(), 11.0, Z800);
                ui.painter().text(av.center(), Align2::CENTER_CENTER, "@", semibold(12.0), Z300);
            } else {
                paint_avatar(ui.painter(), av, avatars.get(uid).copied(), n);
            }
            ui.painter().text(pos2(av.right() + 8.0, rr.center().y), Align2::LEFT_CENTER, n, semibold(13.0), Z100);
            if resp.clicked() {
                cc.insert_mention = Some((uid.clone(), n.clone()));
            }
        }
    }

    // --- Efeitos ---
    if let Some(url) = cc.open_url.take() {
        crate::ui::external_link::request(&url);
    }
    if cc.cancel_reply {
        st.reply_to = None;
    }
    if cc.cancel_edit {
        st.editing_id = None;
        st.draft.clear();
    }
    if let Some(id) = cc.reply {
        st.reply_to = st.messages.iter().find(|m| m.id == id).cloned();
        st.editing_id = None;
        ui.memory_mut(|m| m.request_focus(input_id));
    }
    if let Some((id, text)) = cc.edit {
        st.editing_id = Some(id);
        st.draft = text;
        st.reply_to = None;
        ui.memory_mut(|m| m.request_focus(input_id));
    }
    if let Some(id) = cc.delete {
        c.delete_msg = Some((gid.to_string(), cid.clone(), id));
    }
    if let Some((id, emoji, on)) = cc.react {
        c.react = Some((gid.to_string(), cid.clone(), id, emoji, on));
    }
    if let Some((id, pinned)) = cc.pin {
        c.pin_msg = Some((gid.to_string(), cid.clone(), id, pinned));
    }
    if let Some(local) = cc.remove_pending {
        st.pending.retain(|p| p.local_id != local);
    }
    if cc.attach {
        c.attach = true;
    }
    if let Some((uid, n)) = cc.insert_mention {
        if let Some(at) = st.draft.rfind('@') {
            st.draft.truncate(at);
        }
        if !uid.is_empty() && !st.mention_map.iter().any(|(nm, _)| nm == &n) {
            st.mention_map.push((n.clone(), uid));
        }
        st.draft.push('@');
        st.draft.push_str(&n);
        st.draft.push(' ');
        st.mention_sel = 0;
        // Cursor no fim
        if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), input_id) {
            let end = egui::text::CCursor::new(st.draft.chars().count());
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
            state.store(ui.ctx(), input_id);
        }
    }
    let uploading = st.pending.iter().any(|p| p.token.is_none() && p.error.is_none());
    let tokens: Vec<String> = st.pending.iter().filter_map(|p| p.token.clone()).collect();
    if submit && !uploading && (!st.draft.trim().is_empty() || !tokens.is_empty()) {
        if let Some(mid) = st.editing_id.take() {
            c.edit_msg = Some((gid.to_string(), cid.clone(), mid, st.draft.trim().to_string()));
        } else {
            // `@Nome` escolhido vira `<@id>` (como o site manda); `@todos` vai em `mentions`.
            let mut text = st.draft.trim().to_string();
            let mut names = st.mention_map.clone();
            names.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
            for (n, id) in names {
                text = text.replace(&format!("@{n}"), &format!("<@{id}>"));
            }
            let lower = text.to_lowercase();
            let everyone = lower.contains("@todos") || lower.contains("@everyone");
            c.send_full = Some((gid.to_string(), cid.clone(), text, tokens, st.reply_to.as_ref().map(|r| r.id.clone()), everyone));
            st.mention_map.clear();
            st.pending.clear();
            st.reply_to = None;
        }
        st.draft.clear();
        ui.memory_mut(|m| m.request_focus(input_id));
    }
}

/// `@algo` no fim do texto (o que se esta digitando): a busca das sugestoes de mencao.
fn mention_query(draft: &str) -> Option<&str> {
    let at = draft.rfind('@')?;
    if at > 0 && !draft[..at].ends_with(char::is_whitespace) {
        return None;
    }
    let q = &draft[at + 1..];
    (!q.contains(char::is_whitespace) && q.len() <= 32).then_some(q)
}

/// Uma mensagem: a citacao da respondida, o cabecalho (foto 20, nome, hora), o texto, imagens,
/// arquivos, embeds de bots, o cartao do link e as reacoes.
#[allow(clippy::too_many_arguments)]
fn render_one_message(
    ui: &mut egui::Ui,
    st: &GroupsModState,
    m: &GroupMessage,
    grouped: bool,
    w: f32,
    my_id: &str,
    avatars: &HashMap<String, egui::TextureId>,
    emojis: &HashMap<String, egui::TextureId>,
    images: &HashMap<String, (egui::TextureId, Vec2)>,
    mention_names: &HashSet<String>,
    c: &mut Clicks,
    cc: &mut ChatClicks,
) {
    // A respondida: `text-xs text-zinc-400` com o nome
    if let Some(r) = m.reply_to.as_ref() {
        let who = st.authors.get(&r.from).map(|a| a.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| r.name.clone());
        let text = if r.text.is_empty() {
            match r.kind.as_deref() {
                Some("gif") => "[GIF]".to_string(),
                _ => "[Imagem]".to_string(),
            }
        } else {
            crate::ui::chat_markdown::strip_markdown(&r.text).replace('\n', " ")
        };
        let (rr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
        let p = ui.painter();
        p.add(egui::Shape::line(
            vec![pos2(rr.left() + 6.0, rr.bottom()), pos2(rr.left() + 6.0, rr.center().y + 2.0), pos2(rr.left() + 18.0, rr.center().y)],
            Stroke::new(2.0_f32, Z600),
        ));
        let wg = ui.painter().layout_no_wrap(who.clone(), semibold(12.0), Z300);
        let ww = wg.size().x;
        ui.painter().galley(pos2(rr.left() + 22.0, rr.center().y - wg.size().y / 2.0), wg, Z300);
        let tg = truncated(ui, &text, regular(12.0), Z500, w - ww - 34.0);
        ui.painter().galley(pos2(rr.left() + 28.0 + ww, rr.center().y - tg.size().y / 2.0), tg, Z500);
    }
    if !grouped {
        let author = st.authors.get(&m.author_id);
        let aname = author.map(|a| a.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| m.author_name.clone());
        let color = author
            .and_then(|a| a.name_color.as_deref())
            .and_then(|c| crate::net::protocol::resolve_name_color_rgb(Some(c)))
            .map(|[r, g, b]| Color32::from_rgb(r, g, b))
            .unwrap_or(Z300);
        let (r, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
        let av = Rect::from_min_size(pos2(r.left(), r.center().y - 10.0), vec2(20.0, 20.0));
        paint_avatar(ui.painter(), av, avatars.get(&m.author_id).copied(), &aname);
        let ng = truncated(ui, &aname, semibold(14.0), color, w * 0.6);
        let nw = ng.size().x;
        ui.painter().galley(pos2(av.right() + 6.0, r.center().y - ng.size().y / 2.0), ng, color);
        let mut x = av.right() + 6.0 + nw + 6.0;
        if author.is_some_and(|a| a.bot) {
            let g = ui.painter().layout_no_wrap("BOT".into(), semibold(9.5), Color32::WHITE);
            let br = Rect::from_min_size(pos2(x, r.center().y - 7.5), vec2(g.size().x + 8.0, 15.0));
            ui.painter().rect_filled(br, Rounding::same(4.0), Color32::from_rgb(88, 101, 242));
            ui.painter().galley(br.center() - g.size() / 2.0, g, Color32::WHITE);
            x = br.right() + 6.0;
        }
        ui.painter().text(pos2(x, r.center().y + 1.0), Align2::LEFT_CENTER, time_label(m.created_at), regular(12.0), Z500);
        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && author.is_some_and(|a| !a.guest && !a.bot) {
            c.profile = Some(m.author_id.clone());
        }
    }
    // Texto (com `<@id>` e `<#sala>` trocados pelo nome)
    if !m.body.is_empty() {
        let (body, extra) = expand_tokens(&m.body, st);
        let names: std::borrow::Cow<HashSet<String>> = if extra.is_empty() {
            std::borrow::Cow::Borrowed(mention_names)
        } else {
            let mut all = mention_names.clone();
            all.extend(extra);
            std::borrow::Cow::Owned(all)
        };
        if let Some(url) = paint_message_text(ui, &body, w, Z100, emojis, &names) {
            cc.open_url = Some(url);
        }
    }
    if m.edited_at.is_some() {
        ui.label(RichText::new("(editada)").size(11.0).color(Z500));
    }
    // GIF e imagens (`images` e anexos de imagem)
    let mut pics: Vec<String> = Vec::new();
    if m.kind.as_deref() == Some("gif") {
        if let Some(u) = m.url.clone() {
            pics.push(u);
        }
    }
    pics.extend(m.images.iter().cloned());
    pics.extend(m.attachments.iter().filter(|a| a.kind == "image" || a.mime.starts_with("image/")).map(|a| a.url.clone()));
    for (i, u) in pics.iter().enumerate() {
        if chat_image(ui, images.get(u).copied(), w, &format!("{}-{i}", m.id)) {
            cc.open_url = Some(u.clone());
        }
    }
    // Arquivos (`MessageAttachments`): icone, nome em azul e o tamanho
    for a in m.attachments.iter().filter(|a| !(a.kind == "image" || a.mime.starts_with("image/"))) {
        let (r, resp) = ui.allocate_exact_size(vec2(w.min(360.0), 48.0), Sense::click());
        ui.painter().rect(r, Rounding::same(8.0), Z900, Stroke::new(1.0_f32, if resp.hovered() { Z700 } else { Z800 }));
        let icon = match a.kind.as_str() {
            "video" => ("md_videocam", svg_icon::MD_VIDEOCAM),
            "audio" => ("md_volume_up", svg_icon::MD_VOLUME_UP),
            _ => ("md_content_copy", svg_icon::MD_CONTENT_COPY),
        };
        svg_icon::paint(ui.painter(), icon.0, icon.1, pos2(r.left() + 22.0, r.center().y), 22.0, Z400);
        let ng = truncated(ui, &a.name, semibold(13.0), BLUE_400, r.width() - 60.0);
        ui.painter().galley(pos2(r.left() + 42.0, r.top() + 7.0), ng, BLUE_400);
        ui.painter().text(pos2(r.left() + 42.0, r.bottom() - 12.0), Align2::LEFT_CENTER, human_size(a.size), regular(11.0), Z500);
        if resp.on_hover_text("Abrir arquivo").on_hover_cursor(CursorIcon::PointingHand).clicked() {
            cc.open_url = Some(a.url.clone());
        }
    }
    // Embeds de bots: barra de cor a esquerda, autor, titulo, descricao, campos, imagem
    for e in &m.embeds {
        let bar = e
            .color
            .map(|c| Color32::from_rgb(((c >> 16) & 255) as u8, ((c >> 8) & 255) as u8, (c & 255) as u8))
            .unwrap_or(Z700);
        let ew = w.min(440.0);
        let start = ui.cursor().top();
        let idx = ui.painter().add(egui::Shape::Noop);
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            ui.vertical(|ui| {
                ui.set_width(ew - 28.0);
                ui.add_space(10.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                if let Some(a) = e.author.as_ref().filter(|a| !a.name.is_empty()) {
                    ui.label(RichText::new(&a.name).size(12.0).semibold().color(Z100));
                }
                if let Some(t) = e.title.as_ref().filter(|t| !t.is_empty()) {
                    let r = ui.add(egui::Label::new(RichText::new(t).size(14.0).semibold().color(if e.url.is_some() { BLUE_400 } else { Z50 })).sense(Sense::click()));
                    if let Some(u) = e.url.clone() {
                        if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                            cc.open_url = Some(u);
                        }
                    }
                }
                if let Some(d) = e.description.as_ref().filter(|d| !d.is_empty()) {
                    if let Some(u) = paint_message_text(ui, d, ew - 28.0, Z300, emojis, mention_names) {
                        cc.open_url = Some(u);
                    }
                }
                for f in &e.fields {
                    ui.label(RichText::new(&f.name).size(12.0).semibold().color(Z100));
                    ui.label(RichText::new(&f.value).size(13.0).color(Z300));
                }
                if let Some(img) = e.image.as_ref().or(e.thumbnail.as_ref()) {
                    if chat_image(ui, images.get(img).copied(), ew - 28.0, "embed") {
                        cc.open_url = Some(img.clone());
                    }
                }
                if let Some(f) = e.footer.as_ref().filter(|f| !f.name.is_empty()) {
                    ui.label(RichText::new(&f.name).size(11.0).color(Z500));
                }
                ui.add_space(10.0);
            });
        });
        let end = ui.cursor().top();
        let er = Rect::from_min_max(pos2(ui.min_rect().left(), start), pos2(ui.min_rect().left() + ew, end - 3.0));
        ui.painter().set(idx, egui::Shape::Vec(vec![
            egui::Shape::rect_filled(er, Rounding::same(6.0), Z900),
            egui::Shape::rect_filled(Rect::from_min_max(er.min, pos2(er.left() + 4.0, er.bottom())), Rounding { nw: 6.0, sw: 6.0, ne: 0.0, se: 0.0 }, bar),
        ]));
    }
    // O cartao do primeiro link (`LinkPreviewCard`): imagem a esquerda, site, titulo e descricao
    if m.embeds.is_empty() {
        if let Some(Some(p)) = first_url(&m.body).and_then(|u| st.previews.get(&u)) {
            let (r, resp) = ui.allocate_exact_size(vec2(w.min(384.0), 72.0), Sense::click());
            ui.painter().rect(r, Rounding::same(12.0), Z950, Stroke::new(1.0_f32, if resp.hovered() { Z700 } else { Z800 }));
            let mut tx = r.left() + 10.0;
            if let Some((t, _)) = p.image.as_ref().and_then(|u| images.get(u)) {
                let ir = Rect::from_min_size(r.min + vec2(1.0, 1.0), vec2(80.0, r.height() - 2.0));
                ui.painter().add(egui::Shape::Rect(egui::epaint::RectShape {
                    rect: ir,
                    rounding: Rounding { nw: 11.0, sw: 11.0, ne: 0.0, se: 0.0 },
                    fill: Color32::WHITE,
                    stroke: Stroke::NONE,
                    blur_width: 0.0,
                    fill_texture_id: *t,
                    uv: Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                }));
                tx = ir.right() + 10.0;
            }
            let tw = r.right() - 10.0 - tx;
            let sg = truncated(ui, &p.site_name.to_uppercase(), regular(11.0), Z500, tw);
            ui.painter().galley(pos2(tx, r.top() + 9.0), sg, Z500);
            let tg = truncated(ui, p.title.as_deref().unwrap_or(""), semibold(12.0), Z100, tw);
            ui.painter().galley(pos2(tx, r.top() + 26.0), tg, Z100);
            if let Some(d) = p.description.as_deref() {
                let dg = truncated(ui, d, regular(11.0), Z400, tw);
                ui.painter().galley(pos2(tx, r.top() + 46.0), dg, Z400);
            }
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                cc.open_url = Some(p.url.clone());
            }
        }
    }
    // Reacoes: `rounded-full border px-2 py-0.5`, a sua em azul
    if !m.reactions.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            let mut keys: Vec<&String> = m.reactions.keys().collect();
            keys.sort();
            for em in keys {
                let users = &m.reactions[em];
                if users.is_empty() {
                    continue;
                }
                let mine = users.iter().any(|u| u == my_id);
                let (label, emoji_id) = match split_emoji_tokens(em).first() {
                    Some(Seg::Emoji { id, .. }) => (format!("{}", users.len()), Some(id.to_string())),
                    _ => (format!("{em} {}", users.len()), None),
                };
                let g = ui.painter().layout_no_wrap(label, regular(12.0), Z300);
                let extra = if emoji_id.is_some() { 20.0 } else { 0.0 };
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 16.0 + extra, 24.0), Sense::click());
                let (bg, border) = if mine {
                    (Color32::from_rgba_unmultiplied(59, 130, 246, 38), Color32::from_rgba_unmultiplied(59, 130, 246, 128))
                } else {
                    (Z900, Z800)
                };
                ui.painter().rect(r, Rounding::same(12.0), bg, Stroke::new(1.0_f32, border));
                let mut x = r.left() + 8.0;
                if let Some(id) = emoji_id {
                    let er = Rect::from_min_size(pos2(x, r.center().y - 8.0), vec2(16.0, 16.0));
                    if let Some(t) = emojis.get(&id) {
                        ui.painter().image(*t, er, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    x += 20.0;
                }
                ui.painter().galley(pos2(x, r.center().y - g.size().y / 2.0), g, Z300);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    cc.react = Some((m.id.clone(), em.clone(), !mine));
                }
            }
        });
    }
}

/// `GroupMembersPanel`: "Membros" com Online / Offline, foto 26 e nome; quem esta em sala de voz
/// mostra o nome da sala em verde.
/// `#rrggbb` -> cor
fn hex_color(s: &str) -> Option<Color32> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn render_members(
    ui: &mut egui::Ui,
    rect: Rect,
    st: &GroupsModState,
    avatars: &HashMap<String, egui::TextureId>,
    _my_id: &str,
    c: &mut Clicks,
) {
    card(ui, rect);
    let head = Rect::from_min_size(rect.min, vec2(rect.width(), 40.0));
    ui.painter().hline((rect.left() + 1.0)..=(rect.right() - 1.0), head.bottom(), Stroke::new(1.0_f32, Z800));
    ui.painter().text(pos2(head.left() + 12.0, head.center().y), Align2::LEFT_CENTER, "Membros", semibold(14.0), Z300);
    // Contador `rounded-full bg-zinc-800 px-2 py-0.5 text-xs`: o ponto verde + online, pessoas + total
    let online = st.members.iter().filter(|m| m.online).count();
    let label = format!("{online}   {}", st.members.len());
    let gal = ui.painter().layout_no_wrap(label, semibold(12.0), Z300);
    let bw = gal.size().x + 34.0;
    let br = Rect::from_min_size(pos2(head.right() - 12.0 - bw, head.center().y - 10.0), vec2(bw, 20.0));
    ui.painter().rect_filled(br, Rounding::same(10.0), Z800);
    ui.painter().circle_filled(pos2(br.left() + 10.0, br.center().y), 3.0, EMERALD_500);
    ui.painter().galley(pos2(br.left() + 18.0, br.center().y - gal.size().y / 2.0), gal, Z300);
    svg_icon::paint(ui.painter(), "md_people", svg_icon::MD_PEOPLE, pos2(br.right() - 9.0 - 0.0, br.center().y), 12.0, Z500);

    // Sala de voz de cada um
    let mut in_room: HashMap<String, String> = HashMap::new();
    for (cid, people) in &st.voice {
        if let Some(ch) = st.channels.iter().find(|c| &c.id == cid) {
            for p in people {
                in_room.insert(p.user_id.clone(), ch.name.clone());
            }
        }
    }
    let list = Rect::from_min_max(pos2(rect.left() + 6.0, head.bottom() + 8.0), pos2(rect.right() - 6.0, rect.bottom() - 6.0));
    let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt("grp_members").auto_shrink([false, false]).show(&mut lui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let w = list.width();
        if st.members.is_empty() {
            ui.label(RichText::new("Carregando…").size(14.0).color(Z400));
            return;
        }
        // As secoes do Discord: quem esta por perto fica sob o seu cargo mais alto "exibido
        // separadamente", na ordem dos cargos; o resto em "Online"; depois "Offline". Quem esta
        // numa sala de voz conta como online.
        let roles = &st.info.roles;
        let is_online = |m: &GroupMember| m.online || in_room.contains_key(&m.id);
        let mut sections: Vec<(String, Vec<&GroupMember>, bool)> = Vec::new();
        let mut rest: Vec<&GroupMember> = Vec::new();
        let mut by_role: HashMap<&str, Vec<&GroupMember>> = HashMap::new();
        for m in st.members.iter().filter(|m| is_online(m)) {
            match roles.iter().find(|r| r.hoist && m.role_ids.iter().any(|id| id == &r.id)) {
                Some(r) => by_role.entry(r.id.as_str()).or_default().push(m),
                None => rest.push(m),
            }
        }
        for r in roles {
            if let Some(people) = by_role.remove(r.id.as_str()) {
                sections.push((r.name.clone(), people, true));
            }
        }
        if !rest.is_empty() {
            sections.push(("Online".to_string(), rest, true));
        }
        let offline: Vec<&GroupMember> = st.members.iter().filter(|m| !is_online(m)).collect();
        if !offline.is_empty() {
            sections.push(("Offline".to_string(), offline, false));
        }
        // A cor do nome: a do cargo mais alto que tem cor (`roleColorOf`)
        let role_color = |m: &GroupMember| -> Option<Color32> {
            roles
                .iter()
                .filter(|r| m.role_ids.iter().any(|id| id == &r.id))
                .find_map(|r| r.color.as_deref().and_then(hex_color))
        };
        for (title, group, on) in sections {
            // `flex items-end gap-1.5 px-2 pb-1 text-xs font-semibold text-zinc-400`
            ui.add_space(8.0);
            let (hr, _) = ui.allocate_exact_size(vec2(w, 18.0), Sense::hover());
            let count = format!("— {}", group.len());
            let cg = ui.painter().layout_no_wrap(count, semibold(12.0), Z400);
            let tg = truncated(ui, &title, semibold(12.0), Z400, (w - 16.0 - cg.size().x - 6.0).max(20.0));
            let tw = tg.size().x;
            ui.painter().galley(pos2(hr.left() + 8.0, hr.bottom() - 2.0 - tg.size().y), tg, Z400);
            ui.painter().galley(pos2(hr.left() + 8.0 + tw + 6.0, hr.bottom() - 2.0 - cg.size().y), cg, Z400);
            ui.add_space(2.0);
            for m in group {
                let room = in_room.get(&m.id);
                let h = if room.is_some() { 48.0 } else { 40.0 };
                let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, Rounding::same(8.0), Z900);
                }
                let alpha = if on { 1.0 } else { 0.55 };
                let name = if m.display_name.is_empty() { &m.username } else { &m.display_name };
                let av = Rect::from_min_size(pos2(r.left() + 8.0, r.center().y - 13.0), vec2(26.0, 26.0));
                paint_avatar(ui.painter(), av, avatars.get(&m.id).copied(), name);
                if alpha < 1.0 {
                    ui.painter().circle_filled(av.center(), 13.0, Z950.gamma_multiply(0.45));
                }
                let color = role_color(m)
                    .or_else(|| {
                        m.name_color
                            .as_deref()
                            .and_then(|c| crate::net::protocol::resolve_name_color_rgb(Some(c)))
                            .map(|[r, g, b]| Color32::from_rgb(r, g, b))
                    })
                    .unwrap_or(Color32::from_rgb(228, 228, 231));
                let owner = m.role.as_deref() == Some("owner") || (!st.info.owner_id.is_empty() && st.info.owner_id == m.id);
                let crown_w = if owner { 16.0 } else { 0.0 };
                let ng = truncated(ui, name, semibold(14.0), color.gamma_multiply(alpha), r.right() - 8.0 - crown_w - (av.right() + 8.0));
                let nw = ng.size().x;
                let ty = if room.is_some() { r.center().y - 8.0 } else { r.center().y };
                ui.painter().galley(pos2(av.right() + 8.0, ty - ng.size().y / 2.0), ng, color.gamma_multiply(alpha));
                if owner {
                    // A coroa do dono (`FaCrown text-amber-500`)
                    let cpos = pos2(av.right() + 8.0 + nw + 9.0, ty);
                    let gold = Color32::from_rgb(245, 158, 11);
                    ui.painter().add(egui::Shape::convex_polygon(
                        vec![
                            pos2(cpos.x - 6.0, cpos.y + 4.0),
                            pos2(cpos.x - 6.0, cpos.y - 3.0),
                            pos2(cpos.x - 3.0, cpos.y),
                            pos2(cpos.x, cpos.y - 5.0),
                            pos2(cpos.x + 3.0, cpos.y),
                            pos2(cpos.x + 6.0, cpos.y - 3.0),
                            pos2(cpos.x + 6.0, cpos.y + 4.0),
                        ],
                        gold,
                        Stroke::NONE,
                    ));
                }
                if let Some(room) = room {
                    let y = r.center().y + 9.0;
                    svg_icon::paint(ui.painter(), "md_volume_up", svg_icon::MD_VOLUME_UP, pos2(av.right() + 14.0, y), 12.0, EMERALD_500);
                    let rg = truncated(ui, room, regular(11.0), EMERALD_500, r.right() - 8.0 - (av.right() + 24.0));
                    ui.painter().galley(pos2(av.right() + 22.0, y - rg.size().y / 2.0), rg, EMERALD_500);
                }
                let cur_gid = st.selected_group_id.clone().unwrap_or_default();
                let is_owner_self = !st.info.owner_id.is_empty() && st.info.owner_id == _my_id;
                let can_mod = is_owner_self || st.info.my_permissions.iter().any(|p| p == "manageGroup" || p == "manageMembers" || p == "manageRoles");
                let m_id = m.id.clone();
                let m_name = name.to_string();
                let m_roles = m.role_ids.clone();
                let m_guest = m.guest;
                let m_bot = m.bot;
                let resp = resp.clone().on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() && !m_guest && !m_bot {
                    c.profile = Some(m_id.clone());
                }
                resp.context_menu(|ui| {
                    ui.set_min_width(170.0);
                    if !m_guest && !m_bot {
                        if ui.button("Ver perfil").clicked() {
                            c.profile = Some(m_id.clone());
                            ui.close_menu();
                        }
                        #[cfg(feature = "mod_mensagens")]
                        if m_id != _my_id && ui.button("Enviar mensagem (DM)").clicked() {
                            c.dm_user = Some((m_id.clone(), m_name.clone()));
                            ui.close_menu();
                        }
                    }
                    if can_mod && m_id != _my_id && !owner {
                        if !roles.is_empty() {
                            ui.separator();
                            ui.menu_button("Cargos", |ui| {
                                for r in roles {
                                    let has = m_roles.iter().any(|id| id == &r.id);
                                    if ui.checkbox(&mut { has }, &r.name).clicked() {
                                        let mut next = m_roles.clone();
                                        if has {
                                            next.retain(|x| x != &r.id);
                                        } else {
                                            next.push(r.id.clone());
                                        }
                                        c.set_member_roles = Some((cur_gid.clone(), m_id.clone(), next));
                                        ui.close_menu();
                                    }
                                }
                            });
                        }
                        ui.separator();
                        if ui.button("Expulsar do grupo").clicked() {
                            c.kick_ban = Some((cur_gid.clone(), m_id.clone(), None));
                            ui.close_menu();
                        }
                        if ui.button(RichText::new("Banir do grupo").color(RED_500)).clicked() {
                            c.kick_ban = Some((cur_gid.clone(), m_id.clone(), Some("Banido pela moderação".into())));
                            ui.close_menu();
                        }
                    }
                });
            }
        }
        ui.add_space(8.0);
    });
}

/// Explorar grupos (`PublicGroupsDirectory`): busca e cartoes com o icone, nome, descricao e
/// quantos membros, com "Entrar".
fn render_explore(ui: &mut egui::Ui, rect: Rect, st: &mut GroupsModState, icons: &HashMap<String, egui::TextureId>, c: &mut Clicks) {
    card(ui, rect);
    let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink(20.0)).layout(Layout::top_down(Align::Min)));
    cui.spacing_mut().item_spacing.y = 0.0;
    cui.label(RichText::new("Explorar grupos").size(20.0).semibold().color(Z50));
    cui.add_space(12.0);
    let id = egui::Id::new("grp_search_public");
    let focused = cui.memory(|m| m.has_focus(id));
    egui::Frame::none()
        .fill(Z900)
        .stroke(Stroke::new(1.0_f32, if focused { Z500 } else { Z700 }))
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
        .show(&mut cui, |ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut st.search_public)
                    .id(id)
                    .frame(false)
                    .font(regular(14.0))
                    .text_color(Z50)
                    .hint_text(RichText::new("Buscar grupos públicos").color(Z500))
                    .desired_width(ui.available_width()),
            );
            if resp.changed() || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) {
                c.search_public = true;
            }
        });
    cui.add_space(16.0);
    let w = cui.available_width();
    egui::ScrollArea::vertical().id_salt("grp_pub_scroll").auto_shrink([false, false]).show(&mut cui, |ui| {
        if st.public_groups.is_empty() {
            ui.label(RichText::new("Nenhum grupo encontrado.").size(14.0).color(Z400));
            return;
        }
        let cols = if w >= 900.0 { 3 } else if w >= 560.0 { 2 } else { 1 };
        let cw = (w - 12.0 * (cols as f32 - 1.0)) / cols as f32;
        for row in st.public_groups.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for g in row {
                    let (r, _) = ui.allocate_exact_size(vec2(cw, 132.0), Sense::hover());
                    ui.painter().rect(r, Rounding::same(12.0), Z950, Stroke::new(1.0_f32, Z800));
                    let icon = Rect::from_min_size(pos2(r.left() + 16.0, r.top() + 16.0), vec2(48.0, 48.0));
                    paint_group_icon(ui.painter(), icon, &g.name, &g.id, icons.get(&g.id).copied(), 12.0);
                    let tx = icon.right() + 12.0;
                    let ng = truncated(ui, &g.name, semibold(14.0), Z50, r.right() - 16.0 - tx);
                    ui.painter().galley(pos2(tx, icon.top() + 4.0), ng, Z50);
                    let count = if g.online_count > 0 {
                        format!("{} online · {} membros", g.online_count, g.member_count)
                    } else {
                        format!("{} membros", g.member_count)
                    };
                    ui.painter().text(pos2(tx, icon.top() + 30.0), Align2::LEFT_CENTER, count, regular(12.0), Z400);
                    if let Some(d) = g.description.as_ref().filter(|d| !d.trim().is_empty()) {
                        let dg = truncated(ui, d, regular(12.0), Z400, r.width() - 32.0);
                        ui.painter().galley(pos2(r.left() + 16.0, icon.bottom() + 10.0), dg, Z400);
                    }
                    let br = Rect::from_min_size(pos2(r.right() - 16.0 - 80.0, r.bottom() - 16.0 - 30.0), vec2(80.0, 30.0));
                    let member = g.member || st.my_groups.iter().any(|m| m.id == g.id);
                    let resp = ui.interact(br, ui.id().with(("join_pub", &g.id)), Sense::click());
                    let fill = if resp.hovered() { Z200 } else { Z50 };
                    ui.painter().rect_filled(br, Rounding::same(8.0), fill);
                    ui.painter().text(br.center(), Align2::CENTER_CENTER, if member { "Abrir" } else { "Entrar" }, semibold(12.0), Z950);
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        if member {
                            c.open_group = Some(g.id.clone());
                        } else {
                            c.join_public = Some(g.id.clone());
                        }
                    }
                }
            });
            ui.add_space(12.0);
        }
    });
}

/// Criar grupo ou entrar por convite (`GroupDialogs`): `max-w-md rounded-2xl p-6`.
fn render_create_dialog(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    let token = app.config.account_token.clone();
    let Some(st) = app.groups_mod.as_mut() else { return };
    let screen = ctx.screen_rect();
    let mut close = false;
    let mut create: Option<(String, String, bool)> = None;
    let mut invite: Option<String> = None;
    let bd = egui::Area::new(egui::Id::new("grp_create_bd"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(128));
            resp.clicked()
        })
        .inner;
    if bd || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    let w = (screen.width() - 32.0).min(448.0);
    egui::Area::new(egui::Id::new("grp_create"))
        .order(egui::Order::Tooltip)
        .pivot(Align2::CENTER_CENTER)
        .fixed_pos(screen.center())
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(Z950)
                .stroke(Stroke::new(1.0_f32, Color32::from_white_alpha(26)))
                .rounding(Rounding::same(16.0))
                .inner_margin(egui::Margin::same(24.0))
                .show(ui, |ui| {
                    ui.set_width(w - 48.0);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new("Criar grupo").size(18.0).semibold().color(Z50));
                    ui.add_space(4.0);
                    ui.label(RichText::new("Um lugar para a sua turma: salas de texto e de voz que ficam.").size(12.0).color(Z400));
                    let field = |ui: &mut egui::Ui, label: &str, text: &mut String, hint: &str| {
                        ui.add_space(14.0);
                        ui.label(RichText::new(label).size(14.0).semibold().color(Z100));
                        ui.add_space(6.0);
                        egui::Frame::none()
                            .fill(Z950)
                            .stroke(Stroke::new(1.0_f32, Z700))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(text)
                                        .frame(false)
                                        .font(regular(14.0))
                                        .text_color(Z50)
                                        .hint_text(RichText::new(hint).color(Z500))
                                        .desired_width(ui.available_width()),
                                );
                            });
                    };
                    field(ui, "Nome do grupo", &mut st.new_group_name, "Ex.: Turma do fim de semana");
                    field(ui, "Descrição (opcional)", &mut st.new_group_desc, "");
                    ui.add_space(12.0);
                    ui.checkbox(&mut st.new_group_public, RichText::new("Público (aparece em Explorar grupos)").size(14.0).color(Z300));
                    ui.add_space(16.0);
                    let can = !st.new_group_name.trim().is_empty();
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), if can { Sense::click() } else { Sense::hover() });
                    let a = if can { 1.0 } else { 0.4 };
                    ui.painter().rect_filled(r, Rounding::same(8.0), (if resp.hovered() && can { Z200 } else { Z50 }).gamma_multiply(a));
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, "Criar grupo", semibold(14.0), Z950);
                    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && can {
                        create = Some((st.new_group_name.trim().to_string(), st.new_group_desc.trim().to_string(), st.new_group_public));
                    }
                    ui.add_space(20.0);
                    let y = ui.cursor().top();
                    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, Z800));
                    ui.add_space(16.0);
                    ui.label(RichText::new("Tem um convite?").size(14.0).semibold().color(Z100));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        egui::Frame::none()
                            .fill(Z950)
                            .stroke(Stroke::new(1.0_f32, Z700))
                            .rounding(Rounding::same(8.0))
                            .inner_margin(egui::Margin::symmetric(12.0, 9.0))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut st.invite_input)
                                        .frame(false)
                                        .font(regular(14.0))
                                        .text_color(Z50)
                                        .hint_text(RichText::new("Código ou link do convite").color(Z500))
                                        .desired_width(w - 48.0 - 24.0 - 90.0),
                                );
                            });
                        let (r, resp) = ui.allocate_exact_size(vec2(80.0, 38.0), Sense::click());
                        ui.painter().rect(r, Rounding::same(8.0), if resp.hovered() { Z900 } else { Color32::TRANSPARENT }, Stroke::new(1.0_f32, Z700));
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, "Entrar", semibold(14.0), Z300);
                        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !st.invite_input.trim().is_empty() {
                            invite = Some(st.invite_input.trim().to_string());
                        }
                    });
                    if let Some(err) = st.error_msg.clone() {
                        ui.add_space(12.0);
                        ui.label(RichText::new(err).size(13.0).color(Color32::from_rgb(248, 113, 113)));
                    }
                });
        });
    if let Some(tok) = token {
        if let Some((n, d, p)) = create {
            spawn_create_group(n, d, p, tok.clone(), st.tx.clone(), ctx.clone());
            st.new_group_name.clear();
            st.new_group_desc.clear();
            close = true;
        }
        if let Some(code) = invite {
            spawn_accept_invite(code, tok, st.tx.clone(), ctx.clone());
            st.invite_input.clear();
            close = true;
        }
    }
    if close {
        st.show_create_group = false;
    }
    let _ = (Z600, json!(null));
}

fn render_group_settings_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    let token = app.config.account_token.clone();
    let my_id = app.self_user_id.clone().unwrap_or_default();
    let Some(st) = app.groups_mod.as_mut() else { return };
    if !st.settings_open {
        return;
    }
    let Some(gid) = st.selected_group_id.clone() else {
        st.settings_open = false;
        return;
    };
    let is_owner = !st.info.owner_id.is_empty() && st.info.owner_id == my_id;
    let can_manage = is_owner || st.info.my_permissions.iter().any(|p| p == "manageGroup");
    let can_roles = is_owner || st.info.my_permissions.iter().any(|p| p == "manageRoles" || p == "manageGroup");
    let can_channels = is_owner || st.info.my_permissions.iter().any(|p| p == "manageChannels" || p == "manageGroup");

    let mut open = true;
    egui::Window::new("Configurações & Aura do Grupo")
        .id(egui::Id::new("golive_group_settings_modal"))
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        .default_size(vec2(540.0, 440.0))
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (idx, lbl) in [
                    (0u8, "Visão Geral"),
                    (1u8, "Cargos"),
                    (2u8, "Canais & Categorias"),
                    (3u8, "Convites"),
                    (4u8, "Banimentos"),
                    (5u8, "Aura (Boost)"),
                ] {
                    if ui.selectable_label(st.settings_tab == idx, RichText::new(lbl).size(12.5)).clicked() {
                        st.settings_tab = idx;
                    }
                }
            });
            ui.separator();
            let Some(ref tok) = token else {
                ui.label("Entre em uma conta para gerenciar o grupo.");
                return;
            };
            egui::ScrollArea::vertical().id_salt("grp_set_scroll").show(ui, |ui| {
                match st.settings_tab {
                    0 => {
                        ui.label(RichText::new("Nome do grupo").size(12.0).color(Z400));
                        ui.add_enabled(can_manage, egui::TextEdit::singleline(&mut st.set_name).desired_width(ui.available_width()));
                        ui.add_space(6.0);
                        ui.label(RichText::new("Descrição").size(12.0).color(Z400));
                        ui.add_enabled(can_manage, egui::TextEdit::multiline(&mut st.set_desc).desired_rows(2).desired_width(ui.available_width()));
                        ui.add_space(6.0);
                        ui.add_enabled(can_manage, egui::Checkbox::new(&mut st.set_public, "Grupo público no diretório"));
                        ui.add_space(6.0);
                        ui.label(RichText::new("Convite personalizado (Aura nível 2)").size(12.0).color(Z400));
                        ui.add_enabled(can_manage, egui::TextEdit::singleline(&mut st.set_custom_invite).desired_width(ui.available_width()).hint_text("codigo-do-grupo"));
                        ui.add_space(8.0);
                        if ui.add_enabled(can_manage && !st.set_name.trim().is_empty(), egui::Button::new("Salvar alterações")).clicked() {
                            let vis = if st.set_public { "public" } else { "private" }.to_string();
                            spawn_update_group_settings(gid.clone(), st.set_name.clone(), st.set_desc.clone(), vis, st.set_custom_invite.clone(), tok.clone(), st.tx.clone(), ctx.clone());
                        }
                        if is_owner {
                            ui.separator();
                            ui.label(RichText::new("Zona de Risco").size(12.5).semibold().color(RED_500));
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut st.transfer_uid).desired_width(220.0).hint_text("ID do novo dono"));
                                if ui.add_enabled(!st.transfer_uid.trim().is_empty(), egui::Button::new("Transferir posse")).clicked() {
                                    spawn_transfer_group(gid.clone(), st.transfer_uid.trim().to_string(), tok.clone(), st.tx.clone(), ctx.clone());
                                    st.transfer_uid.clear();
                                }
                            });
                            if ui.button(RichText::new("Excluir grupo permanentemente").color(RED_500)).clicked() {
                                spawn_delete_group(gid.clone(), tok.clone(), st.tx.clone(), ctx.clone());
                                st.settings_open = false;
                                st.selected_group_id = None;
                            }
                        }
                    }
                    1 => {
                        if can_roles {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut st.new_role_name).desired_width(170.0).hint_text("Nome do cargo"));
                                ui.add(egui::TextEdit::singleline(&mut st.new_role_color).desired_width(80.0).hint_text("#10b981"));
                                ui.checkbox(&mut st.new_role_hoist, "Separar");
                                if ui.add_enabled(!st.new_role_name.trim().is_empty(), egui::Button::new("Criar cargo")).clicked() {
                                    spawn_create_role(gid.clone(), st.new_role_name.clone(), st.new_role_color.clone(), st.new_role_hoist, tok.clone(), st.tx.clone(), ctx.clone());
                                    st.new_role_name.clear();
                                }
                            });
                            ui.separator();
                        }
                        for r in st.info.roles.clone() {
                            ui.horizontal(|ui| {
                                let col = hex_color(r.color.as_deref().unwrap_or("")).unwrap_or(Z300);
                                ui.label(RichText::new(&r.name).size(13.0).color(col));
                                if can_roles {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("Excluir").clicked() {
                                            spawn_delete_role(gid.clone(), r.id.clone(), tok.clone(), st.tx.clone(), ctx.clone());
                                        }
                                    });
                                }
                            });
                        }
                    }
                    2 => {
                        if can_channels {
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut st.new_cat_name).desired_width(200.0).hint_text("Nova categoria..."));
                                if ui.add_enabled(!st.new_cat_name.trim().is_empty(), egui::Button::new("Criar categoria")).clicked() {
                                    let body = json!({ "name": st.new_cat_name.trim() });
                                    spawn_manage_cat_or_channel(gid.clone(), "POST", "categories".into(), Some(body), "Categoria criada!", tok.clone(), st.tx.clone(), ctx.clone());
                                    st.new_cat_name.clear();
                                }
                            });
                            ui.separator();
                        }
                        ui.label(RichText::new("Categorias:").size(12.0).color(Z400));
                        for cat in st.categories.clone() {
                            ui.horizontal(|ui| {
                                ui.label(&cat.name);
                                if can_channels && ui.small_button("Remover").clicked() {
                                    spawn_manage_cat_or_channel(gid.clone(), "DELETE", format!("categories/{}", cat.id), None, "Categoria removida.", tok.clone(), st.tx.clone(), ctx.clone());
                                }
                            });
                        }
                        ui.separator();
                        ui.label(RichText::new("Canais:").size(12.0).color(Z400));
                        for ch in st.channels.clone() {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} ({})", ch.name, ch.kind));
                                if can_channels && ui.small_button("Remover").clicked() {
                                    spawn_manage_cat_or_channel(gid.clone(), "DELETE", format!("channels/{}", ch.id), None, "Canal removido.", tok.clone(), st.tx.clone(), ctx.clone());
                                }
                            });
                        }
                    }
                    3 => {
                        if ui.button("+ Gerar novo convite").clicked() {
                            spawn_create_invite(gid.clone(), tok.clone(), st.tx.clone(), ctx.clone());
                        }
                        ui.add_space(6.0);
                        for inv in st.invites.clone() {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(format!("{} ({} usos)", inv.code, inv.uses)).size(12.5));
                                if ui.small_button("Copiar").clicked() {
                                    ctx.copy_text(format!("https://golive.nemtudo.me/invite/{}", inv.code));
                                }
                                if ui.small_button("Revogar").clicked() {
                                    spawn_revoke_invite(gid.clone(), inv.code.clone(), tok.clone(), st.tx.clone(), ctx.clone());
                                }
                            });
                        }
                    }
                    4 => {
                        if st.bans.is_empty() {
                            ui.label(RichText::new("Nenhum usuário banido.").size(12.0).color(Z400));
                        }
                        for b in st.bans.clone() {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} (@{}) — {}", b.name, b.username, b.reason));
                                if ui.small_button("Desbanir").clicked() {
                                    spawn_unban_member(gid.clone(), b.user_id.clone(), tok.clone(), st.tx.clone(), ctx.clone());
                                }
                            });
                        }
                    }
                    _ => {
                        ui.label(RichText::new(format!("Aura do Grupo — Nível {} ({} boosts)", st.aura_state.level, st.aura_state.count)).size(14.0).semibold().color(EMERALD_500));
                        ui.label(RichText::new("Nível 1: mais qualidade/emojis • Nível 2: convite personalizado • Nível 3: perks completos.").size(11.5).color(Z400));
                        ui.add_space(8.0);
                        let lbl = if st.aura_state.active_by_me { "Remover minha Aura" } else { "Impulsionar grupo com Aura" };
                        if ui.button(lbl).clicked() {
                            spawn_apply_aura(gid.clone(), !st.aura_state.active_by_me, tok.clone(), st.tx.clone(), ctx.clone());
                        }
                        if can_manage {
                            ui.add_space(8.0);
                            ui.label(RichText::new("Canal de anúncios da Aura:").size(12.0).color(Z400));
                            for ch in st.channels.iter().filter(|c| c.kind != "voice").cloned().collect::<Vec<_>>() {
                                let sel = st.aura_state.channel_id.as_deref() == Some(ch.id.as_str());
                                if ui.selectable_label(sel, format!("#{}", ch.name)).clicked() {
                                    spawn_set_aura_channel(gid.clone(), Some(ch.id), tok.clone(), st.tx.clone(), ctx.clone());
                                }
                            }
                        }
                    }
                }
            });
        });
    if !open {
        st.settings_open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::{split_emoji_tokens, Seg};

    #[test]
    fn custom_emoji_tokens_become_images() {
        let segs = split_emoji_tokens("oi <:voce:1a178e1a38684e778fe2> tudo <a:dance:abc123>!");
        let kinds: Vec<String> = segs
            .iter()
            .map(|s| match s {
                Seg::Text(t) => format!("t:{t}"),
                Seg::Emoji { id, name } => format!("e:{name}:{id}"),
            })
            .collect();
        assert_eq!(kinds, vec!["t:oi ", "e:voce:1a178e1a38684e778fe2", "t: tudo ", "e:dance:abc123", "t:!"]);
    }

    #[test]
    fn a_lone_angle_bracket_stays_text() {
        let segs = split_emoji_tokens("2 < 3 e <:x>");
        assert!(segs.iter().all(|s| matches!(s, Seg::Text(_))));
    }
}

/// Troca `<@id>` por `@Nome` e `<#id>` por `#sala` (com espacos inquebraveis, para o nome nao
/// partir no meio). Devolve tambem os nomes, para o texto os destacar como mencao.
fn expand_tokens(text: &str, st: &GroupsModState) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let parsed = tail.find('>').and_then(|end| {
            let inner = &tail[1..end];
            if let Some(id) = inner.strip_prefix('@') {
                let name = st
                    .authors
                    .get(id)
                    .map(|a| a.name.clone())
                    .or_else(|| st.members.iter().find(|m| m.id == id).map(|m| if m.display_name.is_empty() { m.username.clone() } else { m.display_name.clone() }))
                    .unwrap_or_else(|| "alguém".into());
                Some((format!("@{}", name.replace(' ', " ")), Some(name), end))
            } else if let Some(id) = inner.strip_prefix('#') {
                let name = st.channels.iter().find(|c| c.id == id).map(|c| c.name.clone()).unwrap_or_else(|| "sala".into());
                Some((format!("#{}", name.replace(' ', " ")), Some(name), end))
            } else {
                None
            }
        });
        match parsed {
            Some((label, name, end)) => {
                out.push_str(&label);
                if let Some(n) = name {
                    names.push(n.to_lowercase().replace(' ', " "));
                }
                rest = &tail[end + 1..];
            }
            None => {
                out.push('<');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    (out, names)
}

#[cfg(test)]
mod chat_tests {
    use super::{first_url, mention_query};

    #[test]
    fn mention_suggestions_follow_the_last_at() {
        assert_eq!(mention_query("oi @jo"), Some("jo"));
        assert_eq!(mention_query("@"), Some(""));
        assert_eq!(mention_query("email@site"), None);
        assert_eq!(mention_query("oi @jo tudo"), None);
    }

    #[test]
    fn first_link_drops_trailing_punctuation() {
        assert_eq!(first_url("olha https://golive.nemtudo.me/x, legal").as_deref(), Some("https://golive.nemtudo.me/x"));
        assert_eq!(first_url("nada aqui"), None);
    }
}
