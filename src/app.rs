use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

use crate::config::{
    signaling_ws_url, AppConfig, MOD_AMIGOS, MOD_ATALHOS, MOD_CAMERA_CELULAR, MOD_CHAT_AVANCADO,
    MOD_CONTROLE_REMOTO, MOD_DISCORD_RPC, MOD_EFEITOS_CAMERA, MOD_EFEITOS_SONOROS, MOD_FERRAMENTAS,
    MOD_GRAVACAO, MOD_GRUPOS, MOD_LOJA, MOD_MENSAGENS, MOD_MIDIA_SALA, MOD_MODO_STREAMER,
    MOD_PAGINAS_GOLIVE, MOD_PERFIL, MOD_PERMISSOES_CHAMADA, MOD_TELAS_COMPLETAS, MOD_TEMAS,
};
use crate::media::audio::{CapturedAudioFrame, MicCapture};
use crate::media::audio_mixer::AudioMixer;
use crate::media::camera_capture::{list_cameras, CameraCapturer, CameraDevice};
use crate::media::codecs::H264VideoEncoder;
use crate::media::gpu_capture::{try_run_gpu_screen_pipeline, GpuCaptureConfig, GpuCaptureSource};
use crate::media::screen_capture::{
    capture_monitor_thumbnail_rgba, capture_window_thumbnail_rgba,
    compute_target_capture_dimensions, list_monitors, list_windows, make_preview_rgba_from_bgra,
    sleep_until_precise, GdiScreenCapturer, HighResTimerGuard, MonitorTarget, WindowTarget,
};
use crate::media::system_audio::{spawn_system_audio_worker, SystemAudioMode};
use crate::media::video_stream::VideoTexturePool;
#[cfg(feature = "mod_perfil")]
use crate::net::auth::{fetch_user_profile, UserProfileData};
use crate::net::auth::{fetch_ice_servers, fetch_me, login_account, register_account, AccountInfo};

/// O formulario "Criar conta" (CreateAccountForm do site). So existe enquanto esta aberto.
#[derive(Default)]
pub struct SignupForm {
    pub display_name: String,
    /// `None` enquanto a pessoa nao digitou no campo: segue o nome de exibicao.
    pub typed_username: Option<String>,
    pub email: String,
    pub password: String,
    pub show_password: bool,
    pub errors: SignupErrors,
    pub form_error: Option<String>,
    pub in_flight: bool,
    /// Ultima resposta de disponibilidade: (usuario em minusculas, valido, livre).
    pub check: Option<(String, bool, bool)>,
    /// Usuario cuja checagem falhou (para parar de dizer "Verificando...").
    pub check_failed: Option<String>,
    /// Usuario sendo checado agora e quando o campo mudou pela ultima vez (debounce de 400 ms).
    pub check_in_flight: Option<String>,
    pub edited_at: Option<std::time::Instant>,
}

#[derive(Default)]
pub struct SignupErrors {
    pub display_name: Option<String>,
    pub username: Option<String>,
    pub email: Option<String>,
    pub password: Option<String>,
}

impl SignupForm {
    /// O usuario do formulario: o digitado ou o sugerido a partir do nome de exibicao.
    pub fn username(&self) -> String {
        match &self.typed_username {
            Some(u) => u.trim().to_string(),
            None => username_from_display_name(&self.display_name),
        }
    }
}

/// "João Silva" -> "joao_silva" (o mesmo `usernameFromDisplayName` do site).
pub fn username_from_display_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars().flat_map(|c| c.to_lowercase()) {
        let c = match ch {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c if c.is_ascii_alphanumeric() || c == '_' => c,
            _ => '_',
        };
        if c == '_' && (out.is_empty() || out.ends_with('_')) {
            continue;
        }
        out.push(c);
    }
    let out: String = out.trim_end_matches('_').chars().take(20).collect();
    let out = out.trim_end_matches('_').to_string();
    if out.len() >= 3 {
        out
    } else {
        String::new()
    }
}

pub fn is_valid_username(u: &str) -> bool {
    (3..=20).contains(&u.len()) && u.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

pub fn is_valid_signup_email(e: &str) -> bool {
    let e = e.trim();
    let Some((local, domain)) = e.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !e.chars().any(char::is_whitespace)
        && !domain.contains('@')
        && domain.split_once('.').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
}
#[cfg(feature = "mod_permissoes_chamada")]
use crate::net::protocol::RoomBan;
use crate::net::protocol::{
    is_valid_room_handle, room_handle_from_input, ChatMessage, ChatReplyTo, MusicSource, PeerInfo,
    PlanTier, RoomAdmin, RoomPermissions, ShareBitrate, ShareFps, ShareResolution,
    VideoSource, SCREEN_CHANNELS,
};
#[cfg(feature = "mod_ferramentas")]
use crate::net::room_tools::RoomToolsState;
use crate::net::signaling::{
    now_epoch_ms, spawn_signaling_actor, SignalingCommand, SignalingEvent, SignalingStatus,
};
use crate::net::updater::{AvailableUpdate, UpdateDownloadState, UpdateEvent};
use crate::net::webrtc::{
    channel_keyframe_flag, new_keyframe_signals, spawn_webrtc_actor, AudioFanoutBus,
    KeyframeSignals, RemoteVideoMailbox, StatsTarget, TileStatsSnapshot, VideoFanoutBus,
    VideoRenderPolicyMap, WebRtcCommand, WebRtcEvent, VIEW_POLICY_FOCUSED, VIEW_POLICY_GRID_LARGE,
    VIEW_POLICY_GRID_MULTI, VIEW_POLICY_HIDDEN,
};
use crate::ui::home_view::render_home_view;
#[cfg(feature = "mod_permissoes_chamada")]
use crate::ui::manage_room_modal::ManageRoomView;
#[cfg(feature = "mod_perfil")]
use crate::ui::profile_modal::ProfileTarget;
use crate::ui::room_view::render_room_view;
use crate::ui::theme::apply_golive_theme;
use crate::ui::update_modal::{render_mandatory_update_overlay, render_optional_update_banner};
use crate::win_tray::{
    hide_main_window_win32, sync_autostart_registry, TrayController, TrayEvent,
};

pub const PIP_VIEWPORT_ID_STR: &str = "golive_pip_viewport";

#[derive(Debug, Clone)]
pub struct MediaTileEntry {
    pub tile_id: String,
    pub texture_key: String,
    pub title: String,
    pub badge: String,
    pub is_self: bool,
    pub is_stopped_by_us: bool,
    pub is_resuming: bool,
    pub is_ad_paused: bool,
    pub placeholder_note: Option<String>,
    pub channel: Option<String>,
    pub peer_id: Option<String>,
    pub volume_key: Option<String>,
    pub resolution_label: Option<String>,
    pub tool_id: Option<String>,
    pub tool_kind: Option<String>,
}

pub(crate) enum AuthTaskResult {
    LoginOk(String, AccountInfo),
    LoginErr(String),
    RegisterErr(String),
    /// Resposta de `/auth/username-available` para `username` (`None` = nao deu para saber).
    UsernameCheck {
        username: String,
        answer: Option<(bool, bool)>,
    },
    MeOk(AccountInfo),
    MeErr,
    /// Login social: provedores da API e se a Apple esta liberada no admin.
    OAuthProviders(Vec<(String, String)>, bool),
    /// Login social: erro no passo "Quase la" (criar conta / entrar na existente).
    OAuthStepErr(String),
}

enum MetaPollCmd {
    CheckUpdateNow,
    /// Botao "reload" de um aviso do topo: refaz agora o status do site e os feeds.
    RefreshNow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppSystemTab {
    System,
    Mods,
    About,
}

enum ModMgrEvent {
    CatalogLoaded(Vec<crate::net::updater::RemoteModCatalogItem>),
    BinarySwitchReady(Result<AvailableUpdate, String>),
    ModsAutoUpdated(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserSettingsTab {
    Account,
    Audio,
    Room,
}

enum MetaFeedEvent {
    SiteStatus(Option<crate::net::protocol::SiteStatus>),
    PeopleOnline(Option<u64>),
    Partner(Option<crate::net::protocol::PartnerCardData>),
    GuestPoints(u64),
    AccountPointsOk(AccountInfo),
    PartnerImageReady {
        url: String,
        kind: PartnerImageKind,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    PartnerImageFailed {
        url: String,
    },
    AvatarReady {
        url: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    AvatarFailed {
        url: String,
    },
    /// Imagem qualquer (emoji personalizado, icone de grupo): sem o recorte redondo do avatar.
    ImageReady {
        url: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    ImageFailed {
        url: String,
    },
    #[cfg(feature = "mod_perfil")]
    UserProfileLoaded(String, Result<UserProfileData, String>),
    #[cfg(feature = "mod_perfil")]
    ProfileBannerReady {
        url: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    #[cfg(feature = "mod_perfil")]
    ProfileBannerFailed {
        url: String,
    },
    ShareThumbReady {
        gen: u64,
        key: String,
        width: usize,
        height: usize,
        rgba: Vec<u8>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartnerImageKind {
    Banner,
    Icon,
}

#[repr(C)]
struct WinLocalTime {
    w_year: u16,
    w_month: u16,
    w_day_of_week: u16,
    w_day: u16,
    w_hour: u16,
    w_minute: u16,
    w_second: u16,
    w_milliseconds: u16,
}

#[cfg(target_os = "windows")]
extern "system" {
    fn GetLocalTime(lp_system_time: *mut WinLocalTime);
}

fn current_local_weekday_and_minute() -> (u8, u16) {
    #[cfg(target_os = "windows")]
    unsafe {
        let mut st = std::mem::zeroed::<WinLocalTime>();
        GetLocalTime(&mut st);
        let wd = (st.w_day_of_week.min(6)) as u8;
        let mins = st.w_hour.min(23) * 60 + st.w_minute.min(59);
        (wd, mins)
    }
    #[cfg(not(target_os = "windows"))]
    {
        (0, 12 * 60)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShareTarget {
    Monitor(MonitorTarget),
    Window(WindowTarget),
}

impl ShareTarget {
    pub fn same_source(&self, other: &ShareTarget) -> bool {
        match (self, other) {
            (ShareTarget::Monitor(a), ShareTarget::Monitor(b)) => a.index == b.index,
            (ShareTarget::Window(a), ShareTarget::Window(b)) => a.hwnd == b.hwnd,
            _ => false,
        }
    }

    pub fn short_label(&self) -> String {
        match self {
            ShareTarget::Monitor(m) => format!("Tela {}", m.index + 1),
            ShareTarget::Window(w) => {
                if !w.process_name.is_empty() {
                    w.process_name.clone()
                } else {
                    w.title.clone()
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharePickerTab {
    Monitors,
    Windows,
}

pub struct ActiveScreenWorker {
    pub slot: String,
    pub target: ShareTarget,
    pub target_label: String,
    pub has_audio: bool,
    pub output_width: u32,
    pub output_height: u32,
    /// Comecou usando algo exclusivo do Pro (resolucao, fps ou bitrate). Se o plano cair
    /// (logout, Pro expirado), `enforce_plan_limits` reinicia a transmissao no limite gratuito.
    quality: (ShareResolution, ShareFps, ShareBitrate),
    preview_enabled: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    join_handle: Option<std::thread::JoinHandle<()>>,
    audio_join_handle: Option<std::thread::JoinHandle<()>>,
}

pub(crate) struct CapturedScreenTick {
    pub(crate) slot: String,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) rgba: Vec<u8>,
}

#[cfg(feature = "mod_perfil")]
pub enum ProfileModActionEvent {
    BadgesLoaded(Result<Vec<crate::net::auth::ProfileBadgeInfo>, String>),
    PrivacyLoaded(Result<String, String>),
    Mutated {
        reload_uid: Option<String>,
        refresh_me: bool,
        msg: String,
    },
    Err(String),
}

#[cfg(feature = "mod_perfil")]
pub struct ProfileModState {
    pub open_profile_target: Option<ProfileTarget>,
    pub profile_cache: HashMap<String, UserProfileData>,
    pub profile_loading_id: Option<String>,
    pub profile_error: Option<String>,
    pub profile_banner_textures: HashMap<String, egui::TextureHandle>,
    pub profile_banner_in_flight: HashSet<String>,
    pub badges_catalog: Vec<crate::net::auth::ProfileBadgeInfo>,
    pub badges_requested: bool,
    pub comment_privacy: Option<String>,
    pub comment_draft: String,
    pub editing_self: bool,
    pub edit_display_name: String,
    pub edit_username: String,
    pub edit_bio: String,
    pub edit_pronouns: String,
    pub edit_square: bool,
    pub action_busy: bool,
    pub action_status: Option<String>,
    pub action_tx: mpsc::UnboundedSender<ProfileModActionEvent>,
    pub action_rx: mpsc::UnboundedReceiver<ProfileModActionEvent>,
}

#[cfg(feature = "mod_perfil")]
impl ProfileModState {
    pub fn new() -> Self {
        let (action_tx, action_rx) = mpsc::unbounded_channel();
        Self {
            open_profile_target: None,
            profile_cache: HashMap::new(),
            profile_loading_id: None,
            profile_error: None,
            profile_banner_textures: HashMap::new(),
            profile_banner_in_flight: HashSet::new(),
            badges_catalog: Vec::new(),
            badges_requested: false,
            comment_privacy: None,
            comment_draft: String::new(),
            editing_self: false,
            edit_display_name: String::new(),
            edit_username: String::new(),
            edit_bio: String::new(),
            edit_pronouns: String::new(),
            edit_square: false,
            action_busy: false,
            action_status: None,
            action_tx,
            action_rx,
        }
    }
}

#[cfg(feature = "mod_permissoes_chamada")]
pub struct ManageRoomModState {
    pub show_manage_room_modal: bool,
    pub manage_room_view: ManageRoomView,
    pub manage_room_limit_draft: String,
    pub room_bans: Vec<RoomBan>,
}

#[cfg(feature = "mod_permissoes_chamada")]
impl ManageRoomModState {
    pub fn new() -> Self {
        Self {
            show_manage_room_modal: false,
            manage_room_view: ManageRoomView::Menu,
            manage_room_limit_draft: String::new(),
            room_bans: Vec::new(),
        }
    }
}

pub struct GoLiveLiteApp {
    pub rt: Arc<tokio::runtime::Runtime>,
    pub egui_ctx: egui::Context,
    pub config: AppConfig,

    // Home & Auth
    pub room_input: String,
    pub home_error: Option<String>,
    pub show_login_box: bool,
    /// Login social (Google, Discord, Apple): so existe com o modal de conta aberto ou esperando o navegador.
    pub oauth: Option<Box<crate::ui::oauth_login::OAuthState>>,
    pub login_username: String,
    pub login_password: String,
    pub login_error: Option<String>,
    pub login_in_flight: bool,
    /// `Some` = o modal de conta esta em "Criar conta" (em vez de "Entrar na conta").
    pub signup: Option<Box<SignupForm>>,
    pub logged_account: Option<AccountInfo>,
    auth_rx: mpsc::UnboundedReceiver<AuthTaskResult>,
    pub(crate) auth_tx: mpsc::UnboundedSender<AuthTaskResult>,

    // Sinalizacao & Sala
    sig_tx: mpsc::UnboundedSender<SignalingCommand>,
    sig_rx: mpsc::UnboundedReceiver<SignalingEvent>,
    pub signaling_status: SignalingStatus,
    pub current_room: Option<String>,
    pub self_id: Option<String>,
    pub self_user_id: Option<String>,
    pub peers: Vec<PeerInfo>,
    pub chat_messages: Vec<ChatMessage>,
    pub typing_peer_ids: HashSet<String>,
    pub chat_blocked_message: Option<String>,
    pub video_sources: Vec<VideoSource>,
    pub room_music: Option<MusicSource>,
    pub device_conflict: Option<(u32, u32)>,
    pub room_banner_error: Option<String>,
    pub server_clock_offset_ms: i64,
    pub room_owner_id: Option<String>,
    pub room_admins: Vec<RoomAdmin>,
    pub room_silenced: Vec<String>,
    pub room_description: String,
    pub room_category: Option<String>,
    pub room_description_draft: String,
    pub room_member_limit: Option<u32>,
    pub room_capture_protected: bool,
    pub room_capture_watermark: bool,
    pub protected_room_blocked: Option<String>,
    pub room_permissions: RoomPermissions,
    pub room_theme_id: Option<String>,
    pub room_location: Option<(f64, f64)>,
    pub self_device_no: Option<u32>,
    pub guest_points: u64,
    pub chat_notifications_muted: bool,

    // Chat UI
    pub chat_draft: String,
    pub chat_reply_to: Option<ChatReplyTo>,
    pub chat_was_typing: bool,
    pub right_tab_room: bool,

    // Icone, Top Warns, Anuncios & Online
    pub brand_icon_tex: Option<egui::TextureHandle>,
    meta_tx: mpsc::UnboundedSender<MetaFeedEvent>,
    meta_rx: mpsc::UnboundedReceiver<MetaFeedEvent>,
    pub site_status: Option<crate::net::protocol::SiteStatus>,
    pub announcement: Option<crate::net::protocol::Announcement>,
    pub announcement_live: bool,
    last_announcement_view_id: Option<String>,
    /// Aviso "reload" nao persistente: fica escondido nas proximas vezes, mas aparece nesta sessao.
    announcement_once_id: Option<String>,
    /// Ultimo aviso que ja tocou o som (o site toca uma vez por id, nao a cada edicao).
    announcement_sound_id: Option<String>,
    /// Aviso dispensado no "x": continua consultavel na central de avisos (sino).
    pub dismissed_announcement: Option<crate::net::protocol::Announcement>,
    pub partner_data: Option<crate::net::protocol::PartnerCardData>,
    partner_current_id: Arc<std::sync::Mutex<Option<String>>>,
    shared_account_token: Arc<std::sync::Mutex<Option<String>>>,
    shared_guest_token: Arc<std::sync::Mutex<Option<String>>>,
    pub show_partner_house_override: bool,
    pub people_online: Option<u64>,
    pub partner_banner_tex: Option<egui::TextureHandle>,
    pub partner_icon_tex: Option<egui::TextureHandle>,
    partner_banner_url_loaded: Option<String>,
    partner_icon_url_loaded: Option<String>,
    partner_image_in_flight: HashSet<String>,
    avatar_textures: HashMap<String, egui::TextureHandle>,
    default_avatar_tex: Option<egui::TextureHandle>,
    #[cfg(feature = "mod_ferramentas")]
    wb_image_textures: HashMap<String, egui::TextureHandle>,
    avatar_in_flight: HashSet<String>,
    /// Ordem de uso dos avatares (o mais antigo sai primeiro quando o cache enche).
    avatar_lru: std::collections::VecDeque<String>,
    /// Avatares que falharam e quando: so tenta de novo depois de 2 minutos (antes, uma falha
    /// virava download a cada quadro).
    avatar_failed: HashMap<String, std::time::Instant>,
    /// Imagens que nao sao avatar (emojis personalizados, icones de grupo), com o mesmo cuidado:
    /// LRU de 96, 4 downloads por vez e espera de 2 min depois de uma falha.
    image_textures: HashMap<String, egui::TextureHandle>,
    image_lru: std::collections::VecDeque<String>,
    image_in_flight: HashSet<String>,
    image_failed: HashMap<String, std::time::Instant>,
    last_partner_view_id: Option<String>,
    last_partner_session_view_id: Option<String>,
    pub room_link_copied_until_ms: u64,

    // Atualizacao remota
    pub available_update: Option<AvailableUpdate>,
    pub update_state: UpdateDownloadState,
    pub update_dismissed_session: bool,
    update_tx: mpsc::UnboundedSender<UpdateEvent>,
    update_rx: mpsc::UnboundedReceiver<UpdateEvent>,
    meta_wake_tx: std::sync::mpsc::Sender<MetaPollCmd>,

    // Bandeja do sistema e ciclo de vida
    tray: TrayController,
    tray_rx: mpsc::UnboundedReceiver<TrayEvent>,
    force_quit_requested: bool,
    pub window_hidden: bool,

    // Audio
    pub mic: Arc<MicCapture>,
    pub mixer: Arc<AudioMixer>,

    // WebRTC & Video
    webrtc_tx: mpsc::UnboundedSender<WebRtcCommand>,
    webrtc_rx: mpsc::UnboundedReceiver<WebRtcEvent>,
    ice_servers_cache: Arc<std::sync::Mutex<Vec<crate::net::protocol::IceServerConfig>>>,
    keyframe_signals: KeyframeSignals,
    policy_map: VideoRenderPolicyMap,
    pub enabled_grid_preview_tiles: HashSet<String>,
    pub texture_pool: VideoTexturePool,
    remote_resolutions: HashMap<(String, String), (usize, usize)>,
    stopped_remote_tiles: HashSet<(String, String)>,
    resuming_remote_tiles: HashSet<(String, String)>,

    // Transmissao Local de Tela / Janela (Free 2 / Pro Multi-Tela) e Camera
    pub available_monitors: Vec<MonitorTarget>,
    pub available_windows: Vec<WindowTarget>,
    pub picker_selected_target: Option<ShareTarget>,
    pub share_picker_tab: SharePickerTab,
    pub share_thumb_textures: HashMap<String, egui::TextureHandle>,
    share_thumb_gen: Arc<AtomicU64>,
    pub active_screen_slots: Vec<ActiveScreenWorker>,
    pub(crate) audio_bus: AudioFanoutBus,
    pub(crate) video_bus: VideoFanoutBus,
    remote_video_mailbox: RemoteVideoMailbox,
    pub(crate) local_preview_mailbox: Arc<std::sync::Mutex<HashMap<String, CapturedScreenTick>>>,
    pub cached_mic_devices: Vec<String>,
    pub cached_speaker_devices: Vec<String>,
    pub cached_camera_devices: Vec<CameraDevice>,
    pub camera_active: bool,
    #[cfg(feature = "mod_chat_avancado")]
    pub pending_chat_photo: bool,
    camera_stop_flag: Option<Arc<AtomicBool>>,
    camera_join_handle: Option<std::thread::JoinHandle<()>>,

    // Layout & Popovers
    pub left_sidebar_collapsed: bool,
    pub right_sidebar_collapsed: bool,
    pub focused_tile_id: Option<String>,
    pub hyperfocus_tile_id: Option<String>,
    /// Area do palco no ultimo frame (o painel de Ferramentas fica sobre ela, como no site).
    pub stage_rect: Option<egui::Rect>,
    pub fullscreen_tile_id: Option<String>,
    was_os_fullscreen: bool,
    pub pip_tile_id: Option<String>,
    pub tile_orientations: HashMap<String, crate::ui::video_tile::TileOrientation>,
    pub open_orientation_tile_id: Option<String>,
    pub tile_zooms: HashMap<String, f32>,
    pub obs_copied_tile_until: Option<(String, u64)>,
    pub recv_wait_timers: HashMap<(String, String), (Instant, u8)>,
    pub home_room_private: bool,
    pub home_private_create: bool,
    pub home_user_menu_open: bool,
    pub participant_menu_peer_id: Option<String>,
    pub participant_menu_pos: Option<egui::Pos2>,
    pub show_mic_popover: bool,
    pub show_speaker_popover: bool,
    pub show_camera_popover: bool,
    pub show_share_settings_modal: bool,
    pub show_stream_quality_modal: bool,
    pub show_stop_screens_popover: bool,
    #[cfg(feature = "mod_midia_sala")]
    pub pending_embed_watch: Option<crate::ui::embed_player::PendingEmbedWatch>,
    #[cfg(feature = "mod_midia_sala")]
    pub embed_player: Option<crate::ui::embed_player::InAppEmbedPlayer>,
    #[cfg(feature = "mod_midia_sala")]
    pub embed_player_error: Option<String>,
    #[cfg(feature = "mod_permissoes_chamada")]
    pub manage_room_mod: Option<Box<ManageRoomModState>>,
    #[cfg(feature = "mod_ferramentas")]
    pub room_tools: Option<Box<RoomToolsState>>,
    #[cfg(feature = "mod_perfil")]
    pub profile_mod: Option<Box<ProfileModState>>,
    /// Modificacao "Amigos": so existe com ela instalada e uma conta logada.
    #[cfg(feature = "mod_amigos")]
    pub amigos: Option<Box<crate::ui::friends_view::AmigosState>>,
    #[cfg(feature = "mod_temas")]
    pub themes_mod: Option<Box<crate::ui::themes_view::ThemesState>>,
    pub pro_page: Option<Box<crate::ui::pro_view::ProPageState>>,
    pub gift: Option<Box<crate::ui::gift_view::GiftState>>,
    pub gift_toast: Option<crate::ui::gift_view::GiftToast>,
    #[cfg(feature = "mod_loja")]
    pub store_mod: Option<Box<crate::ui::store_view::StoreState>>,
    #[cfg(feature = "mod_paginas_golive")]
    pub pages_mod: Option<Box<crate::ui::pages_view::PagesState>>,
    #[cfg(feature = "mod_mensagens")]
    pub dm_mod: Option<Box<crate::ui::dm_view::DmCallState>>,
    /// "Paginas do Go Live": a chamada continua enquanto a pessoa navega (a sala sai da tela e
    /// fica a barra de `call_dock` no canto). Sem a modificacao fica sempre `false`.
    pub room_docked: bool,
    pub call_dock_expanded: bool,
    /// Nome mostrado na barra (ex.: o canal de voz de um grupo); `None` usa o nome da sala.
    pub call_dock_label: Option<String>,
    #[cfg(feature = "mod_grupos")]
    pub groups_mod: Option<Box<crate::ui::groups_view::GroupsModState>>,
    #[cfg(feature = "mod_gravacao")]
    pub recording_mod: Option<Box<crate::media::recorder::RecordingModState>>,
    #[cfg(feature = "mod_midia_sala")]
    pub room_media_mod: Option<Box<crate::ui::room_media_view::RoomMediaModState>>,
    #[cfg(feature = "mod_midia_sala")]
    pub room_media_add: Option<Box<crate::ui::room_media_add::AddMediaState>>,
    #[cfg(feature = "mod_midia_sala")]
    pub local_media: Option<Box<crate::media::local_media_player::LocalMediaManager>>,
    #[cfg(feature = "mod_controle_remoto")]
    pub remote_ctrl_mod: Option<Box<crate::ui::remote_ctrl_view::RemoteCtrlModState>>,
    #[cfg(feature = "mod_chat_avancado")]
    pub chat_adv: Option<Box<crate::ui::chat_adv_view::ChatAdvState>>,
    #[cfg(feature = "mod_modo_streamer")]
    pub streamer_mod: Option<Box<crate::ui::streamer_mode_modal::StreamerModeModState>>,
    #[cfg(feature = "mod_atalhos")]
    pub shortcuts_mod: Option<Box<crate::ui::shortcuts_modal::ShortcutsModState>>,
    #[cfg(feature = "mod_efeitos_sonoros")]
    pub sound_fx: Option<Box<crate::media::sound_effects::SoundEffectsState>>,
    #[cfg(feature = "mod_efeitos_sonoros")]
    pub stream_summary: Option<Box<crate::ui::stream_summary_modal::StreamSummaryTracker>>,
    #[cfg(feature = "mod_discord_rpc")]
    pub discord_rpc_mod: Option<Box<crate::net::discord_rpc::DiscordRpcState>>,
    pub show_discord_rpc_modal: bool,
    #[cfg(feature = "mod_efeitos_camera")]
    pub camera_effects_mod: Option<Box<crate::ui::camera_effects_panel::CameraEffectsModState>>,
    #[cfg(feature = "mod_camera_celular")]
    pub phone_cam_mod: Option<Box<crate::net::phone_camera::PhoneCamModState>>,
    #[cfg(feature = "mod_camera_celular")]
    pub phone_cam_video_active: Arc<AtomicBool>,
    #[cfg(feature = "mod_camera_celular")]
    pub phone_cam_mic_active: Arc<AtomicBool>,
    #[cfg(feature = "mod_telas_completas")]
    pub native_pages_mod: Option<Box<crate::ui::native_pages_view::NativePagesState>>,
    pub shared_want_mods: Arc<AtomicBool>,
    pub shared_installed_mods: Arc<std::sync::Mutex<Vec<String>>>,
    pub mod_catalog: Vec<crate::net::updater::RemoteModCatalogItem>,
    pub mod_selection_draft: HashSet<String>,
    pub mod_manager_loading: bool,
    pub mod_manager_status: Option<String>,
    mod_mgr_tx: mpsc::UnboundedSender<ModMgrEvent>,
    mod_mgr_rx: mpsc::UnboundedReceiver<ModMgrEvent>,
    pub show_user_settings_modal: bool,
    pub user_settings_tab: UserSettingsTab,
    pub show_app_system_modal: bool,
    pub show_room_more_menu: bool,
    pub app_system_tab: AppSystemTab,
    pub show_alerts_popover: bool,
    pub copied_feedback_until_ms: u64,
    pub open_stats_tile_id: Option<String>,
    pub active_stats_snapshot: Option<TileStatsSnapshot>,
    pub stats_copied_until_ms: u64,
}

impl GoLiveLiteApp {
    pub fn new(cc: &eframe::CreationContext<'_>, start_hidden: bool) -> Self {
        apply_golive_theme(&cc.egui_ctx);

        // Runtime Tokio enxuto (2 threads fixas, stacks compactas) para poupar memoria
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .max_blocking_threads(4)
                .thread_stack_size(512 * 1024)
                .enable_all()
                .build()
                .expect("Falha ao criar Tokio runtime"),
        );
        std::thread::Builder::new()
            .name("golive-trim".into())
            .spawn(|| {
                // A partida tem tres picos: contexto OpenGL/fontes (~2s), feeds + banner de
                // parceiro decodificado (~3-6s) e checagem de atualizacao (~5s). Devolver as
                // paginas depois de cada um faz o app chegar no repouso logo, nao "apos um tempo".
                // Medido: 238 MB aos 2s sem isso (pico de criacao do GL), 26-28 MB depois.
                for wait_ms in [900u64, 1300, 4000, 9000] {
                    std::thread::sleep(Duration::from_millis(wait_ms));
                    crate::win_tray::trim_process_working_set();
                }
            })
            .ok();

        let config = AppConfig::load();
        if config.start_with_windows {
            let _ = sync_autostart_registry(true);
        }
        let (tray, tray_rx) = TrayController::spawn(
            cc.egui_ctx.clone(),
            config.start_with_windows,
            config.minimize_to_tray_on_close,
        );
        let room_input = config.last_room.clone();
        let enable_tools_mod =
            cfg!(feature = "mod_ferramentas") && config.has_modification(MOD_FERRAMENTAS);
        let enable_perms_mod = cfg!(feature = "mod_permissoes_chamada")
            && config.has_modification(MOD_PERMISSOES_CHAMADA);
        #[cfg(feature = "mod_perfil")]
        let enable_perfil_mod = cfg!(feature = "mod_perfil") && config.has_modification(MOD_PERFIL);
        let (sig_tx, sig_rx) = spawn_signaling_actor(
            &rt,
            cc.egui_ctx.clone(),
            enable_tools_mod,
            enable_perms_mod,
        );

        // AudioMixer iniciado sob demanda apenas ao entrar na sala (economiza CPU/threads/WASAPI na Home)
        let mixer = Arc::new(AudioMixer::new());
        mixer.deafened.store(config.mics_muted, Ordering::Relaxed);

        let (mic_frame_tx, mic_frame_rx) = std::sync::mpsc::sync_channel::<CapturedAudioFrame>(12);
        let mic = Arc::new(MicCapture::new(mic_frame_tx));
        mic.state.set_gain(config.mic_gain);
        mic.state.set_vad_threshold(config.mic_vad_threshold);
        mic.state
            .push_to_talk
            .store(config.push_to_talk_enabled, Ordering::Relaxed);
        mic.state
            .ptt_vk
            .store(config.push_to_talk_vk as u32, Ordering::Relaxed);
        mic.state
            .set_noise_suppression(config.noise_suppression_enabled);

        let keyframe_signals = new_keyframe_signals();
        let policy_map = VideoRenderPolicyMap::new();
        let (webrtc_tx, webrtc_rx, audio_bus, video_bus, remote_video_mailbox) =
            spawn_webrtc_actor(
                &rt,
                sig_tx.clone(),
                mixer.clone(),
                cc.egui_ctx.clone(),
                keyframe_signals.clone(),
                mic_frame_rx,
                policy_map.clone(),
            );

        let (auth_tx, auth_rx) = mpsc::unbounded_channel::<AuthTaskResult>();
        let local_preview_mailbox = Arc::new(std::sync::Mutex::new(HashMap::new()));

        let sig_url = signaling_ws_url();

        // Restaura conta automaticamente em background se houver token salvo
        if let Some(ref tok) = config.account_token {
            let ws = sig_url.clone();
            let t = tok.clone();
            let atx = auth_tx.clone();
            let ctx_clone = cc.egui_ctx.clone();
            std::thread::spawn(move || {
                match fetch_me(&ws, &t) {
                    Ok(acc) => {
                        let _ = atx.send(AuthTaskResult::MeOk(acc));
                    }
                    Err(_) => {
                        let _ = atx.send(AuthTaskResult::MeErr);
                    }
                }
                ctx_clone.request_repaint();
            });
        }

        let (meta_tx, meta_rx) = mpsc::unbounded_channel();
        let (update_tx, update_rx) = mpsc::unbounded_channel();
        let (mod_mgr_tx, mod_mgr_rx) = mpsc::unbounded_channel();
        let (meta_wake_tx, meta_wake_rx) = std::sync::mpsc::channel();
        let partner_current_id = Arc::new(std::sync::Mutex::new(None::<String>));
        let shared_account_token = Arc::new(std::sync::Mutex::new(config.account_token.clone()));
        let shared_guest_token = Arc::new(std::sync::Mutex::new(config.guest_token.clone()));
        let shared_want_mods = Arc::new(AtomicBool::new(!config.enabled_modifications.is_empty()));
        let shared_installed_mods = Arc::new(std::sync::Mutex::new(
            config.enabled_modifications.clone(),
        ));
        let mod_selection_draft: HashSet<String> =
            config.enabled_modifications.iter().cloned().collect();
        spawn_meta_feed_poller(
            crate::config::signaling_ws_url(),
            meta_tx.clone(),
            update_tx.clone(),
            mod_mgr_tx.clone(),
            meta_wake_rx,
            Arc::clone(&partner_current_id),
            Arc::clone(&shared_account_token),
            Arc::clone(&shared_guest_token),
            Arc::clone(&shared_want_mods),
            Arc::clone(&shared_installed_mods),
            cc.egui_ctx.clone(),
        );

        let initial_announcement = config
            .persistent_announcement
            .clone()
            .filter(|a| {
                a.is_valid_banner()
                    && !config.hidden_announcement_ids.iter().any(|h| h == &a.id)
            });

        // Conecta WebSocket em background logo ao abrir o app para receber Top Warns / Partner ao vivo
        if config.account_token.is_some()
            || config.guest_token.is_some()
            || !config.display_name.trim().is_empty()
        {
            let conn_name = if config.display_name.trim().is_empty() {
                "UsuarioLite".to_string()
            } else {
                config.display_name.clone()
            };
            let _ = sig_tx.send(SignalingCommand::Connect {
                ws_url: crate::config::signaling_ws_url(),
                name: conn_name,
                client_id: config.client_id.clone(),
                token: config
                    .account_token
                    .clone()
                    .or_else(|| config.guest_token.clone()),
                install_id: config.install_id.clone(),
                device_id: config.device_id.clone(),
            });
        }

        let brand_icon_tex = Some(crate::ui::app_icon::load_brand_icon_texture(
            &cc.egui_ctx,
            64,
        ));

        let monitors = list_monitors();

        Self {
            rt,
            egui_ctx: cc.egui_ctx.clone(),
            config,
            room_input,
            home_error: None,
            show_login_box: false,
            oauth: None,
            login_username: String::new(),
            login_password: String::new(),
            login_error: None,
            login_in_flight: false,
            signup: None,
            logged_account: None,
            auth_rx,
            auth_tx,
            sig_tx,
            sig_rx,
            signaling_status: SignalingStatus::Idle,
            current_room: None,
            self_id: None,
            self_user_id: None,
            peers: Vec::new(),
            chat_messages: Vec::new(),
            typing_peer_ids: HashSet::new(),
            chat_blocked_message: None,
            right_tab_room: false,
            brand_icon_tex,
            meta_tx,
            meta_rx,
            site_status: None,
            announcement: initial_announcement,
            announcement_live: false,
            last_announcement_view_id: None,
            announcement_once_id: None,
            announcement_sound_id: None,
            dismissed_announcement: None,
            partner_data: None,
            partner_current_id,
            shared_account_token,
            shared_guest_token,
            show_partner_house_override: false,
            people_online: None,
            partner_banner_tex: None,
            partner_icon_tex: None,
            partner_banner_url_loaded: None,
            partner_icon_url_loaded: None,
            partner_image_in_flight: HashSet::new(),
            avatar_textures: HashMap::new(),
            default_avatar_tex: None,
            #[cfg(feature = "mod_ferramentas")]
            wb_image_textures: HashMap::new(),
            avatar_in_flight: HashSet::new(),
            avatar_lru: std::collections::VecDeque::new(),
            avatar_failed: HashMap::new(),
            image_textures: HashMap::new(),
            image_lru: std::collections::VecDeque::new(),
            image_in_flight: HashSet::new(),
            image_failed: HashMap::new(),
            last_partner_view_id: None,
            last_partner_session_view_id: None,
            room_link_copied_until_ms: 0,
            available_update: None,
            update_state: UpdateDownloadState::Idle,
            update_dismissed_session: false,
            update_tx,
            update_rx,
            meta_wake_tx,
            tray,
            tray_rx,
            force_quit_requested: false,
            window_hidden: start_hidden,
            video_sources: Vec::new(),
            room_music: None,
            device_conflict: None,
            room_banner_error: None,
            server_clock_offset_ms: 0,
            room_owner_id: None,
            room_admins: Vec::new(),
            room_silenced: Vec::new(),
            room_description: String::new(),
            room_category: None,
            room_description_draft: String::new(),
            room_member_limit: None,
            room_capture_protected: false,
            room_capture_watermark: false,
            protected_room_blocked: None,
            room_permissions: RoomPermissions::all_allowed(),
            room_theme_id: None,
            room_location: None,
            self_device_no: None,
            guest_points: 0,
            chat_notifications_muted: false,
            chat_draft: String::new(),
            chat_reply_to: None,
            chat_was_typing: false,
            mic,
            mixer,
            webrtc_tx,
            webrtc_rx,
            ice_servers_cache: Arc::new(std::sync::Mutex::new(Vec::new())),
            keyframe_signals,
            policy_map,
            enabled_grid_preview_tiles: HashSet::new(),
            texture_pool: VideoTexturePool::new(),
            remote_resolutions: HashMap::new(),
            stopped_remote_tiles: HashSet::new(),
            resuming_remote_tiles: HashSet::new(),
            available_monitors: monitors,
            available_windows: Vec::new(),
            picker_selected_target: None,
            share_picker_tab: SharePickerTab::Monitors,
            share_thumb_textures: HashMap::new(),
            share_thumb_gen: Arc::new(AtomicU64::new(0)),
            active_screen_slots: Vec::new(),
            audio_bus,
            video_bus,
            remote_video_mailbox,
            local_preview_mailbox,
            cached_mic_devices: Vec::new(),
            cached_speaker_devices: Vec::new(),
            cached_camera_devices: Vec::new(),
            camera_active: false,
            #[cfg(feature = "mod_chat_avancado")]
            pending_chat_photo: false,
            camera_stop_flag: None,
            camera_join_handle: None,
            left_sidebar_collapsed: false,
            right_sidebar_collapsed: false,
            focused_tile_id: None,
            hyperfocus_tile_id: None,
            stage_rect: None,
            fullscreen_tile_id: None,
            was_os_fullscreen: false,
            pip_tile_id: None,
            tile_orientations: HashMap::new(),
            open_orientation_tile_id: None,
            tile_zooms: HashMap::new(),
            obs_copied_tile_until: None,
            recv_wait_timers: HashMap::new(),
            home_room_private: false,
            home_private_create: false,
            home_user_menu_open: false,
            participant_menu_peer_id: None,
            participant_menu_pos: None,
            show_mic_popover: false,
            show_speaker_popover: false,
            show_camera_popover: false,
            show_share_settings_modal: false,
            show_stream_quality_modal: false,
            show_stop_screens_popover: false,
            #[cfg(feature = "mod_midia_sala")]
            pending_embed_watch: None,
            #[cfg(feature = "mod_midia_sala")]
            embed_player: None,
            #[cfg(feature = "mod_midia_sala")]
            embed_player_error: None,
            #[cfg(feature = "mod_permissoes_chamada")]
            manage_room_mod: if enable_perms_mod {
                Some(Box::new(ManageRoomModState::new()))
            } else {
                None
            },
            #[cfg(feature = "mod_ferramentas")]
            room_tools: if enable_tools_mod {
                Some(Box::new(RoomToolsState::new()))
            } else {
                None
            },
            #[cfg(feature = "mod_perfil")]
            profile_mod: if enable_perfil_mod {
                Some(Box::new(ProfileModState::new()))
            } else {
                None
            },
            #[cfg(feature = "mod_amigos")]
            amigos: None,
            #[cfg(feature = "mod_temas")]
            themes_mod: None,
            pro_page: None,
            gift: None,
            gift_toast: None,
            #[cfg(feature = "mod_loja")]
            store_mod: None,
            #[cfg(feature = "mod_paginas_golive")]
            pages_mod: None,
            #[cfg(feature = "mod_mensagens")]
            dm_mod: None,
            room_docked: false,
            call_dock_expanded: false,
            call_dock_label: None,
            #[cfg(feature = "mod_grupos")]
            groups_mod: None,
            #[cfg(feature = "mod_gravacao")]
            recording_mod: None,
            #[cfg(feature = "mod_midia_sala")]
            room_media_mod: None,
            #[cfg(feature = "mod_midia_sala")]
            room_media_add: None,
            #[cfg(feature = "mod_midia_sala")]
            local_media: None,
            #[cfg(feature = "mod_controle_remoto")]
            remote_ctrl_mod: None,
            #[cfg(feature = "mod_chat_avancado")]
            chat_adv: None,
            #[cfg(feature = "mod_modo_streamer")]
            streamer_mod: None,
            #[cfg(feature = "mod_atalhos")]
            shortcuts_mod: None,
            #[cfg(feature = "mod_efeitos_sonoros")]
            sound_fx: None,
            #[cfg(feature = "mod_efeitos_sonoros")]
            stream_summary: None,
            #[cfg(feature = "mod_discord_rpc")]
            discord_rpc_mod: None,
            show_discord_rpc_modal: false,
            #[cfg(feature = "mod_efeitos_camera")]
            camera_effects_mod: None,
            #[cfg(feature = "mod_camera_celular")]
            phone_cam_mod: None,
            #[cfg(feature = "mod_camera_celular")]
            phone_cam_video_active: Arc::new(AtomicBool::new(false)),
            #[cfg(feature = "mod_camera_celular")]
            phone_cam_mic_active: Arc::new(AtomicBool::new(false)),
            #[cfg(feature = "mod_telas_completas")]
            native_pages_mod: None,
            shared_want_mods,
            shared_installed_mods,
            mod_catalog: Vec::new(),
            mod_selection_draft,
            mod_manager_loading: false,
            mod_manager_status: None,
            mod_mgr_tx,
            mod_mgr_rx,
            show_user_settings_modal: false,
            user_settings_tab: UserSettingsTab::Account,
            show_app_system_modal: false,
            show_room_more_menu: false,
            app_system_tab: AppSystemTab::System,
            show_alerts_popover: false,
            copied_feedback_until_ms: 0,
            open_stats_tile_id: None,
            active_stats_snapshot: None,
            stats_copied_until_ms: 0,
        }
    }

    pub fn effective_name(&self) -> &str {
        if let Some(ref acc) = self.logged_account {
            &acc.display_name
        } else {
            &self.config.display_name
        }
    }

    pub fn sig_sender(&self) -> mpsc::UnboundedSender<SignalingCommand> {
        self.sig_tx.clone()
    }

    pub fn ice_servers_snapshot(&self) -> Vec<crate::net::protocol::IceServerConfig> {
        self.ice_servers_cache
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn current_plan_tier(&self) -> PlanTier {
        if let Some(ref acc) = self.logged_account {
            PlanTier::from_flags(&acc.flags, true)
        } else {
            PlanTier::from_flags(&[], false)
        }
    }

    pub fn has_feature(&self, feature: &str) -> bool {
        self.logged_account
            .as_ref()
            .is_some_and(|acc| acc.features.iter().any(|f| f == feature))
    }

    pub fn can_use_resolution(&self, res: ShareResolution) -> bool {
        !res.requires_pro()
            || self.current_plan_tier().is_pro()
            || self.has_feature("quality_2160p")
    }

    pub fn can_use_fps(&self, fps: ShareFps) -> bool {
        !fps.requires_pro()
            || self.current_plan_tier().is_pro()
            || self.has_feature("fps_120")
    }

    /// Troca no config o que o plano atual nao permite pelo maximo gratuito (1080p / 60 fps /
    /// Ultra). Assim a tela de qualidade mostra o que de fato vai ser usado.
    pub fn sanitize_quality_for_plan(&mut self) {
        let mut changed = false;
        if !self.can_use_resolution(self.config.share_resolution) {
            self.config.share_resolution = ShareResolution::P1080;
            changed = true;
        }
        if !self.can_use_fps(self.config.share_fps) {
            self.config.share_fps = ShareFps::Fps60;
            changed = true;
        }
        if !self.can_use_bitrate(self.config.share_bitrate) {
            self.config.share_bitrate = ShareBitrate::Ultra;
            changed = true;
        }
        if changed {
            self.config.save();
        }
    }

    /// Chamado sempre que a conta muda (login, logout, /auth/me, pontos). Sem Pro:
    /// transmissoes que comecaram com qualidade Pro reiniciam no limite gratuito, e telas
    /// acima do limite do plano param. Nao da para seguir em 4K depois de sair da conta.
    pub fn enforce_plan_limits(&mut self) {
        self.sanitize_quality_for_plan();
        let max_screens = self.current_plan_tier().max_screens();
        let excess: Vec<String> = self
            .active_screen_slots
            .iter()
            .skip(max_screens)
            .map(|w| w.slot.clone())
            .collect();
        for slot in excess {
            self.stop_screen_slot(&slot);
        }
        let restart: Vec<(String, ShareTarget)> = self
            .active_screen_slots
            .iter()
            .filter(|w| {
                let (res, fps, br) = w.quality;
                !self.can_use_resolution(res) || !self.can_use_fps(fps) || !self.can_use_bitrate(br)
            })
            .map(|w| (w.slot.clone(), w.target.clone()))
            .collect();
        if restart.is_empty() {
            return;
        }
        for (slot, _) in &restart {
            self.stop_screen_slot(slot);
        }
        for (_, target) in restart {
            self.start_screen_share(target);
        }
        self.room_banner_error = Some(
            "Sua transmissao voltou para a qualidade do plano gratuito (1080p, 60 fps).".to_string(),
        );
    }

    pub fn can_use_bitrate(&self, br: ShareBitrate) -> bool {
        !br.requires_pro()
            || self.current_plan_tier().is_pro()
            || self.has_feature("bitrate_maximo")
    }

    pub fn refresh_share_sources(&mut self) {
        self.available_monitors = list_monitors();
        self.available_windows = list_windows();
        let monitors = &self.available_monitors;
        let windows = &self.available_windows;
        if let Some(ref sel) = self.picker_selected_target {
            let still_exists = match sel {
                ShareTarget::Monitor(m) => monitors.iter().any(|am| am.index == m.index),
                ShareTarget::Window(w) => windows.iter().any(|aw| aw.hwnd == w.hwnd),
            };
            if !still_exists {
                self.picker_selected_target = None;
            }
        }
    }

    pub fn clear_share_thumbnails(&mut self) {
        self.share_thumb_gen.fetch_add(1, Ordering::AcqRel);
        self.share_thumb_textures.clear();
        self.share_thumb_textures.shrink_to_fit();
        self.available_windows.clear();
        self.available_windows.shrink_to_fit();
        self.egui_ctx.request_repaint();
        crate::win_tray::schedule_delayed_memory_trim(Some(self.egui_ctx.clone()));
    }

    pub fn spawn_share_thumbnails_capture(&mut self) {
        let gen = self.share_thumb_gen.fetch_add(1, Ordering::AcqRel) + 1;
        self.share_thumb_textures.clear();

        let monitors = self.available_monitors.clone();
        let windows: Vec<WindowTarget> = self.available_windows.iter().take(16).cloned().collect();
        let gen_ref = Arc::clone(&self.share_thumb_gen);
        let mtx = self.meta_tx.clone();
        let ctx = self.egui_ctx.clone();

        std::thread::Builder::new()
            .name("golive-thumbs".into())
            .spawn(move || {
                for mon in monitors {
                    if gen_ref.load(Ordering::Acquire) != gen {
                        return;
                    }
                    if let Some((width, height, rgba)) = capture_monitor_thumbnail_rgba(&mon, 240, 135)
                    {
                        if gen_ref.load(Ordering::Acquire) != gen {
                            return;
                        }
                        let _ = mtx.send(MetaFeedEvent::ShareThumbReady {
                            gen,
                            key: format!("mon:{}", mon.index),
                            width,
                            height,
                            rgba,
                        });
                        ctx.request_repaint();
                    }
                }
                for win in windows {
                    if gen_ref.load(Ordering::Acquire) != gen {
                        return;
                    }
                    if let Some((width, height, rgba)) =
                        capture_window_thumbnail_rgba(win.hwnd, 240, 135)
                    {
                        if gen_ref.load(Ordering::Acquire) != gen {
                            return;
                        }
                        let _ = mtx.send(MetaFeedEvent::ShareThumbReady {
                            gen,
                            key: format!("win:{}", win.hwnd),
                            width,
                            height,
                            rgba,
                        });
                        ctx.request_repaint();
                    }
                }
            })
            .ok();
    }

    pub fn open_share_picker(&mut self) {
        self.picker_selected_target = None;
        self.refresh_share_sources();
        self.show_mic_popover = false;
        self.show_speaker_popover = false;
        self.show_camera_popover = false;
        self.show_stop_screens_popover = false;
        self.show_stream_quality_modal = false;
        self.show_share_settings_modal = true;
        self.spawn_share_thumbnails_capture();
    }

    pub fn next_free_screen_slot(&self) -> Option<&'static str> {
        let max_screens = self.current_plan_tier().max_screens();
        let active_slots: Vec<&str> = self
            .active_screen_slots
            .iter()
            .map(|w| w.slot.as_str())
            .collect();
        find_free_screen_slot(&active_slots, max_screens)
    }

    pub fn start_account_login(&mut self) {
        if self.login_in_flight {
            return;
        }
        self.login_in_flight = true;
        self.login_error = None;
        let ws = signaling_ws_url();
        let user = self.login_username.clone();
        let pass = self.login_password.clone();
        let atx = self.auth_tx.clone();
        let ctx = self.egui_ctx.clone();

        std::thread::spawn(move || {
            match login_account(&ws, &user, &pass) {
                Ok((tok, acc)) => {
                    let _ = atx.send(AuthTaskResult::LoginOk(tok, acc));
                }
                Err(e) => {
                    let _ = atx.send(AuthTaskResult::LoginErr(e));
                }
            }
            ctx.request_repaint();
        });
    }

    /// Abre o modal de conta direto em "Criar conta".
    pub fn open_signup(&mut self) {
        self.show_login_box = true;
        self.login_error = None;
        self.signup.get_or_insert_with(Default::default);
    }

    /// Valida como o site e manda `POST /auth/register`; deu certo = mesmo caminho do login.
    pub fn start_account_register(&mut self) {
        let Some(form) = self.signup.as_mut() else {
            return;
        };
        if form.in_flight {
            return;
        }
        let username = form.username();
        let taken = form
            .check
            .as_ref()
            .is_some_and(|(u, valid, free)| *u == username.to_lowercase() && *valid && !*free);
        form.errors = SignupErrors {
            display_name: form
                .display_name
                .trim()
                .is_empty()
                .then(|| "Escolha um nome de exibição.".to_string()),
            username: if !is_valid_username(&username) {
                Some("Usuário deve ter 3 a 20 letras, números ou _.".to_string())
            } else if taken {
                Some(format!("@{} já está em uso.", username))
            } else {
                None
            },
            email: (!is_valid_signup_email(&form.email)).then(|| "Informe um e-mail válido.".to_string()),
            password: (form.password.chars().count() < 6)
                .then(|| "Senha deve ter ao menos 6 caracteres.".to_string()),
        };
        form.form_error = None;
        let e = &form.errors;
        if e.display_name.is_some() || e.username.is_some() || e.email.is_some() || e.password.is_some() {
            return;
        }
        form.in_flight = true;
        let ws = signaling_ws_url();
        let (display, email, pass) = (form.display_name.clone(), form.email.clone(), form.password.clone());
        let atx = self.auth_tx.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let _ = match register_account(&ws, &username, &display, &pass, &email) {
                Ok((tok, acc)) => atx.send(AuthTaskResult::LoginOk(tok, acc)),
                Err(e) => atx.send(AuthTaskResult::RegisterErr(e)),
            };
            ctx.request_repaint();
        });
    }

    /// Pergunta se o usuario esta livre 400 ms depois da ultima tecla (uma vez por usuario).
    pub fn poll_username_check(&mut self) {
        let Some(form) = self.signup.as_mut() else {
            return;
        };
        let username = form.username();
        let key = username.to_lowercase();
        if !is_valid_username(&username)
            || form.check.as_ref().is_some_and(|(u, _, _)| *u == key)
            || form.check_failed.as_deref() == Some(key.as_str())
            || form.check_in_flight.as_deref() == Some(key.as_str())
        {
            return;
        }
        let wait = std::time::Duration::from_millis(400);
        let since = form.edited_at.map(|t| t.elapsed()).unwrap_or(wait);
        if since < wait {
            self.egui_ctx.request_repaint_after(wait - since);
            return;
        }
        form.check_in_flight = Some(key.clone());
        let ws = signaling_ws_url();
        let atx = self.auth_tx.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let answer = crate::net::auth::check_username_available(&ws, &key);
            let _ = atx.send(AuthTaskResult::UsernameCheck { username: key, answer });
            ctx.request_repaint();
        });
    }

    pub fn logout_account(&mut self) {
        self.logged_account = None;
        self.enforce_plan_limits();
        #[cfg(feature = "mod_amigos")]
        if self.amigos.take().is_some() {
            self.send_tool_json(serde_json::json!({ "type": "presence-watch", "ids": [] }));
        }
        self.config.account_token = None;
        self.config.save();
        if let Ok(mut guard) = self.shared_account_token.lock() {
            *guard = None;
        }
        let ws = signaling_ws_url();
        let wtx = self.webrtc_tx.clone();
        let ice_cache = Arc::clone(&self.ice_servers_cache);
        std::thread::spawn(move || {
            let ice = fetch_ice_servers(&ws, None);
            if let Ok(mut g) = ice_cache.lock() {
                *g = ice.clone();
            }
            let _ = wtx.send(WebRtcCommand::SetIceServers(ice));
        });
    }

    pub fn join_room_by_input(&mut self) {
        let handle = if !self.home_room_private {
            room_handle_from_input(&self.room_input)
        } else if !self.home_private_create {
            crate::net::protocol::normalize_private_join_handle(&self.room_input)
        } else {
            let parsed = room_handle_from_input(&self.room_input);
            let base = parsed
                .strip_prefix(crate::net::protocol::PRIVATE_ROOM_PREFIX)
                .unwrap_or(&parsed);
            if base.is_empty()
                || base.len() > crate::net::protocol::MAX_PRIVATE_ROOM_NAME_LENGTH
                || !base
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                self.home_error = Some(format!(
                    "Nome da sala privada invalido (1 a {} caracteres: letras, numeros, '-' ou '_').",
                    crate::net::protocol::MAX_PRIVATE_ROOM_NAME_LENGTH
                ));
                return;
            }
            let code = crate::net::protocol::generate_private_room_code();
            crate::net::protocol::to_private_room_handle(base, &code)
        };
        self.join_room_handle(handle);
    }

    pub fn join_room_handle(&mut self, handle: String) {
        if !is_valid_room_handle(&handle) {
            self.home_error = Some(
                "Codigo de sala invalido. Use letras, numeros, '-' ou '_' (max 32 caracteres)."
                    .to_string(),
            );
            return;
        }
        let name = self.effective_name().trim().to_string();
        if name.is_empty() {
            self.home_error = Some("Informe seu nome antes de entrar.".to_string());
            return;
        }

        self.home_error = None;
        self.home_user_menu_open = false;
        self.protected_room_blocked = None;
        self.room_banner_error = None;
        self.device_conflict = None;
        self.config.last_room = handle.clone();
        self.config.record_recent_room(&handle);
        self.config.save();
        let _ = self.mixer.start(self.config.speaker_device_name.as_deref());

        let token = self
            .config
            .account_token
            .clone()
            .or_else(|| self.config.guest_token.clone());

        // Atualiza servidores ICE/TURN ao entrar na sala (credenciais dinamicas do Cloudflare/VPS).
        {
            let ws = signaling_ws_url();
            let acc_tok = self.config.account_token.clone();
            let wtx = self.webrtc_tx.clone();
            let ice_cache = Arc::clone(&self.ice_servers_cache);
            std::thread::spawn(move || {
                let ice = fetch_ice_servers(&ws, acc_tok.as_deref());
                if let Ok(mut g) = ice_cache.lock() {
                    *g = ice.clone();
                }
                let _ = wtx.send(WebRtcCommand::SetIceServers(ice));
            });
        }

        let _ = self.sig_tx.send(SignalingCommand::Connect {
            ws_url: signaling_ws_url(),
            name,
            client_id: self.config.client_id.clone(),
            token,
            install_id: self.config.install_id.clone(),
            device_id: self.config.device_id.clone(),
        });
        let _ = self.sig_tx.send(SignalingCommand::JoinRoom {
            room: handle.clone(),
            confirm_device: false,
            streamer_mode: self.has_modification(MOD_MODO_STREAMER)
                && self.logged_account.is_some()
                && self.config.streamer_mode,
        });
        self.current_room = Some(handle);
    }

    pub fn confirm_device_join(&mut self) {
        self.device_conflict = None;
        let _ = self.sig_tx.send(SignalingCommand::ConfirmDeviceJoin);
    }

    pub fn leave_room(&mut self) {
        self.room_docked = false;
        self.show_room_more_menu = false;
        self.call_dock_label = None;
        self.close_stats_overlay();
        self.stop_all_screen_shares();
        self.stop_camera();
        self.mic.stop();
        #[cfg(feature = "mod_controle_remoto")]
        if let Some(ref mut rc) = self.remote_ctrl_mod {
            rc.leave_room_cleanup(&self.sig_tx, &self.mic);
        }
        let _ = self.webrtc_tx.send(WebRtcCommand::CloseAll);
        let _ = self.sig_tx.send(SignalingCommand::LeaveRoom);

        self.current_room = None;
        self.right_tab_room = false;
        self.last_partner_view_id = None;
        self.room_owner_id = None;
        self.room_admins.clear();
        #[cfg(feature = "mod_permissoes_chamada")]
        if let Some(ref mut m) = self.manage_room_mod {
            m.room_bans.clear();
            m.room_bans.shrink_to_fit();
            m.show_manage_room_modal = false;
            m.manage_room_view = ManageRoomView::Menu;
            m.manage_room_limit_draft.clear();
        }
        self.room_silenced.clear();
        self.room_description.clear();
        self.room_description_draft.clear();
        self.room_category = None;
        self.room_member_limit = None;
        self.room_capture_protected = false;
        self.room_capture_watermark = false;
        self.room_permissions = RoomPermissions::all_allowed();
        self.room_theme_id = None;
        self.room_location = None;
        #[cfg(feature = "mod_gravacao")]
        let stop_rec_notice = if let Some(ref mut rec) = self.recording_mod {
            rec.active_recorders.clear();
            rec.open = false;
            let notice = rec.stop();
            rec.shutdown(&self.mixer, &self.mic);
            notice
        } else {
            None
        };
        #[cfg(feature = "mod_gravacao")]
        if let Some(notice) = stop_rec_notice {
            self.send_ws_json(notice);
        }
        #[cfg(feature = "mod_midia_sala")]
        {
            self.pending_embed_watch = None;
            self.embed_player_error = None;
            if let Some(mut ep) = self.embed_player.take() {
                ep.close();
            }
        }
        #[cfg(feature = "mod_midia_sala")]
        if let Some(ref mut rm) = self.room_media_mod {
            rm.open = false;
        }
        #[cfg(feature = "mod_midia_sala")]
        if let Some(mut lm) = self.local_media.take() {
            lm.stop_all(&self.webrtc_tx, &self.mixer, &self.local_preview_mailbox);
        }
        #[cfg(feature = "mod_efeitos_camera")]
        if let Some(ref mut fx) = self.camera_effects_mod {
            fx.open = false;
        }
        #[cfg(feature = "mod_camera_celular")]
        if let Some(ref mut pc) = self.phone_cam_mod {
            pc.open = false;
            if pc.stream_active {
                pc.stop_phone_stream();
            }
            self.phone_cam_video_active.store(false, Ordering::Release);
            self.phone_cam_mic_active.store(false, Ordering::Release);
        }
        #[cfg(feature = "mod_controle_remoto")]
        if let Some(ref mut rc) = self.remote_ctrl_mod {
            rc.open = false;
            rc.role = crate::net::remote_ctrl::RemoteControlRole::Idle;
        }
        #[cfg(feature = "mod_mensagens")]
        if let Some(ref mut dm) = self.dm_mod {
            dm.ongoing_dm_call = None;
        }
        #[cfg(feature = "mod_chat_avancado")]
        if let Some(ref mut ca) = self.chat_adv {
            ca.reset_room();
        }
        self.show_stream_quality_modal = false;
        self.show_stop_screens_popover = false;
        self.show_share_settings_modal = false;
        self.clear_share_thumbnails();
        if self.user_settings_tab == UserSettingsTab::Room {
            self.user_settings_tab = UserSettingsTab::Account;
        }
        #[cfg(feature = "mod_ferramentas")]
        if let Some(ref mut tools) = self.room_tools {
            tools.reset();
        }
        #[cfg(feature = "mod_perfil")]
        if let Some(ref mut prof) = self.profile_mod {
            prof.open_profile_target = None;
        }
        self.participant_menu_peer_id = None;
        self.participant_menu_pos = None;
        self.show_alerts_popover = false;
        self.peers.clear();
        self.chat_messages.clear();
        self.typing_peer_ids.clear();
        self.video_sources.clear();
        self.room_music = None;
        self.device_conflict = None;
        self.room_banner_error = None;
        self.focused_tile_id = None;
        self.hyperfocus_tile_id = None;
        let ctx = self.egui_ctx.clone();
        self.exit_fullscreen(&ctx);
        self.pip_tile_id = None;
        self.tile_orientations.clear();
        self.open_orientation_tile_id = None;
        self.tile_zooms.clear();
        self.obs_copied_tile_until = None;
        self.stats_copied_until_ms = 0;
        self.stopped_remote_tiles.clear();
        self.resuming_remote_tiles.clear();
        self.remote_resolutions.clear();
        self.recv_wait_timers.clear();
        self.remote_video_mailbox.clear();
        if let Ok(mut guard) = self.local_preview_mailbox.lock() {
            guard.clear();
            guard.shrink_to_fit();
        }
        self.texture_pool.clear();
        crate::ui::native_emoji::clear_cache();
        // Estado por widget que o egui guarda para sempre (cursor de cada campo, rolagem de cada
        // lista, cada mensagem/tile/bloco ja visto): sem isso cresce a cada sala e nunca volta.
        self.egui_ctx.memory_mut(|m| m.data.clear());
        self.mixer.clear();
        self.mixer.stop();
        self.policy_map.clear();
        self.enabled_grid_preview_tiles.clear();

        // Libera texturas e caches de sala/perfis/parceiros para retornar ao baseline minimo de RAM na Home
        self.partner_banner_tex = None;
        self.partner_icon_tex = None;
        self.partner_banner_url_loaded = None;
        self.partner_icon_url_loaded = None;
        self.partner_image_in_flight.clear();
        #[cfg(feature = "mod_perfil")]
        if let Some(ref mut prof) = self.profile_mod {
            prof.profile_cache.clear();
            prof.profile_cache.shrink_to_fit();
            prof.profile_banner_textures.clear();
            prof.profile_banner_textures.shrink_to_fit();
            prof.profile_banner_in_flight.clear();
        }
        #[cfg(feature = "mod_ferramentas")]
        {
            self.wb_image_textures.clear();
            self.wb_image_textures.shrink_to_fit();
        }
        let own_av = self
            .logged_account
            .as_ref()
            .and_then(|a| a.avatar_url.as_deref())
            .and_then(resolve_media_url);
        self.avatar_textures
            .retain(|k, _| own_av.as_deref() == Some(k.as_str()));
        self.avatar_textures.shrink_to_fit();
        self.avatar_in_flight.clear();
        self.avatar_lru.retain(|k| own_av.as_deref() == Some(k.as_str()));
        self.avatar_failed.clear();

        self.peers.shrink_to_fit();
        self.chat_messages.shrink_to_fit();
        self.video_sources.shrink_to_fit();
        self.room_admins.shrink_to_fit();
        self.room_silenced.shrink_to_fit();
        self.typing_peer_ids.shrink_to_fit();
        self.stopped_remote_tiles.shrink_to_fit();
        self.resuming_remote_tiles.shrink_to_fit();
        self.remote_resolutions.shrink_to_fit();
        crate::win_tray::trim_process_working_set();
    }

    pub fn close_stats_overlay(&mut self) {
        self.open_stats_tile_id = None;
        self.active_stats_snapshot = None;
        let _ = self.webrtc_tx.send(WebRtcCommand::SetWatchedStats(None));
    }

    pub fn toggle_tile_stats(&mut self, tile: &MediaTileEntry) {
        if self.open_stats_tile_id.as_deref() == Some(tile.tile_id.as_str()) {
            self.close_stats_overlay();
            return;
        }
        let Some(ref ch) = tile.channel else {
            return;
        };
        let target = if tile.is_self {
            StatsTarget::Own {
                channel: ch.clone(),
            }
        } else if let Some(ref pid) = tile.peer_id {
            StatsTarget::Remote {
                channel: ch.clone(),
                peer_id: pid.clone(),
            }
        } else {
            return;
        };
        self.open_stats_tile_id = Some(tile.tile_id.clone());
        self.active_stats_snapshot = None;
        let _ = self
            .webrtc_tx
            .send(WebRtcCommand::SetWatchedStats(Some(target)));
    }

    pub fn toggle_mic(&mut self) {
        let was_on = self.mic.state.enabled.load(Ordering::Relaxed);
        if was_on {
            self.mic.stop();
            let _ = self.sig_tx.send(SignalingCommand::SetMic(false));
            let _ = self.webrtc_tx.send(WebRtcCommand::StopChannel {
                channel: "mic".to_string(),
            });
            self.config.mic_enabled_on_join = false;
            self.config.save();
        } else {
            let mic_blocked = if !self.room_permissions.mic && !self.is_room_manager() {
                #[cfg(feature = "mod_ferramentas")]
                let granted = self.room_tools.as_ref().is_some_and(|rt| {
                    rt.speakers.iter().any(|sid| {
                        self.self_user_id.as_deref() == Some(sid.as_str())
                            || self.self_id.as_deref() == Some(sid.as_str())
                    })
                });
                #[cfg(not(feature = "mod_ferramentas"))]
                let granted = false;
                !granted
            } else {
                false
            };
            if mic_blocked {
                self.room_banner_error = Some(
                    "Microfones bloqueados na sala. Levante a mao para pedir a fala.".to_string(),
                );
                return;
            }
            let dev = self.config.mic_device_name.as_deref();
            match self.mic.start(dev) {
                Ok(()) => {
                    let _ = self.sig_tx.send(SignalingCommand::SetMic(true));
                    let peers: Vec<String> = self.peers.iter().map(|p| p.id.clone()).collect();
                    let _ = self.webrtc_tx.send(WebRtcCommand::StartChannel {
                        channel: "mic".to_string(),
                        peers,
                        with_audio: false,
                    });
                    self.config.mic_enabled_on_join = true;
                    self.config.save();
                }
                Err(e) => {
                    self.room_banner_error = Some(e);
                }
            }
        }
    }

    pub fn restart_mic_if_active(&mut self) {
        if self.mic.state.enabled.load(Ordering::Relaxed) {
            let dev = self.config.mic_device_name.as_deref();
            if let Err(e) = self.mic.start(dev) {
                self.room_banner_error = Some(e);
            }
        }
    }

    pub fn toggle_deafen(&mut self) {
        let next = !self.mixer.deafened.load(Ordering::Relaxed);
        self.mixer.deafened.store(next, Ordering::Relaxed);
        self.config.mics_muted = next;
        self.config.save();
        let _ = self.sig_tx.send(SignalingCommand::SetMicsMuted(next));
    }

    pub fn start_screen_share(&mut self, target: ShareTarget) {
        let tier = self.current_plan_tier();
        let max_screens = tier.max_screens();
        if self.active_screen_slots.len() >= max_screens {
            self.room_banner_error = Some(format!(
                "Limite de {} telas/janelas simultaneas atingido no plano {}.",
                max_screens,
                tier.label()
            ));
            return;
        }
        let Some(slot_str) = self.next_free_screen_slot() else {
            self.room_banner_error = Some("Nenhum canal de transmissao disponivel.".to_string());
            return;
        };

        self.refresh_share_sources();
        let (src_w, src_h, gpu_source, audio_mode, target_label, fresh_target) = match &target {
            ShareTarget::Monitor(mon) => {
                let Some(fresh_mon) = self
                    .available_monitors
                    .iter()
                    .find(|m| m.index == mon.index)
                    .cloned()
                else {
                    self.room_banner_error =
                        Some("O monitor selecionado nao esta mais disponivel.".to_string());
                    return;
                };
                (
                    fresh_mon.width.max(16) as u32,
                    fresh_mon.height.max(16) as u32,
                    GpuCaptureSource::Monitor(fresh_mon.clone()),
                    SystemAudioMode::ExcludeProcessTree(std::process::id()),
                    target.short_label(),
                    ShareTarget::Monitor(fresh_mon),
                )
            }
            ShareTarget::Window(win) => {
                let Some(fresh_win) = self
                    .available_windows
                    .iter()
                    .find(|w| w.hwnd == win.hwnd)
                    .cloned()
                else {
                    self.room_banner_error =
                        Some("A janela selecionada nao esta mais aberta.".to_string());
                    return;
                };
                let pid = fresh_win.pid;
                (
                    fresh_win.width.max(16) as u32,
                    fresh_win.height.max(16) as u32,
                    GpuCaptureSource::Window(fresh_win.clone()),
                    SystemAudioMode::IncludeProcessTree(pid),
                    target.short_label(),
                    ShareTarget::Window(fresh_win),
                )
            }
        };

        // Os valores efetivos ja passam pelo plano (can_use_*): sem Pro, nunca sai acima do
        // limite gratuito, mesmo com o config.json editado a mao.
        self.sanitize_quality_for_plan();
        let (out_w, out_h) = self.current_effective_resolution();
        let target_fps = self.current_effective_fps().clamp(5, 240);
        let bitrate_bps = self.current_effective_bitrate_kbps() * 1000;
        let quality = (self.config.share_resolution, self.config.share_fps, self.config.share_bitrate);
        let share_audio = self.config.share_audio;
        let peer_ids: Vec<String> = self.peers.iter().map(|p| p.id.clone()).collect();

        let slot = slot_str.to_string();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let initial_prev = self.config.grid_video_preview
            || self
                .focused_tile_id
                .as_deref()
                .is_some_and(|f| f == format!("self:{}", slot));
        let preview_enabled = Arc::new(AtomicBool::new(initial_prev));
        let preview_enabled_gpu = preview_enabled.clone();
        let preview_enabled_sw = preview_enabled.clone();
        let stop_clone = stop_flag.clone();
        let slot_clone = slot.clone();
        let preview_mb = self.local_preview_mailbox.clone();
        let wtx = self.webrtc_tx.clone();
        let vbus = self.video_bus.clone();
        let ctx = self.egui_ctx.clone();
        let kf_flag = channel_keyframe_flag(&self.keyframe_signals, &slot);

        let (cap_w, cap_h) = compute_target_capture_dimensions(src_w, src_h, out_w, out_h);

        crate::diag_info!(
            "share",
            "iniciando transmissao slot={} alvo='{}' {}x{} @ {}fps {}kbps audio={} peers={}",
            slot,
            target_label,
            cap_w,
            cap_h,
            target_fps,
            bitrate_bps / 1000,
            share_audio,
            peer_ids.len()
        );

        let _ = self.webrtc_tx.send(WebRtcCommand::StartChannel {
            channel: slot.clone(),
            peers: peer_ids,
            with_audio: share_audio,
        });
        let _ = self.webrtc_tx.send(WebRtcCommand::UpdateLocalStreamMeta {
            channel: slot.clone(),
            width: cap_w,
            height: cap_h,
            target_fps,
            target_bitrate_kbps: bitrate_bps / 1000,
            encoder_name: "GPU H264 / OpenH264".to_string(),
            hardware: true,
        });

        let audio_join_handle = if share_audio {
            spawn_system_audio_worker(
                slot.clone(),
                audio_mode,
                stop_flag.clone(),
                self.audio_bus.clone(),
            )
        } else {
            None
        };

        let gpu_source_fb = gpu_source.clone();
        let join_handle = std::thread::Builder::new()
            .name(format!("golive-screen-{}", slot_clone))
            .spawn(move || {
                // 1. Caminho rapido zero-copy GPU: DXGI/WGC -> D3D11 VideoProcessor -> MF H.264 HW
                let gpu_cfg = GpuCaptureConfig {
                    source: gpu_source,
                    out_width: cap_w,
                    out_height: cap_h,
                    target_fps,
                    bitrate_bps,
                    preview_enabled: preview_enabled_gpu,
                };
                let slot_ready = slot_clone.clone();
                let slot_h264 = slot_clone.clone();
                let slot_prev = slot_clone.clone();
                let wtx_ready = wtx.clone();
                let vbus_h264 = vbus.clone();
                let stop_h264 = stop_clone.clone();
                let prev_gpu = preview_mb.clone();
                let stop_prev_gpu = stop_clone.clone();
                let ctx_gpu = ctx.clone();

                let gpu_res = try_run_gpu_screen_pipeline(
                    gpu_cfg,
                    stop_clone.clone(),
                    kf_flag.clone(),
                    |info| {
                        let _ = wtx_ready.send(WebRtcCommand::UpdateLocalStreamMeta {
                            channel: slot_ready.clone(),
                            width: info.width,
                            height: info.height,
                            target_fps: info.target_fps,
                            target_bitrate_kbps: bitrate_bps / 1000,
                            encoder_name: info.encoder_name,
                            hardware: true,
                        });
                    },
                    move |au, is_keyframe, pts| {
                        if !stop_h264.load(Ordering::Acquire) {
                            vbus_h264.send_encoded_video(&slot_h264, au, is_keyframe, pts);
                        }
                    },
                    |pw, ph, rgba| {
                        if !stop_prev_gpu.load(Ordering::Acquire) {
                            if let Ok(mut guard) = prev_gpu.lock() {
                                guard.insert(
                                    slot_prev.clone(),
                                    CapturedScreenTick {
                                        slot: slot_prev.clone(),
                                        width: pw,
                                        height: ph,
                                        rgba,
                                    },
                                );
                            }
                            ctx_gpu.request_repaint();
                        }
                    },
                );
                if stop_clone.load(Ordering::Relaxed) || gpu_res.is_ok() {
                    crate::diag_info!(
                        "share",
                        "captura GPU encerrada normalmente slot={}",
                        slot_clone
                    );
                    return;
                }
                if let Err(ref gpu_err) = gpu_res {
                    crate::diag_warn!(
                        "share",
                        "pipeline GPU encerrou/indisponivel no slot={} ({}); iniciando fallback OpenH264",
                        slot_clone,
                        gpu_err
                    );
                    // Se a janela foi fechada externamente durante WGC, nao inicia fallback GDI zumbi.
                    if let GpuCaptureSource::Window(ref w) = gpu_source_fb {
                        if gpu_err.contains("nao esta mais aberta") {
                            let _ = w;
                            return;
                        }
                    }
                }

                // 2. Fallback em software limitado a 720p30 (4 Mbps) para nao travar CPU em multi-midia
                let (sw_w, sw_h) = compute_target_capture_dimensions(cap_w, cap_h, 1280, 720);
                let sw_fps = target_fps.min(30);
                let sw_bitrate = bitrate_bps.min(4_000_000);
                let _ = wtx.send(WebRtcCommand::UpdateLocalStreamMeta {
                    channel: slot_clone.clone(),
                    width: sw_w,
                    height: sw_h,
                    target_fps: sw_fps,
                    target_bitrate_kbps: sw_bitrate / 1000,
                    encoder_name: "OpenH264".to_string(),
                    hardware: false,
                });

                let (init_w, init_h) = match &gpu_source_fb {
                    GpuCaptureSource::Monitor(m) => (m.width, m.height),
                    GpuCaptureSource::Window(w) => (w.width, w.height),
                };
                let Ok(mut capturer) = GdiScreenCapturer::new(init_w, init_h) else {
                    crate::diag_warn!("share", "GdiScreenCapturer falhou ao iniciar slot={}", slot_clone);
                    return;
                };

                let _timer_guard = HighResTimerGuard::new();
                let (frame_tx, frame_rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(1);
                let (recycle_tx, recycle_rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(2);
                let buf_bytes = (sw_w as usize) * (sw_h as usize) * 4;
                let _ = recycle_tx.try_send(vec![0u8; buf_bytes]);
                let _ = recycle_tx.try_send(vec![0u8; buf_bytes]);

                let slot_enc = slot_clone.clone();
                let vbus_enc = vbus.clone();
                let kf_enc = kf_flag.clone();
                let stop_enc = stop_clone.clone();
                let recycle_back = recycle_tx.clone();

                let enc_thread = std::thread::Builder::new()
                    .name(format!("golive-swenc-{}", slot_enc))
                    .spawn(move || {
                        let mut encoder = H264VideoEncoder::new(true);
                        let mut frame_idx: u64 = 0;
                        let gop_frames = (sw_fps as u64 * 2).clamp(30, 480);
                        let capture_start = Instant::now();

                        while let Ok(bgra) = frame_rx.recv() {
                            if stop_enc.load(Ordering::Relaxed) {
                                break;
                            }
                            let frame_pts = capture_start.elapsed();
                            let periodic_idr = frame_idx == 0 || frame_idx % gop_frames == 0;
                            let demanded_idr = kf_enc.swap(false, Ordering::AcqRel);
                            let encoded = encoder.encode_bgra_with_keyframe(
                                &bgra,
                                sw_w as usize,
                                sw_h as usize,
                                sw_bitrate,
                                sw_fps,
                                periodic_idr || demanded_idr,
                            );
                            let _ = recycle_back.try_send(bgra);
                            if let Some((h264_au, is_keyframe)) = encoded {
                                vbus_enc.send_encoded_video(
                                    &slot_enc,
                                    h264_au,
                                    is_keyframe,
                                    frame_pts,
                                );
                            }
                            frame_idx = frame_idx.wrapping_add(1);
                        }
                    })
                    .ok();

                let frame_interval =
                    Duration::from_micros((1_000_000 / sw_fps as u64).max(4_000));
                let mut next_at = Instant::now();
                let mut last_preview_at = Instant::now() - Duration::from_secs(1);

                while !stop_clone.load(Ordering::Relaxed) {
                    let mut bgra = recycle_rx
                        .try_recv()
                        .unwrap_or_else(|_| Vec::with_capacity(buf_bytes));

                    let captured = match &gpu_source_fb {
                        GpuCaptureSource::Monitor(mon) => {
                            capturer.capture_monitor_bgra_into(mon, sw_w, sw_h, &mut bgra)
                        }
                        GpuCaptureSource::Window(win) => {
                            if !win.is_alive() {
                                break;
                            }
                            capturer.capture_window_bgra_into(win.hwnd, sw_w, sw_h, &mut bgra)
                        }
                    };

                    if captured {
                        if preview_enabled_sw.load(Ordering::Relaxed)
                            && last_preview_at.elapsed() >= Duration::from_millis(50)
                        {
                            if let Some((pw, ph, prev_rgba)) =
                                make_preview_rgba_from_bgra(&bgra, sw_w, sw_h, 1280, 720)
                            {
                                if !stop_clone.load(Ordering::Acquire) {
                                    if let Ok(mut guard) = preview_mb.lock() {
                                        guard.insert(
                                            slot_clone.clone(),
                                            CapturedScreenTick {
                                                slot: slot_clone.clone(),
                                                width: pw,
                                                height: ph,
                                                rgba: prev_rgba,
                                            },
                                        );
                                    }
                                    ctx.request_repaint();
                                }
                                last_preview_at = Instant::now();
                            }
                        }
                        let _ = frame_tx.try_send(bgra);
                    } else {
                        let _ = recycle_tx.try_send(bgra);
                    }

                    next_at += frame_interval;
                    let now = Instant::now();
                    if now > next_at + frame_interval * 2 {
                        next_at = now + frame_interval;
                    }
                    if next_at > now {
                        sleep_until_precise(next_at);
                    }
                }

                drop(frame_tx);
                if let Some(eh) = enc_thread {
                    let _ = eh.join();
                }
            })
            .ok();

        self.active_screen_slots.push(ActiveScreenWorker {
            slot,
            target: fresh_target,
            target_label,
            has_audio: share_audio,
            output_width: cap_w,
            output_height: cap_h,
            quality,
            preview_enabled,
            stop_flag,
            join_handle,
            audio_join_handle,
        });

        self.announce_sharing();
    }

    fn spawn_worker_reaper(
        slot: String,
        join_handle: Option<std::thread::JoinHandle<()>>,
        audio_join_handle: Option<std::thread::JoinHandle<()>>,
        ctx: egui::Context,
    ) {
        let thread_name = format!("golive-stop-{}", slot);
        let _ = std::thread::Builder::new().name(thread_name).spawn(move || {
            if let Some(handle) = join_handle {
                let _ = handle.join();
            }
            if let Some(ah) = audio_join_handle {
                let _ = ah.join();
            }
            ctx.request_repaint();
            std::thread::sleep(Duration::from_millis(160));
            ctx.request_repaint();
            crate::win_tray::trim_process_working_set();
            std::thread::sleep(Duration::from_millis(550));
            crate::win_tray::trim_process_working_set();
        });
    }

    pub fn stop_screen_slot(&mut self, slot: &str) {
        let Some(pos) = self.active_screen_slots.iter().position(|w| w.slot == slot) else {
            return;
        };
        let w = self.active_screen_slots.remove(pos);
        w.stop_flag.store(true, Ordering::Release);
        let _ = self.webrtc_tx.send(WebRtcCommand::StopChannel {
            channel: w.slot.clone(),
        });
        if let Ok(mut guard) = self.local_preview_mailbox.lock() {
            guard.remove(&w.slot);
            if guard.is_empty() {
                guard.shrink_to_fit();
            }
        }
        let tile_key = format!("self:{}", w.slot);
        self.texture_pool.remove(&tile_key);
        if self.focused_tile_id.as_deref() == Some(tile_key.as_str()) {
            self.focused_tile_id = None;
        }
        if self.hyperfocus_tile_id.as_deref() == Some(tile_key.as_str()) {
            self.hyperfocus_tile_id = None;
        }
        if self.open_stats_tile_id.as_deref() == Some(tile_key.as_str()) {
            self.close_stats_overlay();
        }
        self.egui_ctx.request_repaint();
        Self::spawn_worker_reaper(
            w.slot,
            w.join_handle,
            w.audio_join_handle,
            self.egui_ctx.clone(),
        );
        self.announce_sharing();
        crate::win_tray::schedule_delayed_memory_trim(Some(self.egui_ctx.clone()));
    }

    pub fn stop_all_screen_shares(&mut self) {
        if self.active_screen_slots.is_empty() {
            return;
        }
        let drained: Vec<_> = self.active_screen_slots.drain(..).collect();
        for w in drained {
            w.stop_flag.store(true, Ordering::Release);
            let _ = self.webrtc_tx.send(WebRtcCommand::StopChannel {
                channel: w.slot.clone(),
            });
            if let Ok(mut guard) = self.local_preview_mailbox.lock() {
                guard.remove(&w.slot);
                if guard.is_empty() {
                    guard.shrink_to_fit();
                }
            }
            let tile_key = format!("self:{}", w.slot);
            self.texture_pool.remove(&tile_key);
            if self.focused_tile_id.as_deref() == Some(tile_key.as_str()) {
                self.focused_tile_id = None;
            }
            if self.open_stats_tile_id.as_deref() == Some(tile_key.as_str()) {
                self.close_stats_overlay();
            }
            Self::spawn_worker_reaper(
                w.slot,
                w.join_handle,
                w.audio_join_handle,
                self.egui_ctx.clone(),
            );
        }
        self.egui_ctx.request_repaint();
        self.announce_sharing();
        crate::win_tray::schedule_delayed_memory_trim(Some(self.egui_ctx.clone()));
    }

    pub fn toggle_camera(&mut self) {
        if self.camera_active {
            #[cfg(feature = "mod_camera_celular")]
            if self.phone_cam_video_active.load(Ordering::Relaxed) {
                if let Some(ref mut pc) = self.phone_cam_mod {
                    pc.stop_phone_stream();
                }
                self.deactivate_phone_camera_source();
                return;
            }
            self.stop_camera();
        } else {
            self.start_camera();
        }
    }

    pub fn select_camera_index(&mut self, index: usize) {
        self.config.selected_camera_index = index;
        self.config.save();
        #[cfg(feature = "mod_camera_celular")]
        if self.phone_cam_video_active.load(Ordering::Relaxed) {
            if let Some(ref mut pc) = self.phone_cam_mod {
                pc.stop_phone_stream();
            }
            self.deactivate_phone_camera_source();
            if !self.camera_active {
                self.start_camera();
                return;
            }
        }
        if self.camera_active {
            self.start_camera();
        }
    }

    pub fn refresh_camera_devices(&mut self) {
        self.cached_camera_devices = list_cameras();
    }

    #[cfg(feature = "mod_camera_celular")]
    pub fn activate_phone_camera_source(&mut self) {
        self.stop_camera();
        let use_vid = self.phone_cam_mod.as_ref().is_some_and(|p| p.want_camera);
        let use_mic = self.phone_cam_mod.as_ref().is_some_and(|p| p.want_mic);
        self.phone_cam_video_active.store(use_vid, Ordering::Release);
        self.phone_cam_mic_active.store(use_mic, Ordering::Release);
        if use_vid {
            let peer_ids: Vec<String> = self.peers.iter().map(|p| p.id.clone()).collect();
            let _ = self.webrtc_tx.send(WebRtcCommand::StartChannel {
                channel: "camera".to_string(),
                peers: peer_ids,
                with_audio: false,
            });
            let _ = self.webrtc_tx.send(WebRtcCommand::UpdateLocalStreamMeta {
                channel: "camera".to_string(),
                width: 640,
                height: 360,
                target_fps: 30,
                target_bitrate_kbps: 900,
                encoder_name: "PhoneCam WebRTC".to_string(),
                hardware: false,
            });
            self.camera_active = true;
        }
        self.announce_sharing();
    }

    #[cfg(feature = "mod_camera_celular")]
    pub fn deactivate_phone_camera_source(&mut self) {
        let was_vid = self.phone_cam_video_active.swap(false, Ordering::AcqRel);
        self.phone_cam_mic_active.store(false, Ordering::Release);
        if was_vid && self.camera_stop_flag.is_none() && self.camera_active {
            self.camera_active = false;
            let _ = self.webrtc_tx.send(WebRtcCommand::StopChannel {
                channel: "camera".to_string(),
            });
            if let Ok(mut g) = self.local_preview_mailbox.lock() {
                g.remove("camera");
            }
            self.texture_pool.remove("self:camera");
            self.announce_sharing();
        }
    }

    fn start_camera(&mut self) {
        #[cfg(feature = "mod_camera_celular")]
        if self.phone_cam_video_active.load(Ordering::Relaxed) {
            if let Some(ref mut pc) = self.phone_cam_mod {
                pc.stop_phone_stream();
            }
            self.deactivate_phone_camera_source();
        }
        self.stop_camera();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = stop_flag.clone();
        let preview_mb = self.local_preview_mailbox.clone();
        let vbus = self.video_bus.clone();
        let ctx = self.egui_ctx.clone();
        let kf_flag = channel_keyframe_flag(&self.keyframe_signals, "camera");
        let peer_ids: Vec<String> = self.peers.iter().map(|p| p.id.clone()).collect();
        let cam_index = self.config.selected_camera_index;
        #[cfg(feature = "mod_efeitos_camera")]
        let fx_shared = if self.has_modification(MOD_EFEITOS_CAMERA) {
            Some(Arc::clone(
                &self
                    .camera_effects_mod
                    .get_or_insert_with(|| {
                        Box::new(crate::ui::camera_effects_panel::CameraEffectsModState::new())
                    })
                    .shared,
            ))
        } else {
            None
        };

        let _ = self.webrtc_tx.send(WebRtcCommand::StartChannel {
            channel: "camera".to_string(),
            peers: peer_ids,
            with_audio: false,
        });
        let _ = self.webrtc_tx.send(WebRtcCommand::UpdateLocalStreamMeta {
            channel: "camera".to_string(),
            width: 640,
            height: 360,
            target_fps: 15,
            target_bitrate_kbps: 500,
            encoder_name: "OpenH264".to_string(),
            hardware: false,
        });

        let handle = std::thread::Builder::new()
            .name("golive-camera".to_string())
            .spawn(move || {
            let mut cam = CameraCapturer::new_with_index(cam_index);
            let mut encoder = H264VideoEncoder::new(false);
            let interval = Duration::from_millis(66); // ~15fps leve para camera
            let mut frame_idx: u64 = 0;
            let capture_start = Instant::now();
            let mut processed_rgba: Vec<u8> = Vec::new();
            while !stop_clone.load(Ordering::Relaxed) {
                let start = Instant::now();
                let (w, h) = (640u32, 360u32);
                let raw_rgba = cam.capture_frame(w, h);
                #[cfg(feature = "mod_efeitos_camera")]
                let rgba: &[u8] = if let Some(ref fx_arc) = fx_shared {
                    processed_rgba.resize(raw_rgba.len(), 255);
                    processed_rgba.copy_from_slice(raw_rgba);
                    if let Ok(mut fx) = fx_arc.lock() {
                        fx.process_rgba_in_place(&mut processed_rgba, w as usize, h as usize);
                    }
                    &processed_rgba
                } else {
                    raw_rgba
                };
                #[cfg(not(feature = "mod_efeitos_camera"))]
                let rgba: &[u8] = {
                    let _ = &mut processed_rgba;
                    raw_rgba
                };
                let frame_pts = capture_start.elapsed();
                if !stop_clone.load(Ordering::Acquire) {
                    if let Ok(mut guard) = preview_mb.lock() {
                        guard.insert(
                            "camera".to_string(),
                            CapturedScreenTick {
                                slot: "camera".to_string(),
                                width: w as usize,
                                height: h as usize,
                                rgba: rgba.to_vec(),
                            },
                        );
                    }
                }
                let periodic_idr = frame_idx == 0 || frame_idx % 30 == 0;
                let demanded_idr = kf_flag.swap(false, Ordering::AcqRel);
                if let Some((h264_au, is_keyframe)) = encoder.encode_rgba_with_keyframe(
                    rgba,
                    w as usize,
                    h as usize,
                    500_000,
                    15,
                    periodic_idr || demanded_idr,
                ) {
                    if !stop_clone.load(Ordering::Acquire) {
                        vbus.send_encoded_video("camera", h264_au, is_keyframe, frame_pts);
                    }
                }
                frame_idx = frame_idx.wrapping_add(1);
                ctx.request_repaint();
                let elapsed = start.elapsed();
                if elapsed < interval {
                    std::thread::sleep(interval - elapsed);
                }
            }
        })
        .ok();

        self.camera_join_handle = handle;
        self.camera_stop_flag = Some(stop_flag);
        self.camera_active = true;
        self.announce_sharing();
    }

    pub fn stop_camera(&mut self) {
        if let Some(flag) = self.camera_stop_flag.take() {
            flag.store(true, Ordering::Relaxed);
        }
        let cam_handle = self.camera_join_handle.take();
        if let Ok(mut guard) = self.local_preview_mailbox.lock() {
            guard.remove("camera");
            if guard.is_empty() {
                guard.shrink_to_fit();
            }
        }
        if self.camera_active || cam_handle.is_some() {
            self.camera_active = false;
            let _ = self.webrtc_tx.send(WebRtcCommand::StopChannel {
                channel: "camera".to_string(),
            });
            self.texture_pool.remove("self:camera");
            if self.focused_tile_id.as_deref() == Some("self:camera") {
                self.focused_tile_id = None;
            }
            if self.hyperfocus_tile_id.as_deref() == Some("self:camera") {
                self.hyperfocus_tile_id = None;
            }
            if self.open_stats_tile_id.as_deref() == Some("self:camera") {
                self.close_stats_overlay();
            }
            Self::spawn_worker_reaper(
                "camera".to_string(),
                cam_handle,
                None,
                self.egui_ctx.clone(),
            );
            self.announce_sharing();
            crate::win_tray::schedule_delayed_memory_trim(Some(self.egui_ctx.clone()));
        }
    }

    #[cfg(feature = "mod_midia_sala")]
    pub fn start_local_media_files(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        mode: &str,
        control_mode: &str,
    ) -> Result<String, String> {
        if !self.has_modification(MOD_MIDIA_SALA) {
            return Err("Modificacao Midia da Sala desativada.".to_string());
        }
        let peer_ids: Vec<String> = self.peers.iter().map(|p| p.id.clone()).collect();
        let mgr = self
            .local_media
            .get_or_insert_with(|| Box::new(crate::media::local_media_player::LocalMediaManager::new()));
        let kf = channel_keyframe_flag(&self.keyframe_signals, "file1");
        let slot = mgr.start_files(
            paths,
            mode,
            control_mode,
            peer_ids,
            &self.webrtc_tx,
            self.video_bus.clone(),
            self.audio_bus.clone(),
            self.mixer.clone(),
            self.local_preview_mailbox.clone(),
            Some(kf),
            self.egui_ctx.clone(),
        )?;
        self.announce_sharing();
        Ok(slot)
    }

    #[cfg(feature = "mod_midia_sala")]
    pub fn control_local_media(
        &mut self,
        channel: &str,
        cmd: crate::media::local_media_player::LocalFileCommand,
    ) {
        if let Some(ref mgr) = self.local_media {
            mgr.send_command(channel, cmd);
        }
    }

    #[cfg(feature = "mod_midia_sala")]
    pub fn stop_local_media_slot(&mut self, channel: &str) {
        if let Some(ref mut mgr) = self.local_media {
            mgr.stop_slot(
                channel,
                &self.webrtc_tx,
                &self.mixer,
                &self.local_preview_mailbox,
            );
            self.texture_pool.remove(&format!("self:{}", channel));
            if mgr.is_empty() {
                self.local_media = None;
            }
            self.announce_sharing();
        }
    }

    #[cfg(feature = "mod_midia_sala")]
    pub fn open_in_app_embed_player(
        &mut self,
        req: crate::ui::embed_player::PendingEmbedWatch,
    ) {
        self.close_in_app_embed_player();
        self.embed_player_error = None;
        match crate::ui::embed_player::InAppEmbedPlayer::open(&req, self.server_clock_offset_ms) {
            Ok(player) => {
                player.set_repaint_ctx(&self.egui_ctx);
                self.embed_player = Some(player);
            }
            Err(e) => {
                self.embed_player_error = Some(e);
            }
        }
    }

    #[cfg(feature = "mod_midia_sala")]
    pub fn close_in_app_embed_player(&mut self) {
        if let Some(mut ep) = self.embed_player.take() {
            ep.close();
        }
    }

    pub fn has_overlay_popup_open(&self) -> bool {
        let mut any = self.show_user_settings_modal
            || self.show_app_system_modal
            || self.show_room_more_menu
            || self.show_mic_popover
            || self.show_speaker_popover
            || self.show_camera_popover
            || self.show_share_settings_modal
            || self.show_stream_quality_modal
            || self.show_stop_screens_popover
            || self.show_alerts_popover
            || self.participant_menu_peer_id.is_some();
        #[cfg(feature = "mod_midia_sala")]
        {
            any |= self.pending_embed_watch.is_some()
                || self.room_media_add.is_some()
                || self.room_media_mod.as_ref().is_some_and(|m| m.open);
        }
        #[cfg(feature = "mod_permissoes_chamada")]
        {
            any |= self
                .manage_room_mod
                .as_ref()
                .is_some_and(|m| m.show_manage_room_modal);
        }
        #[cfg(feature = "mod_ferramentas")]
        {
            any |= self.room_tools.as_ref().is_some_and(|m| m.panel_open);
        }
        #[cfg(feature = "mod_perfil")]
        {
            any |= self.profile_mod.as_ref().is_some_and(|m| m.open_profile_target.is_some());
        }
        #[cfg(feature = "mod_loja")]
        {
            any |= self.store_mod.as_ref().is_some_and(|m| m.open);
        }
        #[cfg(feature = "mod_paginas_golive")]
        {
            any |= self.pages_mod.as_ref().is_some_and(|m| m.open);
        }
        #[cfg(feature = "mod_gravacao")]
        {
            any |= self.recording_mod.as_ref().is_some_and(|m| m.open);
        }
        #[cfg(feature = "mod_controle_remoto")]
        {
            any |= self.remote_ctrl_mod.as_ref().is_some_and(|m| m.open);
        }
        #[cfg(feature = "mod_modo_streamer")]
        {
            any |= self.streamer_mod.as_ref().is_some_and(|m| m.open);
        }
        #[cfg(feature = "mod_atalhos")]
        {
            any |= self
                .shortcuts_mod
                .as_ref()
                .is_some_and(|m| m.open || m.quick_bind_action.is_some());
        }
        #[cfg(feature = "mod_camera_celular")]
        {
            any |= self.phone_cam_mod.as_ref().is_some_and(|m| m.open);
        }
        #[cfg(feature = "mod_efeitos_camera")]
        {
            any |= self.camera_effects_mod.as_ref().is_some_and(|m| m.open);
        }
        #[cfg(feature = "mod_chat_avancado")]
        {
            any |= self.chat_adv.as_ref().is_some_and(|c| {
                c.emoji_picker_open
                    || c.gif_picker_open
                    || c.vo_viewer.is_some()
                    || c.lightbox_url.is_some()
                    || c.photo_modal_open
            });
        }
        #[cfg(feature = "mod_mensagens")]
        {
            any |= self.dm_mod.as_ref().is_some_and(|m| m.open);
        }
        #[cfg(feature = "mod_grupos")]
        {
            any |= self
                .groups_mod
                .as_ref()
                .is_some_and(|m| m.overlay_open || m.show_create_group);
        }
        any |= self.pro_page.is_some() || self.gift.is_some() || self.show_discord_rpc_modal;
        any
    }

    #[cfg(feature = "mod_midia_sala")]
    pub fn send_remote_file_control(
        &self,
        to_peer: &str,
        channel: &str,
        action: &str,
        seconds: Option<f64>,
        index: Option<usize>,
    ) {
        let _ = self.sig_tx.send(SignalingCommand::SendSignal {
            to: to_peer.to_string(),
            data: crate::net::protocol::SignalData {
                channel: Some(channel.to_string()),
                kind: Some("file-control".to_string()),
                action: Some(action.to_string()),
                seconds,
                index,
                ..Default::default()
            },
        });
    }

    pub(crate) fn announce_sharing(&self) {
        let screen_count = self.active_screen_slots.len();
        #[cfg(feature = "mod_midia_sala")]
        let files: Vec<serde_json::Value> = if self.has_modification(MOD_MIDIA_SALA) {
            self.local_media
                .as_ref()
                .map(|m| {
                    m.shared_files()
                        .into_iter()
                        .filter_map(|f| serde_json::to_value(f).ok())
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        #[cfg(not(feature = "mod_midia_sala"))]
        let files = Vec::new();

        #[cfg(feature = "mod_efeitos_camera")]
        let camera_effects = self.has_modification(MOD_EFEITOS_CAMERA)
            && self.camera_active
            && self
                .camera_effects_mod
                .as_ref()
                .is_some_and(|m| m.shared.lock().ok().is_some_and(|fx| fx.is_effect_active()));
        #[cfg(not(feature = "mod_efeitos_camera"))]
        let camera_effects = false;

        #[cfg(feature = "mod_camera_celular")]
        let phone_camera = self.has_modification(MOD_CAMERA_CELULAR)
            && self.phone_cam_video_active.load(Ordering::Relaxed);
        #[cfg(not(feature = "mod_camera_celular"))]
        let phone_camera = false;

        let _ = self.sig_tx.send(SignalingCommand::SetSharing {
            screen: screen_count > 0,
            camera: self.camera_active,
            screens: screen_count,
            cameras: if self.camera_active { 1 } else { 0 },
            files,
            camera_effects,
            phone_camera,
        });
    }

    pub fn send_chat(&self, text: String, reply_to: Option<ChatReplyTo>) {
        let _ = self
            .sig_tx
            .send(SignalingCommand::SendChat { text, reply_to });
    }

    #[cfg(feature = "mod_chat_avancado")]
    pub fn send_gif(&self, url: String, reply_to: Option<ChatReplyTo>) {
        let _ = self
            .sig_tx
            .send(SignalingCommand::SendGif { url, reply_to });
    }

    #[allow(dead_code)]
    pub fn effective_chat_auth_token(&self) -> Option<String> {
        self.config
            .account_token
            .as_deref()
            .or(self.config.guest_token.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    }

    pub fn send_typing(&self, typing: bool) {
        let _ = self.sig_tx.send(SignalingCommand::SendTyping(typing));
    }

    pub fn stop_watching_peer(&mut self, channel: String, peer_id: String) {
        self.stopped_remote_tiles
            .insert((channel.clone(), peer_id.clone()));
        self.resuming_remote_tiles
            .remove(&(channel.clone(), peer_id.clone()));
        self.recv_wait_timers
            .remove(&(channel.clone(), peer_id.clone()));
        let _ = self
            .webrtc_tx
            .send(WebRtcCommand::StopWatchingPeer { channel, peer_id });
    }

    pub fn request_reconnect_peer(&mut self, channel: String, peer_id: String) {
        let key = (channel.clone(), peer_id.clone());
        self.stopped_remote_tiles.remove(&key);
        self.resuming_remote_tiles.insert(key.clone());
        self.recv_wait_timers.insert(key, (Instant::now(), 0));
        self.sync_video_render_policies();
        let _ = self
            .webrtc_tx
            .send(WebRtcCommand::RequestReconnect { channel, peer_id });
    }

    fn tick_recv_stream_watchdogs(&mut self) -> bool {
        if self.current_room.is_none() || self.window_hidden {
            if !self.recv_wait_timers.is_empty() {
                self.recv_wait_timers.clear();
            }
            return false;
        }
        let mut waiting: Vec<(String, String)> = Vec::new();
        for peer in &self.peers {
            if peer.is_obs() || peer.is_silent_moderator() || peer.ad_paused {
                continue;
            }
            let announces_screen = peer.screen == Some(true)
                || (peer.screen.is_none()
                    && peer.sharing
                    && peer.camera != Some(true)
                    && peer.files.is_empty());
            if announces_screen {
                waiting.push(("screen".to_string(), peer.id.clone()));
                let extra = peer.screens.unwrap_or(0);
                for &slot in SCREEN_CHANNELS.iter().enumerate().skip(1).take_while(|(i, _)| *i < extra).map(|(_, s)| s) {
                    waiting.push((slot.to_string(), peer.id.clone()));
                }
            }
            if peer.camera == Some(true) {
                waiting.push(("camera".to_string(), peer.id.clone()));
            }
        }
        waiting.retain(|key| {
            if self.stopped_remote_tiles.contains(key)
                || self.remote_resolutions.contains_key(key)
            {
                return false;
            }
            let tile_id = format!("{}:{}", key.0, key.1);
            let active_view = self.is_tile_high_priority(&tile_id);
            self.is_tile_preview_enabled(&tile_id, active_view)
        });

        self.recv_wait_timers.retain(|k, _| waiting.contains(k));
        let now = Instant::now();
        let mut to_reconnect = Vec::new();
        for key in &waiting {
            let (started_at, retries) = self
                .recv_wait_timers
                .entry(key.clone())
                .or_insert((now, 0));
            let elapsed = now.duration_since(*started_at);
            let due = (*retries == 0 && elapsed >= Duration::from_millis(3500))
                || (*retries == 1 && elapsed >= Duration::from_secs(8))
                || (*retries == 2 && elapsed >= Duration::from_secs(15));
            if due {
                *retries += 1;
                to_reconnect.push(key.clone());
            }
        }
        for (channel, peer_id) in to_reconnect {
            let _ = self
                .webrtc_tx
                .send(WebRtcCommand::RequestReconnect { channel, peer_id });
        }
        !waiting.is_empty()
    }

    pub fn prune_stopped_peer_channels(&mut self, peer: &PeerInfo, ctx: Option<&egui::Context>) {
        let mut stale: Vec<(String, String)> = Vec::new();
        for (ch, pid) in self
            .stopped_remote_tiles
            .iter()
            .chain(self.resuming_remote_tiles.iter())
            .chain(self.remote_resolutions.keys())
        {
            if pid == &peer.id && !is_peer_video_channel_active(peer, ch) {
                let key = (ch.clone(), pid.clone());
                if !stale.contains(&key) {
                    stale.push(key);
                }
            }
        }
        for ch in self.remote_video_mailbox.keys_for_peer(&peer.id) {
            if !is_peer_video_channel_active(peer, &ch) {
                let key = (ch, peer.id.clone());
                if !stale.contains(&key) {
                    stale.push(key);
                }
            }
        }
        if stale.is_empty() {
            return;
        }
        for (ch, pid) in stale {
            self.stopped_remote_tiles.remove(&(ch.clone(), pid.clone()));
            self.resuming_remote_tiles.remove(&(ch.clone(), pid.clone()));
            self.remote_resolutions.remove(&(ch.clone(), pid.clone()));
            self.policy_map.remove(&ch, &pid);
            self.remote_video_mailbox.remove(&ch, &pid);
            let tile_id = format!("{}:{}", ch, pid);
            self.texture_pool.remove(&format!("remote:{}:{}", ch, pid));
            self.texture_pool.remove(&tile_id);
            self.enabled_grid_preview_tiles.remove(&tile_id);
            if self.focused_tile_id.as_deref() == Some(tile_id.as_str()) {
                self.focused_tile_id = None;
            }
            if self.hyperfocus_tile_id.as_deref() == Some(tile_id.as_str()) {
                self.hyperfocus_tile_id = None;
            }
            if self.pip_tile_id.as_deref() == Some(tile_id.as_str()) {
                self.pip_tile_id = None;
            }
            if self.fullscreen_tile_id.as_deref() == Some(tile_id.as_str()) {
                if let Some(c) = ctx {
                    self.exit_fullscreen(c);
                } else {
                    self.fullscreen_tile_id = None;
                }
            }
            if self.open_stats_tile_id.as_deref() == Some(tile_id.as_str()) {
                self.close_stats_overlay();
            }
            let _ = self
                .webrtc_tx
                .send(WebRtcCommand::CleanupPeerChannel { channel: ch, peer_id: pid });
        }
        crate::win_tray::trim_process_working_set();
    }

    pub fn resume_watching_peer(&mut self, channel: String, peer_id: String) {
        self.stopped_remote_tiles
            .remove(&(channel.clone(), peer_id.clone()));
        self.resuming_remote_tiles
            .insert((channel.clone(), peer_id.clone()));
        let _ = self
            .webrtc_tx
            .send(WebRtcCommand::ResumeWatchingPeer { channel, peer_id });
    }

    /// Anuncio ativo no topo respeitando `desktop-app`, visibilidade `online-only` e lista dispensada.
    pub fn active_announcement(&self) -> Option<crate::net::protocol::Announcement> {
        let ann = self.announcement.as_ref()?;
        if !ann.is_valid_banner() {
            return None;
        }
        let shown_once_now = self.announcement_once_id.as_deref() == Some(ann.id.as_str());
        if !shown_once_now
            && self
                .config
                .hidden_announcement_ids
                .iter()
                .any(|id| id == &ann.id)
        {
            return None;
        }
        if ann.visibility.trim().eq_ignore_ascii_case("online-only")
            && self.signaling_status != SignalingStatus::Open
        {
            return None;
        }
        Some(ann.clone())
    }

    pub fn dismiss_announcement(&mut self, id: &str) {
        self.config.hide_announcement_id(id);
        self.config.save();
        if self.announcement.as_ref().is_some_and(|a| a.id == id) {
            self.dismissed_announcement = self.announcement.take();
            self.announcement_live = false;
        }
        if self.announcement_once_id.as_deref() == Some(id) {
            self.announcement_once_id = None;
        }
        let _ = self.sig_tx.send(SignalingCommand::ReportAnnouncementDismiss {
            id: id.to_string(),
        });
    }

    /// Volta a mostrar no topo um aviso dispensado (central de avisos do sino).
    pub fn restore_dismissed_announcement(&mut self) {
        let Some(ann) = self.dismissed_announcement.take() else {
            return;
        };
        self.config.unhide_announcement_id(&ann.id);
        if ann.persistent {
            self.config.persistent_announcement = Some(ann.clone());
        }
        self.config.save();
        self.announcement = Some(ann);
        self.egui_ctx.request_repaint();
    }

    pub fn click_announcement_button(&mut self, ann: &crate::net::protocol::Announcement) {
        let _ = self
            .sig_tx
            .send(SignalingCommand::ReportAnnouncementButtonClick {
                id: ann.id.clone(),
            });
        match ann.button_action.trim() {
            "reload" => {
                // No site o botao recarrega a pagina (= pegar a versao nova). No app nativo:
                // refaz agora status/feeds e procura atualizacao do proprio app.
                let _ = self.meta_wake_tx.send(MetaPollCmd::RefreshNow);
                let _ = self.meta_wake_tx.send(MetaPollCmd::CheckUpdateNow);
                if !ann.persistent {
                    self.announcement_once_id = None;
                    if self.announcement.as_ref().is_some_and(|a| a.id == ann.id) {
                        self.announcement = None;
                    }
                }
                self.egui_ctx.request_repaint();
            }
            _ => {
                crate::ui::external_link::request(ann.button_url_str());
            }
        }
    }

    /// Resolve o card de parceiro considerando horarios locais e fallback oficial GoLive.
    pub fn effective_partner(&self) -> crate::net::protocol::PartnerCardData {
        if self.show_partner_house_override {
            return crate::net::protocol::PartnerCardData::fallback_house_ad();
        }
        let base = self
            .partner_data
            .clone()
            .unwrap_or_else(crate::net::protocol::PartnerCardData::fallback_house_ad);
        let (weekday, minute) = current_local_weekday_and_minute();
        base.resolve_for_local_minute(weekday, minute)
    }

    pub fn effective_points(&self) -> u64 {
        if let Some(ref acc) = self.logged_account {
            acc.points
        } else {
            self.guest_points
        }
    }

    pub fn effective_self_flags(&self) -> &[String] {
        if let Some(ref acc) = self.logged_account {
            &acc.flags
        } else {
            &[]
        }
    }

    pub fn effective_self_name_color(&self) -> Option<&str> {
        self.logged_account
            .as_ref()
            .and_then(|a| a.equipped_name_color.as_deref())
    }

    pub fn effective_self_avatar_url(&self) -> Option<&str> {
        self.logged_account
            .as_ref()
            .and_then(|a| a.avatar_url.as_deref())
    }

    /// Liga a modificacao "Amigos" ao logar (le o grafo uma vez para o numero de pedidos).
    #[cfg(feature = "mod_amigos")]
    pub fn start_amigos(&mut self) {
        if !self.has_modification(MOD_AMIGOS) {
            return;
        }
        let Some(tok) = self.config.account_token.clone() else { return };
        let st = self.amigos.get_or_insert_with(|| Box::new(crate::ui::friends_view::AmigosState::new()));
        st.refresh(&tok, &self.egui_ctx);
    }

    pub fn has_modification(&self, mod_id: &str) -> bool {
        let compiled = match mod_id {
            MOD_AMIGOS => cfg!(feature = "mod_amigos"),
            MOD_FERRAMENTAS => cfg!(feature = "mod_ferramentas"),
            MOD_PERMISSOES_CHAMADA => cfg!(feature = "mod_permissoes_chamada"),
            MOD_PERFIL => cfg!(feature = "mod_perfil"),
            MOD_MENSAGENS => cfg!(feature = "mod_mensagens"),
            MOD_GRUPOS => cfg!(feature = "mod_grupos"),
            MOD_TEMAS => cfg!(feature = "mod_temas"),
            MOD_LOJA => cfg!(feature = "mod_loja"),
            MOD_PAGINAS_GOLIVE => cfg!(feature = "mod_paginas_golive"),
            MOD_GRAVACAO => cfg!(feature = "mod_gravacao"),
            MOD_MIDIA_SALA => cfg!(feature = "mod_midia_sala"),
            MOD_CONTROLE_REMOTO => cfg!(feature = "mod_controle_remoto"),
            MOD_CHAT_AVANCADO => cfg!(feature = "mod_chat_avancado"),
            MOD_EFEITOS_CAMERA => cfg!(feature = "mod_efeitos_camera"),
            MOD_CAMERA_CELULAR => cfg!(feature = "mod_camera_celular"),
            MOD_DISCORD_RPC => cfg!(feature = "mod_discord_rpc"),
            MOD_MODO_STREAMER => cfg!(feature = "mod_modo_streamer"),
            MOD_ATALHOS => cfg!(feature = "mod_atalhos"),
            MOD_EFEITOS_SONOROS => cfg!(feature = "mod_efeitos_sonoros"),
            MOD_TELAS_COMPLETAS => cfg!(feature = "mod_telas_completas"),
            _ => false,
        };
        compiled && self.config.has_modification(mod_id)
    }

    #[cfg(feature = "mod_mensagens")]
    pub fn open_dm_inbox_route(&mut self, ctx: &egui::Context) {
        let tok = self.config.account_token.clone();
        #[cfg(feature = "mod_grupos")]
        if let Some(ref mut gm) = self.groups_mod {
            gm.show_dms = false;
        }
        let dm = self
            .dm_mod
            .get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()));
        dm.open_inbox(tok, ctx);
    }

    #[cfg(feature = "mod_mensagens")]
    pub fn open_dm_thread_route(&mut self, user_id: &str, name: &str, ctx: &egui::Context) {
        let tok = self.config.account_token.clone();
        #[cfg(feature = "mod_grupos")]
        if let Some(ref mut gm) = self.groups_mod {
            gm.show_dms = false;
        }
        let dm = self
            .dm_mod
            .get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()));
        dm.open_dm_with(user_id, name, tok, ctx);
    }

    #[cfg(feature = "mod_mensagens")]
    pub fn expand_dm_to_groups_fullscreen(&mut self, ctx: &egui::Context) {
        #[cfg(feature = "mod_grupos")]
        if self.has_modification(MOD_GRUPOS) {
            let tok = self.config.account_token.clone();
            if let Some(ref mut dm) = self.dm_mod {
                dm.open = false;
                dm.fullscreen_open = false;
                dm.sync_on_login(tok.clone().unwrap_or_default(), ctx);
            }
            let gm = self
                .groups_mod
                .get_or_insert_with(|| Box::new(crate::ui::groups_view::GroupsModState::new()));
            gm.ensure_loaded(tok, ctx);
            gm.open_messages();
            return;
        }
        if let Some(ref mut dm) = self.dm_mod {
            dm.open = true;
            dm.fullscreen_open = true;
        }
        let _ = ctx;
    }

    #[cfg(feature = "mod_mensagens")]
    pub fn collapse_dm_to_compact_modal(&mut self) {
        #[cfg(feature = "mod_grupos")]
        if let Some(ref mut gm) = self.groups_mod {
            gm.overlay_open = false;
            gm.show_dms = false;
        }
        if let Some(ref mut dm) = self.dm_mod {
            dm.fullscreen_open = false;
            dm.open = true;
        }
    }

    #[cfg(feature = "mod_mensagens")]
    pub fn reopen_ongoing_dm_call(&mut self, ctx: &egui::Context) {
        let tok = self.config.account_token.clone();
        self.room_docked = true;
        #[cfg(feature = "mod_grupos")]
        let has_groups = self.has_modification(MOD_GRUPOS);
        let target = self
            .dm_mod
            .as_ref()
            .and_then(|d| d.ongoing_dm_call.clone());
        let dm = self
            .dm_mod
            .get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()));
        if let Some((_, pid, pname)) = target {
            if !pid.is_empty() {
                dm.select_for_call(&pid, &pname, tok.clone(), ctx);
            }
        }
        #[cfg(feature = "mod_grupos")]
        if has_groups {
            dm.open = false;
            dm.fullscreen_open = false;
            let gm = self
                .groups_mod
                .get_or_insert_with(|| Box::new(crate::ui::groups_view::GroupsModState::new()));
            gm.ensure_loaded(tok, ctx);
            gm.open_messages();
            return;
        }
        dm.open = true;
        dm.fullscreen_open = true;
    }

    #[cfg(feature = "mod_mensagens")]
    pub fn join_dm_call_in_groups(
        &mut self,
        room: &str,
        peer_id: Option<&str>,
        peer_name: Option<&str>,
        ctx: &egui::Context,
    ) {
        let handle = room_handle_from_input(room);
        if handle.is_empty() {
            return;
        }
        if self.current_room.as_deref() != Some(handle.as_str()) {
            self.join_room_by_handle(&handle);
        }
        // Ligação 1:1 na DM nunca abre a tela normal de Sala: permanece encaixada
        // e é exibida diretamente no layout de 2 colunas da tela de Mensagens.
        self.room_docked = true;
        if let Some(pname) = peer_name.filter(|s| !s.is_empty()) {
            self.call_dock_label = Some(pname.to_string());
        }
        #[cfg(feature = "mod_grupos")]
        let has_groups = self.has_modification(MOD_GRUPOS);
        let tok = self.config.account_token.clone();
        let pid_str = peer_id.unwrap_or_default().to_string();
        let pname_str = peer_name.unwrap_or_default().to_string();
        let dm = self
            .dm_mod
            .get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()));
        dm.ongoing_dm_call = Some((handle, pid_str.clone(), pname_str.clone()));
        if !pid_str.is_empty() {
            dm.select_for_call(&pid_str, &pname_str, tok.clone(), ctx);
        }
        #[cfg(feature = "mod_grupos")]
        if has_groups {
            dm.open = false;
            dm.fullscreen_open = false;
            let gm = self
                .groups_mod
                .get_or_insert_with(|| Box::new(crate::ui::groups_view::GroupsModState::new()));
            gm.ensure_loaded(tok, ctx);
            gm.open_messages();
            return;
        }
        dm.open = true;
        dm.fullscreen_open = true;
    }

    pub fn join_room_by_handle(&mut self, raw: &str) {
        let handle = room_handle_from_input(raw);
        if handle.is_empty() {
            return;
        }
        if self.current_room.is_some() {
            self.leave_room();
        }
        self.room_docked = false;
        self.room_input = handle.clone();
        self.join_room_handle(handle);
    }

    pub fn send_ws_json(&self, payload: serde_json::Value) {
        let _ = self.sig_tx.send(SignalingCommand::SendRawJson(payload));
    }

    pub fn refresh_account_and_ws(&mut self) {
        if let Some(tok) = self.config.account_token.clone() {
            let ws = signaling_ws_url();
            let atx = self.auth_tx.clone();
            let ctx = self.egui_ctx.clone();
            let tok_thread = tok.clone();
            std::thread::Builder::new()
                .name("golive-acct-sync".into())
                .spawn(move || {
                    match fetch_me(&ws, &tok_thread) {
                        Ok(acc) => {
                            let _ = atx.send(AuthTaskResult::MeOk(acc));
                        }
                        Err(_) => {
                            let _ = atx.send(AuthTaskResult::MeErr);
                        }
                    }
                    ctx.request_repaint();
                })
                .ok();
            let _ = self.sig_tx.send(SignalingCommand::Connect {
                ws_url: signaling_ws_url(),
                name: self.effective_name().to_string(),
                client_id: self.config.client_id.clone(),
                token: Some(tok),
                install_id: self.config.install_id.clone(),
                device_id: self.config.device_id.clone(),
            });
        }
    }

    pub fn refresh_modifications_catalog(&mut self) {
        if self.mod_manager_loading {
            return;
        }
        self.mod_manager_loading = true;
        let base = crate::net::protocol::signaling_http_base(&signaling_ws_url());
        let tx = self.mod_mgr_tx.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::Builder::new()
            .name("golive-mod-cat".into())
            .spawn(move || {
                let list = crate::net::updater::fetch_modifications_catalog(&base);
                let _ = tx.send(ModMgrEvent::CatalogLoaded(list));
                ctx.request_repaint();
            })
            .ok();
    }

    pub fn apply_modifications_and_switch(&mut self, ctx: &egui::Context) {
        let selected: Vec<String> = self.mod_selection_draft.iter().cloned().collect();
        let catalog = if self.mod_catalog.is_empty() {
            crate::net::updater::builtin_mod_catalog_fallback()
        } else {
            self.mod_catalog.clone()
        };
        match crate::net::updater::apply_modifications_selection(&selected, &catalog) {
            Ok(crate::net::updater::ModsApplyOutcome::AppliedInPlace) => {
                self.config.enabled_modifications = selected;
                self.config.save();
                self.sync_modifications_runtime(ctx);
                self.mod_manager_status = Some("Modificacoes aplicadas na hora!".to_string());
            }
            Ok(crate::net::updater::ModsApplyOutcome::NeedsBinarySwitch { want_mods }) => {
                self.config.enabled_modifications = selected;
                self.config.save();
                self.sync_modifications_runtime(ctx);
                self.mod_manager_loading = true;
                self.mod_manager_status = Some(if want_mods {
                    "Baixando versao com suporte a modificacoes...".to_string()
                } else {
                    "Baixando nucleo puro ultra-leve...".to_string()
                });
                let base = crate::net::protocol::signaling_http_base(&signaling_ws_url());
                let tx = self.mod_mgr_tx.clone();
                let ctx_c = ctx.clone();
                std::thread::Builder::new()
                    .name("golive-mod-switch".into())
                    .spawn(move || {
                        let res = crate::net::updater::fetch_binary_switch_target(&base, want_mods);
                        let _ = tx.send(ModMgrEvent::BinarySwitchReady(res));
                        ctx_c.request_repaint();
                    })
                    .ok();
            }
            Err(e) => {
                self.mod_manager_status = Some(format!("Erro ao aplicar: {e}"));
            }
        }
    }

    pub fn sync_modifications_runtime(&mut self, ctx: &egui::Context) {
        let _ = ctx;
        let want_mods = !self.config.enabled_modifications.is_empty();
        self.shared_want_mods.store(want_mods, Ordering::Relaxed);
        if let Ok(mut mods) = self.shared_installed_mods.lock() {
            *mods = self.config.enabled_modifications.clone();
        }
        let _ = self.sig_tx.send(SignalingCommand::UpdateLiteMods(
            self.config.enabled_modifications.clone(),
        ));

        #[cfg(feature = "mod_amigos")]
        if !self.has_modification(MOD_AMIGOS) {
            if self.amigos.take().is_some() {
                self.send_tool_json(serde_json::json!({ "type": "presence-watch", "ids": [] }));
            }
        } else if self.logged_account.is_some() && self.amigos.is_none() {
            self.start_amigos();
        }
        #[cfg(feature = "mod_ferramentas")]
        if !self.has_modification(MOD_FERRAMENTAS) {
            self.room_tools = None;
        } else if self.room_tools.is_none() {
            self.room_tools = Some(Box::new(RoomToolsState::new()));
        }
        #[cfg(feature = "mod_permissoes_chamada")]
        if !self.has_modification(MOD_PERMISSOES_CHAMADA) {
            self.manage_room_mod = None;
        } else if self.manage_room_mod.is_none() {
            self.manage_room_mod = Some(Box::new(ManageRoomModState::new()));
        }
        #[cfg(feature = "mod_perfil")]
        if !self.has_modification(MOD_PERFIL) {
            self.profile_mod = None;
        } else if self.profile_mod.is_none() {
            self.profile_mod = Some(Box::new(ProfileModState::new()));
        }
        #[cfg(feature = "mod_temas")]
        if !self.has_modification(MOD_TEMAS) {
            self.themes_mod = None;
            crate::ui::theme::apply_golive_theme(ctx);
        }
        #[cfg(feature = "mod_loja")]
        if !self.has_modification(MOD_LOJA) {
            self.store_mod = None;
        }
        #[cfg(feature = "mod_paginas_golive")]
        if !self.has_modification(MOD_PAGINAS_GOLIVE) {
            self.pages_mod = None;
        }
        #[cfg(feature = "mod_mensagens")]
        if !self.has_modification(MOD_MENSAGENS) {
            self.dm_mod = None;
        }
        #[cfg(feature = "mod_grupos")]
        if !self.has_modification(MOD_GRUPOS) {
            self.groups_mod = None;
        }
        #[cfg(feature = "mod_gravacao")]
        if !self.has_modification(MOD_GRAVACAO) {
            if let Some(mut rec) = self.recording_mod.take() {
                if let Some(notice) = rec.stop() {
                    self.send_ws_json(notice);
                }
                rec.shutdown(&self.mixer, &self.mic);
            }
        }
        #[cfg(feature = "mod_midia_sala")]
        if !self.has_modification(MOD_MIDIA_SALA) {
            self.room_media_mod = None;
            self.room_media_add = None;
        }
        #[cfg(feature = "mod_controle_remoto")]
        if !self.has_modification(MOD_CONTROLE_REMOTO) {
            self.remote_ctrl_mod = None;
        }
        #[cfg(feature = "mod_chat_avancado")]
        if !self.has_modification(MOD_CHAT_AVANCADO) {
            self.chat_adv = None;
        }
        crate::win_tray::trim_process_working_set();
    }

    pub fn has_active_media_tools(&self) -> bool {
        #[cfg(feature = "mod_ferramentas")]
        {
            self.has_modification(MOD_FERRAMENTAS)
                && self.room_tools.as_ref().is_some_and(|rt| {
                    rt.tools
                        .iter()
                        .any(|t| crate::net::room_tools::is_media_tool_kind(&t.kind))
                })
        }
        #[cfg(not(feature = "mod_ferramentas"))]
        {
            false
        }
    }

    pub fn is_room_owner(&self) -> bool {
        let Some(ref uid) = self.self_user_id else {
            return false;
        };
        self.room_owner_id.as_deref() == Some(uid.as_str())
    }

    pub fn is_room_manager(&self) -> bool {
        let Some(ref uid) = self.self_user_id else {
            return false;
        };
        self.room_owner_id.as_deref() == Some(uid.as_str())
            || self.room_admins.iter().any(|a| &a.id == uid)
    }

    pub fn is_peer_owner(&self, user_id: Option<&str>) -> bool {
        let Some(uid) = user_id else {
            return false;
        };
        self.room_owner_id.as_deref() == Some(uid)
    }

    pub fn is_peer_admin(&self, user_id: Option<&str>) -> bool {
        let Some(uid) = user_id else {
            return false;
        };
        self.room_admins.iter().any(|a| a.id == uid)
    }

    pub fn is_peer_silenced(&self, user_id: Option<&str>) -> bool {
        let Some(uid) = user_id else {
            return false;
        };
        self.room_silenced.iter().any(|s| s == uid)
    }

    pub fn save_room_info(&mut self, description: Option<String>, category: Option<Option<String>>) {
        let _ = self.sig_tx.send(SignalingCommand::SetRoomInfo {
            description,
            category,
        });
    }

    pub fn set_room_permission(&self, key: &str, allowed: bool) {
        let _ = self.sig_tx.send(SignalingCommand::SetRoomPermission {
            key: key.to_string(),
            allowed,
        });
    }

    pub fn add_room_admin(&self, user_id: &str) {
        let _ = self.sig_tx.send(SignalingCommand::AddRoomAdmin {
            user_id: user_id.to_string(),
        });
    }

    pub fn remove_room_admin(&self, user_id: &str) {
        let _ = self.sig_tx.send(SignalingCommand::RemoveRoomAdmin {
            user_id: user_id.to_string(),
        });
    }

    pub fn set_room_member_limit(&self, limit: Option<u32>) {
        let _ = self.sig_tx.send(SignalingCommand::SetRoomMemberLimit { limit });
    }

    pub fn set_room_capture_protection(&self, enabled: Option<bool>, watermark: Option<bool>) {
        let _ = self
            .sig_tx
            .send(SignalingCommand::SetRoomCaptureProtection { enabled, watermark });
    }

    pub fn request_room_bans(&self) {
        let _ = self.sig_tx.send(SignalingCommand::RequestRoomBans);
    }

    pub fn unban_member(&self, user_id: &str) {
        let _ = self.sig_tx.send(SignalingCommand::RoomUnban {
            user_id: user_id.to_string(),
        });
    }

    pub fn send_tool_json(&self, payload: serde_json::Value) {
        let _ = self.sig_tx.send(SignalingCommand::SendRawJson(payload));
    }

    #[cfg(feature = "mod_perfil")]
    pub fn open_profile_account(&mut self, user_id: String) {
        if !self.has_modification(MOD_PERFIL) || user_id.trim().is_empty() {
            return;
        }
        let is_self = self
            .logged_account
            .as_ref()
            .is_some_and(|a| a.id == user_id);
        let ws = signaling_ws_url();
        let tok = self.config.account_token.clone();
        let mtx = self.meta_tx.clone();
        let ctx = self.egui_ctx.clone();

        let Some(ref mut prof) = self.profile_mod else {
            return;
        };
        prof.open_profile_target = Some(ProfileTarget::Account(user_id.clone()));
        prof.profile_error = None;
        prof.profile_loading_id = Some(user_id.clone());
        prof.editing_self = false;
        prof.action_status = None;
        prof.comment_draft.clear();

        if !prof.badges_requested {
            prof.badges_requested = true;
            let tx = prof.action_tx.clone();
            let ws_b = ws.clone();
            let tok_b = tok.clone();
            let ctx_b = ctx.clone();
            std::thread::Builder::new()
                .name("golive-badges".into())
                .spawn(move || {
                    let res = crate::net::auth::fetch_badges_catalog(&ws_b, tok_b.as_deref());
                    let _ = tx.send(ProfileModActionEvent::BadgesLoaded(res));
                    ctx_b.request_repaint();
                })
                .ok();
        }
        if is_self {
            if let Some(ref t) = tok {
                let tx = prof.action_tx.clone();
                let ws_p = ws.clone();
                let t_p = t.clone();
                let ctx_p = ctx.clone();
                std::thread::Builder::new()
                    .name("golive-comment-privacy".into())
                    .spawn(move || {
                        let res = crate::net::auth::get_profile_comment_privacy(&ws_p, &t_p);
                        let _ = tx.send(ProfileModActionEvent::PrivacyLoaded(res));
                        ctx_p.request_repaint();
                    })
                    .ok();
            }
        }

        let uid = user_id.clone();
        std::thread::Builder::new()
            .name("golive-profile".into())
            .spawn(move || {
                let res = fetch_user_profile(&ws, &uid, tok.as_deref());
                let _ = mtx.send(MetaFeedEvent::UserProfileLoaded(uid, res));
                ctx.request_repaint();
            })
            .ok();
    }

    #[cfg(feature = "mod_perfil")]
    pub fn open_profile_guest(&mut self, name: String, avatar_url: Option<String>) {
        if !self.has_modification(MOD_PERFIL) {
            return;
        }
        let Some(ref mut prof) = self.profile_mod else {
            return;
        };
        prof.open_profile_target = Some(ProfileTarget::Guest { name, avatar_url });
        prof.profile_loading_id = None;
        prof.profile_error = None;
    }

    pub fn open_pro_page(&mut self, ctx: &egui::Context) {
        let tok = self.config.account_token.clone();
        let page = self
            .pro_page
            .get_or_insert_with(|| Box::new(crate::ui::pro_view::ProPageState::new()));
        page.open(tok, ctx);
    }

    #[cfg(feature = "mod_perfil")]
    pub fn open_self_profile(&mut self) {
        if !self.has_modification(MOD_PERFIL) {
            return;
        }
        if let Some(ref acc) = self.logged_account {
            self.open_profile_account(acc.id.clone());
        } else if let Some(ref uid) = self.self_user_id {
            if !uid.starts_with("guest:") {
                self.open_profile_account(uid.clone());
                return;
            }
            self.open_profile_guest(self.effective_name().to_string(), None);
        } else {
            self.open_profile_guest(self.effective_name().to_string(), None);
        }
    }

    #[cfg(feature = "mod_perfil")]
    pub fn close_profile_modal(&mut self) {
        if let Some(ref mut prof) = self.profile_mod {
            prof.open_profile_target = None;
            prof.profile_loading_id = None;
            prof.profile_error = None;
            prof.profile_banner_textures.clear();
            prof.profile_banner_textures.shrink_to_fit();
            prof.profile_banner_in_flight.clear();
        }
        #[cfg(feature = "mod_ferramentas")]
        {
            self.wb_image_textures.clear();
            self.wb_image_textures.shrink_to_fit();
        }
        crate::win_tray::trim_process_working_set();
    }

    #[cfg(feature = "mod_perfil")]
    pub fn resolve_and_load_profile_banner(&mut self, raw_url: Option<&str>) -> Option<egui::TextureId> {
        let raw = raw_url?.trim();
        if raw.is_empty() {
            return None;
        }
        // Sem o fragmento (`#shape=square&deco=...` do avatar): nao faz parte da imagem.
        let full = resolve_media_url(raw.split('#').next().unwrap_or(raw))?;

        let prof = self.profile_mod.as_mut()?;
        if let Some(tex) = prof.profile_banner_textures.get(&full) {
            return Some(tex.id());
        }
        if prof.profile_banner_textures.len() >= 6 || !prof.profile_banner_in_flight.insert(full.clone()) {
            return None;
        }

        let mtx = self.meta_tx.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::Builder::new()
            .name("golive-prof-banner".into())
            .spawn(move || {
                let res = crate::net::auth::build_http_agent(Duration::from_secs(5))
                    .and_then(|agent| crate::net::auth::fetch_image_bytes(&agent, &full))
                    // Banner `h-32` na largura do cartao (ate 672 px) com `background-size: cover`
                    // e o avatar quadrado de 96 px: ate 1024x448 cobre os dois em telas HiDPI.
                    // As texturas saem da memoria quando o perfil fecha.
                    .and_then(|bytes| crate::media::image_decode::decode_image_to_rgba(&bytes, 1024, 448));
                match res {
                    Ok((width, height, rgba)) => {
                        let _ = mtx.send(MetaFeedEvent::ProfileBannerReady {
                            url: full,
                            width,
                            height,
                            rgba,
                        });
                    }
                    Err(_) => {
                        let _ = mtx.send(MetaFeedEvent::ProfileBannerFailed { url: full });
                    }
                }
                ctx.request_repaint();
            })
            .ok();
        None
    }

    pub fn room_silence_peer(&self, user_id: &str, silenced: bool) {
        let _ = self.sig_tx.send(SignalingCommand::RoomSilence {
            user_id: user_id.to_string(),
            silenced,
        });
    }

    pub fn room_kick_peer(&self, user_id: &str) {
        let _ = self.sig_tx.send(SignalingCommand::RoomKick {
            user_id: user_id.to_string(),
        });
    }

    pub fn room_ban_peer(&self, user_id: &str) {
        let _ = self.sig_tx.send(SignalingCommand::RoomBan {
            user_id: user_id.to_string(),
        });
    }

    pub fn default_avatar_texture_id(&mut self) -> Option<egui::TextureId> {
        if let Some(ref tex) = self.default_avatar_tex {
            return Some(tex.id());
        }
        let bytes = include_bytes!("../assets/default_avatar_01.png");
        let (rw, rh, r_rgba) =
            crate::media::image_decode::decode_image_to_rgba(bytes, 128, 128).ok()?;
        let (w, h, rgba) = crate::media::image_decode::crop_and_mask_circle_rgba(rw, rh, &r_rgba);
        let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        let handle = self.egui_ctx.load_texture(
            "golive_default_avatar_01",
            image,
            egui::TextureOptions::LINEAR,
        );
        let id = handle.id();
        self.default_avatar_tex = Some(handle);
        Some(id)
    }

    #[cfg(feature = "mod_ferramentas")]
    pub fn get_or_decode_wb_image(&mut self, stroke_id: &str, data_url: &str) -> Option<egui::TextureId> {
        if let Some(tex) = self.wb_image_textures.get(stroke_id) {
            return Some(tex.id());
        }
        let raw = crate::net::room_tools::decode_data_url_image(data_url)?;
        let (w, h, rgba) = crate::media::image_decode::decode_image_to_rgba(&raw, 720, 720).ok()?;
        if self.wb_image_textures.len() >= 24 {
            self.wb_image_textures.clear();
        }
        let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        let handle = self.egui_ctx.load_texture(
            format!("golive_wb_img_{}", stroke_id),
            image,
            egui::TextureOptions::LINEAR,
        );
        let id = handle.id();
        self.wb_image_textures.insert(stroke_id.to_string(), handle);
        Some(id)
    }

    pub fn resolve_and_load_avatar(&mut self, raw_url: Option<&str>) -> Option<egui::TextureId> {
        let Some(raw) = raw_url.map(str::trim).filter(|s| !s.is_empty()) else {
            return self.default_avatar_texture_id();
        };
        let is_square = raw.contains("shape=square");
        let Some(http_url) = resolve_media_url(raw.split('#').next().unwrap_or(raw)) else {
            return self.default_avatar_texture_id();
        };
        let cache_key = if is_square {
            format!("{http_url}#sq")
        } else {
            http_url.clone()
        };

        if let Some(tex) = self.avatar_textures.get(&cache_key) {
            let id = tex.id();
            if self.avatar_lru.back() != Some(&cache_key) {
                self.avatar_lru.retain(|k| k != &cache_key);
                self.avatar_lru.push_back(cache_key);
            }
            return Some(id);
        }
        if self
            .avatar_failed
            .get(&cache_key)
            .is_some_and(|at| at.elapsed() < Duration::from_secs(120))
        {
            return self.default_avatar_texture_id();
        }
        // No maximo 4 downloads ao mesmo tempo; os outros entram nos proximos quadros.
        if self.avatar_in_flight.len() >= 4 || !self.avatar_in_flight.insert(cache_key.clone()) {
            return self.default_avatar_texture_id();
        }

        let mtx = self.meta_tx.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::Builder::new()
            .name("golive-avatar".into())
            .spawn(move || {
                let res = crate::net::auth::build_http_agent(Duration::from_secs(5))
                    .and_then(|agent| crate::net::auth::fetch_image_bytes(&agent, &http_url))
                    .and_then(|bytes| crate::media::image_decode::decode_image_to_rgba(&bytes, 96, 96))
                    .map(|(rw, rh, r_rgba)| {
                        if is_square {
                            crate::media::image_decode::crop_square_rgba(rw, rh, &r_rgba)
                        } else {
                            crate::media::image_decode::crop_and_mask_circle_rgba(rw, rh, &r_rgba)
                        }
                    });
                match res {
                    Ok((width, height, rgba)) => {
                        let _ = mtx.send(MetaFeedEvent::AvatarReady {
                            url: cache_key,
                            width,
                            height,
                            rgba,
                        });
                    }
                    Err(_) => {
                        let _ = mtx.send(MetaFeedEvent::AvatarFailed { url: cache_key });
                    }
                }
                ctx.request_repaint();
            })
            .ok();
        self.default_avatar_texture_id()
    }

    pub fn refresh_logged_account_and_ws(&self, ctx: &egui::Context) {
        let Some(tok) = self.config.account_token.clone() else {
            return;
        };
        let ws = signaling_ws_url();
        let atx = self.auth_tx.clone();
        let c = ctx.clone();
        std::thread::Builder::new()
            .name("golive-me-refresh".into())
            .spawn(move || {
                if let Ok(acc) = fetch_me(&ws, &tok) {
                    let _ = atx.send(AuthTaskResult::MeOk(acc));
                    c.request_repaint();
                }
            })
            .ok();
    }

/// Uma imagem da rede como textura (sem recorte), no maximo `max_px` de lado. `None` ate chegar.
/// Como `resolve_and_load_image`, com o tamanho da imagem (para manter a proporcao).
    pub fn resolve_image_sized(&mut self, raw_url: &str, max_px: u32) -> Option<(egui::TextureId, egui::Vec2)> {
        let id = self.resolve_and_load_image(raw_url, max_px)?;
        let full = resolve_media_url(raw_url.trim())?;
        self.image_textures.get(&full).map(|t| (id, t.size_vec2()))
    }

    pub fn resolve_and_load_image(&mut self, raw_url: &str, max_px: u32) -> Option<egui::TextureId> {
        let full = resolve_media_url(raw_url.trim())?;
        if let Some(tex) = self.image_textures.get(&full) {
            let id = tex.id();
            if self.image_lru.back() != Some(&full) {
                self.image_lru.retain(|k| k != &full);
                self.image_lru.push_back(full);
            }
            return Some(id);
        }
        if self.image_failed.get(&full).is_some_and(|at| at.elapsed() < Duration::from_secs(120)) {
            return None;
        }
        if self.image_in_flight.len() >= 4 || !self.image_in_flight.insert(full.clone()) {
            return None;
        }
        let mtx = self.meta_tx.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::Builder::new()
            .name("golive-image".into())
            .spawn(move || {
                let res = crate::net::auth::build_http_agent(Duration::from_secs(6))
                    .and_then(|agent| crate::net::auth::fetch_image_bytes(&agent, &full))
                    .and_then(|bytes| crate::media::image_decode::decode_image_to_rgba(&bytes, max_px, max_px));
                let _ = match res {
                    Ok((width, height, rgba)) => mtx.send(MetaFeedEvent::ImageReady { url: full, width, height, rgba }),
                    Err(_) => mtx.send(MetaFeedEvent::ImageFailed { url: full }),
                };
                ctx.request_repaint();
            })
            .ok();
        None
    }

    pub fn click_partner_cta(&self, partner: &crate::net::protocol::PartnerCardData) {
        if !partner.is_house_ad() {
            let _ = self.sig_tx.send(SignalingCommand::ReportPartnerClick {
                id: partner.id.clone(),
                source: "card".to_string(),
            });
        }
        if let Some(ref url) = partner.button_url {
            crate::ui::external_link::request(url);
        }
    }

    pub fn room_invite_url(&self) -> String {
        let room = self.current_room.as_deref().unwrap_or("").trim();
        if room.is_empty() {
            "https://golive.nemtudo.me".to_string()
        } else {
            format!("https://golive.nemtudo.me/watch/{}", room)
        }
    }

    pub fn copy_room_invite_url(&mut self, ctx: &egui::Context) {
        let url = self.room_invite_url();
        ctx.copy_text(url);
        self.room_link_copied_until_ms = now_epoch_ms() + 2000;
    }

    pub fn is_streamer_mode_active(&self) -> bool {
        self.has_modification(MOD_MODO_STREAMER)
            && self.is_room_manager()
            && self.logged_account.is_some()
            && self.config.streamer_mode
    }

    pub fn play_sound_cue(&mut self, cue_name: &str) {
        #[cfg(feature = "mod_efeitos_sonoros")]
        {
            if !self.has_modification(MOD_EFEITOS_SONOROS) || !self.config.sound_effects_enabled {
                return;
            }
            use crate::media::sound_effects::{SoundCue, SoundEffectsState};
            let cue = match cue_name {
                "join" => SoundCue::Join,
                "leave" => SoundCue::Leave,
                "share_start" => SoundCue::ShareStart,
                "share_stop" => SoundCue::ShareStop,
                "mention" => SoundCue::Mention,
                "mic_on" => SoundCue::MicOn,
                "mic_off" => SoundCue::MicOff,
                "deafen" => SoundCue::Deafen,
                "undeafen" => SoundCue::Undeafen,
                "connect" => SoundCue::Connect,
                "hangup" => SoundCue::HangUp,
                "gift" => SoundCue::FriendOrGift,
                "dm" => SoundCue::DirectMessage,
                "purchase" => SoundCue::Purchase,
                _ => return,
            };
            let sfx = self.sound_fx.get_or_insert_with(|| Box::new(SoundEffectsState::new()));
            sfx.play(cue, true, &self.mixer);
        }
        #[cfg(not(feature = "mod_efeitos_sonoros"))]
        let _ = cue_name;
    }

    pub fn copy_obs_source_url(&mut self, tile: &MediaTileEntry, ctx: &egui::Context) {
        let room = self.current_room.as_deref().unwrap_or("").trim();
        let export_id = if tile.is_self {
            let self_id = self.self_user_id.as_deref().or(self.self_id.as_deref());
            match (tile.channel.as_deref(), self_id) {
                (Some(ch), Some(sid)) => format!("{}:{}", ch, sid),
                _ => tile.tile_id.clone(),
            }
        } else {
            tile.tile_id.clone()
        };
        #[cfg(feature = "mod_modo_streamer")]
        let url = if self.has_modification(MOD_MODO_STREAMER) && !room.is_empty() {
            let author_id = self
                .logged_account
                .as_ref()
                .map(|a| a.id.as_str())
                .or(self.self_user_id.as_deref())
                .unwrap_or("lite");
            let author_name = self.effective_name();
            let u = crate::net::obs_token::build_authenticated_obs_url(
                room,
                &export_id,
                author_id,
                author_name,
            );
            let st = self.streamer_mod.get_or_insert_with(|| {
                Box::new(crate::ui::streamer_mode_modal::StreamerModeModState::new())
            });
            st.open_obs(tile.title.clone(), u.clone());
            u
        } else if room.is_empty() {
            "https://golive.nemtudo.me".to_string()
        } else {
            format!("https://golive.nemtudo.me/stream/{}/{}", room, export_id)
        };
        #[cfg(not(feature = "mod_modo_streamer"))]
        let url = if room.is_empty() {
            "https://golive.nemtudo.me".to_string()
        } else {
            format!("https://golive.nemtudo.me/stream/{}/{}", room, export_id)
        };
        ctx.copy_text(url);
        self.obs_copied_tile_until = Some((tile.tile_id.clone(), now_epoch_ms() + 2000));
    }

    fn ensure_partner_images_loaded(&mut self) {
        let partner = self.effective_partner();

        match partner.image_url.as_deref().map(str::trim) {
            Some(url) if crate::net::protocol::is_safe_http_url(url) => {
                if self.partner_banner_url_loaded.as_deref() != Some(url) {
                    self.partner_banner_tex = None;
                    self.spawn_partner_image_fetch(url.to_string(), PartnerImageKind::Banner);
                }
            }
            _ => {
                self.partner_banner_tex = None;
                self.partner_banner_url_loaded = None;
            }
        }

        match partner.icon_url.as_deref().map(str::trim) {
            Some(url) if crate::net::protocol::is_safe_http_url(url) => {
                if self.partner_icon_url_loaded.as_deref() != Some(url) {
                    self.partner_icon_tex = None;
                    self.spawn_partner_image_fetch(url.to_string(), PartnerImageKind::Icon);
                }
            }
            _ => {
                self.partner_icon_tex = None;
                self.partner_icon_url_loaded = None;
            }
        }
    }

    fn spawn_partner_image_fetch(&mut self, url: String, kind: PartnerImageKind) {
        if !self.partner_image_in_flight.insert(url.clone()) {
            return;
        }
        let mtx = self.meta_tx.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::Builder::new()
            .name("golive-partner-img".into())
            .spawn(move || {
                let Ok(agent) = crate::net::auth::build_http_agent(Duration::from_secs(6)) else {
                    let _ = mtx.send(MetaFeedEvent::PartnerImageFailed { url });
                    return;
                };
                let (max_w, max_h) = match kind {
                    PartnerImageKind::Banner => (520, 260),
                    PartnerImageKind::Icon => (96, 96),
                };
                match crate::net::auth::fetch_image_bytes(&agent, &url)
                    .and_then(|bytes| crate::media::image_decode::decode_image_to_rgba(&bytes, max_w, max_h))
                {
                    Ok((width, height, rgba)) => {
                        let _ = mtx.send(MetaFeedEvent::PartnerImageReady {
                            url,
                            kind,
                            width,
                            height,
                            rgba,
                        });
                    }
                    Err(err) => {
                        crate::diag_warn!("partner", "falha ao carregar imagem do anuncio {}: {}", url, err);
                        let _ = mtx.send(MetaFeedEvent::PartnerImageFailed { url });
                    }
                }
                ctx.request_repaint();
            })
            .ok();
    }

    pub fn is_tile_actively_recording(&self, tile_id: &str) -> bool {
        #[cfg(feature = "mod_gravacao")]
        {
            return self
                .recording_mod
                .as_ref()
                .is_some_and(|r| r.is_recording_tile(tile_id));
        }
        #[cfg(not(feature = "mod_gravacao"))]
        {
            let _ = tile_id;
            false
        }
    }

    pub fn is_tile_recording_or_clipping(&self, tile_id: &str) -> bool {
        #[cfg(feature = "mod_gravacao")]
        {
            return self
                .recording_mod
                .as_ref()
                .is_some_and(|r| r.wants_video_for(tile_id));
        }
        #[cfg(not(feature = "mod_gravacao"))]
        {
            let _ = tile_id;
            false
        }
    }

    pub fn is_tile_high_priority(&self, tile_id: &str) -> bool {
        self.focused_tile_id.as_deref() == Some(tile_id)
            || self.hyperfocus_tile_id.as_deref() == Some(tile_id)
            || self.fullscreen_tile_id.as_deref() == Some(tile_id)
            || self.pip_tile_id.as_deref() == Some(tile_id)
            || self.is_tile_actively_recording(tile_id)
    }

    pub fn enter_fullscreen(&mut self, tile_id: String, ctx: &egui::Context) {
        self.fullscreen_tile_id = Some(tile_id);
        if !self.was_os_fullscreen {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            self.was_os_fullscreen = true;
        }
        self.sync_video_render_policies();
    }

    pub fn exit_fullscreen(&mut self, ctx: &egui::Context) {
        self.fullscreen_tile_id = None;
        if self.was_os_fullscreen {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            self.was_os_fullscreen = false;
        }
        self.sync_video_render_policies();
    }

    pub fn toggle_fullscreen(&mut self, tile_id: String, ctx: &egui::Context) {
        if self.fullscreen_tile_id.as_deref() == Some(tile_id.as_str()) {
            self.exit_fullscreen(ctx);
        } else {
            self.enter_fullscreen(tile_id, ctx);
        }
    }

    pub fn toggle_pip(&mut self, tile_id: String, ctx: &egui::Context) {
        if self.pip_tile_id.as_deref() == Some(tile_id.as_str()) {
            self.pip_tile_id = None;
        } else {
            self.pip_tile_id = Some(tile_id);
            if self.fullscreen_tile_id.is_some() {
                self.exit_fullscreen(ctx);
                return;
            }
        }
        self.sync_video_render_policies();
    }

    pub fn close_pip(&mut self) {
        if self.pip_tile_id.take().is_some() {
            self.sync_video_render_policies();
        }
    }

    pub fn set_window_visible_from_ui(&mut self, ctx: &egui::Context) {
        self.window_hidden = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    pub fn is_tile_preview_enabled(&self, tile_id: &str, is_focused: bool) -> bool {
        if self.is_tile_recording_or_clipping(tile_id) {
            return true;
        }
        should_enable_tile_preview(
            is_focused,
            self.fullscreen_tile_id.as_deref() == Some(tile_id),
            self.pip_tile_id.as_deref() == Some(tile_id),
            self.config.grid_video_preview,
            self.enabled_grid_preview_tiles.contains(tile_id),
        )
    }

    pub fn toggle_tile_preview(&mut self, tile_id: &str) {
        if self.config.grid_video_preview {
            let tiles = self.collect_media_tiles();
            self.config.grid_video_preview = false;
            self.enabled_grid_preview_tiles.clear();
            for t in tiles {
                if t.tile_id != tile_id {
                    self.enabled_grid_preview_tiles.insert(t.tile_id);
                }
            }
            self.config.save();
        } else if !self.enabled_grid_preview_tiles.remove(tile_id) {
            self.enabled_grid_preview_tiles.insert(tile_id.to_string());
        }
        self.sync_video_render_policies();
    }

    pub fn trigger_manual_update_check(&mut self) {
        self.update_state = UpdateDownloadState::Checking;
        self.update_dismissed_session = false;
        let _ = self.meta_wake_tx.send(MetaPollCmd::CheckUpdateNow);
    }

    pub fn start_update_install(&mut self, update: &AvailableUpdate) {
        self.update_state = UpdateDownloadState::Downloading {
            downloaded: 0,
            total: None,
        };
        crate::net::updater::start_update_download_and_apply(
            update.clone(),
            self.update_tx.clone(),
            self.egui_ctx.clone(),
        );
    }

    pub fn set_start_with_windows(&mut self, enabled: bool) {
        self.config.start_with_windows = enabled;
        if let Err(err) = sync_autostart_registry(enabled) {
            self.home_error = Some(err.clone());
            self.room_banner_error = Some(err);
        }
        self.tray
            .set_flags(self.config.start_with_windows, self.config.minimize_to_tray_on_close);
        self.config.save();
    }

    pub fn set_minimize_to_tray_on_close(&mut self, enabled: bool) {
        self.config.minimize_to_tray_on_close = enabled;
        self.tray
            .set_flags(self.config.start_with_windows, self.config.minimize_to_tray_on_close);
        self.config.save();
    }

    pub fn request_real_quit(&mut self, ctx: &egui::Context) {
        self.force_quit_requested = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    pub fn skip_optional_update(&mut self, version: &str) {
        self.config.skipped_update_version = Some(version.to_string());
        self.config.save();
        self.update_dismissed_session = true;
    }

    pub fn sync_video_render_policies(&mut self) {
        if (self.window_hidden || self.room_docked) && self.pip_tile_id.is_none() {
            for w in &self.active_screen_slots {
                w.preview_enabled.store(false, Ordering::Relaxed);
            }
            for peer in &self.peers {
                if peer.is_obs() || peer.is_silent_moderator() {
                    continue;
                }
                self.policy_map.set("screen", &peer.id, VIEW_POLICY_HIDDEN);
                self.policy_map.set("camera", &peer.id, VIEW_POLICY_HIDDEN);
                for &slot in SCREEN_CHANNELS.iter().skip(1) {
                    if self
                        .remote_resolutions
                        .contains_key(&(slot.to_string(), peer.id.clone()))
                    {
                        self.policy_map.set(slot, &peer.id, VIEW_POLICY_HIDDEN);
                    }
                }
                for f in &peer.files {
                    if f.mode != "music" {
                        self.policy_map.set(&f.channel, &peer.id, VIEW_POLICY_HIDDEN);
                    }
                }
            }
            self.texture_pool.clear();
            self.remote_video_mailbox.clear();
            if !self.share_thumb_textures.is_empty() {
                self.clear_share_thumbnails();
            }
            return;
        }

        for w in &self.active_screen_slots {
            let tile_id = format!("self:{}", w.slot);
            let active_view = self.is_tile_high_priority(&tile_id);
            let show = self.is_tile_preview_enabled(&tile_id, active_view);
            w.preview_enabled.store(show, Ordering::Relaxed);
            if !show {
                self.texture_pool.remove(&tile_id);
            }
        }

        let active_policy_keys = self.policy_map.keys();
        let mut seen_remote: Vec<(String, String, bool)> = Vec::new();
        for peer in &self.peers {
            if peer.is_obs() || peer.is_silent_moderator() {
                continue;
            }
            let pid = &peer.id;
            seen_remote.push(("screen".to_string(), pid.clone(), false));
            seen_remote.push(("camera".to_string(), pid.clone(), false));
            let announced_screens = peer.screens.unwrap_or(0);
            for (idx, &slot) in SCREEN_CHANNELS.iter().enumerate().skip(1) {
                if idx < announced_screens
                    || self.remote_resolutions.contains_key(&(slot.to_string(), pid.clone()))
                    || active_policy_keys.iter().any(|(c, p)| c == slot && p == pid)
                {
                    seen_remote.push((slot.to_string(), pid.clone(), false));
                }
            }
            for f in &peer.files {
                if f.mode != "music" {
                    seen_remote.push((f.channel.clone(), pid.clone(), true));
                }
            }
        }

        let mut visible_remote_count = 0usize;
        for (ch, pid, is_file) in &seen_remote {
            let tile_id = if *is_file {
                format!("file:{}:{}", ch, pid)
            } else {
                format!("{}:{}", ch, pid)
            };
            let stopped = self.stopped_remote_tiles.contains(&(ch.clone(), pid.clone()));
            if !stopped
                && (self.is_tile_high_priority(&tile_id)
                    || self.is_tile_recording_or_clipping(&tile_id)
                    || self.config.grid_video_preview
                    || self.enabled_grid_preview_tiles.contains(&tile_id))
            {
                visible_remote_count += 1;
            }
        }

        let grid_policy = if visible_remote_count <= 2 {
            VIEW_POLICY_GRID_LARGE
        } else {
            VIEW_POLICY_GRID_MULTI
        };

        for (ch, pid, is_file) in seen_remote {
            let tile_id = if is_file {
                format!("file:{}:{}", ch, pid)
            } else {
                format!("{}:{}", ch, pid)
            };
            let high_prio = self.is_tile_high_priority(&tile_id);
            let stopped = self.stopped_remote_tiles.contains(&(ch.clone(), pid.clone()));
            let rec_or_clip = self.is_tile_recording_or_clipping(&tile_id);
            let mode = if stopped {
                VIEW_POLICY_HIDDEN
            } else if high_prio {
                VIEW_POLICY_FOCUSED
            } else if rec_or_clip
                || self.config.grid_video_preview
                || self.enabled_grid_preview_tiles.contains(&tile_id)
            {
                grid_policy
            } else {
                VIEW_POLICY_HIDDEN
            };
            self.policy_map.set(&ch, &pid, mode);
            if mode == VIEW_POLICY_HIDDEN {
                self.texture_pool.remove(&format!("remote:{}:{}", ch, pid));
            }
        }
    }

    pub fn collect_media_tiles(&self) -> Vec<MediaTileEntry> {
        let mut tiles = Vec::new();

        // 1. Telas locais (Free 1 / Pro multi-tela)
        for (idx, worker) in self.active_screen_slots.iter().enumerate() {
            let tile_id = format!("self:{}", worker.slot);
            tiles.push(MediaTileEntry {
                tile_id,
                texture_key: format!("self:{}", worker.slot),
                title: if idx == 0 {
                    format!("{} (Voce)", self.effective_name())
                } else {
                    format!("{} (Tela {})", self.effective_name(), idx + 1)
                },
                badge: if worker.has_audio {
                    format!("{} • Com som", worker.target_label)
                } else {
                    worker.target_label.clone()
                },
                is_self: true,
                is_stopped_by_us: false,
                is_resuming: false,
                is_ad_paused: false,
                placeholder_note: None,
                channel: Some(worker.slot.clone()),
                peer_id: None,
                volume_key: None,
                resolution_label: Some(format!(
                    "{}x{} {}fps",
                    worker.output_width,
                    worker.output_height,
                    self.current_effective_fps()
                )),
                tool_id: None,
                tool_kind: None,
            });
        }

        // 2. Camera local
        if self.camera_active {
            tiles.push(MediaTileEntry {
                tile_id: "self:camera".to_string(),
                texture_key: "self:camera".to_string(),
                title: format!("{} (Voce)", self.effective_name()),
                badge: "Sua camera".to_string(),
                is_self: true,
                is_stopped_by_us: false,
                is_resuming: false,
                is_ad_paused: false,
                placeholder_note: None,
                channel: Some("camera".to_string()),
                peer_id: None,
                volume_key: None,
                resolution_label: Some("640x360".to_string()),
                tool_id: None,
                tool_kind: None,
            });
        }

        // 2b. Arquivos locais transmitidos por voce (`file1..file3` em modo video)
        #[cfg(feature = "mod_midia_sala")]
        if self.has_modification(MOD_MIDIA_SALA) {
            if let Some(ref mgr) = self.local_media {
                for f in mgr.snapshots() {
                    if f.mode == "music" {
                        continue;
                    }
                    tiles.push(MediaTileEntry {
                        tile_id: format!("self:{}", f.channel),
                        texture_key: format!("self:{}", f.channel),
                        title: f.name.clone(),
                        badge: format!("Arquivo local ({})", if f.playing { "Tocando" } else { "Pausado" }),
                        is_self: true,
                        is_stopped_by_us: false,
                        is_resuming: false,
                        is_ad_paused: false,
                        placeholder_note: None,
                        channel: Some(f.channel.clone()),
                        peer_id: None,
                        volume_key: None,
                        resolution_label: None,
                        tool_id: None,
                        tool_kind: None,
                    });
                }
            }
        }

        let active_policy_keys = self.policy_map.keys();

        // 3. Todas as midias remotas possiveis de outros participantes (telas, cameras, arquivos locais)
        for peer in &self.peers {
            if peer.is_obs() || peer.is_silent_moderator() {
                continue;
            }
            let user_vol_id = peer.volume_key().to_string();

            // Tela principal ou generica
            let announces_screen =
                peer.screen == Some(true) || (peer.screen.is_none() && peer.sharing && peer.camera != Some(true) && peer.files.is_empty());
            let has_screen_frames = self
                .remote_resolutions
                .contains_key(&("screen".to_string(), peer.id.clone()));
            if announces_screen || has_screen_frames || self.stopped_remote_tiles.contains(&("screen".to_string(), peer.id.clone())) {
                let res = self.remote_resolutions.get(&("screen".to_string(), peer.id.clone()));
                tiles.push(MediaTileEntry {
                    tile_id: format!("screen:{}", peer.id),
                    texture_key: format!("remote:screen:{}", peer.id),
                    title: peer.display_label(),
                    badge: "Tela ao vivo".to_string(),
                    is_self: false,
                    is_stopped_by_us: self.stopped_remote_tiles.contains(&("screen".to_string(), peer.id.clone())),
                    is_resuming: self.resuming_remote_tiles.contains(&("screen".to_string(), peer.id.clone())),
                    is_ad_paused: peer.ad_paused,
                    placeholder_note: if res.is_none() {
                        Some("Aguardando stream de video WebRTC do transmissor...".to_string())
                    } else {
                        None
                    },
                    channel: Some("screen".to_string()),
                    peer_id: Some(peer.id.clone()),
                    volume_key: Some(format!("screen:{}", user_vol_id)),
                    resolution_label: res.map(|(w, h)| format!("{}x{}", w, h)),
                    tool_id: None,
                    tool_kind: None,
                });
            }

            // Telas extras (screen2..screen10) anunciadas em `screens` ou recebendo frames / tracks ativos
            let announced_screens = peer.screens.unwrap_or(0);
            for (idx, &slot) in SCREEN_CHANNELS.iter().enumerate().skip(1) {
                let key = (slot.to_string(), peer.id.clone());
                let res = self.remote_resolutions.get(&key);
                let has_track_policy = active_policy_keys
                    .iter()
                    .any(|(c, p)| c == slot && p == &peer.id);
                if idx < announced_screens
                    || res.is_some()
                    || self.stopped_remote_tiles.contains(&key)
                    || has_track_policy
                {
                    tiles.push(MediaTileEntry {
                        tile_id: format!("{}:{}", slot, peer.id),
                        texture_key: format!("remote:{}:{}", slot, peer.id),
                        title: format!("{} ({})", peer.display_label(), idx + 1),
                        badge: "Tela extra".to_string(),
                        is_self: false,
                        is_stopped_by_us: self.stopped_remote_tiles.contains(&key),
                        is_resuming: self.resuming_remote_tiles.contains(&key),
                        is_ad_paused: peer.ad_paused,
                        placeholder_note: if res.is_none() {
                            Some("Aguardando stream de video WebRTC do transmissor...".to_string())
                        } else {
                            None
                        },
                        channel: Some(slot.to_string()),
                        peer_id: Some(peer.id.clone()),
                        volume_key: Some(format!("{}:{}", slot, user_vol_id)),
                        resolution_label: res.map(|(w, h)| format!("{}x{}", w, h)),
                        tool_id: None,
                        tool_kind: None,
                    });
                }
            }

            // Camera principal + extras
            let announces_cam = peer.camera == Some(true);
            let cam_key = ("camera".to_string(), peer.id.clone());
            if announces_cam || self.remote_resolutions.contains_key(&cam_key) || self.stopped_remote_tiles.contains(&cam_key) {
                let res = self.remote_resolutions.get(&cam_key);
                tiles.push(MediaTileEntry {
                    tile_id: format!("camera:{}", peer.id),
                    texture_key: format!("remote:camera:{}", peer.id),
                    title: peer.display_label(),
                    badge: "Camera ao vivo".to_string(),
                    is_self: false,
                    is_stopped_by_us: self.stopped_remote_tiles.contains(&cam_key),
                    is_resuming: self.resuming_remote_tiles.contains(&cam_key),
                    is_ad_paused: peer.ad_paused,
                    placeholder_note: if res.is_none() {
                        Some("Aguardando video da camera...".to_string())
                    } else {
                        None
                    },
                    channel: Some("camera".to_string()),
                    peer_id: Some(peer.id.clone()),
                    volume_key: Some(format!("camera:{}", user_vol_id)),
                    resolution_label: res.map(|(w, h)| format!("{}x{}", w, h)),
                    tool_id: None,
                    tool_kind: None,
                });
            }

            // Arquivos locais transmitidos pelo participante (file1..file3)
            for f in &peer.files {
                if f.mode == "music" {
                    continue;
                }
                let fkey = (f.channel.clone(), peer.id.clone());
                let res = self.remote_resolutions.get(&fkey);
                tiles.push(MediaTileEntry {
                    tile_id: format!("file:{}:{}", f.channel, peer.id),
                    texture_key: format!("remote:{}:{}", f.channel, peer.id),
                    title: f.name.clone(),
                    badge: format!("{} enviou arquivo", peer.name),
                    is_self: false,
                    is_stopped_by_us: self.stopped_remote_tiles.contains(&fkey),
                    is_resuming: self.resuming_remote_tiles.contains(&fkey),
                    is_ad_paused: false,
                    placeholder_note: Some(format!(
                        "{} • {:.0}s / {:.0}s",
                        if f.playing { "Reproduzindo" } else { "Pausado" },
                        f.position_seconds,
                        f.duration
                    )),
                    channel: Some(f.channel.clone()),
                    peer_id: Some(peer.id.clone()),
                    volume_key: Some(format!("file:{}:{}", f.channel, user_vol_id)),
                    resolution_label: res.map(|(w, h)| format!("{}x{}", w, h)),
                    tool_id: None,
                    tool_kind: None,
                });
            }
        }

        // 4. Fontes de video sincronizadas da sala (YouTube / Twitch / Kick) - tile com controles e opt-in
        for vs in &self.video_sources {
            let status_txt = if vs.playing { "Reproduzindo" } else { "Pausado" };
            #[cfg(feature = "mod_midia_sala")]
            let live_pos = crate::net::room_media::extrapolate_position_seconds(
                vs.position_seconds,
                vs.playing,
                vs.playback_rate,
                vs.updated_at,
                self.server_clock_offset_ms,
            );
            #[cfg(not(feature = "mod_midia_sala"))]
            let live_pos = vs.position_seconds;
            let mins = (live_pos.max(0.0).floor() as u64) / 60;
            let secs = (live_pos.max(0.0).floor() as u64) % 60;
            tiles.push(MediaTileEntry {
                tile_id: format!("video-source:{}", vs.id),
                texture_key: format!("vs:{}", vs.id),
                title: format!("{} • {}", vs.kind.to_uppercase(), vs.video_id),
                badge: format!("{} adicionou", vs.added_by_name),
                is_self: false,
                is_stopped_by_us: false,
                is_resuming: false,
                is_ad_paused: false,
                placeholder_note: Some(format!(
                    "{} • {} ({}:{:02}) — Clique em \"Assistir\" para abrir aqui no Go Live Lite",
                    vs.kind.to_uppercase(),
                    status_txt,
                    mins,
                    secs
                )),
                channel: None,
                peer_id: None,
                volume_key: None,
                resolution_label: None,
                tool_id: None,
                tool_kind: None,
            });
        }

        // 5. Ferramentas da sala como midia (Calculadora, Roleta, Lousa, Bloco de Notas, Codigo, Documento, Planilha)
        #[cfg(feature = "mod_ferramentas")]
        if self.has_modification(MOD_FERRAMENTAS) {
            if let Some(ref tools) = self.room_tools {
                for tool in &tools.tools {
                    if crate::net::room_tools::is_media_tool_kind(&tool.kind)
                        && !tools.hidden_for_me.contains(&tool.id)
                    {
                        tiles.push(MediaTileEntry {
                            tile_id: format!("tool:{}", tool.id),
                            texture_key: format!("tool:{}", tool.id),
                            title: tool.title.clone(),
                            badge: crate::ui::room_tools_modal::kind_badge_upper(&tool.kind)
                                .to_string(),
                            is_self: false,
                            is_stopped_by_us: false,
                            is_resuming: false,
                            is_ad_paused: false,
                            placeholder_note: None,
                            channel: None,
                            peer_id: None,
                            volume_key: None,
                            resolution_label: None,
                            tool_id: Some(tool.id.clone()),
                            tool_kind: Some(tool.kind.clone()),
                        });
                    }
                }
            }
        }

        tiles
    }

    fn current_effective_resolution(&self) -> (u32, u32) {
        if !self.can_use_resolution(self.config.share_resolution) {
            ShareResolution::P1080.dimensions()
        } else {
            self.config.share_resolution.dimensions()
        }
    }

    pub fn current_effective_fps(&self) -> u32 {
        if !self.can_use_fps(self.config.share_fps) {
            60
        } else {
            self.config.share_fps.as_u32()
        }
    }

    fn current_effective_bitrate_kbps(&self) -> u32 {
        if !self.can_use_bitrate(self.config.share_bitrate) {
            ShareBitrate::Ultra.kbps()
        } else {
            self.config.share_bitrate.kbps()
        }
    }

    fn sync_peer_transmission_mixer(&self, peer: &PeerInfo) {
        let vkey = peer.volume_key();
        for ch in ["screen", "camera"] {
            let cfg_key = format!("{}:{}", ch, vkey);
            let mixer_key = format!("{}:{}", ch, peer.id);
            self.mixer.ensure_source_defaults(
                &mixer_key,
                self.config.get_transmission_volume(&cfg_key),
                self.config.is_transmission_muted(&cfg_key),
            );
        }
        for &slot in SCREEN_CHANNELS.iter().skip(1) {
            let cfg_key = format!("{}:{}", slot, vkey);
            let mixer_key = format!("{}:{}", slot, peer.id);
            self.mixer.ensure_source_defaults(
                &mixer_key,
                self.config.get_transmission_volume(&cfg_key),
                self.config.is_transmission_muted(&cfg_key),
            );
        }
        for f in &peer.files {
            let cfg_key = format!("file:{}:{}", f.channel, vkey);
            let mixer_key = format!("{}:{}", f.channel, peer.id);
            self.mixer.ensure_source_defaults(
                &mixer_key,
                self.config.get_transmission_volume(&cfg_key),
                self.config.is_transmission_muted(&cfg_key),
            );
        }
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        // -2. Eventos da bandeja do sistema (tray)
        while let Ok(tev) = self.tray_rx.try_recv() {
            match tev {
                TrayEvent::ShowWindow => {
                    self.window_hidden = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayEvent::ToggleAutostart => {
                    let next = !self.config.start_with_windows;
                    self.set_start_with_windows(next);
                }
                TrayEvent::ToggleCloseToTray => {
                    let next = !self.config.minimize_to_tray_on_close;
                    self.set_minimize_to_tray_on_close(next);
                }
                TrayEvent::QuitApp => {
                    self.request_real_quit(ctx);
                }
            }
        }

        // -1. Eventos do atualizador remoto
        while let Ok(uev) = self.update_rx.try_recv() {
            match uev {
                UpdateEvent::CheckFinished { available, manual } => {
                    if let Some(upd) = available {
                        let forced = upd.is_mandatory;
                        self.available_update = Some(upd);
                        self.update_state = UpdateDownloadState::Idle;
                        if forced && self.current_room.is_some() {
                            self.leave_room();
                        }
                    } else {
                        self.available_update = None;
                        if manual {
                            self.update_state = UpdateDownloadState::UpToDate;
                        }
                    }
                }
                UpdateEvent::CheckFailed { error, manual } => {
                    if manual {
                        self.update_state = UpdateDownloadState::Error(error);
                    }
                }
                UpdateEvent::DownloadProgress { downloaded, total } => {
                    self.update_state = UpdateDownloadState::Downloading { downloaded, total };
                }
                UpdateEvent::DownloadReadyToApply => {
                    self.update_state = UpdateDownloadState::ReadyToRestart;
                    self.force_quit_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                UpdateEvent::DownloadFailed(err) => {
                    self.update_state = UpdateDownloadState::Error(err);
                }
            }
        }

        // -0.5 Eventos do gerenciador in-app de modificacoes
        while let Ok(mev) = self.mod_mgr_rx.try_recv() {
            match mev {
                ModMgrEvent::CatalogLoaded(list) => {
                    self.mod_manager_loading = false;
                    self.mod_catalog = list;
                }
                ModMgrEvent::BinarySwitchReady(Ok(upd)) => {
                    self.mod_manager_loading = false;
                    self.mod_manager_status = Some(format!(
                        "Baixando executavel v{}...",
                        upd.version
                    ));
                    self.start_update_install(&upd);
                }
                ModMgrEvent::BinarySwitchReady(Err(e)) => {
                    self.mod_manager_loading = false;
                    self.mod_manager_status = Some(e);
                }
                ModMgrEvent::ModsAutoUpdated(names) => {
                    if !names.is_empty() {
                        self.mod_manager_status = Some(format!(
                            "Modificacoes atualizadas automaticamente: {}",
                            names.join(", ")
                        ));
                        if self.show_app_system_modal {
                            self.refresh_modifications_catalog();
                        }
                    }
                }
            }
        }

        // 0. Feeds de Top Warns, Contador Online e Anuncios de Parceiros
        while let Ok(ev) = self.meta_rx.try_recv() {
            match ev {
                MetaFeedEvent::SiteStatus(st) => {
                    // Como no site: "nao consegui perguntar" nao apaga o aviso; so uma resposta
                    // real troca o status (senao o aviso some justo quando a rede cai).
                    if st.is_some() {
                        self.site_status = st;
                    }
                }
                MetaFeedEvent::PeopleOnline(count) => {
                    if count.is_some() {
                        self.people_online = count;
                    }
                }
                MetaFeedEvent::Partner(maybe_partner) => {
                    if let Ok(mut guard) = self.partner_current_id.lock() {
                        *guard = maybe_partner.as_ref().map(|p| p.id.clone());
                    }
                    self.partner_data = maybe_partner;
                    self.ensure_partner_images_loaded();
                }
                MetaFeedEvent::PartnerImageReady {
                    url,
                    kind,
                    width,
                    height,
                    rgba,
                } => {
                    self.partner_image_in_flight.remove(&url);
                    let partner = self.effective_partner();
                    let still_matches = match kind {
                        PartnerImageKind::Banner => {
                            partner.image_url.as_deref().map(str::trim) == Some(url.as_str())
                        }
                        PartnerImageKind::Icon => {
                            partner.icon_url.as_deref().map(str::trim) == Some(url.as_str())
                        }
                    };
                    if still_matches {
                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            [width as usize, height as usize],
                            &rgba,
                        );
                        let tex_name = match kind {
                            PartnerImageKind::Banner => "golive_partner_banner",
                            PartnerImageKind::Icon => "golive_partner_icon",
                        };
                        let handle = ctx.load_texture(tex_name, image, egui::TextureOptions::LINEAR);
                        match kind {
                            PartnerImageKind::Banner => {
                                self.partner_banner_tex = Some(handle);
                                self.partner_banner_url_loaded = Some(url);
                            }
                            PartnerImageKind::Icon => {
                                self.partner_icon_tex = Some(handle);
                                self.partner_icon_url_loaded = Some(url);
                            }
                        }
                    }
                }
                MetaFeedEvent::PartnerImageFailed { url } => {
                    self.partner_image_in_flight.remove(&url);
                }
                MetaFeedEvent::GuestPoints(pts) => {
                    self.guest_points = pts;
                }
                MetaFeedEvent::AccountPointsOk(acc) => {
                    self.logged_account = Some(acc);
                    self.enforce_plan_limits();
                }
                MetaFeedEvent::AvatarReady {
                    url,
                    width,
                    height,
                    rgba,
                } => {
                    self.avatar_in_flight.remove(&url);
                    // 64 avatares de 96x96 = ~2,4 MB. Cheio: sai o usado ha mais tempo (antes,
                    // passando de 32 a imagem era descartada e baixada de novo sem parar).
                    while self.avatar_textures.len() >= 64 {
                        let Some(old) = self.avatar_lru.pop_front() else { break };
                        self.avatar_textures.remove(&old);
                    }
                    let image = egui::ColorImage::from_rgba_unmultiplied(
                        [width as usize, height as usize],
                        &rgba,
                    );
                    let handle = ctx.load_texture(format!("golive_av:{url}"), image, egui::TextureOptions::LINEAR);
                    self.avatar_failed.remove(&url);
                    self.avatar_lru.retain(|k| k != &url);
                    self.avatar_lru.push_back(url.clone());
                    self.avatar_textures.insert(url, handle);
                }
                MetaFeedEvent::ImageReady { url, width, height, rgba } => {
                    self.image_in_flight.remove(&url);
                    while self.image_textures.len() >= 96 {
                        let Some(old) = self.image_lru.pop_front() else { break };
                        self.image_textures.remove(&old);
                    }
                    let image = egui::ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
                    let handle = ctx.load_texture(format!("golive_img:{url}"), image, egui::TextureOptions::LINEAR);
                    self.image_failed.remove(&url);
                    self.image_lru.retain(|k| k != &url);
                    self.image_lru.push_back(url.clone());
                    self.image_textures.insert(url, handle);
                }
                MetaFeedEvent::ImageFailed { url } => {
                    self.image_in_flight.remove(&url);
                    if self.image_failed.len() > 256 {
                        self.image_failed.clear();
                    }
                    self.image_failed.insert(url, std::time::Instant::now());
                }
                MetaFeedEvent::AvatarFailed { url } => {
                    self.avatar_in_flight.remove(&url);
                    if self.avatar_failed.len() > 256 {
                        self.avatar_failed.clear();
                    }
                    self.avatar_failed.insert(url, std::time::Instant::now());
                }
                #[cfg(feature = "mod_perfil")]
                MetaFeedEvent::UserProfileLoaded(uid, res) => {
                    if let Some(ref mut prof_st) = self.profile_mod {
                        if prof_st.profile_loading_id.as_deref() == Some(uid.as_str()) {
                            prof_st.profile_loading_id = None;
                        }
                        match res {
                            Ok(prof) => {
                                if prof_st.profile_cache.len() >= 16
                                    && !prof_st.profile_cache.contains_key(&uid)
                                {
                                    if let Some(first) = prof_st.profile_cache.keys().next().cloned() {
                                        prof_st.profile_cache.remove(&first);
                                    }
                                }
                                prof_st.profile_cache.insert(uid, prof);
                                prof_st.profile_error = None;
                            }
                            Err(err) => {
                                prof_st.profile_error = Some(err);
                            }
                        }
                    }
                }
                #[cfg(feature = "mod_perfil")]
                MetaFeedEvent::ProfileBannerReady {
                    url,
                    width,
                    height,
                    rgba,
                } => {
                    if let Some(ref mut prof_st) = self.profile_mod {
                        prof_st.profile_banner_in_flight.remove(&url);
                        if prof_st.profile_banner_textures.len() < 12 {
                            let image = egui::ColorImage::from_rgba_unmultiplied(
                                [width as usize, height as usize],
                                &rgba,
                            );
                            let handle = ctx.load_texture(
                                format!("golive_pban_{}", prof_st.profile_banner_textures.len()),
                                image,
                                egui::TextureOptions::LINEAR,
                            );
                            prof_st.profile_banner_textures.insert(url, handle);
                        }
                    }
                }
                #[cfg(feature = "mod_perfil")]
                MetaFeedEvent::ProfileBannerFailed { url } => {
                    // Fica marcado ate o perfil fechar: tirar daqui fazia baixar de novo a cada
                    // quadro uma imagem que ja falhou.
                    let _ = url;
                }
                MetaFeedEvent::ShareThumbReady {
                    gen,
                    key,
                    width,
                    height,
                    rgba,
                } => {
                    if self.show_share_settings_modal
                        && self.share_thumb_gen.load(Ordering::Acquire) == gen
                        && width > 0
                        && height > 0
                        && rgba.len() >= width * height * 4
                    {
                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            [width, height],
                            &rgba[..width * height * 4],
                        );
                        let handle = ctx.load_texture(
                            format!("golive_thumb_{}_{}", gen, key),
                            image,
                            egui::TextureOptions::LINEAR,
                        );
                        self.share_thumb_textures.insert(key, handle);
                    }
                }
            }
        }

        // Reporta views unicas de anuncio do topo e do parceiro na sidebar via WS
        if self.signaling_status == SignalingStatus::Open {
            if let Some(ann) = self.active_announcement() {
                if self.last_announcement_view_id.as_deref() != Some(ann.id.as_str()) {
                    self.last_announcement_view_id = Some(ann.id.clone());
                    let _ = self
                        .sig_tx
                        .send(SignalingCommand::ReportAnnouncementView { id: ann.id });
                }
            }
            let eff_partner = self.effective_partner();
            if !eff_partner.is_house_ad() {
                if self.last_partner_session_view_id.as_deref() != Some(eff_partner.id.as_str()) {
                    self.last_partner_session_view_id = Some(eff_partner.id.clone());
                    let _ = self.sig_tx.send(SignalingCommand::ReportPartnerSessionView {
                        id: eff_partner.id.clone(),
                    });
                }
                if self.last_partner_view_id.as_deref() != Some(eff_partner.id.as_str())
                    && self.current_room.is_some()
                {
                    self.last_partner_view_id = Some(eff_partner.id.clone());
                    let _ = self.sig_tx.send(SignalingCommand::ReportPartnerView {
                        id: eff_partner.id.clone(),
                    });
                }
            }
        }

        // 1. Auth HTTP results
        while let Ok(res) = self.auth_rx.try_recv() {
            match res {
                AuthTaskResult::LoginOk(tok, acc) => {
                    self.login_in_flight = false;
                    self.login_error = None;
                    self.login_password.clear();
                    // Login social concluido: some o estado (botoes, passo "Quase la").
                    if self.oauth.take().is_some() {
                        self.show_login_box = false;
                        self.signup = None;
                    }
                    // Conta criada (ou login): o formulario e o modal fecham.
                    if self.signup.take().is_some() {
                        self.show_login_box = false;
                    }
                    self.config.account_token = Some(tok.clone());
                    self.config.save();
                    if let Ok(mut guard) = self.shared_account_token.lock() {
                        *guard = Some(tok.clone());
                    }
                    self.logged_account = Some(acc);
                    self.enforce_plan_limits();
                    #[cfg(feature = "mod_amigos")]
                    self.start_amigos();
                    #[cfg(feature = "mod_mensagens")]
                    if self.has_modification(MOD_MENSAGENS) {
                        self.dm_mod
                            .get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()))
                            .sync_on_login(tok.clone(), ctx);
                    }
                    let ws = signaling_ws_url();
                    let wtx = self.webrtc_tx.clone();
                    let ice_cache = Arc::clone(&self.ice_servers_cache);
                    std::thread::spawn(move || {
                        let ice = fetch_ice_servers(&ws, Some(&tok));
                        if let Ok(mut g) = ice_cache.lock() {
                            *g = ice.clone();
                        }
                        let _ = wtx.send(WebRtcCommand::SetIceServers(ice));
                    });
                }
                AuthTaskResult::LoginErr(e) => {
                    self.login_in_flight = false;
                    // Token do login social que nao virou conta: o erro vai para os botoes.
                    if let Some(o) = self.oauth.as_mut().filter(|o| o.finishing) {
                        o.finishing = false;
                        o.error = Some(e);
                    } else {
                        self.login_error = Some(e);
                    }
                }
                AuthTaskResult::OAuthProviders(list, apple_on) => {
                    if let Some(o) = self.oauth.as_mut() {
                        o.providers = Some(list);
                        o.apple_on = apple_on;
                    }
                }
                AuthTaskResult::OAuthStepErr(e) => {
                    if let Some(t) = self.oauth.as_mut().and_then(|o| o.ticket.as_mut()) {
                        t.in_flight = false;
                        t.error = Some(e);
                    }
                }
                AuthTaskResult::RegisterErr(e) => {
                    if let Some(f) = self.signup.as_mut() {
                        f.in_flight = false;
                        f.form_error = Some(e);
                    }
                }
                AuthTaskResult::UsernameCheck { username, answer } => {
                    if let Some(f) = self.signup.as_mut() {
                        if f.check_in_flight.as_deref() == Some(username.as_str()) {
                            f.check_in_flight = None;
                        }
                        match answer {
                            Some((valid, free)) => f.check = Some((username, valid, free)),
                            None => f.check_failed = Some(username),
                        }
                    }
                }
                AuthTaskResult::MeOk(acc) => {
                    self.logged_account = Some(acc);
                    self.enforce_plan_limits();
                    #[cfg(feature = "mod_amigos")]
                    self.start_amigos();
                    #[cfg(feature = "mod_mensagens")]
                    if self.has_modification(MOD_MENSAGENS) {
                        if let Some(tok) = self.config.account_token.clone() {
                            self.dm_mod
                                .get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()))
                                .sync_on_login(tok, ctx);
                        }
                    }
                }
                AuthTaskResult::MeErr => {
                    self.config.account_token = None;
                    self.config.save();
                }
            }
        }

        // 2. Recolhe transmissoes cuja janela foi fechada externamente e atualiza preview local
        let finished_slots: Vec<String> = self
            .active_screen_slots
            .iter()
            .filter(|w| w.join_handle.as_ref().is_some_and(|h| h.is_finished()))
            .map(|w| w.slot.clone())
            .collect();
        for slot in finished_slots {
            self.stop_screen_slot(&slot);
        }

        let latest_local: Vec<CapturedScreenTick> = self
            .local_preview_mailbox
            .lock()
            .map(|mut guard| {
                if guard.is_empty() {
                    Vec::new()
                } else {
                    std::mem::take(&mut *guard).into_values().collect()
                }
            })
            .unwrap_or_default();
        let mut any_video_updated = false;
        for tick in latest_local {
            #[cfg(feature = "mod_midia_sala")]
            let local_file_active = self
                .local_media
                .as_ref()
                .is_some_and(|m| m.find_slot(&tick.slot).is_some());
            #[cfg(not(feature = "mod_midia_sala"))]
            let local_file_active = false;
            let still_active = (tick.slot == "camera" && self.camera_active)
                || local_file_active
                || self
                    .active_screen_slots
                    .iter()
                    .any(|w| w.slot == tick.slot);
            if still_active {
                #[cfg(feature = "mod_chat_avancado")]
                if tick.slot == "camera" {
                    if let Some(ref mut ca) = self.chat_adv {
                        if ca.photo_modal_open {
                            if let Ok(mut g) = ca.photo_latest_rgba.lock() {
                                *g = Some((
                                    tick.width as u32,
                                    tick.height as u32,
                                    tick.rgba.clone(),
                                ));
                            }
                        }
                        if self.pending_chat_photo {
                            self.pending_chat_photo = false;
                            ca.attach_captured_photo_rgba(
                                tick.width as u32,
                                tick.height as u32,
                                &tick.rgba,
                                ctx,
                            );
                        }
                    } else {
                        self.pending_chat_photo = false;
                    }
                }
                let key = format!("self:{}", tick.slot);
                #[cfg(feature = "mod_gravacao")]
                if let Some(ref rec) = self.recording_mod {
                    if rec.wants_video_for(&key) {
                        rec.push_video_frame_rgba(
                            &key,
                            tick.width as u32,
                            tick.height as u32,
                            &tick.rgba,
                        );
                    }
                }
                self.texture_pool
                    .update_texture(ctx, &key, tick.width, tick.height, &tick.rgba);
                any_video_updated = true;
            }
        }

        // 3. WebRTC state events & ultimo frame remoto por tile (mailbox O(1))
        while let Ok(ev) = self.webrtc_rx.try_recv() {
            match ev {
                WebRtcEvent::PeerStoppedSharing { channel, peer_id } => {
                    self.remote_video_mailbox.remove(&channel, &peer_id);
                    self.remote_video_mailbox.shrink_idle();
                    self.texture_pool
                        .remove(&format!("remote:{}:{}", channel, peer_id));
                    self.policy_map.remove(&channel, &peer_id);
                    self.remote_resolutions
                        .remove(&(channel.clone(), peer_id.clone()));
                    self.stopped_remote_tiles
                        .remove(&(channel.clone(), peer_id.clone()));
                    self.resuming_remote_tiles.remove(&(channel, peer_id));
                    if self.remote_resolutions.is_empty() && self.active_screen_slots.is_empty() && !self.camera_active {
                        crate::win_tray::schedule_delayed_memory_trim(Some(ctx.clone()));
                    }
                }
                WebRtcEvent::PeerResuming { channel, peer_id } => {
                    self.resuming_remote_tiles.insert((channel, peer_id));
                }
                WebRtcEvent::StatsUpdated(snap) => {
                    let expected = match &snap {
                        TileStatsSnapshot::Remote(r) => {
                            if r.channel.starts_with("file") {
                                format!("file:{}:{}", r.channel, r.peer_id)
                            } else {
                                format!("{}:{}", r.channel, r.peer_id)
                            }
                        }
                        TileStatsSnapshot::Own(o) => format!("self:{}", o.channel),
                    };
                    if self.open_stats_tile_id.as_deref() == Some(expected.as_str()) {
                        self.active_stats_snapshot = Some(snap);
                    }
                }
            }
        }
        for frame in self.remote_video_mailbox.drain_latest() {
            let key = format!("remote:{}:{}", frame.channel, frame.peer_id);
            let tile_id = if frame.channel.starts_with("file") {
                format!("file:{}:{}", frame.channel, frame.peer_id)
            } else {
                format!("{}:{}", frame.channel, frame.peer_id)
            };
            #[cfg(feature = "mod_gravacao")]
            if let Some(ref rec) = self.recording_mod {
                if rec.wants_video_for(&tile_id) {
                    rec.push_video_frame_color32(
                        &tile_id,
                        frame.width as u32,
                        frame.height as u32,
                        &frame.pixels,
                    );
                }
            }
            let active_view = self.is_tile_high_priority(&tile_id);
            if self.is_tile_preview_enabled(&tile_id, active_view) {
                self.texture_pool.update_color_image(
                    ctx,
                    &key,
                    frame.width,
                    frame.height,
                    frame.pixels,
                );
                any_video_updated = true;
            } else {
                self.remote_video_mailbox.recycle_buf(frame.pixels);
            }
            self.remote_resolutions.insert(
                (frame.channel.clone(), frame.peer_id.clone()),
                (frame.orig_width, frame.orig_height),
            );
            self.resuming_remote_tiles
                .remove(&(frame.channel.clone(), frame.peer_id.clone()));
            self.recv_wait_timers
                .remove(&(frame.channel, frame.peer_id));
        }
        if any_video_updated && self.pip_tile_id.is_some() {
            ctx.request_repaint_of(egui::ViewportId::from_hash_of(PIP_VIEWPORT_ID_STR));
        }

        // 4. Signaling events
        while let Ok(ev) = self.sig_rx.try_recv() {
            match ev {
                SignalingEvent::StatusChanged(s) => {
                    self.signaling_status = s;
                }
                SignalingEvent::Registered {
                    self_id,
                    guest_token,
                    ..
                } => {
                    let _ = self
                        .webrtc_tx
                        .send(WebRtcCommand::SetSelfId(self_id.clone()));
                    self.self_id = Some(self_id);
                    if let Some(gt) = guest_token {
                        if let Ok(mut guard) = self.shared_guest_token.lock() {
                            *guard = Some(gt.clone());
                        }
                        self.config.guest_token = Some(gt);
                        self.config.save();
                    }
                }
                SignalingEvent::RegisterError { message, .. } => {
                    self.home_error = Some(message);
                    self.current_room = None;
                }
                SignalingEvent::Banned { reason } => {
                    self.home_error = Some(reason.unwrap_or_else(|| "Voce foi banido.".to_string()));
                    self.leave_room();
                }
                SignalingEvent::RoomState {
                    room,
                    self_id,
                    self_user_id,
                    self_device,
                    peers,
                    messages,
                    video_sources,
                    music,
                    owner_id,
                    admins,
                    silenced,
                    description,
                    category,
                    member_limit,
                    capture_protected,
                    capture_watermark,
                    permissions,
                    room_theme,
                    room_location,
                    ..
                } => {
                    let _ = self
                        .webrtc_tx
                        .send(WebRtcCommand::SetSelfId(self_id.clone()));
                    self.current_room = Some(room);
                    self.self_id = Some(self_id);
                    self.self_user_id = self_user_id;
                    self.self_device_no = self_device;
                    self.room_owner_id = owner_id;
                    self.room_admins = admins;
                    #[cfg(feature = "mod_permissoes_chamada")]
                    if let Some(ref mut m) = self.manage_room_mod {
                        m.room_bans.clear();
                    }
                    self.room_silenced = silenced;
                    self.room_description = description.clone();
                    self.room_description_draft = description;
                    self.room_category = category;
                    self.room_member_limit = member_limit;
                    self.room_capture_protected = capture_protected;
                    self.room_capture_watermark = capture_watermark;
                    self.room_permissions = permissions;
                    self.room_theme_id = room_theme;
                    self.room_location = room_location;
                    if capture_protected {
                        self.pip_tile_id = None;
                        crate::win_tray::set_window_capture_protection(true);
                        #[cfg(feature = "mod_gravacao")]
                        if let Some(ref mut rec) = self.recording_mod {
                            if let Some(msg) = rec.stop() {
                                self.send_ws_json(msg);
                            }
                        }
                    }
                    self.peers = peers;
                    self.chat_messages = messages;
                    self.video_sources = video_sources;
                    self.room_music = music;
                    self.device_conflict = None;
                    self.room_banner_error = None;

                    // Aplica volumes/mutes salvos para cada participante no mixer
                    for p in &self.peers {
                        let vk = p.volume_key().to_string();
                        self.mixer
                            .set_source_volume(&p.id, self.config.get_peer_volume(&vk));
                        self.mixer
                            .set_source_muted(&p.id, self.config.is_peer_muted(&vk));
                        self.sync_peer_transmission_mixer(p);
                    }

                    // Sincroniza peers WebRTC e re-anuncia audio/mutes locais
                    let peer_ids: Vec<String> = self.peers.iter().map(|p| p.id.clone()).collect();
                    let _ = self
                        .webrtc_tx
                        .send(WebRtcCommand::SyncPeers { peers: peer_ids });
                    let _ = self.sig_tx.send(SignalingCommand::SetMicsMuted(
                        self.mixer.deafened.load(Ordering::Relaxed),
                    ));
                    let _ = self.sig_tx.send(SignalingCommand::SetMic(
                        self.mic.state.enabled.load(Ordering::Relaxed),
                    ));
                    self.announce_sharing();
                    #[cfg(feature = "mod_controle_remoto")]
                    if self.has_modification(MOD_CONTROLE_REMOTO) {
                        let accept = self
                            .remote_ctrl_mod
                            .as_ref()
                            .map_or(true, |rc| rc.accepting_requests);
                        self.send_ws_json(crate::net::remote_ctrl::ws_remote_open(accept));
                    }
                }
                SignalingEvent::JoinError { message, .. } => {
                    self.home_error = Some(message);
                    self.current_room = None;
                }
                SignalingEvent::DeviceConflict {
                    devices,
                    max_devices,
                } => {
                    self.device_conflict = Some((devices, max_devices));
                }
                SignalingEvent::CaptchaRequired { message } => {
                    self.home_error = Some(message);
                    self.current_room = None;
                }
                SignalingEvent::PeerJoined(peer) => {
                    let vk = peer.volume_key().to_string();
                    self.mixer
                        .set_source_volume(&peer.id, self.config.get_peer_volume(&vk));
                    self.mixer
                        .set_source_muted(&peer.id, self.config.is_peer_muted(&vk));
                    self.sync_peer_transmission_mixer(&peer);

                    if let Some(existing) = self.peers.iter_mut().find(|p| p.id == peer.id) {
                        *existing = peer;
                    } else {
                        self.peers.push(peer);
                        self.play_sound_cue("join");
                    }
                    let peer_ids: Vec<String> = self.peers.iter().map(|p| p.id.clone()).collect();
                    let _ = self
                        .webrtc_tx
                        .send(WebRtcCommand::SyncPeers { peers: peer_ids });
                }
                SignalingEvent::PeerLeft(id) => {
                    self.peers.retain(|p| p.id != id);
                    self.play_sound_cue("leave");
                    self.typing_peer_ids.remove(&id);
                    self.mixer.remove_source(&id);
                    self.texture_pool.remove_peer_textures(&id);
                    self.policy_map.remove_peer(&id);
                    self.remote_resolutions.retain(|(_, p), _| p != &id);
                    self.stopped_remote_tiles.retain(|(_, p)| p != &id);
                    self.resuming_remote_tiles.retain(|(_, p)| p != &id);
                    self.recv_wait_timers.retain(|(_, p), _| p != &id);
                    let suffix = format!(":{}", id);
                    self.enabled_grid_preview_tiles
                        .retain(|tid| !tid.ends_with(&suffix));
                    if self
                        .focused_tile_id
                        .as_deref()
                        .is_some_and(|tid| tid.ends_with(&suffix))
                    {
                        self.focused_tile_id = None;
                    }
                    if self
                        .hyperfocus_tile_id
                        .as_deref()
                        .is_some_and(|tid| tid.ends_with(&suffix))
                    {
                        self.hyperfocus_tile_id = None;
                    }
                    if self
                        .pip_tile_id
                        .as_deref()
                        .is_some_and(|tid| tid.ends_with(&suffix))
                    {
                        self.pip_tile_id = None;
                    }
                    if self
                        .open_stats_tile_id
                        .as_deref()
                        .is_some_and(|tid| tid.ends_with(&suffix))
                    {
                        self.close_stats_overlay();
                    }
                    let _ = self.webrtc_tx.send(WebRtcCommand::HandleSignal {
                        from: id,
                        data: crate::net::protocol::SignalData {
                            kind: Some("peer-left".to_string()),
                            ..Default::default()
                        },
                    });
                    crate::win_tray::trim_process_working_set();
                }
                SignalingEvent::PeerRenamed {
                    id,
                    name,
                    flags,
                    name_color,
                    avatar_url,
                } => {
                    if let Some(p) = self.peers.iter_mut().find(|p| p.id == id) {
                        p.name = name;
                        if let Some(f) = flags {
                            p.flags = Some(f);
                        }
                        if name_color.is_some() {
                            p.name_color = name_color;
                        }
                        if avatar_url.is_some() {
                            p.avatar_url = avatar_url;
                        }
                    }
                }
                SignalingEvent::PeerSharing {
                    id,
                    sharing,
                    screen,
                    screens,
                    camera,
                    files,
                    ad_paused,
                } => {
                    if let Some(p) = self.peers.iter_mut().find(|p| p.id == id) {
                        p.sharing = sharing;
                        p.screen = screen;
                        p.screens = screens;
                        p.camera = camera;
                        p.files = files;
                        p.ad_paused = ad_paused;
                    }
                    if let Some(p) = self.peers.iter().find(|p| p.id == id).cloned() {
                        let egui_ctx = self.egui_ctx.clone();
                        self.prune_stopped_peer_channels(&p, Some(&egui_ctx));
                        self.sync_peer_transmission_mixer(&p);
                    }
                    self.sync_video_render_policies();
                }
                SignalingEvent::PeerMic { id, mic } => {
                    if let Some(p) = self.peers.iter_mut().find(|p| p.id == id) {
                        p.mic = mic;
                    }
                }
                SignalingEvent::PeerMicsMuted { id, mics_muted } => {
                    if let Some(p) = self.peers.iter_mut().find(|p| p.id == id) {
                        p.mics_muted = mics_muted;
                    }
                }
                SignalingEvent::PeerTyping { id, typing } => {
                    if typing {
                        self.typing_peer_ids.insert(id);
                    } else {
                        self.typing_peer_ids.remove(&id);
                    }
                }
                SignalingEvent::ChatMessage(msg) => {
                    self.typing_peer_ids.remove(&msg.from);
                    self.chat_messages.push(msg);
                    if self.chat_messages.len() > 250 {
                        let excess = self.chat_messages.len() - 250;
                        self.chat_messages.drain(..excess);
                    }
                }
                SignalingEvent::ChatDeleted(id) => {
                    self.chat_messages.retain(|m| m.id != id);
                }
                SignalingEvent::ChatBlocked(msg) => {
                    self.chat_blocked_message = Some(msg);
                }
                SignalingEvent::VideoSourceAdded(src) => {
                    self.video_sources.push(src);
                }
                SignalingEvent::VideoSourceRemoved(id) => {
                    self.video_sources.retain(|v| v.id != id);
                }
                SignalingEvent::VideoSourceState {
                    id,
                    playing,
                    position_seconds,
                    playback_rate,
                    playlist_index,
                    updated_at,
                } => {
                    if let Some(vs) = self.video_sources.iter_mut().find(|v| v.id == id) {
                        vs.playing = playing;
                        vs.position_seconds = position_seconds;
                        vs.playback_rate = playback_rate;
                        if let Some(pi) = playlist_index {
                            vs.playlist_index = Some(pi);
                        }
                        vs.updated_at = updated_at;
                    }
                }
                SignalingEvent::VideoSourceControlMode { id, control_mode } => {
                    if let Some(vs) = self.video_sources.iter_mut().find(|v| v.id == id) {
                        vs.control_mode = control_mode;
                    }
                }
                SignalingEvent::MusicChanged(m) => {
                    self.room_music = m;
                }
                SignalingEvent::MusicState {
                    id,
                    playing,
                    position_seconds,
                    playback_rate,
                    updated_at,
                } => {
                    if let Some(ref mut m) = self.room_music {
                        if m.id == id {
                            m.playing = playing;
                            m.position_seconds = position_seconds;
                            m.playback_rate = playback_rate;
                            m.updated_at = updated_at;
                        }
                    }
                }
                SignalingEvent::RoomSettings {
                    owner_id,
                    admins,
                    silenced,
                    description,
                    category,
                    member_limit,
                    capture_protected,
                    capture_watermark,
                    permissions,
                    room_theme,
                    room_location,
                } => {
                    self.room_owner_id = owner_id;
                    self.room_admins = admins;
                    self.room_silenced = silenced;
                    if self.room_description != description {
                        self.room_description = description.clone();
                        self.room_description_draft = description;
                    }
                    self.room_category = category;
                    self.room_member_limit = member_limit;
                    self.room_capture_protected = capture_protected;
                    self.room_capture_watermark = capture_watermark;
                    self.room_permissions = permissions;
                    self.room_theme_id = room_theme;
                    self.room_location = room_location;
                    if capture_protected {
                        self.pip_tile_id = None;
                        crate::win_tray::set_window_capture_protection(true);
                        #[cfg(feature = "mod_gravacao")]
                        if let Some(ref mut rec) = self.recording_mod {
                            if let Some(msg) = rec.stop() {
                                self.send_ws_json(msg);
                            }
                        }
                    }
                }
                #[cfg(feature = "mod_permissoes_chamada")]
                SignalingEvent::RoomBans(bans) => {
                    if let Some(ref mut m) = self.manage_room_mod {
                        m.room_bans = bans;
                    }
                }
                #[cfg(feature = "mod_ferramentas")]
                SignalingEvent::RoomToolMessage(val) => {
                    if !self.has_modification(MOD_FERRAMENTAS) {
                        continue;
                    }
                    let removed_id = if val.get("type").and_then(|v| v.as_str()) == Some("tool-removed") {
                        val.get("id").and_then(|v| v.as_str()).map(str::to_string)
                    } else {
                        None
                    };
                    let self_id = self.self_id.clone();
                    let follow_ups = if let Some(ref mut tools) = self.room_tools {
                        tools.handle_server_message(&val, self_id.as_deref())
                    } else {
                        Vec::new()
                    };
                    for cmd in follow_ups {
                        self.send_tool_json(cmd);
                    }
                    if removed_id.is_some() {
                        let has_wb = self.room_tools.as_ref().is_some_and(|rt| {
                            rt.tools
                                .iter()
                                .any(|t| t.kind == "whiteboard" || t.kind == "annotate")
                        });
                        if !has_wb {
                            self.wb_image_textures.clear();
                            self.wb_image_textures.shrink_to_fit();
                        }
                        crate::win_tray::trim_process_working_set();
                    }
                }
                #[cfg(feature = "mod_mensagens")]
                SignalingEvent::DmOrCallEvent(val) => {
                    if self.has_modification(MOD_MENSAGENS) {
                        let tok = self.config.account_token.clone();
                        let join_info = self
                            .dm_mod
                            .get_or_insert_with(|| Box::new(crate::ui::dm_view::DmCallState::new()))
                            .handle_ws_event(val, tok, ctx);
                        if let Some((rn, pid, pname)) = join_info {
                            self.join_dm_call_in_groups(&rn, pid.as_deref(), pname.as_deref(), ctx);
                        }
                    }
                }
                #[cfg(feature = "mod_grupos")]
                SignalingEvent::GroupEvent(val) => {
                    if self.has_modification(MOD_GRUPOS) {
                        let tok = self.config.account_token.clone();
                        self.groups_mod
                            .get_or_insert_with(|| Box::new(crate::ui::groups_view::GroupsModState::new()))
                            .handle_ws_event(val, tok, ctx);
                    }
                }
                #[cfg(feature = "mod_temas")]
                SignalingEvent::ThemeLiked(_) => {}
                SignalingEvent::StoreGiftEvent(val) => {
                    let ev_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    let plan_title = val
                        .get("planTitle")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Go Live Pro");
                    if ev_type == "premium-gift" {
                        self.gift_toast = Some(crate::ui::gift_view::GiftToast {
                            message: format!("Você recebeu {plan_title} de presente!"),
                            is_received: true,
                            created_at: Instant::now(),
                        });
                        self.refresh_account_and_ws();
                    } else if ev_type == "premium-gift-redeemed" {
                        let by = val
                            .get("byName")
                            .and_then(|v| v.as_str())
                            .unwrap_or("Alguém");
                        self.gift_toast = Some(crate::ui::gift_view::GiftToast {
                            message: format!("{by} resgatou seu presente ({plan_title})."),
                            is_received: false,
                            created_at: Instant::now(),
                        });
                    }
                }
                #[cfg(feature = "mod_gravacao")]
                SignalingEvent::RecordingNotice {
                    from,
                    name,
                    channel,
                    on,
                } => {
                    if self.has_modification(MOD_GRAVACAO) {
                        self.recording_mod
                            .get_or_insert_with(|| {
                                Box::new(crate::media::recorder::RecordingModState::new())
                            })
                            .handle_notice(from, name, channel, on);
                    }
                }
                #[cfg(feature = "mod_controle_remoto")]
                SignalingEvent::RemoteOrTranscriptEvent(val) => {
                    if self.has_modification(MOD_CONTROLE_REMOTO) {
                        if val.get("type").and_then(|v| v.as_str()) == Some("peer-remote-control") {
                            if let Some(pid) = val.get("id").and_then(|v| v.as_str()) {
                                let rc_flag = val.get("rc").and_then(|v| v.as_bool()).unwrap_or(false);
                                let rc_by = val
                                    .get("rcBy")
                                    .and_then(|v| if v.is_null() { None } else { Some(v.clone()) });
                                if let Some(peer) = self.peers.iter_mut().find(|p| p.id == pid) {
                                    peer.rc = Some(rc_flag);
                                    peer.rc_by = rc_by;
                                }
                            }
                        }
                        let allowed =
                            self.is_room_manager() || self.room_permissions.transcript;
                        let peers = self.peers.clone();
                        let ice = self.ice_servers_snapshot();
                        let rc = self.remote_ctrl_mod.get_or_insert_with(|| {
                            Box::new(crate::ui::remote_ctrl_view::RemoteCtrlModState::new())
                        });
                        rc.account_token_cache = self.config.account_token.clone();
                        rc.handle_ws_event(val, &peers, allowed, &ice, &self.sig_tx, &self.rt, ctx);
                    }
                }
                SignalingEvent::RoomPermissionDenied(msg) => {
                    self.room_banner_error = Some(msg);
                }
                SignalingEvent::RoomRemoved { banned } => {
                    self.home_error = Some(if banned {
                        "Voce foi banido desta sala.".to_string()
                    } else {
                        "Voce foi removido desta sala.".to_string()
                    });
                    self.leave_room();
                }
                SignalingEvent::AnnouncementUpdated { announcement, live } => {
                    match announcement {
                        Some(ann) if ann.is_valid_banner() => {
                            let hidden = self
                                .config
                                .hidden_announcement_ids
                                .iter()
                                .any(|id| id == &ann.id);
                            if !hidden {
                                // Site: um aviso "reload" nao persistente aparece uma vez so —
                                // ja fica marcado como visto, mas continua na tela agora.
                                if !ann.persistent && ann.button_action.trim() == "reload" {
                                    self.config.hide_announcement_id(&ann.id);
                                    self.config.save();
                                    self.announcement_once_id = Some(ann.id.clone());
                                }
                                // Som de aviso uma vez por id (editar o aviso nao toca de novo).
                                if self.announcement_sound_id.as_deref() != Some(ann.id.as_str()) {
                                    let sound = ann.sound.trim();
                                    if sound == "always" || (sound == "live-only" && live) {
                                        play_warning_sound();
                                    }
                                    self.announcement_sound_id = Some(ann.id.clone());
                                }
                                if self.dismissed_announcement.as_ref().is_some_and(|d| d.id == ann.id) {
                                    self.dismissed_announcement = None;
                                }
                                self.announcement = Some(ann.clone());
                                self.announcement_live = live;
                                self.last_announcement_view_id = None;
                                if ann.persistent {
                                    self.config.persistent_announcement = Some(ann);
                                    self.config.save();
                                }
                            }
                        }
                        _ => {
                            self.announcement = None;
                            self.announcement_live = false;
                            if live && self.config.persistent_announcement.is_some() {
                                self.config.persistent_announcement = None;
                                self.config.save();
                            }
                        }
                    }
                }
                SignalingEvent::ServerError(message) => {
                    // Os erros que importam para a pessoa sao os das ferramentas (o resto o
                    // servidor ja trata com mensagens proprias, como join-error).
                    #[cfg(feature = "mod_ferramentas")]
                    if let Some(rt) = self.room_tools.as_mut() {
                        if let Some(text) = crate::ui::room_tools_modal::tool_error_text(&message) {
                            rt.server_error = Some(text);
                            rt.panel_open = true;
                        }
                    }
                    #[cfg(not(feature = "mod_ferramentas"))]
                    let _ = message;
                }
                #[cfg(feature = "mod_amigos")]
                SignalingEvent::SocialUpdate => {
                    if let (Some(st), Some(tok)) = (self.amigos.as_mut(), self.config.account_token.clone()) {
                        st.refresh(&tok, &self.egui_ctx);
                    }
                }
                #[cfg(feature = "mod_amigos")]
                SignalingEvent::PresenceState(entries) => {
                    if let Some(st) = self.amigos.as_mut() {
                        st.apply_presence(entries);
                    }
                }
                #[cfg(not(feature = "mod_amigos"))]
                SignalingEvent::SocialUpdate | SignalingEvent::PresenceState(_) => {}
                SignalingEvent::LiteUpdateCheck => {
                    // Versao nova publicada no admin: checagem silenciosa agora.
                    let _ = self.meta_wake_tx.send(MetaPollCmd::RefreshNow);
                }
                SignalingEvent::PartnerUpdated(maybe_partner) => {
                    if let Ok(mut guard) = self.partner_current_id.lock() {
                        *guard = maybe_partner.as_ref().map(|p| p.id.clone());
                    }
                    self.partner_data = maybe_partner;
                    self.last_partner_view_id = None;
                    self.ensure_partner_images_loaded();
                }
                SignalingEvent::TimeSync { offset_ms } => {
                    self.server_clock_offset_ms = offset_ms;
                }
                SignalingEvent::Signal { from, data } => {
                    if data.kind.as_deref() == Some("file-control") {
                        #[cfg(feature = "mod_midia_sala")]
                        if self.has_modification(MOD_MIDIA_SALA) {
                            if let (Some(ch), Some(act), Some(mgr)) = (
                                data.channel.as_deref(),
                                data.action.as_deref(),
                                self.local_media.as_ref(),
                            ) {
                                let asker_uid = self
                                    .peers
                                    .iter()
                                    .find(|p| p.id == from)
                                    .and_then(|p| p.user_id.as_deref());
                                let from_mgr = asker_uid.is_some_and(|uid| {
                                    self.room_owner_id.as_deref() == Some(uid)
                                        || self.room_admins.iter().any(|a| a.id == uid)
                                });
                                let slot_snap = mgr.find_slot(ch);
                                let allowed = slot_snap.as_ref().is_some_and(|s| {
                                    s.control_mode == "anyone" || (s.mode == "music" && from_mgr)
                                }) || from_mgr;
                                if allowed {
                                    use crate::media::local_media_player::LocalFileCommand;
                                    match act {
                                        "toggle" | "toggle-play" => {
                                            mgr.send_command(ch, LocalFileCommand::TogglePlay);
                                        }
                                        "next" => {
                                            mgr.send_command(ch, LocalFileCommand::Next);
                                        }
                                        "previous" | "prev" => {
                                            mgr.send_command(ch, LocalFileCommand::Previous);
                                        }
                                        "seek" => {
                                            if let Some(s) = data.seconds {
                                                mgr.send_command(ch, LocalFileCommand::Seek(s));
                                            }
                                        }
                                        "playAt" => {
                                            if let Some(idx) = data.index {
                                                mgr.send_command(ch, LocalFileCommand::PlayAt(idx));
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                        }
                    } else if data.channel.as_deref() == Some("remote-control") {
                        #[cfg(feature = "mod_controle_remoto")]
                        if self.has_modification(MOD_CONTROLE_REMOTO) {
                            if let Some(ref mut rc) = self.remote_ctrl_mod {
                                rc.handle_webrtc_signal(&from, data, &self.sig_tx);
                            }
                        }
                    } else {
                        let _ = self
                            .webrtc_tx
                            .send(WebRtcCommand::HandleSignal { from, data });
                    }
                }
            }
        }
    }
}

impl eframe::App for GoLiveLiteApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events(ctx);

        // Midias fluindo agora, para a amostra de uso das metricas (win_tray::lite_usage_sample).
        // Dois stores atomicos por frame: custo nulo.
        {
            let media_in = self
                .remote_resolutions
                .keys()
                .filter(|k| !self.stopped_remote_tiles.contains(*k))
                .count() as u32;
            let media_out = self.active_screen_slots.len() as u32 + u32::from(self.camera_active);
            crate::win_tray::MEDIA_IN.store(media_in, Ordering::Relaxed);
            crate::win_tray::MEDIA_OUT.store(media_out, Ordering::Relaxed);
        }

        #[cfg(feature = "mod_midia_sala")]
        if self.local_media.as_ref().is_some_and(|m| m.take_dirty()) {
            self.announce_sharing();
        }

        #[cfg(feature = "mod_amigos")]
        if self.amigos.is_some() {
            crate::ui::friends_view::tick(self, ctx);
        }

        #[cfg(feature = "mod_temas")]
        if self.has_modification(MOD_TEMAS) {
            if self.themes_mod.is_none()
                && (self.room_theme_id.is_some()
                    || self.config.worn_theme_id.is_some()
                    || self.logged_account.as_ref().is_some_and(|a| a.room_theme_id.is_some()))
            {
                self.themes_mod = Some(Box::new(crate::ui::themes_view::ThemesState::new()));
            }
            crate::ui::themes_view::tick_and_sync(self, ctx);
        }

        #[cfg(feature = "mod_gravacao")]
        if self.has_modification(MOD_GRAVACAO) {
            let in_room = self.current_room.is_some();
            let clips_on = self.config.clips_buffer_enabled;
            let protected = self.room_capture_protected;
            let is_mgr = self.is_room_manager();
            let allowed_rec = is_mgr || self.room_permissions.recording;
            let allowed_clips = is_mgr || self.room_permissions.clips;
            let preferred_clip_tile = if in_room && clips_on && !protected && allowed_clips {
                self.hyperfocus_tile_id
                    .clone()
                    .or_else(|| self.focused_tile_id.clone())
                    .or_else(|| self.fullscreen_tile_id.clone())
                    .or_else(|| {
                        self.active_screen_slots
                            .first()
                            .map(|w| format!("self:{}", w.slot))
                    })
                    .or_else(|| {
                        self.peers
                            .iter()
                            .find(|p| {
                                p.screen.unwrap_or(p.sharing)
                                    && !p.is_obs()
                                    && !p.is_silent_moderator()
                            })
                            .map(|p| format!("screen:{}", p.id))
                    })
                    .or_else(|| {
                        if self.camera_active {
                            Some("self:camera".to_string())
                        } else {
                            None
                        }
                    })
                    .or_else(|| {
                        self.peers
                            .iter()
                            .find(|p| {
                                p.camera.unwrap_or(false)
                                    && !p.is_obs()
                                    && !p.is_silent_moderator()
                            })
                            .map(|p| format!("camera:{}", p.id))
                    })
            } else {
                None
            };
            if in_room && clips_on && !protected && allowed_clips && self.recording_mod.is_none() {
                self.recording_mod = Some(Box::new(crate::media::recorder::RecordingModState::new()));
            }
            if let Some(mut rec) = self.recording_mod.take() {
                rec.clip_tile_id = preferred_clip_tile;
                rec.sync_taps(
                    &self.mixer,
                    &self.mic,
                    in_room,
                    clips_on,
                    protected,
                    allowed_clips,
                );
                let notices = rec.tick(clips_on, protected, allowed_rec);
                if rec.is_recording() && !self.window_hidden {
                    ctx.request_repaint_after(Duration::from_millis(500));
                }
                let drop_idle = !rec.open && !in_room && !rec.is_recording() && rec.saved.is_empty();
                for n in notices {
                    self.send_ws_json(n);
                }
                if !drop_idle {
                    self.recording_mod = Some(rec);
                }
            }
        }

        // Desenvolvimento: `GOLIVE_LITE_AUTOJOIN=<sala>` entra na sala ao abrir (para prints e
        // testes de layout sem clicar). Lido uma vez; sem a variavel nao faz nada.
        static AUTOJOIN_CHECKED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !AUTOJOIN_CHECKED.swap(true, Ordering::Relaxed) {
            if let Ok(room) = std::env::var("GOLIVE_LITE_AUTOJOIN") {
                let room = room.trim().to_string();
                if !room.is_empty() && self.current_room.is_none() {
                    self.join_room_handle(room.clone());
                    self.config.remove_recent_room(&room);
                    self.config.save();
                }
            }
        }
        // Desenvolvimento (so no build de debug): `GOLIVE_LITE_OPEN_PAGE=amigos` abre a pagina
        // de uma modificacao assim que a conta carrega, para prints sem clicar.
        #[cfg(all(debug_assertions, feature = "mod_amigos"))]
        {
            static OPEN_PAGE_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !OPEN_PAGE_DONE.load(Ordering::Relaxed)
                && std::env::var("GOLIVE_LITE_OPEN_PAGE").is_ok_and(|p| p == "amigos")
            {
                OPEN_PAGE_DONE.store(true, Ordering::Relaxed);
                self.start_amigos();
                self.amigos
                    .get_or_insert_with(|| Box::new(crate::ui::friends_view::AmigosState::new()))
                    .page_open = true;
            }
        }
        // Desenvolvimento: `GOLIVE_LITE_OPEN_PAGE=login` abre a janela de login uma vez.
        #[cfg(debug_assertions)]
        {
            static LOGIN_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if self.logged_account.is_none()
                && std::env::var("GOLIVE_LITE_OPEN_PAGE").is_ok_and(|p| p == "login")
                && !LOGIN_DONE.swap(true, Ordering::Relaxed)
            {
                self.show_login_box = true;
            }
        }
        // Desenvolvimento: `GOLIVE_LITE_OPEN_PAGE=ferramentas[:tipo]` abre o painel de Ferramentas
        // na sala (e, com `:tipo`, tenta criar aquela ferramenta uma vez), para prints e testes.
        #[cfg(all(debug_assertions, feature = "mod_ferramentas"))]
        {
            static TOOLS_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if let Ok(p) = std::env::var("GOLIVE_LITE_OPEN_PAGE") {
                if let Some(rest) = p.strip_prefix("ferramentas") {
                    if self.current_room.is_some()
                        && self.self_id.is_some()
                        && !TOOLS_DONE.load(Ordering::Relaxed)
                    {
                        static SEEN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
                        let since = SEEN.get_or_init(std::time::Instant::now).elapsed();
                        ctx.request_repaint_after(std::time::Duration::from_millis(500));
                        if let Some(rt) = self.room_tools.as_mut().filter(|_| since.as_secs() >= 5) {
                            TOOLS_DONE.store(true, Ordering::Relaxed);
                            rt.panel_open = true;
                            if let Some(kind) = rest.strip_prefix(':') {
                                let cmd = crate::net::room_tools::cmd_create_tool(kind, serde_json::json!({ "access": "everyone" }));
                                self.send_tool_json(cmd);
                            }
                        }
                    }
                }
            }
        }

        if ctx.input(|i| i.viewport().close_requested())
            && self.config.minimize_to_tray_on_close
            && !self.force_quit_requested
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            hide_main_window_win32();
            self.window_hidden = true;
            crate::win_tray::trim_process_working_set();
        }

        render_optional_update_banner(self, ctx);
        let pro_open = self.pro_page.as_ref().is_some_and(|p| p.open);
        let in_ongoing_dm_call = {
            #[cfg(feature = "mod_mensagens")]
            {
                self.current_room.is_some()
                    && self
                        .dm_mod
                        .as_ref()
                        .is_some_and(|d| d.ongoing_dm_call.is_some())
            }
            #[cfg(not(feature = "mod_mensagens"))]
            {
                false
            }
        };
        if in_ongoing_dm_call && !self.room_docked {
            self.room_docked = true;
        }
        if pro_open {
            crate::ui::pro_view::render_pro_page(self, ctx);
        } else if self.current_room.is_some() && !self.room_docked {
            render_room_view(self, ctx);
        } else {
            render_home_view(self, ctx);
        }
        #[cfg(feature = "mod_paginas_golive")]
        if !pro_open
            && self.current_room.is_some()
            && self.room_docked
            && (self.has_modification(MOD_PAGINAS_GOLIVE) || in_ongoing_dm_call)
        {
            crate::ui::call_dock::render_call_dock(self, ctx);
        } else if self.room_docked && !pro_open && !in_ongoing_dm_call {
            self.room_docked = false;
        }
        #[cfg(not(feature = "mod_paginas_golive"))]
        if self.room_docked && !pro_open && !in_ongoing_dm_call {
            self.room_docked = false;
        }
        if !pro_open && self.room_docked && self.show_share_settings_modal {
            crate::ui::quality_modal::render_share_picker_modal(self, ctx);
        }
        // Retorno do login social pelo protocolo `golive-lite://` (repassado pela bandeja).
        crate::ui::oauth_login::tick(self);
        if let Some(code) = crate::ui::external_link::take_gift_code() {
            self.open_gift_claim(Some(&code), ctx);
        }
        if self.gift.is_some() {
            crate::ui::gift_view::render_gift_dialogs(self, ctx);
        }
        crate::ui::gift_view::render_gift_notifier(self, ctx);
        #[cfg(feature = "mod_temas")]
        {
            crate::ui::themes_view::render_themes_modal(self, ctx);
            crate::ui::themes_view::render_theme_hub(self, ctx);
        }
        #[cfg(feature = "mod_loja")]
        crate::ui::store_view::render_store_modal(self, ctx);
        #[cfg(feature = "mod_paginas_golive")]
        crate::ui::pages_view::render_pages_modal(self, ctx);
        #[cfg(feature = "mod_mensagens")]
        crate::ui::dm_view::render_dm_modal(self, ctx);
        #[cfg(feature = "mod_grupos")]
        crate::ui::groups_view::render_groups_overlay(self, ctx);
        #[cfg(feature = "mod_gravacao")]
        crate::ui::recording_modal::render_recording_modal(self, ctx);
        #[cfg(feature = "mod_midia_sala")]
        crate::ui::room_media_view::render_room_media_modal(self, ctx);
        #[cfg(feature = "mod_midia_sala")]
        if self.room_media_add.is_some() {
            crate::ui::room_media_add::render_add_media_popup(self, ctx);
        }
        #[cfg(feature = "mod_controle_remoto")]
        crate::ui::remote_ctrl_view::render_remote_ctrl_modal_and_overlay(self, ctx);
        #[cfg(feature = "mod_chat_avancado")]
        {
            if let Some(ref mut ca) = self.chat_adv {
                ca.drain_events(ctx);
                ca.trigger_gif_search_if_due(ctx);
            }
            crate::ui::chat_adv_view::render_view_once_and_lightbox_modals(self, ctx);
            crate::ui::chat_adv_view::render_chat_photo_capture_modal(self, ctx);
        }
        #[cfg(feature = "mod_chat_avancado")]
        let view_once_open = self
            .chat_adv
            .as_ref()
            .is_some_and(|ca| ca.vo_viewer.is_some());
        #[cfg(not(feature = "mod_chat_avancado"))]
        let view_once_open = false;
        crate::win_tray::set_window_capture_protection(
            (self.current_room.is_some() && self.room_capture_protected) || view_once_open,
        );

        #[cfg(feature = "mod_atalhos")]
        {
            if self.has_modification(MOD_ATALHOS) && self.shortcuts_mod.is_none() {
                self.shortcuts_mod = Some(Box::new(crate::ui::shortcuts_modal::ShortcutsModState::new()));
            }
            let fired = crate::ui::shortcuts_modal::poll_hotkeys(self, ctx);
            for act in fired {
                use crate::ui::shortcuts_modal::ShortcutAction;
                match act {
                    ShortcutAction::ToggleMute => {
                        self.toggle_mic();
                        let on = !self.config.mics_muted && self.mic.state.enabled.load(Ordering::Relaxed);
                        self.play_sound_cue(if on { "mic_on" } else { "mic_off" });
                    }
                    ShortcutAction::ToggleDeafen => {
                        self.toggle_deafen();
                        self.play_sound_cue(if self.mixer.deafened.load(Ordering::Relaxed) { "deafen" } else { "undeafen" });
                    }
                    ShortcutAction::ToggleScreenShare => {
                        if self.active_screen_slots.is_empty() {
                            if let Some(t) = self.picker_selected_target.clone().or_else(|| self.available_monitors.first().cloned().map(ShareTarget::Monitor)) {
                                self.start_screen_share(t);
                            }
                        } else {
                            self.stop_all_screen_shares();
                        }
                    }
                    ShortcutAction::ToggleCamera => {
                        self.toggle_camera();
                    }
                    #[cfg(feature = "mod_gravacao")]
                    ShortcutAction::ClipTile => {
                        let is_mgr = self.is_room_manager();
                        let allowed = !self.room_capture_protected && (is_mgr || self.room_permissions.clips);
                        let prot = self.room_capture_protected;
                        if let Some(ref mut r) = self.recording_mod {
                            r.save_instant_clip(allowed, prot);
                        }
                    }
                    #[cfg(feature = "mod_gravacao")]
                    ShortcutAction::ToggleRecordTile => {
                        let is_mgr = self.is_room_manager();
                        let allowed = !self.room_capture_protected && (is_mgr || self.room_permissions.recording);
                        let prot = self.room_capture_protected;
                        if let Some(ref mut r) = self.recording_mod {
                            if r.is_recording() {
                                if let Some(msg) = r.stop() {
                                    self.send_ws_json(msg);
                                }
                            } else if let Some(msg) = r.start("Chamada (Atalho)".into(), None, "audio".into(), prot, allowed) {
                                self.send_ws_json(msg);
                            }
                        }
                    }
                    #[cfg(feature = "mod_midia_sala")]
                    ShortcutAction::ToggleMusicPlay => {
                        if let Some(ref m) = self.room_music {
                            let pos = crate::net::room_media::extrapolate_position_seconds(m.position_seconds, m.playing, m.playback_rate, m.updated_at, self.server_clock_offset_ms);
                            self.send_ws_json(crate::net::room_media::ws_music_state(&m.id, !m.playing, pos, 1.0));
                        }
                    }
                    #[cfg(feature = "mod_midia_sala")]
                    ShortcutAction::NextMusic | ShortcutAction::PreviousMusic => {
                        if let Some(ref m) = self.room_music {
                            if m.queue.len() > 1 {
                                let ids: Vec<&str> = if !m.order.is_empty() {
                                    m.order.iter().map(String::as_str).collect()
                                } else {
                                    m.queue.iter().map(|t| t.id.as_str()).collect()
                                };
                                let cur = m.queue_index.min(ids.len() - 1);
                                let next_i = if act == ShortcutAction::NextMusic {
                                    (cur + 1) % ids.len()
                                } else if cur == 0 {
                                    ids.len() - 1
                                } else {
                                    cur - 1
                                };
                                self.send_ws_json(crate::net::room_media::ws_music_queue_play(&m.id, ids[next_i]));
                            }
                        }
                    }
                    _ => {}
                }
            }
            crate::ui::shortcuts_modal::render_shortcuts_modal(self, ctx);
        }

        #[cfg(feature = "mod_modo_streamer")]
        crate::ui::streamer_mode_modal::render_streamer_mode_modal(self, ctx);

        #[cfg(feature = "mod_efeitos_sonoros")]
        {
            if self.has_modification(MOD_EFEITOS_SONOROS) {
                let peer_ids: Vec<String> = self
                    .peers
                    .iter()
                    .filter(|p| !p.is_obs() && !p.is_silent_moderator())
                    .map(|p| p.id.clone())
                    .collect();
                let sharing = !self.active_screen_slots.is_empty() && self.current_room.is_some();
                let tracker = self.stream_summary.get_or_insert_with(|| {
                    Box::new(crate::ui::stream_summary_modal::StreamSummaryTracker::new())
                });
                tracker.update(sharing, &peer_ids);
                crate::ui::stream_summary_modal::render_stream_summary_modal(self, ctx);
            } else {
                self.stream_summary = None;
            }
            #[cfg(feature = "mod_mensagens")]
            if self.has_modification(MOD_EFEITOS_SONOROS) && self.config.sound_effects_enabled {
                let ringing = self.dm_mod.as_ref().is_some_and(|d| {
                    d.active_call
                        .as_ref()
                        .is_some_and(|c| c.incoming && c.status == "ringing")
                });
                if ringing {
                    ctx.request_repaint_after(Duration::from_millis(500));
                    let sfx = self.sound_fx.get_or_insert_with(|| {
                        Box::new(crate::media::sound_effects::SoundEffectsState::new())
                    });
                    sfx.tick_ringtone(true, &self.mixer);
                }
            }
        }

        #[cfg(feature = "mod_discord_rpc")]
        {
            if self.has_modification(MOD_DISCORD_RPC) && self.config.discord_rpc.enabled {
                let uname = self.logged_account.as_ref().map(|a| a.username.as_str());
                let room = self.current_room.as_deref();
                let peer_cnt = self
                    .peers
                    .iter()
                    .filter(|p| !p.is_obs() && !p.is_silent_moderator())
                    .count()
                    + usize::from(room.is_some());
                let music_on = self.room_music.as_ref().is_some_and(|m| m.playing);
                let has_vs = !self.video_sources.is_empty();
                let rpc = self.discord_rpc_mod.get_or_insert_with(|| {
                    Box::new(crate::net::discord_rpc::DiscordRpcState::new())
                });
                rpc.sync_state(
                    &self.config.discord_rpc,
                    uname,
                    room,
                    peer_cnt,
                    self.room_member_limit,
                    !self.active_screen_slots.is_empty(),
                    self.camera_active,
                    music_on,
                    has_vs,
                );
            } else if let Some(mut rpc) = self.discord_rpc_mod.take() {
                rpc.shutdown();
            }
            crate::ui::discord_rpc_modal::render_discord_rpc_modal(self, ctx);
        }

        #[cfg(feature = "mod_efeitos_camera")]
        crate::ui::camera_effects_panel::render_camera_effects_modal(self, ctx);

        #[cfg(feature = "mod_camera_celular")]
        {
            if self.has_modification(MOD_CAMERA_CELULAR) {
                let changed = self
                    .phone_cam_mod
                    .as_mut()
                    .is_some_and(|pc| !pc.open && pc.poll_events());
                if changed {
                    if self.phone_cam_mod.as_ref().is_some_and(|pc| pc.stream_active) {
                        self.activate_phone_camera_source();
                    } else {
                        self.deactivate_phone_camera_source();
                    }
                }
                crate::ui::phone_camera_panel::render_phone_camera_modal(self, ctx);
            } else if let Some(mut pc) = self.phone_cam_mod.take() {
                pc.disconnect();
                self.deactivate_phone_camera_source();
            }
        }

        #[cfg(feature = "mod_telas_completas")]
        {
            let native_on = self.has_modification(MOD_TELAS_COMPLETAS);
            crate::ui::external_link::set_native_only_mode(native_on);
            if native_on {
                while let Some(url) = crate::ui::external_link::take_routed_url() {
                    let tok = self.config.account_token.clone();
                    let action = {
                        let np = self.native_pages_mod.get_or_insert_with(|| {
                            Box::new(crate::ui::native_pages_view::NativePagesState::new())
                        });
                        np.handle_routed_url(&url, tok.as_deref(), ctx)
                    };
                    if let Some(act) = action {
                        use crate::ui::native_pages_view::RoutedAction;
                        match act {
                            RoutedAction::JoinRoom(handle) => self.join_room_handle(handle),
                            RoutedAction::OpenPro => self.open_pro_page(ctx),
                            RoutedAction::OpenStore => {
                                #[cfg(feature = "mod_loja")]
                                if self.has_modification(MOD_LOJA) {
                                    let st = self.store_mod.get_or_insert_with(|| {
                                        Box::new(crate::ui::store_view::StoreState::new())
                                    });
                                    st.open_with_tab(
                                        crate::ui::store_view::StoreTab::NameColor,
                                        tok,
                                        ctx,
                                    );
                                }
                            }
                            RoutedAction::OpenThemes => {
                                #[cfg(feature = "mod_temas")]
                                if self.has_modification(MOD_TEMAS) {
                                    let th = self.themes_mod.get_or_insert_with(|| {
                                        Box::new(crate::ui::themes_view::ThemesState::new())
                                    });
                                    th.open_hub(tok, ctx);
                                }
                            }
                            RoutedAction::OpenPages(_tab) => {
                                #[cfg(feature = "mod_paginas_golive")]
                                if self.has_modification(MOD_PAGINAS_GOLIVE) {
                                    let pg = self.pages_mod.get_or_insert_with(|| {
                                        Box::new(crate::ui::pages_view::PagesState::new())
                                    });
                                    pg.open_with_tab(crate::ui::pages_view::PagesTab::Rooms, tok, ctx);
                                }
                            }
                            RoutedAction::OpenProfile(_uid) => {
                                #[cfg(feature = "mod_perfil")]
                                if self.has_modification(MOD_PERFIL) {
                                    self.open_profile_account(_uid);
                                }
                            }
                        }
                    } else if self.native_pages_mod.as_ref().is_some_and(|n| {
                        n.open && n.screen == crate::net::native_pages::NativeScreen::ForgotPassword
                    }) {
                        self.show_login_box = false;
                    }
                }
            }
            crate::ui::native_pages_view::render_native_pages_modal(self, ctx);
        }
        #[cfg(not(feature = "mod_telas_completas"))]
        crate::ui::external_link::set_native_only_mode(false);

        render_mandatory_update_overlay(self, ctx);
        crate::ui::external_link::render(ctx);
        #[cfg(feature = "mod_mensagens")]
        crate::ui::dm_view::render_call_overlay(self, ctx);
        // Tema da sala/vestido: troca a paleta de tudo que foi desenhado (`applyRoomTheme`).
        #[cfg(feature = "mod_temas")]
        if self.has_modification(MOD_TEMAS) {
            if let Some(remap) = crate::ui::themes_view::active_remap(self) {
                remap.apply(ctx);
            }
        }
        self.sync_video_render_policies();
        let waiting_recv_video = self.tick_recv_stream_watchdogs();

        // Economia maxima de CPU: em repouso ou escondido na bandeja nao dispara repaint continuo.
        #[cfg(feature = "mod_ferramentas")]
        let tools_anim = !self.window_hidden
            && self.has_modification(MOD_FERRAMENTAS)
            && self
                .room_tools
                .as_ref()
                .is_some_and(|rt| rt.has_active_wheel_spin() || rt.has_active_reactions());
        // Tracos com prazo (ao vivo parado, otimista sem resposta, borracha): limpos aqui.
        #[cfg(feature = "mod_ferramentas")]
        let strokes_pending = self.room_tools.as_mut().is_some_and(|rt| rt.tick_strokes());
        #[cfg(not(feature = "mod_ferramentas"))]
        let strokes_pending = false;
        #[cfg(not(feature = "mod_ferramentas"))]
        let tools_anim = false;
        if strokes_pending && !self.window_hidden {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        if tools_anim {
            ctx.request_repaint_after(Duration::from_millis(16));
        } else if !self.window_hidden
            && (waiting_recv_video
                || self.mic.state.enabled.load(Ordering::Relaxed)
                || self.stats_copied_until_ms > now_epoch_ms()
                || self.room_link_copied_until_ms > now_epoch_ms())
        {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.tray.shutdown();
        for w in &self.active_screen_slots {
            w.stop_flag.store(true, Ordering::Release);
        }
        if let Some(ref flag) = self.camera_stop_flag {
            flag.store(true, Ordering::Release);
        }
        self.mic.stop();
        let _ = self.webrtc_tx.send(WebRtcCommand::CloseAll);
    }
}

pub(crate) fn should_enable_tile_preview(
    is_focused: bool,
    is_fullscreen: bool,
    is_pip: bool,
    grid_video_preview: bool,
    explicitly_enabled: bool,
) -> bool {
    is_focused || is_fullscreen || is_pip || grid_video_preview || explicitly_enabled
}

pub(crate) fn find_free_screen_slot(
    active_slots: &[&str],
    max_screens: usize,
) -> Option<&'static str> {
    if active_slots.len() >= max_screens {
        return None;
    }
    SCREEN_CHANNELS
        .iter()
        .copied()
        .find(|cand| !active_slots.contains(cand))
}

pub(crate) fn is_peer_video_channel_active(peer: &PeerInfo, channel: &str) -> bool {
    if let Some(idx) = SCREEN_CHANNELS.iter().position(|&c| c == channel) {
        if !peer.screen.unwrap_or(peer.sharing) {
            return false;
        }
        if let Some(n) = peer.screens {
            return idx == 0 || idx < n;
        }
        true
    } else if channel == "camera" {
        peer.camera.unwrap_or(false)
    } else {
        peer.files
            .iter()
            .any(|f| f.channel == channel && f.mode != "music")
    }
}

pub(crate) fn resolve_media_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("data:") || trimmed.starts_with("javascript:") {
        return None;
    }
    if crate::net::protocol::is_safe_http_url(trimmed) {
        Some(trimmed.to_string())
    } else if trimmed.starts_with("//") {
        Some(format!("https:{}", trimmed))
    } else if trimmed.starts_with('/') {
        Some(format!("https://golive.nemtudo.me{}", trimmed))
    } else if !trimmed.contains(':') {
        Some(format!(
            "https://golive.nemtudo.me/{}",
            trimmed.trim_start_matches('/')
        ))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{find_free_screen_slot, should_enable_tile_preview};

    #[test]
    fn test_individual_slot_allocation_and_freeing() {
        assert_eq!(find_free_screen_slot(&[], 2), Some("screen"));
        assert_eq!(find_free_screen_slot(&["screen"], 2), Some("screen2"));
        assert_eq!(find_free_screen_slot(&["screen", "screen2"], 2), None);
        // Parar a primeira tela ("screen") mantem "screen2" viva e libera "screen"
        assert_eq!(find_free_screen_slot(&["screen2"], 2), Some("screen"));
    }

    #[test]
    fn test_should_enable_tile_preview_for_fullscreen_and_pip() {
        assert!(!should_enable_tile_preview(false, false, false, false, false));
        assert!(should_enable_tile_preview(false, true, false, false, false));
        assert!(should_enable_tile_preview(false, false, true, false, false));
        assert!(should_enable_tile_preview(true, false, false, false, false));
        assert!(should_enable_tile_preview(false, false, false, true, false));
        assert!(should_enable_tile_preview(false, false, false, false, true));
    }

    #[test]
    fn test_is_peer_video_channel_active_and_resolve_media_url() {
        let mut peer = crate::net::protocol::PeerInfo::default();
        peer.id = "p1".to_string();
        peer.screen = Some(true);
        peer.sharing = true;
        assert!(super::is_peer_video_channel_active(&peer, "screen"));
        assert!(super::is_peer_video_channel_active(&peer, "screen2"));
        assert!(!super::is_peer_video_channel_active(&peer, "camera"));

        // Quando o transmissor para a tela, canais screen/screen2 devem ser podados
        peer.screen = Some(false);
        peer.sharing = false;
        assert!(!super::is_peer_video_channel_active(&peer, "screen"));
        assert!(!super::is_peer_video_channel_active(&peer, "screen2"));

        // Contagem explicita de telas (`screens: Some(2)`) mantem screen e screen2 ativos e poda screen3
        peer.screen = Some(true);
        peer.screens = Some(2);
        assert!(super::is_peer_video_channel_active(&peer, "screen"));
        assert!(super::is_peer_video_channel_active(&peer, "screen2"));
        assert!(!super::is_peer_video_channel_active(&peer, "screen3"));
        peer.screens = None;

        assert_eq!(
            super::resolve_media_url("/uploads/banner.png").as_deref(),
            Some("https://golive.nemtudo.me/uploads/banner.png")
        );
        assert_eq!(
            super::resolve_media_url("banners/custom.webp").as_deref(),
            Some("https://golive.nemtudo.me/banners/custom.webp")
        );
        assert_eq!(
            super::resolve_media_url("//cdn.example.com/a.png").as_deref(),
            Some("https://cdn.example.com/a.png")
        );
        assert!(super::resolve_media_url("javascript:alert(1)").is_none());
    }
}

/// `playWarningSound` do site: o som de aviso do sistema (assincrono, sem decodificar audio
/// nem segurar buffer — o Windows toca e volta na hora).
fn play_warning_sound() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        extern "system" {
            fn MessageBeep(u_type: u32) -> i32;
        }
        const MB_ICONWARNING: u32 = 0x30;
        // SAFETY: MessageBeep so recebe um inteiro e nao toca em memoria nossa.
        unsafe {
            MessageBeep(MB_ICONWARNING);
        }
    }
}

fn spawn_meta_feed_poller(
    ws_url: String,
    tx: mpsc::UnboundedSender<MetaFeedEvent>,
    update_tx: mpsc::UnboundedSender<UpdateEvent>,
    mod_mgr_tx: mpsc::UnboundedSender<ModMgrEvent>,
    wake_rx: std::sync::mpsc::Receiver<MetaPollCmd>,
    current_partner_id: Arc<std::sync::Mutex<Option<String>>>,
    account_token: Arc<std::sync::Mutex<Option<String>>>,
    guest_token: Arc<std::sync::Mutex<Option<String>>>,
    want_mods: Arc<AtomicBool>,
    installed_mods: Arc<std::sync::Mutex<Vec<String>>>,
    ctx: egui::Context,
) {
    let http_base = crate::net::protocol::signaling_http_base(&ws_url);
    // Fontes de atualizacao em ordem: a API do Go Live (GitHub + decisoes do admin) e, se ela
    // falhar, o GitHub direto. `GOLIVE_LITE_UPDATE_URL` troca as duas por uma so.
    let update_sources: Vec<String> = match crate::net::updater::update_url_override() {
        Some(url) => vec![url],
        None => crate::net::updater::api_manifest_url(&http_base)
            .into_iter()
            .chain(Some(crate::net::updater::update_manifest_url()).filter(|u| !u.is_empty()))
            .collect(),
    };
    std::thread::Builder::new()
        .name("golive-meta-feed".into())
        .spawn(move || {
            let Ok(agent) = crate::net::auth::build_http_agent(Duration::from_secs(6)) else {
                return;
            };
            let startup = std::time::Instant::now();
            let mut next_status = startup;
            let mut next_stats = startup;
            let mut next_partner = startup;
            let mut next_points = startup + Duration::from_secs(3);
            let mut next_update = startup + Duration::from_secs(5);
            // Um ETag por fonte (a API e o GitHub respondem com ETags diferentes).
            let mut update_etags: Vec<Option<String>> = vec![None; update_sources.len()];

            loop {
                let now = std::time::Instant::now();
                let mut updated = false;

                if now >= next_status {
                    let st = crate::net::auth::fetch_site_status(&agent);
                    let _ = tx.send(MetaFeedEvent::SiteStatus(st));
                    // Mesmo intervalo do site (useSiteStatus: 60s).
                    next_status = now + Duration::from_secs(60);
                    updated = true;
                }

                if now >= next_stats {
                    let online = crate::net::auth::fetch_people_online(&agent, &http_base);
                    if online.is_some() {
                        let _ = tx.send(MetaFeedEvent::PeopleOnline(online));
                        updated = true;
                    }
                    next_stats = now + Duration::from_secs(45);
                }

                if now >= next_partner {
                    let cur = current_partner_id.lock().ok().and_then(|g| g.clone());
                    if let Some(maybe_partner) =
                        crate::net::auth::fetch_partner_ad(&agent, &http_base, cur.as_deref())
                    {
                        let _ = tx.send(MetaFeedEvent::Partner(maybe_partner));
                        updated = true;
                    }
                    next_partner = now + Duration::from_secs(180);
                }

                if now >= next_points {
                    let acc_tok = account_token.lock().ok().and_then(|g| g.clone());
                    if let Some(tok) = acc_tok {
                        if let Ok(acc) = crate::net::auth::fetch_me(&ws_url, &tok) {
                            let _ = tx.send(MetaFeedEvent::AccountPointsOk(acc));
                            updated = true;
                        }
                    } else if let Some(gt) = guest_token.lock().ok().and_then(|g| g.clone()) {
                        if let Some(pts) =
                            crate::net::auth::fetch_guest_points(&agent, &http_base, &gt)
                        {
                            let _ = tx.send(MetaFeedEvent::GuestPoints(pts));
                            updated = true;
                        }
                    }
                    next_points = now + Duration::from_secs(180);
                }

                let mut force_update_manual = false;
                let due_periodic_update = now >= next_update;
                if due_periodic_update {
                    let mods_list = installed_mods
                        .lock()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    run_update_check(
                        &agent,
                        &http_base,
                        &update_sources,
                        &mut update_etags,
                        false,
                        want_mods.load(Ordering::Relaxed),
                        &mods_list,
                        &update_tx,
                        &mod_mgr_tx,
                    );
                    next_update = now + Duration::from_secs(6 * 3600);
                    updated = true;
                }

                if updated {
                    ctx.request_repaint();
                }

                let next_due = [next_status, next_stats, next_partner, next_points, next_update]
                    .into_iter()
                    .min()
                    .unwrap_or(now + Duration::from_secs(45));
                let sleep_dur = next_due
                    .saturating_duration_since(std::time::Instant::now())
                    .clamp(Duration::from_secs(1), Duration::from_secs(60));

                match wake_rx.recv_timeout(sleep_dur) {
                    Ok(MetaPollCmd::RefreshNow) => {
                        let now = std::time::Instant::now();
                        next_status = now;
                        next_stats = now;
                        next_partner = now;
                        next_update = now;
                    }
                    Ok(MetaPollCmd::CheckUpdateNow) => {
                        force_update_manual = true;
                    }
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }

                if force_update_manual {
                    let mods_list = installed_mods
                        .lock()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    run_update_check(
                        &agent,
                        &http_base,
                        &update_sources,
                        &mut update_etags,
                        true,
                        want_mods.load(Ordering::Relaxed),
                        &mods_list,
                        &update_tx,
                        &mod_mgr_tx,
                    );
                    next_update = std::time::Instant::now() + Duration::from_secs(6 * 3600);
                    ctx.request_repaint();
                }
            }
        })
        .ok();
}

fn run_update_check(
    agent: &ureq::Agent,
    http_base: &str,
    sources: &[String],
    etags: &mut [Option<String>],
    manual: bool,
    want_mods: bool,
    installed_mods: &[String],
    update_tx: &mpsc::UnboundedSender<UpdateEvent>,
    mod_mgr_tx: &mpsc::UnboundedSender<ModMgrEvent>,
) {
    // A primeira fonte que responder decide; uma falha passa para a proxima.
    let mut last_err = String::from("sem fonte de atualizacao");
    let mut check_done = false;
    for (url, etag) in sources.iter().zip(etags.iter_mut()) {
        let req_etag = if manual { None } else { etag.as_deref() };
        match crate::net::updater::fetch_update_manifest(agent, url, req_etag) {
            Ok(Some((manifest, new_etag))) => {
                if new_etag.is_some() {
                    *etag = new_etag;
                }
                let available = crate::net::updater::evaluate_update_for_mods(
                    &manifest,
                    crate::net::updater::APP_VERSION,
                    want_mods,
                );
                let _ = update_tx.send(UpdateEvent::CheckFinished { available, manual });
                check_done = true;
                break;
            }
            Ok(None) => {
                // 304: nada mudou desde a ultima resposta desta fonte.
                if manual {
                    let _ = update_tx.send(UpdateEvent::CheckFinished {
                        available: None,
                        manual: true,
                    });
                }
                check_done = true;
                break;
            }
            Err(err) => last_err = err,
        }
    }
    if !check_done {
        let _ = update_tx.send(UpdateEvent::CheckFailed {
            error: last_err,
            manual,
        });
    }
    if check_done && !installed_mods.is_empty() {
        if let Ok(updated_names) =
            crate::net::updater::sync_installed_modifications_updates(http_base, installed_mods)
        {
            if !updated_names.is_empty() {
                let _ = mod_mgr_tx.send(ModMgrEvent::ModsAutoUpdated(updated_names));
            }
        }
    }
}

#[cfg(test)]
mod signup_tests {
    use super::{is_valid_signup_email, is_valid_username, username_from_display_name};

    #[test]
    fn username_follows_display_name_like_the_site() {
        assert_eq!(username_from_display_name("João Silva"), "joao_silva");
        assert_eq!(username_from_display_name("  Ana!! "), "ana");
        assert_eq!(username_from_display_name("Zé"), "");
        assert_eq!(username_from_display_name("Um nome muito muito comprido"), "um_nome_muito_muito");
        assert!(is_valid_username("maria_123"));
        assert!(!is_valid_username("ma"));
        assert!(!is_valid_username("maria-1"));
    }

    #[test]
    fn email_shape_only() {
        assert!(is_valid_signup_email("voce+tag@exemplo.com.br"));
        assert!(!is_valid_signup_email("voce@exemplo"));
        assert!(!is_valid_signup_email("voce exemplo@x.com"));
        assert!(!is_valid_signup_email("@x.com"));
    }
}