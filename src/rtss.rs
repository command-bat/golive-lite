//! RivaTuner Statistics Server (RTSS, o overlay do MSI Afterburner) engancha em todo programa
//! que desenha com OpenGL/Direct3D — o Go Live - Lite desenha com OpenGL — e poe o contador de
//! FPS em cima dele como se fosse um jogo. O jeito que o proprio RTSS oferece para excluir um
//! programa e um perfil `Profiles\<exe>.cfg` com `EnableHooking=0` (o "Application detection
//! level: None" da interface dele).
//!
//! A pasta fica em Program Files, entao gravar ali pede administrador: o setup (e o app, uma
//! vez so, para quem ja estava instalado) tenta gravar direto e, sem permissao, abre a si mesmo
//! elevado com `ELEVATED_FLAG`, que so grava o perfil e sai. Sem RTSS na maquina, nada acontece.
//!
//! Compartilhado pelo app (`src/main.rs`) e pelo setup (`installer/src/main.rs`, via `#[path]`).

#![allow(dead_code)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};

/// Argumento que faz o exe (app ou setup) so gravar o perfil, ja elevado, e sair.
pub const ELEVATED_FLAG: &str = "--rtss-exclude";
/// O executavel que o perfil exclui (o nome com que o setup instala o app).
pub const APP_EXE_NAME: &str = "golive-lite.exe";
const PROFILE_BODY: &str = "[Hooking]\r\nEnableHooking=0\r\n[OSD]\r\nEnableOSD=0\r\n";

const HKEY_LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
const KEY_READ: u32 = 0x20019;
const KEY_WOW64_32KEY: u32 = 0x0200;
const REG_SZ: u32 = 1;
const SEE_MASK_NOCLOSEPROCESS: u32 = 0x40;
const SW_HIDE: i32 = 0;

#[repr(C)]
struct ShellExecuteInfoW {
    cb_size: u32,
    f_mask: u32,
    hwnd: isize,
    lp_verb: *const u16,
    lp_file: *const u16,
    lp_parameters: *const u16,
    lp_directory: *const u16,
    n_show: i32,
    h_inst_app: isize,
    lp_id_list: *mut c_void,
    lp_class: *const u16,
    hkey_class: isize,
    dw_hot_key: u32,
    h_icon_or_monitor: isize,
    h_process: isize,
}

#[link(name = "advapi32")]
extern "system" {
    #[link_name = "RegOpenKeyExW"]
    fn rtss_reg_open(h_key: isize, sub_key: *const u16, options: u32, sam: u32, out: *mut isize) -> i32;
    #[link_name = "RegQueryValueExW"]
    fn rtss_reg_query(h_key: isize, name: *const u16, reserved: *mut u32, ty: *mut u32, data: *mut u8, len: *mut u32) -> i32;
    #[link_name = "RegCloseKey"]
    fn rtss_reg_close(h_key: isize) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    #[link_name = "ShellExecuteExW"]
    fn rtss_shell_execute_ex(info: *mut ShellExecuteInfoW) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    #[link_name = "WaitForSingleObject"]
    fn rtss_wait(handle: isize, ms: u32) -> u32;
    #[link_name = "CloseHandle"]
    fn rtss_close_handle(handle: isize) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn reg_string(root: isize, sub: &str, name: &str, sam: u32) -> Option<String> {
    let (sub_w, name_w) = (wide(sub), wide(name));
    unsafe {
        let mut key = 0isize;
        if rtss_reg_open(root, sub_w.as_ptr(), 0, sam, &mut key) != 0 {
            return None;
        }
        let mut buf = [0u16; 520];
        let mut len = (buf.len() * 2) as u32;
        let mut ty = 0u32;
        let rc = rtss_reg_query(key, name_w.as_ptr(), std::ptr::null_mut(), &mut ty, buf.as_mut_ptr() as *mut u8, &mut len);
        let _ = rtss_reg_close(key);
        if rc != 0 || ty != REG_SZ {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]);
        (!s.trim().is_empty()).then(|| s.trim().to_string())
    }
}

/// `...\RivaTuner Statistics Server\Profiles`, quando o RTSS esta instalado.
pub fn profiles_dir() -> Option<PathBuf> {
    let from_reg = reg_string(HKEY_LOCAL_MACHINE, "SOFTWARE\\Unwinder\\RTSS", "InstallDir", KEY_READ | KEY_WOW64_32KEY)
        .or_else(|| reg_string(HKEY_LOCAL_MACHINE, "SOFTWARE\\Unwinder\\RTSS", "InstallDir", KEY_READ))
        .or_else(|| reg_string(HKEY_CURRENT_USER, "Software\\Unwinder\\RTSS", "InstallDir", KEY_READ))
        .map(PathBuf::from);
    let default = std::env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join("RivaTuner Statistics Server"));
    [from_reg, default]
        .into_iter()
        .flatten()
        .map(|d| d.join("Profiles"))
        .find(|d| d.is_dir())
}

fn profile_path(dir: &Path) -> PathBuf {
    dir.join(format!("{}.cfg", APP_EXE_NAME))
}

/// O perfil ja existe e desliga o gancho?
fn is_excluded(dir: &Path) -> bool {
    std::fs::read_to_string(profile_path(dir))
        .map(|t| t.lines().any(|l| l.trim().eq_ignore_ascii_case("EnableHooking=0")))
        .unwrap_or(false)
}

/// Ha RTSS na maquina e o Go Live - Lite ainda nao esta excluido dele?
pub fn needs_profile() -> bool {
    profiles_dir().is_some_and(|d| !is_excluded(&d))
}

/// Grava o perfil (precisa de permissao de escrita na pasta do RTSS).
pub fn write_profile() -> std::io::Result<()> {
    let dir = profiles_dir().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "RTSS ausente"))?;
    if is_excluded(&dir) {
        return Ok(());
    }
    std::fs::write(profile_path(&dir), PROFILE_BODY)
}

/// O que o exe faz quando recebe `ELEVATED_FLAG`: grava e devolve o codigo de saida.
pub fn run_elevated_mode() -> i32 {
    match write_profile() {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

/// Exclui o app do RTSS: grava direto ou, sem permissao, abre `self_exe ELEVATED_FLAG` como
/// administrador (um pedido do UAC) e espera ate 2 minutos. `true` quando ficou excluido
/// (ou quando nao ha RTSS).
pub fn ensure_excluded(self_exe: &Path) -> bool {
    let Some(dir) = profiles_dir() else {
        return true;
    };
    if is_excluded(&dir) || std::fs::write(profile_path(&dir), PROFILE_BODY).is_ok() {
        return true;
    }
    let (verb, file, params) = (wide("runas"), wide(&self_exe.to_string_lossy()), wide(ELEVATED_FLAG));
    let mut info = ShellExecuteInfoW {
        cb_size: std::mem::size_of::<ShellExecuteInfoW>() as u32,
        f_mask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: 0,
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: params.as_ptr(),
        lp_directory: std::ptr::null(),
        n_show: SW_HIDE,
        h_inst_app: 0,
        lp_id_list: std::ptr::null_mut(),
        lp_class: std::ptr::null(),
        hkey_class: 0,
        dw_hot_key: 0,
        h_icon_or_monitor: 0,
        h_process: 0,
    };
    unsafe {
        // Recusar o UAC devolve 0 aqui: fica como esta, sem insistir.
        if rtss_shell_execute_ex(&mut info) == 0 {
            return false;
        }
        if info.h_process != 0 {
            let _ = rtss_wait(info.h_process, 120_000);
            let _ = rtss_close_handle(info.h_process);
        }
    }
    is_excluded(&dir)
}
