//! Embed web direto (`mod_midia_sala`) usando Microsoft Edge WebView2 nativo
//! (`EmbeddedBrowserWebView.dll` do sistema Windows), sem wrapper de "player" e sem
//! abrir navegador externo. Só é inicializado quando o usuário aceita o aviso de RAM/CPU.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const EMBED_VIRTUAL_HOST: &str = "embed.golive.nemtudo.me";

#[cfg(target_os = "windows")]
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, RECT, WPARAM};
#[cfg(target_os = "windows")]
use windows_sys::Win32::Graphics::Gdi::CreateSolidBrush;
#[cfg(target_os = "windows")]
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
#[cfg(target_os = "windows")]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsWindow, IsWindowVisible, MoveWindow, RegisterClassW,
    SetWindowLongPtrW, ShowWindow, GWL_STYLE, SW_HIDE, SW_SHOWNA, WNDCLASSW, WS_CHILD,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_VISIBLE,
};

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(lp_lib_file_name: *const u16) -> isize;
    fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
    fn GetProcAddress(h_module: isize, lp_proc_name: *const u8) -> *const c_void;
}

#[derive(Debug, Clone)]
pub struct PendingEmbedWatch {
    pub source_id: String,
    pub title: String,
    pub kind: String,
    pub video_id: String,
    pub playlist_id: Option<String>,
    pub position_secs: f64,
    pub playing: bool,
    pub playback_rate: f64,
    pub playlist_index: Option<u32>,
    pub updated_at_ms: u64,
    pub can_control: bool,
    pub is_sole_controller: bool,
    pub volume: f32,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EmbedOutgoingState {
    pub source_id: String,
    pub playing: bool,
    pub position_seconds: f64,
    pub playback_rate: f64,
    pub playlist_index: Option<u32>,
}

pub fn build_embed_iframe_url(
    kind: &str,
    video_id: &str,
    playlist_id: Option<&str>,
    position_secs: f64,
    host_name: &str,
) -> String {
    let pos = position_secs.max(0.0).floor() as u64;
    match kind {
        "youtube" => {
            if let Some(pl) = playlist_id.filter(|s| !s.is_empty()) {
                if video_id.is_empty() || video_id == pl {
                    return format!(
                        "https://www.youtube.com/embed/videoseries?list={pl}&autoplay=1&rel=0&modestbranding=1&origin=https://{host_name}"
                    );
                }
                return format!(
                    "https://www.youtube.com/embed/{video_id}?list={pl}&autoplay=1&start={pos}&rel=0&modestbranding=1&origin=https://{host_name}"
                );
            }
            format!(
                "https://www.youtube.com/embed/{video_id}?autoplay=1&start={pos}&rel=0&modestbranding=1&playsinline=1&origin=https://{host_name}"
            )
        }
        "twitch" => {
            if !video_id.is_empty() && video_id.chars().all(|c| c.is_ascii_digit()) {
                format!(
                    "https://player.twitch.tv/?video={video_id}&parent={host_name}&autoplay=true"
                )
            } else {
                format!(
                    "https://player.twitch.tv/?channel={video_id}&parent={host_name}&autoplay=true"
                )
            }
        }
        "kick" => format!("https://player.kick.com/{video_id}?autoplay=true"),
        _ => video_id.to_string(),
    }
}

/// Constrói a URL final dentro do host virtual HTTPS do WebView2
/// (`https://embed.golive.nemtudo.me/embed.html?v={nonce}`) ou a URL externa do iframe.
pub fn resolve_webview_navigate_target(
    kind: &str,
    video_id: &str,
    playlist_id: Option<&str>,
    position_secs: f64,
    nonce: u32,
) -> (String, String) {
    let iframe_src = build_embed_iframe_url(
        kind,
        video_id,
        playlist_id,
        position_secs,
        EMBED_VIRTUAL_HOST,
    );
    let nav_url = format!("https://{EMBED_VIRTUAL_HOST}/embed.html?v={nonce}");
    (nav_url, iframe_src)
}

pub fn build_fallback_watch_url(kind: &str, video_id: &str, position_secs: f64) -> String {
    let base = crate::net::room_media::external_watch_url(kind, video_id);
    if kind == "youtube" && position_secs >= 1.0 {
        format!("{base}&t={}s", position_secs.floor() as u64)
    } else {
        base
    }
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Procura `EmbeddedBrowserWebView.dll` do Microsoft Edge WebView2 Runtime no Windows.
pub fn find_embedded_webview2_dll() -> Option<PathBuf> {
    let arch_dir = if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86"
    };
    let mut best: Option<(String, PathBuf)> = None;
    for env_key in ["PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"] {
        let Ok(base) = std::env::var(env_key) else {
            continue;
        };
        let app_dir = PathBuf::from(base)
            .join("Microsoft")
            .join("EdgeWebView")
            .join("Application");
        let Ok(entries) = std::fs::read_dir(app_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let dll = p.join("EBWebView").join(arch_dir).join("EmbeddedBrowserWebView.dll");
            if dll.is_file() {
                let ver_name = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                let replace = match &best {
                    None => true,
                    Some((cur, _)) => ver_name > *cur,
                };
                if replace {
                    best = Some((ver_name, dll));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(target_os = "windows")]
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[cfg(target_os = "windows")]
const IID_IUNKNOWN: Guid = Guid {
    data1: 0x0000_0000,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

#[cfg(target_os = "windows")]
const IID_ENV_COMPLETED: Guid = Guid {
    data1: 0x4E8A_3389,
    data2: 0xC9D8,
    data3: 0x4BD2,
    data4: [0xB6, 0xB5, 0x12, 0x4F, 0xEE, 0x6C, 0xC1, 0x4D],
};

#[cfg(target_os = "windows")]
const IID_CTRL_COMPLETED: Guid = Guid {
    data1: 0x6C48_19F3,
    data2: 0xC9B7,
    data3: 0x4260,
    data4: [0x81, 0x27, 0xC9, 0xF5, 0xBD, 0xE7, 0xF6, 0x8C],
};

#[cfg(target_os = "windows")]
const IID_NEW_WINDOW_REQUESTED: Guid = Guid {
    data1: 0xD4C1_85FE,
    data2: 0xC81C,
    data3: 0x4989,
    data4: [0x97, 0xAF, 0x2D, 0x3F, 0xA7, 0xAB, 0x56, 0x51],
};

#[cfg(target_os = "windows")]
const IID_ICOREWEBVIEW2_3: Guid = Guid {
    data1: 0xA0D6_DF20,
    data2: 0x3B92,
    data3: 0x416D,
    data4: [0xAA, 0x0C, 0x43, 0x7A, 0x9C, 0x72, 0x78, 0x57],
};

#[cfg(target_os = "windows")]
const IID_WEB_MESSAGE_RECEIVED: Guid = Guid {
    data1: 0x5721_3F19,
    data2: 0x00E6,
    data3: 0x49FA,
    data4: [0x8E, 0x07, 0x89, 0x8E, 0xA0, 0x1E, 0xCB, 0xD2],
};

#[cfg(target_os = "windows")]
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
#[cfg(target_os = "windows")]
const E_POINTER: i32 = 0x8000_4003_u32 as i32;

#[cfg(target_os = "windows")]
struct SharedWebViewState {
    source_id: String,
    child_hwnd: isize,
    navigate_url: String,
    virtual_host_folder: PathBuf,
    bounds_w: i32,
    bounds_h: i32,
    visible: bool,
    closed: bool,
    page_ready: bool,
    pending_post_json: Option<String>,
    outgoing_states: Vec<EmbedOutgoingState>,
    repaint_ctx: Option<egui::Context>,
    env_ptr: usize,
    controller_ptr: usize,
    webview_ptr: usize,
    status: String,
    error: Option<String>,
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct HandlerVTable {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    invoke: unsafe extern "system" fn(*mut c_void, i32, *mut c_void) -> i32,
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct ComCallbackBox {
    vtbl: *const HandlerVTable,
    refs: AtomicU32,
    iid: Guid,
    shared: Arc<Mutex<SharedWebViewState>>,
    is_env_cb: bool,
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct NwHandlerVTable {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    invoke: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32,
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct NwCallbackBox {
    vtbl: *const NwHandlerVTable,
    refs: AtomicU32,
}

#[cfg(target_os = "windows")]
static NW_HANDLER_VTBL: NwHandlerVTable = NwHandlerVTable {
    query_interface: nw_query_interface,
    add_ref: nw_add_ref,
    release: nw_release,
    invoke: nw_invoke,
};

#[cfg(target_os = "windows")]
unsafe extern "system" fn nw_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> i32 {
    if ppv.is_null() || riid.is_null() {
        return E_POINTER;
    }
    let wanted = *riid;
    if wanted == IID_IUNKNOWN || wanted == IID_NEW_WINDOW_REQUESTED {
        *ppv = this;
        nw_add_ref(this);
        0
    } else {
        *ppv = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn nw_add_ref(this: *mut c_void) -> u32 {
    let me = &*(this as *const NwCallbackBox);
    me.refs.fetch_add(1, Ordering::Relaxed) + 1
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn nw_release(this: *mut c_void) -> u32 {
    let me = &*(this as *const NwCallbackBox);
    let prev = me.refs.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        drop(Box::from_raw(this as *mut NwCallbackBox));
    }
    prev.saturating_sub(1)
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn nw_invoke(
    _this: *mut c_void,
    _sender: *mut c_void,
    args: *mut c_void,
) -> i32 {
    if !args.is_null() {
        // ICoreWebView2NewWindowRequestedEventArgs::put_Handled = vtable[6]
        let put_handled: unsafe extern "system" fn(*mut c_void, BOOL) -> i32 =
            com_vtable_fn(args, 6);
        let _ = put_handled(args, 1);
    }
    0
}

#[cfg(target_os = "windows")]
#[repr(C)]
struct WmCallbackBox {
    vtbl: *const NwHandlerVTable,
    refs: AtomicU32,
    shared: Arc<Mutex<SharedWebViewState>>,
}

#[cfg(target_os = "windows")]
static WM_HANDLER_VTBL: NwHandlerVTable = NwHandlerVTable {
    query_interface: wm_query_interface,
    add_ref: wm_add_ref,
    release: wm_release,
    invoke: wm_invoke,
};

#[cfg(target_os = "windows")]
unsafe extern "system" fn wm_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> i32 {
    if ppv.is_null() || riid.is_null() {
        return E_POINTER;
    }
    let wanted = *riid;
    if wanted == IID_IUNKNOWN || wanted == IID_WEB_MESSAGE_RECEIVED {
        *ppv = this;
        wm_add_ref(this);
        0
    } else {
        *ppv = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn wm_add_ref(this: *mut c_void) -> u32 {
    let me = &*(this as *const WmCallbackBox);
    me.refs.fetch_add(1, Ordering::Relaxed) + 1
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn wm_release(this: *mut c_void) -> u32 {
    let me = &*(this as *const WmCallbackBox);
    let prev = me.refs.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        drop(Box::from_raw(this as *mut WmCallbackBox));
    }
    prev.saturating_sub(1)
}

#[cfg(target_os = "windows")]
unsafe fn read_and_free_lpwstr(ptr: *mut u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 {
        len += 1;
    }
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
    windows::Win32::System::Com::CoTaskMemFree(Some(ptr as *const c_void));
    s
}

#[cfg(target_os = "windows")]
unsafe fn post_webview_json(webview_ptr: usize, json_str: &str) {
    if webview_ptr == 0 {
        return;
    }
    let wv = webview_ptr as *mut c_void;
    let payload_w: Vec<u16> = json_str.encode_utf16().chain(std::iter::once(0)).collect();
    // ICoreWebView2::PostWebMessageAsJson = vtable[32]
    let post_fn: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
        com_vtable_fn(wv, 32);
    let _ = post_fn(wv, payload_w.as_ptr());
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn wm_invoke(
    this: *mut c_void,
    _sender: *mut c_void,
    args: *mut c_void,
) -> i32 {
    let me = &*(this as *const WmCallbackBox);
    if args.is_null() {
        return 0;
    }
    // ICoreWebView2WebMessageReceivedEventArgs::get_WebMessageAsJson = vtable[4]
    let get_json: unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32 =
        com_vtable_fn(args, 4);
    let mut raw_ptr: *mut u16 = std::ptr::null_mut();
    if get_json(args, &mut raw_ptr) < 0 || raw_ptr.is_null() {
        return 0;
    }
    let raw_json = read_and_free_lpwstr(raw_ptr);
    let Ok(mut val) = serde_json::from_str::<serde_json::Value>(&raw_json) else {
        return 0;
    };
    if let Some(s) = val.as_str() {
        if let Ok(inner) = serde_json::from_str::<serde_json::Value>(s) {
            val = inner;
        }
    }
    let msg_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");
    match msg_type {
        "ready" => {
            let (wv, pending) = if let Ok(mut st) = me.shared.lock() {
                if st.closed {
                    return 0;
                }
                st.page_ready = true;
                (st.webview_ptr, st.pending_post_json.take())
            } else {
                (0, None)
            };
            if let Some(json_str) = pending {
                post_webview_json(wv, &json_str);
            }
        }
        "state" => {
            let playing = val.get("playing").and_then(|v| v.as_bool()).unwrap_or(false);
            let position_seconds = val
                .get("positionSeconds")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0)
                .max(0.0);
            let playback_rate = val
                .get("playbackRate")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0);
            let playlist_index = val
                .get("playlistIndex")
                .and_then(|v| v.as_u64())
                .map(|n| n as u32);
            let ctx = if let Ok(mut st) = me.shared.lock() {
                if st.closed {
                    return 0;
                }
                let source_id = st.source_id.clone();
                st.outgoing_states.push(EmbedOutgoingState {
                    source_id,
                    playing,
                    position_seconds,
                    playback_rate,
                    playlist_index,
                });
                st.repaint_ctx.clone()
            } else {
                None
            };
            if let Some(ctx) = ctx {
                ctx.request_repaint();
            }
        }
        _ => {}
    }
    0
}

#[cfg(target_os = "windows")]
static HANDLER_VTBL: HandlerVTable = HandlerVTable {
    query_interface: cb_query_interface,
    add_ref: cb_add_ref,
    release: cb_release,
    invoke: cb_invoke,
};

#[cfg(target_os = "windows")]
unsafe extern "system" fn cb_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    ppv: *mut *mut c_void,
) -> i32 {
    if ppv.is_null() || riid.is_null() {
        return E_POINTER;
    }
    let me = &*(this as *const ComCallbackBox);
    let wanted = *riid;
    if wanted == IID_IUNKNOWN || wanted == me.iid {
        *ppv = this;
        cb_add_ref(this);
        0
    } else {
        *ppv = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn cb_add_ref(this: *mut c_void) -> u32 {
    let me = &*(this as *const ComCallbackBox);
    me.refs.fetch_add(1, Ordering::Relaxed) + 1
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn cb_release(this: *mut c_void) -> u32 {
    let me = &*(this as *const ComCallbackBox);
    let prev = me.refs.fetch_sub(1, Ordering::Release);
    if prev == 1 {
        std::sync::atomic::fence(Ordering::Acquire);
        drop(Box::from_raw(this as *mut ComCallbackBox));
        0
    } else {
        prev - 1
    }
}

#[cfg(target_os = "windows")]
#[inline]
unsafe fn com_vtable_fn<F: Copy>(obj: *mut c_void, index: usize) -> F {
    let vtbl = *(obj as *const *const *const c_void);
    let ptr = *vtbl.add(index);
    std::mem::transmute_copy(&ptr)
}

#[cfg(target_os = "windows")]
#[inline]
unsafe fn com_add_ref(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = com_vtable_fn(obj, 1);
        f(obj);
    }
}

#[cfg(target_os = "windows")]
#[inline]
unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = com_vtable_fn(obj, 2);
        f(obj);
    }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn cb_invoke(
    this: *mut c_void,
    result: i32,
    arg: *mut c_void,
) -> i32 {
    let me = &*(this as *const ComCallbackBox);
    if result < 0 || arg.is_null() {
        if let Ok(mut st) = me.shared.lock() {
            st.error = Some(format!("WebView2 falhou (HRESULT 0x{:08X}).", result as u32));
            st.status = "Erro ao iniciar WebView2".to_string();
        }
        return 0;
    }

    if me.is_env_cb {
        // ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler
        let child_hwnd = match me.shared.lock() {
            Ok(mut st) => {
                if st.closed {
                    return 0;
                }
                com_add_ref(arg);
                st.env_ptr = arg as usize;
                st.status = "Inicializando controlador WebView2...".to_string();
                st.child_hwnd as HWND
            }
            Err(_) => return 0,
        };
        let ctrl_handler = Box::into_raw(Box::new(ComCallbackBox {
            vtbl: &HANDLER_VTBL,
            refs: AtomicU32::new(1),
            iid: IID_CTRL_COMPLETED,
            shared: me.shared.clone(),
            is_env_cb: false,
        }));
        // ICoreWebView2Environment::CreateCoreWebView2Controller = vtable[3]
        let create_ctrl: unsafe extern "system" fn(*mut c_void, HWND, *mut c_void) -> i32 =
            com_vtable_fn(arg, 3);
        let hr = create_ctrl(arg, child_hwnd, ctrl_handler as *mut c_void);
        com_release(ctrl_handler as *mut c_void);
        if hr < 0 {
            if let Ok(mut st) = me.shared.lock() {
                st.error = Some(format!(
                    "CreateCoreWebView2Controller falhou (0x{:08X}).",
                    hr as u32
                ));
            }
        }
    } else {
        // ICoreWebView2CreateCoreWebView2ControllerCompletedHandler
        let (bw, bh, vis, nav_url, vh_folder) = match me.shared.lock() {
            Ok(mut st) => {
                if st.closed {
                    return 0;
                }
                com_add_ref(arg);
                st.controller_ptr = arg as usize;
                (
                    st.bounds_w.max(64),
                    st.bounds_h.max(64),
                    st.visible,
                    st.navigate_url.clone(),
                    st.virtual_host_folder.clone(),
                )
            }
            Err(_) => return 0,
        };

        // put_Bounds = vtable[6]
        let put_bounds: unsafe extern "system" fn(*mut c_void, RECT) -> i32 =
            com_vtable_fn(arg, 6);
        let _ = put_bounds(
            arg,
            RECT {
                left: 0,
                top: 0,
                right: bw,
                bottom: bh,
            },
        );
        // put_IsVisible = vtable[4]
        let put_visible: unsafe extern "system" fn(*mut c_void, BOOL) -> i32 =
            com_vtable_fn(arg, 4);
        let _ = put_visible(arg, if vis { 1 } else { 0 });

        // get_CoreWebView2 = vtable[25]
        let get_wv: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
            com_vtable_fn(arg, 25);
        let mut wv: *mut c_void = std::ptr::null_mut();
        if get_wv(arg, &mut wv) >= 0 && !wv.is_null() {
            if let Ok(mut st) = me.shared.lock() {
                st.webview_ptr = wv as usize;
                st.status = "Embed ativo".to_string();
            }
            // Mapeia host virtual HTTPS (`https://embed.golive.nemtudo.me`) via ICoreWebView2_3
            // para que YouTube receba Referer/Origin HTTPS válidos (evitando Erro 153) e Twitch aceite `parent=`.
            let mut wv3: *mut c_void = std::ptr::null_mut();
            let qi: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
                com_vtable_fn(wv, 0);
            if qi(wv, &IID_ICOREWEBVIEW2_3, &mut wv3) >= 0 && !wv3.is_null() {
                let host_w: Vec<u16> = EMBED_VIRTUAL_HOST
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let folder_w: Vec<u16> = vh_folder
                    .to_string_lossy()
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                // ICoreWebView2_3::SetVirtualHostNameToFolderMapping = vtable[71]
                let map_fn: unsafe extern "system" fn(*mut c_void, *const u16, *const u16, u32) -> i32 =
                    com_vtable_fn(wv3, 71);
                let map_hr = map_fn(wv3, host_w.as_ptr(), folder_w.as_ptr(), 1);
                com_release(wv3);
                if map_hr < 0 {
                    if let Ok(mut st) = me.shared.lock() {
                        st.error = Some(format!(
                            "SetVirtualHostNameToFolderMapping falhou (0x{:08X}).",
                            map_hr as u32
                        ));
                    }
                }
            }

            // Bloqueia abertura de janelas/navegador externo ao clicar em links dentro do embed.
            let nw_handler = Box::into_raw(Box::new(NwCallbackBox {
                vtbl: &NW_HANDLER_VTBL,
                refs: AtomicU32::new(1),
            }));
            // ICoreWebView2::add_NewWindowRequested = vtable[44] (43 é Stop)
            let add_nw: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> i32 =
                com_vtable_fn(wv, 44);
            let mut nw_tok: i64 = 0;
            let _ = add_nw(wv, nw_handler as *mut c_void, &mut nw_tok);
            com_release(nw_handler as *mut c_void);

            // Escuta mensagens JSON do HTML do player (`window.chrome.webview.postMessage`).
            let wm_handler = Box::into_raw(Box::new(WmCallbackBox {
                vtbl: &WM_HANDLER_VTBL,
                refs: AtomicU32::new(1),
                shared: me.shared.clone(),
            }));
            // ICoreWebView2::add_WebMessageReceived = vtable[34]
            let add_wm: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut i64) -> i32 =
                com_vtable_fn(wv, 34);
            let mut wm_tok: i64 = 0;
            let _ = add_wm(wv, wm_handler as *mut c_void, &mut wm_tok);
            com_release(wm_handler as *mut c_void);

            // ICoreWebView2::Navigate = vtable[5]
            let url_w: Vec<u16> = nav_url.encode_utf16().chain(std::iter::once(0)).collect();
            let navigate: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 =
                com_vtable_fn(wv, 5);
            let hr = navigate(wv, url_w.as_ptr());
            if hr < 0 {
                if let Ok(mut st) = me.shared.lock() {
                    st.error = Some(format!("Navigate falhou (0x{:08X}).", hr as u32));
                }
            }
        } else if let Ok(mut st) = me.shared.lock() {
            st.error = Some("Não foi possível obter ICoreWebView2.".to_string());
        }
    }
    0
}

#[cfg(target_os = "windows")]
fn find_main_app_hwnd() -> isize {
    struct Search {
        pid: u32,
        best: isize,
        best_area: i64,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let st = &mut *(lparam as *mut Search);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == st.pid && IsWindowVisible(hwnd) != 0 {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            if (style & WS_CHILD) == 0 {
                let mut rc = std::mem::zeroed();
                if GetWindowRect(hwnd, &mut rc) != 0 {
                    let area = ((rc.right - rc.left).max(0) as i64)
                        * ((rc.bottom - rc.top).max(0) as i64);
                    if area > st.best_area {
                        st.best_area = area;
                        st.best = hwnd as isize;
                    }
                }
            }
        }
        1
    }
    let mut search = Search {
        pid: unsafe { GetCurrentProcessId() },
        best: 0,
        best_area: 0,
    };
    unsafe {
        let _ = EnumWindows(Some(cb), &mut search as *mut Search as LPARAM);
    }
    search.best
}

#[cfg(target_os = "windows")]
fn register_wv_host_class(h_inst: isize) -> Vec<u16> {
    let cls: Vec<u16> = "GoLiveWebViewHost\0".encode_utf16().collect();
    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
    unsafe {
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: h_inst as *mut c_void,
            hIcon: std::ptr::null_mut(),
            hCursor: std::ptr::null_mut(),
            hbrBackground: CreateSolidBrush(0x0010_0B09),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
        };
        let _ = RegisterClassW(&wc);
    }
    cls
}

type RoomStateFingerprint = (bool, u64, u64, Option<u32>, u64, bool, bool, i32, bool, i64);

fn encode_room_state_json(
    playing: bool,
    position_seconds: f64,
    playback_rate: f64,
    playlist_index: Option<u32>,
    updated_at_ms: u64,
    can_control: bool,
    is_sole_controller: bool,
    volume: f32,
    muted: bool,
    server_clock_offset_ms: i64,
) -> String {
    serde_json::json!({
        "type": "room-state",
        "playing": playing,
        "positionSeconds": position_seconds.max(0.0),
        "playbackRate": playback_rate,
        "playlistIndex": playlist_index,
        "updatedAt": updated_at_ms,
        "canControl": can_control,
        "isSoleController": is_sole_controller,
        "volume": volume.clamp(0.0, 1.0),
        "muted": muted,
        "serverClockOffsetMs": server_clock_offset_ms,
    })
    .to_string()
}

pub fn build_embed_player_html(req: &PendingEmbedWatch, server_clock_offset_ms: i64) -> String {
    let init_json = serde_json::json!({
        "kind": req.kind,
        "videoId": req.video_id,
        "playlistId": req.playlist_id,
        "playlistIndex": req.playlist_index,
        "playing": req.playing,
        "positionSeconds": req.position_secs.max(0.0),
        "playbackRate": if req.playback_rate > 0.1 { req.playback_rate } else { 1.0 },
        "updatedAt": req.updated_at_ms,
        "canControl": req.can_control,
        "isSoleController": req.is_sole_controller,
        "volume": req.volume.clamp(0.0, 1.0),
        "muted": req.muted,
        "serverClockOffsetMs": server_clock_offset_ms,
        "hostName": EMBED_VIRTUAL_HOST,
    })
    .to_string()
    .replace("</", "<\\/");

    let template = r#"<!doctype html><html><head><meta charset="utf-8"><title>GoLive Embed</title>
<style>
html,body,#wrap,#mount{margin:0;padding:0;width:100%;height:100%;overflow:hidden;background:#090b10;}
#wrap{position:relative;}
#mount iframe{position:absolute;inset:0;width:100%;height:100%;border:0;background:#090b10;}
#click-shield{position:fixed;inset:0;z-index:10;background:transparent;display:none;}
</style></head>
<body><div id="wrap"><div id="mount"></div><div id="click-shield"></div></div>
<script>
(function(){
  const INIT = __INIT_JSON__;
  const DRIFT_TOLERANCE_SECONDS = 0.35;
  const DRIFT_CHECK_MS = 1000;
  const DRIFT_SEEK_SECONDS = 1.75;
  const DRIFT_NUDGE_FACTOR = 0.12;
  const DRIFT_SETTLED_SECONDS = 0.1;
  const SEEK_SETTLE_MS = 1500;
  const OWNER_HEARTBEAT_MS = 10000;
  const REMOTE_APPLY_QUIET_MS = 400;
  const STATE_PUSH_MIN_INTERVAL_MS = 300;
  const STATE_PUSH_SETTLE_MS = 350;
  const PS = { ENDED: 0, PLAYING: 1, PAUSED: 2, BUFFERING: 3 };
  const YT_ID_RE = /^[A-Za-z0-9_-]{11}$/;

  const S = Object.assign({}, INIT);
  const shield = document.getElementById('click-shield');
  const mount = document.getElementById('mount');
  let player = null;
  let ready = false;
  let builtCanControl = !!S.canControl;
  let applyingRemote = false;
  let applyingTimer = null;
  let lastSeekAt = 0;
  let nudging = false;
  let lastPushAt = 0;
  let pushTimer = null;
  let kickMuted = !!(S.muted || S.volume === 0);

  function updateShield() {
    shield.style.display = (!S.canControl && S.kind !== 'kick') ? 'block' : 'none';
  }
  updateShield();

  function markApplyingRemote() {
    applyingRemote = true;
    if (applyingTimer) clearTimeout(applyingTimer);
    applyingTimer = setTimeout(() => { applyingRemote = false; }, REMOTE_APPLY_QUIET_MS);
  }

  function videoSourcePosition(src) {
    if (!src.playing) return Math.max(0, src.positionSeconds || 0);
    const srvNow = Date.now() + (src.serverClockOffsetMs || 0);
    const baseAt = src.updatedAt || srvNow;
    const elapsed = Math.max(0, (srvNow - baseAt) / 1000);
    const rate = (src.playbackRate && src.playbackRate > 0.1) ? src.playbackRate : 1;
    return Math.max(0, (src.positionSeconds || 0) + elapsed * rate);
  }

  function isLiveBroadcast(p) {
    if (!p || !p.getDuration) return true;
    return (p.getDuration() || 0) <= 0;
  }

  function applyVolume() {
    if (!player) return;
    const m = !!(S.muted || S.volume <= 0);
    const vol100 = Math.round(Math.min(1, Math.max(0, S.volume || 0)) * 100);
    try {
      if (m) player.mute && player.mute();
      else {
        player.unMute && player.unMute();
        player.setVolume && player.setVolume(vol100);
      }
    } catch (_) {}
  }

  function applyPlaylistIndex(p, src) {
    if (!src.playlistId || typeof src.playlistIndex !== 'number') return false;
    if (!p.getPlaylistIndex || !p.playVideoAt) return false;
    const cur = p.getPlaylistIndex();
    if (cur < 0 || cur === src.playlistIndex) return false;
    p.playVideoAt(src.playlistIndex);
    return true;
  }

  function postOut(obj) {
    try {
      if (window.chrome && window.chrome.webview) {
        window.chrome.webview.postMessage(obj);
      }
    } catch (_) {}
  }

  function sendCurrentState() {
    if (!player) return;
    const st = player.getPlayerState();
    const playing = (st === PS.PLAYING || st === PS.BUFFERING);
    const pos = Number(player.getCurrentTime ? player.getCurrentTime() : 0) || 0;
    const rate = Number(player.getPlaybackRate ? player.getPlaybackRate() : 1) || 1;
    const pi = player.getPlaylistIndex ? player.getPlaylistIndex() : -1;
    const payload = { type: 'state', playing: playing, positionSeconds: Math.max(0, pos), playbackRate: rate };
    if (typeof pi === 'number' && pi >= 0) payload.playlistIndex = pi;
    postOut(payload);
  }

  function schedulePush() {
    if (!S.canControl) return;
    const now = Date.now();
    if (now - lastPushAt >= STATE_PUSH_MIN_INTERVAL_MS) {
      lastPushAt = now;
      sendCurrentState();
    }
    if (pushTimer) clearTimeout(pushTimer);
    pushTimer = setTimeout(() => {
      pushTimer = null;
      lastPushAt = Date.now();
      sendCurrentState();
    }, STATE_PUSH_SETTLE_MS);
  }

  function applyRoomPlayback() {
    if (!ready || !player || S.isSoleController) return;
    markApplyingRemote();
    if (!isLiveBroadcast(player)) {
      if (applyPlaylistIndex(player, S)) {
        lastSeekAt = Date.now();
      } else {
        const target = videoSourcePosition(S);
        const cur = Number(player.getCurrentTime ? player.getCurrentTime() : 0) || 0;
        if (Math.abs(cur - target) > DRIFT_TOLERANCE_SECONDS) {
          player.seekTo && player.seekTo(target, true);
          lastSeekAt = Date.now();
        }
      }
      nudging = false;
      const wantedRate = S.playbackRate || 1;
      if (player.getPlaybackRate && player.setPlaybackRate && player.getPlaybackRate() !== wantedRate) {
        player.setPlaybackRate(wantedRate);
      }
    }
    const pst = player.getPlayerState ? player.getPlayerState() : PS.PAUSED;
    if (S.playing) {
      if (pst !== PS.PLAYING && pst !== PS.BUFFERING) player.playVideo && player.playVideo();
    } else {
      if (pst === PS.PLAYING || pst === PS.BUFFERING) player.pauseVideo && player.pauseVideo();
    }
  }

  function destroyPlayer() {
    ready = false;
    if (player && player.destroy) { try { player.destroy(); } catch (_) {} }
    player = null;
    mount.innerHTML = '';
  }

  function kickSrc(ch, autoplay, muted) {
    const p = new URLSearchParams();
    if (autoplay) p.set('autoplay', 'true');
    if (muted) p.set('muted', 'true');
    const q = p.toString();
    return 'https://player.kick.com/' + encodeURIComponent(ch) + (q ? '?' + q : '');
  }

  let ytApiPromise = null;
  function loadYtApi() {
    if (ytApiPromise) return ytApiPromise;
    ytApiPromise = new Promise((resolve) => {
      if (window.YT && window.YT.Player) return resolve(window.YT);
      const prev = window.onYouTubeIframeAPIReady;
      window.onYouTubeIframeAPIReady = () => { if (prev) try { prev(); } catch (_) {} resolve(window.YT); };
      const sc = document.createElement('script');
      sc.src = 'https://www.youtube.com/iframe_api';
      sc.async = true;
      document.head.appendChild(sc);
    });
    return ytApiPromise;
  }

  let twitchApiPromise = null;
  function loadTwitchApi() {
    if (twitchApiPromise) return twitchApiPromise;
    twitchApiPromise = new Promise((resolve, reject) => {
      if (window.Twitch && window.Twitch.Player) return resolve(window.Twitch);
      const sc = document.createElement('script');
      sc.src = 'https://player.twitch.tv/js/embed/v1.js';
      sc.async = true;
      sc.onload = () => (window.Twitch && window.Twitch.Player) ? resolve(window.Twitch) : reject();
      sc.onerror = reject;
      document.head.appendChild(sc);
    });
    return twitchApiPromise;
  }

  function buildPlayer() {
    destroyPlayer();
    builtCanControl = !!S.canControl;
    updateShield();
    markApplyingRemote();

    if (S.kind === 'kick') {
      const ifr = document.createElement('iframe');
      kickMuted = !!(S.muted || S.volume === 0);
      ifr.src = kickSrc(S.videoId, !!S.playing, kickMuted);
      ifr.allow = 'autoplay; fullscreen; picture-in-picture; encrypted-media';
      ifr.setAttribute('allowfullscreen', 'true');
      ifr.setAttribute('scrolling', 'no');
      ifr.setAttribute('frameborder', '0');
      ifr.addEventListener('load', () => { ready = true; }, { once: true });
      mount.appendChild(ifr);
      player = {
        playVideo: () => {},
        pauseVideo: () => {},
        seekTo: () => {},
        getCurrentTime: () => 0,
        getDuration: () => 0,
        getPlayerState: () => PS.PLAYING,
        getPlaybackRate: () => 1,
        setPlaybackRate: () => {},
        setVolume: (v) => { const m = (v === 0); if (m !== kickMuted) { kickMuted = m; ifr.src = kickSrc(S.videoId, true, kickMuted); } },
        mute: () => { if (!kickMuted) { kickMuted = true; ifr.src = kickSrc(S.videoId, true, true); } },
        unMute: () => { if (kickMuted) { kickMuted = false; ifr.src = kickSrc(S.videoId, true, false); } },
        destroy: () => { ifr.remove(); }
      };
      return;
    }

    if (S.kind === 'twitch') {
      loadTwitchApi().then((TW) => {
        const isVod = /^[0-9]+$/.test(S.videoId || '');
        const opts = {
          width: '100%',
          height: '100%',
          autoplay: !!S.playing,
          controls: !!S.canControl,
          parent: [S.hostName]
        };
        if (isVod) opts.video = S.videoId;
        else opts.channel = S.videoId;
        const raw = new TW.Player('mount', opts);
        let twState = PS.BUFFERING;
        raw.addEventListener(TW.Player.READY, () => {
          ready = true;
          applyVolume();
          if (!S.isSoleController) applyRoomPlayback();
        });
        raw.addEventListener(TW.Player.PLAY, () => {
          twState = PS.PLAYING;
          if (S.canControl && !applyingRemote) schedulePush();
        });
        raw.addEventListener(TW.Player.PAUSE, () => {
          twState = PS.PAUSED;
          if (S.canControl && !applyingRemote) schedulePush();
        });
        raw.addEventListener(TW.Player.ENDED, () => {
          twState = PS.ENDED;
          if (S.canControl && !applyingRemote) schedulePush();
        });
        player = {
          playVideo: () => raw.play(),
          pauseVideo: () => raw.pause(),
          seekTo: () => {},
          getCurrentTime: () => 0,
          getDuration: () => 0,
          getPlayerState: () => twState,
          getPlaybackRate: () => 1,
          setPlaybackRate: () => {},
          setVolume: (v) => raw.setVolume(Math.min(1, Math.max(0, v / 100))),
          mute: () => raw.setMuted(true),
          unMute: () => raw.setMuted(false),
          destroy: () => {}
        };
      });
      return;
    }

    loadYtApi().then((YT) => {
      const vid = YT_ID_RE.test(S.videoId || '') ? S.videoId : undefined;
      const pv = {
        autoplay: S.playing ? 1 : 0,
        controls: S.canControl ? 1 : 0,
        disablekb: S.canControl ? 0 : 1,
        start: Math.floor(videoSourcePosition(S)),
        rel: 0,
        modestbranding: 1,
        playsinline: 1,
        origin: 'https://' + S.hostName
      };
      if (S.playlistId) {
        pv.listType = 'playlist';
        pv.list = S.playlistId;
        if (typeof S.playlistIndex === 'number') pv.index = S.playlistIndex;
      }
      const cfg = {
        width: '100%',
        height: '100%',
        playerVars: pv,
        events: {
          onReady: () => {
            ready = true;
            applyVolume();
            if (S.playlistId && vid && typeof S.playlistIndex !== 'number' && player && player.getPlaylist) {
              const tryJump = () => {
                if (!player || !player.getPlaylist) return false;
                const q = player.getPlaylist() || [];
                if (!q.length) return false;
                const idx = q.indexOf(vid);
                if (idx >= 0 && player.getPlaylistIndex && player.getPlaylistIndex() !== idx) {
                  player.playVideoAt(idx);
                  if (!S.playing) player.pauseVideo();
                  lastSeekAt = Date.now();
                }
                return true;
              };
              if (!tryJump()) setTimeout(tryJump, 400);
            }
            if (!S.isSoleController) applyRoomPlayback();
          },
          onStateChange: (ev) => {
            if (!S.canControl || applyingRemote) return;
            if (ev.data === PS.PLAYING || ev.data === PS.PAUSED || ev.data === PS.ENDED || ev.data === PS.BUFFERING) {
              schedulePush();
            }
          },
          onPlaybackRateChange: () => {
            if (!S.canControl || applyingRemote) return;
            schedulePush();
          }
        }
      };
      if (vid) cfg.videoId = vid;
      player = new YT.Player('mount', cfg);
    });
  }

  setInterval(() => {
    if (!ready || !player || S.isSoleController || applyingRemote) return;
    if (Date.now() - lastSeekAt < SEEK_SETTLE_MS) return;
    const baseRate = S.playbackRate || 1;
    const live = isLiveBroadcast(player);
    if (!live && applyPlaylistIndex(player, S)) {
      lastSeekAt = Date.now();
      return;
    }
    if (!S.playing) {
      if (player.getPlayerState() === PS.PLAYING) player.pauseVideo();
      if (live) return;
      const cur = Number(player.getCurrentTime ? player.getCurrentTime() : 0) || 0;
      if (Math.abs(cur - (S.positionSeconds || 0)) > DRIFT_TOLERANCE_SECONDS) {
        player.seekTo(S.positionSeconds || 0, true);
        lastSeekAt = Date.now();
      }
      return;
    }
    if (player.getPlayerState() === PS.PAUSED) player.playVideo();
    if (live) {
      if (nudging) { player.setPlaybackRate && player.setPlaybackRate(baseRate); nudging = false; }
      return;
    }
    const target = videoSourcePosition(S);
    const cur = Number(player.getCurrentTime ? player.getCurrentTime() : 0) || 0;
    const drift = target - cur;
    const dist = Math.abs(drift);
    if (dist > DRIFT_SEEK_SECONDS) {
      if (nudging) { player.setPlaybackRate && player.setPlaybackRate(baseRate); nudging = false; }
      player.seekTo(target, true);
      lastSeekAt = Date.now();
      return;
    }
    if (dist > DRIFT_TOLERANCE_SECONDS) {
      const factor = drift > 0 ? (1 + DRIFT_NUDGE_FACTOR) : (1 - DRIFT_NUDGE_FACTOR);
      const wanted = Math.round(baseRate * factor * 100) / 100;
      if (player.getPlaybackRate && player.getPlaybackRate() !== wanted) player.setPlaybackRate && player.setPlaybackRate(wanted);
      nudging = true;
      return;
    }
    if (nudging && dist <= DRIFT_SETTLED_SECONDS) {
      player.setPlaybackRate && player.setPlaybackRate(baseRate);
      nudging = false;
    }
  }, DRIFT_CHECK_MS);

  setInterval(() => {
    if (!ready || !player || !S.canControl) return;
    if (player.getPlayerState && player.getPlayerState() !== PS.PLAYING) return;
    sendCurrentState();
  }, OWNER_HEARTBEAT_MS);

  if (window.chrome && window.chrome.webview) {
    window.chrome.webview.addEventListener('message', (ev) => {
      let msg = ev.data;
      if (typeof msg === 'string') { try { msg = JSON.parse(msg); } catch (_) { return; } }
      if (!msg || msg.type !== 'room-state') return;
      const prevCan = builtCanControl;
      Object.assign(S, msg);
      updateShield();
      if (S.kind !== 'kick' && !!S.canControl !== prevCan) {
        buildPlayer();
        return;
      }
      if (ready) applyVolume();
      applyRoomPlayback();
    });
    postOut({ type: 'ready' });
  }

  buildPlayer();
})();
</script></body></html>"#;

    template.replace("__INIT_JSON__", &init_json)
}

pub struct InAppEmbedPlayer {
    pub active_source_id: String,
    pub title: String,
    pub embed_url: String,
    pub fallback_url: String,
    pub status: String,
    #[cfg(target_os = "windows")]
    shared: Arc<Mutex<SharedWebViewState>>,
    #[cfg(target_os = "windows")]
    child_hwnd: isize,
    #[cfg(target_os = "windows")]
    last_fingerprint: Option<RoomStateFingerprint>,
    visible: bool,
    last_rect_px: [i32; 4],
    started_at: Instant,
}

impl InAppEmbedPlayer {
    pub fn open(req: &PendingEmbedWatch, server_clock_offset_ms: i64) -> Result<Self, String> {
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (req, server_clock_offset_ms);
            return Err("Embed WebView2 disponível apenas no Windows.".to_string());
        }

        #[cfg(target_os = "windows")]
        {
            let dll_path = find_embedded_webview2_dll().ok_or_else(|| {
                "Microsoft Edge WebView2 Runtime não encontrado no Windows.".to_string()
            })?;
            let host_raw = find_main_app_hwnd();
            if host_raw == 0 {
                return Err("Janela principal do Go Live Lite não encontrada.".to_string());
            }

            static EMBED_NONCE: AtomicU32 = AtomicU32::new(1);
            let nonce = EMBED_NONCE.fetch_add(1, Ordering::Relaxed);
            let (navigate_target, embed_url) = resolve_webview_navigate_target(
                &req.kind,
                &req.video_id,
                req.playlist_id.as_deref(),
                req.position_secs,
                nonce,
            );
            let fallback_url =
                build_fallback_watch_url(&req.kind, &req.video_id, req.position_secs);

            let virtual_host_folder = std::env::temp_dir().join("golive-lite-wv2-embed");
            let _ = std::fs::create_dir_all(&virtual_host_folder);
            let html = build_embed_player_html(req, server_clock_offset_ms);
            std::fs::write(virtual_host_folder.join("embed.html"), html.as_bytes())
                .map_err(|e| format!("Falha ao preparar HTML do embed: {e}"))?;

            let host = host_raw as HWND;
            let child_hwnd = unsafe {
                let host_style = GetWindowLongPtrW(host, GWL_STYLE) as u32;
                SetWindowLongPtrW(host, GWL_STYLE, (host_style | WS_CLIPCHILDREN) as isize);

                let h_inst = GetModuleHandleW(std::ptr::null());
                let cls = register_wv_host_class(h_inst);
                let title_w: Vec<u16> = "GoLiveWebView\0".encode_utf16().collect();
                CreateWindowExW(
                    0,
                    cls.as_ptr(),
                    title_w.as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                    0,
                    0,
                    320,
                    180,
                    host,
                    std::ptr::null_mut(),
                    h_inst as *mut c_void,
                    std::ptr::null(),
                )
            };
            if child_hwnd.is_null() {
                return Err("Falha ao criar janela filha do WebView2.".to_string());
            }

            let user_data_dir = std::env::temp_dir().join("golive-lite-wv2");
            let _ = std::fs::create_dir_all(&user_data_dir);

            let rate = if req.playback_rate > 0.1 { req.playback_rate } else { 1.0 };
            let initial_fp: RoomStateFingerprint = (
                req.playing,
                req.position_secs.max(0.0).to_bits(),
                rate.to_bits(),
                req.playlist_index,
                req.updated_at_ms,
                req.can_control,
                req.is_sole_controller,
                (req.volume.clamp(0.0, 1.0) * 100.0).round() as i32,
                req.muted,
                server_clock_offset_ms,
            );
            let shared = Arc::new(Mutex::new(SharedWebViewState {
                source_id: req.source_id.clone(),
                child_hwnd: child_hwnd as isize,
                navigate_url: navigate_target,
                virtual_host_folder,
                bounds_w: 320,
                bounds_h: 180,
                visible: true,
                closed: false,
                page_ready: false,
                pending_post_json: None,
                outgoing_states: Vec::new(),
                repaint_ctx: None,
                env_ptr: 0,
                controller_ptr: 0,
                webview_ptr: 0,
                status: "Carregando embed...".to_string(),
                error: None,
            }));

            let dll_w: Vec<u16> = dll_path
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let hmod = unsafe { LoadLibraryW(dll_w.as_ptr()) };
            if hmod == 0 {
                unsafe { let _ = DestroyWindow(child_hwnd); }
                return Err("Não foi possível carregar EmbeddedBrowserWebView.dll.".to_string());
            }

            let sym = unsafe {
                GetProcAddress(hmod, b"CreateWebViewEnvironmentWithOptionsInternal\0".as_ptr())
            };
            if sym.is_null() {
                unsafe { let _ = DestroyWindow(child_hwnd); }
                return Err(
                    "Símbolo CreateWebViewEnvironmentWithOptionsInternal não encontrado.".to_string(),
                );
            }

            type CreateEnvFn = unsafe extern "system" fn(
                u32,
                u32,
                *const u16,
                *mut c_void,
                *mut c_void,
            ) -> i32;
            let create_env: CreateEnvFn = unsafe { std::mem::transmute(sym) };

            let udf_w: Vec<u16> = user_data_dir
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let env_handler = Box::into_raw(Box::new(ComCallbackBox {
                vtbl: &HANDLER_VTBL,
                refs: AtomicU32::new(1),
                iid: IID_ENV_COMPLETED,
                shared: shared.clone(),
                is_env_cb: true,
            }));
            let hr = unsafe {
                create_env(
                    1,
                    0,
                    udf_w.as_ptr(),
                    std::ptr::null_mut(),
                    env_handler as *mut c_void,
                )
            };
            unsafe {
                com_release(env_handler as *mut c_void);
            }
            if hr < 0 {
                unsafe { let _ = DestroyWindow(child_hwnd); }
                return Err(format!(
                    "Falha ao inicializar WebView2 (HRESULT 0x{:08X}).",
                    hr as u32
                ));
            }

            Ok(Self {
                active_source_id: req.source_id.clone(),
                title: req.title.clone(),
                embed_url,
                fallback_url,
                status: "Carregando embed...".to_string(),
                shared,
                child_hwnd: child_hwnd as isize,
                last_fingerprint: Some(initial_fp),
                visible: true,
                last_rect_px: [0; 4],
                started_at: Instant::now(),
            })
        }
    }

    pub fn set_repaint_ctx(&self, ctx: &egui::Context) {
        #[cfg(target_os = "windows")]
        if let Ok(mut st) = self.shared.lock() {
            st.repaint_ctx = Some(ctx.clone());
        }
        #[cfg(not(target_os = "windows"))]
        let _ = ctx;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_room_state(
        &mut self,
        playing: bool,
        position_seconds: f64,
        playback_rate: f64,
        playlist_index: Option<u32>,
        updated_at_ms: u64,
        can_control: bool,
        is_sole_controller: bool,
        volume: f32,
        muted: bool,
        server_clock_offset_ms: i64,
    ) {
        #[cfg(target_os = "windows")]
        {
            let rate = if playback_rate > 0.1 { playback_rate } else { 1.0 };
            let vol = volume.clamp(0.0, 1.0);
            let fp: RoomStateFingerprint = (
                playing,
                position_seconds.max(0.0).to_bits(),
                rate.to_bits(),
                playlist_index,
                updated_at_ms,
                can_control,
                is_sole_controller,
                (vol * 100.0).round() as i32,
                muted,
                server_clock_offset_ms,
            );
            if self.last_fingerprint == Some(fp) {
                return;
            }
            self.last_fingerprint = Some(fp);

            let payload = encode_room_state_json(
                playing,
                position_seconds,
                rate,
                playlist_index,
                updated_at_ms,
                can_control,
                is_sole_controller,
                vol,
                muted,
                server_clock_offset_ms,
            );
            let wv_ready = if let Ok(mut st) = self.shared.lock() {
                if st.closed {
                    return;
                }
                if st.page_ready && st.webview_ptr != 0 {
                    Some(st.webview_ptr)
                } else {
                    st.pending_post_json = Some(payload);
                    None
                }
            } else {
                None
            };
            if let Some(wv) = wv_ready {
                let payload_again = encode_room_state_json(
                    playing,
                    position_seconds,
                    rate,
                    playlist_index,
                    updated_at_ms,
                    can_control,
                    is_sole_controller,
                    vol,
                    muted,
                    server_clock_offset_ms,
                );
                unsafe {
                    post_webview_json(wv, &payload_again);
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = (
            playing,
            position_seconds,
            playback_rate,
            playlist_index,
            updated_at_ms,
            can_control,
            is_sole_controller,
            volume,
            muted,
            server_clock_offset_ms,
        );
    }

    pub fn drain_outgoing_states(&mut self) -> Vec<EmbedOutgoingState> {
        #[cfg(target_os = "windows")]
        {
            if let Ok(mut st) = self.shared.lock() {
                return std::mem::take(&mut st.outgoing_states);
            }
        }
        Vec::new()
    }

    pub fn is_ready(&self) -> bool {
        self.status == "Embed ativo"
    }

    pub fn is_child_alive(&mut self) -> bool {
        #[cfg(target_os = "windows")]
        {
            if let Ok(st) = self.shared.lock() {
                self.status = st.status.clone();
                if st.error.is_some() {
                    return false;
                }
            }
            self.child_hwnd != 0 && unsafe { IsWindow(self.child_hwnd as HWND) } != 0
        }
        #[cfg(not(target_os = "windows"))]
        {
            false
        }
    }

    pub fn last_error(&self) -> Option<String> {
        #[cfg(target_os = "windows")]
        {
            self.shared.lock().ok().and_then(|s| s.error.clone())
        }
        #[cfg(not(target_os = "windows"))]
        {
            None
        }
    }

    pub fn sync_to_rect(&mut self, rect_px: [i32; 4], visible: bool) {
        #[cfg(target_os = "windows")]
        unsafe {
            let hwnd = self.child_hwnd as HWND;
            if hwnd.is_null() || IsWindow(hwnd) == 0 {
                return;
            }
            let [x, y, w, h] = [
                rect_px[0],
                rect_px[1],
                rect_px[2].max(64),
                rect_px[3].max(64),
            ];
            let rect_changed = self.last_rect_px != [x, y, w, h];
            let vis_changed = self.visible != visible;
            if vis_changed {
                self.visible = visible;
                ShowWindow(hwnd, if visible { SW_SHOWNA } else { SW_HIDE });
            }
            if rect_changed && visible {
                self.last_rect_px = [x, y, w, h];
                MoveWindow(hwnd, x, y, w, h, 1);
            }

            if let Ok(mut st) = self.shared.lock() {
                st.bounds_w = w;
                st.bounds_h = h;
                st.visible = visible;
                self.status = st.status.clone();
                if st.controller_ptr != 0 {
                    let ctrl = st.controller_ptr as *mut c_void;
                    if vis_changed {
                        let put_visible: unsafe extern "system" fn(*mut c_void, BOOL) -> i32 =
                            com_vtable_fn(ctrl, 4);
                        let _ = put_visible(ctrl, if visible { 1 } else { 0 });
                    }
                    if rect_changed && visible {
                        let put_bounds: unsafe extern "system" fn(*mut c_void, RECT) -> i32 =
                            com_vtable_fn(ctrl, 6);
                        let _ = put_bounds(
                            ctrl,
                            RECT {
                                left: 0,
                                top: 0,
                                right: w,
                                bottom: h,
                            },
                        );
                        let notify_pos: unsafe extern "system" fn(*mut c_void) -> i32 =
                            com_vtable_fn(ctrl, 23);
                        let _ = notify_pos(ctrl);
                    }
                } else if self.started_at.elapsed() > Duration::from_secs(8) && st.error.is_none() {
                    st.status = "Aguardando WebView2 concluir inicialização...".to_string();
                    self.status = st.status.clone();
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (rect_px, visible);
        }
    }

    pub fn close(&mut self) {
        #[cfg(target_os = "windows")]
        unsafe {
            if let Ok(mut st) = self.shared.lock() {
                st.closed = true;
                if st.controller_ptr != 0 {
                    let ctrl = st.controller_ptr as *mut c_void;
                    let close_fn: unsafe extern "system" fn(*mut c_void) -> i32 =
                        com_vtable_fn(ctrl, 24);
                    let _ = close_fn(ctrl);
                    com_release(ctrl);
                    st.controller_ptr = 0;
                }
                if st.webview_ptr != 0 {
                    com_release(st.webview_ptr as *mut c_void);
                    st.webview_ptr = 0;
                }
                if st.env_ptr != 0 {
                    com_release(st.env_ptr as *mut c_void);
                    st.env_ptr = 0;
                }
            }
            if self.child_hwnd != 0 {
                let _ = DestroyWindow(self.child_hwnd as HWND);
                self.child_hwnd = 0;
            }
        }
    }
}

impl Drop for InAppEmbedPlayer {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_embed_urls_for_all_platforms() {
        let yt = build_embed_iframe_url("youtube", "dQw4w9WgXcQ", None, 42.7, EMBED_VIRTUAL_HOST);
        assert!(yt.contains("https://www.youtube.com/embed/dQw4w9WgXcQ"));
        assert!(yt.contains("start=42"));
        assert!(yt.contains(&format!("origin=https://{EMBED_VIRTUAL_HOST}")));
        let (yt_nav, yt_iframe) =
            resolve_webview_navigate_target("youtube", "dQw4w9WgXcQ", None, 42.7, 7);
        assert_eq!(yt_nav, format!("https://{EMBED_VIRTUAL_HOST}/embed.html?v=7"));
        assert!(yt_iframe.contains("youtube.com/embed/dQw4w9WgXcQ"));

        let tw_ch = build_embed_iframe_url("twitch", "gaules", None, 0.0, EMBED_VIRTUAL_HOST);
        assert!(tw_ch.contains("player.twitch.tv/?channel=gaules"));
        assert!(tw_ch.contains(&format!("parent={EMBED_VIRTUAL_HOST}")));
        let (tw_nav, tw_iframe) =
            resolve_webview_navigate_target("twitch", "gaules", None, 0.0, 9);
        assert_eq!(tw_nav, format!("https://{EMBED_VIRTUAL_HOST}/embed.html?v=9"));
        assert!(tw_iframe.contains(&format!("parent={EMBED_VIRTUAL_HOST}")));

        let tw_vod = build_embed_iframe_url("twitch", "22334455", None, 0.0, EMBED_VIRTUAL_HOST);
        assert!(tw_vod.contains("player.twitch.tv/?video=22334455"));

        let kick = build_embed_iframe_url("kick", "xqc", None, 0.0, EMBED_VIRTUAL_HOST);
        assert!(kick.contains("https://player.kick.com/xqc"));
        let (kick_nav, kick_iframe) =
            resolve_webview_navigate_target("kick", "xqc", None, 0.0, 11);
        assert_eq!(kick_nav, format!("https://{EMBED_VIRTUAL_HOST}/embed.html?v=11"));
        assert!(kick_iframe.starts_with("https://player.kick.com/"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn locates_embedded_webview2_runtime_and_export() {
        let Some(dll) = find_embedded_webview2_dll() else {
            return;
        };
        let dll_w: Vec<u16> = dll
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let hmod = unsafe { LoadLibraryW(dll_w.as_ptr()) };
        assert!(hmod != 0, "LoadLibraryW falhou em {}", dll.display());
        let sym = unsafe {
            GetProcAddress(
                hmod,
                b"CreateWebViewEnvironmentWithOptionsInternal\0".as_ptr(),
            )
        };
        assert!(
            !sym.is_null(),
            "CreateWebViewEnvironmentWithOptionsInternal nao encontrado"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn creates_real_webview2_environment_and_controller() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, WS_OVERLAPPEDWINDOW,
        };
        let Some(dll) = find_embedded_webview2_dll() else {
            return;
        };
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
            let h_inst = GetModuleHandleW(std::ptr::null());
            let cls = register_wv_host_class(h_inst);
            let title_w: Vec<u16> = "GoLiveWVTest\0".encode_utf16().collect();
            let host = CreateWindowExW(
                0,
                cls.as_ptr(),
                title_w.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                320,
                200,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                h_inst as *mut c_void,
                std::ptr::null(),
            );
            assert!(!host.is_null());

            let dll_w: Vec<u16> = dll
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let hmod = LoadLibraryW(dll_w.as_ptr());
            let sym = GetProcAddress(
                hmod,
                b"CreateWebViewEnvironmentWithOptionsInternal\0".as_ptr(),
            );
            type CreateEnvFn = unsafe extern "system" fn(
                u32,
                u32,
                *const u16,
                *mut c_void,
                *mut c_void,
            ) -> i32;
            let create_env: CreateEnvFn = std::mem::transmute(sym);
            let udf = std::env::temp_dir().join("golive-lite-wv2-test");
            let _ = std::fs::create_dir_all(&udf);
            let udf_w: Vec<u16> = udf
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let shared = Arc::new(Mutex::new(SharedWebViewState {
                source_id: "test-src".to_string(),
                child_hwnd: host as isize,
                navigate_url: "about:blank".to_string(),
                virtual_host_folder: udf.clone(),
                bounds_w: 320,
                bounds_h: 200,
                visible: false,
                closed: false,
                page_ready: false,
                pending_post_json: None,
                outgoing_states: Vec::new(),
                repaint_ctx: None,
                env_ptr: 0,
                controller_ptr: 0,
                webview_ptr: 0,
                status: String::new(),
                error: None,
            }));
            let env_handler = Box::into_raw(Box::new(ComCallbackBox {
                vtbl: &HANDLER_VTBL,
                refs: AtomicU32::new(1),
                iid: IID_ENV_COMPLETED,
                shared: shared.clone(),
                is_env_cb: true,
            }));
            let hr = create_env(
                1,
                0,
                udf_w.as_ptr(),
                std::ptr::null_mut(),
                env_handler as *mut c_void,
            );
            com_release(env_handler as *mut c_void);
            assert!(hr >= 0, "create_env returned HRESULT 0x{:08X}", hr as u32);

            let deadline = Instant::now() + Duration::from_secs(5);
            let mut msg: MSG = std::mem::zeroed();
            while Instant::now() < deadline {
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if let Ok(st) = shared.lock() {
                    if st.webview_ptr != 0 || st.error.is_some() {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            if let Ok(mut st) = shared.lock() {
                assert!(st.error.is_none(), "WebView2 error: {:?}", st.error);
                assert!(st.controller_ptr != 0 && st.webview_ptr != 0, "WebView2 nao criou controller/webview: status={}", st.status);
                if st.controller_ptr != 0 {
                    let close_fn: unsafe extern "system" fn(*mut c_void) -> i32 =
                        com_vtable_fn(st.controller_ptr as *mut c_void, 24);
                    let _ = close_fn(st.controller_ptr as *mut c_void);
                    com_release(st.controller_ptr as *mut c_void);
                }
                if st.webview_ptr != 0 {
                    com_release(st.webview_ptr as *mut c_void);
                }
                if st.env_ptr != 0 {
                    com_release(st.env_ptr as *mut c_void);
                }
                st.closed = true;
            }
            let _ = DestroyWindow(host);
            let _ = std::fs::remove_dir_all(&udf);
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn webmessage_roundtrip_via_webview2() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE, WS_OVERLAPPEDWINDOW,
        };
        let Some(dll) = find_embedded_webview2_dll() else {
            return;
        };
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            );
            let h_inst = GetModuleHandleW(std::ptr::null());
            let cls = register_wv_host_class(h_inst);
            let title_w: Vec<u16> = "GoLiveWVMsgTest\0".encode_utf16().collect();
            let host = CreateWindowExW(
                0,
                cls.as_ptr(),
                title_w.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                320,
                200,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                h_inst as *mut c_void,
                std::ptr::null(),
            );
            assert!(!host.is_null());

            let dll_w: Vec<u16> = dll
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let hmod = LoadLibraryW(dll_w.as_ptr());
            let sym = GetProcAddress(
                hmod,
                b"CreateWebViewEnvironmentWithOptionsInternal\0".as_ptr(),
            );
            type CreateEnvFn = unsafe extern "system" fn(
                u32,
                u32,
                *const u16,
                *mut c_void,
                *mut c_void,
            ) -> i32;
            let create_env: CreateEnvFn = std::mem::transmute(sym);
            let udf = std::env::temp_dir().join("golive-lite-wv2-msg-test");
            let vh_dir = udf.join("vh");
            let _ = std::fs::create_dir_all(&vh_dir);
            let html = r#"<!doctype html><html><body><script>
            window.chrome.webview.addEventListener('message', (ev) => {
                const m = typeof ev.data === 'string' ? JSON.parse(ev.data) : ev.data;
                if (m && m.type === 'room-state') {
                    window.chrome.webview.postMessage({
                        type: 'state',
                        playing: !!m.playing,
                        positionSeconds: Number(m.positionSeconds || 0),
                        playbackRate: Number(m.playbackRate || 1),
                        playlistIndex: m.playlistIndex
                    });
                }
            });
            window.chrome.webview.postMessage({ type: 'ready' });
            </script></body></html>"#;
            std::fs::write(vh_dir.join("bridge.html"), html.as_bytes()).unwrap();

            let udf_w: Vec<u16> = udf
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let pending_json = encode_room_state_json(true, 12.5, 1.25, Some(2), 1000, true, true, 0.8, false, 0);
            let shared = Arc::new(Mutex::new(SharedWebViewState {
                source_id: "src-rt".to_string(),
                child_hwnd: host as isize,
                navigate_url: format!("https://{EMBED_VIRTUAL_HOST}/bridge.html"),
                virtual_host_folder: vh_dir.clone(),
                bounds_w: 320,
                bounds_h: 200,
                visible: false,
                closed: false,
                page_ready: false,
                pending_post_json: Some(pending_json),
                outgoing_states: Vec::new(),
                repaint_ctx: None,
                env_ptr: 0,
                controller_ptr: 0,
                webview_ptr: 0,
                status: String::new(),
                error: None,
            }));
            let env_handler = Box::into_raw(Box::new(ComCallbackBox {
                vtbl: &HANDLER_VTBL,
                refs: AtomicU32::new(1),
                iid: IID_ENV_COMPLETED,
                shared: shared.clone(),
                is_env_cb: true,
            }));
            let hr = create_env(1, 0, udf_w.as_ptr(), std::ptr::null_mut(), env_handler as *mut c_void);
            com_release(env_handler as *mut c_void);
            assert!(hr >= 0);

            let deadline = Instant::now() + Duration::from_secs(6);
            let mut msg: MSG = std::mem::zeroed();
            while Instant::now() < deadline {
                while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if let Ok(st) = shared.lock() {
                    if !st.outgoing_states.is_empty() || st.error.is_some() {
                        break;
                    }
                }
                std::thread::sleep(Duration::from_millis(15));
            }

            if let Ok(mut st) = shared.lock() {
                assert!(st.error.is_none(), "WebView2 error: {:?}", st.error);
                assert_eq!(st.outgoing_states.len(), 1, "Esperava eco de WebMessage via PostWebMessageAsJson/add_WebMessageReceived");
                let ev = &st.outgoing_states[0];
                assert_eq!(ev.source_id, "src-rt");
                assert!(ev.playing);
                assert!((ev.position_seconds - 12.5).abs() < 0.01);
                assert!((ev.playback_rate - 1.25).abs() < 0.01);
                assert_eq!(ev.playlist_index, Some(2));
                if st.controller_ptr != 0 {
                    let close_fn: unsafe extern "system" fn(*mut c_void) -> i32 =
                        com_vtable_fn(st.controller_ptr as *mut c_void, 24);
                    let _ = close_fn(st.controller_ptr as *mut c_void);
                    com_release(st.controller_ptr as *mut c_void);
                }
                if st.webview_ptr != 0 {
                    com_release(st.webview_ptr as *mut c_void);
                }
                if st.env_ptr != 0 {
                    com_release(st.env_ptr as *mut c_void);
                }
                st.closed = true;
            }
            let _ = DestroyWindow(host);
            let _ = std::fs::remove_dir_all(&udf);
        }
    }
}
