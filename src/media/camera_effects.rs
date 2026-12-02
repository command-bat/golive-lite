//! Processador CPU de efeitos de câmera, filtros de cor e fundo virtual (`mod_efeitos_camera`).
//! Zero dependências externas: usa segmentação YCbCr em meia-resolução + desfoque separável em 1/4 res + EMA temporal.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VirtualBgPreset {
    Sunset,
    Beach,
    Space,
    Office,
    Aurora,
    Studio,
}

impl VirtualBgPreset {
    pub const ALL: [VirtualBgPreset; 6] = [
        Self::Sunset,
        Self::Beach,
        Self::Space,
        Self::Office,
        Self::Aurora,
        Self::Studio,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sunset => "Pôr do sol",
            Self::Beach => "Praia",
            Self::Space => "Espaço",
            Self::Office => "Escritório",
            Self::Aurora => "Aurora",
            Self::Studio => "Estúdio",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraColorFilter {
    None,
    Mono,
    Sepia,
    Vivid,
}

impl CameraColorFilter {
    pub const ALL: [CameraColorFilter; 4] = [
        Self::None,
        Self::Mono,
        Self::Sepia,
        Self::Vivid,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Normal",
            Self::Mono => "Preto e branco",
            Self::Sepia => "Sépia",
            Self::Vivid => "Vívido",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BgEffectMode {
    None,
    Blur,
    Preset(VirtualBgPreset),
    CustomImage,
}

pub struct CameraEffectsProcessor {
    pub mode: BgEffectMode,
    pub color_filter: CameraColorFilter,
    pub blur_strength: u8, // 1..=4
    pub sensitivity: f32,  // 0.08..=0.45
    pub mirror: bool,
    pub brightness: i16,   // -60..=60
    pub contrast_pct: u16, // 60..=160
    pub calibrate_next: bool,
    calibrated_bg: Option<(usize, usize, Vec<u8>)>,
    custom_bg_src: Option<(usize, usize, Vec<u8>)>,
    pub custom_bg_label: Option<String>,
    cached_bg: Option<(BgEffectMode, usize, usize, Vec<u8>)>,
    scratch_src: Vec<u8>,
    scratch_bg: Vec<u8>,
    scratch_small_a: Vec<u8>,
    scratch_small_b: Vec<u8>,
    half_mask: Vec<u8>,
    half_mask_tmp: Vec<u8>,
    prev_half_mask: Vec<u8>,
}

impl CameraEffectsProcessor {
    pub fn new() -> Self {
        Self {
            mode: BgEffectMode::None,
            color_filter: CameraColorFilter::None,
            blur_strength: 2,
            sensitivity: 0.22,
            mirror: false,
            brightness: 0,
            contrast_pct: 100,
            calibrate_next: false,
            calibrated_bg: None,
            custom_bg_src: None,
            custom_bg_label: None,
            cached_bg: None,
            scratch_src: Vec::new(),
            scratch_bg: Vec::new(),
            scratch_small_a: Vec::new(),
            scratch_small_b: Vec::new(),
            half_mask: Vec::new(),
            half_mask_tmp: Vec::new(),
            prev_half_mask: Vec::new(),
        }
    }

    pub fn is_effect_active(&self) -> bool {
        self.mode != BgEffectMode::None
            || self.color_filter != CameraColorFilter::None
            || self.mirror
            || self.brightness != 0
            || self.contrast_pct != 100
    }

    pub fn has_calibration(&self) -> bool {
        self.calibrated_bg.is_some()
    }

    pub fn clear_calibration(&mut self) {
        self.calibrated_bg = None;
    }

    pub fn set_custom_image(&mut self, w: usize, h: usize, rgba: Vec<u8>, label: String) {
        self.custom_bg_src = Some((w.max(1), h.max(1), rgba));
        self.custom_bg_label = Some(label);
        self.mode = BgEffectMode::CustomImage;
        self.cached_bg = None;
    }

    pub fn process_rgba_in_place(&mut self, rgba: &mut [u8], w: usize, h: usize) {
        let len = w * h * 4;
        if w < 16 || h < 16 || rgba.len() != len {
            return;
        }

        if self.mirror {
            for y in 0..h {
                let row = y * w * 4;
                for x in 0..(w / 2) {
                    let a = row + x * 4;
                    let b = row + (w - 1 - x) * 4;
                    rgba.swap(a, b);
                    rgba.swap(a + 1, b + 1);
                    rgba.swap(a + 2, b + 2);
                }
            }
        }

        if self.calibrate_next {
            self.calibrated_bg = Some((w, h, rgba.to_vec()));
            self.calibrate_next = false;
        }

        if self.brightness != 0 || self.contrast_pct != 100 {
            let b_off = self.brightness as i32 * 2;
            let c_mul = (self.contrast_pct as i32 * 256) / 100;
            for px in rgba.chunks_exact_mut(4) {
                for ch in 0..3 {
                    let v = px[ch] as i32 + b_off;
                    let c = (((v - 128) * c_mul) >> 8) + 128;
                    px[ch] = c.clamp(0, 255) as u8;
                }
            }
        }

        if self.mode != BgEffectMode::None {
            self.scratch_src.resize(len, 0);
            self.scratch_src.copy_from_slice(rgba);

            let (mw, mh) = self.build_half_res_foreground_mask(w, h);
            match self.mode {
                BgEffectMode::None => {}
                BgEffectMode::Blur => {
                    self.build_blurred_bg_fast(w, h);
                    blend_with_half_mask(rgba, &self.scratch_src, &self.scratch_bg, &self.half_mask, w, h, mw, mh);
                }
                BgEffectMode::Preset(_) | BgEffectMode::CustomImage => {
                    self.ensure_static_bg_cache(w, h);
                    if let Some((_, _, _, ref bg)) = self.cached_bg {
                        blend_with_half_mask(rgba, &self.scratch_src, bg, &self.half_mask, w, h, mw, mh);
                    }
                }
            }
        }

        apply_color_filter(rgba, self.color_filter);
    }

    fn build_half_res_foreground_mask(&mut self, w: usize, h: usize) -> (usize, usize) {
        let mw = (w / 2).max(8);
        let mh = (h / 2).max(8);
        let m_count = mw * mh;
        self.half_mask.resize(m_count, 255);
        self.half_mask_tmp.resize(m_count, 255);

        let thresh = (self.sensitivity * 255.0).clamp(16.0, 140.0) as i32;

        if let Some((cw, ch, ref ref_bg)) = self.calibrated_bg {
            if cw == w && ch == h {
                for my in 0..mh {
                    let sy = (my * h) / mh;
                    for mx in 0..mw {
                        let sx = (mx * w) / mw;
                        let p = (sy * w + sx) * 4;
                        let (y1, cb1, cr1) = rgb_to_ycbcr(
                            self.scratch_src[p],
                            self.scratch_src[p + 1],
                            self.scratch_src[p + 2],
                        );
                        let (y0, cb0, cr0) = rgb_to_ycbcr(ref_bg[p], ref_bg[p + 1], ref_bg[p + 2]);
                        let dy = (y1 - y0).abs();
                        let dcb = (cb1 - cb0).abs();
                        let dcr = (cr1 - cr0).abs();
                        // Peso maior em crominancia evita furos por sombra na parede
                        let diff = (dy * 4 + dcb * 11 + dcr * 11) / 16;
                        let lo = thresh / 2;
                        let alpha = if diff <= lo {
                            0
                        } else if diff >= thresh {
                            255
                        } else {
                            (((diff - lo) * 255) / (thresh - lo).max(1)).clamp(0, 255)
                        };
                        self.half_mask_tmp[my * mw + mx] = alpha as u8;
                    }
                }
                self.smooth_half_mask(mw, mh);
                return (mw, mh);
            }
        }

        // Sem calibracao: estima cor predominante do fundo nas bordas (topo + laterais superiores)
        let mut sum_y = 0i64;
        let mut sum_cb = 0i64;
        let mut sum_cr = 0i64;
        let mut border_n = 0i64;
        for my in 0..mh {
            let top_band = my < (mh / 14).max(1);
            let side_band = my < (mh * 3) / 4;
            for mx in 0..mw {
                let side = mx < (mw / 16).max(1) || mx >= mw.saturating_sub((mw / 16).max(1));
                if !(top_band || (side_band && side)) {
                    continue;
                }
                let p = (((my * h) / mh) * w + ((mx * w) / mw)) * 4;
                let (yy, cb, cr) = rgb_to_ycbcr(
                    self.scratch_src[p],
                    self.scratch_src[p + 1],
                    self.scratch_src[p + 2],
                );
                sum_y += yy as i64;
                sum_cb += cb as i64;
                sum_cr += cr as i64;
                border_n += 1;
            }
        }
        let bg_y = if border_n > 0 { (sum_y / border_n) as i32 } else { 40 };
        let bg_cb = if border_n > 0 { (sum_cb / border_n) as i32 } else { 128 };
        let bg_cr = if border_n > 0 { (sum_cr / border_n) as i32 } else { 128 };

        let inv_mw = 1.0_f32 / mw as f32;
        let inv_mh = 1.0_f32 / mh as f32;
        let bg_thresh = (thresh as f32 * 0.85).clamp(16.0, 95.0);

        for my in 0..mh {
            let ny = my as f32 * inv_mh;
            for mx in 0..mw {
                let nx = mx as f32 * inv_mw;
                let p = (((my * h) / mh) * w + ((mx * w) / mw)) * 4;
                let (yy, cb, cr) = rgb_to_ycbcr(
                    self.scratch_src[p],
                    self.scratch_src[p + 1],
                    self.scratch_src[p + 2],
                );
                let chroma_diff = (((yy - bg_y).abs() * 5
                    + (cb - bg_cb).abs() * 10
                    + (cr - bg_cr).abs() * 10)
                    / 16) as f32;
                let is_skin = (77..=127).contains(&cb) && (133..=173).contains(&cr);

                // Silhueta ampla de retrato + torso (nao corta cabelos/ombros mesmo fora do centro)
                let dh = ((nx - 0.5) / 0.25).powi(2) + ((ny - 0.38) / 0.30).powi(2);
                let dt = ((nx - 0.5) / 0.42).powi(2) + ((ny - 0.88) / 0.42).powi(2);
                let d_min = dh.min(dt);

                let mut fg = if d_min < 0.65 {
                    255.0
                } else if d_min < 1.25 {
                    ((1.25 - d_min) / 0.60 * 255.0).clamp(0.0, 255.0)
                } else {
                    0.0
                };

                // Se pixel combina com o fundo das bordas e nao e pele nem centro do rosto, reduz fg
                if d_min > 0.45 && !is_skin && chroma_diff < bg_thresh {
                    let keep = (chroma_diff / bg_thresh.max(1.0)).clamp(0.0, 1.0);
                    fg *= keep * keep;
                } else if (is_skin || chroma_diff > bg_thresh * 1.45) && d_min < 1.45 {
                    fg = (fg + 170.0).min(255.0);
                }
                self.half_mask_tmp[my * mw + mx] = fg.clamp(0.0, 255.0) as u8;
            }
        }
        self.smooth_half_mask(mw, mh);
        (mw, mh)
    }

    fn smooth_half_mask(&mut self, mw: usize, mh: usize) {
        // Box blur 3x3 duas vezes em meia-resolucao + suavizacao temporal EMA
        self.half_mask.copy_from_slice(&self.half_mask_tmp);
        for pass in 0..2 {
            let (src, dst) = if pass % 2 == 0 {
                (&self.half_mask_tmp, &mut self.half_mask)
            } else {
                (&self.half_mask, &mut self.half_mask_tmp)
            };
            for y in 1..mh.saturating_sub(1) {
                let row = y * mw;
                for x in 1..mw.saturating_sub(1) {
                    let i = row + x;
                    let s = src[i - mw - 1] as u32
                        + src[i - mw] as u32
                        + src[i - mw + 1] as u32
                        + src[i - 1] as u32
                        + src[i] as u32 * 2
                        + src[i + 1] as u32
                        + src[i + mw - 1] as u32
                        + src[i + mw] as u32
                        + src[i + mw + 1] as u32;
                    dst[i] = (s / 10).min(255) as u8;
                }
            }
            if pass == 1 {
                self.half_mask.copy_from_slice(&self.half_mask_tmp);
            }
        }
        if self.prev_half_mask.len() == self.half_mask.len() {
            for (cur, prev) in self.half_mask.iter_mut().zip(self.prev_half_mask.iter_mut()) {
                let blended = ((*cur as u32 * 7 + *prev as u32 * 3) / 10) as u8;
                *cur = blended;
                *prev = blended;
            }
        } else {
            self.prev_half_mask = self.half_mask.clone();
        }
    }

    /// Desfoque real multi-passo em 1/4 de resolucao (rápido e suave, sem efeito fantasma).
    fn build_blurred_bg_fast(&mut self, w: usize, h: usize) {
        let sw = (w / 4).max(8);
        let sh = (h / 4).max(8);
        let s_len = sw * sh * 4;
        self.scratch_small_a.resize(s_len, 255);
        self.scratch_small_b.resize(s_len, 255);

        for sy in 0..sh {
            let y0 = (sy * h) / sh;
            for sx in 0..sw {
                let x0 = (sx * w) / sw;
                let si = (y0 * w + x0) * 4;
                let di = (sy * sw + sx) * 4;
                self.scratch_small_a[di] = self.scratch_src[si];
                self.scratch_small_a[di + 1] = self.scratch_src[si + 1];
                self.scratch_small_a[di + 2] = self.scratch_src[si + 2];
                self.scratch_small_a[di + 3] = 255;
            }
        }

        let rad = (self.blur_strength as isize).clamp(1, 5);
        for _ in 0..2 {
            // Pass horizontal A -> B
            for y in 0..sh {
                let row = y * sw;
                for x in 0..sw {
                    let x0 = (x as isize - rad).max(0) as usize;
                    let x1 = (x as isize + rad).min(sw as isize - 1) as usize;
                    let cnt = (x1 - x0 + 1) as u32;
                    let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
                    for xx in x0..=x1 {
                        let p = (row + xx) * 4;
                        sr += self.scratch_small_a[p] as u32;
                        sg += self.scratch_small_a[p + 1] as u32;
                        sb += self.scratch_small_a[p + 2] as u32;
                    }
                    let di = (row + x) * 4;
                    self.scratch_small_b[di] = (sr / cnt) as u8;
                    self.scratch_small_b[di + 1] = (sg / cnt) as u8;
                    self.scratch_small_b[di + 2] = (sb / cnt) as u8;
                }
            }
            // Pass vertical B -> A
            for y in 0..sh {
                let y0 = (y as isize - rad).max(0) as usize;
                let y1 = (y as isize + rad).min(sh as isize - 1) as usize;
                let cnt = (y1 - y0 + 1) as u32;
                for x in 0..sw {
                    let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
                    for yy in y0..=y1 {
                        let p = (yy * sw + x) * 4;
                        sr += self.scratch_small_b[p] as u32;
                        sg += self.scratch_small_b[p + 1] as u32;
                        sb += self.scratch_small_b[p + 2] as u32;
                    }
                    let di = (y * sw + x) * 4;
                    self.scratch_small_a[di] = (sr / cnt) as u8;
                    self.scratch_small_a[di + 1] = (sg / cnt) as u8;
                    self.scratch_small_a[di + 2] = (sb / cnt) as u8;
                }
            }
        }

        // Upscale bilinear sw x sh -> w x h em scratch_bg
        let len = w * h * 4;
        self.scratch_bg.resize(len, 255);
        for y in 0..h {
            let fy = (y * (sh - 1)) as f32 / (h - 1).max(1) as f32;
            let y0 = (fy.floor() as usize).min(sh - 1);
            let y1 = (y0 + 1).min(sh - 1);
            let wy = fy - y0 as f32;
            for x in 0..w {
                let fx = (x * (sw - 1)) as f32 / (w - 1).max(1) as f32;
                let x0 = (fx.floor() as usize).min(sw - 1);
                let x1 = (x0 + 1).min(sw - 1);
                let wx = fx - x0 as f32;
                let p00 = (y0 * sw + x0) * 4;
                let p10 = (y0 * sw + x1) * 4;
                let p01 = (y1 * sw + x0) * 4;
                let p11 = (y1 * sw + x1) * 4;
                let di = (y * w + x) * 4;
                for c in 0..3 {
                    let top = self.scratch_small_a[p00 + c] as f32 * (1.0 - wx)
                        + self.scratch_small_a[p10 + c] as f32 * wx;
                    let bot = self.scratch_small_a[p01 + c] as f32 * (1.0 - wx)
                        + self.scratch_small_a[p11 + c] as f32 * wx;
                    self.scratch_bg[di + c] =
                        (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
                }
                self.scratch_bg[di + 3] = 255;
            }
        }
    }

    fn ensure_static_bg_cache(&mut self, w: usize, h: usize) {
        if let Some((ref m, cw, ch, _)) = self.cached_bg {
            if *m == self.mode && cw == w && ch == h {
                return;
            }
        }
        let mut buf = vec![255u8; w * h * 4];
        match self.mode {
            BgEffectMode::CustomImage => {
                if let Some((sw, sh, ref src)) = self.custom_bg_src {
                    for y in 0..h {
                        let sy = (y * sh) / h;
                        for x in 0..w {
                            let sx = (x * sw) / w;
                            let si = (sy * sw + sx) * 4;
                            let di = (y * w + x) * 4;
                            buf[di] = src[si];
                            buf[di + 1] = src[si + 1];
                            buf[di + 2] = src[si + 2];
                            buf[di + 3] = 255;
                        }
                    }
                }
            }
            BgEffectMode::Preset(preset) => {
                render_preset_bg(preset, w, h, &mut buf);
            }
            _ => {}
        }
        self.cached_bg = Some((self.mode.clone(), w, h, buf));
    }
}

#[inline]
fn rgb_to_ycbcr(r: u8, g: u8, b: u8) -> (i32, i32, i32) {
    let r = r as i32;
    let g = g as i32;
    let b = b as i32;
    let y = (77 * r + 150 * g + 29 * b) >> 8;
    let cb = 128 + ((-43 * r - 85 * g + 128 * b) >> 8);
    let cr = 128 + ((128 * r - 107 * g - 21 * b) >> 8);
    (y, cb, cr)
}

#[allow(clippy::too_many_arguments)]
fn blend_with_half_mask(
    rgba: &mut [u8],
    src: &[u8],
    bg: &[u8],
    half_mask: &[u8],
    w: usize,
    h: usize,
    mw: usize,
    mh: usize,
) {
    for y in 0..h {
        let my = ((y * mh) / h).min(mh - 1);
        for x in 0..w {
            let mx = ((x * mw) / w).min(mw - 1);
            let fg = half_mask[my * mw + mx] as u32;
            let inv = 255 - fg;
            let p = (y * w + x) * 4;
            rgba[p] = ((src[p] as u32 * fg + bg[p] as u32 * inv) / 255) as u8;
            rgba[p + 1] = ((src[p + 1] as u32 * fg + bg[p + 1] as u32 * inv) / 255) as u8;
            rgba[p + 2] = ((src[p + 2] as u32 * fg + bg[p + 2] as u32 * inv) / 255) as u8;
            rgba[p + 3] = 255;
        }
    }
}

fn apply_color_filter(rgba: &mut [u8], filter: CameraColorFilter) {
    match filter {
        CameraColorFilter::None => {}
        CameraColorFilter::Mono => {
            for px in rgba.chunks_exact_mut(4) {
                let luma = ((77 * px[0] as u32 + 150 * px[1] as u32 + 29 * px[2] as u32) >> 8) as u8;
                px[0] = luma;
                px[1] = luma;
                px[2] = luma;
            }
        }
        CameraColorFilter::Sepia => {
            for px in rgba.chunks_exact_mut(4) {
                let (r, g, b) = (px[0] as i32, px[1] as i32, px[2] as i32);
                px[0] = ((r * 101 + g * 197 + b * 48) >> 8).clamp(0, 255) as u8;
                px[1] = ((r * 89 + g * 176 + b * 43) >> 8).clamp(0, 255) as u8;
                px[2] = ((r * 70 + g * 137 + b * 34) >> 8).clamp(0, 255) as u8;
            }
        }
        CameraColorFilter::Vivid => {
            for px in rgba.chunks_exact_mut(4) {
                let (r, g, b) = (px[0] as i32, px[1] as i32, px[2] as i32);
                let luma = (77 * r + 150 * g + 29 * b) >> 8;
                // Saturacao +35% e leve contraste
                px[0] = (luma + ((r - luma) * 138) / 100).clamp(0, 255) as u8;
                px[1] = (luma + ((g - luma) * 138) / 100).clamp(0, 255) as u8;
                px[2] = (luma + ((b - luma) * 138) / 100).clamp(0, 255) as u8;
            }
        }
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let t = t.clamp(0.0, 1.0);
    (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8
}

fn render_preset_bg(preset: VirtualBgPreset, w: usize, h: usize, out: &mut [u8]) {
    for y in 0..h {
        let fy = y as f32 / h.max(1) as f32;
        for x in 0..w {
            let fx = x as f32 / w.max(1) as f32;
            let idx = (y * w + x) * 4;
            let (r, g, b) = match preset {
                VirtualBgPreset::Sunset => {
                    let r = lerp_u8(36, 249, fy);
                    let g = lerp_u8(20, 115, fy);
                    let b = lerp_u8(88, 66, (fy * 1.2).min(1.0));
                    let sun = ((fx - 0.72).powi(2) + (fy - 0.36).powi(2)).sqrt();
                    if sun < 0.14 {
                        (254, 240, 138)
                    } else {
                        (r, g, b)
                    }
                }
                VirtualBgPreset::Beach => {
                    if fy < 0.56 {
                        (lerp_u8(56, 125, fy / 0.56), lerp_u8(189, 211, fy), 248)
                    } else if fy < 0.78 {
                        let t = (fy - 0.56) / 0.22;
                        (14, lerp_u8(165, 116, t), lerp_u8(233, 144, t))
                    } else {
                        (234, 208, 154)
                    }
                }
                VirtualBgPreset::Space => {
                    let star = ((x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263)) & 0x3FF) == 0;
                    if star {
                        (240, 248, 255)
                    } else {
                        let neb = ((-((fx - 0.55).powi(2) + (fy - 0.45).powi(2)) * 6.0).exp()).clamp(0.0, 1.0);
                        (
                            (10.0 + neb * 90.0) as u8,
                            (12.0 + neb * 40.0) as u8,
                            (28.0 + neb * 140.0) as u8,
                        )
                    }
                }
                VirtualBgPreset::Office => {
                    let wall = lerp_u8(32, 48, fy);
                    let win = fx > 0.12 && fx < 0.36 && fy > 0.14 && fy < 0.62;
                    if win {
                        (148, 197, 232)
                    } else {
                        (wall, wall + 4, wall + 12)
                    }
                }
                VirtualBgPreset::Aurora => {
                    let wave = (0.42 + (fx * 5.0).sin() * 0.12 - fy).abs();
                    let glow = (1.0 - (wave * 4.5)).clamp(0.0, 1.0);
                    (
                        (8.0 + glow * 30.0) as u8,
                        (20.0 + glow * 210.0) as u8,
                        (38.0 + glow * 145.0) as u8,
                    )
                }
                VirtualBgPreset::Studio => {
                    let spot = (1.0 - (((fx - 0.5).powi(2) + (fy - 0.38).powi(2)).sqrt() * 1.4)).clamp(0.0, 1.0);
                    (
                        (18.0 + spot * 68.0) as u8,
                        (22.0 + spot * 56.0) as u8,
                        (32.0 + spot * 112.0) as u8,
                    )
                }
            };
            out[idx] = r;
            out[idx + 1] = g;
            out[idx + 2] = b;
            out[idx + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn processes_blur_and_color_filters_smoothly() {
        let mut proc = CameraEffectsProcessor::new();
        proc.mode = BgEffectMode::Blur;
        proc.color_filter = CameraColorFilter::Mono;
        let (w, h) = (160usize, 120usize);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                rgba[i] = ((x * 2) % 255) as u8;
                rgba[i + 1] = 100;
                rgba[i + 2] = 180;
                rgba[i + 3] = 255;
            }
        }
        proc.process_rgba_in_place(&mut rgba, w, h);
        // Mono garante R == G == B
        assert_eq!(rgba[40], rgba[41]);
        assert_eq!(rgba[41], rgba[42]);
        assert_eq!(rgba[43], 255);
    }
}
