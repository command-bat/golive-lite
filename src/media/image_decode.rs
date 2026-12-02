//! Native Windows WIC (Windows Imaging Component) image decoder.
//! Decodes PNG, JPEG, GIF, BMP, ICO, and WebP bytes to RGBA8 without external crates.

use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppBGRA,
    IWICBitmapFrameDecode, IWICBitmapSource, IWICColorContext, IWICImagingFactory,
    WICColorContextProfile, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_MULTITHREADED,
};
use windows::core::Interface;

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn enter() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // S_OK (0) or S_FALSE (1) require balanced CoUninitialize; RPC_E_CHANGED_MODE does not.
        Self {
            should_uninit: hr.0 == 0 || hr.0 == 1,
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe { CoUninitialize() };
        }
    }
}

/// Decodes encoded image bytes into RGBA8 pixels, scaling down to fit `(max_w, max_h)`.
pub fn decode_image_to_rgba(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    if bytes.is_empty() {
        return Err("imagem vazia".to_string());
    }
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("imagem excede 16 MB".to_string());
    }
    if is_svg_payload(bytes) {
        return try_decode_svg_to_rgba(bytes, max_width, max_height);
    }

    let _com = ComGuard::enter();

    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC CoCreateInstance falhou: {e}"))?;

        let stream = factory
            .CreateStream()
            .map_err(|e| format!("WIC CreateStream falhou: {e}"))?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|e| format!("WIC InitializeFromMemory falhou: {e}"))?;

        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("WIC CreateDecoderFromStream falhou: {e}"))?;
        let frame = decoder
            .GetFrame(0)
            .map_err(|e| format!("WIC GetFrame falhou: {e}"))?;

        let mut orig_w = 0u32;
        let mut orig_h = 0u32;
        frame
            .GetSize(&mut orig_w, &mut orig_h)
            .map_err(|e| format!("WIC GetSize falhou: {e}"))?;

        if orig_w == 0 || orig_h == 0 || orig_w > 8192 || orig_h > 8192 {
            return Err(format!("dimensoes de imagem invalidas: {orig_w}x{orig_h}"));
        }

        // Com perfil de cor embutido (fotos de celular em Display P3, JPEG em Adobe RGB...),
        // converte para sRGB como o navegador faz. Sem isso, a foto aparecia com o tom
        // totalmente diferente do site. Sem perfil (ou se a conversao falhar), segue como esta.
        let color_source: IWICBitmapSource = match to_srgb(&factory, &frame) {
            Some(src) => src,
            None => frame.cast().map_err(|e| format!("WIC cast frame falhou: {e}"))?,
        };

        let converter = factory
            .CreateFormatConverter()
            .map_err(|e| format!("WIC CreateFormatConverter falhou: {e}"))?;
        // Sempre para 32bppBGRA (o formato nativo do WIC, que todo decodificador e o conversor de
        // perfil de cor sabem gerar) e a troca B<->R e feita aqui embaixo. Pedir 32bppRGBA direto
        // falhava em parte das imagens (as que passam pelo perfil ICC): os canais nao eram
        // trocados e o azul virava laranja.
        converter
            .Initialize(
                &color_source,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| format!("WIC FormatConverter Initialize falhou: {e}"))?;

        let max_w = max_width.max(1);
        let max_h = max_height.max(1);
        let (target_w, target_h, source): (u32, u32, IWICBitmapSource) =
            if orig_w <= max_w && orig_h <= max_h {
                (
                    orig_w,
                    orig_h,
                    converter
                        .cast()
                        .map_err(|e| format!("WIC cast converter falhou: {e}"))?,
                )
            } else {
                let scale = (max_w as f64 / orig_w as f64).min(max_h as f64 / orig_h as f64);
                let tw = ((orig_w as f64 * scale).round() as u32).max(1);
                let th = ((orig_h as f64 * scale).round() as u32).max(1);
                let scaler = factory
                    .CreateBitmapScaler()
                    .map_err(|e| format!("WIC CreateBitmapScaler falhou: {e}"))?;
                scaler
                    .Initialize(&converter, tw, th, WICBitmapInterpolationModeFant)
                    .map_err(|e| format!("WIC BitmapScaler Initialize falhou: {e}"))?;
                (
                    tw,
                    th,
                    scaler
                        .cast()
                        .map_err(|e| format!("WIC cast scaler falhou: {e}"))?,
                )
            };

        let stride = target_w
            .checked_mul(4)
            .ok_or_else(|| "stride overflow".to_string())?;
        let total_bytes = (stride as usize)
            .checked_mul(target_h as usize)
            .ok_or_else(|| "buffer overflow".to_string())?;
        let mut rgba = vec![0u8; total_bytes];
        source
            .CopyPixels(std::ptr::null(), stride, &mut rgba)
            .map_err(|e| format!("WIC CopyPixels falhou: {e}"))?;
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
        }

        Ok((target_w, target_h, rgba))
    }
}

/// Decodifica multiplos quadros de um GIF (ou imagem multi-frame) para RGBA8 usando WIC nativo.
/// Retorna `Vec<(width, height, delay_ms, rgba)>`. Nao cria threads e limita quadros em RAM.
pub fn decode_gif_frames_rgba(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
    max_frames: usize,
) -> Result<Vec<(u32, u32, u16, Vec<u8>)>, String> {
    if bytes.is_empty() {
        return Err("imagem vazia".to_string());
    }
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("GIF excede 16 MB".to_string());
    }
    let _com = ComGuard::enter();
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("WIC CoCreateInstance falhou: {e}"))?;
        let stream = factory
            .CreateStream()
            .map_err(|e| format!("WIC CreateStream falhou: {e}"))?;
        stream
            .InitializeFromMemory(bytes)
            .map_err(|e| format!("WIC InitializeFromMemory falhou: {e}"))?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("WIC CreateDecoderFromStream falhou: {e}"))?;
        let count = decoder
            .GetFrameCount()
            .map_err(|e| format!("WIC GetFrameCount falhou: {e}"))?;
        let limit = (count as usize).min(max_frames.max(1));
        let mut frames = Vec::with_capacity(limit);
        let max_w = max_width.max(1);
        let max_h = max_height.max(1);

        for idx in 0..limit {
            let Ok(frame) = decoder.GetFrame(idx as u32) else {
                break;
            };
            let (mut ow, mut oh) = (0u32, 0u32);
            if frame.GetSize(&mut ow, &mut oh).is_err() || ow == 0 || oh == 0 || ow > 4096 || oh > 4096 {
                continue;
            }
            let Ok(color_src) = to_srgb(&factory, &frame)
                .map(Ok)
                .unwrap_or_else(|| frame.cast()) else { continue };
            let Ok(converter) = factory.CreateFormatConverter() else { continue };
            if converter
                .Initialize(
                    &color_src,
                    &GUID_WICPixelFormat32bppBGRA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .is_err()
            {
                continue;
            }
            let (tw, th, source): (u32, u32, IWICBitmapSource) = if ow <= max_w && oh <= max_h {
                let Ok(s) = converter.cast() else { continue };
                (ow, oh, s)
            } else {
                let scale = (max_w as f64 / ow as f64).min(max_h as f64 / oh as f64);
                let tw = ((ow as f64 * scale).round() as u32).max(1);
                let th = ((oh as f64 * scale).round() as u32).max(1);
                let Ok(scaler) = factory.CreateBitmapScaler() else { continue };
                if scaler
                    .Initialize(&converter, tw, th, WICBitmapInterpolationModeFant)
                    .is_err()
                {
                    continue;
                }
                let Ok(s) = scaler.cast() else { continue };
                (tw, th, s)
            };
            let stride = tw.saturating_mul(4);
            let mut rgba = vec![0u8; (stride as usize).saturating_mul(th as usize)];
            if source.CopyPixels(std::ptr::null(), stride, &mut rgba).is_err() {
                continue;
            }
            for px in rgba.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
            frames.push((tw, th, 80u16, rgba));
        }
        if frames.is_empty() {
            return Err("Nenhum quadro valido no GIF".to_string());
        }
        Ok(frames)
    }
}

/// Aplica o perfil ICC embutido no quadro, levando as cores para sRGB (saida 32bppBGRA).
/// `None` quando a imagem nao tem perfil ou o WIC nao conseguiu converter.
unsafe fn to_srgb(factory: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<IWICBitmapSource> {
    let mut count = 0u32;
    frame.GetColorContexts(&mut [], &mut count).ok()?;
    if count == 0 || count > 8 {
        return None;
    }
    let mut contexts: Vec<Option<IWICColorContext>> = Vec::with_capacity(count as usize);
    for _ in 0..count {
        contexts.push(Some(factory.CreateColorContext().ok()?));
    }
    let mut got = 0u32;
    frame.GetColorContexts(&mut contexts, &mut got).ok()?;
    let src_ctx = contexts.into_iter().take(got as usize).flatten().find(|c| {
        c.GetType().map(|t| t == WICColorContextProfile).unwrap_or(false)
    })?;
    let dst_ctx = factory.CreateColorContext().ok()?;
    dst_ctx.InitializeFromExifColorSpace(1).ok()?; // 1 = sRGB
    let transform = factory.CreateColorTransformer().ok()?;
    let source: IWICBitmapSource = frame.cast().ok()?;
    transform
        .Initialize(&source, &src_ctx, &dst_ctx, &GUID_WICPixelFormat32bppBGRA)
        .ok()?;
    transform.cast().ok()
}

/// Faz center-crop quadrado e aplica mascara circular suave (anti-aliased) nos pixels RGBA8,
/// garantindo que fotos de perfil nunca vazem fora de molduras redondas.
pub fn crop_and_mask_circle_rgba(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    if width == 0 || height == 0 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return (width, height, rgba.to_vec());
    }
    let side = width.min(height);
    let ox = (width - side) / 2;
    let oy = (height - side) / 2;
    let mut out = vec![0u8; (side as usize) * (side as usize) * 4];
    let center = (side as f32) * 0.5;
    let radius = (side as f32) * 0.5 - 0.35;
    let feather = 1.15_f32;

    for y in 0..side {
        let dy = (y as f32 + 0.5) - center;
        let sy = (oy + y) as usize;
        for x in 0..side {
            let dx = (x as f32 + 0.5) - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let si = (sy * width as usize + (ox + x) as usize) * 4;
            let di = (y as usize * side as usize + x as usize) * 4;
            if dist >= radius {
                out[di] = 0;
                out[di + 1] = 0;
                out[di + 2] = 0;
                out[di + 3] = 0;
            } else if dist > radius - feather {
                let cov = ((radius - dist) / feather).clamp(0.0, 1.0);
                out[di] = rgba[si];
                out[di + 1] = rgba[si + 1];
                out[di + 2] = rgba[si + 2];
                out[di + 3] = ((rgba[si + 3] as f32) * cov).round() as u8;
            } else {
                out[di] = rgba[si];
                out[di + 1] = rgba[si + 1];
                out[di + 2] = rgba[si + 2];
                out[di + 3] = rgba[si + 3];
            }
        }
    }
    (side, side, out)
}

/// Faz center-crop quadrado com cantos arredondados suaves (para avatares `#shape=square`).
pub fn crop_square_rgba(width: u32, height: u32, rgba: &[u8]) -> (u32, u32, Vec<u8>) {
    if width == 0 || height == 0 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return (width, height, rgba.to_vec());
    }
    let side = width.min(height);
    let ox = (width - side) / 2;
    let oy = (height - side) / 2;
    let mut out = vec![0u8; (side as usize) * (side as usize) * 4];
    for y in 0..side {
        let sy = (oy + y) as usize;
        for x in 0..side {
            let si = (sy * width as usize + (ox + x) as usize) * 4;
            let di = (y as usize * side as usize + x as usize) * 4;
            out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
        }
    }
    (side, side, out)
}

/// Redimensiona uma imagem RGBA8 com filtragem bilinear se exceder `max_dim`, mantendo proporcao.
pub fn downscale_rgba_if_needed(width: u32, height: u32, rgba: Vec<u8>, max_dim: u32) -> (u32, u32, Vec<u8>) {
    if width == 0 || height == 0 || (width <= max_dim && height <= max_dim) {
        return (width, height, rgba);
    }
    let scale = (max_dim as f32 / width as f32).min(max_dim as f32 / height as f32);
    let nw = ((width as f32 * scale).round() as u32).max(1);
    let nh = ((height as f32 * scale).round() as u32).max(1);
    let mut out = vec![0u8; (nw as usize) * (nh as usize) * 4];
    for dy in 0..nh {
        let sy0 = ((dy as usize) * (height as usize)) / (nh as usize);
        let sy1 = (((dy as usize + 1) * (height as usize)) / (nh as usize)).max(sy0 + 1).min(height as usize);
        for dx in 0..nw {
            let sx0 = ((dx as usize) * (width as usize)) / (nw as usize);
            let sx1 = (((dx as usize + 1) * (width as usize)) / (nw as usize)).max(sx0 + 1).min(width as usize);
            let mut r_sum = 0u32;
            let mut g_sum = 0u32;
            let mut b_sum = 0u32;
            let mut a_sum = 0u32;
            let mut count = 0u32;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let si = (sy * width as usize + sx) * 4;
                    if si + 3 < rgba.len() {
                        r_sum += rgba[si] as u32;
                        g_sum += rgba[si + 1] as u32;
                        b_sum += rgba[si + 2] as u32;
                        a_sum += rgba[si + 3] as u32;
                        count += 1;
                    }
                }
            }
            let di = (dy as usize * nw as usize + dx as usize) * 4;
            if count > 0 {
                out[di] = (r_sum / count) as u8;
                out[di + 1] = (g_sum / count) as u8;
                out[di + 2] = (b_sum / count) as u8;
                out[di + 3] = (a_sum / count) as u8;
            }
        }
    }
    (nw, nh, out)
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn write_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(tag);
    out.extend_from_slice(payload);
    let crc = crc32_ieee(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// Codifica RGBA8 em PNG valido sem dependencias externas (blocos zlib stored).
pub fn encode_rgba_to_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("dimensoes invalidas".to_string());
    }
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() < expected {
        return Err("buffer RGBA menor que esperado".to_string());
    }
    let row_len = (width as usize) * 4 + 1;
    let mut raw = Vec::with_capacity(row_len * height as usize);
    for y in 0..height as usize {
        raw.push(0); // filter type 0 (None)
        let s = y * (width as usize) * 4;
        raw.extend_from_slice(&rgba[s..s + (width as usize) * 4]);
    }

    // Wrap raw in a valid zlib stream using uncompressed DEFLATE blocks (<= 65535 B each)
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.push(0x78); // CMF: deflate 32K window
    zlib.push(0x01); // FLG: no preset dict, FCHECK satisfies (0x78*256 + 0x01) % 31 == 0
    let mut pos = 0usize;
    while pos < raw.len() {
        let rem = raw.len() - pos;
        let chunk_len = rem.min(65535);
        let is_final = pos + chunk_len >= raw.len();
        zlib.push(if is_final { 1 } else { 0 });
        let len16 = chunk_len as u16;
        zlib.extend_from_slice(&len16.to_le_bytes());
        zlib.extend_from_slice(&(!len16).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len;
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    Ok(png)
}

#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(hWndNewOwner: isize) -> i32;
    fn CloseClipboard() -> i32;
    fn GetClipboardData(uFormat: u32) -> isize;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn RegisterClipboardFormatW(lpszFormat: *const u16) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalLock(hMem: isize) -> *const u8;
    fn GlobalUnlock(hMem: isize) -> i32;
    fn GlobalSize(hMem: isize) -> usize;
}

#[link(name = "shell32")]
extern "system" {
    fn DragQueryFileW(hDrop: isize, iFile: u32, lpszFile: *mut u16, cch: u32) -> u32;
}

fn read_clipboard_bytes(format: u32) -> Option<Vec<u8>> {
    unsafe {
        if IsClipboardFormatAvailable(format) == 0 {
            return None;
        }
        let h_mem = GetClipboardData(format);
        if h_mem == 0 {
            return None;
        }
        let size = GlobalSize(h_mem);
        let ptr = GlobalLock(h_mem);
        if ptr.is_null() || size == 0 {
            if !ptr.is_null() {
                GlobalUnlock(h_mem);
            }
            return None;
        }
        let data = std::slice::from_raw_parts(ptr, size).to_vec();
        GlobalUnlock(h_mem);
        Some(data)
    }
}

fn open_clipboard_with_retry() -> bool {
    for attempt in 0..4 {
        if unsafe { OpenClipboard(0) } != 0 {
            return true;
        }
        if attempt < 3 {
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
    }
    false
}

/// Le caminhos de arquivos (`CF_HDROP`) da area de transferencia do Windows.
pub fn read_clipboard_hdrop_paths() -> Vec<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    const CF_HDROP: u32 = 15;
    let mut out = Vec::new();
    unsafe {
        if !open_clipboard_with_retry() {
            return out;
        }
        if IsClipboardFormatAvailable(CF_HDROP) != 0 {
            let h_drop = GetClipboardData(CF_HDROP);
            if h_drop != 0 {
                let count = DragQueryFileW(h_drop, u32::MAX, std::ptr::null_mut(), 0);
                for idx in 0..count.min(10) {
                    let len = DragQueryFileW(h_drop, idx, std::ptr::null_mut(), 0);
                    if len > 0 && len < 4096 {
                        let mut buf = vec![0u16; len as usize + 1];
                        let copied = DragQueryFileW(h_drop, idx, buf.as_mut_ptr(), len + 1);
                        if copied > 0 {
                            let p = std::path::PathBuf::from(std::ffi::OsString::from_wide(
                                &buf[..copied as usize],
                            ));
                            if p.is_file() {
                                out.push(p);
                            }
                        }
                    }
                }
            }
        }
        CloseClipboard();
    }
    out
}

/// Decodifica bytes de `CF_DIB` / `CF_DIBV5` do Windows via WIC construindo cabecalho BMP.
pub fn decode_dib_bytes_to_rgba(dib: &[u8], max_w: u32, max_h: u32) -> Option<(u32, u32, Vec<u8>)> {
    if dib.len() < 40 {
        return None;
    }
    let hdr_size = u32::from_le_bytes(dib[0..4].try_into().ok()?) as usize;
    if hdr_size < 40 || dib.len() < hdr_size {
        return None;
    }
    let width_i = i32::from_le_bytes(dib[4..8].try_into().ok()?);
    let height_i = i32::from_le_bytes(dib[8..12].try_into().ok()?);
    let bpp = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let comp = u32::from_le_bytes(dib[16..20].try_into().ok()?);
    if width_i <= 0 || height_i == 0 || width_i > 8192 || height_i.abs() > 8192 {
        return None;
    }
    let mut mask_extra = 0usize;
    if comp == 3 && hdr_size == 40 {
        mask_extra = 12;
    }
    let clr_used = u32::from_le_bytes(dib[32..36].try_into().ok()?) as usize;
    let palette_bytes = if bpp <= 8 {
        let entries = if clr_used > 0 { clr_used } else { 1usize << bpp };
        entries * 4
    } else {
        0
    };
    let pixel_off = 14 + hdr_size + mask_extra + palette_bytes;
    let file_size = 14 + dib.len();
    let mut bmp = Vec::with_capacity(file_size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(file_size as u32).to_le_bytes());
    bmp.extend_from_slice(&0u32.to_le_bytes());
    bmp.extend_from_slice(&(pixel_off as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    decode_image_to_rgba(&bmp, max_w, max_h).ok()
}

/// Le uma imagem da area de transferencia (`PNG`, `CF_DIB` ou `CF_DIBV5`) em RGBA8, limitando o maior lado a `max_side`.
pub fn read_clipboard_image_rgba_max(max_side: u32) -> Option<(u32, u32, Vec<u8>)> {
    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;
    const PNG_FMT_NAME: [u16; 4] = [b'P' as u16, b'N' as u16, b'G' as u16, 0];
    unsafe {
        if !open_clipboard_with_retry() {
            return None;
        }
        let png_fmt = RegisterClipboardFormatW(PNG_FMT_NAME.as_ptr());
        let png_bytes = if png_fmt != 0 {
            read_clipboard_bytes(png_fmt)
        } else {
            None
        };
        let dib_bytes = if png_bytes.is_none() {
            read_clipboard_bytes(CF_DIB).or_else(|| read_clipboard_bytes(CF_DIBV5))
        } else {
            None
        };
        CloseClipboard();

        if let Some(bytes) = png_bytes {
            if let Ok(decoded) = decode_image_to_rgba(&bytes, max_side, max_side) {
                return Some(decoded);
            }
        }
        if let Some(dib) = dib_bytes {
            return decode_dib_bytes_to_rgba(&dib, max_side, max_side);
        }
        None
    }
}

/// Le uma imagem da area de transferencia do Windows (`PNG`/`CF_DIB`) em RGBA8, redimensionando se > 640 px.
pub fn read_clipboard_image_rgba() -> Option<(u32, u32, Vec<u8>)> {
    read_clipboard_image_rgba_max(640)
}

fn is_svg_payload(bytes: &[u8]) -> bool {
    let mut s = bytes;
    if s.starts_with(&[0xEF, 0xBB, 0xBF]) {
        s = &s[3..];
    }
    let trimmed = s.iter().position(|&b| !b.is_ascii_whitespace()).map(|i| &s[i..]).unwrap_or(&[]);
    let head = String::from_utf8_lossy(&trimmed[..trimmed.len().min(256)]).to_ascii_lowercase();
    head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg"))
}

#[derive(Clone)]
struct SvgGrad {
    radial: bool,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    cx: f32,
    cy: f32,
    r: f32,
    stops: Vec<(f32, [f32; 4])>,
}

#[derive(Clone)]
enum SvgPaint {
    None,
    Solid([f32; 4]),
    Grad(String),
}

fn parse_svg_color(raw: &str) -> Option<[f32; 4]> {
    let t = raw.trim().to_ascii_lowercase();
    if t.is_empty() || t == "none" || t == "transparent" {
        return None;
    }
    if let Some(hex) = t.strip_prefix('#') {
        let hex = hex.trim();
        let (r, g, b, a) = match hex.len() {
            3 => (
                u8::from_str_radix(&hex[0..1], 16).ok()? * 17,
                u8::from_str_radix(&hex[1..2], 16).ok()? * 17,
                u8::from_str_radix(&hex[2..3], 16).ok()? * 17,
                255,
            ),
            6 => (
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
                255,
            ),
            8 => (
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
                u8::from_str_radix(&hex[6..8], 16).ok()?,
            ),
            _ => return None,
        };
        return Some([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a as f32 / 255.0]);
    }
    if let Some(inner) = t.strip_prefix("rgba(").and_then(|s| s.strip_suffix(')')) {
        let p: Vec<f32> = inner.split(',').filter_map(|x| x.trim().parse::<f32>().ok()).collect();
        if p.len() >= 4 {
            return Some([p[0] / 255.0, p[1] / 255.0, p[2] / 255.0, p[3].clamp(0.0, 1.0)]);
        }
    }
    if let Some(inner) = t.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let p: Vec<f32> = inner.split(',').filter_map(|x| x.trim().parse::<f32>().ok()).collect();
        if p.len() >= 3 {
            return Some([p[0] / 255.0, p[1] / 255.0, p[2] / 255.0, 1.0]);
        }
    }
    let named = match t.as_str() {
        "white" => [1.0, 1.0, 1.0, 1.0],
        "black" => [0.0, 0.0, 0.0, 1.0],
        "red" => [1.0, 0.0, 0.0, 1.0],
        "green" => [0.0, 0.8, 0.2, 1.0],
        "blue" => [0.0, 0.4, 1.0, 1.0],
        "yellow" | "gold" => [1.0, 0.84, 0.0, 1.0],
        "cyan" | "aqua" => [0.0, 1.0, 1.0, 1.0],
        "magenta" => [1.0, 0.0, 1.0, 1.0],
        "orange" => [1.0, 0.65, 0.0, 1.0],
        "purple" => [0.6, 0.2, 0.9, 1.0],
        "pink" => [1.0, 0.45, 0.75, 1.0],
        "silver" | "gray" | "grey" => [0.75, 0.75, 0.8, 1.0],
        _ => return None,
    };
    Some(named)
}

fn svg_attr<'a>(attrs: &'a [(&str, &str)], name: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| *v)
}

fn svg_f32(attrs: &[(&str, &str)], name: &str, default: f32) -> f32 {
    let Some(raw) = svg_attr(attrs, name) else {
        return default;
    };
    let s = raw.trim().trim_end_matches("px");
    if let Some(pct) = s.strip_suffix('%') {
        pct.trim().parse::<f32>().map(|v| v / 100.0).unwrap_or(default)
    } else {
        s.parse::<f32>().unwrap_or(default)
    }
}

fn parse_svg_paint(raw: Option<&str>, opacity: f32, default_solid: Option<[f32; 4]>) -> SvgPaint {
    let Some(r) = raw.map(str::trim) else {
        return match default_solid {
            Some(mut c) => {
                c[3] *= opacity;
                SvgPaint::Solid(c)
            }
            None => SvgPaint::None,
        };
    };
    if r.eq_ignore_ascii_case("none") {
        return SvgPaint::None;
    }
    if let Some(id) = r
        .strip_prefix("url(#")
        .and_then(|s| s.strip_suffix(')'))
        .map(str::trim)
    {
        return SvgPaint::Grad(id.to_string());
    }
    if let Some(mut c) = parse_svg_color(r) {
        c[3] *= opacity;
        SvgPaint::Solid(c)
    } else {
        SvgPaint::None
    }
}

fn sample_grad(g: &SvgGrad, nx: f32, ny: f32, opacity: f32) -> [f32; 4] {
    if g.stops.is_empty() {
        return [1.0, 1.0, 1.0, opacity];
    }
    let t = if g.radial {
        (((nx - g.cx).powi(2) + (ny - g.cy).powi(2)).sqrt() / g.r.max(0.01)).clamp(0.0, 1.0)
    } else {
        let dx = g.x2 - g.x1;
        let dy = g.y2 - g.y1;
        let len2 = (dx * dx + dy * dy).max(1e-4);
        (((nx - g.x1) * dx + (ny - g.y1) * dy) / len2).clamp(0.0, 1.0)
    };
    let mut prev = g.stops[0];
    if t <= prev.0 {
        return [prev.1[0], prev.1[1], prev.1[2], prev.1[3] * opacity];
    }
    for &st in &g.stops[1..] {
        if t <= st.0 {
            let k = ((t - prev.0) / (st.0 - prev.0).max(1e-5)).clamp(0.0, 1.0);
            return [
                prev.1[0] + (st.1[0] - prev.1[0]) * k,
                prev.1[1] + (st.1[1] - prev.1[1]) * k,
                prev.1[2] + (st.1[2] - prev.1[2]) * k,
                (prev.1[3] + (st.1[3] - prev.1[3]) * k) * opacity,
            ];
        }
        prev = st;
    }
    [prev.1[0], prev.1[1], prev.1[2], prev.1[3] * opacity]
}

fn blend_rgba(buf: &mut [u8], w: u32, x: u32, y: u32, src: [f32; 4], cov: f32) {
    let sa = (src[3] * cov).clamp(0.0, 1.0);
    if sa <= 0.002 {
        return;
    }
    let idx = ((y * w + x) * 4) as usize;
    let dr = buf[idx] as f32 / 255.0;
    let dg = buf[idx + 1] as f32 / 255.0;
    let db = buf[idx + 2] as f32 / 255.0;
    let da = buf[idx + 3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 1e-4 {
        return;
    }
    let r = (src[0] * sa + dr * da * (1.0 - sa)) / out_a;
    let g = (src[1] * sa + dg * da * (1.0 - sa)) / out_a;
    let b = (src[2] * sa + db * da * (1.0 - sa)) / out_a;
    buf[idx] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[idx + 1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[idx + 2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
    buf[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
}

fn eval_paint(paint: &SvgPaint, grads: &std::collections::HashMap<String, SvgGrad>, nx: f32, ny: f32, opacity: f32) -> [f32; 4] {
    match paint {
        SvgPaint::None => [0.0, 0.0, 0.0, 0.0],
        SvgPaint::Solid(c) => *c,
        SvgPaint::Grad(id) => grads
            .get(id)
            .map(|g| sample_grad(g, nx, ny, opacity))
            .unwrap_or([1.0, 1.0, 1.0, opacity]),
    }
}

fn dist_point_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let l2 = dx * dx + dy * dy;
    if l2 <= 1e-8 {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0);
    let qx = ax + t * dx;
    let qy = ay + t * dy;
    ((px - qx).powi(2) + (py - qy).powi(2)).sqrt()
}

fn point_in_poly(px: f32, py: f32, pts: &[(f32, f32)]) -> bool {
    if pts.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = pts.len() - 1;
    for i in 0..pts.len() {
        let (xi, yi) = pts[i];
        let (xj, yj) = pts[j];
        let intersect = ((yi > py) != (yj > py)) && (px < (xj - xi) * (py - yi) / ((yj - yi) + 1e-9) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn parse_svg_path_subpaths(d: &str) -> Vec<(Vec<(f32, f32)>, bool)> {
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in d.chars() {
        if ch.is_ascii_alphabetic() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            tokens.push(ch.to_string());
        } else if ch == ',' || ch.is_ascii_whitespace() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else if ch == '-' && !cur.is_empty() && !cur.ends_with(['e', 'E']) {
            tokens.push(std::mem::take(&mut cur));
            cur.push(ch);
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }

    let mut out = Vec::new();
    let mut pts: Vec<(f32, f32)> = Vec::new();
    let mut closed = false;
    let mut cx = 0.0f32;
    let mut cy = 0.0f32;
    let mut sx = 0.0f32;
    let mut sy = 0.0f32;
    let mut i = 0usize;
    let mut cmd = '\0';
    let next_f = |toks: &[String], idx: &mut usize| -> Option<f32> {
        while *idx < toks.len() {
            if toks[*idx].chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                return None;
            }
            if let Ok(v) = toks[*idx].parse::<f32>() {
                *idx += 1;
                return Some(v);
            }
            *idx += 1;
        }
        None
    };

    while i < tokens.len() {
        if let Some(c) = tokens[i].chars().next().filter(|c| c.is_ascii_alphabetic() && tokens[i].len() == 1) {
            cmd = c;
            i += 1;
            if cmd == 'Z' || cmd == 'z' {
                closed = true;
                if !pts.is_empty() {
                    out.push((std::mem::take(&mut pts), true));
                }
                cx = sx;
                cy = sy;
                continue;
            }
        }
        match cmd {
            'M' | 'm' => {
                let Some(x) = next_f(&tokens, &mut i) else { break };
                let Some(y) = next_f(&tokens, &mut i) else { break };
                if !pts.is_empty() {
                    out.push((std::mem::take(&mut pts), std::mem::take(&mut closed)));
                }
                cx = if cmd == 'm' { cx + x } else { x };
                cy = if cmd == 'm' { cy + y } else { y };
                sx = cx;
                sy = cy;
                pts.push((cx, cy));
                cmd = if cmd == 'm' { 'l' } else { 'L' };
            }
            'L' | 'l' => {
                let Some(x) = next_f(&tokens, &mut i) else { break };
                let Some(y) = next_f(&tokens, &mut i) else { break };
                cx = if cmd == 'l' { cx + x } else { x };
                cy = if cmd == 'l' { cy + y } else { y };
                pts.push((cx, cy));
            }
            'H' | 'h' => {
                let Some(x) = next_f(&tokens, &mut i) else { break };
                cx = if cmd == 'h' { cx + x } else { x };
                pts.push((cx, cy));
            }
            'V' | 'v' => {
                let Some(y) = next_f(&tokens, &mut i) else { break };
                cy = if cmd == 'v' { cy + y } else { y };
                pts.push((cx, cy));
            }
            'Q' | 'q' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                ) else {
                    break;
                };
                let (ax1, ay1, ax2, ay2) = if cmd == 'q' {
                    (cx + x1, cy + y1, cx + x2, cy + y2)
                } else {
                    (x1, y1, x2, y2)
                };
                for s in 1..=8 {
                    let t = s as f32 / 8.0;
                    let mt = 1.0 - t;
                    let px = mt * mt * cx + 2.0 * mt * t * ax1 + t * t * ax2;
                    let py = mt * mt * cy + 2.0 * mt * t * ay1 + t * t * ay2;
                    pts.push((px, py));
                }
                cx = ax2;
                cy = ay2;
            }
            'C' | 'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x3), Some(y3)) = (
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                ) else {
                    break;
                };
                let (ax1, ay1, ax2, ay2, ax3, ay3) = if cmd == 'c' {
                    (cx + x1, cy + y1, cx + x2, cy + y2, cx + x3, cy + y3)
                } else {
                    (x1, y1, x2, y2, x3, y3)
                };
                for s in 1..=10 {
                    let t = s as f32 / 10.0;
                    let mt = 1.0 - t;
                    let px = mt * mt * mt * cx + 3.0 * mt * mt * t * ax1 + 3.0 * mt * t * t * ax2 + t * t * t * ax3;
                    let py = mt * mt * mt * cy + 3.0 * mt * mt * t * ay1 + 3.0 * mt * t * t * ay2 + t * t * t * ay3;
                    pts.push((px, py));
                }
                cx = ax3;
                cy = ay3;
            }
            'A' | 'a' => {
                let (Some(_rx), Some(_ry), Some(_rot), Some(_la), Some(_sw), Some(x), Some(y)) = (
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                    next_f(&tokens, &mut i),
                ) else {
                    break;
                };
                cx = if cmd == 'a' { cx + x } else { x };
                cy = if cmd == 'a' { cy + y } else { y };
                pts.push((cx, cy));
            }
            _ => {
                i += 1;
            }
        }
    }
    if !pts.is_empty() {
        out.push((pts, closed));
    }
    out
}

fn try_decode_svg_to_rgba(
    bytes: &[u8],
    max_width: u32,
    max_height: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    let text = String::from_utf8_lossy(bytes);
    let mut tags: Vec<(String, Vec<(String, String)>)> = Vec::new();
    let mut rest = text.as_ref();
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt + 1..];
        if rest.starts_with('!') || rest.starts_with('?') {
            if let Some(gt) = rest.find('>') {
                rest = &rest[gt + 1..];
            } else {
                break;
            }
            continue;
        }
        let Some(gt) = rest.find('>') else { break };
        let inner = rest[..gt].trim().trim_end_matches('/').trim();
        rest = &rest[gt + 1..];
        if inner.starts_with('/') {
            continue;
        }
        let mut chars = inner.char_indices().peekable();
        let mut tag_end = inner.len();
        while let Some((idx, ch)) = chars.next() {
            if ch.is_ascii_whitespace() {
                tag_end = idx;
                break;
            }
        }
        let tag_name = inner[..tag_end].to_ascii_lowercase();
        let mut attrs = Vec::new();
        let mut attr_s = inner[tag_end..].trim();
        while !attr_s.is_empty() {
            let Some(eq) = attr_s.find('=') else { break };
            let key = attr_s[..eq].trim().to_string();
            let after = attr_s[eq + 1..].trim_start();
            let quote = after.chars().next().unwrap_or('"');
            if quote != '"' && quote != '\'' {
                break;
            }
            let after_q = &after[1..];
            let Some(close_q) = after_q.find(quote) else { break };
            attrs.push((key, after_q[..close_q].to_string()));
            attr_s = after_q[close_q + 1..].trim_start();
        }
        tags.push((tag_name, attrs));
    }

    let (mut vx, mut vy, mut vw, mut vh) = (0.0f32, 0.0f32, 100.0f32, 100.0f32);
    if let Some((_, svg_attrs)) = tags.iter().find(|(n, _)| n == "svg") {
        let refs: Vec<(&str, &str)> = svg_attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        if let Some(vb) = svg_attr(&refs, "viewBox") {
            let nums: Vec<f32> = vb
                .split(|c: char| c == ',' || c.is_ascii_whitespace())
                .filter_map(|s| s.trim().parse::<f32>().ok())
                .collect();
            if nums.len() == 4 && nums[2] > 0.0 && nums[3] > 0.0 {
                vx = nums[0];
                vy = nums[1];
                vw = nums[2];
                vh = nums[3];
            }
        } else {
            vw = svg_f32(&refs, "width", 100.0).max(1.0);
            vh = svg_f32(&refs, "height", 100.0).max(1.0);
        }
    }

    let side_cap = max_width.min(max_height).clamp(32, 256);
    let aspect = (vw / vh).clamp(0.25, 4.0);
    let (out_w, out_h) = if aspect >= 1.0 {
        (side_cap, ((side_cap as f32 / aspect).round() as u32).max(1))
    } else {
        (((side_cap as f32 * aspect).round() as u32).max(1), side_cap)
    };
    let mut buf = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
    let scale_x = out_w as f32 / vw;
    let scale_y = out_h as f32 / vh;
    let px_scale = (scale_x + scale_y) * 0.5;

    let mut grads: std::collections::HashMap<String, SvgGrad> = std::collections::HashMap::new();
    let mut cur_grad: Option<(String, SvgGrad)> = None;
    for (name, attrs) in &tags {
        let refs: Vec<(&str, &str)> = attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        if name == "lineargradient" || name == "radialgradient" {
            if let Some((gid, g)) = cur_grad.take() {
                grads.insert(gid, g);
            }
            if let Some(id) = svg_attr(&refs, "id") {
                cur_grad = Some((
                    id.to_string(),
                    SvgGrad {
                        radial: name == "radialgradient",
                        x1: svg_f32(&refs, "x1", 0.0),
                        y1: svg_f32(&refs, "y1", 0.0),
                        x2: svg_f32(&refs, "x2", 1.0),
                        y2: svg_f32(&refs, "y2", 0.0),
                        cx: svg_f32(&refs, "cx", 0.5),
                        cy: svg_f32(&refs, "cy", 0.5),
                        r: svg_f32(&refs, "r", 0.5),
                        stops: Vec::new(),
                    },
                ));
            }
        } else if name == "stop" {
            if let Some((_, ref mut g)) = cur_grad {
                let off = svg_f32(&refs, "offset", 0.0).clamp(0.0, 1.0);
                let op = svg_f32(&refs, "stop-opacity", 1.0).clamp(0.0, 1.0);
                if let Some(mut c) = svg_attr(&refs, "stop-color").and_then(parse_svg_color) {
                    c[3] *= op;
                    g.stops.push((off, c));
                }
            }
        }
    }
    if let Some((gid, g)) = cur_grad.take() {
        grads.insert(gid, g);
    }

    for (name, attrs) in &tags {
        let refs: Vec<(&str, &str)> = attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        let opacity = svg_f32(&refs, "opacity", 1.0).clamp(0.0, 1.0);
        let fill_op = opacity * svg_f32(&refs, "fill-opacity", 1.0).clamp(0.0, 1.0);
        let stroke_op = opacity * svg_f32(&refs, "stroke-opacity", 1.0).clamp(0.0, 1.0);
        let fill = parse_svg_paint(svg_attr(&refs, "fill"), fill_op, None);
        let stroke = parse_svg_paint(svg_attr(&refs, "stroke"), stroke_op, None);
        let stroke_w = svg_f32(&refs, "stroke-width", 1.0) * px_scale;
        let half_sw = stroke_w * 0.5;

        let map_pt = |x: f32, y: f32| -> (f32, f32) { ((x - vx) * scale_x, (y - vy) * scale_y) };

        match name.as_str() {
            "circle" => {
                let (cx, cy) = map_pt(svg_f32(&refs, "cx", 0.0), svg_f32(&refs, "cy", 0.0));
                let r = svg_f32(&refs, "r", 0.0) * px_scale;
                for py in 0..out_h {
                    for px in 0..out_w {
                        let d = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
                        let nx = (px as f32 + 0.5) / out_w as f32;
                        let ny = (py as f32 + 0.5) / out_h as f32;
                        if !matches!(fill, SvgPaint::None) && d <= r + 0.75 {
                            let cov = (r + 0.5 - d).clamp(0.0, 1.0);
                            blend_rgba(&mut buf, out_w, px, py, eval_paint(&fill, &grads, nx, ny, fill_op), cov);
                        }
                        if !matches!(stroke, SvgPaint::None) {
                            let ring_d = (d - r).abs();
                            if ring_d <= half_sw + 0.75 {
                                let cov = (half_sw + 0.5 - ring_d).clamp(0.0, 1.0);
                                blend_rgba(&mut buf, out_w, px, py, eval_paint(&stroke, &grads, nx, ny, stroke_op), cov);
                            }
                        }
                    }
                }
            }
            "ellipse" => {
                let (cx, cy) = map_pt(svg_f32(&refs, "cx", 0.0), svg_f32(&refs, "cy", 0.0));
                let rx = (svg_f32(&refs, "rx", 0.0) * scale_x).max(0.5);
                let ry = (svg_f32(&refs, "ry", 0.0) * scale_y).max(0.5);
                let rm = (rx + ry) * 0.5;
                for py in 0..out_h {
                    for px in 0..out_w {
                        let nd = (((px as f32 + 0.5 - cx) / rx).powi(2) + ((py as f32 + 0.5 - cy) / ry).powi(2)).sqrt();
                        let approx_d = (nd - 1.0) * rm;
                        let nx = (px as f32 + 0.5) / out_w as f32;
                        let ny = (py as f32 + 0.5) / out_h as f32;
                        if !matches!(fill, SvgPaint::None) && approx_d <= 0.75 {
                            blend_rgba(&mut buf, out_w, px, py, eval_paint(&fill, &grads, nx, ny, fill_op), (0.5 - approx_d).clamp(0.0, 1.0));
                        }
                        if !matches!(stroke, SvgPaint::None) && approx_d.abs() <= half_sw + 0.75 {
                            blend_rgba(&mut buf, out_w, px, py, eval_paint(&stroke, &grads, nx, ny, stroke_op), (half_sw + 0.5 - approx_d.abs()).clamp(0.0, 1.0));
                        }
                    }
                }
            }
            "rect" => {
                let (rx0, ry0) = map_pt(svg_f32(&refs, "x", 0.0), svg_f32(&refs, "y", 0.0));
                let rw = svg_f32(&refs, "width", 0.0) * scale_x;
                let rh = svg_f32(&refs, "height", 0.0) * scale_y;
                let rad = (svg_f32(&refs, "rx", 0.0) * px_scale).min(rw * 0.5).min(rh * 0.5);
                let hxw = rw * 0.5;
                let hyh = rh * 0.5;
                let rcx = rx0 + hxw;
                let rcy = ry0 + hyh;
                for py in 0..out_h {
                    for px in 0..out_w {
                        let qx = (px as f32 + 0.5 - rcx).abs() - (hxw - rad);
                        let qy = (py as f32 + 0.5 - rcy).abs() - (hyh - rad);
                        let sdf = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rad;
                        let nx = (px as f32 + 0.5) / out_w as f32;
                        let ny = (py as f32 + 0.5) / out_h as f32;
                        if !matches!(fill, SvgPaint::None) && sdf <= 0.75 {
                            blend_rgba(&mut buf, out_w, px, py, eval_paint(&fill, &grads, nx, ny, fill_op), (0.5 - sdf).clamp(0.0, 1.0));
                        }
                        if !matches!(stroke, SvgPaint::None) && sdf.abs() <= half_sw + 0.75 {
                            blend_rgba(&mut buf, out_w, px, py, eval_paint(&stroke, &grads, nx, ny, stroke_op), (half_sw + 0.5 - sdf.abs()).clamp(0.0, 1.0));
                        }
                    }
                }
            }
            "line" => {
                let (x1, y1) = map_pt(svg_f32(&refs, "x1", 0.0), svg_f32(&refs, "y1", 0.0));
                let (x2, y2) = map_pt(svg_f32(&refs, "x2", 0.0), svg_f32(&refs, "y2", 0.0));
                if !matches!(stroke, SvgPaint::None) {
                    for py in 0..out_h {
                        for px in 0..out_w {
                            let d = dist_point_seg(px as f32 + 0.5, py as f32 + 0.5, x1, y1, x2, y2);
                            if d <= half_sw + 0.75 {
                                let nx = (px as f32 + 0.5) / out_w as f32;
                                let ny = (py as f32 + 0.5) / out_h as f32;
                                blend_rgba(&mut buf, out_w, px, py, eval_paint(&stroke, &grads, nx, ny, stroke_op), (half_sw + 0.5 - d).clamp(0.0, 1.0));
                            }
                        }
                    }
                }
            }
            "polygon" | "polyline" => {
                let closed = name == "polygon";
                let nums: Vec<f32> = svg_attr(&refs, "points")
                    .unwrap_or_default()
                    .split(|c: char| c == ',' || c.is_ascii_whitespace())
                    .filter_map(|s| s.trim().parse::<f32>().ok())
                    .collect();
                let pts: Vec<(f32, f32)> = nums.chunks_exact(2).map(|c| map_pt(c[0], c[1])).collect();
                if pts.len() >= 2 {
                    raster_poly(&mut buf, out_w, out_h, &pts, closed, &fill, &stroke, half_sw, &grads, fill_op, stroke_op);
                }
            }
            "path" => {
                if let Some(d_str) = svg_attr(&refs, "d") {
                    for (sub, closed) in parse_svg_path_subpaths(d_str) {
                        let mapped: Vec<(f32, f32)> = sub.into_iter().map(|(x, y)| map_pt(x, y)).collect();
                        if mapped.len() >= 2 {
                            raster_poly(&mut buf, out_w, out_h, &mapped, closed, &fill, &stroke, half_sw, &grads, fill_op, stroke_op);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok((out_w, out_h, buf))
}

#[allow(clippy::too_many_arguments)]
fn raster_poly(
    buf: &mut [u8],
    out_w: u32,
    out_h: u32,
    pts: &[(f32, f32)],
    closed: bool,
    fill: &SvgPaint,
    stroke: &SvgPaint,
    half_sw: f32,
    grads: &std::collections::HashMap<String, SvgGrad>,
    fill_op: f32,
    stroke_op: f32,
) {
    let do_fill = closed && !matches!(fill, SvgPaint::None);
    let do_stroke = !matches!(stroke, SvgPaint::None);
    if !do_fill && !do_stroke {
        return;
    }
    let edge_count = if closed { pts.len() } else { pts.len().saturating_sub(1) };
    for py in 0..out_h {
        let fy = py as f32 + 0.5;
        for px in 0..out_w {
            let fx = px as f32 + 0.5;
            let nx = fx / out_w as f32;
            let ny = fy / out_h as f32;
            if do_fill && point_in_poly(fx, fy, pts) {
                blend_rgba(buf, out_w, px, py, eval_paint(fill, grads, nx, ny, fill_op), 1.0);
            }
            if do_stroke {
                let mut min_d = f32::MAX;
                for idx in 0..edge_count {
                    let a = pts[idx];
                    let b = pts[(idx + 1) % pts.len()];
                    min_d = min_d.min(dist_point_seg(fx, fy, a.0, a.1, b.0, b.1));
                }
                if min_d <= half_sw + 0.75 {
                    blend_rgba(buf, out_w, px, py, eval_paint(stroke, grads, nx, ny, stroke_op), (half_sw + 0.5 - min_d).clamp(0.0, 1.0));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{crop_and_mask_circle_rgba, decode_image_to_rgba, encode_rgba_to_png};

    #[test]
    fn decodes_svg_decoration_to_rgba() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
            <defs><linearGradient id="g" x1="0%" y1="0%" x2="100%" y2="100%">
                <stop offset="0%" stop-color="#10b981"/>
                <stop offset="100%" stop-color="#6366f1"/>
            </linearGradient></defs>
            <circle cx="50" cy="50" r="44" fill="none" stroke="url(#g)" stroke-width="6"/>
        </svg>"##;
        let (w, h, rgba) = decode_image_to_rgba(svg, 96, 96).expect("SVG rasterize");
        assert_eq!((w, h), (96, 96));
        assert_eq!(rgba.len(), 96 * 96 * 4);
        assert_eq!(rgba[((48 * 96 + 48) * 4) + 3], 0);
        let ring = ((48 * 96 + 6) * 4) + 3;
        assert!(rgba[ring] > 100, "ring stroke should be opaque");
    }

    #[test]
    fn test_crop_and_mask_circle_rgba_clears_corners() {
        let (w, h) = (32u32, 24u32);
        let rgba = vec![255u8; (w * h * 4) as usize];
        let (cw, ch, out) = crop_and_mask_circle_rgba(w, h, &rgba);
        assert_eq!((cw, ch), (24, 24));
        // Cantos completamente transparentes (nao vazam fora da moldura redonda)
        assert_eq!(out[3], 0);
        assert_eq!(out[((24 - 1) * 4) + 3], 0);
        assert_eq!(out[((23 * 24) * 4) + 3], 0);
        // Centro preservado opaco
        let mid = ((12 * 24 + 12) * 4) + 3;
        assert_eq!(out[mid], 255);
    }

    #[test]
    fn test_wic_decodes_minimal_bmp_to_rgba() {
        // 2x2 uncompressed 32-bit BI_RGB BMP (bottom-up scanlines: bottom row first, top row second)
        let mut bmp = Vec::with_capacity(54 + 16);
        bmp.extend_from_slice(b"BM");
        bmp.extend_from_slice(&(70u32).to_le_bytes()); // file size
        bmp.extend_from_slice(&0u32.to_le_bytes()); // reserved
        bmp.extend_from_slice(&(54u32).to_le_bytes()); // pixel offset
        bmp.extend_from_slice(&(40u32).to_le_bytes()); // DIB header size
        bmp.extend_from_slice(&(2i32).to_le_bytes()); // width
        bmp.extend_from_slice(&(2i32).to_le_bytes()); // height (positive = bottom-up)
        bmp.extend_from_slice(&(1u16).to_le_bytes()); // planes
        bmp.extend_from_slice(&(32u16).to_le_bytes()); // bpp
        bmp.extend_from_slice(&(0u32).to_le_bytes()); // BI_RGB
        bmp.extend_from_slice(&(16u32).to_le_bytes()); // image size
        bmp.extend_from_slice(&[0u8; 16]); // resolution & palette counts

        // Bottom row (y=1): blue, white
        bmp.extend_from_slice(&[255, 0, 0, 255]);
        bmp.extend_from_slice(&[255, 255, 255, 255]);
        // Top row (y=0): red, green
        bmp.extend_from_slice(&[0, 0, 255, 255]);
        bmp.extend_from_slice(&[0, 255, 0, 255]);

        let (w, h, rgba) = decode_image_to_rgba(&bmp, 64, 64).expect("WIC decode must succeed");
        assert_eq!((w, h), (2, 2));
        assert_eq!(rgba.len(), 16);
        // Top-left pixel = red
        assert_eq!(&rgba[0..3], &[255, 0, 0]);
        assert_eq!(rgba[3], 255);
        // Top-right pixel = green
        assert_eq!(&rgba[4..7], &[0, 255, 0]);
        // Bottom-left pixel = blue
        assert_eq!(&rgba[8..11], &[0, 0, 255]);
    }

    #[test]
    fn test_encode_png_roundtrip_via_wic() {
        let rgba = vec![
            255, 0, 0, 255, 0, 255, 0, 255,
            0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let png = encode_rgba_to_png(2, 2, &rgba).expect("PNG encode");
        let (w, h, decoded) = decode_image_to_rgba(&png, 64, 64).expect("WIC PNG decode");
        assert_eq!((w, h), (2, 2));
        assert_eq!(decoded, rgba);
    }

    #[test]
    fn decodes_system_photos_with_color_profiles() {
        for path in [
            r"C:\Windows\Web\4K\Wallpaper\Windows\img0_1920x1200.jpg",
            r"C:\Windows\Web\Screen\img100.jpg",
        ] {
            let Ok(bytes) = std::fs::read(path) else { continue };
            let (w, h, rgba) = decode_image_to_rgba(&bytes, 96, 96).expect("decode");
            assert!(w <= 96 && h <= 96 && w > 0 && h > 0);
            assert_eq!(rgba.len(), (w * h * 4) as usize);
            // Uma foto de verdade nao sai toda preta nem toda branca.
            let avg: u64 = rgba.chunks(4).map(|p| p[0] as u64 + p[1] as u64 + p[2] as u64).sum::<u64>() / (w as u64 * h as u64 * 3);
            assert!(avg > 5 && avg < 250, "media {avg}");
        }
    }

    /// O papel de parede padrao do Windows 11 e azul: tem que sair azul (antes, imagens que
    /// passavam pelo perfil de cor saiam com azul e vermelho trocados, o azul virando laranja).
    #[test]
    fn blue_photo_stays_blue() {
        let Ok(bytes) = std::fs::read(r"C:WindowsWebWallpaperWindowsimg0.jpg") else { return };
        let (_, _, rgba) = decode_image_to_rgba(&bytes, 64, 64).expect("decode");
        let (mut r, mut b) = (0u64, 0u64);
        for p in rgba.chunks(4) {
            r += p[0] as u64;
            b += p[2] as u64;
        }
        assert!(b > r, "azul {b} deveria passar o vermelho {r}");
    }

    /// Ferramenta manual: `GOLIVE_IMG_DIR=... cargo test -- --ignored print_avg` mostra a media RGB.
    #[test]
    #[ignore]
    fn print_avg_colors() {
        let Ok(dir) = std::env::var("GOLIVE_IMG_DIR") else { return };
        let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
        names.sort();
        for path in names {
            let bytes = std::fs::read(&path).unwrap();
            match decode_image_to_rgba(&bytes, 64, 64) {
                Ok((w, h, rgba)) => {
                    let n = (w * h) as u64;
                    let (mut r, mut g, mut b) = (0u64, 0u64, 0u64);
                    for p in rgba.chunks(4) {
                        r += p[0] as u64;
                        g += p[1] as u64;
                        b += p[2] as u64;
                    }
                    println!("AVG {} {} {} {}", path.file_name().unwrap().to_string_lossy(), r / n, g / n, b / n);
                    if let Ok(out) = std::env::var("GOLIVE_IMG_OUT") {
                        let png = encode_rgba_to_png(w, h, &rgba).unwrap();
                        std::fs::write(format!("{out}/{}.png", path.file_name().unwrap().to_string_lossy()), png).unwrap();
                    }
                }
                Err(e) => println!("AVG {} ERR {e}", path.file_name().unwrap().to_string_lossy()),
            }
        }
    }
}
