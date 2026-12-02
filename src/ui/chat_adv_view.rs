//! Estado e modais de UI da modificacao "Chat Avancado" (`mod_chat_avancado`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

use egui::{Color32, RichText, Rounding, Stroke, Vec2};

use crate::app::GoLiveLiteApp;
use crate::net::chat_adv::{
    custom_emoji_url, fetch_custom_emojis, fetch_gifs, fetch_view_once_status, guess_mime_type,
    is_blocked_filename, is_view_once_mime, open_view_once, upload_and_send_room_media,
    CustomEmojiSet, GifResult, PendingUploadItem, ViewOnceOpened, ViewOnceStatus,
};
use crate::net::protocol::ChatReplyTo;
use crate::ui::theme::{
    BG_ELEVATED, BG_SURFACE, BG_TILE, BORDER_SUBTLE, EMERALD, EMERALD_BRIGHT,
    TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};

pub const UNICODE_EMOJI_GROUPS: &[(&str, &[(&str, &str)])] = &[
    ("Rostos", &[
        ("sorriso", "😄"), ("riso", "😂"), ("chorando_rindo", "🤣"), ("feliz", "😊"),
        ("piscada", "😉"), ("apaixonado", "😍"), ("beijo", "😘"), ("pensando", "🤔"),
        ("oculos", "😎"), ("triste", "😢"), ("chorando", "😭"), ("bravo", "😡"),
        ("chocado", "😱"), ("envergonhado", "😳"), ("dormindo", "😴"), ("festa_rosto", "🥳"),
    ]),
    ("Gestos e Símbolos", &[
        ("joinha", "👍"), ("negativo", "👎"), ("palmas", "👏"), ("maos", "🙌"),
        ("orando", "🙏"), ("forca", "💪"), ("fogo", "🔥"), ("coracao", "❤️"),
        ("coracao_roxo", "💜"), ("estrela", "⭐"), ("brilho", "✨"), ("cem", "💯"),
        ("festa", "🎉"), ("fogos", "🎆"), ("olhos", "👀"), ("caveira", "💀"),
    ]),
    ("Mídia & Objetos", &[
        ("musica", "🎵"), ("microfone", "🎤"), ("fone", "🎧"), ("controle", "🎮"),
        ("tv", "📺"), ("camera", "📷"), ("cafe", "☕"), ("cerveja", "🍺"),
        ("pizza", "🍕"), ("trofeu", "🏆"), ("foguete", "🚀"), ("check", "✅"),
    ]),
];

pub struct AnimatedGifEntry {
    pub frames: Vec<(egui::TextureHandle, u16)>,
    pub started_at: Instant,
}

#[derive(Debug, Clone)]
pub struct PendingFileEntry {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub view_once: bool,
    pub watermark: bool,
}

#[allow(dead_code)]
pub struct ActiveViewOnceViewer {
    pub id: String,
    pub title: String,
    pub mime: String,
    pub watermark: bool,
    pub watermark_label: String,
    pub texture: Option<egui::TextureHandle>,
    pub anim_frames: Vec<(egui::TextureHandle, u16)>,
    pub anim_started: Instant,
    pub audio_pcm: Option<(u32, Vec<f32>)>,
    pub audio_stop: Option<Arc<AtomicBool>>,
    pub raw_notice: Option<String>,
    pub error: Option<String>,
}

impl Drop for ActiveViewOnceViewer {
    fn drop(&mut self) {
        if let Some(ref f) = self.audio_stop {
            f.store(true, Ordering::Release);
        }
    }
}

pub enum ChatAdvEvent {
    FilesPicked(Vec<PendingFileEntry>),
    GifsLoaded {
        query: String,
        res: Result<Vec<GifResult>, String>,
    },
    GifAnimLoaded {
        url: String,
        frames: Vec<(u32, u32, u16, Vec<u8>)>,
    },
    EmojisLoaded {
        room: String,
        res: Result<CustomEmojiSet, String>,
    },
    MediaSent(Result<(), String>),
    PhotoCaptureFailed(String),
    PhotoPreviewError(String),
    ViewOnceStatusLoaded(String, Result<ViewOnceStatus, String>),
    ViewOnceOpenedRes {
        id: String,
        title: String,
        watermark_label: String,
        res: Result<ViewOnceOpened, String>,
    },
}

pub struct ChatAdvState {
    pub search_open: bool,
    pub search_query: String,
    pub gif_picker_open: bool,
    pub gif_query: String,
    pub gif_last_sent_query: String,
    pub gif_query_changed_at: Option<Instant>,
    pub gif_loading: bool,
    pub gif_error: Option<String>,
    pub gif_results: Vec<GifResult>,
    pub anim_gifs: HashMap<String, AnimatedGifEntry>,
    pub anim_lru: VecDeque<String>,
    pub anim_in_flight: HashSet<String>,
    pub emoji_picker_open: bool,
    pub emoji_tab_unicode: bool,
    pub emoji_query: String,
    pub emoji_loading: bool,
    pub emoji_loaded_room: Option<String>,
    pub emoji_set: Option<CustomEmojiSet>,
    pub pending_files: Vec<PendingFileEntry>,
    pub uploading: bool,
    pub upload_error: Option<String>,
    pub upload_status: Option<String>,
    pub vo_statuses: HashMap<String, ViewOnceStatus>,
    pub vo_fetching: HashSet<String>,
    pub vo_viewer: Option<ActiveViewOnceViewer>,
    pub lightbox_url: Option<String>,
    pub photo_modal_open: bool,
    pub photo_preview_tex: Option<egui::TextureHandle>,
    pub photo_latest_rgba: Arc<std::sync::Mutex<Option<(u32, u32, Vec<u8>)>>>,
    pub photo_stop: Option<Arc<AtomicBool>>,
    pub photo_err: Option<String>,
    picking_files: bool,
    tx: mpsc::UnboundedSender<ChatAdvEvent>,
    rx: mpsc::UnboundedReceiver<ChatAdvEvent>,
}

impl Drop for ChatAdvState {
    fn drop(&mut self) {
        if let Some(stop) = self.photo_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

impl ChatAdvState {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            search_open: false,
            search_query: String::new(),
            gif_picker_open: false,
            gif_query: String::new(),
            gif_last_sent_query: "__init__".to_string(),
            gif_query_changed_at: None,
            gif_loading: false,
            gif_error: None,
            gif_results: Vec::new(),
            anim_gifs: HashMap::new(),
            anim_lru: VecDeque::new(),
            anim_in_flight: HashSet::new(),
            emoji_picker_open: false,
            emoji_tab_unicode: false,
            emoji_query: String::new(),
            emoji_loading: false,
            emoji_loaded_room: None,
            emoji_set: None,
            pending_files: Vec::new(),
            uploading: false,
            upload_error: None,
            upload_status: None,
            vo_statuses: HashMap::new(),
            vo_fetching: HashSet::new(),
            vo_viewer: None,
            lightbox_url: None,
            photo_modal_open: false,
            photo_preview_tex: None,
            photo_latest_rgba: Arc::new(std::sync::Mutex::new(None)),
            photo_stop: None,
            photo_err: None,
            picking_files: false,
            tx,
            rx,
        }
    }

    pub fn close_photo_modal(&mut self) {
        self.photo_modal_open = false;
        self.photo_preview_tex = None;
        self.photo_err = None;
        if let Some(stop) = self.photo_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Ok(mut g) = self.photo_latest_rgba.lock() {
            *g = None;
        }
    }

    pub fn reset_room(&mut self) {
        self.search_open = false;
        self.search_query.clear();
        self.gif_picker_open = false;
        self.emoji_picker_open = false;
        self.emoji_loaded_room = None;
        self.emoji_set = None;
        self.pending_files.clear();
        self.uploading = false;
        self.upload_error = None;
        self.upload_status = None;
        self.vo_statuses.clear();
        self.vo_fetching.clear();
        self.vo_viewer = None;
        self.lightbox_url = None;
        self.close_photo_modal();
    }

    pub fn start_pick_files(&mut self, ctx: &egui::Context) {
        self.start_pick_files_filtered("Anexar arquivo no chat", "Todos os arquivos", "*.*", ctx);
    }

    pub fn start_pick_files_filtered(
        &mut self,
        title: &'static str,
        filter_label: &'static str,
        filter_pattern: &'static str,
        ctx: &egui::Context,
    ) {
        if self.picking_files || self.uploading {
            return;
        }
        self.picking_files = true;
        self.upload_error = None;
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();
        std::thread::Builder::new()
            .name("golive-chat-pick".into())
            .spawn(move || {
                let paths = crate::ui::file_pick::pick_files_with_filter_blocking(
                    title,
                    filter_label,
                    filter_pattern,
                );
                let mut entries = Vec::new();
                for path in paths {
                    let name = path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("arquivo")
                        .to_string();
                    if is_blocked_filename(&name) {
                        continue;
                    }
                    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    let mime = guess_mime_type(&path).to_string();
                    entries.push(PendingFileEntry {
                        path,
                        name,
                        size,
                        mime,
                        view_once: false,
                        watermark: true,
                    });
                }
                let _ = tx.send(ChatAdvEvent::FilesPicked(entries));
                ctx_c.request_repaint();
            })
            .ok();
    }

    pub fn attach_captured_photo_rgba(&mut self, w: u32, h: u32, rgba: &[u8], ctx: &egui::Context) {
        if self.uploading || self.pending_files.len() >= 5 {
            return;
        }
        match crate::media::image_decode::encode_rgba_to_png(w, h, rgba) {
            Ok(png) => {
                let path = std::env::temp_dir().join(format!(
                    "golive-foto-{}.png",
                    crate::net::signaling::now_epoch_ms()
                ));
                match std::fs::write(&path, &png) {
                    Ok(()) => {
                        let name = path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("foto.png")
                            .to_string();
                        self.pending_files.push(PendingFileEntry {
                            path,
                            name,
                            size: png.len() as u64,
                            mime: "image/png".to_string(),
                            view_once: false,
                            watermark: true,
                        });
                        self.upload_error = None;
                        self.upload_status = None;
                        ctx.request_repaint();
                    }
                    Err(e) => {
                        self.upload_error = Some(format!("Falha ao salvar foto: {e}"));
                    }
                }
            }
            Err(e) => {
                self.upload_error = Some(format!("Falha ao codificar foto: {e}"));
            }
        }
    }

    pub fn start_capture_photo_async(&mut self, device_index: usize, ctx: &egui::Context) {
        if self.picking_files || self.uploading {
            return;
        }
        self.picking_files = true;
        self.upload_error = None;
        self.upload_status = Some("Capturando foto da câmera...".to_string());
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();
        std::thread::Builder::new()
            .name("golive-chat-photo".into())
            .spawn(move || {
                match crate::media::camera_capture::capture_photo_rgba(device_index) {
                    Ok((w, h, rgba)) => {
                        if let Ok(png) = crate::media::image_decode::encode_rgba_to_png(w, h, &rgba) {
                            let path = std::env::temp_dir().join(format!(
                                "golive-foto-{}.png",
                                crate::net::signaling::now_epoch_ms()
                            ));
                            if std::fs::write(&path, &png).is_ok() {
                                let name = path
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("foto.png")
                                    .to_string();
                                let _ = tx.send(ChatAdvEvent::FilesPicked(vec![PendingFileEntry {
                                    path,
                                    name,
                                    size: png.len() as u64,
                                    mime: "image/png".to_string(),
                                    view_once: false,
                                    watermark: true,
                                }]));
                                ctx_c.request_repaint();
                                return;
                            }
                        }
                        let _ = tx.send(ChatAdvEvent::PhotoCaptureFailed(
                            "Falha ao salvar foto capturada.".to_string(),
                        ));
                    }
                    Err(e) => {
                        let _ = tx.send(ChatAdvEvent::PhotoCaptureFailed(e));
                    }
                }
                ctx_c.request_repaint();
            })
            .ok();
    }

    /// Abre o modal central de pré-visualização da câmera antes de anexar a foto ao chat.
    pub fn open_photo_modal(
        &mut self,
        camera_already_active: bool,
        device_index: usize,
        ctx: &egui::Context,
    ) {
        self.close_photo_modal();
        self.upload_error = None;
        self.upload_status = None;
        self.photo_modal_open = true;

        if camera_already_active {
            ctx.request_repaint();
            return;
        }

        let stop = Arc::new(AtomicBool::new(false));
        self.photo_stop = Some(stop.clone());
        let latest = self.photo_latest_rgba.clone();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();

        std::thread::Builder::new()
            .name("golive-chat-photo-preview".into())
            .spawn(move || {
                let mut cap = crate::media::camera_capture::CameraCapturer::new_with_index(device_index);
                if !cap.is_hardware() {
                    let _ = tx.send(ChatAdvEvent::PhotoPreviewError(
                        "Nenhuma câmera física detectada no dispositivo.".to_string(),
                    ));
                    ctx_c.request_repaint();
                    return;
                }
                while !stop.load(Ordering::Relaxed) {
                    let frame = cap.capture_frame(640, 360);
                    if frame.len() == 640 * 360 * 4 {
                        if let Ok(mut g) = latest.lock() {
                            *g = Some((640, 360, frame.to_vec()));
                        }
                        ctx_c.request_repaint();
                    }
                    std::thread::sleep(Duration::from_millis(45));
                }
            })
            .ok();
        ctx.request_repaint();
    }

    pub fn try_paste_clipboard(&mut self, ctx: &egui::Context) -> bool {
        if self.uploading {
            return false;
        }
        let paths = read_clipboard_image_or_files();
        if paths.is_empty() {
            return false;
        }
        let mut added = false;
        for path in paths {
            if self.pending_files.len() >= 10 {
                break;
            }
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("imagem.png")
                .to_string();
            if is_blocked_filename(&name) {
                continue;
            }
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            if size == 0 {
                continue;
            }
            let mime = guess_mime_type(&path).to_string();
            self.pending_files.push(PendingFileEntry {
                path,
                name,
                size,
                mime,
                view_once: false,
                watermark: true,
            });
            added = true;
        }
        if added {
            self.upload_error = None;
            self.upload_status = None;
            ctx.request_repaint();
        }
        added
    }

    pub fn trigger_gif_search_if_due(&mut self, ctx: &egui::Context) {
        if !self.gif_picker_open {
            return;
        }
        let q = self.gif_query.trim().to_string();
        let due_debounce = self
            .gif_query_changed_at
            .is_some_and(|at| at.elapsed() >= Duration::from_millis(320));
        let first_open = self.gif_last_sent_query == "__init__";
        if (first_open || (due_debounce && q != self.gif_last_sent_query)) && !self.gif_loading {
            self.gif_query_changed_at = None;
            self.gif_last_sent_query = q.clone();
            self.gif_loading = true;
            self.gif_error = None;
            let tx = self.tx.clone();
            let ctx_c = ctx.clone();
            std::thread::Builder::new()
                .name("golive-gif-search".into())
                .spawn(move || {
                    let res = fetch_gifs(&q);
                    let _ = tx.send(ChatAdvEvent::GifsLoaded { query: q, res });
                    ctx_c.request_repaint();
                })
                .ok();
        }
    }

    pub fn ensure_emojis_loaded(&mut self, token: Option<&str>, room: &str, ctx: &egui::Context) {
        if !self.emoji_picker_open || self.emoji_loading {
            return;
        }
        if self.emoji_loaded_room.as_deref() == Some(room) && self.emoji_set.is_some() {
            return;
        }
        let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty()) else {
            return;
        };
        let tok_s = tok.to_string();
        let room_s = room.to_string();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();
        self.emoji_loading = true;
        std::thread::Builder::new()
            .name("golive-emoji-picker".into())
            .spawn(move || {
                let res = fetch_custom_emojis(&tok_s, &room_s);
                let _ = tx.send(ChatAdvEvent::EmojisLoaded { room: room_s, res });
                ctx_c.request_repaint();
            })
            .ok();
    }

    pub fn request_view_once_status(&mut self, token: Option<&str>, id: &str, ctx: &egui::Context) {
        if self.vo_statuses.contains_key(id) || self.vo_fetching.contains(id) {
            return;
        }
        let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty()) else {
            return;
        };
        self.vo_fetching.insert(id.to_string());
        let tok_s = tok.to_string();
        let id_s = id.to_string();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();
        std::thread::Builder::new()
            .name("golive-vo-status".into())
            .spawn(move || {
                let res = fetch_view_once_status(&tok_s, &id_s);
                let _ = tx.send(ChatAdvEvent::ViewOnceStatusLoaded(id_s, res));
                ctx_c.request_repaint();
            })
            .ok();
    }

    pub fn request_open_view_once(
        &mut self,
        token: Option<&str>,
        id: &str,
        title: &str,
        watermark_label: &str,
        ctx: &egui::Context,
    ) {
        let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty()) else {
            self.upload_error = Some("Entre em uma conta para abrir midia unica.".to_string());
            return;
        };
        self.vo_viewer = Some(ActiveViewOnceViewer {
            id: id.to_string(),
            title: title.to_string(),
            mime: String::new(),
            watermark: true,
            watermark_label: watermark_label.to_string(),
            texture: None,
            anim_frames: Vec::new(),
            anim_started: Instant::now(),
            audio_pcm: None,
            audio_stop: None,
            raw_notice: Some("Carregando midia unica...".to_string()),
            error: None,
        });
        let tok_s = tok.to_string();
        let id_s = id.to_string();
        let title_s = title.to_string();
        let wm_s = watermark_label.to_string();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();
        std::thread::Builder::new()
            .name("golive-vo-open".into())
            .spawn(move || {
                let res = open_view_once(&tok_s, &id_s);
                let _ = tx.send(ChatAdvEvent::ViewOnceOpenedRes {
                    id: id_s,
                    title: title_s,
                    watermark_label: wm_s,
                    res,
                });
                ctx_c.request_repaint();
            })
            .ok();
    }

    pub fn send_pending_media(
        &mut self,
        token: Option<&str>,
        room_handle: &str,
        client_id: &str,
        caption: String,
        reply_to: Option<ChatReplyTo>,
        ctx: &egui::Context,
    ) -> bool {
        if self.uploading || self.pending_files.is_empty() {
            return false;
        }
        let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty()) else {
            self.upload_error = Some("Token ausente: reconecte a sala para enviar anexos.".to_string());
            return false;
        };
        let items: Vec<PendingUploadItem> = self
            .pending_files
            .iter()
            .take(5)
            .map(|f| PendingUploadItem {
                path: f.path.clone(),
                name: f.name.clone(),
                mime: f.mime.clone(),
                view_once: f.view_once && is_view_once_mime(&f.mime),
                watermark: f.watermark,
            })
            .collect();
        self.uploading = true;
        self.upload_error = None;
        self.upload_status = Some("Enviando anexo(s)...".to_string());

        let tok_s = tok.to_string();
        let room_s = room_handle.to_string();
        let cid_s = client_id.to_string();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();
        std::thread::Builder::new()
            .name("golive-chat-upload".into())
            .spawn(move || {
                let res = upload_and_send_room_media(&tok_s, &room_s, &cid_s, &caption, items, reply_to);
                let _ = tx.send(ChatAdvEvent::MediaSent(res));
                ctx_c.request_repaint();
            })
            .ok();
        true
    }

    pub fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                ChatAdvEvent::FilesPicked(list) => {
                    self.picking_files = false;
                    self.upload_status = None;
                    for item in list {
                        if self.pending_files.len() >= 5 {
                            break;
                        }
                        if !self.pending_files.iter().any(|p| p.path == item.path) {
                            self.pending_files.push(item);
                        }
                    }
                }
                ChatAdvEvent::PhotoCaptureFailed(err) => {
                    self.picking_files = false;
                    self.upload_status = None;
                    self.upload_error = Some(err);
                }
                ChatAdvEvent::PhotoPreviewError(err) => {
                    self.photo_err = Some(err);
                }
                ChatAdvEvent::GifsLoaded { query, res } => {
                    if query == self.gif_last_sent_query {
                        self.gif_loading = false;
                    }
                    match res {
                        Ok(gifs) => {
                            self.gif_results = gifs;
                            self.gif_error = None;
                        }
                        Err(e) => {
                            self.gif_error = Some(e);
                        }
                    }
                }
                ChatAdvEvent::GifAnimLoaded { url, frames } => {
                    self.anim_in_flight.remove(&url);
                    if !frames.is_empty() {
                        let mut tex_frames = Vec::with_capacity(frames.len());
                        for (idx, (w, h, delay, rgba)) in frames.into_iter().enumerate() {
                            let tex = ctx.load_texture(
                                format!("gif_anim:{}:{}", url, idx),
                                egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba),
                                egui::TextureOptions::LINEAR,
                            );
                            tex_frames.push((tex, delay.max(40)));
                        }
                        self.anim_lru.retain(|u| u != &url);
                        self.anim_lru.push_back(url.clone());
                        while self.anim_lru.len() > 6 {
                            if let Some(evict) = self.anim_lru.pop_front() {
                                self.anim_gifs.remove(&evict);
                            }
                        }
                        self.anim_gifs.insert(
                            url,
                            AnimatedGifEntry {
                                frames: tex_frames,
                                started_at: Instant::now(),
                            },
                        );
                    }
                }
                ChatAdvEvent::EmojisLoaded { room, res } => {
                    self.emoji_loading = false;
                    if let Ok(set) = res {
                        self.emoji_loaded_room = Some(room);
                        self.emoji_set = Some(set);
                    }
                }
                ChatAdvEvent::MediaSent(res) => {
                    self.uploading = false;
                    self.upload_status = None;
                    match res {
                        Ok(()) => {
                            self.pending_files.clear();
                            self.upload_error = None;
                        }
                        Err(e) => {
                            self.upload_error = Some(e);
                        }
                    }
                }
                ChatAdvEvent::ViewOnceStatusLoaded(id, res) => {
                    self.vo_fetching.remove(&id);
                    if let Ok(st) = res {
                        self.vo_statuses.insert(id, st);
                    }
                }
                ChatAdvEvent::ViewOnceOpenedRes {
                    id,
                    title,
                    watermark_label,
                    res,
                } => {
                    if let Some(st) = self.vo_statuses.get_mut(&id) {
                        if res.is_ok() {
                            st.viewed_by_me = true;
                            st.views = st.views.saturating_add(1);
                        }
                    }
                    match res {
                        Ok(opened) => {
                            if opened.mime_type == "image/gif" {
                                if let Ok(frames) = crate::media::image_decode::decode_gif_frames_rgba(&opened.bytes, 1024, 1024, 64) {
                                    let mut tex_frames = Vec::with_capacity(frames.len());
                                    for (fi, (w, h, delay, rgba)) in frames.into_iter().enumerate() {
                                        let tex = ctx.load_texture(
                                            format!("vo_gif:{id}:{fi}"),
                                            egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba),
                                            egui::TextureOptions::LINEAR,
                                        );
                                        tex_frames.push((tex, delay.max(40)));
                                    }
                                    self.vo_viewer = Some(ActiveViewOnceViewer {
                                        id,
                                        title,
                                        mime: opened.mime_type,
                                        watermark: opened.watermark,
                                        watermark_label,
                                        texture: None,
                                        anim_frames: tex_frames,
                                        anim_started: Instant::now(),
                                        audio_pcm: None,
                                        audio_stop: None,
                                        raw_notice: None,
                                        error: None,
                                    });
                                    continue;
                                }
                            }
                            if opened.mime_type.starts_with("image/") {
                                match crate::media::image_decode::decode_image_to_rgba(
                                    &opened.bytes,
                                    1600,
                                    1600,
                                ) {
                                    Ok((w, h, rgba)) => {
                                        let tex = ctx.load_texture(
                                            format!("view_once:{}", id),
                                            egui::ColorImage::from_rgba_unmultiplied(
                                                [w as usize, h as usize],
                                                &rgba,
                                            ),
                                            egui::TextureOptions::LINEAR,
                                        );
                                        self.vo_viewer = Some(ActiveViewOnceViewer {
                                            id,
                                            title,
                                            mime: opened.mime_type,
                                            watermark: opened.watermark,
                                            watermark_label,
                                            texture: Some(tex),
                                            anim_frames: Vec::new(),
                                            anim_started: Instant::now(),
                                            audio_pcm: None,
                                            audio_stop: None,
                                            raw_notice: None,
                                            error: None,
                                        });
                                    }
                                    Err(e) => {
                                        self.vo_viewer = Some(ActiveViewOnceViewer {
                                            id,
                                            title,
                                            mime: opened.mime_type,
                                            watermark: opened.watermark,
                                            watermark_label,
                                            texture: None,
                                            anim_frames: Vec::new(),
                                            anim_started: Instant::now(),
                                            audio_pcm: None,
                                            audio_stop: None,
                                            raw_notice: None,
                                            error: Some(format!(
                                                "Falha ao decodificar imagem: {}",
                                                e
                                            )),
                                        });
                                    }
                                }
                            } else if opened.mime_type.starts_with("audio/") {
                                let pcm = parse_wav_pcm_mono(&opened.bytes);
                                let notice = if let Some((sr, ref samples)) = pcm {
                                    let secs = samples.len() as f32 / sr.max(1) as f32;
                                    Some(format!("Áudio único em memória ({secs:.1}s). Use Reproduzir abaixo."))
                                } else {
                                    Some(format!(
                                        "Áudio único recebido em RAM ({}, {} bytes).",
                                        opened.mime_type,
                                        opened.bytes.len()
                                    ))
                                };
                                self.vo_viewer = Some(ActiveViewOnceViewer {
                                    id,
                                    title,
                                    mime: opened.mime_type,
                                    watermark: opened.watermark,
                                    watermark_label,
                                    texture: None,
                                    anim_frames: Vec::new(),
                                    anim_started: Instant::now(),
                                    audio_pcm: pcm,
                                    audio_stop: None,
                                    raw_notice: notice,
                                    error: None,
                                });
                            } else {
                                self.vo_viewer = Some(ActiveViewOnceViewer {
                                    id,
                                    title,
                                    mime: opened.mime_type.clone(),
                                    watermark: opened.watermark,
                                    watermark_label,
                                    texture: None,
                                    anim_frames: Vec::new(),
                                    anim_started: Instant::now(),
                                    audio_pcm: None,
                                    audio_stop: None,
                                    raw_notice: Some(format!(
                                        "Midia unica recebida ({}, {} bytes). Por protecao anti-captura, ela permanece somente na memoria desta sessao.",
                                        opened.mime_type,
                                        opened.bytes.len()
                                    )),
                                    error: None,
                                });
                            }
                        }
                        Err(e) => {
                            self.vo_viewer = Some(ActiveViewOnceViewer {
                                id,
                                title,
                                mime: String::new(),
                                watermark: false,
                                watermark_label,
                                texture: None,
                                anim_frames: Vec::new(),
                                anim_started: Instant::now(),
                                audio_pcm: None,
                                audio_stop: None,
                                raw_notice: None,
                                error: Some(e),
                            });
                        }
                    }
                }
            }
        }
    }

    pub fn request_gif_anim(&mut self, url: &str, ctx: &egui::Context) {
        if url.is_empty() || self.anim_gifs.contains_key(url) || self.anim_in_flight.contains(url) {
            return;
        }
        self.anim_in_flight.insert(url.to_string());
        let u = url.to_string();
        let tx = self.tx.clone();
        let ctx_c = ctx.clone();
        std::thread::Builder::new()
            .name("golive-gif-anim".into())
            .spawn(move || {
                let mut frames = Vec::new();
                if let Ok(agent) = crate::net::auth::build_http_agent(Duration::from_secs(10)) {
                    if let Ok(resp) = agent.get(&u).call() {
                        let mut buf = Vec::new();
                        if std::io::Read::read_to_end(&mut resp.into_reader().take(12 * 1024 * 1024), &mut buf).is_ok() {
                            if let Ok(decoded) = crate::media::image_decode::decode_gif_frames_rgba(&buf, 320, 320, 48) {
                                frames = decoded;
                            }
                        }
                    }
                }
                let _ = tx.send(ChatAdvEvent::GifAnimLoaded { url: u, frames });
                ctx_c.request_repaint();
            })
            .ok();
    }

    pub fn current_gif_frame(&self, url: &str, ctx: &egui::Context) -> Option<(egui::TextureId, Vec2)> {
        let entry = self.anim_gifs.get(url)?;
        if entry.frames.is_empty() {
            return None;
        }
        if entry.frames.len() == 1 {
            let t = &entry.frames[0].0;
            return Some((t.id(), t.size_vec2()));
        }
        let elapsed_ms = entry.started_at.elapsed().as_millis() as u64;
        let total_ms: u64 = entry.frames.iter().map(|(_, d)| (*d).max(40) as u64).sum::<u64>().max(1);
        let pos = elapsed_ms % total_ms;
        let mut acc = 0u64;
        let mut chosen = &entry.frames[0].0;
        let mut delay_ms = entry.frames[0].1.max(40) as u64;
        for (tex, d) in &entry.frames {
            let step = (*d).max(40) as u64;
            if pos < acc + step {
                chosen = tex;
                delay_ms = step;
                break;
            }
            acc += step;
        }
        ctx.request_repaint_after(Duration::from_millis(delay_ms.min(120)));
        Some((chosen.id(), chosen.size_vec2()))
    }

    pub fn collect_custom_emoji_textures(&mut self, app_tex_fn: &mut dyn FnMut(&str, u32) -> Option<egui::TextureId>, messages: &[crate::net::protocol::ChatMessage]) -> HashMap<String, egui::TextureId> {
        let mut map = HashMap::new();
        for m in messages {
            for eid in crate::net::chat_adv::extract_custom_emoji_ids(&m.text) {
                if !map.contains_key(&eid) {
                    let url = custom_emoji_url(&eid);
                    if let Some(tid) = app_tex_fn(&url, 64) {
                        map.insert(eid, tid);
                    }
                }
            }
        }
        if let Some(ref set) = self.emoji_set {
            for src in &set.sources {
                for em in &src.emojis {
                    if !map.contains_key(&em.id) {
                        let url = if em.url.is_empty() {
                            custom_emoji_url(&em.id)
                        } else {
                            em.url.clone()
                        };
                        if let Some(tid) = app_tex_fn(&url, 64) {
                            map.insert(em.id.clone(), tid);
                        }
                    }
                }
            }
        }
        map
    }
}

/// `ViewerWatermark` do site: "@usuario · dd/mm hh:mm" repetido em tijolos de 320x160 (duas
/// linhas por bloco, girado -24°, branco 17% com contorno escuro) cobrindo a midia inteira, e
/// trocando de posicao a cada 20 s para nao dar para recortar sempre do mesmo lugar.
fn paint_viewer_watermark(p: &egui::Painter, rect: egui::Rect, label: &str) {
    const TW: f32 = 320.0;
    const TH: f32 = 160.0;
    const ANGLE: f32 = -24.0 * std::f32::consts::PI / 180.0;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
        + chrono_local_offset_secs();
    let (day, month, hh, mm) = civil_from_secs(secs);
    let stamp = format!("{day:02}/{month:02} {hh:02}:{mm:02}");
    let text = if label.is_empty() { stamp } else { format!("{label} · {stamp}") };
    let shift = [(0.0, 0.0), (-90.0, 40.0), (70.0, -50.0), (-40.0, -30.0)][((secs / 20).rem_euclid(4)) as usize];

    let font = egui::FontId::proportional(15.0);
    let fill = Color32::from_rgba_unmultiplied(255, 255, 255, 43);
    let edge = Color32::from_rgba_unmultiplied(0, 0, 0, 46);
    let galley = p.layout_no_wrap(text.clone(), font.clone(), fill);
    let shadow = p.layout_no_wrap(text, font, edge);
    // Um tile a mais em volta: o texto girado passa das bordas do bloco.
    let x0 = rect.left() + shift.0 - TW;
    let y0 = rect.top() + shift.1 - TH;
    let cols = ((rect.width() + 2.0 * TW) / TW).ceil() as i32 + 1;
    let rows = ((rect.height() + 2.0 * TH) / TH).ceil() as i32 + 1;
    for row in 0..rows {
        for col in 0..cols {
            let tile = egui::pos2(x0 + col as f32 * TW, y0 + row as f32 * TH);
            let center = tile + egui::vec2(TW / 2.0, TH / 2.0);
            for (dx, dy) in [(10.0, TH * 0.35), (TW / 2.0, TH * 0.85)] {
                // Texto ancorado na linha de base (como o `<text y=...>` do SVG), girado em torno do centro do bloco.
                let base = tile + egui::vec2(dx, dy - 12.0);
                let rel = base - center;
                let (s, c) = ANGLE.sin_cos();
                let pos = center + egui::vec2(rel.x * c - rel.y * s, rel.x * s + rel.y * c);
                for (g, off) in [(&shadow, 0.7), (&galley, 0.0)] {
                    let mut shape = egui::epaint::TextShape::new(pos + egui::vec2(off, off), g.clone(), fill);
                    shape.angle = ANGLE;
                    p.add(egui::Shape::Text(shape));
                }
            }
        }
    }
}

/// Fuso horario local em segundos (o horario da marca e o do relogio de quem ve).
fn chrono_local_offset_secs() -> i64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTime16([u16; 8]);
        #[repr(C)]
        struct TimeZoneInformation {
            bias: i32,
            standard_name: [u16; 32],
            standard_date: SystemTime16,
            standard_bias: i32,
            daylight_name: [u16; 32],
            daylight_date: SystemTime16,
            daylight_bias: i32,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetTimeZoneInformation(tz: *mut TimeZoneInformation) -> u32;
        }
        // SAFETY: estrutura do Windows preenchida pela propria API; so lemos os vieses.
        unsafe {
            let mut tz: TimeZoneInformation = std::mem::zeroed();
            let id = GetTimeZoneInformation(&mut tz);
            let extra = match id {
                1 => tz.standard_bias,
                2 => tz.daylight_bias,
                _ => 0,
            };
            -((tz.bias + extra) as i64) * 60
        }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// (dia, mes, hora, minuto) de segundos desde 1970 (algoritmo de Howard Hinnant).
fn civil_from_secs(secs: i64) -> (i64, i64, i64, i64) {
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (d, m, sod / 3600, (sod % 3600) / 60)
}

pub fn render_view_once_and_lightbox_modals(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    if !app.has_modification(crate::config::MOD_CHAT_AVANCADO) {
        return;
    }
    // O site marca com o @ da conta de quem ve (`account ? @username : ""`).
    let watermark_label = app
        .logged_account
        .as_ref()
        .map(|a| format!("@{}", a.username))
        .unwrap_or_default();
    let Some(ref mut st) = app.chat_adv else {
        return;
    };

    if let Some(ref mut viewer) = st.vo_viewer {
        // `ViewOnceViewer` do site: tela cheia, fundo preto 95%, "fechar" no canto, o aviso de que
        // fechar e definitivo, a midia centralizada (no maximo 92% x 88% da janela) e a marca
        // d'agua com o @ de quem ve repetida por cima de toda a midia (`ViewerWatermark`).
        let mut keep_open = !ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("golive_view_once_overlay"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (full, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click_and_drag());
                let p = ui.painter().clone();
                p.rect_filled(full, Rounding::ZERO, Color32::from_black_alpha(242));

                // Cadeado + "Visualização única · ao fechar, não dá para abrir de novo"
                let lock_c = egui::pos2(full.left() + 24.0, full.top() + 28.0);
                crate::ui::svg_icon::paint(&p, "md_lock_outline", crate::ui::svg_icon::MD_LOCK_OUTLINE, lock_c, 16.0, Color32::from_white_alpha(178));
                p.text(
                    egui::pos2(lock_c.x + 14.0, lock_c.y),
                    egui::Align2::LEFT_CENTER,
                    "Visualização única · ao fechar, não dá para abrir de novo",
                    egui::FontId::proportional(12.0),
                    Color32::from_white_alpha(178),
                );
                // Fechar: h-10 w-10 rounded-full bg-white/10
                let close_r = egui::Rect::from_center_size(egui::pos2(full.right() - 36.0, full.top() + 36.0), Vec2::splat(40.0));
                let close = ui.interact(close_r, egui::Id::new("vo_close"), egui::Sense::click());
                p.circle_filled(close_r.center(), 20.0, Color32::from_white_alpha(if close.hovered() { 51 } else { 25 }));
                crate::ui::svg_icon::paint(&p, "md_close", crate::ui::svg_icon::MD_CLOSE, close_r.center(), 24.0, Color32::WHITE);
                if close.on_hover_text("Fechar").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    keep_open = false;
                }

                let max = egui::vec2(full.width() * 0.92, full.height() * 0.88);
                let fit = |tsz: Vec2| -> egui::Rect {
                    let tsz = tsz.max(Vec2::splat(1.0));
                    let scale = (max.x / tsz.x).min(max.y / tsz.y).min(4.0);
                    egui::Rect::from_center_size(full.center(), tsz * scale)
                };
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                let mut media_rect: Option<egui::Rect> = None;

                if let Some(ref err) = viewer.error {
                    let g = p.text(full.center(), egui::Align2::CENTER_CENTER, err, egui::FontId::proportional(14.0), Color32::from_white_alpha(204));
                    let br = egui::Rect::from_center_size(egui::pos2(full.center().x, g.bottom() + 34.0), egui::vec2(96.0, 36.0));
                    let b = ui.interact(br, egui::Id::new("vo_err_close"), egui::Sense::click());
                    p.rect_filled(br, Rounding::same(8.0), Color32::from_white_alpha(if b.hovered() { 51 } else { 25 }));
                    p.text(br.center(), egui::Align2::CENTER_CENTER, "Fechar", egui::FontId::proportional(14.0), Color32::WHITE);
                    if b.clicked() {
                        keep_open = false;
                    }
                } else if !viewer.anim_frames.is_empty() {
                    let total_ms: u64 = viewer.anim_frames.iter().map(|(_, d)| (*d).max(40) as u64).sum::<u64>().max(1);
                    let pos = (viewer.anim_started.elapsed().as_millis() as u64) % total_ms;
                    let mut acc = 0u64;
                    let mut chosen = &viewer.anim_frames[0].0;
                    let mut d_ms = 80u64;
                    for (tex, d) in &viewer.anim_frames {
                        let s = (*d).max(40) as u64;
                        if pos < acc + s {
                            chosen = tex;
                            d_ms = s;
                            break;
                        }
                        acc += s;
                    }
                    if viewer.anim_frames.len() > 1 {
                        ctx.request_repaint_after(Duration::from_millis(d_ms.min(120)));
                    }
                    let r = fit(chosen.size_vec2());
                    p.image(chosen.id(), r, uv, Color32::WHITE);
                    media_rect = Some(r);
                } else if let Some(ref tex) = viewer.texture {
                    let r = fit(tex.size_vec2());
                    p.image(tex.id(), r, uv, Color32::WHITE);
                    media_rect = Some(r);
                } else if viewer.audio_pcm.is_some() || viewer.raw_notice.is_some() {
                    // Audio: cartao `h-48 w-[min(28rem,90vw)] rounded-2xl bg-zinc-900`.
                    let r = egui::Rect::from_center_size(full.center(), egui::vec2(448.0_f32.min(full.width() * 0.9), 192.0));
                    p.rect_filled(r, Rounding::same(16.0), BG_ELEVATED);
                    media_rect = Some(r);
                    if let Some(ref note) = viewer.raw_notice {
                        p.text(egui::pos2(r.center().x, r.top() + 36.0), egui::Align2::CENTER_CENTER, note, egui::FontId::proportional(12.5), TEXT_SECONDARY);
                    }
                    if let Some((sr, ref samples)) = viewer.audio_pcm {
                        let playing = viewer.audio_stop.as_ref().is_some_and(|f| !f.load(Ordering::Relaxed));
                        let br = egui::Rect::from_center_size(r.center(), egui::vec2(220.0, 40.0));
                        let b = ui.interact(br, egui::Id::new("vo_audio_btn"), egui::Sense::click());
                        p.rect_filled(br, Rounding::same(20.0), Color32::from_white_alpha(if b.hovered() { 51 } else { 25 }));
                        p.text(br.center(), egui::Align2::CENTER_CENTER, if playing { "⏹ Parar áudio" } else { "▶ Reproduzir áudio" }, egui::FontId::proportional(14.0), Color32::WHITE);
                        if b.clicked() {
                            if playing {
                                if let Some(ref f) = viewer.audio_stop {
                                    f.store(true, Ordering::Release);
                                }
                                viewer.audio_stop = None;
                            } else {
                                let stop = Arc::new(AtomicBool::new(false));
                                spawn_vo_audio_play(sr, samples.clone(), Arc::clone(&stop));
                                viewer.audio_stop = Some(stop);
                            }
                        }
                    }
                } else {
                    // Carregando: o anel girando do site.
                    ui.put(egui::Rect::from_center_size(full.center(), Vec2::splat(40.0)), egui::Spinner::new().size(40.0).color(Color32::WHITE));
                }

                if let (Some(r), true) = (media_rect, viewer.watermark) {
                    paint_viewer_watermark(&p.with_clip_rect(r), r, &watermark_label);
                    // O horario da marca muda a cada 20 s, e ela troca de lugar junto.
                    ctx.request_repaint_after(Duration::from_secs(20));
                }
            });
        if !keep_open {
            st.vo_viewer = None;
            crate::win_tray::trim_process_working_set();
        }
        return;
    }

    if let Some(lb_url) = st.lightbox_url.clone() {
        let mut keep_open = true;
        let tex_info = app.resolve_image_sized(&lb_url, 1280);
        crate::ui::theme::centered_movable_window(
            "Imagem do chat",
            "golive_chat_lightbox_modal",
            ctx,
            Vec2::new(620.0, 500.0),
        )
        .open(&mut keep_open)
        .resizable(true)
        .default_size(Vec2::new(620.0, 500.0))
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(BG_SURFACE)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .rounding(Rounding::same(14.0))
                .inner_margin(egui::Margin::same(12.0)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("Abrir no navegador").size(11.5).color(TEXT_PRIMARY))
                            .fill(BG_ELEVATED),
                    )
                    .clicked()
                {
                    crate::ui::external_link::request(&lb_url);
                }
            });
            ui.add_space(6.0);
            if let Some((tid, tsz)) = tex_info {
                let avail = ui.available_size();
                let tsz = tsz.max(Vec2::splat(1.0));
                let scale = (avail.x / tsz.x).min(avail.y / tsz.y).min(1.0);
                let sz = tsz * scale;
                let (r, _) = ui.allocate_exact_size(sz, egui::Sense::hover());
                ui.painter().image(
                    tid,
                    r,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                ui.label(RichText::new("Carregando imagem em alta resolucao...").size(12.5).color(TEXT_MUTED));
            }
        });
        if !keep_open {
            if let Some(ref mut st_mut) = app.chat_adv {
                st_mut.lightbox_url = None;
            }
        }
    }
}

/// Modal centralizado para pré-visualizar a câmera antes de clicar em "Tirar foto" no chat.
pub fn render_chat_photo_capture_modal(app: &mut GoLiveLiteApp, ctx: &egui::Context) {
    let Some(is_open) = app.chat_adv.as_ref().map(|ca| ca.photo_modal_open) else {
        return;
    };
    if !is_open {
        return;
    }

    let mut latest_snap: Option<(u32, u32, Vec<u8>)> = None;
    let mut err_msg: Option<String> = None;
    if let Some(ref mut ca) = app.chat_adv {
        err_msg = ca.photo_err.clone();
        if let Ok(g) = ca.photo_latest_rgba.lock() {
            if let Some((w, h, ref rgba)) = *g {
                latest_snap = Some((w, h, rgba.clone()));
            }
        }
        if let Some((w, h, ref rgba)) = latest_snap {
            let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
            if rgba.len() == expected && w > 0 && h > 0 {
                let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba);
                match ca.photo_preview_tex {
                    Some(ref mut tex) => tex.set(img, egui::TextureOptions::LINEAR),
                    None => {
                        ca.photo_preview_tex = Some(ctx.load_texture(
                            "chat_photo_capture_preview",
                            img,
                            egui::TextureOptions::LINEAR,
                        ));
                    }
                }
            }
        }
    }

    let mut keep_open = true;
    let mut should_close = false;
    let mut take_photo = false;
    let preview_size = Vec2::new(440.0, 248.0);

    crate::ui::theme::centered_movable_window(
        "Tirar foto para o chat",
        "golive_chat_photo_capture_modal",
        ctx,
        Vec2::new(480.0, 390.0),
    )
    .open(&mut keep_open)
    .resizable(false)
    .fixed_size(Vec2::new(480.0, 390.0))
    .frame(
        egui::Frame::window(&ctx.style())
            .fill(BG_SURFACE)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .rounding(Rounding::same(14.0))
            .inner_margin(egui::Margin::same(16.0)),
    )
    .show(ctx, |ui| {
        ui.label(
            RichText::new("Pré-visualização da câmera")
                .size(13.0)
                .color(TEXT_SECONDARY),
        );
        ui.add_space(8.0);

        let (box_rect, _) = ui.allocate_exact_size(preview_size, egui::Sense::hover());
        ui.painter().rect_filled(box_rect, Rounding::same(10.0), BG_TILE);
        ui.painter()
            .rect_stroke(box_rect, Rounding::same(10.0), Stroke::new(1.0_f32, BORDER_SUBTLE));

        if let Some(tid) = app
            .chat_adv
            .as_ref()
            .and_then(|ca| ca.photo_preview_tex.as_ref().map(|t| (t.id(), t.size_vec2())))
        {
            let (tex_id, tsz) = tid;
            let tsz = tsz.max(Vec2::splat(1.0));
            let scale = (box_rect.width() / tsz.x).min(box_rect.height() / tsz.y);
            let draw_sz = tsz * scale;
            let draw_rect = egui::Rect::from_center_size(box_rect.center(), draw_sz);
            ui.painter().image(
                tex_id,
                draw_rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        } else if let Some(ref err) = err_msg {
            ui.painter().text(
                box_rect.center(),
                egui::Align2::CENTER_CENTER,
                err,
                egui::FontId::proportional(13.0),
                Color32::from_rgb(248, 113, 113),
            );
        } else {
            ui.painter().text(
                box_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Iniciando câmera...",
                egui::FontId::proportional(13.0),
                TEXT_MUTED,
            );
        }

        ui.add_space(12.0);
        let can_capture = latest_snap.is_some();
        ui.horizontal(|ui| {
            let cap_btn = egui::Button::new(
                RichText::new("📷 Tirar foto")
                    .size(13.5)
                    .strong()
                    .color(Color32::WHITE),
            )
            .fill(if can_capture { EMERALD } else { BG_ELEVATED })
            .rounding(Rounding::same(8.0))
            .min_size(Vec2::new(160.0, 36.0));
            if ui.add_enabled(can_capture, cap_btn).clicked() {
                take_photo = true;
            }
            ui.add_space(8.0);
            let cancel_btn = egui::Button::new(
                RichText::new("Cancelar")
                    .size(13.0)
                    .color(TEXT_PRIMARY),
            )
            .fill(BG_ELEVATED)
            .rounding(Rounding::same(8.0))
            .min_size(Vec2::new(110.0, 36.0));
            if ui.add(cancel_btn).clicked() {
                should_close = true;
            }
        });
    });

    if take_photo {
        if let Some((w, h, rgba)) = latest_snap {
            if let Some(ref mut ca) = app.chat_adv {
                ca.close_photo_modal();
                ca.attach_captured_photo_rgba(w, h, &rgba, ctx);
            }
            return;
        }
    }

    if !keep_open || should_close {
        if let Some(ref mut ca) = app.chat_adv {
            ca.close_photo_modal();
        }
        return;
    }

    ctx.request_repaint_after(Duration::from_millis(45));
}

fn parse_wav_pcm_mono(bytes: &[u8]) -> Option<(u32, Vec<f32>)> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut channels = 1u16;
    let mut sample_rate = 44100u32;
    let mut bits_per_sample = 16u16;
    let mut audio_format = 1u16;
    while pos + 8 <= bytes.len() {
        let tag = &bytes[pos..pos + 4];
        let sz = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?) as usize;
        pos += 8;
        if pos + sz > bytes.len() {
            break;
        }
        if tag == b"fmt " && sz >= 16 {
            audio_format = u16::from_le_bytes(bytes[pos..pos + 2].try_into().ok()?);
            channels = u16::from_le_bytes(bytes[pos + 2..pos + 4].try_into().ok()?);
            sample_rate = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().ok()?);
            bits_per_sample = u16::from_le_bytes(bytes[pos + 14..pos + 16].try_into().ok()?);
        } else if tag == b"data" && (audio_format == 1 || audio_format == 3) && channels > 0 {
            let mut mono = Vec::new();
            let ch = channels as usize;
            if audio_format == 1 && bits_per_sample == 16 {
                for frame in bytes[pos..pos + sz].chunks_exact(2 * ch) {
                    let mut sum = 0.0f32;
                    for c in 0..ch {
                        let s = i16::from_le_bytes([frame[c * 2], frame[c * 2 + 1]]) as f32 / 32768.0;
                        sum += s;
                    }
                    mono.push(sum / ch as f32);
                }
            } else if audio_format == 3 && bits_per_sample == 32 {
                for frame in bytes[pos..pos + sz].chunks_exact(4 * ch) {
                    let mut sum = 0.0f32;
                    for c in 0..ch {
                        let s = f32::from_le_bytes(frame[c * 4..c * 4 + 4].try_into().ok()?);
                        sum += s;
                    }
                    mono.push(sum / ch as f32);
                }
            }
            if !mono.is_empty() {
                return Some((sample_rate.max(8000), mono));
            }
        }
        pos += sz + (sz & 1);
    }
    None
}

fn spawn_vo_audio_play(sample_rate: u32, samples: Vec<f32>, stop: Arc<AtomicBool>) {
    std::thread::Builder::new()
        .name("golive-vo-audio".into())
        .spawn(move || {
            use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
            let host = cpal::default_host();
            let Some(dev) = host.default_output_device() else {
                stop.store(true, Ordering::Relaxed);
                return;
            };
            let Ok(def_cfg) = dev.default_output_config() else {
                stop.store(true, Ordering::Relaxed);
                return;
            };
            let out_ch = def_cfg.channels() as usize;
            let out_sr = def_cfg.sample_rate().0;
            let cfg = cpal::StreamConfig {
                channels: def_cfg.channels(),
                sample_rate: def_cfg.sample_rate(),
                buffer_size: cpal::BufferSize::Default,
            };
            let ratio = sample_rate as f64 / out_sr.max(1) as f64;
            let mut cursor = 0.0f64;
            let stop_c = Arc::clone(&stop);
            let stream = dev.build_output_stream(
                &cfg,
                move |data: &mut [f32], _| {
                    if stop_c.load(Ordering::Relaxed) {
                        data.fill(0.0);
                        return;
                    }
                    for frame in data.chunks_exact_mut(out_ch) {
                        let idx = cursor as usize;
                        let val = if idx < samples.len() { samples[idx] } else { 0.0 };
                        cursor += ratio;
                        for c in frame.iter_mut() {
                            *c = val;
                        }
                    }
                    if cursor as usize >= samples.len() {
                        stop_c.store(true, Ordering::Relaxed);
                    }
                },
                |_| {},
                None,
            );
            if let Ok(s) = stream {
                if s.play().is_ok() {
                    while !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(80));
                    }
                }
            }
            stop.store(true, Ordering::Relaxed);
        })
        .ok();
}

#[allow(dead_code)]
fn _keep_imports() {
    let _ = (BG_TILE, EMERALD, EMERALD_BRIGHT);
}

pub fn read_clipboard_image_or_files() -> Vec<PathBuf> {
    let files = crate::media::image_decode::read_clipboard_hdrop_paths();
    if !files.is_empty() {
        return files;
    }
    if let Some((w, h, rgba)) = crate::media::image_decode::read_clipboard_image_rgba_max(2048) {
        if let Ok(png) = crate::media::image_decode::encode_rgba_to_png(w, h, &rgba) {
            let path = std::env::temp_dir().join(format!(
                "golive-paste-{}.png",
                crate::net::signaling::now_epoch_ms()
            ));
            if std::fs::write(&path, png).is_ok() {
                return vec![path];
            }
        }
    }
    Vec::new()
}

#[cfg(test)]
mod clipboard_tests {
    #[test]
    fn decodes_minimal_32bit_dib_to_png() {
        let mut dib = vec![0u8; 40 + 4];
        dib[0..4].copy_from_slice(&40u32.to_le_bytes());
        dib[4..8].copy_from_slice(&1i32.to_le_bytes());
        dib[8..12].copy_from_slice(&(-1i32).to_le_bytes());
        dib[12..14].copy_from_slice(&1u16.to_le_bytes());
        dib[14..16].copy_from_slice(&32u16.to_le_bytes());
        dib[40..44].copy_from_slice(&[10, 20, 200, 255]);
        let (w, h, rgba) =
            crate::media::image_decode::decode_dib_bytes_to_rgba(&dib, 64, 64).expect("dib");
        let png = crate::media::image_decode::encode_rgba_to_png(w, h, &rgba).expect("png");
        assert_eq!(&png[..4], b"\x89PNG");
    }
}
