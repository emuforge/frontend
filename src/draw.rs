//! **Drawing**, into the pixels of the window, by the CPU: filled shapes with soft edges, and text
//! in Noto Sans (`assets/fonts`, under the SIL Open Font License). The front end draws only when
//! something changed, so this costs nothing while the player looks.

use std::collections::HashMap;

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont};

/// A colour, with how opaque it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    /// An opaque colour from `0xRRGGBB`.
    pub const fn hex(rgb: u32) -> Self {
        Self((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
    }

    /// The same colour, this opaque (0 to 255).
    pub const fn alpha(self, a: u8) -> Self {
        Self(self.0, self.1, self.2, a)
    }
}

/// A rectangle, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Its left.
    pub x: f32,
    /// Its top.
    pub y: f32,
    /// Its width.
    pub w: f32,
    /// Its height.
    pub h: f32,
}

impl Rect {
    /// A rectangle.
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Whether a point is in it.
    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    /// It, smaller by `by` on each side.
    pub fn inset(&self, by: f32) -> Self {
        Self::new(
            self.x + by,
            self.y + by,
            (self.w - 2.0 * by).max(0.0),
            (self.h - 2.0 * by).max(0.0),
        )
    }
}

/// The window's pixels, four bytes each, and what is drawn in them.
pub struct Canvas<'a> {
    pixels: &'a mut [u8],
    width: i32,
    height: i32,
    /// Nothing is drawn outside of it.
    clip: (i32, i32, i32, i32),
}

impl<'a> Canvas<'a> {
    /// A canvas of these pixels, `size` big.
    pub fn new(pixels: &'a mut [u8], (width, height): (u32, u32)) -> Self {
        let (width, height) = (width as i32, height as i32);
        assert!(pixels.len() >= (width * height * 4) as usize);
        Self { pixels, width, height, clip: (0, 0, width, height) }
    }

    /// Its size.
    pub fn size(&self) -> (f32, f32) {
        (self.width as f32, self.height as f32)
    }

    /// Draws only in `rect` from now on, until [`Canvas::unclip`].
    pub fn clip(&mut self, rect: Rect) {
        let x0 = (rect.x.floor() as i32).clamp(0, self.width);
        let y0 = (rect.y.floor() as i32).clamp(0, self.height);
        let x1 = ((rect.x + rect.w).ceil() as i32).clamp(0, self.width);
        let y1 = ((rect.y + rect.h).ceil() as i32).clamp(0, self.height);
        self.clip = (x0, y0, x1, y1);
    }

    /// Draws in all of it again.
    pub fn unclip(&mut self) {
        self.clip = (0, 0, self.width, self.height);
    }

    /// Fills all of it.
    pub fn clear(&mut self, color: Rgba) {
        for pixel in self.pixels.as_chunks_mut::<4>().0 {
            *pixel = [color.0, color.1, color.2, 255];
        }
    }

    /// Puts `color` on a pixel, as much as `cover` (0 to 1) says.
    #[inline]
    fn blend(&mut self, x: i32, y: i32, color: Rgba, cover: f32) {
        let (x0, y0, x1, y1) = self.clip;
        if x < x0 || y < y0 || x >= x1 || y >= y1 {
            return;
        }
        let a = (f32::from(color.3) * cover.clamp(0.0, 1.0)) as u32;
        if a == 0 {
            return;
        }
        let at = ((y * self.width + x) * 4) as usize;
        let pixel = &mut self.pixels[at..at + 4];
        if a >= 255 {
            pixel.copy_from_slice(&[color.0, color.1, color.2, 255]);
            return;
        }
        let below = u32::from(pixel[3]);
        if below == 255 {
            for (old, new) in pixel.iter_mut().zip([color.0, color.1, color.2]) {
                *old = ((u32::from(*old) * (255 - a) + u32::from(new) * a) / 255) as u8;
            }
            return;
        }
        // Over pixels that are seen through, such as a menu's over a game: both are kept, as
        // far as each covers.
        let under = below * (255 - a) / 255;
        let all = a + under;
        for (old, new) in pixel[..3].iter_mut().zip([color.0, color.1, color.2]) {
            *old = ((u32::from(*old) * under + u32::from(new) * a) / all.max(1)) as u8;
        }
        pixel[3] = all as u8;
    }

    /// Fills a rectangle, with soft edges where it is not on whole pixels.
    pub fn fill(&mut self, rect: Rect, color: Rgba) {
        self.rounded(rect, 0.0, color);
    }

    /// Draws a horizontal alpha gradient fading `color` from opaque to transparent (`opaque_left`)
    /// or transparent to opaque (`!opaque_left`), used to soften overflowing scrollable strips.
    pub fn fade_h(&mut self, rect: Rect, color: Rgba, opaque_left: bool) {
        if rect.w <= 0.5 || rect.h <= 0.5 {
            return;
        }
        let (x0, y0) = (rect.x.floor() as i32, rect.y.floor() as i32);
        let (x1, y1) = ((rect.x + rect.w).ceil() as i32, (rect.y + rect.h).ceil() as i32);
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x_start = x0.max(cx0);
        let x_end = x1.min(cx1);
        let y_start = y0.max(cy0);
        let y_end = y1.min(cy1);
        for x in x_start..x_end {
            let t = ((x as f32 + 0.5 - rect.x) / rect.w).clamp(0.0, 1.0);
            let s = if opaque_left { 1.0 - t } else { t };
            // Smooth cubic ease so the fade blends gently into the background.
            let cover = s * s * (3.0 - 2.0 * s);
            for y in y_start..y_end {
                self.blend(x, y, color, cover);
            }
        }
    }

    /// Fills a rectangle with corners rounded by `radius`.
    pub fn rounded(&mut self, rect: Rect, radius: f32, color: Rgba) {
        let radius = radius.min(rect.w / 2.0).min(rect.h / 2.0).max(0.0);
        let (x0, y0) = (rect.x.floor() as i32, rect.y.floor() as i32);
        let (x1, y1) = ((rect.x + rect.w).ceil() as i32, (rect.y + rect.h).ceil() as i32);
        let (cx0, cy0, cx1, cy1) = self.clip;
        for y in y0.max(cy0)..y1.min(cy1) {
            let py = y as f32 + 0.5;
            let cover_y = (py + 0.5 - rect.y).min(rect.y + rect.h - (py - 0.5)).clamp(0.0, 1.0);
            for x in x0.max(cx0)..x1.min(cx1) {
                let px = x as f32 + 0.5;
                let cover_x = (px + 0.5 - rect.x).min(rect.x + rect.w - (px - 0.5)).clamp(0.0, 1.0);
                let mut cover = cover_x * cover_y;
                if radius > 0.0 {
                    // How far into a corner's square the pixel is, from the corner's centre.
                    let dx = (rect.x + radius - px).max(px - (rect.x + rect.w - radius)).max(0.0);
                    let dy = (rect.y + radius - py).max(py - (rect.y + rect.h - radius)).max(0.0);
                    if dx > 0.0 && dy > 0.0 {
                        cover *= (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
                    }
                }
                self.blend(x, y, color, cover);
            }
        }
    }

    /// A line around a rectangle with rounded corners, `width` thick, inside it.
    pub fn outline(&mut self, rect: Rect, radius: f32, width: f32, color: Rgba) {
        let radius = radius.min(rect.w / 2.0).min(rect.h / 2.0).max(0.0);
        let inner = rect.inset(width);
        let inner_radius = (radius - width).max(0.0);
        let (x0, y0) = (rect.x.floor() as i32, rect.y.floor() as i32);
        let (x1, y1) = ((rect.x + rect.w).ceil() as i32, (rect.y + rect.h).ceil() as i32);
        let inside = |r: &Rect, radius: f32, px: f32, py: f32| -> f32 {
            let cx = (px + 0.5 - r.x).min(r.x + r.w - (px - 0.5)).clamp(0.0, 1.0);
            let cy = (py + 0.5 - r.y).min(r.y + r.h - (py - 0.5)).clamp(0.0, 1.0);
            let mut cover = cx * cy;
            let dx = (r.x + radius - px).max(px - (r.x + r.w - radius)).max(0.0);
            let dy = (r.y + radius - py).max(py - (r.y + r.h - radius)).max(0.0);
            if radius > 0.0 && dx > 0.0 && dy > 0.0 {
                cover *= (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
            }
            cover
        };
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let cover = inside(&rect, radius, px, py) - inside(&inner, inner_radius, px, py);
                self.blend(x, y, color, cover);
            }
        }
    }
}

/// A picture, with smaller copies of it made once, so that it is drawn small without flicker.
pub struct Image {
    /// Its sizes, each half of the one before, down to a few pixels: width, height and RGBA.
    levels: Vec<(u32, u32, Vec<u8>)>,
}

impl Image {
    /// A picture of `size`, with four bytes for each pixel.
    pub fn new(rgba: Vec<u8>, (width, height): (u32, u32)) -> Self {
        let mut levels = vec![(width, height, rgba)];
        while let Some((w, h, pixels)) = levels.last()
            && *w >= 16
            && *h >= 16
        {
            let (nw, nh) = (w / 2, h / 2);
            let mut half = vec![0u8; (nw * nh * 4) as usize];
            for y in 0..nh {
                for x in 0..nw {
                    for c in 0..4 {
                        let at = |dx: u32, dy: u32| {
                            u32::from(pixels[(((y * 2 + dy) * w + x * 2 + dx) * 4 + c) as usize])
                        };
                        half[((y * nw + x) * 4 + c) as usize] =
                            ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4) as u8;
                    }
                }
            }
            levels.push((nw, nh, half));
        }
        Self { levels }
    }

    /// A PNG's picture.
    pub fn png(bytes: &[u8]) -> Option<Self> {
        forge_app::desktop::decode_png(bytes).map(|(rgba, size)| Self::new(rgba, size))
    }

    /// Its width for its height.
    pub fn shape(&self) -> f32 {
        let (w, h, _) = &self.levels[0];
        *w as f32 / (*h).max(1) as f32
    }
}

impl Canvas<'_> {
    /// Draws a picture over `rect`, smoothly, and as opaque as `alpha` (0 to 1) says.
    pub fn image(&mut self, rect: Rect, image: &Image, alpha: f32) {
        // The smallest copy that is still as large as the place.
        let (w, h, pixels) = image
            .levels
            .iter()
            .rev()
            .find(|(w, h, _)| *w as f32 >= rect.w && *h as f32 >= rect.h)
            .unwrap_or(&image.levels[0]);
        let (w, h) = (*w as i32, *h as i32);
        let (x0, y0) = (rect.x.floor() as i32, rect.y.floor() as i32);
        let (x1, y1) = ((rect.x + rect.w).ceil() as i32, (rect.y + rect.h).ceil() as i32);
        for y in y0..y1 {
            let sy =
                ((y as f32 + 0.5 - rect.y) / rect.h * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
            for x in x0..x1 {
                let sx = ((x as f32 + 0.5 - rect.x) / rect.w * w as f32 - 0.5)
                    .clamp(0.0, (w - 1) as f32);
                let (ix, iy) = (sx as i32, sy as i32);
                let (fx, fy) = (sx - ix as f32, sy - iy as f32);
                let (jx, jy) = ((ix + 1).min(w - 1), (iy + 1).min(h - 1));
                let px =
                    |x: i32, y: i32, c: usize| f32::from(pixels[((y * w + x) * 4) as usize + c]);
                let mix = |c: usize| {
                    let top = px(ix, iy, c) * (1.0 - fx) + px(jx, iy, c) * fx;
                    let bottom = px(ix, jy, c) * (1.0 - fx) + px(jx, jy, c) * fx;
                    top * (1.0 - fy) + bottom * fy
                };
                let color = Rgba(mix(0) as u8, mix(1) as u8, mix(2) as u8, 255);
                self.blend(x, y, color, mix(3) / 255.0 * alpha);
            }
        }
    }

    /// Direct mutable access to the underlying RGBA pixel buffer.
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        self.pixels
    }

    /// Alpha-blends a raw top-left RGBA buffer of size `(bw, bh)` directly onto `(ox, oy)`
    /// without building mipmaps (ideal for live interactive touch-controller previews).
    pub fn blit_rgba(&mut self, (ox, oy): (i32, i32), rgba: &[u8], (bw, bh): (u32, u32)) {
        if bw == 0 || bh == 0 || rgba.len() < bw as usize * bh as usize * 4 {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = ox.max(cx0);
        let y0 = oy.max(cy0);
        let x1 = (ox + bw as i32).min(cx1);
        let y1 = (oy + bh as i32).min(cy1);
        let dst_w = self.width as usize;
        let src_w = bw as usize;
        for y in y0..y1 {
            let sy = (y - oy) as usize;
            let dy = y as usize;
            for x in x0..x1 {
                let sx = (x - ox) as usize;
                let si = (sy * src_w + sx) * 4;
                let a = u32::from(rgba[si + 3]);
                if a == 0 {
                    continue;
                }
                let di = (dy * dst_w + x as usize) * 4;
                if a == 255 {
                    self.pixels[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                } else {
                    let inv = 255 - a;
                    self.pixels[di] =
                        ((u32::from(rgba[si]) * a + u32::from(self.pixels[di]) * inv) / 255) as u8;
                    self.pixels[di + 1] = ((u32::from(rgba[si + 1]) * a
                        + u32::from(self.pixels[di + 1]) * inv)
                        / 255) as u8;
                    self.pixels[di + 2] = ((u32::from(rgba[si + 2]) * a
                        + u32::from(self.pixels[di + 2]) * inv)
                        / 255) as u8;
                    self.pixels[di + 3] = 255;
                }
            }
        }
    }

    /// Fills an anti-aliased circle centred at `(cx, cy)` with radius `r`.
    pub fn circle(&mut self, (cx, cy): (f32, f32), r: f32, color: Rgba) {
        if r <= 0.0 {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = ((cx - r - 1.0).floor() as i32).max(cx0);
        let y0 = ((cy - r - 1.0).floor() as i32).max(cy0);
        let x1 = ((cx + r + 1.0).ceil() as i32).min(cx1);
        let y1 = ((cy + r + 1.0).ceil() as i32).min(cy1);
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let dist = dx.hypot(dy);
                let cover = (r + 0.5 - dist).clamp(0.0, 1.0);
                if cover > 0.0 {
                    self.blend(x, y, color, cover);
                }
            }
        }
    }

    /// Draws an anti-aliased circular outline centred at `(cx, cy)` with radius `r` and width
    /// `thickness`.
    pub fn ring(&mut self, (cx, cy): (f32, f32), r: f32, thickness: f32, color: Rgba) {
        if r <= 0.0 || thickness <= 0.0 {
            return;
        }
        let half = thickness * 0.5;
        let (cx0, cy0, cx1, cy1) = self.clip;
        let outer = r + half + 1.0;
        let x0 = ((cx - outer).floor() as i32).max(cx0);
        let y0 = ((cy - outer).floor() as i32).max(cy0);
        let x1 = ((cx + outer).ceil() as i32).min(cx1);
        let y1 = ((cy + outer).ceil() as i32).min(cy1);
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let dist = (dx.hypot(dy) - r).abs();
                let cover = (half + 0.5 - dist).clamp(0.0, 1.0);
                if cover > 0.0 {
                    self.blend(x, y, color, cover);
                }
            }
        }
    }
}

/// A glyph, made once for its size.
struct Glyph {
    left: i32,
    top: i32,
    width: u32,
    cover: Vec<u8>,
}

/// The faces of the built-in fonts: Noto Sans text, Phosphor UI icons, and PromptFont controller
/// and keyboard prompt glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// Noto Sans Regular.
    Regular,
    /// Noto Sans Bold.
    Bold,
    /// Phosphor Icons Regular (MIT).
    Icons,
    /// PromptFont gamepad/keyboard/mouse glyphs (SIL OFL 1.1).
    Prompts,
}

/// Text: its fonts, and the glyphs made so far.
pub struct Text {
    regular: FontRef<'static>,
    bold: FontRef<'static>,
    icons: FontRef<'static>,
    prompts: FontRef<'static>,
    glyphs: HashMap<(Face, GlyphId, u32), Option<Glyph>>,
}

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

impl Text {
    /// Built-in fonts: Noto Sans, Phosphor Icons, and PromptFont.
    pub fn new() -> Self {
        let font = |bytes| FontRef::try_from_slice(bytes).expect("the built-in font is a font");
        Self {
            regular: font(include_bytes!("../assets/fonts/NotoSans-Regular.ttf")),
            bold: font(include_bytes!("../assets/fonts/NotoSans-Bold.ttf")),
            icons: font(include_bytes!("../assets/fonts/Phosphor.ttf")),
            prompts: font(include_bytes!("../assets/fonts/PromptFont.ttf")),
            glyphs: HashMap::new(),
        }
    }

    fn font(&self, face: Face) -> &FontRef<'static> {
        match face {
            Face::Regular => &self.regular,
            Face::Bold => &self.bold,
            Face::Icons => &self.icons,
            Face::Prompts => &self.prompts,
        }
    }

    /// How wide `text` is at `size` pixels.
    pub fn width(&self, text: &str, size: f32, face: Face) -> f32 {
        let font = self.font(face).as_scaled(PxScale::from(size));
        let mut width = 0.0;
        let mut before = None;
        for c in text.chars() {
            let id = font.glyph_id(c);
            if let Some(before) = before {
                width += font.kern(before, id);
            }
            width += font.h_advance(id);
            before = Some(id);
        }
        width
    }

    /// How far the font goes above its baseline, and below it, at `size` pixels.
    pub fn metrics(&self, size: f32, face: Face) -> (f32, f32) {
        let font = self.font(face).as_scaled(PxScale::from(size));
        (font.ascent(), -font.descent())
    }

    /// `text`, cut to `width` pixels with "…" when it is wider.
    pub fn fit(&self, text: &str, size: f32, face: Face, width: f32) -> String {
        if self.width(text, size, face) <= width {
            return text.to_owned();
        }
        let mut cut: String = text.to_owned();
        while !cut.is_empty() {
            cut.pop();
            let tried = format!("{}…", cut.trim_end());
            if self.width(&tried, size, face) <= width {
                return tried;
            }
        }
        String::new()
    }

    /// `text` broken into lines no wider than `width`, at most `lines` of them; the last one is
    /// cut when there is more.
    pub fn wrap(&self, text: &str, size: f32, face: Face, width: f32, lines: usize) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        let mut line = String::new();
        for word in text.split_whitespace() {
            let tried = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
            if line.is_empty() || self.width(&tried, size, face) <= width {
                line = tried;
                continue;
            }
            all.push(std::mem::take(&mut line));
            line = word.to_owned();
        }
        if !line.is_empty() {
            all.push(line);
        }
        if all.len() > lines {
            let rest = all[lines - 1..].join(" ");
            all.truncate(lines - 1);
            all.push(rest);
        }
        if let Some(last) = all.last_mut() {
            *last = self.fit(last, size, face, width);
        }
        all
    }

    /// Draws `text` with its baseline at `y`, from `x`, and says how wide it was.
    ///
    /// Phosphor icon glyphs (`Face::Icons`) have a higher em-box center (`-0.4375 * size`) than
    /// Noto Sans capital letters (`-0.262 * size`), so icon faces are shifted downward by
    /// `0.175 * size` to align their visual vertical center with adjacent text.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        (x, y): (f32, f32),
        text: &str,
        size: f32,
        face: Face,
        color: Rgba,
    ) -> f32 {
        let y = if face == Face::Icons { y + size * 0.175 } else { y };
        let scale = PxScale::from(size);
        let mut pen = x;
        let mut before = None;
        let key = (size * 4.0).round() as u32;
        for c in text.chars() {
            let (id, advance, kern) = {
                let font = self.font(face).as_scaled(scale);
                let id = font.glyph_id(c);
                (id, font.h_advance(id), before.map_or(0.0, |b| font.kern(b, id)))
            };
            pen += kern;
            let font = self.font(face).clone();
            let glyph = self.glyphs.entry((face, id, key)).or_insert_with(|| {
                let outline = font.outline_glyph(id.with_scale(scale))?;
                let bounds = outline.px_bounds();
                let width = bounds.width() as u32;
                let mut cover = vec![0u8; (width * bounds.height() as u32) as usize];
                outline.draw(|gx, gy, c| {
                    if let Some(cell) = cover.get_mut((gy * width + gx) as usize) {
                        *cell = (c * 255.0) as u8;
                    }
                });
                Some(Glyph { left: bounds.min.x as i32, top: bounds.min.y as i32, width, cover })
            });
            if let Some(glyph) = glyph {
                let (ox, oy) = (pen.round() as i32 + glyph.left, y.round() as i32 + glyph.top);
                for (at, &c) in glyph.cover.iter().enumerate() {
                    if c > 0 {
                        let (gx, gy) = (at as u32 % glyph.width, at as u32 / glyph.width);
                        canvas.blend(ox + gx as i32, oy + gy as i32, color, f32::from(c) / 255.0);
                    }
                }
            }
            pen += advance;
            before = Some(id);
        }
        pen - x
    }

    /// Draws `text` centred on `x`.
    pub fn draw_centred(
        &mut self,
        canvas: &mut Canvas<'_>,
        (x, y): (f32, f32),
        text: &str,
        size: f32,
        face: Face,
        color: Rgba,
    ) {
        let width = self.width(text, size, face);
        self.draw(canvas, (x - width / 2.0, y), text, size, face, color);
    }
}

/// Draws borderless client-side window control symbols (Minimize, Maximize/Restore, Close) at the
/// far right of `bar`, returning `([min_rect, max_rect, close_rect], next_right_edge_x)`.
///
/// Only call when not in fullscreen and not on Android.
pub fn draw_window_controls(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    bar: Rect,
    u: f32,
    maximized: bool,
    colours: &crate::theme::Colours,
) -> ([Rect; 3], f32) {
    let (_bg_raised, divider, fg, danger) =
        (colours.raised, colours.high, colours.text, colours.danger);
    let bw = 32.0 * u;
    let bh = (bar.h - 24.0 * u).max(28.0 * u);
    let by = bar.y + (bar.h - bh) / 2.0;
    let gap = 4.0 * u;
    let right_pad = 12.0 * u;

    // Close symbol (rightmost, no button box)
    let close_r = Rect::new(bar.x + bar.w - right_pad - bw, by, bw, bh);
    let baseline = by + bh / 2.0 + 4.5 * u;
    text.draw_centred(
        canvas,
        (close_r.x + bw / 2.0, baseline),
        crate::icons::ui::CLOSE,
        15.5 * u,
        Face::Icons,
        danger,
    );

    // Maximize / Restore symbol (middle, no button box)
    let max_r = Rect::new(close_r.x - gap - bw, by, bw, bh);
    let mx = max_r.x + bw / 2.0;
    let my = max_r.y + bh / 2.0;
    if maximized {
        let sz = 8.0 * u;
        let back = Rect::new(mx - sz * 0.35, my - sz * 0.65, sz, sz);
        let front = Rect::new(mx - sz * 0.65, my - sz * 0.35, sz, sz);
        canvas.outline(back, 1.0 * u, 1.4 * u, colours.dim);
        canvas.fill(front, colours.panel);
        canvas.outline(front, 1.0 * u, 1.4 * u, fg);
    } else {
        let sz = 10.0 * u;
        let sq = Rect::new(mx - sz / 2.0, my - sz / 2.0, sz, sz);
        canvas.outline(sq, 1.0 * u, 1.5 * u, fg);
    }

    // Minimize symbol (leftmost of the three, no button box)
    let min_r = Rect::new(max_r.x - gap - bw, by, bw, bh);
    let lw = 11.0 * u;
    let lh = 1.6 * u;
    canvas.fill(Rect::new(min_r.x + (bw - lw) / 2.0, min_r.y + bh / 2.0 + 2.0 * u, lw, lh), fg);

    // Subtle vertical separator to the left of window controls
    let sep_x = min_r.x - 8.0 * u;
    canvas.fill(Rect::new(sep_x, by + 5.0 * u, 1.0 * u, bh - 10.0 * u), divider);

    ([min_r, max_r, close_r], sep_x - 10.0 * u)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rounded_rectangle_fills_its_middle_and_leaves_its_corners() {
        let mut pixels = vec![0u8; 20 * 20 * 4];
        let mut canvas = Canvas::new(&mut pixels, (20, 20));
        canvas.rounded(Rect::new(0.0, 0.0, 20.0, 20.0), 8.0, Rgba(255, 255, 255, 255));
        let at = |x: usize, y: usize| pixels[(y * 20 + x) * 4];
        assert_eq!(at(10, 10), 255);
        assert_eq!(at(0, 0), 0);
        assert_eq!(at(10, 0), 255);
    }

    #[test]
    fn text_is_cut_to_fit_and_wrapped() {
        let text = Text::new();
        let long = "A very long name of a game that goes on";
        let cut = text.fit(long, 20.0, Face::Regular, 120.0);
        assert!(cut.ends_with('…'));
        assert!(text.width(&cut, 20.0, Face::Regular) <= 120.0);
        let lines = text.wrap(long, 20.0, Face::Regular, 120.0, 2);
        assert_eq!(lines.len(), 2);
        assert!(lines[1].ends_with('…'));
    }

    #[test]
    fn what_is_drawn_over_nothing_is_as_opaque_as_it_is() {
        let mut pixels = vec![0u8; 4 * 4 * 4];
        let mut canvas = Canvas::new(&mut pixels, (4, 4));
        canvas.fill(Rect::new(0.0, 0.0, 4.0, 4.0), Rgba(0, 0, 0, 128));
        canvas.fill(Rect::new(0.0, 0.0, 2.0, 4.0), Rgba(255, 255, 255, 255));
        assert_eq!(&pixels[..4], &[255, 255, 255, 255]);
        assert_eq!(&pixels[8..12], &[0, 0, 0, 128]);
    }

    #[test]
    fn icons_center_vertically_with_adjacent_text() {
        let mut text = Text::new();
        let baseline = 40.0;
        let measure_center = |text: &mut Text, s: &str, size: f32, face: Face| -> f32 {
            let mut pixels = vec![0u8; 80 * 80 * 4];
            let mut canvas = Canvas::new(&mut pixels, (80, 80));
            text.draw(&mut canvas, (10.0, baseline), s, size, face, Rgba::hex(0xffffff));
            let mut min_y = 80usize;
            let mut max_y = 0usize;
            for y in 0..80 {
                for x in 0..80 {
                    if pixels[(y * 80 + x) * 4 + 3] > 32 {
                        min_y = min_y.min(y);
                        max_y = max_y.max(y);
                    }
                }
            }
            (min_y + max_y) as f32 / 2.0
        };
        let text_center = measure_center(&mut text, "Play", 15.0, Face::Bold);
        let icon_center = measure_center(&mut text, crate::icons::ui::PLAY, 16.0, Face::Icons);
        assert!(
            (text_center - icon_center).abs() <= 1.5,
            "icon center ({icon_center}) should align with text center ({text_center})"
        );
    }

    #[test]
    fn text_is_drawn() {
        let mut pixels = vec![0u8; 100 * 40 * 4];
        let mut canvas = Canvas::new(&mut pixels, (100, 40));
        let mut text = Text::new();
        let width =
            text.draw(&mut canvas, (2.0, 30.0), "Hi", 24.0, Face::Bold, Rgba::hex(0xffffff));
        assert!(width > 10.0);
        assert!(pixels.chunks(4).any(|p| p[0] > 200));
    }
}
