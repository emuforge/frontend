//! Pure-Rust ISO/IEC 18004 QR code encoder (byte mode, UTF-8) and `emuserver` pairing string
//! helpers, adapted from sealskin's MPL-2.0 encoder (`client/src/lib/qr.ts`).
//!
//! Renders crisp integer-snapped QR modules onto a light rounded quiet-zone card directly on
//! [`Canvas`] so phone cameras scan cleanly from both dark and light UI themes with zero external
//! dependencies or network requests.

use crate::draw::{Canvas, Rect, Rgba};

/// Error correction level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ecc {
    /// Recovers ~7% damage.
    L,
    /// Recovers ~15% damage (default for pairing codes).
    M,
    /// Recovers ~25% damage.
    Q,
    /// Recovers ~30% damage.
    H,
}

impl Ecc {
    const fn ordinal(self) -> usize {
        match self {
            Self::L => 0,
            Self::M => 1,
            Self::Q => 2,
            Self::H => 3,
        }
    }

    const fn format_bits(self) -> u32 {
        match self {
            Self::L => 1,
            Self::M => 0,
            Self::Q => 3,
            Self::H => 2,
        }
    }
}

const ECC_CODEWORDS_PER_BLOCK: [[usize; 41]; 4] = [
    [
        0, 7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28,
        30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
    [
        0, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28,
        28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28,
    ],
    [
        0, 13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30,
        30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
    [
        0, 17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24,
        30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30,
    ],
];

const NUM_ECC_BLOCKS: [[usize; 41]; 4] = [
    [
        0, 1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13,
        14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25,
    ],
    [
        0, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21,
        23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49,
    ],
    [
        0, 1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29,
        34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68,
    ],
    [
        0, 1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32,
        35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81,
    ],
];

const PENALTY_N1: i32 = 3;
const PENALTY_N2: i32 = 3;
const PENALTY_N3: i32 = 40;
const PENALTY_N4: i32 = 10;

/// Encoded QR symbol matrix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrCode {
    /// QR version (`1..=40`).
    pub version: usize,
    /// Modules along each side (`version * 4 + 17`).
    pub size: usize,
    /// Row-major module grid (`true` = dark).
    pub modules: Vec<bool>,
}

impl QrCode {
    /// Encodes `text` (UTF-8 byte mode) using error correction level `ecc`.
    pub fn encode(text: &str, ecc: Ecc) -> Option<Self> {
        let bytes = text.as_bytes();
        let mut version = 1;
        while data_codewords(version, ecc) * 8 < 4 + count_bits(version) + bytes.len() * 8 {
            if version >= 40 {
                return None;
            }
            version += 1;
        }
        let mut sym = Symbol::new(version, ecc);
        sym.draw_function_patterns();
        let data = data_bits(bytes, version, ecc);
        let interleaved = interleave(&data, version, ecc);
        sym.draw_codewords(&interleaved);

        let mut best_mask = 0u32;
        let mut best_penalty = i32::MAX;
        for mask in 0..8u32 {
            sym.apply_mask(mask);
            sym.draw_format_bits(mask);
            let p = sym.penalty();
            if p < best_penalty {
                best_penalty = p;
                best_mask = mask;
            }
            sym.apply_mask(mask);
        }
        sym.apply_mask(best_mask);
        sym.draw_format_bits(best_mask);
        Some(Self { version, size: sym.size, modules: sym.modules })
    }

    /// Returns whether the module at `(x, y)` is dark.
    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.modules[y * self.size + x]
    }
}

/// Renders `qr` centered inside `bounds` on a crisp white rounded quiet-zone card.
pub fn draw_qr(canvas: &mut Canvas<'_>, bounds: Rect, qr: &QrCode, quiet: usize) {
    let span = (qr.size + quiet * 2) as f32;
    let side = bounds.w.min(bounds.h);
    let cell = (side / span).floor().max(1.0);
    let actual = cell * span;
    let ox = (bounds.x + (bounds.w - actual) * 0.5).floor();
    let oy = (bounds.y + (bounds.h - actual) * 0.5).floor();

    canvas.rounded(
        Rect::new(ox, oy, actual, actual),
        (cell * 1.6).clamp(4.0, 12.0),
        Rgba(255, 255, 255, 255),
    );
    let dark = Rgba(12, 16, 24, 255);
    let q = quiet as f32;
    for y in 0..qr.size {
        for x in 0..qr.size {
            if qr.is_dark(x, y) {
                canvas.fill(
                    Rect::new(ox + (x as f32 + q) * cell, oy + (y as f32 + q) * cell, cell, cell),
                    dark,
                );
            }
        }
    }
}

/// **A QR code as a picture (PNG) to send to somebody**: large, on white, with what it is for under it.
/// `None` for a text that is too long.
pub fn picture(text: &str, words: [&str; 2]) -> Option<Vec<u8>> {
    const SIDE: u32 = 1200;
    const FOOT: u32 = 180;
    let qr = QrCode::encode(text, Ecc::M)?;
    let size = (SIDE, SIDE + FOOT);
    let mut rgba = vec![255; size.0 as usize * size.1 as usize * 4];
    let mut canvas = Canvas::new(&mut rgba, size);
    draw_qr(&mut canvas, Rect::new(0.0, 0.0, SIDE as f32, SIDE as f32), &qr, 4);
    let mut font = crate::draw::Text::new();
    let faces = [(44.0, crate::draw::Face::Bold), (32.0, crate::draw::Face::Regular)];
    for (i, (words, (height, face))) in words.into_iter().zip(faces).enumerate() {
        let words = font.fit(words, height, face, SIDE as f32 - 120.0).into_owned();
        let at = (SIDE as f32 / 2.0, SIDE as f32 + 36.0 + 56.0 * i as f32);
        font.draw_centred(&mut canvas, at, &words, height, face, Rgba(12, 16, 24, 255));
    }
    let mut data = Vec::new();
    let mut png = png::Encoder::new(&mut data, size.0, size.1);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header().ok()?.write_image_data(&rgba).ok()?;
    Some(data)
}

/// Parsed pairing credentials accepted from QR codes or pasted text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingSpec {
    /// Normalized server base URL (e.g. `http://192.168.1.50:8080`).
    pub url: String,
    /// Raw application key (`efk_<id>_<secret>` or root key).
    pub key: String,
    /// Optional human-readable server label.
    pub name: Option<String>,
    /// Optional profile name hint.
    pub profile: Option<String>,
}

/// Builds a compact sealskin-style pairing string: `efk_<id>_<secret>@<url>`.
pub fn build_sealskin_pairing(key: &str, url: &str) -> String {
    let base = key.trim().split('@').next().unwrap_or(key).trim();
    let clean_url = url.trim().trim_end_matches('/');
    if clean_url.is_empty() { base.to_owned() } else { format!("{base}@{clean_url}") }
}

/// Builds a browser auto-sign-in link using a URL fragment (never sent in HTTP access logs).
pub fn build_browser_link(url: &str, key: &str) -> String {
    let base = key.trim().split('@').next().unwrap_or(key).trim();
    let clean_url = url.trim().trim_end_matches('/');
    format!("{clean_url}/#key={base}")
}

/// Parses a pairing string from any supported format:
/// - `emuforge://pair?url=...&key=efk_...(&name=...&profile=...)`
/// - `https://host:port/#key=efk_...`
/// - `efk_<id>_<secret>@https://host:port` (sealskin style)
/// - `efk_<id>_<secret>@host:port`
pub fn parse_pairing(raw: &str) -> Result<PairingSpec, String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err("pairing string is empty".into());
    }
    if let Some(rest) = s.strip_prefix("emuforge://pair?") {
        let mut url = String::new();
        let mut key = String::new();
        let mut name = None;
        let mut profile = None;
        for part in rest.split('&') {
            let Some((k, v)) = part.split_once('=') else { continue };
            let dec = percent_decode(v);
            match k {
                "url" | "server" => url = normalize_url(&dec),
                "key" | "token" => key = dec.split('@').next().unwrap_or(&dec).trim().to_owned(),
                "name" if !dec.trim().is_empty() => name = Some(dec.trim().to_owned()),
                "profile" if !dec.trim().is_empty() => profile = Some(dec.trim().to_owned()),
                _ => {}
            }
        }
        if url.is_empty() || key.is_empty() {
            return Err("pairing URI missing url or key".into());
        }
        return Ok(PairingSpec { url, key, name, profile });
    }
    if let Some((base, frag)) = s.split_once("#key=") {
        let url = normalize_url(base);
        let key = frag.split('&').next().unwrap_or(frag).trim().to_owned();
        if url.is_empty() || key.is_empty() {
            return Err("pairing link missing server URL or key".into());
        }
        return Ok(PairingSpec { url, key, name: None, profile: None });
    }
    if let Some((key_part, host_part)) = s.split_once('@') {
        let key = key_part.trim().to_owned();
        let url = normalize_url(host_part);
        if key.is_empty() || url.is_empty() {
            return Err("pairing key missing secret or server host".into());
        }
        return Ok(PairingSpec { url, key, name: None, profile: None });
    }
    Err("expected efk_...@host, emuforge://pair?..., or https://host/#key=efk_...".into())
}

fn normalize_url(raw: &str) -> String {
    let t = raw.trim().trim_end_matches('/');
    if t.is_empty() {
        return String::new();
    }
    if t.starts_with("http://") || t.starts_with("https://") {
        t.to_owned()
    } else if t.ends_with(":8443") || t.ends_with(":443") {
        format!("https://{t}")
    } else if t.contains("localhost")
        || t.starts_with("127.")
        || t.starts_with("10.")
        || t.starts_with("192.168.")
        || t.starts_with("172.")
        || t.contains(':')
    {
        format!("http://{t}")
    } else {
        format!("https://{t}")
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn raw_data_modules(version: usize) -> usize {
    let mut result = (16 * version + 128) * version + 64;
    if version >= 2 {
        let num_align = version / 7 + 2;
        result -= (25 * num_align - 10) * num_align - 55;
        if version >= 7 {
            result -= 36;
        }
    }
    result
}

fn data_codewords(version: usize, ecc: Ecc) -> usize {
    let o = ecc.ordinal();
    raw_data_modules(version) / 8 - ECC_CODEWORDS_PER_BLOCK[o][version] * NUM_ECC_BLOCKS[o][version]
}

const fn count_bits(version: usize) -> usize {
    if version <= 9 { 8 } else { 16 }
}

fn append_bits(bits: &mut Vec<u8>, value: u32, len: usize) {
    for i in (0..len).rev() {
        bits.push(((value >> i) & 1) as u8);
    }
}

fn gf_mul(x: u8, y: u8) -> u8 {
    let mut z: u8 = 0;
    for i in (0..8).rev() {
        let hi = (z >> 7) * 0x11d_u16 as u8;
        z = (z << 1) ^ hi;
        z ^= ((y >> i) & 1) * x;
    }
    z
}

fn rs_divisor(degree: usize) -> Vec<u8> {
    let mut result = vec![0u8; degree];
    result[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            result[j] = gf_mul(result[j], root);
            if j + 1 < degree {
                result[j] ^= result[j + 1];
            }
        }
        root = gf_mul(root, 0x02);
    }
    result
}

fn rs_remainder(data: &[u8], divisor: &[u8]) -> Vec<u8> {
    let mut result = vec![0u8; divisor.len()];
    for &b in data {
        let factor = b ^ result[0];
        result.rotate_left(1);
        let last = result.len() - 1;
        result[last] = 0;
        for (slot, &coef) in result.iter_mut().zip(divisor.iter()) {
            *slot ^= gf_mul(coef, factor);
        }
    }
    result
}

fn data_bits(bytes: &[u8], version: usize, ecc: Ecc) -> Vec<u8> {
    let mut bits = Vec::with_capacity(data_codewords(version, ecc) * 8);
    append_bits(&mut bits, 0x4, 4);
    append_bits(&mut bits, bytes.len() as u32, count_bits(version));
    for &b in bytes {
        append_bits(&mut bits, u32::from(b), 8);
    }
    let capacity = data_codewords(version, ecc) * 8;
    let term = 4.min(capacity.saturating_sub(bits.len()));
    append_bits(&mut bits, 0, term);
    if bits.len() % 8 != 0 {
        let rem = 8 - (bits.len() % 8);
        append_bits(&mut bits, 0, rem);
    }
    let mut pad = 0xec_u32;
    while bits.len() < capacity {
        append_bits(&mut bits, pad, 8);
        pad ^= 0xec ^ 0x11;
    }
    let mut codewords = vec![0u8; bits.len() / 8];
    for (i, &bit) in bits.iter().enumerate() {
        codewords[i >> 3] |= bit << (7 - (i & 7));
    }
    codewords
}

fn interleave(data: &[u8], version: usize, ecc: Ecc) -> Vec<u8> {
    let o = ecc.ordinal();
    let num_blocks = NUM_ECC_BLOCKS[o][version];
    let block_ecc_len = ECC_CODEWORDS_PER_BLOCK[o][version];
    let raw_cw = raw_data_modules(version) / 8;
    let num_short = num_blocks - (raw_cw % num_blocks);
    let short_len = raw_cw / num_blocks;
    let divisor = rs_divisor(block_ecc_len);
    let mut blocks: Vec<Vec<u8>> = Vec::with_capacity(num_blocks);
    let mut k = 0;
    for i in 0..num_blocks {
        let len = short_len - block_ecc_len + usize::from(i >= num_short);
        let mut block = data[k..k + len].to_vec();
        k += len;
        let rem = rs_remainder(&block, &divisor);
        if i < num_short {
            block.push(0);
        }
        block.extend_from_slice(&rem);
        blocks.push(block);
    }
    let mut out = Vec::with_capacity(raw_cw);
    let max_len = blocks[0].len();
    for i in 0..max_len {
        for (j, block) in blocks.iter().enumerate() {
            if i != short_len - block_ecc_len || j >= num_short {
                out.push(block[i]);
            }
        }
    }
    out
}

fn alignment_positions(version: usize) -> Vec<usize> {
    if version == 1 {
        return Vec::new();
    }
    let num = version / 7 + 2;
    let size = version * 4 + 17;
    let step = if version == 32 {
        26
    } else {
        ((version * 4 + 4) + (num * 2 - 2) - 1) / (num * 2 - 2) * 2
    };
    let mut out = vec![6];
    let mut pos = size - 7;
    while out.len() < num {
        out.insert(1, pos);
        if pos < step {
            break;
        }
        pos -= step;
    }
    out
}

struct Symbol {
    version: usize,
    ecc: Ecc,
    size: usize,
    modules: Vec<bool>,
    is_fn: Vec<bool>,
}

impl Symbol {
    fn new(version: usize, ecc: Ecc) -> Self {
        let size = version * 4 + 17;
        Self {
            version,
            ecc,
            size,
            modules: vec![false; size * size],
            is_fn: vec![false; size * size],
        }
    }

    fn set_fn(&mut self, x: usize, y: usize, dark: bool) {
        let i = y * self.size + x;
        self.modules[i] = dark;
        self.is_fn[i] = true;
    }

    fn draw_function_patterns(&mut self) {
        for i in 0..self.size {
            self.set_fn(6, i, i % 2 == 0);
            self.set_fn(i, 6, i % 2 == 0);
        }
        self.draw_finder(3, 3);
        self.draw_finder(self.size - 4, 3);
        self.draw_finder(3, self.size - 4);
        let pos = alignment_positions(self.version);
        let last = pos.len().saturating_sub(1);
        for (i, &cx) in pos.iter().enumerate() {
            for (j, &cy) in pos.iter().enumerate() {
                if (i == 0 && j == 0) || (i == 0 && j == last) || (i == last && j == 0) {
                    continue;
                }
                for dy in -2isize..=2 {
                    for dx in -2isize..=2 {
                        let dark = dx.abs().max(dy.abs()) != 1;
                        self.set_fn((cx as isize + dx) as usize, (cy as isize + dy) as usize, dark);
                    }
                }
            }
        }
        self.draw_format_bits(0);
        self.draw_version();
    }

    fn draw_finder(&mut self, cx: usize, cy: usize) {
        let s = self.size as isize;
        for dy in -4isize..=4 {
            for dx in -4isize..=4 {
                let x = cx as isize + dx;
                let y = cy as isize + dy;
                if x >= 0 && x < s && y >= 0 && y < s {
                    let dist = dx.abs().max(dy.abs());
                    self.set_fn(x as usize, y as usize, dist != 2 && dist != 4);
                }
            }
        }
    }

    fn draw_format_bits(&mut self, mask: u32) {
        let data = (self.ecc.format_bits() << 3) | mask;
        let mut rem = data;
        for _ in 0..10 {
            rem = (rem << 1) ^ ((rem >> 9) * 0x537);
        }
        let bits = ((data << 10) | rem) ^ 0x5412;
        let bit = |i: usize| ((bits >> i) & 1) == 1;
        for i in 0..=5 {
            self.set_fn(8, i, bit(i));
        }
        self.set_fn(8, 7, bit(6));
        self.set_fn(8, 8, bit(7));
        self.set_fn(7, 8, bit(8));
        for i in 9..15 {
            self.set_fn(14 - i, 8, bit(i));
        }
        for i in 0..8 {
            self.set_fn(self.size - 1 - i, 8, bit(i));
        }
        for i in 8..15 {
            self.set_fn(8, self.size - 15 + i, bit(i));
        }
        self.set_fn(8, self.size - 8, true);
    }

    fn draw_version(&mut self) {
        if self.version < 7 {
            return;
        }
        let mut rem = self.version as u32;
        for _ in 0..12 {
            rem = (rem << 1) ^ ((rem >> 11) * 0x1f25);
        }
        let bits = ((self.version as u32) << 12) | rem;
        for i in 0..18usize {
            let dark = ((bits >> i) & 1) == 1;
            let a = self.size - 11 + (i % 3);
            let b = i / 3;
            self.set_fn(a, b, dark);
            self.set_fn(b, a, dark);
        }
    }

    fn draw_codewords(&mut self, codewords: &[u8]) {
        let mut i = 0usize;
        let mut pair = self.size as isize - 1;
        while pair >= 1 {
            let right = if pair <= 6 { pair - 1 } else { pair } as usize;
            let upward = ((right + 1) & 2) == 0;
            for vert in 0..self.size {
                for j in 0..2 {
                    let x = right - j;
                    let y = if upward { self.size - 1 - vert } else { vert };
                    let idx = y * self.size + x;
                    if !self.is_fn[idx] && i < codewords.len() * 8 {
                        self.modules[idx] = ((codewords[i >> 3] >> (7 - (i & 7))) & 1) == 1;
                        i += 1;
                    }
                }
            }
            pair -= 2;
        }
    }

    fn apply_mask(&mut self, mask: u32) {
        for y in 0..self.size {
            for x in 0..self.size {
                let idx = y * self.size + x;
                if self.is_fn[idx] {
                    continue;
                }
                let invert = match mask {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => (x / 3 + y / 2) % 2 == 0,
                    5 => (x * y) % 2 + (x * y) % 3 == 0,
                    6 => ((x * y) % 2 + (x * y) % 3) % 2 == 0,
                    _ => ((x + y) % 2 + (x * y) % 3) % 2 == 0,
                };
                if invert {
                    self.modules[idx] = !self.modules[idx];
                }
            }
        }
    }

    fn line_penalty(&self, get: impl Fn(usize) -> bool) -> i32 {
        let mut p = 0i32;
        let mut run = 1i32;
        let mut prev = get(0);
        for i in 1..=self.size {
            if i < self.size && get(i) == prev {
                run += 1;
                continue;
            }
            if run >= 5 {
                p += PENALTY_N1 + run - 5;
            }
            if i < self.size {
                prev = get(i);
                run = 1;
            }
        }
        for i in 0..self.size.saturating_sub(6) {
            if !(get(i)
                && !get(i + 1)
                && get(i + 2)
                && get(i + 3)
                && get(i + 4)
                && !get(i + 5)
                && get(i + 6))
            {
                continue;
            }
            let light_before = i >= 4 && !get(i - 1) && !get(i - 2) && !get(i - 3) && !get(i - 4);
            let light_after =
                i + 10 < self.size && !get(i + 7) && !get(i + 8) && !get(i + 9) && !get(i + 10);
            if light_before || light_after {
                p += PENALTY_N3;
            }
        }
        p
    }

    fn penalty(&self) -> i32 {
        let mut result = 0i32;
        for i in 0..self.size {
            result += self.line_penalty(|x| self.modules[i * self.size + x]);
            result += self.line_penalty(|y| self.modules[y * self.size + i]);
        }
        for y in 0..self.size - 1 {
            for x in 0..self.size - 1 {
                let c = self.modules[y * self.size + x];
                if c == self.modules[y * self.size + x + 1]
                    && c == self.modules[(y + 1) * self.size + x]
                    && c == self.modules[(y + 1) * self.size + x + 1]
                {
                    result += PENALTY_N2;
                }
            }
        }
        let dark = self.modules.iter().filter(|&&m| m).count() as i32;
        let total = (self.size * self.size) as i32;
        let diff = (dark * 20 - total * 10).abs();
        let k = (diff + total - 1) / total - 1;
        result + k.max(0) * PENALTY_N4
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_pairing_string_with_valid_finders_and_timing() {
        let payload = "efk_ab12cd34ef56_99887766554433221100aabbccdd@http://192.168.1.50:8080";
        let qr = QrCode::encode(payload, Ecc::M).expect("pairing QR encodes");
        assert!(qr.version >= 3 && qr.version <= 8);
        assert_eq!(qr.size, qr.version * 4 + 17);
        // Top-left, top-right, bottom-left finder corners and centers must be dark.
        assert!(qr.is_dark(0, 0) && qr.is_dark(3, 3) && qr.is_dark(6, 6));
        assert!(qr.is_dark(qr.size - 1, 0) && qr.is_dark(qr.size - 4, 3));
        assert!(qr.is_dark(0, qr.size - 1) && qr.is_dark(3, qr.size - 4));
        // Timing pattern alternates cleanly along row 6 and column 6.
        for i in 8..qr.size - 8 {
            assert_eq!(qr.is_dark(i, 6), i % 2 == 0);
            assert_eq!(qr.is_dark(6, i), i % 2 == 0);
        }
        // Dark module always set.
        assert!(qr.is_dark(8, qr.size - 8));
    }

    #[test]
    fn parses_all_pairing_formats() {
        let p1 = parse_pairing("efk_abc_secret@http://192.168.1.20:8080").unwrap();
        assert_eq!(p1.url, "http://192.168.1.20:8080");
        assert_eq!(p1.key, "efk_abc_secret");

        let p2 = parse_pairing("efk_abc_secret@emu.example.com").unwrap();
        assert_eq!(p2.url, "https://emu.example.com");
        assert_eq!(p2.key, "efk_abc_secret");

        let p3 = parse_pairing(
            "emuforge://pair?url=https%3A%2F%2Fhome.lan%3A8443&key=efk_xyz_123&name=Home%20NAS&profile=Kids",
        )
        .unwrap();
        assert_eq!(p3.url, "https://home.lan:8443");
        assert_eq!(p3.key, "efk_xyz_123");
        assert_eq!(p3.name.as_deref(), Some("Home NAS"));
        assert_eq!(p3.profile.as_deref(), Some("Kids"));

        let p4 = parse_pairing("http://192.168.1.20:8080/#key=efk_abc_secret").unwrap();
        assert_eq!(p4.url, "http://192.168.1.20:8080");
        assert_eq!(p4.key, "efk_abc_secret");
    }
}
