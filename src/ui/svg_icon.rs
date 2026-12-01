//! Icones do site desenhados a partir do proprio SVG (`react-icons/md`, viewBox 24x24).
//!
//! Le o atributo `d` (M L H V C S Q T A Z, absolutos e relativos), achata curvas e arcos em
//! poligonos e preenche com a regra nonzero (a do SVG). Cada icone vira uma mascara branca de
//! 64x64 criada uma unica vez e guardada no egui; desenhar custa uma imagem tingida.

use egui::{pos2, Color32, Painter, Pos2, Rect};

type Poly = Vec<(f32, f32)>;

fn parse_numbers_and_cmds(d: &str) -> Vec<Tok> {
    let b = d.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphabetic() && c != 'e' && c != 'E' {
            out.push(Tok::Cmd(c));
            i += 1;
        } else if c == '-' || c == '+' || c == '.' || c.is_ascii_digit() {
            let start = i;
            if c == '-' || c == '+' {
                i += 1;
            }
            let mut seen_dot = false;
            while i < b.len() {
                let ch = b[i] as char;
                if ch.is_ascii_digit() {
                    i += 1;
                } else if ch == '.' && !seen_dot {
                    seen_dot = true;
                    i += 1;
                } else if (ch == 'e' || ch == 'E') && i + 1 < b.len() {
                    i += 1;
                    if b[i] == b'-' || b[i] == b'+' {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            if let Ok(v) = d[start..i].parse::<f32>() {
                out.push(Tok::Num(v, start, i));
            }
        } else {
            i += 1;
        }
    }
    out
}

#[derive(Clone, Copy)]
enum Tok {
    Cmd(char),
    /// valor, inicio e fim no texto (flags de arco compactadas: "011" = 0, 1, 1).
    Num(f32, usize, usize),
}

/// Le os argumentos de um comando; para arcos, os dois flags podem vir colados ("01").
fn take_args(toks: &[Tok], pos: &mut usize, d: &str, arc: bool) -> Option<Vec<f32>> {
    let n = if arc { 7 } else { 0 };
    let mut v = Vec::new();
    if arc {
        while v.len() < n {
            match toks.get(*pos)? {
                Tok::Num(x, s, e) => {
                    if (v.len() == 3 || v.len() == 4) && e - s > 1 && matches!(d.as_bytes()[*s], b'0' | b'1') {
                        // flag colado ao proximo numero: consome um caractere
                        v.push(if d.as_bytes()[*s] == b'1' { 1.0 } else { 0.0 });
                        let rest = &d[s + 1..*e];
                        if let Ok(r) = rest.parse::<f32>() {
                            // reaproveita o resto como proximo token
                            let next_val = r;
                            *pos += 1;
                            if v.len() == 4 && rest.len() > 1 && matches!(rest.as_bytes()[0], b'0' | b'1') {
                                v.push(if rest.as_bytes()[0] == b'1' { 1.0 } else { 0.0 });
                                if let Ok(r2) = rest[1..].parse::<f32>() {
                                    v.push(r2);
                                }
                            } else {
                                v.push(next_val);
                            }
                            continue;
                        }
                    }
                    v.push(*x);
                    *pos += 1;
                }
                Tok::Cmd(_) => return None,
            }
        }
        v.truncate(n);
        return Some(v);
    }
    None
}

fn read_n(toks: &[Tok], pos: &mut usize, n: usize) -> Option<Vec<f32>> {
    let mut v = Vec::with_capacity(n);
    for _ in 0..n {
        match toks.get(*pos)? {
            Tok::Num(x, _, _) => {
                v.push(*x);
                *pos += 1;
            }
            Tok::Cmd(_) => return None,
        }
    }
    Some(v)
}

fn cubic(out: &mut Poly, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) {
    const STEPS: usize = 10;
    for s in 1..=STEPS {
        let t = s as f32 / STEPS as f32;
        let u = 1.0 - t;
        let x = u * u * u * p0.0 + 3.0 * u * u * t * p1.0 + 3.0 * u * t * t * p2.0 + t * t * t * p3.0;
        let y = u * u * u * p0.1 + 3.0 * u * u * t * p1.1 + 3.0 * u * t * t * p2.1 + t * t * t * p3.1;
        out.push((x, y));
    }
}

/// Arco SVG (parametrizacao por extremos -> centro, SVG 1.1 apendice F.6.5).
#[allow(clippy::too_many_arguments)]
fn arc(out: &mut Poly, p0: (f32, f32), mut rx: f32, mut ry: f32, phi_deg: f32, large: bool, sweep: bool, p1: (f32, f32)) {
    if rx.abs() < 1e-6 || ry.abs() < 1e-6 || (p0.0 - p1.0).abs() + (p0.1 - p1.1).abs() < 1e-6 {
        out.push(p1);
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    let phi = phi_deg.to_radians();
    let (sp, cp) = phi.sin_cos();
    let dx = (p0.0 - p1.0) / 2.0;
    let dy = (p0.1 - p1.1) / 2.0;
    let x1 = cp * dx + sp * dy;
    let y1 = -sp * dx + cp * dy;
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut coef = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    if large == sweep {
        coef = -coef;
    }
    let cx1 = coef * (rx * y1 / ry);
    let cy1 = coef * (-ry * x1 / rx);
    let cx = cp * cx1 - sp * cy1 + (p0.0 + p1.0) / 2.0;
    let cy = sp * cx1 + cp * cy1 + (p0.1 + p1.1) / 2.0;
    let ang = |ux: f32, uy: f32, vx: f32, vy: f32| {
        let dot = ux * vx + uy * vy;
        let len = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
        let mut a = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 {
            a = -a;
        }
        a
    };
    let theta1 = ang(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut dtheta = ang((x1 - cx1) / rx, (y1 - cy1) / ry, (-x1 - cx1) / rx, (-y1 - cy1) / ry);
    if !sweep && dtheta > 0.0 {
        dtheta -= std::f32::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += std::f32::consts::TAU;
    }
    let steps = ((dtheta.abs() / (std::f32::consts::PI / 12.0)).ceil() as usize).max(2);
    for s in 1..=steps {
        let t = theta1 + dtheta * s as f32 / steps as f32;
        let (st, ct) = t.sin_cos();
        out.push((cx + rx * cp * ct - ry * sp * st, cy + rx * sp * ct + ry * cp * st));
    }
}

/// Achata o `d` em subcaminhos fechados.
fn flatten(d: &str) -> Vec<Poly> {
    let toks = parse_numbers_and_cmds(d);
    let mut polys: Vec<Poly> = Vec::new();
    let mut cur: Poly = Vec::new();
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut cmd = 'M';
    let mut pos = 0;
    let close = |cur: &mut Poly, polys: &mut Vec<Poly>| {
        if cur.len() >= 3 {
            polys.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    while pos < toks.len() {
        if let Tok::Cmd(c) = toks[pos] {
            cmd = c;
            pos += 1;
            if c == 'Z' || c == 'z' {
                close(&mut cur, &mut polys);
                x = sx;
                y = sy;
                last_ctrl = None;
                continue;
            }
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (x, y) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            'M' => {
                let Some(v) = read_n(&toks, &mut pos, 2) else { break };
                close(&mut cur, &mut polys);
                x = ox + v[0];
                y = oy + v[1];
                sx = x;
                sy = y;
                cur.push((x, y));
                // pares seguintes de um M sao L
                cmd = if rel { 'l' } else { 'L' };
                last_ctrl = None;
            }
            'L' => {
                let Some(v) = read_n(&toks, &mut pos, 2) else { break };
                x = ox + v[0];
                y = oy + v[1];
                cur.push((x, y));
                last_ctrl = None;
            }
            'H' => {
                let Some(v) = read_n(&toks, &mut pos, 1) else { break };
                x = if rel { x + v[0] } else { v[0] };
                cur.push((x, y));
                last_ctrl = None;
            }
            'V' => {
                let Some(v) = read_n(&toks, &mut pos, 1) else { break };
                y = if rel { y + v[0] } else { v[0] };
                cur.push((x, y));
                last_ctrl = None;
            }
            'C' => {
                let Some(v) = read_n(&toks, &mut pos, 6) else { break };
                let p1 = (ox + v[0], oy + v[1]);
                let p2 = (ox + v[2], oy + v[3]);
                let p3 = (ox + v[4], oy + v[5]);
                cubic(&mut cur, (x, y), p1, p2, p3);
                last_ctrl = Some(p2);
                x = p3.0;
                y = p3.1;
            }
            'S' => {
                let Some(v) = read_n(&toks, &mut pos, 4) else { break };
                let p1 = last_ctrl.map_or((x, y), |(cx, cy)| (2.0 * x - cx, 2.0 * y - cy));
                let p2 = (ox + v[0], oy + v[1]);
                let p3 = (ox + v[2], oy + v[3]);
                cubic(&mut cur, (x, y), p1, p2, p3);
                last_ctrl = Some(p2);
                x = p3.0;
                y = p3.1;
            }
            'Q' | 'T' => {
                let (q, p3) = if cmd.to_ascii_uppercase() == 'Q' {
                    let Some(v) = read_n(&toks, &mut pos, 4) else { break };
                    ((ox + v[0], oy + v[1]), (ox + v[2], oy + v[3]))
                } else {
                    let Some(v) = read_n(&toks, &mut pos, 2) else { break };
                    (last_ctrl.map_or((x, y), |(cx, cy)| (2.0 * x - cx, 2.0 * y - cy)), (ox + v[0], oy + v[1]))
                };
                // quadratica como cubica
                let p1 = (x + 2.0 / 3.0 * (q.0 - x), y + 2.0 / 3.0 * (q.1 - y));
                let p2 = (p3.0 + 2.0 / 3.0 * (q.0 - p3.0), p3.1 + 2.0 / 3.0 * (q.1 - p3.1));
                cubic(&mut cur, (x, y), p1, p2, p3);
                last_ctrl = Some(q);
                x = p3.0;
                y = p3.1;
            }
            'A' => {
                let Some(v) = take_args(&toks, &mut pos, d, true) else { break };
                if v.len() < 7 {
                    break;
                }
                let p1 = (ox + v[5], oy + v[6]);
                arc(&mut cur, (x, y), v[0], v[1], v[2], v[3] != 0.0, v[4] != 0.0, p1);
                x = p1.0;
                y = p1.1;
                last_ctrl = None;
            }
            _ => {
                pos += 1;
            }
        }
    }
    close(&mut cur, &mut polys);
    polys
}

/// Regra nonzero: soma das voltas de todas as arestas ao redor do ponto.
fn winding(px: f32, py: f32, polys: &[Poly]) -> i32 {
    let mut w = 0;
    for poly in polys {
        let n = poly.len();
        for i in 0..n {
            let (x0, y0) = poly[i];
            let (x1, y1) = poly[(i + 1) % n];
            if y0 <= py {
                if y1 > py && (x1 - x0) * (py - y0) - (px - x0) * (y1 - y0) > 0.0 {
                    w += 1;
                }
            } else if y1 <= py && (x1 - x0) * (py - y0) - (px - x0) * (y1 - y0) < 0.0 {
                w -= 1;
            }
        }
    }
    w
}

fn mask_texture(ctx: &egui::Context, key: &'static str, paths: &[&str]) -> egui::TextureId {
    mask_texture_vb(ctx, key, paths, (24.0, 24.0))
}

/// Como `mask_texture`, para qualquer viewBox (`BsGear` 16x16, `FaCrown` 640x512...): o lado
/// maior ocupa o quadrado e o menor fica centralizado, como o navegador desenha o `<svg>`.
fn mask_texture_vb(ctx: &egui::Context, key: &'static str, paths: &[&str], vb: (f32, f32)) -> egui::TextureId {
    let id = egui::Id::new(("golive_svg_icon", key));
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return tex.id();
    }
    let polys: Vec<Poly> = paths.iter().flat_map(|d| flatten(d)).collect();
    const N: usize = 64;
    const SUB: usize = 4;
    let side = vb.0.max(vb.1).max(1.0);
    let (ox, oy) = ((side - vb.0) / 2.0, (side - vb.1) / 2.0);
    let mut px = vec![Color32::TRANSPARENT; N * N];
    for y in 0..N {
        for x in 0..N {
            let mut hits = 0;
            for sy in 0..SUB {
                for sx in 0..SUB {
                    let fx = (x as f32 + (sx as f32 + 0.5) / SUB as f32) * side / N as f32 - ox;
                    let fy = (y as f32 + (sy as f32 + 0.5) / SUB as f32) * side / N as f32 - oy;
                    if winding(fx, fy, &polys) != 0 {
                        hits += 1;
                    }
                }
            }
            px[y * N + x] = Color32::from_white_alpha((hits * 255 / (SUB * SUB)) as u8);
        }
    }
    let tex = ctx.load_texture(key, egui::ColorImage { size: [N, N], pixels: px }, egui::TextureOptions::LINEAR);
    let tid = tex.id();
    ctx.data_mut(|d| d.insert_temp(id, tex));
    tid
}

/// Desenha o icone `key` (os `paths` do SVG do site) centrado em `c`, com lado `sz`, na cor `col`.
pub fn paint(p: &Painter, key: &'static str, paths: &[&str], c: Pos2, sz: f32, col: Color32) {
    let tex = mask_texture(p.ctx(), key, paths);
    p.image(tex, Rect::from_center_size(c, egui::vec2(sz, sz)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), col);
}

/// `paint` para icones de outro viewBox (`(16.0, 16.0)` do Bootstrap, `(640.0, 512.0)` da coroa...).
pub fn paint_vb(p: &Painter, key: &'static str, paths: &[&str], vb: (f32, f32), c: Pos2, sz: f32, col: Color32) {
    let tex = mask_texture_vb(p.ctx(), key, paths, vb);
    p.image(tex, Rect::from_center_size(c, egui::vec2(sz, sz)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), col);
}

// --- Gerenciar sala (ManageRoomModal do site) ----------------------------------------
// Extraidos de react-icons (mesmo `d`). BS_* = viewBox 16, FA_CROWN = 640x512.

pub const MD_GAVEL: &[&str] = &["m5.25 8.069 2.83-2.827 14.134 14.15-2.83 2.827zM9.486 3.827 12.314.998l5.657 5.656-2.828 2.83zM.999 12.315l2.828-2.829 5.657 5.657-2.828 2.828zM1 21h12v2H1z"];
pub const MD_GROUPS: &[&str] = &["M12 12.75c1.63 0 3.07.39 4.24.9 1.08.48 1.76 1.56 1.76 2.73V18H6v-1.61c0-1.18.68-2.26 1.76-2.73 1.17-.52 2.61-.91 4.24-.91M4 13c1.1 0 2-.9 2-2s-.9-2-2-2-2 .9-2 2 .9 2 2 2m1.13 1.1c-.37-.06-.74-.1-1.13-.1-.99 0-1.93.21-2.78.58A2.01 2.01 0 0 0 0 16.43V18h4.5v-1.61c0-.83.23-1.61.63-2.29M20 13c1.1 0 2-.9 2-2s-.9-2-2-2-2 .9-2 2 .9 2 2 2m4 3.43c0-.81-.48-1.53-1.22-1.85A6.95 6.95 0 0 0 20 14c-.39 0-.76.04-1.13.1.4.68.63 1.46.63 2.29V18H24zM12 6c1.66 0 3 1.34 3 3s-1.34 3-3 3-3-1.34-3-3 1.34-3 3-3"];
pub const MD_ARROW_BACK: &[&str] = &["M20 11H7.83l5.59-5.59L12 4l-8 8 8 8 1.41-1.41L7.83 13H20z"];
pub const MD_LOCK_OUTLINE: &[&str] = &["M12 17c1.1 0 2-.9 2-2s-.9-2-2-2-2 .9-2 2 .9 2 2 2m6-9h-1V6c0-2.76-2.24-5-5-5S7 3.24 7 6v2H6c-1.1 0-2 .9-2 2v10c0 1.1.9 2 2 2h12c1.1 0 2-.9 2-2V10c0-1.1-.9-2-2-2M8.9 6c0-1.71 1.39-3.1 3.1-3.1s3.1 1.39 3.1 3.1v2H8.9zM18 20H6V10h12z"];
pub const BS_GEAR_FILL: &[&str] = &["M9.405 1.05c-.413-1.4-2.397-1.4-2.81 0l-.1.34a1.464 1.464 0 0 1-2.105.872l-.31-.17c-1.283-.698-2.686.705-1.987 1.987l.169.311c.446.82.023 1.841-.872 2.105l-.34.1c-1.4.413-1.4 2.397 0 2.81l.34.1a1.464 1.464 0 0 1 .872 2.105l-.17.31c-.698 1.283.705 2.686 1.987 1.987l.311-.169a1.464 1.464 0 0 1 2.105.872l.1.34c.413 1.4 2.397 1.4 2.81 0l.1-.34a1.464 1.464 0 0 1 2.105-.872l.31.17c1.283.698 2.686-.705 1.987-1.987l-.169-.311a1.464 1.464 0 0 1 .872-2.105l.34-.1c1.4-.413 1.4-2.397 0-2.81l-.34-.1a1.464 1.464 0 0 1-.872-2.105l.17-.31c.698-1.283-.705-2.686-1.987-1.987l-.311.169a1.464 1.464 0 0 1-2.105-.872zM8 10.93a2.929 2.929 0 1 1 0-5.86 2.929 2.929 0 0 1 0 5.858z"];
pub const FA_CROWN: &[&str] = &["M528 448H112c-8.8 0-16 7.2-16 16v32c0 8.8 7.2 16 16 16h416c8.8 0 16-7.2 16-16v-32c0-8.8-7.2-16-16-16zm64-320c-26.5 0-48 21.5-48 48 0 7.1 1.6 13.7 4.4 19.8L476 239.2c-15.4 9.2-35.3 4-44.2-11.6L350.3 85C361 76.2 368 63 368 48c0-26.5-21.5-48-48-48s-48 21.5-48 48c0 15 7 28.2 17.7 37l-81.5 142.6c-8.9 15.6-28.9 20.8-44.2 11.6l-72.3-43.4c2.7-6 4.4-12.7 4.4-19.8 0-26.5-21.5-48-48-48S0 149.5 0 176s21.5 48 48 48c2.6 0 5.2-.4 7.7-.8L128 416h384l72.3-192.8c2.5.4 5.1.8 7.7.8 26.5 0 48-21.5 48-48s-21.5-48-48-48z"];
pub const MD_BRANDING_WATERMARK: &[&str] = &["M21 3H3c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h18c1.1 0 2-.9 2-2V5c0-1.1-.9-2-2-2m0 16h-9v-6h9z"];
pub const MD_OUTLINE_BRANDING_WATERMARK: &[&str] = &["M21 3H3c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h18c1.1 0 2-.9 2-2V5c0-1.1-.9-2-2-2m0 16H3V5h18zm-10-7h9v6h-9z"];
pub const MD_OUTLINE_CHAT: &[&str] = &["M4 4h16v12H5.17L4 17.17zm0-2c-1.1 0-1.99.9-1.99 2L2 22l4-4h14c1.1 0 2-.9 2-2V4c0-1.1-.9-2-2-2zm2 10h8v2H6zm0-3h12v2H6zm0-3h12v2H6z"];
pub const MD_GIF: &[&str] = &["M11.5 9H13v6h-1.5zM9 9H6c-.6 0-1 .5-1 1v4c0 .5.4 1 1 1h3c.6 0 1-.5 1-1v-2H8.5v1.5h-2v-3H10V10c0-.5-.4-1-1-1M19 10.5V9h-4.5v6H16v-2h2v-1.5h-2v-1z"];
pub const MD_OUTLINE_IMAGE: &[&str] = &["M19 5v14H5V5zm0-2H5c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h14c1.1 0 2-.9 2-2V5c0-1.1-.9-2-2-2m-4.86 8.86-3 3.87L9 13.14 6 17h12z"];
pub const MD_BUILD: &[&str] = &["m22.7 19-9.1-9.1c.9-2.3.4-5-1.5-6.9-2-2-5-2.4-7.4-1.3L9 6 6 9 1.6 4.7C.4 7.1.9 10.1 2.9 12.1c1.9 1.9 4.6 2.4 6.9 1.5l9.1 9.1c.4.4 1 .4 1.4 0l2.3-2.3c.5-.4.5-1.1.1-1.4"];
pub const MD_MUSIC_NOTE: &[&str] = &["M12 3v10.55c-.59-.34-1.27-.55-2-.55-2.21 0-4 1.79-4 4s1.79 4 4 4 4-1.79 4-4V7h4V3z"];
pub const MD_FIBER_MANUAL_RECORD: &[&str] = &["M4 12a8 8 0 1 0 16 0a8 8 0 1 0 -16 0z"];
pub const MD_SUBTITLES: &[&str] = &["M20 4H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h16c1.1 0 2-.9 2-2V6c0-1.1-.9-2-2-2M4 12h4v2H4zm10 6H4v-2h10zm6 0h-4v-2h4zm0-4H10v-2h10z"];
pub const MD_CONTENT_CUT: &[&str] = &["M9.64 7.64c.23-.5.36-1.05.36-1.64 0-2.21-1.79-4-4-4S2 3.79 2 6s1.79 4 4 4c.59 0 1.14-.13 1.64-.36L10 12l-2.36 2.36C7.14 14.13 6.59 14 6 14c-2.21 0-4 1.79-4 4s1.79 4 4 4 4-1.79 4-4c0-.59-.13-1.14-.36-1.64L12 14l7 7h3v-1zM6 8c-1.1 0-2-.89-2-2s.9-2 2-2 2 .89 2 2-.9 2-2 2m0 12c-1.1 0-2-.89-2-2s.9-2 2-2 2 .89 2 2-.9 2-2 2m6-7.5c-.28 0-.5-.22-.5-.5s.22-.5.5-.5.5.22.5.5-.22.5-.5.5M19 3l-6 6 2 2 7-7V3z"];
pub const MD_OUTLINE_ONDEMAND_VIDEO: &[&str] = &["M9 7v8l7-4zm12-4H3c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h5v2h8v-2h5c1.1 0 2-.9 2-2V5c0-1.1-.9-2-2-2m0 14H3V5h18z"];

// --- Perfil (UserProfileCard / UserProfileDialog / SocialActions) ---------------------

pub const MD_OPEN_IN_NEW: &[&str] = &["M19 19H5V5h7V3H5a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14c1.1 0 2-.9 2-2v-7h-2zM14 3v2h3.59l-9.83 9.83 1.41 1.41L19 6.41V10h2V3z"];
pub const MD_CLOSE: &[&str] = &["M19 6.41 17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z"];
pub const BS_COIN: &[&str] = &["M5.5 9.511c.076.954.83 1.697 2.182 1.785V12h.6v-.709c1.4-.098 2.218-.846 2.218-1.932 0-.987-.626-1.496-1.745-1.76l-.473-.112V5.57c.6.068.982.396 1.074.85h1.052c-.076-.919-.864-1.638-2.126-1.716V4h-.6v.719c-1.195.117-2.01.836-2.01 1.853 0 .9.606 1.472 1.613 1.707l.397.098v2.034c-.615-.093-1.022-.43-1.114-.9zm2.177-2.166c-.59-.137-.91-.416-.91-.836 0-.47.345-.822.915-.925v1.76h-.005zm.692 1.193c.717.166 1.048.435 1.048.91 0 .542-.412.914-1.135.982V8.518z", "M8 15A7 7 0 1 1 8 1a7 7 0 0 1 0 14m0 1A8 8 0 1 0 8 0a8 8 0 0 0 0 16", "M8 13.5a5.5 5.5 0 1 1 0-11 5.5 5.5 0 0 1 0 11m0 .5A6 6 0 1 0 8 2a6 6 0 0 0 0 12"];
pub const BS_CLOCK: &[&str] = &["M8 3.5a.5.5 0 0 0-1 0V9a.5.5 0 0 0 .252.434l3.5 2a.5.5 0 0 0 .496-.868L8 8.71z", "M8 16A8 8 0 1 0 8 0a8 8 0 0 0 0 16m7-8A7 7 0 1 1 1 8a7 7 0 0 1 14 0"];
pub const MD_CONTENT_COPY: &[&str] = &["M16 1H4c-1.1 0-2 .9-2 2v14h2V3h12zm3 4H8c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h11c1.1 0 2-.9 2-2V7c0-1.1-.9-2-2-2m0 16H8V7h11z"];
pub const MD_CHECK: &[&str] = &["M9 16.17 4.83 12l-1.42 1.41L9 19 21 7l-1.41-1.41z"];
pub const MD_CHAT_BUBBLE_OUTLINE: &[&str] = &["M20 2H4c-1.1 0-2 .9-2 2v18l4-4h14c1.1 0 2-.9 2-2V4c0-1.1-.9-2-2-2m0 14H6l-2 2V4h16z"];
pub const MD_CALL: &[&str] = &["M20.01 15.38c-1.23 0-2.42-.2-3.53-.56a.98.98 0 0 0-1.01.24l-1.57 1.97c-2.83-1.35-5.48-3.9-6.89-6.83l1.95-1.66c.27-.28.35-.67.24-1.02-.37-1.11-.56-2.3-.56-3.53 0-.54-.45-.99-.99-.99H4.19C3.65 3 3 3.24 3 3.99 3 13.28 10.73 21 20.01 21c.71 0 .99-.63.99-1.18v-3.45c0-.54-.45-.99-.99-.99"];
pub const MD_PERSON_REMOVE: &[&str] = &["M14 8c0-2.21-1.79-4-4-4S6 5.79 6 8s1.79 4 4 4 4-1.79 4-4m3 2v2h6v-2zM2 18v2h16v-2c0-2.66-5.33-4-8-4s-8 1.34-8 4"];
pub const MD_BLOCK: &[&str] = &["M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2M4 12c0-4.42 3.58-8 8-8 1.85 0 3.55.63 4.9 1.69L5.69 16.9A7.9 7.9 0 0 1 4 12m8 8c-1.85 0-3.55-.63-4.9-1.69L18.31 7.1A7.9 7.9 0 0 1 20 12c0 4.42-3.58 8-8 8"];
pub const MD_PERSON_OUTLINE: &[&str] = &["M12 5.9a2.1 2.1 0 1 1 0 4.2 2.1 2.1 0 0 1 0-4.2m0 9c2.97 0 6.1 1.46 6.1 2.1v1.1H5.9V17c0-.64 3.13-2.1 6.1-2.1M12 4C9.79 4 8 5.79 8 8s1.79 4 4 4 4-1.79 4-4-1.79-4-4-4m0 9c-2.67 0-8 1.34-8 4v3h16v-3c0-2.66-5.33-4-8-4"];

// --- Os icones do site (react-icons/md, mesmo `d`) -----------------------------------

pub const MD_HANDYMAN: &[&str] = &[
    "m21.67 18.17-5.3-5.3h-.99l-2.54 2.54v.99l5.3 5.3c.39.39 1.02.39 1.41 0l2.12-2.12a.996.996 0 0 0 0-1.41",
    "m17.34 10.19 1.41-1.41 2.12 2.12a3 3 0 0 0 0-4.24l-3.54-3.54-1.41 1.41V1.71l-.7-.71-3.54 3.54.71.71h2.83l-1.41 1.41 1.06 1.06-2.89 2.89-4.13-4.13V5.06L4.83 2.04 2 4.87 5.03 7.9h1.41l4.13 4.13-.85.85H7.6l-5.3 5.3a.996.996 0 0 0 0 1.41l2.12 2.12c.39.39 1.02.39 1.41 0l5.3-5.3v-2.12l5.15-5.15z",
];
pub const MD_OUTLINE_DRAW: &[&str] = &[
    "m18.85 10.39 1.06-1.06c.78-.78.78-2.05 0-2.83L18.5 5.09c-.78-.78-2.05-.78-2.83 0l-1.06 1.06zm-4.24 1.42L7.41 19H6v-1.41l7.19-7.19zm-1.42-4.25L4 16.76V21h4.24l9.19-9.19zM19 17.5c0 2.19-2.54 3.5-5 3.5-.55 0-1-.45-1-1s.45-1 1-1c1.54 0 3-.73 3-1.5 0-.47-.48-.87-1.23-1.2l1.48-1.48c1.07.63 1.75 1.47 1.75 2.68M4.58 13.35C3.61 12.79 3 12.06 3 11c0-1.8 1.89-2.63 3.56-3.36C7.59 7.18 9 6.56 9 6c0-.41-.78-1-2-1-1.26 0-1.8.61-1.83.64-.35.41-.98.46-1.4.12a.99.99 0 0 1-.15-1.38C3.73 4.24 4.76 3 7 3s4 1.32 4 3c0 1.87-1.93 2.72-3.64 3.47C6.42 9.88 5 10.5 5 11c0 .31.43.6 1.07.86z",
];
pub const MD_CHECKLIST: &[&str] = &[
    "M22 7h-9v2h9zm0 8h-9v2h9zM5.54 11 2 7.46l1.41-1.41 2.12 2.12 4.24-4.24 1.41 1.41zm0 8L2 15.46l1.41-1.41 2.12 2.12 4.24-4.24 1.41 1.41z",
];
pub const MD_GESTURE: &[&str] = &[
    "M4.59 6.89c.7-.71 1.4-1.35 1.71-1.22.5.2 0 1.03-.3 1.52-.25.42-2.86 3.89-2.86 6.31 0 1.28.48 2.34 1.34 2.98.75.56 1.74.73 2.64.46 1.07-.31 1.95-1.4 3.06-2.77 1.21-1.49 2.83-3.44 4.08-3.44 1.63 0 1.65 1.01 1.76 1.79-3.78.64-5.38 3.67-5.38 5.37s1.44 3.09 3.21 3.09c1.63 0 4.29-1.33 4.69-6.1H21v-2.5h-2.47c-.15-1.65-1.09-4.2-4.03-4.2-2.25 0-4.18 1.91-4.94 2.84-.58.73-2.06 2.48-2.29 2.72-.25.3-.68.84-1.11.84-.45 0-.72-.83-.36-1.92.35-1.09 1.4-2.86 1.85-3.52.78-1.14 1.3-1.92 1.3-3.28C8.95 3.69 7.31 3 6.44 3 5.12 3 3.97 4 3.72 4.25c-.36.36-.66.66-.88.93zm9.29 11.66c-.31 0-.74-.26-.74-.72 0-.6.73-2.2 2.87-2.76-.3 2.69-1.43 3.48-2.13 3.48",
];

pub const MD_OUTLINE_MAP: &[&str] = &["m20.5 3-.16.03L15 5.1 9 3 3.36 4.9c-.21.07-.36.25-.36.48V20.5c0 .28.22.5.5.5l.16-.03L9 18.9l6 2.1 5.64-1.9c.21-.07.36-.25.36-.48V3.5c0-.28-.22-.5-.5-.5M10 5.47l4 1.4v11.66l-4-1.4zm-5 .99 3-1.01v11.7l-3 1.16zm14 11.08-3 1.01V6.86l3-1.16z"];
pub const MD_LOCK: &[&str] = &["M18 8h-1V6c0-2.76-2.24-5-5-5S7 3.24 7 6v2H6c-1.1 0-2 .9-2 2v10c0 1.1.9 2 2 2h12c1.1 0 2-.9 2-2V10c0-1.1-.9-2-2-2m-6 9c-1.1 0-2-.9-2-2s.9-2 2-2 2 .9 2 2-.9 2-2 2m3.1-9H8.9V6c0-1.71 1.39-3.1 3.1-3.1s3.1 1.39 3.1 3.1z"];
pub const MD_PALETTE: &[&str] = &["M12 2C6.49 2 2 6.49 2 12s4.49 10 10 10a2.5 2.5 0 0 0 2.5-2.5c0-.61-.23-1.2-.64-1.67a.53.53 0 0 1-.13-.33c0-.28.22-.5.5-.5H16c3.31 0 6-2.69 6-6 0-4.96-4.49-9-10-9m5.5 11c-.83 0-1.5-.67-1.5-1.5s.67-1.5 1.5-1.5 1.5.67 1.5 1.5-.67 1.5-1.5 1.5m-3-4c-.83 0-1.5-.67-1.5-1.5S13.67 6 14.5 6s1.5.67 1.5 1.5S15.33 9 14.5 9M5 11.5c0-.83.67-1.5 1.5-1.5s1.5.67 1.5 1.5S7.33 13 6.5 13 5 12.33 5 11.5m6-4c0 .83-.67 1.5-1.5 1.5S8 8.33 8 7.5 8.67 6 9.5 6s1.5.67 1.5 1.5"];
pub const MD_EXPAND_MORE: &[&str] = &["M16.59 8.59 12 13.17 7.41 8.59 6 10l6 6 6-6z"];
pub const MD_CHEVRON_RIGHT: &[&str] = &["M10 6 8.59 7.41 13.17 12l-4.58 4.59L10 18l6-6z"];
pub const MD_PERSON_ADD: &[&str] = &["M15 12c2.21 0 4-1.79 4-4s-1.79-4-4-4-4 1.79-4 4 1.79 4 4 4m-9-2V7H4v3H1v2h3v3h2v-3h3v-2zm9 4c-2.67 0-8 1.34-8 4v2h16v-2c0-2.66-5.33-4-8-4"];

// --- Caneta das ferramentas (PenToolbar e AnnotateDock do site) ----------------------
pub const MD_UNDO: &[&str] = &["M12.5 8c-2.65 0-5.05.99-6.9 2.6L2 7v9h9l-3.62-3.62c1.39-1.16 3.16-1.88 5.12-1.88 3.54 0 6.55 2.31 7.6 5.5l2.37-.78C21.08 11.03 17.15 8 12.5 8"];
pub const MD_DELETE_SWEEP: &[&str] = &["M15 16h4v2h-4zm0-8h7v2h-7zm0 4h6v2h-6zM3 18c0 1.1.9 2 2 2h6c1.1 0 2-.9 2-2V8H3zM14 5h-3l-1-1H6L5 5H2v2h12z"];
pub const MD_POWER_SETTINGS_NEW: &[&str] = &["M13 3h-2v10h2zm4.83 2.17-1.42 1.42A6.92 6.92 0 0 1 19 12c0 3.87-3.13 7-7 7A6.995 6.995 0 0 1 7.58 6.58L6.17 5.17A8.93 8.93 0 0 0 3 12a9 9 0 0 0 18 0c0-2.74-1.23-5.18-3.17-6.83"];
pub const MD_BRUSH: &[&str] = &["M7 14c-1.66 0-3 1.34-3 3 0 1.31-1.16 2-2 2 .92 1.22 2.49 2 4 2 2.21 0 4-1.79 4-4 0-1.66-1.34-3-3-3m13.71-9.37-1.34-1.34a.996.996 0 0 0-1.41 0L9 12.25 11.75 15l8.96-8.96a.996.996 0 0 0 0-1.41"];
pub const MD_HIGHLIGHT: &[&str] = &["m6 14 3 3v5h6v-5l3-3V9H6zm5-12h2v3h-2zM3.5 5.88l1.41-1.41 2.12 2.12L5.62 8zm13.46.71 2.12-2.12 1.41 1.41L18.38 8z"];
pub const MD_HORIZONTAL_RULE: &[&str] = &["M4 11h16v2H4z"];
pub const MD_NORTH_EAST: &[&str] = &["M9 5v2h6.59L4 18.59 5.41 20 17 8.41V15h2V5z"];
pub const MD_CROP_SQUARE: &[&str] = &["M18 4H6c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h12c1.1 0 2-.9 2-2V6c0-1.1-.9-2-2-2m0 14H6V6h12z"];
pub const MD_OUTLINE_CIRCLE: &[&str] = &["M12 2C6.47 2 2 6.47 2 12s4.47 10 10 10 10-4.47 10-10S17.53 2 12 2m0 18c-4.42 0-8-3.58-8-8s3.58-8 8-8 8 3.58 8 8-3.58 8-8 8"];
pub const MD_TEXT_FIELDS: &[&str] = &["M2.5 4v3h5v12h3V7h5V4zm19 5h-9v3h3v7h3v-7h3z"];

/// MdCardGiftcard (react-icons/md, viewBox 0 0 24 24)
pub const MD_CARD_GIFTCARD: &[&str] = &["M20 6h-2.18c.11-.31.18-.65.18-1a2.996 2.996 0 0 0-5.5-1.65l-.5.67-.5-.68C10.96 2.54 10.05 2 9 2 7.34 2 6 3.34 6 5c0 .35.07.69.18 1H4c-1.11 0-1.99.89-1.99 2L2 19c0 1.11.89 2 2 2h16c1.11 0 2-.89 2-2V8c0-1.11-.89-2-2-2m-5-2c.55 0 1 .45 1 1s-.45 1-1 1-1-.45-1-1 .45-1 1-1M9 4c.55 0 1 .45 1 1s-.45 1-1 1-1-.45-1-1 .45-1 1-1m11 15H4v-2h16zm0-5H4V8h5.08L7 10.83 8.62 12 11 8.76l1-1.36 1 1.36L15.38 12 17 10.83 14.92 8H20z"];
/// MdOutlineSettings (react-icons/md, viewBox 0 0 24 24)
pub const MD_OUTLINE_SETTINGS: &[&str] = &["M19.43 12.98c.04-.32.07-.64.07-.98s-.03-.66-.07-.98l2.11-1.65c.19-.15.24-.42.12-.64l-2-3.46a.5.5 0 0 0-.61-.22l-2.49 1c-.52-.4-1.08-.73-1.69-.98l-.38-2.65A.49.49 0 0 0 14 2h-4c-.25 0-.46.18-.49.42l-.38 2.65c-.61.25-1.17.59-1.69.98l-2.49-1a.6.6 0 0 0-.18-.03c-.17 0-.34.09-.43.25l-2 3.46c-.13.22-.07.49.12.64l2.11 1.65c-.04.32-.07.65-.07.98s.03.66.07.98l-2.11 1.65c-.19.15-.24.42-.12.64l2 3.46a.5.5 0 0 0 .61.22l2.49-1c.52.4 1.08.73 1.69.98l.38 2.65c.03.24.24.42.49.42h4c.25 0 .46-.18.49-.42l.38-2.65c.61-.25 1.17-.59 1.69-.98l2.49 1q.09.03.18.03c.17 0 .34-.09.43-.25l2-3.46c.12-.22.07-.49-.12-.64zm-1.98-1.71c.04.31.05.52.05.73s-.02.43-.05.73l-.14 1.13.89.7 1.08.84-.7 1.21-1.27-.51-1.04-.42-.9.68c-.43.32-.84.56-1.25.73l-1.06.43-.16 1.13-.2 1.35h-1.4l-.19-1.35-.16-1.13-1.06-.43c-.43-.18-.83-.41-1.23-.71l-.91-.7-1.06.43-1.27.51-.7-1.21 1.08-.84.89-.7-.14-1.13c-.03-.31-.05-.54-.05-.74s.02-.43.05-.73l.14-1.13-.89-.7-1.08-.84.7-1.21 1.27.51 1.04.42.9-.68c.43-.32.84-.56 1.25-.73l1.06-.43.16-1.13.2-1.35h1.39l.19 1.35.16 1.13 1.06.43c.43.18.83.41 1.23.71l.91.7 1.06-.43 1.27-.51.7 1.21-1.07.85-.89.7zM12 8c-2.21 0-4 1.79-4 4s1.79 4 4 4 4-1.79 4-4-1.79-4-4-4m0 6c-1.1 0-2-.9-2-2s.9-2 2-2 2 .9 2 2-.9 2-2 2"];

/// MdSettings (react-icons/md, viewBox 0 0 24 24)
pub const MD_SETTINGS: &[&str] = &["M19.14 12.94c.04-.3.06-.61.06-.94 0-.32-.02-.64-.07-.94l2.03-1.58a.49.49 0 0 0 .12-.61l-1.92-3.32a.49.49 0 0 0-.59-.22l-2.39.96c-.5-.38-1.03-.7-1.62-.94l-.36-2.54a.484.484 0 0 0-.48-.41h-3.84c-.24 0-.43.17-.47.41l-.36 2.54c-.59.24-1.13.57-1.62.94l-2.39-.96c-.22-.08-.47 0-.59.22L2.74 8.87c-.12.21-.08.47.12.61l2.03 1.58c-.05.3-.09.63-.09.94s.02.64.07.94l-2.03 1.58a.49.49 0 0 0-.12.61l1.92 3.32c.12.22.37.29.59.22l2.39-.96c.5.38 1.03.7 1.62.94l.36 2.54c.05.24.24.41.48.41h3.84c.24 0 .44-.17.47-.41l.36-2.54c.59-.24 1.13-.56 1.62-.94l2.39.96c.22.08.47 0 .59-.22l1.92-3.32c.12-.22.07-.47-.12-.61zM12 15.6c-1.98 0-3.6-1.62-3.6-3.6s1.62-3.6 3.6-3.6 3.6 1.62 3.6 3.6-1.62 3.6-3.6 3.6"];
/// MdSearch (react-icons/md, viewBox 0 0 24 24)
pub const MD_SEARCH: &[&str] = &["M15.5 14h-.79l-.28-.27A6.47 6.47 0 0 0 16 9.5 6.5 6.5 0 1 0 9.5 16c1.61 0 3.09-.59 4.23-1.57l.27.28v.79l5 4.99L20.49 19zm-6 0C7.01 14 5 11.99 5 9.5S7.01 5 9.5 5 14 7.01 14 9.5 11.99 14 9.5 14"];
/// MdAlternateEmail (react-icons/md, viewBox 0 0 24 24)
pub const MD_ALTERNATE_EMAIL: &[&str] = &["M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10h5v-2h-5c-4.34 0-8-3.66-8-8s3.66-8 8-8 8 3.66 8 8v1.43c0 .79-.71 1.57-1.5 1.57s-1.5-.78-1.5-1.57V12c0-2.76-2.24-5-5-5s-5 2.24-5 5 2.24 5 5 5c1.38 0 2.64-.56 3.54-1.47.65.89 1.77 1.47 2.96 1.47 1.97 0 3.5-1.6 3.5-3.57V12c0-5.52-4.48-10-10-10m0 13c-1.66 0-3-1.34-3-3s1.34-3 3-3 3 1.34 3 3-1.34 3-3 3"];
/// MdSend (react-icons/md, viewBox 0 0 24 24)
pub const MD_SEND: &[&str] = &["M2.01 21 23 12 2.01 3 2 10l15 2-15 2z"];
/// MdEdit (react-icons/md, viewBox 0 0 24 24)
pub const MD_EDIT: &[&str] = &["M3 17.25V21h3.75L17.81 9.94l-3.75-3.75zM20.71 7.04a.996.996 0 0 0 0-1.41l-2.34-2.34a.996.996 0 0 0-1.41 0l-1.83 1.83 3.75 3.75z"];
/// MdPushPin (react-icons/md, viewBox 0 0 24 24)
pub const MD_PUSH_PIN: &[&str] = &["M16 9V4h1c.55 0 1-.45 1-1s-.45-1-1-1H7c-.55 0-1 .45-1 1s.45 1 1 1h1v5c0 1.66-1.34 3-3 3v2h5.97v7l1 1 1-1v-7H19v-2c-1.66 0-3-1.34-3-3"];
/// MdCallEnd (react-icons/md, viewBox 0 0 24 24)
pub const MD_CALL_END: &[&str] = &["M12 9c-1.6 0-3.15.25-4.6.72v3.1c0 .39-.23.74-.56.9-.98.49-1.87 1.12-2.66 1.85-.18.18-.43.28-.7.28-.28 0-.53-.11-.71-.29L.29 13.08a.96.96 0 0 1-.29-.7c0-.28.11-.53.29-.71C3.34 8.78 7.46 7 12 7s8.66 1.78 11.71 4.67c.18.18.29.43.29.71s-.11.53-.29.71l-2.48 2.48c-.18.18-.43.29-.71.29-.27 0-.52-.11-.7-.28a11.3 11.3 0 0 0-2.67-1.85 1 1 0 0 1-.56-.9v-3.1C15.15 9.25 13.6 9 12 9"];

/// MdAdd (react-icons/md, viewBox 0 0 24 24)
pub const MD_ADD: &[&str] = &["M19 13h-6v6h-2v-6H5v-2h6V5h2v6h6z"];

/// MdVolumeUp (react-icons/md, viewBox 0 0 24 24)
pub const MD_VOLUME_UP: &[&str] = &["M3 9v6h4l5 5V4L7 9zm13.5 3A4.5 4.5 0 0 0 14 7.97v8.05c1.48-.73 2.5-2.25 2.5-4.02M14 3.23v2.06c2.89.86 5 3.54 5 6.71s-2.11 5.85-5 6.71v2.06c4.01-.91 7-4.49 7-8.77s-2.99-7.86-7-8.77"];
/// MdChevronLeft (react-icons/md, viewBox 0 0 24 24)
pub const MD_CHEVRON_LEFT: &[&str] = &["M15.41 7.41 14 6l-6 6 6 6 1.41-1.41L10.83 12z"];

/// MdFavorite (react-icons/md, viewBox 0 0 24 24)
pub const MD_FAVORITE: &[&str] = &["m12 21.35-1.45-1.32C5.4 15.36 2 12.28 2 8.5 2 5.42 4.42 3 7.5 3c1.74 0 3.41.81 4.5 2.09C13.09 3.81 14.76 3 16.5 3 19.58 3 22 5.42 22 8.5c0 3.78-3.4 6.86-8.55 11.54z"];
/// MdFavoriteBorder (react-icons/md, viewBox 0 0 24 24)
pub const MD_FAVORITE_BORDER: &[&str] = &["M16.5 3c-1.74 0-3.41.81-4.5 2.09C10.91 3.81 9.24 3 7.5 3 4.42 3 2 5.42 2 8.5c0 3.78 3.4 6.86 8.55 11.54L12 21.35l1.45-1.32C18.6 15.36 22 12.28 22 8.5 22 5.42 19.58 3 16.5 3m-4.4 15.55-.1.1-.1-.1C7.14 14.24 4 11.39 4 8.5 4 6.5 5.5 5 7.5 5c1.54 0 3.04.99 3.57 2.36h1.87C13.46 5.99 14.96 5 16.5 5c2 0 3.5 1.5 3.5 3.5 0 2.89-3.14 5.74-7.9 10.05"];
/// MdVisibility (react-icons/md, viewBox 0 0 24 24)
pub const MD_VISIBILITY: &[&str] = &["M12 4.5C7 4.5 2.73 7.61 1 12c1.73 4.39 6 7.5 11 7.5s9.27-3.11 11-7.5c-1.73-4.39-6-7.5-11-7.5M12 17c-2.76 0-5-2.24-5-5s2.24-5 5-5 5 2.24 5 5-2.24 5-5 5m0-8c-1.66 0-3 1.34-3 3s1.34 3 3 3 3-1.34 3-3-1.34-3-3-3"];
/// MdPeople (react-icons/md, viewBox 0 0 24 24)
pub const MD_PEOPLE: &[&str] = &["M16 11c1.66 0 2.99-1.34 2.99-3S17.66 5 16 5s-3 1.34-3 3 1.34 3 3 3m-8 0c1.66 0 2.99-1.34 2.99-3S9.66 5 8 5 5 6.34 5 8s1.34 3 3 3m0 2c-2.33 0-7 1.17-7 3.5V19h14v-2.5c0-2.33-4.67-3.5-7-3.5m8 0c-.29 0-.62.02-.97.05 1.16.84 1.97 1.97 1.97 3.45V19h6v-2.5c0-2.33-4.67-3.5-7-3.5"];

/// MdHome (react-icons/md, viewBox 0 0 24 24)
pub const MD_HOME: &[&str] = &["M10 20v-6h4v6h5v-8h3L12 3 2 12h3v8z"];
/// MdMicOff (react-icons/md, viewBox 0 0 24 24)
pub const MD_MIC_OFF: &[&str] = &["M19 11h-1.7c0 .74-.16 1.43-.43 2.05l1.23 1.23c.56-.98.9-2.09.9-3.28m-4.02.17c0-.06.02-.11.02-.17V5c0-1.66-1.34-3-3-3S9 3.34 9 5v.18zM4.27 3 3 4.27l6.01 6.01V11c0 1.66 1.33 3 2.99 3 .22 0 .44-.03.65-.08l1.66 1.66c-.71.33-1.5.52-2.31.52-2.76 0-5.3-2.1-5.3-5.1H5c0 3.41 2.72 6.23 6 6.72V21h2v-3.28c.91-.13 1.77-.45 2.54-.9L19.73 21 21 19.73z"];
/// MdHeadsetOff (react-icons/md, viewBox 0 0 24 24)
pub const MD_HEADSET_OFF: &[&str] = &["M12 4c3.87 0 7 3.13 7 7v2h-2.92L21 17.92V11a9 9 0 0 0-9-9c-1.95 0-3.76.62-5.23 1.68l1.44 1.44A6.9 6.9 0 0 1 12 4M2.27 1.72 1 3l3.33 3.32A8.9 8.9 0 0 0 3 11v7c0 1.66 1.34 3 3 3h3v-8H5v-2c0-1.17.29-2.26.79-3.22L15 17v4h3c.3 0 .59-.06.86-.14L21 23l1.27-1.27z"];
/// MdVideocam (react-icons/md, viewBox 0 0 24 24)
pub const MD_VIDEOCAM: &[&str] = &["M17 10.5V7c0-.55-.45-1-1-1H4c-.55 0-1 .45-1 1v10c0 .55.45 1 1 1h12c.55 0 1-.45 1-1v-3.5l4 4v-11z"];
/// MdLogout (react-icons/md, viewBox 0 0 24 24)
pub const MD_LOGOUT: &[&str] = &["m17 7-1.41 1.41L18.17 11H8v2h10.17l-2.58 2.58L17 17l5-5zM4 5h8V3H4c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h8v-2H4z"];
/// MdPublic (react-icons/md, viewBox 0 0 24 24)
pub const MD_PUBLIC: &[&str] = &["M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2m-1 17.93c-3.95-.49-7-3.85-7-7.93 0-.62.08-1.21.21-1.79L9 15v1c0 1.1.9 2 2 2zm6.9-2.54c-.26-.81-1-1.39-1.9-1.39h-1v-3c0-.55-.45-1-1-1H8v-2h2c.55 0 1-.45 1-1V7h2c1.1 0 2-.9 2-2v-.41c2.93 1.19 5 4.06 5 7.41 0 2.08-.8 3.97-2.1 5.39"];
/// MdTag (react-icons/md, viewBox 0 0 24 24)
pub const MD_TAG: &[&str] = &["M20 10V8h-4V4h-2v4h-4V4H8v4H4v2h4v4H4v2h4v4h2v-4h4v4h2v-4h4v-2h-4v-4zm-6 4h-4v-4h4z"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_lines_curves_and_arcs() {
        let polys = flatten("M2 2h20v20H2z");
        assert_eq!(polys.len(), 1);
        assert_eq!(polys[0].len(), 4);
        assert_ne!(winding(12.0, 12.0, &polys), 0);
        assert_eq!(winding(1.0, 1.0, &polys), 0);
        // O cabo da chave do MdHandyman tem um arco e uma curva.
        let polys = flatten(MD_HANDYMAN[0]);
        assert_eq!(polys.len(), 1);
        assert!(polys[0].len() > 8);
        assert_ne!(winding(17.0, 17.0, &polys), 0, "inside the handle");
        // Subcaminhos separados (MdChecklist: 4 pecas).
        assert_eq!(flatten(MD_CHECKLIST[0]).len(), 4);
    }
}

// --- Plataformas dos popups de midia (react-icons: FaYoutube 576x512, FaTwitch 512, SiKick 24, FaSpotify 496x512)
pub const FA_YOUTUBE: &[&str] = &["M549.655 124.083c-6.281-23.65-24.787-42.276-48.284-48.597C458.781 64 288 64 288 64S117.22 64 74.629 75.486c-23.497 6.322-42.003 24.947-48.284 48.597-11.412 42.867-11.412 132.305-11.412 132.305s0 89.438 11.412 132.305c6.281 23.65 24.787 41.5 48.284 47.821C117.22 448 288 448 288 448s170.78 0 213.371-11.486c23.497-6.321 42.003-24.171 48.284-47.821 11.412-42.867 11.412-132.305 11.412-132.305s0-89.438-11.412-132.305zm-317.51 213.508V175.185l142.739 81.205-142.739 81.201z"];
pub const FA_TWITCH: &[&str] = &["M391.17 103.47H352.54v109.7h38.63ZM285 103H246.37V212.75H285ZM120.83 0 24.31 91.42V420.58H140.14V512l96.53-91.42h77.25L487.69 256V0ZM449.07 237.75l-77.22 73.12H294.61l-67.6 64v-64H140.14V36.58H449.07Z"];
pub const SI_KICK: &[&str] = &["M1.333 0h8v5.333H12V2.667h2.667V0h8v8H20v2.667h-2.667v2.666H20V16h2.667v8h-8v-2.667H12v-2.666H9.333V24h-8Z"];
pub const FA_SPOTIFY: &[&str] = &["M248 8C111.1 8 0 119.1 0 256s111.1 248 248 248 248-111.1 248-248S384.9 8 248 8zm100.7 364.9c-4.2 0-6.8-1.3-10.7-3.6-62.4-37.6-135-39.2-206.7-24.5-3.9 1-9 2.6-11.9 2.6-9.7 0-15.8-7.7-15.8-15.8 0-10.3 6.1-15.2 13.6-16.8 81.9-18.1 165.6-16.5 237 26.2 6.1 3.9 9.7 7.4 9.7 16.5s-7.1 15.4-15.2 15.4zm26.9-65.6c-5.2 0-8.7-2.3-12.3-4.2-62.5-37-155.7-51.9-238.6-29.4-4.8 1.3-7.4 2.6-11.9 2.6-10.7 0-19.4-8.7-19.4-19.4s5.2-17.8 15.5-20.7c27.8-7.8 56.2-13.6 97.8-13.6 64.9 0 127.6 16.1 177 45.5 8.1 4.8 11.3 11 11.3 19.7-.1 10.8-8.5 19.5-19.4 19.5zm31-76.2c-5.2 0-8.4-1.3-12.9-3.9-71.2-42.5-198.5-52.7-280.9-29.7-3.6 1-8.1 2.6-12.9 2.6-13.2 0-23.3-10.3-23.3-23.6 0-13.6 8.4-21.3 17.4-23.9 35.2-10.3 74.6-15.2 117.5-15.2 73 0 149.5 15.2 205.4 47.8 7.8 4.5 12.9 10.7 12.9 22.6 0 13.6-11 23.3-23.2 23.3z"];
// --- Menu "Mais opcoes" da sala
/// MdTranslate (viewBox 24)
pub const MD_TRANSLATE: &[&str] = &["M12.87 15.07l-2.54-2.51.03-.03A17.52 17.52 0 0 0 14.07 6H17V4h-7V2H8v2H1v1.99h11.17C11.5 7.92 10.44 9.75 9 11.35 8.07 10.32 7.3 9.19 6.69 8h-2c.73 1.63 1.73 3.17 2.98 4.56l-5.09 5.02L4 19l5-5 3.11 3.11.76-2.04zM18.5 10h-2L12 22h2l1.12-3h4.75L21 22h2l-4.5-12zm-2.62 7l1.62-4.33L19.12 17h-3.24z"];
/// MdMouse (viewBox 24)
pub const MD_MOUSE: &[&str] = &["M13 1.07V9h7c0-4.08-3.05-7.44-7-7.93zM4 15c0 4.42 3.58 8 8 8s8-3.58 8-8v-4H4v4zm7-13.93C7.05 1.56 4 4.92 4 9h7V1.07z"];
/// BsShop (viewBox 16)
pub const BS_SHOP: &[&str] = &["M2.97 1.35A1 1 0 0 1 3.73 1h8.54a1 1 0 0 1 .76.35l2.609 3.044A1.5 1.5 0 0 1 16 5.37v.255a2.375 2.375 0 0 1-4.25 1.458A2.37 2.37 0 0 1 9.875 8 2.37 2.37 0 0 1 8 7.083 2.37 2.37 0 0 1 6.125 8a2.37 2.37 0 0 1-1.875-.917A2.375 2.375 0 0 1 0 5.625V5.37a1.5 1.5 0 0 1 .361-.976zm1.78 4.275a1.375 1.375 0 0 0 2.75 0 .5.5 0 0 1 1 0 1.375 1.375 0 0 0 2.75 0 .5.5 0 0 1 1 0 1.375 1.375 0 1 0 2.75 0V5.37a.5.5 0 0 0-.12-.325L12.27 2H3.73L1.12 5.045A.5.5 0 0 0 1 5.37v.255a1.375 1.375 0 0 0 2.75 0 .5.5 0 0 1 1 0M1.5 8.5A.5.5 0 0 1 2 9v6h1v-5a1 1 0 0 1 1-1h3a1 1 0 0 1 1 1v5h6V9a.5.5 0 0 1 1 0v6h.5a.5.5 0 0 1 0 1H.5a.5.5 0 0 1 0-1H1V9a.5.5 0 0 1 .5-.5M4 15h3v-5H4zm5-5a1 1 0 0 1 1-1h2a1 1 0 0 1 1 1v3a1 1 0 0 1-1 1h-2a1 1 0 0 1-1-1zm3 0h-2v3h2z"];
