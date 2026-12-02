//! Gerador QR Code puro em Rust (ISO 18004 Byte mode, ECC-L, Versoes 1..=6) sem crates extras.

pub struct QrMatrix {
    pub size: usize,
    pub modules: Vec<bool>, // true = escuro, false = claro
}

impl QrMatrix {
    #[inline]
    pub fn get(&self, r: usize, c: usize) -> bool {
        self.modules.get(r * self.size + c).copied().unwrap_or(false)
    }
}

struct VersionSpec {
    version: usize,
    data_bytes: usize,
    ec_per_block: usize,
    blocks: usize,
    align_pos: &'static [usize],
}

const VERSIONS: [VersionSpec; 6] = [
    VersionSpec { version: 1, data_bytes: 19,  ec_per_block: 7,  blocks: 1, align_pos: &[] },
    VersionSpec { version: 2, data_bytes: 34,  ec_per_block: 10, blocks: 1, align_pos: &[6, 18] },
    VersionSpec { version: 3, data_bytes: 55,  ec_per_block: 15, blocks: 1, align_pos: &[6, 22] },
    VersionSpec { version: 4, data_bytes: 80,  ec_per_block: 20, blocks: 1, align_pos: &[6, 26] },
    VersionSpec { version: 5, data_bytes: 108, ec_per_block: 26, blocks: 1, align_pos: &[6, 30] },
    VersionSpec { version: 6, data_bytes: 136, ec_per_block: 18, blocks: 2, align_pos: &[6, 34] },
];

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut r = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            r ^= a;
        }
        let hi = (a & 0x80) != 0;
        a <<= 1;
        if hi {
            a ^= 0x1D; // x^8 + x^4 + x^3 + x^2 + 1
        }
        b >>= 1;
    }
    r
}

fn gf_pow(exp: usize) -> u8 {
    let mut r = 1u8;
    for _ in 0..(exp % 255) {
        r = gf_mul(r, 2);
    }
    r
}

fn rs_generator(ec_len: usize) -> Vec<u8> {
    let mut poly = vec![1u8];
    for i in 0..ec_len {
        let root = gf_pow(i);
        let mut next = vec![0u8; poly.len() + 1];
        for (j, &c) in poly.iter().enumerate() {
            next[j] ^= c;
            next[j + 1] ^= gf_mul(c, root);
        }
        poly = next;
    }
    poly
}

fn rs_remainder(data: &[u8], ec_len: usize) -> Vec<u8> {
    let gen = rs_generator(ec_len);
    let mut msg = vec![0u8; data.len() + ec_len];
    msg[..data.len()].copy_from_slice(data);
    for i in 0..data.len() {
        let coef = msg[i];
        if coef != 0 {
            for j in 1..gen.len() {
                msg[i + j] ^= gf_mul(gen[j], coef);
            }
        }
    }
    msg[data.len()..].to_vec()
}

fn push_bits(bits: &mut Vec<u8>, val: u32, count: usize) {
    for i in (0..count).rev() {
        bits.push(((val >> i) & 1) as u8);
    }
}

fn encode_codewords(payload: &[u8], spec: &VersionSpec) -> Vec<u8> {
    let mut bits = Vec::with_capacity(spec.data_bytes * 8);
    push_bits(&mut bits, 0b0100, 4); // Byte mode
    push_bits(&mut bits, payload.len() as u32, 8);
    for &b in payload {
        push_bits(&mut bits, b as u32, 8);
    }
    let max_bits = spec.data_bytes * 8;
    let term = (max_bits - bits.len()).min(4);
    push_bits(&mut bits, 0, term);
    while bits.len() % 8 != 0 {
        bits.push(0);
    }
    let mut data_cw = Vec::with_capacity(spec.data_bytes);
    for chunk in bits.chunks_exact(8) {
        let mut byte = 0u8;
        for &b in chunk {
            byte = (byte << 1) | b;
        }
        data_cw.push(byte);
    }
    let pad = [0xECu8, 0x11u8];
    let mut pi = 0usize;
    while data_cw.len() < spec.data_bytes {
        data_cw.push(pad[pi & 1]);
        pi += 1;
    }

    let blk_sz = spec.data_bytes / spec.blocks;
    let mut data_blocks = Vec::with_capacity(spec.blocks);
    let mut ec_blocks = Vec::with_capacity(spec.blocks);
    for b in 0..spec.blocks {
        let slice = &data_cw[b * blk_sz..(b + 1) * blk_sz];
        data_blocks.push(slice);
        ec_blocks.push(rs_remainder(slice, spec.ec_per_block));
    }

    let mut out = Vec::with_capacity(spec.data_bytes + spec.blocks * spec.ec_per_block);
    for i in 0..blk_sz {
        for blk in &data_blocks {
            out.push(blk[i]);
        }
    }
    for i in 0..spec.ec_per_block {
        for ec in &ec_blocks {
            out.push(ec[i]);
        }
    }
    out
}

fn place_finder(grid: &mut [Option<bool>], size: usize, top: usize, left: usize) {
    for dy in -1isize..=7 {
        let r = top as isize + dy;
        if r < 0 || r >= size as isize {
            continue;
        }
        for dx in -1isize..=7 {
            let c = left as isize + dx;
            if c < 0 || c >= size as isize {
                continue;
            }
            let dark = if (0..=6).contains(&dy) && (0..=6).contains(&dx) {
                dy == 0
                    || dy == 6
                    || dx == 0
                    || dx == 6
                    || ((2..=4).contains(&dy) && (2..=4).contains(&dx))
            } else {
                false
            };
            grid[(r as usize) * size + (c as usize)] = Some(dark);
        }
    }
}

fn place_alignment(grid: &mut [Option<bool>], size: usize, cy: usize, cx: usize) {
    for dy in 0..5 {
        for dx in 0..5 {
            let r = cy + dy - 2;
            let c = cx + dx - 2;
            if grid[r * size + c].is_some() {
                return;
            }
        }
    }
    for dy in 0..5 {
        for dx in 0..5 {
            let dark = dy == 0 || dy == 4 || dx == 0 || dx == 4 || (dy == 2 && dx == 2);
            grid[(cy + dy - 2) * size + (cx + dx - 2)] = Some(dark);
        }
    }
}

fn format_bits_ecc_l(mask: u16) -> u16 {
    let data = 0b01000u16 | (mask & 7); // ECC-L = 01
    let mut rem = data << 10;
    for bit in (10..=14).rev() {
        if ((rem >> bit) & 1) != 0 {
            rem ^= 0b10100110111 << (bit - 10);
        }
    }
    ((data << 10) | rem) ^ 0x5412
}

fn apply_format(modules: &mut [bool], size: usize, mask: u16) {
    let bits = format_bits_ecc_l(mask);
    for i in 0..15 {
        let dark = ((bits >> i) & 1) != 0;
        // Top-left horizontal & bottom-left vertical
        if i < 6 {
            modules[i * size + 8] = dark;
        } else if i < 8 {
            modules[(i + 1) * size + 8] = dark;
        } else {
            modules[(size - 15 + i) * size + 8] = dark;
        }
        // Top-right horizontal & top-left vertical
        if i < 8 {
            modules[8 * size + (size - 1 - i)] = dark;
        } else if i < 9 {
            modules[8 * size + 7] = dark;
        } else {
            modules[8 * size + (14 - i)] = dark;
        }
    }
}

pub fn encode_qr(text: &str) -> Result<QrMatrix, String> {
    let bytes = text.as_bytes();
    let Some(spec) = VERSIONS.iter().find(|v| bytes.len() + 2 <= v.data_bytes) else {
        return Err("Texto longo demais para QR compacto.".to_string());
    };
    let size = 17 + spec.version * 4;
    let mut grid: Vec<Option<bool>> = vec![None; size * size];

    place_finder(&mut grid, size, 0, 0);
    place_finder(&mut grid, size, 0, size - 7);
    place_finder(&mut grid, size, size - 7, 0);

    for &ay in spec.align_pos {
        for &ax in spec.align_pos {
            place_alignment(&mut grid, size, ay, ax);
        }
    }

    for i in 8..(size - 8) {
        let dark = i % 2 == 0;
        if grid[6 * size + i].is_none() {
            grid[6 * size + i] = Some(dark);
        }
        if grid[i * size + 6].is_none() {
            grid[i * size + 6] = Some(dark);
        }
    }
    grid[(4 * spec.version + 9) * size + 8] = Some(true); // Dark module

    // Reserva area de format info antes de posicionar dados
    let mut is_fn = vec![false; size * size];
    for (idx, cell) in grid.iter().enumerate() {
        if cell.is_some() {
            is_fn[idx] = true;
        }
    }
    for i in 0..9 {
        is_fn[8 * size + i] = true;
        is_fn[i * size + 8] = true;
    }
    for i in 0..8 {
        is_fn[8 * size + (size - 1 - i)] = true;
        is_fn[(size - 1 - i) * size + 8] = true;
    }

    let codewords = encode_codewords(bytes, spec);
    let mut bit_idx = 0usize;
    let total_bits = codewords.len() * 8;
    let mut col = (size - 1) as isize;
    let mut upward = true;

    while col > 0 {
        if col == 6 {
            col -= 1;
        }
        for step in 0..size {
            let r = if upward { size - 1 - step } else { step };
            for dx in 0..2 {
                let c = (col - dx) as usize;
                let idx = r * size + c;
                if !is_fn[idx] {
                    let bit = if bit_idx < total_bits {
                        let cw = codewords[bit_idx / 8];
                        ((cw >> (7 - (bit_idx % 8))) & 1) != 0
                    } else {
                        false
                    };
                    bit_idx += 1;
                    grid[idx] = Some(bit);
                }
            }
        }
        col -= 2;
        upward = !upward;
    }

    // Escolhe melhor mascara (0..8) por balanco simples de modulos escuros/alternancia
    let mut best_modules = Vec::new();
    let mut best_score = usize::MAX;
    for mask in 0u16..8 {
        let mut cand = vec![false; size * size];
        for r in 0..size {
            for c in 0..size {
                let idx = r * size + c;
                let mut v = grid[idx].unwrap_or(false);
                if !is_fn[idx] {
                    let flip = match mask {
                        0 => (r + c) % 2 == 0,
                        1 => r % 2 == 0,
                        2 => c % 3 == 0,
                        3 => (r + c) % 3 == 0,
                        4 => ((r / 2) + (c / 3)) % 2 == 0,
                        5 => ((r * c) % 2) + ((r * c) % 3) == 0,
                        6 => (((r * c) % 2) + ((r * c) % 3)) % 2 == 0,
                        _ => (((r + c) % 2) + ((r * c) % 3)) % 2 == 0,
                    };
                    if flip {
                        v = !v;
                    }
                }
                cand[idx] = v;
            }
        }
        apply_format(&mut cand, size, mask);

        let dark_count = cand.iter().filter(|&&b| b).count();
        let balance_pen = dark_count.abs_diff((size * size) / 2);
        let mut run_pen = 0usize;
        for r in 0..size {
            let mut run = 1usize;
            for c in 1..size {
                if cand[r * size + c] == cand[r * size + c - 1] {
                    run += 1;
                    if run == 5 {
                        run_pen += 3;
                    } else if run > 5 {
                        run_pen += 1;
                    }
                } else {
                    run = 1;
                }
            }
        }
        let score = balance_pen + run_pen;
        if score < best_score {
            best_score = score;
            best_modules = cand;
        }
    }

    Ok(QrMatrix {
        size,
        modules: best_modules,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_qr_for_cam_url() {
        let qr = encode_qr("https://golive.nemtudo.me/cam/abcdef1234567890").expect("qr ok");
        assert!(qr.size >= 29 && qr.size <= 41);
        assert_eq!(qr.modules.len(), qr.size * qr.size);
        // Finder top-left border must be dark, inner ring light, center dark
        assert!(qr.get(0, 0));
        assert!(!qr.get(1, 1));
        assert!(qr.get(3, 3));
        // Separadores brancos obrigatorios ao redor dos 3 finders (ISO 18004)
        for i in 0..8 {
            assert!(!qr.get(i, 7), "top-left right separator ({i}, 7) must be light");
            assert!(!qr.get(7, i), "top-left bottom separator (7, {i}) must be light");
            assert!(!qr.get(i, qr.size - 8), "top-right left separator must be light");
            assert!(!qr.get(7, qr.size - 1 - i), "top-right bottom separator must be light");
            assert!(!qr.get(qr.size - 8, i), "bottom-left top separator must be light");
            assert!(!qr.get(qr.size - 1 - i, 7), "bottom-left right separator must be light");
        }
        // Dark module fixed position
        let ver = (qr.size - 17) / 4;
        assert!(qr.get(4 * ver + 9, 8));
    }
}
