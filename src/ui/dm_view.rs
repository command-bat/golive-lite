//! Interface da modificacao "Mensagens Diretas e Chamadas 1:1" (`mod_mensagens`).
//!
//! Copia do `DirectMessagesModal` do site (`components/DirectMessagesModal.tsx`), no formato
//! de cartao (`sm:max-w-xl`, `h-[min(52rem,90dvh)]`, `rounded-2xl`): a lista de conversas com a
//! busca, e a conversa aberta com o cabecalho (voltar, foto, nome, ligar, fechar), as bolhas
//! agrupadas por pessoa e por 5 minutos, os separadores de dia e a caixa de mensagem.
//! Clique com o botao direito numa mensagem: reagir, fixar, editar e apagar.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, CursorIcon, FontId, Rect, RichText, Rounding, Sense, Stroke};
use serde_json::Value;
use tokio::sync::mpsc;

use crate::app::GoLiveLiteApp;
use crate::net::dm::{
    spawn_call_action, spawn_delete_dm, spawn_dm_link_preview, spawn_dm_typing, spawn_edit_dm,
    spawn_load_dm_pins, spawn_load_dm_settings, spawn_load_messages, spawn_load_messages_page,
    spawn_load_threads, spawn_mark_dm_unread, spawn_pin_conversation, spawn_pin_dm,
    spawn_save_dm_settings, spawn_search_dms, spawn_send_dm_rich, spawn_start_call,
    spawn_sync_active_calls, spawn_toggle_dm_reaction, spawn_upload_dm_attachment, CallSession,
    DmAttachment, DmEvent, DmLinkPreview, DmMessage, DmSearchHit, DmThread,
};
use crate::ui::svg_icon;
use crate::ui::theme::{SemiBoldExt, BG_SURFACE, EMERALD, RED, TEXT_PRIMARY};

// Paleta da sala nova do site (`[data-room-redesign]`).
const Z950: Color32 = Color32::from_rgb(22, 27, 34);
const Z900: Color32 = Color32::from_rgb(28, 34, 43);
const Z800: Color32 = Color32::from_rgb(42, 49, 60);
const Z700: Color32 = Color32::from_rgb(58, 66, 78);
const Z500: Color32 = Color32::from_rgb(113, 113, 122);
const Z400: Color32 = Color32::from_rgb(161, 161, 170);
const Z300: Color32 = Color32::from_rgb(212, 212, 216);
const Z100: Color32 = Color32::from_rgb(244, 244, 245);
const Z50: Color32 = Color32::from_rgb(250, 250, 250);
const EMERALD_400: Color32 = Color32::from_rgb(52, 211, 153);
const EMERALD_500: Color32 = Color32::from_rgb(16, 185, 129);
const AMBER_300: Color32 = Color32::from_rgb(252, 211, 77);
const GROUP_GAP_MS: u64 = 5 * 60 * 1000;

pub struct DmCallState {
    pub open: bool,
    pub threads: Vec<DmThread>,
    pub threads_loaded: bool,
    pub active_user_id: Option<String>,
    pub active_peer_name: Option<String>,
    pub active_peer_username: String,
    pub active_peer_avatar: Option<String>,
    pub messages: Vec<DmMessage>,
    pub messages_loaded: bool,
    pub seen_ts: u64,
    pub has_more: bool,
    pub loading_older: bool,
    pub peer_typing_until: Option<Instant>,
    pub last_typing_sent: Option<Instant>,
    pub was_typing: bool,
    pub reply_to: Option<(String, String, String)>,
    pub pending_attachments: Vec<DmAttachment>,
    pub pending_images: Vec<String>,
    pub view_once_next: bool,
    pub uploading: bool,
    pub pins_open: bool,
    pub pins: Vec<DmMessage>,
    pub search_hits: Vec<DmSearchHit>,
    pub search_last_query: String,
    pub link_previews: HashMap<String, Option<DmLinkPreview>>,
    pub link_previews_requested: HashSet<String>,
    pub draft: String,
    pub search: String,
    pub editing_msg_id: Option<String>,
    /// `readReceipts` e `allowFrom` de `/dm/settings` (`None` ate chegar).
    pub read_receipts: Option<bool>,
    pub allow_from: Option<String>,
    pub show_settings: bool,
    pub active_call: Option<CallSession>,
    /// Chamada 1:1 atualmente conectada na sala DM (`(room_handle, peer_id, peer_name)`),
    /// preservada mesmo após `active_call` (popup de toque) ser limpo ao atender.
    pub ongoing_dm_call: Option<(String, String, String)>,
    /// Permite renderizar o layout de 2 colunas completo direto no `dm_view` quando `mod_grupos`
    /// não estiver ativo (ou ao expandir manualmente).
    pub fullscreen_open: bool,
    pub last_ring_chime: Option<Instant>,
    pub calls_synced: bool,
    pub decline_note: String,
    pub total_unread: u64,
    pub loading: bool,
    pub status_msg: Option<String>,
    pub error_msg: Option<String>,
    tx: mpsc::UnboundedSender<DmEvent>,
    rx: mpsc::UnboundedReceiver<DmEvent>,
}

impl DmCallState {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            open: false,
            threads: Vec::new(),
            threads_loaded: false,
            active_user_id: None,
            active_peer_name: None,
            active_peer_username: String::new(),
            active_peer_avatar: None,
            messages: Vec::new(),
            messages_loaded: false,
            seen_ts: 0,
            has_more: false,
            loading_older: false,
            peer_typing_until: None,
            last_typing_sent: None,
            was_typing: false,
            reply_to: None,
            pending_attachments: Vec::new(),
            pending_images: Vec::new(),
            view_once_next: false,
            uploading: false,
            pins_open: false,
            pins: Vec::new(),
            search_hits: Vec::new(),
            search_last_query: String::new(),
            link_previews: HashMap::new(),
            link_previews_requested: HashSet::new(),
            draft: String::new(),
            search: String::new(),
            editing_msg_id: None,
            read_receipts: None,
            allow_from: None,
            show_settings: false,
            active_call: None,
            ongoing_dm_call: None,
            fullscreen_open: false,
            last_ring_chime: None,
            calls_synced: false,
            decline_note: String::new(),
            total_unread: 0,
            loading: false,
            status_msg: None,
            error_msg: None,
            tx,
            rx,
        }
    }

    pub fn sync_on_login(&mut self, token: String, ctx: &egui::Context) {
        if !self.threads_loaded {
            spawn_load_threads(token.clone(), self.tx.clone(), ctx.clone());
        }
        if !self.calls_synced {
            self.calls_synced = true;
            spawn_sync_active_calls(token, self.tx.clone(), ctx.clone());
        }
    }

    pub fn open_inbox(&mut self, token: Option<String>, ctx: &egui::Context) {
        self.open = true;
        if let Some(tok) = token {
            self.loading = true;
            spawn_load_threads(tok.clone(), self.tx.clone(), ctx.clone());
            spawn_load_dm_settings(tok.clone(), self.tx.clone(), ctx.clone());
            if !self.calls_synced {
                self.calls_synced = true;
                spawn_sync_active_calls(tok, self.tx.clone(), ctx.clone());
            }
        }
    }

    pub fn open_dm_with(
        &mut self,
        user_id: &str,
        name: &str,
        token: Option<String>,
        ctx: &egui::Context,
    ) {
        self.open = true;
        self.select(user_id, name);
        if let Some(tok) = token {
            self.loading = true;
            spawn_load_threads(tok.clone(), self.tx.clone(), ctx.clone());
            spawn_load_dm_settings(tok.clone(), self.tx.clone(), ctx.clone());
            spawn_load_messages(user_id.to_string(), tok, self.tx.clone(), ctx.clone());
        }
    }

    /// Seleciona a conversa para chamada 1:1 no layout embutido sem forçar o modal compacto.
    pub fn select_for_call(
        &mut self,
        user_id: &str,
        name: &str,
        token: Option<String>,
        ctx: &egui::Context,
    ) {
        let changed = self.active_user_id.as_deref() != Some(user_id);
        self.select(user_id, name);
        if changed || !self.messages_loaded {
            if let Some(tok) = token {
                spawn_load_threads(tok.clone(), self.tx.clone(), ctx.clone());
                spawn_load_messages(user_id.to_string(), tok, self.tx.clone(), ctx.clone());
            }
        }
    }

    fn select(&mut self, user_id: &str, name: &str) {
        if self.active_user_id.as_deref() != Some(user_id) {
            self.messages.clear();
            self.messages_loaded = false;
            self.seen_ts = 0;
            self.has_more = false;
            self.loading_older = false;
            self.peer_typing_until = None;
            self.was_typing = false;
            self.reply_to = None;
            self.pending_attachments.clear();
            self.pending_images.clear();
            self.pins_open = false;
            self.pins.clear();
            self.draft.clear();
            self.editing_msg_id = None;
        }
        self.active_user_id = Some(user_id.to_string());
        self.active_peer_name = Some(name.to_string());
        if let Some(t) = self.threads.iter().find(|t| t.user_id == user_id) {
            self.active_peer_username = t.username.clone();
            self.active_peer_avatar = t.avatar_url.clone();
        }
    }

    pub fn start_call_to(
        &mut self,
        user_id: &str,
        name: &str,
        token: Option<String>,
        ctx: &egui::Context,
    ) {
        let Some(tok) = token else {
            self.error_msg = Some("Entre na sua conta para iniciar chamadas.".to_string());
            return;
        };
        spawn_start_call(
            user_id.to_string(),
            name.to_string(),
            tok,
            self.tx.clone(),
            ctx.clone(),
        );
    }

    pub fn handle_ws_event(
        &mut self,
        ev: Value,
        token: Option<String>,
        ctx: &egui::Context,
    ) -> Option<(String, Option<String>, Option<String>)> {
        let kind = ev.get("type").and_then(Value::as_str).unwrap_or_default();
        match kind {
            "dm-typing" => {
                let from = ev.get("from").and_then(Value::as_str).unwrap_or_default();
                let typing = ev.get("typing").and_then(Value::as_bool).unwrap_or(false);
                if self.active_user_id.as_deref() == Some(from) {
                    self.peer_typing_until = if typing {
                        Some(Instant::now() + Duration::from_secs(5))
                    } else {
                        None
                    };
                    ctx.request_repaint();
                }
                None
            }
            "dm-seen" => {
                let by = ev.get("by").and_then(Value::as_str).unwrap_or_default();
                let ts = ev.get("ts").and_then(Value::as_u64).unwrap_or(0);
                if self.active_user_id.as_deref() == Some(by) && ts > self.seen_ts {
                    self.seen_ts = ts;
                    ctx.request_repaint();
                }
                None
            }
            // "dm-pinned" e compartilhado pela API: `otherId` = fixar conversa; `messageId` = fixar mensagem.
            "dm-pinned" => {
                if let Some(mid) = ev.get("messageId").and_then(Value::as_str) {
                    let pinned = ev.get("pinned").and_then(Value::as_bool).unwrap_or(false);
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == mid) {
                        m.pinned_at = if pinned { Some(now_ms()) } else { None };
                    }
                    if let (Some(tok), Some(uid)) = (token, self.active_user_id.clone()) {
                        if self.pins_open {
                            spawn_load_dm_pins(uid, tok, self.tx.clone(), ctx.clone());
                        }
                    }
                } else if let Some(oid) = ev.get("otherId").and_then(Value::as_str) {
                    let pinned = ev.get("pinned").and_then(Value::as_bool).unwrap_or(false);
                    if let Some(t) = self.threads.iter_mut().find(|t| t.user_id == oid) {
                        t.pinned = pinned;
                    }
                }
                ctx.request_repaint();
                None
            }
            // Nomes dos eventos da API (dmRoutes.ts): "dm" e a mensagem nova.
            "dm" | "dm-edited" | "dm-deleted" | "dm-reactions" | "dm-unread" | "dm-read" => {
                if kind == "dm" {
                    let from = ev
                        .get("message")
                        .and_then(|m| m.get("from"))
                        .or_else(|| ev.get("from"))
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if self.active_user_id.as_deref() == Some(from) {
                        self.peer_typing_until = None;
                    }
                }
                if let Some(tok) = token {
                    if self.open {
                        spawn_load_threads(tok.clone(), self.tx.clone(), ctx.clone());
                        if let Some(ref uid) = self.active_user_id {
                            spawn_load_messages(uid.clone(), tok, self.tx.clone(), ctx.clone());
                        }
                    } else if kind == "dm" {
                        self.total_unread = self.total_unread.saturating_add(1);
                    }
                }
                None
            }
            "call-incoming" => {
                let c = ev.get("call").unwrap_or(&ev);
                let call_id = c
                    .get("id")
                    .or_else(|| c.get("callId"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if !call_id.is_empty() {
                    // `WireCall`: { id, roomHandle, from: {id, displayName}, to }.
                    let room_name = c
                        .get("roomHandle")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let from = c.get("from");
                    let peer_id = from
                        .and_then(|f| f.get("id"))
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let peer_name = from
                        .and_then(|f| f.get("displayName"))
                        .and_then(Value::as_str)
                        .unwrap_or("Alguém")
                        .to_string();
                    self.active_call = Some(CallSession {
                        call_id,
                        room_name,
                        peer_id,
                        peer_avatar: from
                            .and_then(|f| f.get("avatarUrl"))
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        peer_name,
                        incoming: true,
                        status: "ringing".to_string(),
                        note: None,
                    });
                    ctx.request_repaint();
                }
                None
            }
            "call-accepted" => {
                let room = ev
                    .get("roomHandle")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.active_call.as_ref().map(|a| a.room_name.clone()));
                let pid = ev
                    .get("peerId")
                    .or_else(|| ev.get("toUserId"))
                    .or_else(|| ev.get("userId"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.active_call.as_ref().map(|a| a.peer_id.clone()))
                    .or_else(|| self.active_user_id.clone());
                let pname = ev
                    .get("peerName")
                    .or_else(|| ev.get("displayName"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.active_call.as_ref().map(|a| a.peer_name.clone()))
                    .or_else(|| self.active_peer_name.clone());
                self.active_call = None;
                room.filter(|r| !r.is_empty()).map(|rn| {
                    self.ongoing_dm_call = Some((
                        rn.clone(),
                        pid.clone().unwrap_or_default(),
                        pname.clone().unwrap_or_default(),
                    ));
                    (rn, pid, pname)
                })
            }
            // Um so evento para o fim, com `reason`: declined | cancelled | timeout | busy | failed.
            "call-ended" => {
                let note = ev.get("note").and_then(Value::as_str).map(str::to_string);
                let reason = ev.get("reason").and_then(Value::as_str).unwrap_or_default();
                self.status_msg = Some(match (reason, note) {
                    ("declined", Some(n)) if !n.is_empty() => format!("Chamada recusada: {n}"),
                    ("declined", _) => "Chamada recusada.".to_string(),
                    ("cancelled", _) => "Chamada cancelada.".to_string(),
                    ("timeout", _) => "Ninguém atendeu.".to_string(),
                    ("busy", _) => "Ocupado em outra chamada.".to_string(),
                    _ => "A chamada não foi completada.".to_string(),
                });
                let ended_room = ev.get("roomHandle").and_then(Value::as_str);
                if self
                    .ongoing_dm_call
                    .as_ref()
                    .is_some_and(|(r, _, _)| ended_room.is_some_and(|er| er == r))
                {
                    self.ongoing_dm_call = None;
                }
                self.active_call = None;
                None
            }
            _ => None,
        }
    }

    pub fn drain_events(
        &mut self,
        token: Option<String>,
        ctx: &egui::Context,
    ) -> Option<(String, Option<String>, Option<String>)> {
        let mut join_room = None;
        while let Ok(ev) = self.rx.try_recv() {
            self.loading = false;
            match ev {
                DmEvent::ThreadsLoaded(Ok(list)) => {
                    self.total_unread = list.iter().map(|t| t.unread_count).sum();
                    self.threads = list;
                    self.threads_loaded = true;
                    if let Some(uid) = self.active_user_id.clone() {
                        if let Some(t) = self.threads.iter().find(|t| t.user_id == uid) {
                            self.active_peer_username = t.username.clone();
                            self.active_peer_avatar = t.avatar_url.clone();
                        }
                    }
                }
                DmEvent::ThreadsLoaded(Err(e)) => {
                    self.threads_loaded = true;
                    self.error_msg = Some(e);
                }
                DmEvent::MessagesLoaded { user_id, before, res } => {
                    if self.active_user_id.as_deref() == Some(user_id.as_str()) {
                        self.loading_older = false;
                        match res {
                            Ok(page) => {
                                if before.is_some() {
                                    let mut combined = page.messages;
                                    for existing in self.messages.drain(..) {
                                        if !combined.iter().any(|m| m.id == existing.id) {
                                            combined.push(existing);
                                        }
                                    }
                                    self.messages = combined;
                                } else {
                                    self.messages = page.messages;
                                    self.seen_ts = page.seen_ts.max(self.seen_ts);
                                }
                                self.has_more = page.has_more;
                                self.messages_loaded = true;
                                if let Some(p) = page.peer {
                                    if !p.display_name.is_empty() {
                                        self.active_peer_name = Some(p.display_name);
                                    }
                                    self.active_peer_username = p.username;
                                    self.active_peer_avatar = p.avatar_url;
                                }
                                if let Some(t) = self.threads.iter_mut().find(|t| t.user_id == user_id) {
                                    t.unread_count = 0;
                                }
                                self.total_unread = self.threads.iter().map(|t| t.unread_count).sum();
                            }
                            Err(e) => {
                                self.messages_loaded = true;
                                self.error_msg = Some(e);
                            }
                        }
                    }
                }
                DmEvent::AttachmentUploaded { user_id, res } => {
                    self.uploading = false;
                    if self.active_user_id.as_deref() == Some(user_id.as_str()) {
                        match res {
                            Ok(att) => {
                                if self.pending_attachments.len() < 5 {
                                    self.pending_attachments.push(att);
                                }
                            }
                            Err(e) => self.error_msg = Some(e),
                        }
                    }
                }
                DmEvent::PinsLoaded { user_id, res } => {
                    if self.active_user_id.as_deref() == Some(user_id.as_str()) {
                        match res {
                            Ok(list) => self.pins = list,
                            Err(e) => self.error_msg = Some(e),
                        }
                    }
                }
                DmEvent::SearchLoaded { query, res } => {
                    if query == self.search_last_query {
                        if let Ok(hits) = res {
                            self.search_hits = hits;
                        }
                    }
                }
                DmEvent::LinkPreviewLoaded { url, preview } => {
                    self.link_previews.insert(url, preview);
                }
                DmEvent::ActiveCallSynced(sess) => {
                    if self.active_call.is_none() {
                        if let Some(s) = sess {
                            self.active_call = Some(s);
                        }
                    }
                }
                DmEvent::MessageSent { user_id, res } => match res {
                    Ok(msg) => {
                        if self.active_user_id.as_deref() == Some(user_id.as_str())
                            && !self.messages.iter().any(|m| m.id == msg.id)
                        {
                            self.messages.push(msg);
                        }
                        if let Some(tok) = token.clone() {
                            spawn_load_threads(tok, self.tx.clone(), ctx.clone());
                        }
                    }
                    Err(e) => self.error_msg = Some(e),
                },
                DmEvent::Mutated(Ok(msg)) => {
                    if !msg.is_empty() {
                        self.status_msg = Some(msg);
                    }
                    self.error_msg = None;
                    if let (Some(uid), Some(tok)) = (self.active_user_id.clone(), token.clone()) {
                        spawn_load_messages(uid, tok, self.tx.clone(), ctx.clone());
                    }
                }
                DmEvent::Mutated(Err(e)) => self.error_msg = Some(e),
                DmEvent::CallCreated(Ok(sess)) => {
                    self.active_call = Some(sess);
                    self.error_msg = None;
                }
                DmEvent::CallCreated(Err(e)) => self.error_msg = Some(e),
                DmEvent::CallUpdated(Ok((action, room))) => {
                    if action == "accept" {
                        let r = room.or_else(|| self.active_call.as_ref().map(|a| a.room_name.clone()));
                        let pid = self
                            .active_call
                            .as_ref()
                            .map(|a| a.peer_id.clone())
                            .or_else(|| self.active_user_id.clone());
                        let pname = self
                            .active_call
                            .as_ref()
                            .map(|a| a.peer_name.clone())
                            .or_else(|| self.active_peer_name.clone());
                        self.active_call = None;
                        if let Some(rn) = r.filter(|x| !x.is_empty()) {
                            self.ongoing_dm_call = Some((
                                rn.clone(),
                                pid.clone().unwrap_or_default(),
                                pname.clone().unwrap_or_default(),
                            ));
                            join_room = Some((rn, pid, pname));
                        }
                    } else {
                        self.active_call = None;
                    }
                }
                DmEvent::CallUpdated(Err(e)) => self.error_msg = Some(e),
                DmEvent::SettingsLoaded(Ok((receipts, allow))) => {
                    self.read_receipts = Some(receipts);
                    self.allow_from = Some(allow);
                }
                DmEvent::SettingsLoaded(Err(_)) => {}
            }
        }
        join_room
    }
}

// --- Datas (o `timeLabel` / `dayLabel` / `listTimeLabel` do site, em pt-BR) ---------------------

#[repr(C)]
#[derive(Clone, Copy)]
struct SysTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    ms: u16,
}

#[cfg(target_os = "windows")]
extern "system" {
    fn GetLocalTime(t: *mut SysTime);
    fn GetSystemTime(t: *mut SysTime);
}

/// Fuso do computador, em ms (hora local menos UTC).
fn local_offset_ms() -> i64 {
    #[cfg(target_os = "windows")]
    unsafe {
        let mut l = std::mem::zeroed::<SysTime>();
        let mut u = std::mem::zeroed::<SysTime>();
        GetLocalTime(&mut l);
        GetSystemTime(&mut u);
        let mut diff = (l.hour as i64 * 60 + l.minute as i64) - (u.hour as i64 * 60 + u.minute as i64);
        if l.day != u.day {
            // Virou o dia num dos dois: o mais "adiantado" e o que tem o dia maior (ou o dia 1).
            let local_ahead = (l.day > u.day && !(u.day > 27 && l.day == 1)) || (l.day == 1 && u.day > 27);
            diff += if local_ahead { 1440 } else { -1440 };
        }
        diff * 60_000
    }
    #[cfg(not(target_os = "windows"))]
    {
        0
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

const DAY_MS: i64 = 86_400_000;

fn local_day(ts: u64, off: i64) -> i64 {
    (ts as i64 + off).div_euclid(DAY_MS)
}

/// (ano, mes 1-12, dia) de um numero de dias desde 1970-01-01.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn time_label(ts: u64, off: i64) -> String {
    let ms = (ts as i64 + off).rem_euclid(DAY_MS);
    let mins = ms / 60_000;
    format!("{:02}:{:02}", mins / 60, mins % 60)
}

fn day_label(ts: u64, now: u64, off: i64) -> String {
    let d = local_day(ts, off);
    let today = local_day(now, off);
    if d == today {
        return "Hoje".to_string();
    }
    if d == today - 1 {
        return "Ontem".to_string();
    }
    const WEEK: [&str; 7] = ["Quinta-feira", "Sexta-feira", "Sábado", "Domingo", "Segunda-feira", "Terça-feira", "Quarta-feira"];
    const MONTHS: [&str; 12] = [
        "janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro",
    ];
    let (_, m, day) = civil_from_days(d);
    format!("{}, {} de {}", WEEK[d.rem_euclid(7) as usize], day, MONTHS[(m - 1) as usize])
}

fn list_time_label(ts: u64, now: u64, off: i64) -> String {
    let d = local_day(ts, off);
    let today = local_day(now, off);
    if d == today {
        return time_label(ts, off);
    }
    if d == today - 1 {
        return "Ontem".to_string();
    }
    let (_, m, day) = civil_from_days(d);
    format!("{:02}/{:02}", day, m)
}

// --- Pecas de desenho --------------------------------------------------------------------------

fn semibold(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name(crate::ui::theme::SEMIBOLD.into()))
}

fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

/// `headerButton`: `rounded-full p-1.5 text-zinc-500 hover:bg-zinc-900 hover:text-zinc-100`, icone 20.
fn header_button(ui: &mut egui::Ui, rect: Rect, key: &'static str, paths: &[&str], tip: &str) -> bool {
    let resp = ui.interact(rect, ui.id().with(("dm_hdr", key, rect.min.x as i32)), Sense::click());
    let hov = resp.hovered();
    if hov {
        ui.painter().circle_filled(rect.center(), rect.width() / 2.0, Z900);
    }
    svg_icon::paint(ui.painter(), key, paths, rect.center(), 20.0, if hov { Z100 } else { Z500 });
    resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

fn header_custom_button(
    ui: &mut egui::Ui,
    rect: Rect,
    id_salt: &'static str,
    tip: &str,
    paint: impl FnOnce(&egui::Painter, egui::Pos2, Color32),
) -> bool {
    let resp = ui.interact(rect, ui.id().with(("dm_hdr_c", id_salt, rect.min.x as i32)), Sense::click());
    let hov = resp.hovered();
    if hov {
        ui.painter().circle_filled(rect.center(), rect.width() / 2.0, Z900);
    }
    paint(ui.painter(), rect.center(), if hov { Z100 } else { Z500 });
    resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// `UserAvatar`: foto redonda, ou a inicial num circulo quando a foto ainda nao chegou.
fn paint_avatar(p: &egui::Painter, rect: Rect, tex: Option<egui::TextureId>, name: &str) {
    if let Some(t) = tex {
        crate::ui::icons::paint_circular_avatar(p, rect, t, Stroke::NONE);
    } else {
        p.circle_filled(rect.center(), rect.width() / 2.0, Z800);
        let initial = name.chars().next().unwrap_or('?').to_uppercase().to_string();
        p.text(rect.center(), Align2::CENTER_CENTER, initial, semibold(rect.width() * 0.4), Z300);
    }
}

/// Texto numa largura so, cortado com "…" (o `truncate` do Tailwind).
fn truncated(ui: &egui::Ui, text: &str, font: FontId, color: Color32, max_w: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(1.0));
    ui.fonts(|f| f.layout_job(job))
}

#[derive(Default)]
struct Intent {
    close: bool,
    back: bool,
    select: Option<(String, String)>,
    send: Option<(String, String, Option<String>, Vec<String>, Vec<DmAttachment>)>,
    edit: Option<(String, String, String)>,
    call: Option<(String, String)>,
    react: Option<(String, String, String, bool)>,
    pin: Option<(String, String, bool)>,
    pin_convo: Option<(String, bool)>,
    mark_unread: Option<String>,
    load_older: Option<(String, u64)>,
    toggle_pins: bool,
    pick_file: Option<String>,
    delete: Option<(String, String)>,
    save_settings: Option<(bool, String)>,
    profile: Option<String>,
    start_edit: Option<(String, String)>,
    start_reply: Option<(String, String, String)>,
    cancel_reply: bool,
    cancel_edit: bool,
    toggle_settings: bool,
    open_view_once: Option<(String, String, bool)>,
    open_lightbox: Option<String>,
    expand_fullscreen: bool,
    collapse_compact: bool,
    join_call_room: Option<(String, String, String)>,
    leave_call: bool,
    toggle_mic: bool,
    toggle_deafen: bool,
    toggle_screen: bool,
    toggle_cam: bool,
    focus_call_stage: bool,
    call_action: Option<(String, &'static str)>,
}

fn guess_mime_simple(path: &std::path::Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain",
        _ => "application/octet-stream",
    }
}

fn first_http_url(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|tok| {
        let trimmed = tok.trim_matches(|c: char| "()[]<>,\"'".contains(c));
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            Some(trimmed.to_string())
        } else {
            None
        }
    })
}

const QUICK_REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🙏"];

fn find_ongoing_call_room(st: &DmCallState, peer_id: &str) -> Option<String> {
    if let Some(last_call_msg) = st
        .messages
        .iter()
        .rev()
        .find(|m| m.kind.as_deref() == Some("call"))
    {
        return last_call_msg.call.as_ref().and_then(|c| {
            if c.state == "ongoing" && !c.room_handle.is_empty() {
                Some(c.room_handle.clone())
            } else {
                None
            }
        });
    }
    st.threads
        .iter()
        .find(|t| t.user_id == peer_id)
        .and_then(|t| t.active_call_room.clone())
}

#[allow(clippy::too_many_arguments)]
fn render_dm_call_banner(
    ui: &mut egui::Ui,
    container_rect: Rect,
    top_y: f32,
    avatar: Option<egui::TextureId>,
    peer_id: &str,
    peer_name: &str,
    matching_call: Option<&CallSession>,
    ongoing_room: Option<&str>,
    it: &mut Intent,
) -> f32 {
    if matching_call.is_none() && ongoing_room.is_none() {
        return top_y;
    }
    let banner_h = 54.0;
    let brect = Rect::from_min_size(
        pos2(container_rect.left() + 12.0, top_y + 8.0),
        vec2((container_rect.width() - 24.0).max(120.0), banner_h),
    );
    ui.painter().rect(
        brect,
        Rounding::same(12.0),
        Color32::from_rgb(10, 38, 28),
        Stroke::new(1.0_f32, EMERALD_500),
    );
    let bav = Rect::from_min_size(
        pos2(brect.left() + 10.0, brect.center().y - 16.0),
        vec2(32.0, 32.0),
    );
    paint_avatar(ui.painter(), bav, avatar, peer_name);
    ui.painter().text(
        pos2(bav.right() + 10.0, brect.center().y - 8.0),
        Align2::LEFT_CENTER,
        peer_name,
        semibold(13.0),
        Z50,
    );
    let status_lbl = if let Some(call) = matching_call {
        if call.incoming && call.status == "ringing" {
            "Chamada recebida tocando..."
        } else {
            "Chamada em andamento"
        }
    } else {
        "Chamada em andamento"
    };
    ui.painter().text(
        pos2(bav.right() + 10.0, brect.center().y + 8.0),
        Align2::LEFT_CENTER,
        status_lbl,
        regular(11.5),
        EMERALD_400,
    );
    let mut bui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(brect.shrink2(vec2(10.0, 8.0)))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    bui.spacing_mut().item_spacing.x = 6.0;
    if let Some(call) = matching_call.filter(|c| c.incoming && c.status == "ringing") {
        if bui
            .add(
                egui::Button::new(RichText::new("Recusar").size(12.0).color(Color32::WHITE))
                    .fill(Color32::from_rgb(185, 28, 28))
                    .rounding(Rounding::same(8.0)),
            )
            .clicked()
        {
            it.call_action = Some((call.call_id.clone(), "decline"));
        }
        if bui
            .add(
                egui::Button::new(RichText::new("Atender").size(12.0).semibold().color(Color32::WHITE))
                    .fill(EMERALD_500)
                    .rounding(Rounding::same(8.0)),
            )
            .clicked()
        {
            it.call_action = Some((call.call_id.clone(), "accept"));
        }
    } else if let Some(room) = matching_call
        .map(|c| c.room_name.as_str())
        .filter(|r| !r.is_empty())
        .or(ongoing_room)
    {
        if bui
            .add(
                egui::Button::new(RichText::new("Entrar").size(12.5).semibold().color(Color32::WHITE))
                    .fill(EMERALD_500)
                    .rounding(Rounding::same(8.0)),
            )
            .clicked()
        {
            it.join_call_room = Some((room.to_string(), peer_id.to_string(), peer_name.to_string()));
        }
    }
    brect.bottom() + 4.0
}

pub fn render_dm_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_MENSAGENS) {
        return;
    }
    let token = app.config.account_token.clone();
    let join_call_info: Option<(String, Option<String>, Option<String>)> = app
        .dm_mod
        .as_mut()
        .and_then(|st| st.drain_events(token.clone(), ctx));
    if let Some((room, pid, pname)) = join_call_info {
        app.join_dm_call_in_groups(&room, pid.as_deref(), pname.as_deref(), ctx);
    }
    #[cfg(feature = "mod_grupos")]
    if app.has_modification(crate::config::MOD_GRUPOS)
        && app
            .groups_mod
            .as_ref()
            .is_some_and(|g| g.overlay_open && g.show_dms)
    {
        return;
    }
    if !app.dm_mod.as_ref().is_some_and(|s| s.open) {
        return;
    }
    if app.dm_mod.as_ref().is_some_and(|s| s.fullscreen_open) {
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("golive_dm_fullscreen_page"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (full, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(full, Rounding::ZERO, Color32::from_rgb(13, 17, 23));
                render_dm_two_column_shell(app, ui, ctx, full.shrink(12.0));
            });
        return;
    }

    let self_uid = app.self_user_id.clone().unwrap_or_default();
    let logged_in = token.is_some() && app.logged_account.is_some();
    #[cfg(feature = "mod_chat_avancado")]
    let has_chat_adv = app.has_modification(crate::config::MOD_CHAT_AVANCADO);
    #[cfg(not(feature = "mod_chat_avancado"))]
    let has_chat_adv = false;
    let self_wm = app.effective_name().to_string();
    let current_room = app.current_room.clone();

    let (avatars, msg_images) = preload_dm_assets(app, &token, ctx);

    let Some(st) = app.dm_mod.as_mut() else { return };
    if let Some(until) = st.peer_typing_until {
        if Instant::now() >= until {
            st.peer_typing_until = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }
    let mut it = Intent::default();
    let screen = ctx.screen_rect();
    let off = local_offset_ms();
    let now = now_ms();

    // `fixed inset-0 bg-black/50`: clique fora fecha.
    let backdrop = egui::Area::new(egui::Id::new("golive_dm_backdrop"))
        .order(egui::Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(128));
            resp.clicked()
        })
        .inner;
    if backdrop {
        it.close = true;
    }

    let w = (screen.width() - 32.0).min(576.0).max(320.0);
    let h = (screen.height() * 0.9).min(832.0).max(360.0);
    let card = Rect::from_center_size(screen.center(), vec2(w, h));
    let mut settings_anchor: Option<Rect> = None;

    egui::Area::new(egui::Id::new("golive_dm_card"))
        .order(egui::Order::Foreground)
        .fixed_pos(card.min)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(card.size(), Sense::hover());
            ui.painter().rect(rect, Rounding::same(16.0), Z950, Stroke::new(1.0_f32, Color32::from_white_alpha(26)));
            ui.painter().add(egui::Shape::rect_filled(rect, Rounding::same(16.0), Color32::TRANSPARENT));
            let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
            ui.set_clip_rect(rect.shrink(1.0));

            // --- Cabecalho: `flex items-center gap-1.5 border-b px-3 py-2.5` ---
            let hdr = Rect::from_min_size(rect.min, vec2(rect.width(), 54.0));
            ui.painter().hline(hdr.x_range(), hdr.bottom() - 0.5, Stroke::new(1.0_f32, Z800));
            let btn = 32.0;
            let cy = hdr.center().y;
            let mut right = hdr.right() - 12.0;
            let place = |right: &mut f32| {
                let r = Rect::from_center_size(pos2(*right - btn / 2.0, cy), vec2(btn, btn));
                *right -= btn + 6.0;
                r
            };
            let close_r = place(&mut right);
            if header_button(&mut ui, close_r, "md_close", svg_icon::MD_CLOSE, "Fechar") {
                it.close = true;
            }
            let exp_r = place(&mut right);
            if header_custom_button(&mut ui, exp_r, "dm_expand", "Abrir em tela cheia (2 colunas)", |p, ctr, col| {
                crate::ui::icons::paint_fullscreen(p, ctr, 16.0, col, false);
            }) {
                it.expand_fullscreen = true;
            }
            let in_thread = st.active_user_id.is_some();
            let peer_name = st.active_peer_name.clone().unwrap_or_default();
            if in_thread {
                // Ligar: `rounded-full p-1.5 text-emerald-400 hover:bg-emerald-950/40`.
                let call_r = place(&mut right);
                let resp = ui.interact(call_r, ui.id().with("dm_call"), Sense::click());
                if resp.hovered() {
                    ui.painter().circle_filled(call_r.center(), btn / 2.0, Color32::from_rgba_unmultiplied(2, 44, 34, 102));
                }
                svg_icon::paint(ui.painter(), "md_call", svg_icon::MD_CALL, call_r.center(), 20.0, EMERALD_400);
                if resp
                    .on_hover_text(format!("Ligar para {peer_name}"))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    if let Some(uid) = st.active_user_id.clone() {
                        it.call = Some((uid, peer_name.clone()));
                    }
                }
                let pins_r = place(&mut right);
                if header_button(&mut ui, pins_r, "md_push_pin", svg_icon::MD_PUSH_PIN, "Mensagens fixadas") {
                    it.toggle_pins = true;
                }
            } else if logged_in {
                let set_r = place(&mut right);
                settings_anchor = Some(set_r);
                if header_button(&mut ui, set_r, "md_settings", svg_icon::MD_SETTINGS, "Configurações das mensagens") {
                    it.toggle_settings = true;
                }
            }
            let mut left = hdr.left() + 12.0;
            if in_thread {
                let back_r = Rect::from_center_size(pos2(left + btn / 2.0, cy), vec2(btn, btn));
                if header_button(&mut ui, back_r, "md_arrow_back", svg_icon::MD_ARROW_BACK, "Voltar para as conversas") {
                    it.back = true;
                }
                left += btn + 6.0;
                // Foto 34 + nome (`text-sm font-semibold`) + `@usuario` ou `digitando...`.
                let av = Rect::from_min_size(pos2(left, cy - 17.0), vec2(34.0, 34.0));
                let uid = st.active_user_id.clone().unwrap_or_default();
                paint_avatar(ui.painter(), av, avatars.get(&uid).copied(), &peer_name);
                let name_w = (right - (av.right() + 10.0)).max(40.0);
                let g = truncated(&ui, &peer_name, semibold(14.0), Z50, name_w);
                let typing_now = st.peer_typing_until.is_some_and(|u| u > Instant::now());
                let (sub, sub_col) = if typing_now {
                    ("digitando...".to_string(), EMERALD_400)
                } else if st.active_peer_username.is_empty() {
                    (String::new(), Z400)
                } else {
                    (format!("@{}", st.active_peer_username), Z400)
                };
                let g2 = truncated(&ui, &sub, regular(11.0), sub_col, name_w);
                let tx = av.right() + 10.0;
                let total_h = g.size().y + g2.size().y;
                let top = cy - total_h / 2.0;
                let name_rect = Rect::from_min_size(pos2(tx, top), g.size());
                ui.painter().galley(name_rect.min, g, Z50);
                ui.painter().galley(pos2(tx, top + name_rect.height()), g2, sub_col);
                let who = av.union(name_rect);
                let resp = ui.interact(who, ui.id().with("dm_who"), Sense::click());
                if resp.on_hover_text("Ver perfil").on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    it.profile = Some(uid);
                }
            } else {
                // `px-1 text-base font-semibold tracking-tight`
                ui.painter().text(pos2(left + 4.0, cy), Align2::LEFT_CENTER, "Mensagens", semibold(16.0), Z50);
            }

            let mut body_top = hdr.bottom();
            if in_thread {
                let uid = st.active_user_id.clone().unwrap_or_default();
                let matching_call = st
                    .active_call
                    .as_ref()
                    .filter(|c| c.peer_id == uid)
                    .cloned();
                let ongoing_msg_room = find_ongoing_call_room(st, &uid);
                let in_this_call = st
                    .ongoing_dm_call
                    .as_ref()
                    .is_some_and(|(rn, pid, _)| {
                        current_room.as_deref() == Some(rn.as_str())
                            && (pid == &uid || pid.is_empty())
                    })
                    || matching_call
                        .as_ref()
                        .is_some_and(|c| current_room.as_deref() == Some(c.room_name.as_str()));
                if !in_this_call {
                    body_top = render_dm_call_banner(
                        &mut ui,
                        rect,
                        body_top,
                        avatars.get(&uid).copied(),
                        &uid,
                        &peer_name,
                        matching_call.as_ref(),
                        ongoing_msg_room.as_deref(),
                        &mut it,
                    );
                }
            }
            let body = Rect::from_min_max(pos2(rect.left(), body_top), rect.max);
            let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
            if !logged_in {
                body_ui.add_space(48.0);
                body_ui.vertical_centered(|ui| {
                    ui.label(RichText::new("Entre na sua conta para usar as mensagens.").size(14.0).color(Z400));
                });
            } else if in_thread {
                render_thread(&mut body_ui, st, &avatars, &msg_images, &self_uid, off, now, has_chat_adv, &mut it);
            } else {
                render_list(&mut body_ui, st, &avatars, &self_uid, off, now, &mut it);
            }
        });

    render_dm_settings_popup(st, settings_anchor, &mut it, ctx);
    if !st.show_settings && ctx.input(|i| i.key_pressed(egui::Key::Escape)) && st.editing_msg_id.is_none() {
        if st.active_user_id.is_some() {
            it.back = true;
        } else {
            it.close = true;
        }
    }
    apply_dm_intent_state(st, &mut it, &token, has_chat_adv, ctx);
    apply_dm_intent_app(app, it, &self_wm, ctx);
}

/// Tela de `/groups/messages/`: duas colunas (lista à esquerda + conversa/chamada 1:1 à direita)
/// integrada ao shell de Grupos & Páginas.
pub fn render_dm_two_column_shell(
    app: &mut GoLiveLiteApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    rect: Rect,
) {
    let token = app.config.account_token.clone();
    let join_call_info: Option<(String, Option<String>, Option<String>)> = {
        let dm = app.dm_mod.get_or_insert_with(|| Box::new(DmCallState::new()));
        if !dm.threads_loaded {
            if let Some(tok) = token.clone() {
                dm.sync_on_login(tok.clone(), ctx);
                crate::net::dm::spawn_load_dm_settings(tok, dm.tx.clone(), ctx.clone());
            }
        }
        dm.drain_events(token.clone(), ctx)
    };
    if let Some((room, pid, pname)) = join_call_info {
        app.join_dm_call_in_groups(&room, pid.as_deref(), pname.as_deref(), ctx);
    }

    let self_uid = app.self_user_id.clone().unwrap_or_default();
    let self_name = app.effective_name().to_string();
    let self_av_url = app.effective_self_avatar_url().map(str::to_string);
    let self_avatar = app.resolve_and_load_avatar(self_av_url.as_deref());
    let logged_in = token.is_some() && app.logged_account.is_some();
    #[cfg(feature = "mod_chat_avancado")]
    let has_chat_adv = app.has_modification(crate::config::MOD_CHAT_AVANCADO);
    #[cfg(not(feature = "mod_chat_avancado"))]
    let has_chat_adv = false;
    let self_wm = self_name.clone();
    let current_room = app.current_room.clone();
    let mic_on = app.mic.state.enabled.load(std::sync::atomic::Ordering::Relaxed);
    let deafened = app.mixer.deafened.load(std::sync::atomic::Ordering::Relaxed);
    let sharing = !app.active_screen_slots.is_empty();
    let cam_on = app.camera_active;

    let active_peer_id_snap = app.dm_mod.as_ref().and_then(|d| d.active_user_id.clone());
    let peer_room_state: Option<(bool, bool, bool)> = if current_room.is_some() {
        let matched = active_peer_id_snap
            .as_deref()
            .and_then(|uid| {
                app.peers
                    .iter()
                    .find(|p| p.user_id.as_deref() == Some(uid) || p.id == uid)
            })
            .or_else(|| app.peers.first());
        matched.map(|p| (p.mic, p.mics_muted, p.app.unwrap_or(false)))
    } else {
        None
    };

    let stage_videos: Vec<(String, egui::TextureId, egui::Vec2)> = if current_room.is_some() {
        app.collect_media_tiles()
            .into_iter()
            .filter_map(|t| {
                app.texture_pool
                    .get(&t.texture_key)
                    .map(|tex| (t.title, tex.id(), tex.size_vec2()))
            })
            .collect()
    } else {
        Vec::new()
    };

    let (avatars, msg_images) = preload_dm_assets(app, &token, ctx);

    let Some(st) = app.dm_mod.as_mut() else { return };
    if let Some(until) = st.peer_typing_until {
        if Instant::now() >= until {
            st.peer_typing_until = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    let mut it = Intent::default();
    let off = local_offset_ms();
    let now = now_ms();
    let mut settings_anchor: Option<Rect> = None;

    let left_w = (rect.width() * 0.29).clamp(246.0, 290.0);
    let left_rect = Rect::from_min_size(rect.min, vec2(left_w, rect.height()));
    let right_rect = Rect::from_min_max(pos2(left_rect.right() + 12.0, rect.top()), rect.max);

    // --- Coluna esquerda: lista de mensagens (`/groups/messages/`) ---
    ui.painter().rect(
        left_rect,
        Rounding::same(14.0),
        Z950,
        Stroke::new(1.0_f32, Z800),
    );
    {
        let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(left_rect));
        lui.set_clip_rect(left_rect.shrink(1.0));

        let lhdr = Rect::from_min_size(left_rect.min, vec2(left_rect.width(), 50.0));
        lui.painter().hline(lhdr.x_range(), lhdr.bottom() - 0.5, Stroke::new(1.0_f32, Z800));
        lui.painter().text(
            pos2(lhdr.left() + 14.0, lhdr.center().y),
            Align2::LEFT_CENTER,
            "Mensagens",
            semibold(15.5),
            Z50,
        );
        if st.total_unread > 0 {
            let lbl = if st.total_unread > 99 { "99+".to_string() } else { st.total_unread.to_string() };
            let g = lui.painter().layout_no_wrap(lbl, semibold(10.5), Color32::WHITE);
            let bw = (g.size().x + 12.0).max(20.0);
            let br = Rect::from_center_size(pos2(lhdr.left() + 112.0, lhdr.center().y), vec2(bw, 18.0));
            lui.painter().rect_filled(br, Rounding::same(9.0), EMERALD_500);
            lui.painter().galley(br.center() - g.size() / 2.0, g, Color32::WHITE);
        }
        let mut lx = lhdr.right() - 24.0;
        if st.fullscreen_open {
            let fs_close_r = Rect::from_center_size(pos2(lx, lhdr.center().y), vec2(30.0, 30.0));
            if header_button(&mut lui, fs_close_r, "md_close", svg_icon::MD_CLOSE, "Fechar mensagens") {
                it.close = true;
            }
            lx -= 34.0;
        }
        if logged_in {
            let set_r = Rect::from_center_size(pos2(lx, lhdr.center().y), vec2(30.0, 30.0));
            settings_anchor = Some(set_r);
            if header_button(&mut lui, set_r, "md_settings", svg_icon::MD_SETTINGS, "Configurações das mensagens") {
                it.toggle_settings = true;
            }
            lx -= 34.0;
        }
        let compact_r = Rect::from_center_size(pos2(lx, lhdr.center().y), vec2(30.0, 30.0));
        if header_custom_button(&mut lui, compact_r, "dm2c_compact_l", "Voltar ao modal compacto", |p, ctr, col| {
            crate::ui::icons::paint_fullscreen(p, ctr, 15.0, col, true);
        }) {
            it.collapse_compact = true;
        }

        let footer_h = 34.0;
        let lfoot = Rect::from_min_max(
            pos2(left_rect.left(), left_rect.bottom() - footer_h),
            left_rect.max,
        );
        lui.painter().hline(lfoot.x_range(), lfoot.top(), Stroke::new(1.0_f32, Z800));
        lui.painter().circle_filled(pos2(lfoot.left() + 16.0, lfoot.center().y), 4.0, EMERALD_500);
        lui.painter().text(
            pos2(lfoot.left() + 26.0, lfoot.center().y),
            Align2::LEFT_CENTER,
            format!("{} conversas", st.threads.len()),
            regular(11.5),
            Z400,
        );

        let lbody = Rect::from_min_max(pos2(left_rect.left(), lhdr.bottom()), pos2(left_rect.right(), lfoot.top()));
        let mut lbody_ui = lui.new_child(
            egui::UiBuilder::new()
                .max_rect(lbody)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        if !logged_in {
            lbody_ui.add_space(32.0);
            lbody_ui.vertical_centered(|ui| {
                ui.label(RichText::new("Entre na sua conta.").size(13.0).color(Z400));
            });
        } else {
            render_list(&mut lbody_ui, st, &avatars, &self_uid, off, now, &mut it);
        }
    }

    // --- Coluna direita: conversa ativa + barra/banner de chamada 1:1 ---
    ui.painter().rect(
        right_rect,
        Rounding::same(14.0),
        Z950,
        Stroke::new(1.0_f32, Z800),
    );
    {
        let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(right_rect));
        rui.set_clip_rect(right_rect.shrink(1.0));

        if !logged_in {
            rui.painter().text(
                right_rect.center(),
                Align2::CENTER_CENTER,
                "Entre na sua conta para usar as mensagens diretas.",
                regular(14.0),
                Z400,
            );
        } else if let Some(peer_id) = st.active_user_id.clone() {
            let peer_name = st.active_peer_name.clone().unwrap_or_default();
            let rhdr = Rect::from_min_size(right_rect.min, vec2(right_rect.width(), 54.0));
            rui.painter().hline(rhdr.x_range(), rhdr.bottom() - 0.5, Stroke::new(1.0_f32, Z800));

            let btn = 32.0;
            let cy = rhdr.center().y;
            let mut right_x = rhdr.right() - 12.0;
            let mut place_r = || {
                let r = Rect::from_center_size(pos2(right_x - btn / 2.0, cy), vec2(btn, btn));
                right_x -= btn + 6.0;
                r
            };
            let close_r = place_r();
            if header_button(&mut rui, close_r, "md_close", svg_icon::MD_CLOSE, "Fechar conversa") {
                it.back = true;
            }
            let compact_r = place_r();
            if header_custom_button(&mut rui, compact_r, "dm2c_compact_r", "Voltar ao modal compacto", |p, ctr, col| {
                crate::ui::icons::paint_fullscreen(p, ctr, 15.0, col, true);
            }) {
                it.collapse_compact = true;
            }

            let matching_call = st
                .active_call
                .as_ref()
                .filter(|c| c.peer_id == peer_id)
                .cloned();
            let ongoing_msg_room = find_ongoing_call_room(st, &peer_id);
            let ongoing_match = st.ongoing_dm_call.as_ref().is_some_and(|(rn, pid, _)| {
                current_room.as_deref() == Some(rn.as_str())
                    && (pid == &peer_id || pid.is_empty() || peer_room_state.is_some())
            });
            let in_this_call = ongoing_match
                || matching_call
                    .as_ref()
                    .is_some_and(|c| current_room.as_deref() == Some(c.room_name.as_str()))
                || ongoing_msg_room
                    .as_deref()
                    .is_some_and(|r| current_room.as_deref() == Some(r))
                || current_room
                    .as_deref()
                    .is_some_and(|r| r.starts_with("dm-") && r.contains(&peer_id));

            if !in_this_call {
                let call_r = place_r();
                let cresp = rui.interact(call_r, rui.id().with("dm2c_call"), Sense::click());
                if cresp.hovered() {
                    rui.painter().circle_filled(
                        call_r.center(),
                        btn / 2.0,
                        Color32::from_rgba_unmultiplied(2, 44, 34, 102),
                    );
                }
                svg_icon::paint(rui.painter(), "md_call", svg_icon::MD_CALL, call_r.center(), 20.0, EMERALD_400);
                if cresp
                    .on_hover_text(format!("Iniciar chamada 1:1 com {peer_name}"))
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .clicked()
                {
                    it.call = Some((peer_id.clone(), peer_name.clone()));
                }
            }

            let pins_r = place_r();
            if header_button(&mut rui, pins_r, "md_push_pin", svg_icon::MD_PUSH_PIN, "Mensagens fixadas") {
                it.toggle_pins = true;
            }

            let av = Rect::from_min_size(pos2(rhdr.left() + 14.0, cy - 17.0), vec2(34.0, 34.0));
            paint_avatar(rui.painter(), av, avatars.get(&peer_id).copied(), &peer_name);
            let name_w = (right_x - (av.right() + 10.0)).max(40.0);
            let g = truncated(&rui, &peer_name, semibold(14.5), Z50, name_w);
            let typing_now = st.peer_typing_until.is_some_and(|u| u > Instant::now());
            let peer_in_call = peer_room_state.is_some();
            let (sub, sub_col) = if in_this_call {
                (
                    if peer_in_call {
                        "Em chamada 1:1 com você"
                    } else {
                        "Em chamada 1:1"
                    }
                    .to_string(),
                    EMERALD_400,
                )
            } else if typing_now {
                ("digitando...".to_string(), EMERALD_400)
            } else if st.active_peer_username.is_empty() {
                ("Online".to_string(), Z400)
            } else {
                (format!("@{}", st.active_peer_username), Z400)
            };
            let g2 = truncated(&rui, &sub, regular(11.0), sub_col, name_w);
            let tx = av.right() + 10.0;
            let top = cy - (g.size().y + g2.size().y) / 2.0;
            let name_rect = Rect::from_min_size(pos2(tx, top), g.size());
            rui.painter().galley(name_rect.min, g, Z50);
            rui.painter().galley(pos2(tx, top + name_rect.height()), g2, sub_col);
            let who = av.union(name_rect);
            if rui
                .interact(who, rui.id().with("dm2c_who"), Sense::click())
                .on_hover_text("Ver perfil")
                .on_hover_cursor(CursorIcon::PointingHand)
                .clicked()
            {
                it.profile = Some(peer_id.clone());
            }

            let mut body_top = rhdr.bottom();
            if in_this_call {
                let stage_h = ((right_rect.bottom() - body_top) * 0.52).clamp(190.0, 360.0);
                let stage_rect = Rect::from_min_size(
                    pos2(right_rect.left() + 12.0, body_top + 8.0),
                    vec2((right_rect.width() - 24.0).max(160.0), stage_h),
                );
                rui.painter().rect(
                    stage_rect,
                    Rounding::same(12.0),
                    Color32::from_rgb(20, 24, 31),
                    Stroke::new(1.0_f32, Z800),
                );
                let controls_h = 44.0;
                let media_rect = Rect::from_min_max(
                    stage_rect.min,
                    pos2(stage_rect.right(), (stage_rect.bottom() - controls_h - 6.0).max(stage_rect.top() + 80.0)),
                );
                if !stage_videos.is_empty() {
                    let count = stage_videos.len().min(2);
                    let inner = media_rect.shrink(10.0);
                    let gap = if count > 1 { 10.0 } else { 0.0 };
                    let cell_w = ((inner.width() - gap) / count as f32).max(80.0);
                    for (idx, (title, tex_id, tsz)) in stage_videos.iter().take(2).enumerate() {
                        let cell = Rect::from_min_size(
                            pos2(inner.left() + idx as f32 * (cell_w + gap), inner.top()),
                            vec2(cell_w, inner.height()),
                        );
                        rui.painter().rect_filled(cell, Rounding::same(8.0), Color32::from_rgb(12, 15, 20));
                        let sz = tsz.max(vec2(1.0, 1.0));
                        let scale = (cell.width() / sz.x).min(cell.height() / sz.y);
                        let draw_rect = Rect::from_center_size(cell.center(), sz * scale);
                        rui.painter().image(
                            *tex_id,
                            draw_rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        let pill_g = truncated(&rui, title, semibold(11.0), Z100, cell.width() - 24.0);
                        let pw = pill_g.size().x + 12.0;
                        let pill_r = Rect::from_min_size(pos2(cell.left() + 8.0, cell.bottom() - 26.0), vec2(pw, 18.0));
                        rui.painter().rect_filled(pill_r, Rounding::same(5.0), Color32::from_black_alpha(165));
                        rui.painter().galley(pos2(pill_r.left() + 6.0, pill_r.center().y - pill_g.size().y / 2.0), pill_g, Z100);
                    }
                } else {
                    let av_sz = 72.0;
                    let pair_gap = 64.0;
                    let mid = media_rect.center();
                    let left_c = pos2(mid.x - (av_sz + pair_gap) / 2.0, mid.y - 6.0);
                    let right_c = pos2(mid.x + (av_sz + pair_gap) / 2.0, mid.y - 6.0);

                    let draw_call_participant = |p: &egui::Painter,
                                                 center: egui::Pos2,
                                                 tex: Option<egui::TextureId>,
                                                 name: &str,
                                                 muted_mic: bool,
                                                 deaf: bool,
                                                 is_app: bool| {
                        let avr = Rect::from_center_size(center, vec2(av_sz, av_sz));
                        paint_avatar(p, avr, tex, name);
                        let badge_c = pos2(avr.right() - 10.0, avr.bottom() - 10.0);
                        if deaf || muted_mic {
                            p.circle(badge_c, 12.0, Z950, Stroke::new(2.0_f32, Color32::from_rgb(20, 24, 31)));
                            if deaf {
                                crate::ui::icons::paint_headphones(p, badge_c, 13.0, Color32::from_rgb(248, 113, 113), true);
                            } else {
                                crate::ui::icons::paint_mic(p, badge_c, 13.0, Color32::from_rgb(248, 113, 113), true);
                            }
                        } else if is_app {
                            p.circle(badge_c, 12.0, EMERALD_500, Stroke::new(2.0_f32, Color32::from_rgb(20, 24, 31)));
                            crate::ui::icons::paint_desktop_lite_app(p, badge_c, 12.0, Color32::WHITE);
                        }
                        let ng = truncated(&rui, name, semibold(12.5), Z100, 120.0);
                        p.galley(pos2(center.x - ng.size().x / 2.0, avr.bottom() + 8.0), ng, Z100);
                    };

                    if peer_in_call {
                        draw_call_participant(
                            rui.painter(),
                            left_c,
                            self_avatar,
                            &self_name,
                            !mic_on,
                            deafened,
                            true,
                        );
                        if let Some((p_mic, p_deaf, p_app)) = peer_room_state {
                            draw_call_participant(
                                rui.painter(),
                                right_c,
                                avatars.get(&peer_id).copied(),
                                &peer_name,
                                !p_mic,
                                p_deaf,
                                p_app,
                            );
                        }
                    } else {
                        draw_call_participant(
                            rui.painter(),
                            pos2(mid.x, mid.y - 6.0),
                            self_avatar,
                            &self_name,
                            !mic_on,
                            deafened,
                            true,
                        );
                    }
                }

                // Controles compactos da chamada 1:1 no rodapé do palco DM (sem precisar abrir tela de Sala)
                let pill_w = 5.0 * 36.0 + 4.0 * 4.0 + 16.0;
                let pill_r = Rect::from_center_size(
                    pos2(stage_rect.center().x, stage_rect.bottom() - 26.0),
                    vec2(pill_w, 38.0),
                );
                rui.painter().rect(
                    pill_r,
                    Rounding::same(10.0),
                    Z900,
                    Stroke::new(1.0_f32, Z800),
                );
                let mut bar_ui = rui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(pill_r.shrink2(vec2(8.0, 3.0)))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                bar_ui.spacing_mut().item_spacing.x = 4.0;
                let red_fill = Color32::from_rgb(220, 38, 38);
                let red_hov = Color32::from_rgb(239, 68, 68);
                let stage_btn = |ui: &mut egui::Ui,
                                 tip: &str,
                                 fill: Color32,
                                 hover: Color32,
                                 paint: &dyn Fn(&egui::Painter, egui::Pos2, Color32)| {
                    let (r, resp) = ui.allocate_exact_size(vec2(36.0, 32.0), Sense::click());
                    ui.painter().rect_filled(r, Rounding::same(8.0), if resp.hovered() { hover } else { fill });
                    paint(ui.painter(), r.center(), Color32::WHITE);
                    resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked()
                };
                if stage_btn(
                    &mut bar_ui,
                    if mic_on { "Desligar microfone" } else { "Ligar microfone" },
                    if mic_on { Z800 } else { red_fill },
                    if mic_on { Z700 } else { red_hov },
                    &|p, ctr, col| crate::ui::icons::paint_mic(p, ctr, 18.0, col, !mic_on),
                ) {
                    it.toggle_mic = true;
                }
                if stage_btn(
                    &mut bar_ui,
                    if deafened { "Ativar áudio" } else { "Desativar áudio" },
                    if deafened { red_fill } else { Z800 },
                    if deafened { red_hov } else { Z700 },
                    &|p, ctr, col| crate::ui::icons::paint_headphones(p, ctr, 18.0, col, deafened),
                ) {
                    it.toggle_deafen = true;
                }
                if stage_btn(
                    &mut bar_ui,
                    if sharing { "Parar compartilhamento" } else { "Compartilhar tela" },
                    if sharing { EMERALD_500 } else { Z800 },
                    if sharing { EMERALD } else { Z700 },
                    &|p, ctr, col| crate::ui::icons::paint_screen(p, ctr, 18.0, col),
                ) {
                    it.toggle_screen = true;
                }
                if stage_btn(
                    &mut bar_ui,
                    if cam_on { "Desligar câmera" } else { "Ligar câmera" },
                    if cam_on { EMERALD_500 } else { Z800 },
                    if cam_on { EMERALD } else { Z700 },
                    &|p, ctr, col| crate::ui::icons::paint_camera(p, ctr, 18.0, col),
                ) {
                    it.toggle_cam = true;
                }
                if stage_btn(
                    &mut bar_ui,
                    "Encerrar chamada",
                    red_fill,
                    red_hov,
                    &|p, ctr, col| crate::ui::icons::paint_hangup(p, ctr, 16.0, col),
                ) {
                    it.leave_call = true;
                }
                body_top = stage_rect.bottom() + 6.0;
            } else {
                body_top = render_dm_call_banner(
                    &mut rui,
                    right_rect,
                    body_top,
                    avatars.get(&peer_id).copied(),
                    &peer_id,
                    &peer_name,
                    matching_call.as_ref(),
                    ongoing_msg_room.as_deref(),
                    &mut it,
                );
            }

            let rbody = Rect::from_min_max(pos2(right_rect.left(), body_top), right_rect.max);
            let mut rbody_ui = rui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rbody)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            render_thread(
                &mut rbody_ui,
                st,
                &avatars,
                &msg_images,
                &self_uid,
                off,
                now,
                has_chat_adv,
                &mut it,
            );
        } else {
            let mut empty_ui = rui.new_child(
                egui::UiBuilder::new()
                    .max_rect(right_rect.shrink(24.0))
                    .layout(egui::Layout::top_down(egui::Align::Center)),
            );
            empty_ui.add_space(((right_rect.height() * 0.36) - 24.0).max(24.0));
            empty_ui.label(RichText::new("Mensagens diretas").size(16.0).semibold().color(Z100));
            empty_ui.add_space(6.0);
            empty_ui.label(
                RichText::new("Selecione uma conversa à esquerda ou abra o perfil de alguém para conversar ou ligar 1:1.")
                    .size(13.0)
                    .color(Z400),
            );
            if let Some(first) = st.threads.first().cloned() {
                empty_ui.add_space(14.0);
                let lbl = if first.display_name.is_empty() {
                    first.username.clone()
                } else {
                    first.display_name.clone()
                };
                if empty_ui
                    .add(
                        egui::Button::new(RichText::new(format!("Abrir conversa com {lbl}")).size(12.5).color(Color32::WHITE))
                            .fill(EMERALD_500)
                            .rounding(Rounding::same(8.0)),
                    )
                    .clicked()
                {
                    it.select = Some((first.user_id, lbl));
                }
            }
        }
    }

    render_dm_settings_popup(st, settings_anchor, &mut it, ctx);
    apply_dm_intent_state(st, &mut it, &token, has_chat_adv, ctx);
    apply_dm_intent_app(app, it, &self_wm, ctx);
}

fn preload_dm_assets(
    app: &mut GoLiveLiteApp,
    token: &Option<String>,
    ctx: &egui::Context,
) -> (HashMap<String, egui::TextureId>, HashMap<String, (egui::TextureId, egui::Vec2)>) {
    let mut avatars: HashMap<String, egui::TextureId> = HashMap::new();
    let mut msg_images: HashMap<String, (egui::TextureId, egui::Vec2)> = HashMap::new();
    let (wanted_av, wanted_imgs, pending_previews) = app
        .dm_mod
        .as_ref()
        .map(|st| {
            let mut avs: Vec<(String, Option<String>)> =
                st.threads.iter().map(|t| (t.user_id.clone(), t.avatar_url.clone())).collect();
            if let Some(uid) = st.active_user_id.clone() {
                avs.push((uid, st.active_peer_avatar.clone()));
            }
            let mut imgs: Vec<String> = Vec::new();
            let mut prev_urls: Vec<String> = Vec::new();
            for m in &st.messages {
                for u in &m.images {
                    imgs.push(u.clone());
                }
                for a in &m.attachments {
                    if !a.view_once && a.mime.starts_with("image/") && !a.url.is_empty() {
                        imgs.push(a.url.clone());
                    }
                }
                if let Some(ref u) = m.url {
                    imgs.push(u.clone());
                }
                if let Some(u) = first_http_url(&m.body) {
                    if !st.link_previews_requested.contains(&u) && !st.link_previews.contains_key(&u) {
                        prev_urls.push(u);
                    } else if let Some(Some(pv)) = st.link_previews.get(&u) {
                        if let Some(ref pi) = pv.image {
                            imgs.push(pi.clone());
                        }
                    }
                }
            }
            for u in &st.pending_images {
                imgs.push(u.clone());
            }
            (avs, imgs, prev_urls)
        })
        .unwrap_or_default();
    for (uid, url) in wanted_av {
        if let Some(t) = app.resolve_and_load_avatar(url.as_deref()) {
            avatars.insert(uid, t);
        }
    }
    for url in wanted_imgs {
        if !msg_images.contains_key(&url) {
            if let Some((tid, sz)) = app.resolve_image_sized(&url, 320) {
                msg_images.insert(url, (tid, sz));
            }
        }
    }
    if let (Some(tok), Some(st)) = (token.clone(), app.dm_mod.as_mut()) {
        for u in pending_previews.into_iter().take(4) {
            if st.link_previews_requested.insert(u.clone()) {
                spawn_dm_link_preview(u, tok.clone(), st.tx.clone(), ctx.clone());
            }
        }
    }
    (avatars, msg_images)
}

fn render_dm_settings_popup(
    st: &mut DmCallState,
    settings_anchor: Option<Rect>,
    it: &mut Intent,
    ctx: &egui::Context,
) {
    if it.toggle_settings {
        st.show_settings = !st.show_settings;
    }
    if st.show_settings {
        if let Some(anchor) = settings_anchor {
            let pos = pos2((anchor.right() - 288.0).max(8.0), anchor.bottom() + 6.0);
            let area = egui::Area::new(egui::Id::new("golive_dm_settings"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pos)
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(Z950)
                        .stroke(Stroke::new(1.0_f32, Z800))
                        .rounding(Rounding::same(12.0))
                        .inner_margin(egui::Margin::same(8.0))
                        .shadow(egui::epaint::Shadow { offset: vec2(0.0, 20.0), blur: 40.0, spread: -10.0, color: Color32::from_black_alpha(90) })
                        .show(ui, |ui| {
                            ui.set_width(272.0);
                            render_settings(ui, st, it);
                        });
                });
            let clicked_out = ctx.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p))
            });
            if clicked_out || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                st.show_settings = false;
            }
        } else {
            st.show_settings = false;
        }
    }
}

fn apply_dm_intent_state(
    st: &mut DmCallState,
    it: &mut Intent,
    token: &Option<String>,
    has_chat_adv: bool,
    ctx: &egui::Context,
) {
    if it.cancel_edit {
        st.editing_msg_id = None;
        st.draft.clear();
    }
    if it.cancel_reply {
        st.reply_to = None;
    }
    if let Some(r) = it.start_reply.take() {
        st.reply_to = Some(r);
    }
    if let Some((mid, text)) = it.start_edit.take() {
        st.editing_msg_id = Some(mid);
        st.draft = text;
    }
    if it.back {
        st.active_user_id = None;
        st.active_peer_name = None;
        st.messages.clear();
        st.messages_loaded = false;
        st.editing_msg_id = None;
        st.reply_to = None;
        st.pins_open = false;
        st.draft.clear();
        if let Some(tok) = token.clone() {
            spawn_load_threads(tok, st.tx.clone(), ctx.clone());
        }
    }
    if it.close {
        st.open = false;
        st.fullscreen_open = false;
        st.show_settings = false;
    }
    if let Some((uid, name)) = it.select.clone() {
        st.select(&uid, &name);
    }
    if let Some(tok) = token.clone() {
        let trimmed_q = st.search.trim().to_string();
        if st.active_user_id.is_none() && trimmed_q.chars().count() >= 2 && trimmed_q != st.search_last_query {
            st.search_last_query = trimmed_q.clone();
            spawn_search_dms(trimmed_q, None, tok.clone(), st.tx.clone(), ctx.clone());
        } else if trimmed_q.chars().count() < 2 && !st.search_last_query.is_empty() {
            st.search_last_query.clear();
            st.search_hits.clear();
        }
        if let Some(ref uid) = st.active_user_id {
            let now_typing = !st.draft.trim().is_empty() && st.editing_msg_id.is_none();
            if now_typing && (!st.was_typing || st.last_typing_sent.is_none_or(|t| t.elapsed() >= Duration::from_secs(3))) {
                st.last_typing_sent = Some(Instant::now());
                st.was_typing = true;
                spawn_dm_typing(uid.clone(), tok.clone(), true);
            } else if !now_typing && st.was_typing {
                st.was_typing = false;
                spawn_dm_typing(uid.clone(), tok.clone(), false);
            }
        }
        if let Some((uid, _)) = it.select.take() {
            spawn_load_messages(uid, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((uid, before_ts)) = it.load_older.take() {
            st.loading_older = true;
            spawn_load_messages_page(uid, Some(before_ts), tok.clone(), st.tx.clone(), ctx.clone());
        }
        if it.toggle_pins {
            st.pins_open = !st.pins_open;
            if st.pins_open {
                if let Some(uid) = st.active_user_id.clone() {
                    spawn_load_dm_pins(uid, tok.clone(), st.tx.clone(), ctx.clone());
                }
            }
        }
        if let Some(uid) = it.pick_file.take() {
            if !st.uploading {
                st.uploading = true;
                let tx_u = st.tx.clone();
                let ctx_u = ctx.clone();
                let vo = st.view_once_next && has_chat_adv;
                let wm = true;
                let tok_pick = tok.clone();
                std::thread::Builder::new()
                    .name("golive-dm-pick".into())
                    .spawn(move || {
                        let paths = crate::ui::file_pick::pick_files_blocking("Anexar arquivo na DM");
                        if let Some(p) = paths.into_iter().next() {
                            let name = p
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or("arquivo")
                                .to_string();
                            let mime = guess_mime_simple(&p).to_string();
                            spawn_upload_dm_attachment(uid, p, name, mime, vo, wm, tok_pick, tx_u, ctx_u);
                        } else {
                            let _ = tx_u.send(DmEvent::AttachmentUploaded {
                                user_id: String::new(),
                                res: Err(String::new()),
                            });
                            ctx_u.request_repaint();
                        }
                    })
                    .ok();
            }
        }
        if let Some((uid, body, reply_id, imgs, atts)) = it.send.take() {
            st.was_typing = false;
            spawn_send_dm_rich(uid, body, reply_id, None, imgs, atts, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((uid, mid, text)) = it.edit.take() {
            spawn_edit_dm(uid, mid, text, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((uid, name)) = it.call.take() {
            spawn_start_call(uid, name, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((cid, verb)) = it.call_action.take() {
            spawn_call_action(cid, verb, None, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((uid, mid, em, on)) = it.react.take() {
            spawn_toggle_dm_reaction(uid, mid, em, on, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((uid, mid, pinned)) = it.pin.take() {
            spawn_pin_dm(uid, mid, pinned, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((uid, pinned)) = it.pin_convo.take() {
            spawn_pin_conversation(uid, pinned, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some(uid) = it.mark_unread.take() {
            spawn_mark_dm_unread(uid, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((uid, mid)) = it.delete.take() {
            spawn_delete_dm(uid, mid, tok.clone(), st.tx.clone(), ctx.clone());
        }
        if let Some((receipts, allow)) = it.save_settings.take() {
            st.read_receipts = Some(receipts);
            st.allow_from = Some(allow.clone());
            spawn_save_dm_settings(receipts, allow, tok, st.tx.clone(), ctx.clone());
        }
    }
}

fn apply_dm_intent_app(
    app: &mut GoLiveLiteApp,
    it: Intent,
    self_wm: &str,
    ctx: &egui::Context,
) {
    if it.expand_fullscreen {
        app.expand_dm_to_groups_fullscreen(ctx);
    }
    if it.collapse_compact {
        app.collapse_dm_to_compact_modal();
    }
    if let Some((room, pid, pname)) = it.join_call_room {
        app.join_dm_call_in_groups(&room, Some(&pid), Some(&pname), ctx);
    }
    if it.toggle_mic {
        app.toggle_mic();
    }
    if it.toggle_deafen {
        app.toggle_deafen();
    }
    if it.toggle_screen {
        if !app.active_screen_slots.is_empty() {
            app.stop_all_screen_shares();
        } else {
            app.open_share_picker();
        }
    }
    if it.toggle_cam {
        app.toggle_camera();
    }
    if it.leave_call {
        app.leave_room();
    }
    if it.focus_call_stage {
        app.room_docked = false;
        #[cfg(feature = "mod_grupos")]
        if let Some(ref mut gm) = app.groups_mod {
            gm.overlay_open = false;
        }
    }
    if let Some(uid) = it.profile {
        #[cfg(feature = "mod_perfil")]
        if app.has_modification(crate::config::MOD_PERFIL) {
            app.open_profile_account(uid);
        }
        #[cfg(not(feature = "mod_perfil"))]
        let _ = uid;
    }
    #[cfg(feature = "mod_chat_avancado")]
    {
        if let Some((vo_id, vo_title, _wm)) = it.open_view_once {
            let tok_vo = app.config.account_token.clone();
            let ca = app.chat_adv.get_or_insert_with(|| Box::new(crate::ui::chat_adv_view::ChatAdvState::new()));
            ca.request_open_view_once(tok_vo.as_deref(), &vo_id, &vo_title, self_wm, ctx);
        }
        if let Some(url) = it.open_lightbox {
            let ca = app.chat_adv.get_or_insert_with(|| Box::new(crate::ui::chat_adv_view::ChatAdvState::new()));
            ca.lightbox_url = Some(url);
        }
    }
    #[cfg(not(feature = "mod_chat_avancado"))]
    let _ = (it.open_view_once, it.open_lightbox, self_wm, ctx);
}

/// A lista: busca (`rounded-xl border-zinc-700 bg-zinc-900 py-1.5 pl-8`) e as conversas
/// (`rounded-xl px-2 py-2.5`, foto 40, nome, hora, ultima linha e o numero verde de nao lidas).
fn render_list(
    ui: &mut egui::Ui,
    st: &mut DmCallState,
    avatars: &HashMap<String, egui::TextureId>,
    self_uid: &str,
    off: i64,
    now: u64,
    it: &mut Intent,
) {
    let full = ui.max_rect();
    // Busca: `px-2 py-2 border-b`
    let sb = Rect::from_min_size(full.min, vec2(full.width(), 48.0));
    ui.painter().hline(sb.x_range(), sb.bottom() - 0.5, Stroke::new(1.0_f32, Z800));
    let field = Rect::from_min_max(pos2(sb.left() + 8.0, sb.top() + 8.0), pos2(sb.right() - 8.0, sb.bottom() - 8.0));
    let focused = ui.memory(|m| m.has_focus(egui::Id::new("dm_search")));
    ui.painter().rect(field, Rounding::same(12.0), Z900, Stroke::new(1.0_f32, if focused { Z500 } else { Z700 }));
    svg_icon::paint(ui.painter(), "md_search", svg_icon::MD_SEARCH, pos2(field.left() + 18.0, field.center().y), 16.0, Z400);
    let text_r = Rect::from_min_max(pos2(field.left() + 32.0, field.top()), pos2(field.right() - 32.0, field.bottom()));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text_r).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.add(
        egui::TextEdit::singleline(&mut st.search)
            .id(egui::Id::new("dm_search"))
            .frame(false)
            .font(regular(14.0))
            .text_color(Z50)
            .hint_text(RichText::new("Buscar conversas e mensagens").color(Z400))
            .desired_width(text_r.width()),
    );
    if !st.search.is_empty() {
        let x = Rect::from_center_size(pos2(field.right() - 16.0, field.center().y), vec2(24.0, 24.0));
        let resp = ui.interact(x, ui.id().with("dm_search_clear"), Sense::click());
        if resp.hovered() {
            ui.painter().circle_filled(x.center(), 12.0, Z800);
        }
        svg_icon::paint(ui.painter(), "md_close", svg_icon::MD_CLOSE, x.center(), 16.0, if resp.hovered() { Z100 } else { Z400 });
        if resp.on_hover_text("Limpar busca").clicked() {
            st.search.clear();
        }
    }

    let list_r = Rect::from_min_max(pos2(full.left(), sb.bottom()), full.max);
    let mut list_ui = ui.new_child(egui::UiBuilder::new().max_rect(list_r).layout(egui::Layout::top_down(egui::Align::Min)));
    let needle = st.search.trim().to_lowercase();
    let mut shown: Vec<&DmThread> = st
        .threads
        .iter()
        .filter(|t| {
            needle.is_empty() || t.display_name.to_lowercase().contains(&needle) || t.username.to_lowercase().contains(&needle)
        })
        .collect();
    shown.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.updated_at.cmp(&a.updated_at)));
    let hits = if needle.chars().count() >= 2 { st.search_hits.clone() } else { Vec::new() };

    let center_text = |ui: &mut egui::Ui, text: &str| {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            ui.set_max_width(list_r.width() - 48.0);
            ui.add(egui::Label::new(RichText::new(text).size(14.0).color(Z400)).wrap());
        });
    };
    if !st.threads_loaded {
        // `ListSkeleton`
        let p = list_ui.painter();
        for i in 0..4 {
            let top = list_r.top() + 8.0 + i as f32 * 62.0;
            p.circle_filled(pos2(list_r.left() + 16.0 + 20.0, top + 30.0), 20.0, Z900);
            p.rect_filled(Rect::from_min_size(pos2(list_r.left() + 68.0, top + 18.0), vec2(120.0, 10.0)), Rounding::same(5.0), Z900);
            p.rect_filled(Rect::from_min_size(pos2(list_r.left() + 68.0, top + 36.0), vec2(200.0, 8.0)), Rounding::same(4.0), Z900);
        }
        return;
    }
    if st.threads.is_empty() && hits.is_empty() {
        center_text(&mut list_ui, "Nenhuma conversa ainda. Abra o perfil de alguém para começar.");
        return;
    }
    if shown.is_empty() && hits.is_empty() {
        center_text(&mut list_ui, &format!("Nada encontrado para \"{}\".", st.search.trim()));
        return;
    }
    egui::ScrollArea::vertical().id_salt("dm_list_scroll").auto_shrink([false, false]).show(&mut list_ui, |ui| {
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        for t in shown {
            let row_w = list_r.width() - 16.0;
            let (row, resp) = ui.allocate_exact_size(vec2(list_r.width(), 60.0), Sense::click());
            let row = Rect::from_min_size(pos2(row.left() + 8.0, row.top()), vec2(row_w, 60.0));
            let selected = st.active_user_id.as_deref() == Some(t.user_id.as_str());
            if selected {
                ui.painter().rect(row, Rounding::same(12.0), Z900, Stroke::new(1.0_f32, Z700));
            } else if resp.hovered() {
                ui.painter().rect_filled(row, Rounding::same(12.0), Z900);
            }
            let av = Rect::from_min_size(pos2(row.left() + 8.0, row.center().y - 20.0), vec2(40.0, 40.0));
            paint_avatar(ui.painter(), av, avatars.get(&t.user_id).copied(), &t.display_name);
            let unread = t.unread_count;
            let tx = av.right() + 12.0;
            let time = list_time_label(t.updated_at, now, off);
            let time_g = ui.painter().layout_no_wrap(
                time,
                if unread > 0 { semibold(11.0) } else { regular(11.0) },
                if unread > 0 { EMERALD_400 } else { Z400 },
            );
            let tw = time_g.size().x;
            let pin_w = if t.pinned { 14.0 } else { 0.0 };
            let name_w = row.right() - 8.0 - tw - 8.0 - pin_w - tx;
            let name = if t.display_name.is_empty() { &t.username } else { &t.display_name };
            let name_g = truncated(ui, name, semibold(14.0), Z100, name_w);
            let top = row.center().y - 19.0;
            if t.pinned {
                svg_icon::paint(ui.painter(), "md_push_pin", svg_icon::MD_PUSH_PIN, pos2(tx + 6.0, top + 9.0), 12.0, AMBER_300);
            }
            ui.painter().galley(pos2(tx + pin_w, top), name_g, Z100);
            ui.painter().galley(pos2(row.right() - 8.0 - tw, top + 3.0), time_g, Z400);
            let line = t.last_message.clone().unwrap_or_default();
            let line = if !t.last_from.is_empty() && t.last_from == self_uid { format!("Você: {line}") } else { line };
            let badge_w = if unread > 0 { 28.0 } else { 0.0 };
            let line_g = truncated(
                ui,
                &line,
                if unread > 0 { semibold(12.0) } else { regular(12.0) },
                if unread > 0 { Color32::from_rgb(228, 228, 231) } else { Z400 },
                row.right() - 8.0 - badge_w - tx,
            );
            ui.painter().galley(pos2(tx, top + 22.0), line_g, Z400);
            if unread > 0 {
                let label = if unread > 99 { "99+".to_string() } else { unread.to_string() };
                let g = ui.painter().layout_no_wrap(label, semibold(11.0), Color32::WHITE);
                let bw = (g.size().x + 12.0).max(20.0);
                let b = Rect::from_min_size(pos2(row.right() - 8.0 - bw, top + 20.0), vec2(bw, 20.0));
                ui.painter().rect_filled(b, Rounding::same(10.0), EMERALD_500);
                ui.painter().galley(b.center() - g.size() / 2.0, g, Color32::WHITE);
            }
            if resp.clone().on_hover_cursor(CursorIcon::PointingHand).clicked() {
                it.select = Some((t.user_id.clone(), name.clone()));
            }
            resp.context_menu(|ui| {
                ui.set_min_width(170.0);
                if ui.button(if t.pinned { "Desafixar conversa" } else { "Fixar conversa" }).clicked() {
                    it.pin_convo = Some((t.user_id.clone(), !t.pinned));
                    ui.close_menu();
                }
                if unread == 0 && ui.button("Marcar como não lida").clicked() {
                    it.mark_unread = Some(t.user_id.clone());
                    ui.close_menu();
                }
            });
        }
        if !hits.is_empty() {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.label(RichText::new("MENSAGENS ENCONTRADAS").size(10.5).semibold().color(Z500));
            });
            ui.add_space(4.0);
            for h in hits {
                let row_w = list_r.width() - 16.0;
                let (row, resp) = ui.allocate_exact_size(vec2(list_r.width(), 52.0), Sense::click());
                let row = Rect::from_min_size(pos2(row.left() + 8.0, row.top()), vec2(row_w, 52.0));
                if resp.hovered() {
                    ui.painter().rect_filled(row, Rounding::same(10.0), Z900);
                }
                let tg = truncated(ui, &h.peer_name, semibold(13.0), Z100, row_w - 80.0);
                ui.painter().galley(pos2(row.left() + 10.0, row.top() + 8.0), tg, Z100);
                let ts_lbl = list_time_label(h.ts, now, off);
                ui.painter().text(pos2(row.right() - 10.0, row.top() + 9.0), Align2::RIGHT_TOP, ts_lbl, regular(11.0), Z400);
                let sg = truncated(ui, &h.text, regular(12.0), Z400, row_w - 20.0);
                ui.painter().galley(pos2(row.left() + 10.0, row.top() + 28.0), sg, Z400);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    it.select = Some((h.user_id.clone(), h.peer_name.clone()));
                }
            }
        }
        ui.add_space(8.0);
    });
}

/// A conversa: bolhas (`rounded-2xl px-3 py-1.5 text-sm`, as minhas claras a direita), dias,
/// resposta/anexos/link preview/"Visto", e a caixa (`rounded-2xl border-zinc-700 bg-zinc-900`) com upload e envio.
#[allow(clippy::too_many_arguments)]
fn render_thread(
    ui: &mut egui::Ui,
    st: &mut DmCallState,
    avatars: &HashMap<String, egui::TextureId>,
    msg_images: &HashMap<String, (egui::TextureId, egui::Vec2)>,
    self_uid: &str,
    off: i64,
    now: u64,
    has_chat_adv: bool,
    it: &mut Intent,
) {
    let full = ui.max_rect();
    let peer_id = st.active_user_id.clone().unwrap_or_default();
    let peer_name = st.active_peer_name.clone().unwrap_or_default();
    let editing = st.editing_msg_id.clone();

    let action_btn_w = if has_chat_adv { 62.0 } else { 32.0 };
    let compose_w = (full.width() - 16.0 - 4.0 - 40.0 - action_btn_w).max(100.0);
    let text_h = ui
        .fonts(|f| f.layout(st.draft.clone(), regular(14.0), Z50, compose_w - 28.0).size().y)
        .clamp(20.0, 128.0);
    let box_h = (text_h + 16.0).max(40.0);
    let reply_bar_h = if st.reply_to.is_some() { 32.0 } else { 0.0 };
    let att_bar_h = if !st.pending_attachments.is_empty() || st.uploading { 30.0 } else { 0.0 };
    let edit_bar_h = if editing.is_some() { 34.0 } else { 0.0 };
    let err_h = if st.error_msg.is_some() { 24.0 } else { 0.0 };
    let composer_h = box_h + 16.0;
    let bottom_h = composer_h + edit_bar_h + reply_bar_h + att_bar_h + err_h;
    let pins_h = if st.pins_open { 112.0 } else { 0.0 };

    if st.pins_open {
        let pins_r = Rect::from_min_size(full.min, vec2(full.width(), pins_h));
        ui.painter().rect_filled(pins_r, Rounding::ZERO, Z900);
        ui.painter().hline(pins_r.x_range(), pins_r.bottom(), Stroke::new(1.0_f32, Z800));
        let mut p_ui = ui.new_child(egui::UiBuilder::new().max_rect(pins_r.shrink(8.0)));
        p_ui.horizontal(|ui| {
            ui.label(RichText::new("Mensagens fixadas").size(12.0).semibold().color(AMBER_300));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Fechar").clicked() {
                    st.pins_open = false;
                }
            });
        });
        if st.pins.is_empty() {
            p_ui.label(RichText::new("Nenhuma mensagem fixada nesta conversa.").size(11.5).color(Z400));
        } else {
            egui::ScrollArea::vertical().id_salt("dm_pins_scroll").max_height(76.0).show(&mut p_ui, |ui| {
                for pm in &st.pins {
                    ui.horizontal(|ui| {
                        let txt = if pm.body.is_empty() { "(mídia)" } else { pm.body.as_str() };
                        ui.add(egui::Label::new(RichText::new(format!("📌 {txt}")).size(11.5).color(Z300)).truncate());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Desafixar").clicked() {
                                it.pin = Some((peer_id.clone(), pm.id.clone(), false));
                            }
                        });
                    });
                }
            });
        }
    }

    let msgs_r = Rect::from_min_max(pos2(full.left(), full.top() + pins_h), pos2(full.right(), full.bottom() - bottom_h));
    let mut msgs_ui = ui.new_child(egui::UiBuilder::new().max_rect(msgs_r).layout(egui::Layout::top_down(egui::Align::Min)));
    if !st.messages_loaded {
        msgs_ui.add_space(48.0);
        msgs_ui.vertical_centered(|ui| ui.label(RichText::new("Carregando…").size(14.0).color(Z400)));
    } else if st.messages.is_empty() {
        let c = msgs_r.center();
        let av = Rect::from_center_size(pos2(c.x, c.y - 20.0), vec2(64.0, 64.0));
        paint_avatar(msgs_ui.painter(), av, avatars.get(&peer_id).copied(), &peer_name);
        msgs_ui.painter().text(
            pos2(c.x, av.bottom() + 20.0),
            Align2::CENTER_CENTER,
            format!("Diga oi para {peer_name}."),
            regular(14.0),
            Z400,
        );
    } else {
        let last_seen_mine_id = if st.read_receipts != Some(false) && st.seen_ts > 0 {
            st.messages
                .iter()
                .rev()
                .find(|m| !self_uid.is_empty() && m.sender_id == self_uid && m.created_at <= st.seen_ts)
                .map(|m| m.id.clone())
        } else {
            None
        };
        let older_ts = st.messages.first().map(|m| m.created_at);
        egui::ScrollArea::vertical()
            .id_salt(("dm_msgs_scroll", peer_id.clone()))
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(&mut msgs_ui, |ui| {
                let inner_w = msgs_r.width() - 24.0;
                ui.add_space(8.0);
                if st.has_more {
                    if let Some(ts) = older_ts {
                        ui.vertical_centered(|ui| {
                            let lbl = if st.loading_older { "Carregando..." } else { "Carregar anteriores" };
                            if ui.add_enabled(!st.loading_older, egui::Button::new(RichText::new(lbl).size(11.5).color(Z300)).fill(Z900)).clicked() {
                                it.load_older = Some((peer_id.clone(), ts));
                            }
                        });
                        ui.add_space(6.0);
                    }
                }
                let mut prev: Option<(&DmMessage, i64)> = None;
                for m in &st.messages {
                    let day = local_day(m.created_at, off);
                    let mine = !self_uid.is_empty() && m.sender_id == self_uid;
                    let new_day = prev.map_or(true, |(_, d)| d != day);
                    if new_day {
                        if prev.is_some() {
                            ui.add_space(16.0);
                        }
                        let g = ui.painter().layout_no_wrap(day_label(m.created_at, now, off), semibold(11.0), Z400);
                        let (r, _) = ui.allocate_exact_size(vec2(msgs_r.width(), g.size().y + 4.0), Sense::hover());
                        let pill = Rect::from_center_size(r.center(), vec2(g.size().x + 20.0, g.size().y + 4.0));
                        ui.painter().rect_filled(pill, Rounding::same(pill.height() / 2.0), Z900);
                        ui.painter().galley(pill.center() - g.size() / 2.0, g, Z400);
                        ui.add_space(4.0);
                    }
                    let grouped = !new_day
                        && prev.is_some_and(|(p, _)| {
                            (p.sender_id == m.sender_id) && m.created_at.saturating_sub(p.created_at) < GROUP_GAP_MS
                        });
                    ui.add_space(if grouped { 2.0 } else { 10.0 });
                    let show_seen = last_seen_mine_id.as_deref() == Some(m.id.as_str());
                    bubble(
                        ui,
                        m,
                        mine,
                        grouped,
                        show_seen,
                        inner_w,
                        off,
                        self_uid,
                        &peer_id,
                        editing.as_deref() == Some(m.id.as_str()),
                        msg_images,
                        &st.link_previews,
                        has_chat_adv,
                        it,
                    );
                    prev = Some((m, day));
                }
                ui.add_space(12.0);
            });
    }

    let mut y = msgs_r.bottom();
    if let Some(err) = st.error_msg.clone() {
        let r = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), err_h));
        ui.painter().text(pos2(r.left() + 16.0, r.center().y + 2.0), Align2::LEFT_CENTER, err, regular(12.0), Color32::from_rgb(248, 113, 113));
        y += err_h;
    }
    if !st.pending_attachments.is_empty() || st.uploading {
        let r = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), att_bar_h));
        ui.painter().rect_filled(r, Rounding::ZERO, Z900);
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0_f32, Z800));
        let mut au = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(12.0, 4.0))));
        let mut rm_att: Option<usize> = None;
        au.horizontal(|ui| {
            if st.uploading {
                ui.label(RichText::new("Enviando anexo...").size(11.0).color(EMERALD_400));
            }
            for (idx, a) in st.pending_attachments.iter().enumerate() {
                let tag = if a.view_once { format!("1x {}", a.name) } else { a.name.clone() };
                if ui.small_button(format!("{tag} ×")).clicked() {
                    rm_att = Some(idx);
                }
            }
        });
        if let Some(idx) = rm_att {
            st.pending_attachments.remove(idx);
        }
        y += att_bar_h;
    }
    if let Some((_, ref rsender, ref rsnippet)) = st.reply_to {
        let r = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), reply_bar_h));
        ui.painter().rect_filled(r, Rounding::ZERO, Z900);
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0_f32, Z800));
        let line = format!("Respondendo a {rsender}: {rsnippet}");
        let g = truncated(ui, &line, regular(11.5), Z300, r.width() - 48.0);
        ui.painter().galley(pos2(r.left() + 14.0, r.center().y - g.size().y / 2.0), g, Z300);
        let x = Rect::from_center_size(pos2(r.right() - 20.0, r.center().y), vec2(22.0, 22.0));
        let resp = ui.interact(x, ui.id().with("dm_cancel_reply"), Sense::click());
        svg_icon::paint(ui.painter(), "md_close", svg_icon::MD_CLOSE, x.center(), 14.0, Z400);
        if resp.clicked() {
            it.cancel_reply = true;
        }
        y += reply_bar_h;
    }
    if editing.is_some() {
        let r = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), edit_bar_h));
        ui.painter().rect_filled(r, Rounding::ZERO, Color32::from_rgba_unmultiplied(245, 158, 11, 26));
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(245, 158, 11, 77)));
        svg_icon::paint(ui.painter(), "md_edit", svg_icon::MD_EDIT, pos2(r.left() + 20.0, r.center().y), 16.0, AMBER_300);
        let g = ui.painter().layout_no_wrap("Editando mensagem".into(), semibold(12.0), AMBER_300);
        let gw = g.size().x;
        ui.painter().galley(pos2(r.left() + 36.0, r.center().y - g.size().y / 2.0), g, AMBER_300);
        ui.painter().text(
            pos2(r.left() + 36.0 + gw, r.center().y),
            Align2::LEFT_CENTER,
            " · Esc para cancelar · Enter para salvar",
            regular(12.0),
            Color32::from_rgba_unmultiplied(252, 211, 77, 153),
        );
        let x = Rect::from_center_size(pos2(r.right() - 20.0, r.center().y), vec2(24.0, 24.0));
        let resp = ui.interact(x, ui.id().with("dm_cancel_edit"), Sense::click());
        if resp.hovered() {
            ui.painter().circle_filled(x.center(), 12.0, Color32::from_rgba_unmultiplied(245, 158, 11, 51));
        }
        svg_icon::paint(ui.painter(), "md_close", svg_icon::MD_CLOSE, x.center(), 16.0, AMBER_300);
        if resp.on_hover_text("Cancelar edição").clicked() {
            it.cancel_edit = true;
        }
        y += edit_bar_h;
    }

    // Caixa: botoes esquerda (anexo + 1x), campo texto, enviar.
    let comp = Rect::from_min_max(pos2(full.left(), y), full.max);
    ui.painter().hline(comp.x_range(), comp.top(), Stroke::new(1.0_f32, Z800));
    let send_r = Rect::from_min_size(pos2(comp.right() - 8.0 - 40.0, comp.bottom() - 8.0 - 40.0), vec2(40.0, 40.0));
    let attach_r = Rect::from_min_size(pos2(comp.left() + 8.0, comp.bottom() - 8.0 - 34.0), vec2(28.0, 34.0));
    let aresp = ui.interact(attach_r, ui.id().with("dm_attach_btn"), Sense::click());
    ui.painter().rect_filled(attach_r, Rounding::same(8.0), if aresp.hovered() { Z800 } else { Z900 });
    ui.painter().text(attach_r.center(), Align2::CENTER_CENTER, "+", semibold(18.0), Z300);
    if aresp.on_hover_text("Anexar arquivo ou imagem").on_hover_cursor(CursorIcon::PointingHand).clicked() {
        it.pick_file = Some(peer_id.clone());
    }
    let mut left_field = attach_r.right() + 4.0;
    if has_chat_adv {
        let vo_r = Rect::from_min_size(pos2(left_field, comp.bottom() - 8.0 - 34.0), vec2(28.0, 34.0));
        let vresp = ui.interact(vo_r, ui.id().with("dm_vo_toggle"), Sense::click());
        let bg = if st.view_once_next { EMERALD_500 } else if vresp.hovered() { Z800 } else { Z900 };
        ui.painter().rect_filled(vo_r, Rounding::same(8.0), bg);
        ui.painter().text(vo_r.center(), Align2::CENTER_CENTER, "1x", semibold(11.0), if st.view_once_next { Color32::WHITE } else { Z400 });
        if vresp.on_hover_text("Próximo anexo será Visualização Única").on_hover_cursor(CursorIcon::PointingHand).clicked() {
            st.view_once_next = !st.view_once_next;
        }
        left_field = vo_r.right() + 4.0;
    }

    let field = Rect::from_min_max(pos2(left_field, comp.top() + 8.0), pos2(send_r.left() - 6.0, comp.bottom() - 8.0));
    let input_id = egui::Id::new(("dm_composer", peer_id.clone()));
    let focused = ui.memory(|m| m.has_focus(input_id));
    ui.painter().rect(field, Rounding::same(16.0), Z900, Stroke::new(1.0_f32, if focused { Z500 } else { Z700 }));

    let mut submit = false;
    if focused {
        ui.input_mut(|i| {
            if i.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                submit = true;
            }
            if editing.is_some() && i.consume_key(egui::Modifiers::NONE, egui::Key::Escape) {
                it.cancel_edit = true;
            }
        });
    }
    let text_r = field.shrink2(vec2(14.0, 8.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(text_r));
    egui::ScrollArea::vertical().id_salt(("dm_comp_scroll", peer_id.clone())).max_height(text_r.height()).show(&mut child, |ui| {
        ui.add(
            egui::TextEdit::multiline(&mut st.draft)
                .id(input_id)
                .frame(false)
                .font(regular(14.0))
                .text_color(Z50)
                .hint_text(RichText::new("Mensagem…").color(Z400))
                .desired_rows(1)
                .char_limit(2000)
                .desired_width(text_r.width()),
        );
    });

    let can_send = !st.draft.trim().is_empty() || (!st.pending_attachments.is_empty() && editing.is_none());
    let resp = ui.interact(send_r, ui.id().with("dm_send"), if can_send { Sense::click() } else { Sense::hover() });
    let alpha = if can_send { 1.0 } else { 0.4 };
    let fill = if resp.hovered() && can_send { Color32::from_rgb(228, 228, 231) } else { Z50 };
    ui.painter().circle_filled(send_r.center(), 20.0, fill.gamma_multiply(alpha));
    if editing.is_some() {
        svg_icon::paint(ui.painter(), "md_check", svg_icon::MD_CHECK, send_r.center(), 20.0, Z950.gamma_multiply(alpha));
    } else {
        svg_icon::paint(ui.painter(), "md_send", svg_icon::MD_SEND, send_r.center(), 20.0, Z950.gamma_multiply(alpha));
    }
    let clicked = resp.on_hover_text(if editing.is_some() { "Salvar" } else { "Enviar (Enter)" }).clicked();
    if (submit || clicked) && can_send {
        let text = st.draft.trim().to_string();
        if let Some(mid) = editing {
            it.edit = Some((peer_id.clone(), mid, text));
            st.editing_msg_id = None;
        } else {
            let reply_id = st.reply_to.take().map(|(id, _, _)| id);
            let imgs = std::mem::take(&mut st.pending_images);
            let atts = std::mem::take(&mut st.pending_attachments);
            it.send = Some((peer_id.clone(), text, reply_id, imgs, atts));
        }
        st.draft.clear();
        ui.memory_mut(|m| m.request_focus(input_id));
    }
}

#[allow(clippy::too_many_arguments)]
fn bubble(
    ui: &mut egui::Ui,
    m: &DmMessage,
    mine: bool,
    grouped: bool,
    show_seen: bool,
    inner_w: f32,
    off: i64,
    self_uid: &str,
    peer_id: &str,
    editing: bool,
    msg_images: &HashMap<String, (egui::TextureId, egui::Vec2)>,
    link_previews: &HashMap<String, Option<DmLinkPreview>>,
    has_chat_adv: bool,
    it: &mut Intent,
) {
    let max_w = inner_w * 0.82;
    let (text_col, time_col, fill) = if mine {
        (Z950, Color32::from_rgba_unmultiplied(22, 27, 34, 153), Z50)
    } else {
        (Z100, Z400, Z900)
    };
    let body = match m.kind.as_deref() {
        Some("gif") if m.body.is_empty() => "GIF".to_string(),
        Some("image") if m.body.is_empty() && m.images.is_empty() && m.attachments.is_empty() => "Imagem".to_string(),
        Some("call") if m.body.is_empty() => {
            if let Some(ref c) = m.call {
                match c.state.as_str() {
                    "ongoing" => "Chamada em andamento".to_string(),
                    "ringing" => {
                        if mine { "Você iniciou uma chamada".to_string() } else { "Chamada recebida".to_string() }
                    }
                    "missed" => "Chamada perdida".to_string(),
                    "declined" => "Chamada recusada".to_string(),
                    "cancelled" => {
                        if mine { "Você cancelou a chamada".to_string() } else { "Chamada cancelada".to_string() }
                    }
                    "ended" => {
                        let secs = c.duration_ms.unwrap_or(0) / 1000;
                        if secs > 0 {
                            format!("Chamada encerrada · {}:{:02}", secs / 60, secs % 60)
                        } else {
                            "Chamada encerrada".to_string()
                        }
                    }
                    _ => "Chamada".to_string(),
                }
            } else {
                "Chamada".to_string()
            }
        }
        _ => m.body.clone(),
    };
    if let Some(ref rep) = m.reply_to {
        let snip = if rep.text.is_empty() { "Mensagem".to_string() } else { rep.text.clone() };
        ui.horizontal(|ui| {
            if mine {
                ui.add_space((inner_w - max_w.min(260.0)).max(0.0));
            } else {
                ui.add_space(12.0);
            }
            ui.label(RichText::new(format!("↩ {snip}")).size(11.0).color(Z400));
        });
    }

    let mut md_style = crate::ui::chat_markdown::MdStyle::chat(14.0, text_col);
    if mine {
        md_style.link = Color32::from_rgb(37, 99, 235);
        md_style.muted = Color32::from_rgb(82, 82, 91);
        md_style.code_bg = Color32::from_rgb(228, 228, 231);
    }
    let md = crate::ui::chat_markdown::layout(ui, &body, &md_style, max_w - 24.0, false, None);
    let mut stamp = time_label(m.created_at, off);
    if m.edited_at.is_some() {
        stamp = format!("editada · {stamp}");
    }
    if m.pinned() {
        stamp = format!("📌 {stamp}");
    }
    let stamp_g = ui.painter().layout_no_wrap(stamp, regular(10.0), time_col);
    let bw = md.size().x.max(stamp_g.size().x).max(80.0) + 24.0;
    let bh = md.size().y + 2.0 + stamp_g.size().y + 12.0;
    let row_w = ui.available_width();
    let (row, resp) = ui.allocate_exact_size(vec2(row_w, bh), Sense::click());
    let x = if mine { row.left() + 12.0 + inner_w - bw } else { row.left() + 12.0 };
    let r = Rect::from_min_size(pos2(x, row.top()), vec2(bw, bh));
    let small = if grouped { 6.0 } else { 16.0 };
    let rounding = if mine {
        Rounding { nw: 16.0, ne: small, sw: 16.0, se: 16.0 }
    } else {
        Rounding { nw: small, ne: 16.0, sw: 16.0, se: 16.0 }
    };
    let stroke = if editing { Stroke::new(2.0_f32, Color32::from_rgb(245, 158, 11)) } else { Stroke::NONE };
    ui.painter().rect(r, rounding, fill, stroke);
    if let Some(url) = crate::ui::chat_markdown::paint(ui, pos2(r.left() + 12.0, r.top() + 6.0), &md, None, ("dm", &m.id)) {
        crate::ui::external_link::request(&url);
    }
    ui.painter().galley(pos2(r.right() - 12.0 - stamp_g.size().x, r.bottom() - 6.0 - stamp_g.size().y), stamp_g, time_col);

    // Imagens / GIF / Anexos fora da bolha de texto
    for img_url in m.images.iter().chain(m.url.iter()) {
        if let Some(&(tid, sz)) = msg_images.get(img_url) {
            let scale = (max_w.min(260.0) / sz.x.max(1.0)).min(220.0 / sz.y.max(1.0)).min(1.0);
            let dsz = sz * scale;
            ui.horizontal(|ui| {
                ui.add_space(if mine { (12.0 + inner_w - dsz.x).max(12.0) } else { 12.0 });
                let (ir, iresp) = ui.allocate_exact_size(dsz, Sense::click());
                ui.painter().image(tid, ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                if iresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    if has_chat_adv {
                        it.open_lightbox = Some(img_url.clone());
                    } else {
                        crate::ui::external_link::request(img_url);
                    }
                }
            });
        }
    }
    for att in &m.attachments {
        ui.horizontal(|ui| {
            ui.add_space(if mine { (inner_w - 220.0).max(12.0) } else { 12.0 });
            if att.view_once {
                let lbl = if att.viewed {
                    format!("🔒 {} (já aberta)", att.name)
                } else {
                    format!("👁 Abrir mídia única 1x ({})", att.name)
                };
                if ui.add_enabled(!att.viewed && has_chat_adv, egui::Button::new(RichText::new(lbl).size(11.5).color(Z100)).fill(Z900)).clicked() {
                    it.open_view_once = Some((att.id.clone(), att.name.clone(), att.watermark));
                }
            } else if let Some(&(tid, sz)) = msg_images.get(&att.url) {
                let scale = (max_w.min(240.0) / sz.x.max(1.0)).min(180.0 / sz.y.max(1.0)).min(1.0);
                let dsz = sz * scale;
                let (ir, iresp) = ui.allocate_exact_size(dsz, Sense::click());
                ui.painter().image(tid, ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                if iresp.clicked() && has_chat_adv {
                    it.open_lightbox = Some(att.url.clone());
                }
            } else if ui.small_button(format!("📎 {}", att.name)).clicked() && !att.url.is_empty() {
                crate::ui::external_link::request(&att.url);
            }
        });
    }
    if let Some(u) = first_http_url(&m.body) {
        if let Some(Some(pv)) = link_previews.get(&u) {
            ui.horizontal(|ui| {
                ui.add_space(if mine { (inner_w - max_w.min(260.0)).max(12.0) } else { 12.0 });
                egui::Frame::none().fill(Z900).stroke(Stroke::new(1.0_f32, Z800)).rounding(Rounding::same(8.0)).inner_margin(egui::Margin::same(8.0)).show(ui, |ui| {
                    ui.set_max_width(max_w.min(250.0));
                    if let Some(ref t) = pv.title {
                        ui.label(RichText::new(t).size(12.0).semibold().color(Z100));
                    }
                    if let Some(ref d) = pv.description {
                        ui.label(RichText::new(d).size(11.0).color(Z400));
                    }
                });
            });
        }
    }
    if show_seen {
        ui.horizontal(|ui| {
            ui.add_space((12.0 + inner_w - 40.0).max(12.0));
            ui.label(RichText::new("Visto").size(10.5).color(EMERALD_400));
        });
    }

    // Reacoes embaixo da bolha.
    if !m.reactions.is_empty() {
        ui.add_space(4.0);
        let chips: Vec<(String, usize, bool)> = m.reactions.iter().map(|r| (r.emoji.clone(), r.count(), r.has(self_uid))).collect();
        let total_w: f32 = chips.len() as f32 * 52.0;
        let (cr, _) = ui.allocate_exact_size(vec2(row_w, 24.0), Sense::hover());
        let mut cx = if mine { cr.left() + 12.0 + inner_w - total_w } else { cr.left() + 12.0 };
        for (emoji, count, me) in chips {
            let label = format!("{emoji} {count}");
            let g = ui.painter().layout_no_wrap(label, regular(12.0), Z300);
            let cw = g.size().x + 16.0;
            let chip = Rect::from_min_size(pos2(cx, cr.top()), vec2(cw, 24.0));
            let cresp = ui.interact(chip, ui.id().with(("dm_rx", &m.id, &emoji)), Sense::click());
            let (bg, border) = if me {
                (Color32::from_rgba_unmultiplied(16, 185, 129, 38), Color32::from_rgba_unmultiplied(16, 185, 129, 153))
            } else {
                (Z900, Z800)
            };
            ui.painter().rect(chip, Rounding::same(12.0), bg, Stroke::new(1.0_f32, border));
            ui.painter().galley(chip.center() - g.size() / 2.0, g, Z300);
            if cresp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                it.react = Some((peer_id.to_string(), m.id.clone(), emoji.clone(), !me));
            }
            cx += cw + 4.0;
        }
    }

    // Menu da mensagem (botao direito), como as acoes da bolha no site.
    resp.context_menu(|ui| {
        ui.set_min_width(180.0);
        ui.label(RichText::new("Reagir").size(11.0).color(Z400));
        ui.horizontal(|ui| {
            for em in QUICK_REACTIONS {
                let on = m.reactions.iter().any(|r| r.emoji == em && r.has(self_uid));
                if ui.selectable_label(on, RichText::new(em).size(16.0)).clicked() {
                    it.react = Some((peer_id.to_string(), m.id.clone(), em.to_string(), !on));
                    ui.close_menu();
                }
            }
        });
        ui.separator();
        if ui.button("Responder").clicked() {
            let snip: String = if m.body.is_empty() { "(mídia)".into() } else { m.body.chars().take(60).collect() };
            it.start_reply = Some((m.id.clone(), m.sender_name.clone(), snip));
            ui.close_menu();
        }
        if ui.button(if m.pinned() { "Desafixar" } else { "Fixar mensagem" }).clicked() {
            it.pin = Some((peer_id.to_string(), m.id.clone(), !m.pinned()));
            ui.close_menu();
        }
        if !m.body.is_empty() && ui.button("Copiar texto").clicked() {
            ui.ctx().copy_text(m.body.clone());
            ui.close_menu();
        }
        if mine {
            if m.kind.as_deref().unwrap_or("text") == "text" && ui.button("Editar").clicked() {
                it.start_edit = Some((m.id.clone(), m.body.clone()));
                ui.close_menu();
            }
            if ui.button(RichText::new("Apagar").color(Color32::from_rgb(248, 113, 113))).clicked() {
                it.delete = Some((peer_id.to_string(), m.id.clone()));
                ui.close_menu();
            }
        }
    });
}

/// O popover de configuracoes: o interruptor de "Confirmacoes de leitura" e "Quem pode te
/// mandar mensagem" (Todos / So amigos), salvos na hora como no site.
fn render_settings(ui: &mut egui::Ui, st: &DmCallState, it: &mut Intent) {
    let receipts = st.read_receipts.unwrap_or(true);
    let allow = st.allow_from.clone().unwrap_or_else(|| "everyone".to_string());
    let loaded = st.read_receipts.is_some();
    ui.spacing_mut().item_spacing.y = 0.0;

    // Linha do interruptor: `flex items-start gap-3 rounded-lg p-2 hover:bg-zinc-900`
    let w = ui.available_width();
    let hint = "Mostra quando você viu uma mensagem. Desligado, você também não vê quando leem as suas.";
    let hint_g = ui.fonts(|f| f.layout(hint.to_string(), regular(12.0), Z400, w - 16.0 - 36.0 - 12.0));
    let row_h = 16.0 + 20.0 + 2.0 + hint_g.size().y;
    let (row, resp) = ui.allocate_exact_size(vec2(w, row_h), if loaded { Sense::click() } else { Sense::hover() });
    if resp.hovered() {
        ui.painter().rect_filled(row, Rounding::same(8.0), Z900);
    }
    ui.painter().text(pos2(row.left() + 8.0, row.top() + 8.0), Align2::LEFT_TOP, "Confirmações de leitura", semibold(14.0), Z100);
    ui.painter().galley(pos2(row.left() + 8.0, row.top() + 30.0), hint_g, Z400);
    let sw = Rect::from_min_size(pos2(row.right() - 8.0 - 36.0, row.top() + 10.0), vec2(36.0, 20.0));
    ui.painter().rect_filled(sw, Rounding::same(10.0), if receipts { EMERALD_500 } else { Z700 });
    let knob_x = if receipts { sw.right() - 10.0 } else { sw.left() + 10.0 };
    ui.painter().circle_filled(pos2(knob_x, sw.center().y), 8.0, Color32::WHITE);
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        it.save_settings = Some((!receipts, allow.clone()));
    }

    // `mt-1 border-t px-2 pb-1 pt-2`
    ui.add_space(4.0);
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, Z800));
    ui.add_space(8.0);
    egui::Frame::none().inner_margin(egui::Margin { left: 8.0, right: 8.0, top: 0.0, bottom: 4.0 }).show(ui, |ui| {
        ui.label(RichText::new("Quem pode te mandar mensagem").size(14.0).semibold().color(Z100));
        ui.add_space(2.0);
        ui.add(egui::Label::new(RichText::new("Quem já te escreveu continua podendo escrever.").size(12.0).color(Z400)).wrap());
        ui.add_space(8.0);
        let bw = (ui.available_width() - 6.0) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for (key, label) in [("everyone", "Todos"), ("friends", "Só amigos")] {
                let on = allow == key;
                let (r, resp) = ui.allocate_exact_size(vec2(bw, 30.0), if loaded { Sense::click() } else { Sense::hover() });
                let (fill, border, fg) = if on {
                    (Z50, Z50, Z950)
                } else if resp.hovered() {
                    (Z900, Z700, Z300)
                } else {
                    (Color32::TRANSPARENT, Z700, Z300)
                };
                ui.painter().rect(r, Rounding::same(8.0), fill, Stroke::new(1.0_f32, border));
                ui.painter().text(r.center(), Align2::CENTER_CENTER, label, semibold(12.0), fg);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() && !on {
                    it.save_settings = Some((receipts, key.to_string()));
                }
            }
        });
    });
}

/// A chamada tocando (`CallHost` do site): fundo `bg-black/50`, cartao `max-w-sm rounded-2xl
/// border-zinc-700 bg-zinc-900`, foto 80, nome `text-lg font-semibold`, e embaixo o motivo da
/// recusa (Enter recusa) com "Recusar" e "Atender" — ou "Cancelar" para quem esta ligando.
pub fn render_call_overlay(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_MENSAGENS) {
        return;
    }
    let Some(call) = app.dm_mod.as_ref().and_then(|s| s.active_call.clone()) else {
        render_call_notice(app, ctx);
        return;
    };
    let Some(tok) = app.config.account_token.clone() else {
        return;
    };
    if call.incoming && call.status == "ringing" {
        if let Some(ref mut st) = app.dm_mod {
            let due = st.last_ring_chime.is_none_or(|t| t.elapsed() >= Duration::from_secs(3));
            if due {
                st.last_ring_chime = Some(Instant::now());
                #[cfg(target_os = "windows")]
                unsafe {
                    extern "system" {
                        fn MessageBeep(u_type: u32) -> i32;
                    }
                    MessageBeep(0x00000040);
                }
            }
        }
    }
    let avatar = app.resolve_and_load_avatar(call.peer_avatar.as_deref());
    let mut act: Option<(&'static str, Option<String>)> = None;

    let render_card_body = |ui: &mut egui::Ui,
                            card_w: f32,
                            st: &mut DmCallState,
                            act: &mut Option<(&'static str, Option<String>)>,
                            drag_vp: Option<&egui::Context>| {
        ui.set_width(card_w);
        ui.spacing_mut().item_spacing.y = 0.0;
        // Area superior arrastavel quando em janela OS flutuante
        ui.add_space(28.0);
        let top_resp = ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(80.0, 80.0), Sense::hover());
            let alpha = if call.incoming {
                let t = ui.input(|i| i.time);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
                0.75 + 0.25 * ((t * std::f64::consts::PI).cos() as f32).abs()
            } else {
                1.0
            };
            if let Some(t) = avatar {
                ui.painter().add(egui::Shape::circle_filled(r.center(), 40.0, Z800));
                crate::ui::icons::paint_circular_avatar(ui.painter(), r, t, Stroke::NONE);
                if alpha < 1.0 {
                    ui.painter().circle_filled(r.center(), 40.0, Z900.gamma_multiply(1.0 - alpha));
                }
            } else {
                paint_avatar(ui.painter(), r, None, &call.peer_name);
            }
            ui.add_space(12.0);
            ui.add(egui::Label::new(RichText::new(&call.peer_name).size(18.0).semibold().color(Z100)).truncate());
            ui.label(
                RichText::new(if call.incoming { "está te ligando…" } else { "chamando…" })
                    .size(14.0)
                    .color(Z400),
            );
        });
        if let Some(vctx) = drag_vp {
            let drag = ui.interact(top_resp.response.rect, egui::Id::new("golive_call_vp_drag"), Sense::drag());
            if drag.drag_started() {
                vctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }
        ui.add_space(20.0);
        let y = ui.cursor().top();
        ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, Z800));
        egui::Frame::none().inner_margin(egui::Margin::same(12.0)).show(ui, |ui| {
            ui.set_width(card_w - 24.0);
            let full_w = ui.available_width();
            let big_button = |ui: &mut egui::Ui, label: &str, icon: (&'static str, &[&str]), fill: Color32, hover: Color32, fg: Color32, bw: f32| {
                let (r, resp) = ui.allocate_exact_size(vec2(bw, 44.0), Sense::click());
                ui.painter().rect_filled(r, Rounding::same(12.0), if resp.hovered() { hover } else { fill });
                let g = ui.painter().layout_no_wrap(label.to_string(), semibold(16.0), fg);
                let total = 20.0 + 8.0 + g.size().x;
                let x0 = r.center().x - total / 2.0;
                svg_icon::paint(ui.painter(), icon.0, icon.1, pos2(x0 + 10.0, r.center().y), 20.0, fg);
                ui.painter().galley(pos2(x0 + 28.0, r.center().y - g.size().y / 2.0), g, fg);
                resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
            };
            if call.incoming {
                let id = egui::Id::new("golive_call_reason");
                let focused = ui.memory(|m| m.has_focus(id));
                if focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
                    *act = Some(("decline", Some(st.decline_note.trim().to_string())));
                }
                egui::Frame::none()
                    .fill(Z950)
                    .stroke(Stroke::new(1.0_f32, if focused { Z500 } else { Z700 }))
                    .rounding(Rounding::same(12.0))
                    .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut st.decline_note)
                                .id(id)
                                .frame(false)
                                .desired_rows(2)
                                .char_limit(500)
                                .font(regular(14.0))
                                .text_color(Z100)
                                .hint_text(RichText::new("Motivo da recusa (opcional)").color(Z500))
                                .desired_width(full_w - 24.0),
                        );
                    });
                ui.add_space(8.0);
                let bw = (full_w - 8.0) / 2.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if big_button(ui, "Recusar", ("md_call_end", svg_icon::MD_CALL_END), Z800, Z700, Color32::from_rgb(228, 228, 231), bw) {
                        *act = Some(("decline", Some(st.decline_note.trim().to_string())));
                    }
                    if big_button(ui, "Atender", ("md_call", svg_icon::MD_CALL), EMERALD, EMERALD_500, Color32::WHITE, bw) {
                        *act = Some(("accept", None));
                    }
                });
            } else if big_button(
                ui,
                "Cancelar",
                ("md_call_end", svg_icon::MD_CALL_END),
                Color32::from_rgb(220, 38, 38),
                Color32::from_rgb(239, 68, 68),
                Color32::WHITE,
                full_w,
            ) {
                *act = Some(("cancel", None));
            }
        });
    };

    let pop_w = 384.0_f32;
    let pop_h = if call.incoming { 332.0_f32 } else { 264.0_f32 };
    let vp_id = egui::ViewportId::from_hash_of("golive_call_popup_viewport");
    let builder = egui::ViewportBuilder::default()
        .with_title(format!("Go Live - Lite • {}", call.peer_name))
        .with_inner_size([pop_w, pop_h])
        .with_resizable(false)
        .with_decorations(false)
        .with_always_on_top()
        .with_icon(std::sync::Arc::new(crate::ui::app_icon::build_window_icon()));

    ctx.show_viewport_immediate(vp_id, builder, |vp_ctx, class| {
        if vp_ctx.input(|i| i.viewport().close_requested()) {
            act = Some((if call.incoming { "decline" } else { "cancel" }, None));
        }
        if class == egui::ViewportClass::Embedded {
            let screen = vp_ctx.screen_rect();
            egui::Area::new(egui::Id::new("golive_call_backdrop"))
                .order(egui::Order::Debug)
                .fixed_pos(screen.min)
                .show(vp_ctx, |ui| {
                    let (r, _) = ui.allocate_exact_size(screen.size(), Sense::click());
                    ui.painter().rect_filled(r, Rounding::ZERO, Color32::from_black_alpha(128));
                });
            let w = (screen.width() - 32.0).min(pop_w);
            egui::Area::new(egui::Id::new("golive_call_card"))
                .order(egui::Order::Debug)
                .pivot(Align2::CENTER_CENTER)
                .fixed_pos(screen.center())
                .show(vp_ctx, |ui| {
                    egui::Frame::none()
                        .fill(Z900)
                        .stroke(Stroke::new(1.0_f32, Z700))
                        .rounding(Rounding::same(16.0))
                        .shadow(egui::epaint::Shadow { offset: vec2(0.0, 25.0), blur: 50.0, spread: -12.0, color: Color32::from_black_alpha(110) })
                        .show(ui, |ui| {
                            if let Some(st) = app.dm_mod.as_mut() {
                                render_card_body(ui, w, st, &mut act, None);
                            }
                        });
                });
        } else {
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::none()
                        .fill(Z900)
                        .stroke(Stroke::new(1.5_f32, Z700))
                        .rounding(Rounding::same(14.0)),
                )
                .show(vp_ctx, |ui| {
                    if let Some(st) = app.dm_mod.as_mut() {
                        render_card_body(ui, ui.available_width(), st, &mut act, Some(vp_ctx));
                    }
                });
        }
    });

    if let (Some((verb, note)), Some(st)) = (act, app.dm_mod.as_mut()) {
        if verb == "decline" {
            st.decline_note.clear();
        }
        if verb == "accept" {
            app.window_hidden = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        spawn_call_action(call.call_id, verb, note, tok, st.tx.clone(), ctx.clone());
    }
    let _ = (BG_SURFACE, RED, TEXT_PRIMARY);
}

/// O aviso do fim da chamada (`rounded-xl border-zinc-700 bg-zinc-900 px-4 py-2.5 text-sm`):
/// "Chamada recusada.", "Ninguém atendeu."... Some sozinho em 5 s ou com um clique.
fn render_call_notice(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    let Some(st) = app.dm_mod.as_mut() else { return };
    let Some(msg) = st.status_msg.clone() else { return };
    let id = egui::Id::new("golive_call_notice_since");
    let now = ctx.input(|i| i.time);
    let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    if now - since > 5.0 {
        st.status_msg = None;
        ctx.data_mut(|d| d.remove::<f64>(id));
        return;
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(500));
    let screen = ctx.screen_rect();
    let resp = egui::Area::new(egui::Id::new("golive_call_notice"))
        .order(egui::Order::Debug)
        .pivot(Align2::CENTER_TOP)
        .fixed_pos(pos2(screen.center().x, screen.top() + 72.0))
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(Z900)
                .stroke(Stroke::new(1.0_f32, Z700))
                .rounding(Rounding::same(12.0))
                .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                .show(ui, |ui| {
                    ui.set_max_width(352.0);
                    ui.label(RichText::new(&msg).size(14.0).color(Z300));
                })
                .response
                .interact(Sense::click())
        })
        .inner;
    if resp.clicked() {
        st.status_msg = None;
        ctx.data_mut(|d| d.remove::<f64>(id));
    }
}
