//! O seletor de arquivos do Windows (`GetOpenFileNameW`), sem dependencia nova: abre numa thread
//! propria (o dialogo e modal so para ela) e devolve os caminhos escolhidos.

use std::path::PathBuf;

#[cfg(target_os = "windows")]
#[repr(C)]
#[allow(non_snake_case)]
struct OpenFileNameW {
    lStructSize: u32,
    hwndOwner: isize,
    hInstance: isize,
    lpstrFilter: *const u16,
    lpstrCustomFilter: *mut u16,
    nMaxCustFilter: u32,
    nFilterIndex: u32,
    lpstrFile: *mut u16,
    nMaxFile: u32,
    lpstrFileTitle: *mut u16,
    nMaxFileTitle: u32,
    lpstrInitialDir: *const u16,
    lpstrTitle: *const u16,
    Flags: u32,
    nFileOffset: u16,
    nFileExtension: u16,
    lpstrDefExt: *const u16,
    lCustData: isize,
    lpfnHook: *const std::ffi::c_void,
    lpTemplateName: *const u16,
    pvReserved: *mut std::ffi::c_void,
    dwReserved: u32,
    FlagsEx: u32,
}

#[cfg(target_os = "windows")]
#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(ofn: *mut OpenFileNameW) -> i32;
}

const OFN_ALLOWMULTISELECT: u32 = 0x0000_0200;
const OFN_EXPLORER: u32 = 0x0008_0000;
const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
const OFN_NOCHANGEDIR: u32 = 0x0000_0008;

/// Abre o seletor (varios arquivos) e espera a escolha. Chame fora da thread da interface.
pub fn pick_files_blocking(title: &str) -> Vec<PathBuf> {
    pick_files_with_filter_blocking(title, "Todos os arquivos", "*.*")
}

/// Abre o seletor com filtro específico (`*.png;*.jpg...`) e opção de todos os arquivos.
pub fn pick_files_with_filter_blocking(
    title: &str,
    filter_label: &str,
    filter_pattern: &str,
) -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    unsafe {
        let mut buf = vec![0u16; 32 * 1024];
        let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let filter_str = if filter_pattern == "*.*" {
            format!("{filter_label}\0*.*\0\0")
        } else {
            format!("{filter_label}\0{filter_pattern}\0Todos os arquivos\0*.*\0\0")
        };
        let filter: Vec<u16> = filter_str.encode_utf16().collect();
        let mut ofn: OpenFileNameW = std::mem::zeroed();
        ofn.lStructSize = std::mem::size_of::<OpenFileNameW>() as u32;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = title_w.as_ptr();
        ofn.Flags = OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        if GetOpenFileNameW(&mut ofn) == 0 {
            return Vec::new();
        }
        // Um arquivo: o caminho inteiro. Varios: a pasta, depois os nomes, separados por \0.
        let parts: Vec<String> = buf
            .split(|&c| c == 0)
            .take_while(|s| !s.is_empty())
            .map(String::from_utf16_lossy)
            .collect();
        match parts.len() {
            0 => Vec::new(),
            1 => vec![PathBuf::from(&parts[0])],
            _ => parts[1..].iter().map(|n| PathBuf::from(&parts[0]).join(n)).collect(),
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, filter_label, filter_pattern);
        Vec::new()
    }
}
