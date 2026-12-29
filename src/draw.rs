//! **Drawing**, into the pixels of the window, by the CPU: filled shapes with soft edges, and text
//! in Noto Sans (`assets/fonts`, under the SIL Open Font License). The front end draws only when
//! something changed, so this costs nothing while the player looks.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use forge_app::clock::Instant;

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont};
use forge_app::ui_gpu::{UiCmd, UiFrame, UiGrad, UiTextureFormat, UiTextureUpload};
use forge_app::ui_inspect::{InspectRect, UiRecorder, UiRegionKind};

const BACKDROP_TEX_ID: u64 = 2;
const BLIT_TEX_ID: u64 = 3;
static NEXT_TEX_ID: AtomicU64 = AtomicU64::new(100);
static PENDING_TEX_RELEASES: OnceLock<Mutex<Vec<u64>>> = OnceLock::new();

fn next_tex_id() -> u64 {
    NEXT_TEX_ID.fetch_add(1, Ordering::Relaxed)
}

fn queue_tex_release(id: u64) {
    let lock = PENDING_TEX_RELEASES.get_or_init(|| Mutex::new(Vec::new()));
    lock.lock().unwrap_or_else(PoisonError::into_inner).push(id);
}

fn drain_tex_releases(into: &mut Vec<u64>) {
    if let Some(lock) = PENDING_TEX_RELEASES.get() {
        let mut guard = lock.lock().unwrap_or_else(PoisonError::into_inner);
        into.extend(guard.drain(..));
    }
}

#[inline]
fn rgba_arr(c: Rgba) -> [u8; 4] {
    [c.0, c.1, c.2, c.3]
}

#[inline]
fn rect_arr(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.w, r.h]
}

#[inline]
pub(crate) fn to_inspect_rect(r: Rect) -> InspectRect {
    InspectRect::new(r.x, r.y, r.w, r.h)
}

const CARET_BLINK_MS: u64 = 530;
static CARET_EPOCH: OnceLock<Instant> = OnceLock::new();
static CARET_RESET_MS: AtomicU64 = AtomicU64::new(0);

fn caret_elapsed_ms(now: Instant) -> u64 {
    let epoch = *CARET_EPOCH.get_or_init(|| now);
    let now_ms = now.saturating_duration_since(epoch).as_millis() as u64;
    let reset_ms = CARET_RESET_MS.load(Ordering::Relaxed);
    now_ms.saturating_sub(reset_ms)
}

/// Resets the global text-input caret blink phase so the caret stays solid right after typing or
/// focusing a text box (just like a web browser input).
pub fn caret_reset() {
    let now = Instant::now();
    let epoch = *CARET_EPOCH.get_or_init(|| now);
    let now_ms = now.saturating_duration_since(epoch).as_millis() as u64;
    CARET_RESET_MS.store(now_ms, Ordering::Relaxed);
}

/// Whether the blinking text-input caret is currently visible at `now`.
#[must_use]
pub fn caret_visible(now: Instant) -> bool {
    (caret_elapsed_ms(now) / CARET_BLINK_MS).is_multiple_of(2)
}

/// Next monotonic instant when the text-input caret should toggle visibility.
#[must_use]
pub fn next_caret_blink(now: Instant) -> Instant {
    let elapsed = caret_elapsed_ms(now);
    let rem = CARET_BLINK_MS - (elapsed % CARET_BLINK_MS);
    now + Duration::from_millis(rem.max(16))
}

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

    /// Linearly blends between `self` (`t = 0.0`) and `other` (`t = 1.0`).
    #[must_use]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let inv = 1.0 - t;
        Self(
            (f32::from(self.0) * inv + f32::from(other.0) * t + 0.5) as u8,
            (f32::from(self.1) * inv + f32::from(other.1) * t + 0.5) as u8,
            (f32::from(self.2) * inv + f32::from(other.2) * t + 0.5) as u8,
            (f32::from(self.3) * inv + f32::from(other.3) * t + 0.5) as u8,
        )
    }

    /// Darkens this colour toward black by `amount` (`0.0..=1.0`), keeping its alpha.
    #[must_use]
    pub fn darken(self, amount: f32) -> Self {
        let k = (1.0 - amount.clamp(0.0, 1.0)).max(0.0);
        Self(
            (f32::from(self.0) * k + 0.5) as u8,
            (f32::from(self.1) * k + 0.5) as u8,
            (f32::from(self.2) * k + 0.5) as u8,
            self.3,
        )
    }

    /// Lightens this colour toward white by `amount` (`0.0..=1.0`), keeping its alpha.
    #[must_use]
    pub fn lighten(self, amount: f32) -> Self {
        let t = amount.clamp(0.0, 1.0);
        Self(
            (f32::from(self.0) + (255.0 - f32::from(self.0)) * t + 0.5) as u8,
            (f32::from(self.1) + (255.0 - f32::from(self.1)) * t + 0.5) as u8,
            (f32::from(self.2) + (255.0 - f32::from(self.2)) * t + 0.5) as u8,
            self.3,
        )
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

    /// It, with its edges on whole pixels.
    pub fn snapped(&self) -> Self {
        let (x, y) = (self.x.round(), self.y.round());
        Self::new(x, y, (self.x + self.w).round() - x, (self.y + self.h).round() - y)
    }

    /// It, with `by` more above and below: a list's clip, so that the focus ring of its first and last
    /// row is whole.
    pub fn taller(&self, by: f32) -> Self {
        Self::new(self.x, self.y - by, self.w, self.h + 2.0 * by)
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

/// How much smaller than its frame a picture is that has shades over it, on each side. A pixel that
/// the frame only partly covers is partly covered by each shade too, so the picture would shine
/// through there.
pub const UNDER_SHADES: f32 = 1.0;

/// Exact division by 255 for `v` in `0..=65025` (avoids hardware divide in inner pixel loops).
#[inline(always)]
fn div255(v: u32) -> u8 {
    ((v + 1 + (v >> 8)) >> 8) as u8
}

enum Target<'a> {
    Cpu(&'a mut [u8]),
    Gpu(&'a mut UiFrame),
    Inspect(&'a mut UiRecorder),
}

/// The window's drawing surface: either a CPU RGBA pixel buffer (software fallback & headless
/// tests) or a GPU 2D display list ([`UiFrame`]) executed directly on OpenGL/GLES or Metal.
pub struct Canvas<'a> {
    target: Target<'a>,
    width: i32,
    height: i32,
    /// Nothing is drawn outside of it.
    clip: (i32, i32, i32, i32),
    /// Saved parent clip rects (`(clip, was_scroll)`) for nested [`Canvas::push_clip`] /
    /// [`Canvas::push_scroll_clip`] / [`Canvas::pop_clip`] scopes.
    clip_stack: Vec<((i32, i32, i32, i32), bool)>,
    /// Depth of active scroll-container clips (`push_scroll_clip`), where partial edge clipping is
    /// expected as items scroll smoothly through the scissor viewport.
    scroll_clip_depth: usize,
    /// Largest corner radius any rounded primitive may use (see [`Canvas::set_radius_cap`]).
    radius_cap: f32,
}

impl<'a> Canvas<'a> {
    /// A CPU software canvas of these pixels, `size` big.
    pub fn new(pixels: &'a mut [u8], (width, height): (u32, u32)) -> Self {
        let (width, height) = (width as i32, height as i32);
        assert!(pixels.len() >= (width * height * 4) as usize);
        Self {
            target: Target::Cpu(pixels),
            width,
            height,
            clip: (0, 0, width, height),
            clip_stack: Vec::new(),
            scroll_clip_depth: 0,
            radius_cap: f32::INFINITY,
        }
    }

    /// A GPU display-list canvas recording lightweight 2D draw commands into `frame`.
    pub fn recording(frame: &'a mut UiFrame) -> Self {
        drain_tex_releases(&mut frame.releases);
        let (width, height) = (frame.size.0 as i32, frame.size.1 as i32);
        Self {
            target: Target::Gpu(frame),
            width,
            height,
            clip: (0, 0, width, height),
            clip_stack: Vec::new(),
            scroll_clip_depth: 0,
            radius_cap: f32::INFINITY,
        }
    }

    /// A zero-rasterization inspection canvas that records painted panels, text runs, and
    /// semantic layout regions into `rec` for headless agent UI inspection.
    pub fn inspecting(rec: &'a mut UiRecorder, (width, height): (u32, u32)) -> Self {
        let (width, height) = (width as i32, height as i32);
        Self {
            target: Target::Inspect(rec),
            width,
            height,
            clip: (0, 0, width, height),
            clip_stack: Vec::new(),
            scroll_clip_depth: 0,
            radius_cap: f32::INFINITY,
        }
    }

    /// Returns `true` when this canvas is recording commands for the GPU fast path.
    #[must_use]
    pub fn is_gpu(&self) -> bool {
        matches!(self.target, Target::Gpu(_))
    }

    /// The frame that this canvas records, on the GPU.
    pub fn frame_mut(&mut self) -> Option<&mut UiFrame> {
        match &mut self.target {
            Target::Gpu(frame) => Some(frame),
            _ => None,
        }
    }

    /// Returns `true` when this canvas is running a semantic inspection pass.
    #[must_use]
    pub fn is_inspecting(&self) -> bool {
        matches!(self.target, Target::Inspect(_))
    }

    /// Records a semantic layout region when inspecting (no-op during normal rendering).
    pub fn push_region(&mut self, kind: UiRegionKind, id: &str, label: &str, rect: Rect) {
        if let Target::Inspect(rec) = &mut self.target {
            rec.push_region(kind, id, label, to_inspect_rect(rect));
        }
    }

    /// Active clip rectangle as an [`InspectRect`].
    #[must_use]
    pub(crate) fn clip_inspect_rect(&self) -> InspectRect {
        let (x0, y0, x1, y1) = self.clip;
        InspectRect::new(x0 as f32, y0 as f32, (x1 - x0).max(0) as f32, (y1 - y0).max(0) as f32)
    }

    /// Caps the corner radius of every rounded primitive (`rounded`, `outline`, gradients, glows
    /// and shadows) drawn from now on, until called again with `None`. Hard-cornered shells such
    /// as FORGE-01 use it to machine screens whose drawing code asks for soft corners.
    pub fn set_radius_cap(&mut self, cap: Option<f32>) {
        self.radius_cap = cap.map_or(f32::INFINITY, |c| c.max(0.0));
    }

    /// Its size.
    pub fn size(&self) -> (f32, f32) {
        (self.width as f32, self.height as f32)
    }

    /// Active clip rectangle in pixels.
    #[must_use]
    pub fn clip_rect(&self) -> Rect {
        let (x0, y0, x1, y1) = self.clip;
        Rect::new(x0 as f32, y0 as f32, (x1 - x0).max(0) as f32, (y1 - y0).max(0) as f32)
    }

    /// Draws only in `rect` from now on, until [`Canvas::unclip`].
    pub fn clip(&mut self, rect: Rect) {
        let x0 = (rect.x.floor() as i32).clamp(0, self.width);
        let y0 = (rect.y.floor() as i32).clamp(0, self.height);
        let x1 = ((rect.x + rect.w).ceil() as i32).clamp(0, self.width);
        let y1 = ((rect.y + rect.h).ceil() as i32).clamp(0, self.height);
        self.clip = (x0, y0, x1, y1);
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::Clip([x0, y0, (x1 - x0).max(0), (y1 - y0).max(0)]));
        }
    }

    /// Pushes the active clip rect and intersects it with `rect` so nested widgets never clobber
    /// an outer scroll container's clip. Pair with [`Canvas::pop_clip`].
    pub fn push_clip(&mut self, rect: Rect) {
        self.push_clip_inner(rect, false);
    }

    /// Like [`Canvas::push_clip`], but marks the clip as a scrolling viewport whose scissor edge
    /// intentionally slices items as they scroll smoothly in and out of view. Pair with
    /// [`Canvas::pop_clip`].
    pub fn push_scroll_clip(&mut self, rect: Rect) {
        self.push_clip_inner(rect, true);
    }

    fn push_clip_inner(&mut self, rect: Rect, is_scroll: bool) {
        let prev = self.clip;
        self.clip_stack.push((prev, is_scroll));
        if is_scroll {
            self.scroll_clip_depth += 1;
        }
        let x0 = (rect.x.floor() as i32).clamp(prev.0, prev.2);
        let y0 = (rect.y.floor() as i32).clamp(prev.1, prev.3);
        let x1 = ((rect.x + rect.w).ceil() as i32).clamp(x0, prev.2);
        let y1 = ((rect.y + rect.h).ceil() as i32).clamp(y0, prev.3);
        self.clip = (x0, y0, x1, y1);
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::Clip([x0, y0, (x1 - x0).max(0), (y1 - y0).max(0)]));
        }
    }

    /// True when drawing inside a [`Canvas::push_scroll_clip`] viewport.
    #[must_use]
    pub(crate) fn in_scroll_clip(&self) -> bool {
        self.scroll_clip_depth > 0
    }

    /// Restores the clip rect saved by the matching [`Canvas::push_clip`] or
    /// [`Canvas::push_scroll_clip`].
    pub fn pop_clip(&mut self) {
        let (restored, was_scroll) =
            self.clip_stack.pop().unwrap_or(((0, 0, self.width, self.height), false));
        if was_scroll {
            self.scroll_clip_depth = self.scroll_clip_depth.saturating_sub(1);
        }
        self.clip = restored;
        if let Target::Gpu(frame) = &mut self.target {
            if restored == (0, 0, self.width, self.height) {
                frame.commands.push(UiCmd::Unclip);
            } else {
                frame.commands.push(UiCmd::Clip([
                    restored.0,
                    restored.1,
                    (restored.2 - restored.0).max(0),
                    (restored.3 - restored.1).max(0),
                ]));
            }
        }
    }

    /// Draws in all of it again.
    pub fn unclip(&mut self) {
        self.clip_stack.clear();
        self.scroll_clip_depth = 0;
        self.clip = (0, 0, self.width, self.height);
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::Unclip);
        }
    }

    /// Fills all of it with an opaque colour.
    pub fn clear(&mut self, color: Rgba) {
        match &mut self.target {
            Target::Cpu(pixels) => {
                pixels.as_chunks_mut::<4>().0.fill([color.0, color.1, color.2, 255]);
            }
            Target::Gpu(frame) => {
                if frame.commands.is_empty() {
                    frame.clear = [color.0, color.1, color.2, 255];
                } else {
                    frame.commands.push(UiCmd::Rect {
                        rect: [0.0, 0.0, self.width as f32, self.height as f32],
                        radius: 0.0,
                        chamfer: 0.0,
                        stroke: 0.0,
                        color0: [color.0, color.1, color.2, 255],
                        color1: [color.0, color.1, color.2, 255],
                        grad: UiGrad::Solid,
                    });
                }
            }
            Target::Inspect(rec) => {
                let full = InspectRect::new(0.0, 0.0, self.width as f32, self.height as f32);
                rec.push_paint(full, [color.0, color.1, color.2, 255], full);
            }
        }
    }

    /// Fills all of it verbatim with `color`, preserving its alpha channel (fast scrim clear for
    /// translucent overlays such as the in-game pause menu).
    pub fn clear_rgba(&mut self, color: Rgba) {
        match &mut self.target {
            Target::Cpu(pixels) => {
                pixels.as_chunks_mut::<4>().0.fill([color.0, color.1, color.2, color.3]);
            }
            Target::Gpu(frame) => {
                // Always emit a fullscreen quad (especially for translucent scrims composited
                // over a paused game via `draw_ui_over`, where the color buffer is not cleared).
                if color.3 > 0 {
                    frame.commands.push(UiCmd::Rect {
                        rect: [0.0, 0.0, self.width as f32, self.height as f32],
                        radius: 0.0,
                        chamfer: 0.0,
                        stroke: 0.0,
                        color0: rgba_arr(color),
                        color1: rgba_arr(color),
                        grad: UiGrad::Solid,
                    });
                }
            }
            Target::Inspect(rec) => {
                let full = InspectRect::new(0.0, 0.0, self.width as f32, self.height as f32);
                rec.push_paint(full, rgba_arr(color), full);
            }
        }
    }

    /// Blends `color` with integer effective alpha `a` (`0..=255`) onto `(x, y)` known to be in
    /// clip bounds.
    #[inline(always)]
    fn blend_alpha_unchecked(&mut self, x: i32, y: i32, color: Rgba, a: u32) {
        let Target::Cpu(pixels) = &mut self.target else { return };
        if a == 0 {
            return;
        }
        let at = ((y * self.width + x) * 4) as usize;
        let pixel = &mut pixels[at..at + 4];
        if a >= 255 {
            pixel.copy_from_slice(&[color.0, color.1, color.2, 255]);
            return;
        }
        let below = u32::from(pixel[3]);
        if below == 255 {
            let inv = 255 - a;
            pixel[0] = div255(u32::from(pixel[0]) * inv + u32::from(color.0) * a);
            pixel[1] = div255(u32::from(pixel[1]) * inv + u32::from(color.1) * a);
            pixel[2] = div255(u32::from(pixel[2]) * inv + u32::from(color.2) * a);
            return;
        }
        if below == 0 {
            pixel.copy_from_slice(&[color.0, color.1, color.2, a as u8]);
            return;
        }
        let under = u32::from(div255(below * (255 - a)));
        let all = (a + under).max(1);
        pixel[0] = ((u32::from(pixel[0]) * under + u32::from(color.0) * a) / all) as u8;
        pixel[1] = ((u32::from(pixel[1]) * under + u32::from(color.1) * a) / all) as u8;
        pixel[2] = ((u32::from(pixel[2]) * under + u32::from(color.2) * a) / all) as u8;
        pixel[3] = all.min(255) as u8;
    }

    /// Blends a contiguous horizontal span `x0..x1` on row `y` with integer effective alpha `a`.
    #[inline(always)]
    fn blend_span_alpha(&mut self, y: i32, x0: i32, x1: i32, color: Rgba, a: u32) {
        let Target::Cpu(pixels) = &mut self.target else { return };
        if x0 >= x1 || a == 0 {
            return;
        }
        let row = (y * self.width * 4) as usize;
        let start = row + (x0 * 4) as usize;
        let end = row + (x1 * 4) as usize;
        if a >= 255 {
            pixels[start..end].as_chunks_mut::<4>().0.fill([color.0, color.1, color.2, 255]);
            return;
        }
        let chunks = pixels[start..end].as_chunks_mut::<4>().0;
        let inv = 255 - a;
        let sr = u32::from(color.0) * a;
        let sg = u32::from(color.1) * a;
        let sb = u32::from(color.2) * a;
        // Fast branchless auto-vectorizable path when destination span is fully opaque
        // (the common case on software framebuffers).
        if chunks.len() >= 8 && chunks.iter().all(|px| px[3] == 255) {
            for pixel in chunks {
                pixel[0] = div255(u32::from(pixel[0]) * inv + sr);
                pixel[1] = div255(u32::from(pixel[1]) * inv + sg);
                pixel[2] = div255(u32::from(pixel[2]) * inv + sb);
            }
            return;
        }
        for pixel in chunks {
            let below = u32::from(pixel[3]);
            if below == 255 {
                pixel[0] = div255(u32::from(pixel[0]) * inv + sr);
                pixel[1] = div255(u32::from(pixel[1]) * inv + sg);
                pixel[2] = div255(u32::from(pixel[2]) * inv + sb);
            } else if below == 0 {
                *pixel = [color.0, color.1, color.2, a as u8];
            } else {
                let under = u32::from(div255(below * inv));
                let all = (a + under).max(1);
                pixel[0] = ((u32::from(pixel[0]) * under + sr) / all) as u8;
                pixel[1] = ((u32::from(pixel[1]) * under + sg) / all) as u8;
                pixel[2] = ((u32::from(pixel[2]) * under + sb) / all) as u8;
                pixel[3] = all.min(255) as u8;
            }
        }
    }

    /// Fills a rectangle, with soft edges where it is not on whole pixels.
    pub fn fill(&mut self, rect: Rect, color: Rgba) {
        if color.3 == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let c = rgba_arr(color);
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius: 0.0,
                chamfer: 0.0,
                stroke: 0.0,
                color0: c,
                color1: c,
                grad: UiGrad::Solid,
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            let clip = self.clip_inspect_rect();
            if let Target::Inspect(rec) = &mut self.target {
                rec.push_paint(to_inspect_rect(rect), rgba_arr(color), clip);
            }
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let full_x0 = (rect.x.ceil() as i32).clamp(x0, x1);
        let full_x1 = ((rect.x + rect.w).floor() as i32).clamp(full_x0, x1);
        let base_a = f32::from(color.3);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let cover_y = (py + 0.5 - rect.y).min(rect.y + rect.h - (py - 0.5)).clamp(0.0, 1.0);
            if cover_y <= 0.0 {
                continue;
            }
            let row_a = (base_a * cover_y) as u32;
            if full_x0 < full_x1 {
                self.blend_span_alpha(y, full_x0, full_x1, color, row_a);
            }
            for x in x0..full_x0 {
                let px = x as f32 + 0.5;
                let cover_x = (px + 0.5 - rect.x).min(rect.x + rect.w - (px - 0.5)).clamp(0.0, 1.0);
                self.blend_alpha_unchecked(x, y, color, (base_a * cover_x * cover_y) as u32);
            }
            for x in full_x1..x1 {
                let px = x as f32 + 0.5;
                let cover_x = (px + 0.5 - rect.x).min(rect.x + rect.w - (px - 0.5)).clamp(0.0, 1.0);
                self.blend_alpha_unchecked(x, y, color, (base_a * cover_x * cover_y) as u32);
            }
        }
    }

    /// Draws a horizontal alpha gradient fading `color` from opaque to transparent (`opaque_left`)
    /// or transparent to opaque (`!opaque_left`), used to soften overflowing scrollable strips.
    pub fn fade_h(&mut self, rect: Rect, color: Rgba, opaque_left: bool) {
        if color.3 == 0 || rect.w <= 0.5 || rect.h <= 0.5 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let (c0, c1) = if opaque_left {
                (rgba_arr(color), rgba_arr(color.alpha(0)))
            } else {
                (rgba_arr(color.alpha(0)), rgba_arr(color))
            };
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius: 0.0,
                chamfer: 0.0,
                stroke: 0.0,
                color0: c0,
                color1: c1,
                grad: UiGrad::SmoothH,
            });
            return;
        }
        let (x0, y0) = (rect.x.floor() as i32, rect.y.floor() as i32);
        let (x1, y1) = ((rect.x + rect.w).ceil() as i32, (rect.y + rect.h).ceil() as i32);
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x_start = x0.max(cx0);
        let x_end = x1.min(cx1);
        let y_start = y0.max(cy0);
        let y_end = y1.min(cy1);
        if x_start >= x_end || y_start >= y_end {
            return;
        }
        let base_a = f32::from(color.3);
        let span = (x_end - x_start) as usize;
        let mut stack_alphas = [0u32; 256];
        let mut heap_alphas = Vec::new();
        let alphas: &mut [u32] = if span <= stack_alphas.len() {
            &mut stack_alphas[..span]
        } else {
            heap_alphas.resize(span, 0);
            &mut heap_alphas
        };
        for (i, a_out) in alphas.iter_mut().enumerate() {
            let x = x_start + i as i32;
            let t = ((x as f32 + 0.5 - rect.x) / rect.w).clamp(0.0, 1.0);
            let s = if opaque_left { 1.0 - t } else { t };
            let cover = s * s * (3.0 - 2.0 * s);
            *a_out = (base_a * cover) as u32;
        }
        // Row-major traversal keeps every write sequential in CPU cache.
        for y in y_start..y_end {
            for (i, &a) in alphas.iter().enumerate() {
                if a > 0 {
                    self.blend_alpha_unchecked(x_start + i as i32, y, color, a);
                }
            }
        }
    }

    /// Draws a vertical smoothstep alpha scrim fading `color` from opaque to transparent
    /// (`opaque_top`) or transparent to opaque (`!opaque_top`), used over hero banners and cards.
    pub fn fade_v(&mut self, rect: Rect, color: Rgba, opaque_top: bool) {
        if color.3 == 0 || rect.w <= 0.5 || rect.h <= 0.5 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let (c0, c1) = if opaque_top {
                (rgba_arr(color), rgba_arr(color.alpha(0)))
            } else {
                (rgba_arr(color.alpha(0)), rgba_arr(color))
            };
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius: 0.0,
                chamfer: 0.0,
                stroke: 0.0,
                color0: c0,
                color1: c1,
                grad: UiGrad::SmoothV,
            });
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x_start = (rect.x.floor() as i32).max(cx0);
        let x_end = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y_start = (rect.y.floor() as i32).max(cy0);
        let y_end = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x_start >= x_end || y_start >= y_end {
            return;
        }
        let base_a = f32::from(color.3);
        for y in y_start..y_end {
            let t = ((y as f32 + 0.5 - rect.y) / rect.h).clamp(0.0, 1.0);
            let s = if opaque_top { 1.0 - t } else { t };
            let cover = s * s * (3.0 - 2.0 * s);
            let a = (base_a * cover) as u32;
            if a > 0 {
                self.blend_span_alpha(y, x_start, x_end, color, a);
            }
        }
    }

    /// Fills `rect` with a vertical linear gradient from `top` to `bottom`.
    pub fn fill_grad_v(&mut self, rect: Rect, top: Rgba, bottom: Rgba) {
        if (top.3 == 0 && bottom.3 == 0) || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius: 0.0,
                chamfer: 0.0,
                stroke: 0.0,
                color0: rgba_arr(top),
                color1: rgba_arr(bottom),
                grad: UiGrad::LinearV,
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            let clip = self.clip_inspect_rect();
            if let Target::Inspect(rec) = &mut self.target {
                rec.push_paint(to_inspect_rect(rect), rgba_arr(top.lerp(bottom, 0.5)), clip);
            }
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        for y in y0..y1 {
            let t = ((y as f32 + 0.5 - rect.y) / rect.h).clamp(0.0, 1.0);
            let col = top.lerp(bottom, t);
            if col.3 > 0 {
                self.blend_span_alpha(y, x0, x1, col, u32::from(col.3));
            }
        }
    }

    /// Fills `rect` with a horizontal linear gradient from `left` to `right`.
    pub fn fill_grad_h(&mut self, rect: Rect, left: Rgba, right: Rgba) {
        if (left.3 == 0 && right.3 == 0) || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius: 0.0,
                chamfer: 0.0,
                stroke: 0.0,
                color0: rgba_arr(left),
                color1: rgba_arr(right),
                grad: UiGrad::LinearH,
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            let clip = self.clip_inspect_rect();
            if let Target::Inspect(rec) = &mut self.target {
                rec.push_paint(to_inspect_rect(rect), rgba_arr(left.lerp(right, 0.5)), clip);
            }
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let span = (x1 - x0) as usize;
        let mut lut = Vec::with_capacity(span);
        for i in 0..span {
            let x = x0 + i as i32;
            let t = ((x as f32 + 0.5 - rect.x) / rect.w).clamp(0.0, 1.0);
            lut.push(left.lerp(right, t));
        }
        for y in y0..y1 {
            for (i, &col) in lut.iter().enumerate() {
                if col.3 > 0 {
                    self.blend_alpha_unchecked(x0 + i as i32, y, col, u32::from(col.3));
                }
            }
        }
    }

    /// Fills a rounded rectangle `rect` with a vertical linear gradient from `top` to `bottom`,
    /// cleanly masked to `radius` with zero square-corner bleed on both GPU and CPU paths.
    pub fn rounded_grad_v(&mut self, rect: Rect, radius: f32, top: Rgba, bottom: Rgba) {
        let radius = radius.min(self.radius_cap);
        if (top.3 == 0 && bottom.3 == 0) || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let radius = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        if radius <= 0.5 {
            self.fill_grad_v(rect, top, bottom);
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius,
                chamfer: 0.0,
                stroke: 0.0,
                color0: rgba_arr(top),
                color1: rgba_arr(bottom),
                grad: UiGrad::LinearV,
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            let clip = self.clip_inspect_rect();
            if let Target::Inspect(rec) = &mut self.target {
                rec.push_paint(to_inspect_rect(rect), rgba_arr(top.lerp(bottom, 0.5)), clip);
            }
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let hx = rect.w * 0.5;
        let hy = rect.h * 0.5;
        let rcx = rect.x + hx;
        let rcy = rect.y + hy;
        let top_r = rect.y + radius;
        let bot_r = rect.y + rect.h - radius;
        let full_x0 = (rect.x.ceil() as i32).clamp(x0, x1);
        let full_x1 = ((rect.x + rect.w).floor() as i32).clamp(full_x0, x1);
        let mid_x0 = ((rect.x + radius).ceil() as i32).clamp(x0, x1);
        let mid_x1 = ((rect.x + rect.w - radius).floor() as i32).clamp(mid_x0, x1);
        let corner_hx = hx - radius;
        let corner_hy = hy - radius;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let t = ((py - rect.y) / rect.h).clamp(0.0, 1.0);
            let col = top.lerp(bottom, t);
            if col.3 == 0 {
                continue;
            }
            if py >= top_r && py <= bot_r {
                self.blend_span_alpha(y, full_x0, full_x1, col, u32::from(col.3));
                for x in (x0..full_x0).chain(full_x1..x1) {
                    let px = x as f32 + 0.5;
                    let cov = (px + 0.5 - rect.x).min(rect.x + rect.w - (px - 0.5)).clamp(0.0, 1.0);
                    let a = (f32::from(col.3) * cov) as u32;
                    if a > 0 {
                        self.blend_alpha_unchecked(x, y, col, a);
                    }
                }
            } else {
                let dy = (py - rcy).abs() - corner_hy;
                let dy2 = dy * dy;
                // Flat interior span between the two corners has dx <= 0 and constant coverage.
                if mid_x0 < mid_x1 {
                    let cov = (0.5 - (dy - radius)).clamp(0.0, 1.0);
                    let a = (f32::from(col.3) * cov) as u32;
                    if a > 0 {
                        self.blend_span_alpha(y, mid_x0, mid_x1, col, a);
                    }
                }
                for x in (x0..mid_x0).chain(mid_x1..x1) {
                    let px = x as f32 + 0.5;
                    let dx = (px - rcx).abs() - corner_hx;
                    let dxp = dx.max(0.0);
                    let d = (dxp * dxp + dy2).sqrt() - radius;
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    let a = (f32::from(col.3) * cov) as u32;
                    if a > 0 {
                        self.blend_alpha_unchecked(x, y, col, a);
                    }
                }
            }
        }
    }

    /// Fills a rounded rectangle `rect` with a horizontal linear gradient from `left` to `right`,
    /// cleanly masked to `radius` with zero square-corner bleed on both GPU and CPU paths.
    pub fn rounded_grad_h(&mut self, rect: Rect, radius: f32, left: Rgba, right: Rgba) {
        let radius = radius.min(self.radius_cap);
        if (left.3 == 0 && right.3 == 0) || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let radius = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        if radius <= 0.5 {
            self.fill_grad_h(rect, left, right);
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius,
                chamfer: 0.0,
                stroke: 0.0,
                color0: rgba_arr(left),
                color1: rgba_arr(right),
                grad: UiGrad::LinearH,
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            let clip = self.clip_inspect_rect();
            if let Target::Inspect(rec) = &mut self.target {
                rec.push_paint(to_inspect_rect(rect), rgba_arr(left.lerp(right, 0.5)), clip);
            }
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let span = (x1 - x0) as usize;
        let mut lut = Vec::with_capacity(span);
        for i in 0..span {
            let x = x0 + i as i32;
            let t = ((x as f32 + 0.5 - rect.x) / rect.w).clamp(0.0, 1.0);
            lut.push(left.lerp(right, t));
        }
        let hx = rect.w * 0.5;
        let hy = rect.h * 0.5;
        let rcx = rect.x + hx;
        let rcy = rect.y + hy;
        let top_r = rect.y + radius;
        let bot_r = rect.y + rect.h - radius;
        let mid_x0 = ((rect.x + radius).ceil() as i32).clamp(x0, x1);
        let mid_x1 = ((rect.x + rect.w - radius).floor() as i32).clamp(mid_x0, x1);
        let mid_i0 = (mid_x0 - x0) as usize;
        let mid_i1 = (mid_x1 - x0) as usize;
        let corner_hx = hx - radius;
        let corner_hy = hy - radius;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            if py >= top_r && py <= bot_r {
                for (i, &col) in lut.iter().enumerate() {
                    if col.3 > 0 {
                        self.blend_alpha_unchecked(x0 + i as i32, y, col, u32::from(col.3));
                    }
                }
            } else {
                let dy = (py - rcy).abs() - corner_hy;
                let dy2 = dy * dy;
                // Flat interior span between the left and right corners needs no sqrt.
                if mid_i0 < mid_i1 {
                    let cov = (0.5 - (dy - radius)).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        for (i, &col) in lut[mid_i0..mid_i1].iter().enumerate() {
                            if col.3 == 0 {
                                continue;
                            }
                            let a = (f32::from(col.3) * cov) as u32;
                            if a > 0 {
                                self.blend_alpha_unchecked(mid_x0 + i as i32, y, col, a);
                            }
                        }
                    }
                }
                for i in (0..mid_i0).chain(mid_i1..span) {
                    let col = lut[i];
                    if col.3 == 0 {
                        continue;
                    }
                    let x = x0 + i as i32;
                    let px = x as f32 + 0.5;
                    let dx = (px - rcx).abs() - corner_hx;
                    let dxp = dx.max(0.0);
                    let d = (dxp * dxp + dy2).sqrt() - radius;
                    let cov = (0.5 - d).clamp(0.0, 1.0);
                    let a = (f32::from(col.3) * cov) as u32;
                    if a > 0 {
                        self.blend_alpha_unchecked(x, y, col, a);
                    }
                }
            }
        }
    }

    /// Draws a soft radial spotlight glow centred at `(cx, cy)` with smooth falloff to `radius`.
    pub fn radial_glow(&mut self, (cx, cy): (f32, f32), radius: f32, color: Rgba) {
        if color.3 == 0 || radius <= 1.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::RadialGlow {
                center: [cx, cy],
                radius,
                color: rgba_arr(color),
            });
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = ((cx - radius).floor() as i32).max(cx0);
        let y0 = ((cy - radius).floor() as i32).max(cy0);
        let x1 = ((cx + radius).ceil() as i32).min(cx1);
        let y1 = ((cy + radius).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let inv_r2 = 1.0 / (radius * radius);
        let base_a = f32::from(color.3);
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            let dy2 = dy * dy;
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - cx;
                let d2_norm = (dx * dx + dy2) * inv_r2;
                if d2_norm < 1.0 {
                    // Quadratic-cubic falloff avoids sqrt in the inner loop while looking silky smooth.
                    let inv = 1.0 - d2_norm;
                    let a = (base_a * inv * inv) as u32;
                    if a > 0 {
                        self.blend_alpha_unchecked(x, y, color, a);
                    }
                }
            }
        }
    }

    /// Draws a soft multi-layer drop shadow beneath `rect`.
    pub fn shadow(&mut self, rect: Rect, radius: f32, spread: f32, offset_y: f32, color: Rgba) {
        let radius = radius.min(self.radius_cap);
        if color.3 == 0 || spread <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::Shadow {
                rect: rect_arr(rect),
                radius,
                spread,
                offset_y,
                color: rgba_arr(color),
            });
            return;
        }
        let layers: [(f32, f32); 3] = [(1.0, 0.25), (0.62, 0.35), (0.30, 0.45)];
        for (scale, weight) in layers {
            let pad = spread * scale;
            let r = Rect::new(
                rect.x - pad,
                rect.y + offset_y * scale - pad * 0.4,
                rect.w + pad * 2.0,
                rect.h + pad * 2.0,
            );
            let a = (f32::from(color.3) * weight) as u8;
            if a > 0 {
                self.rounded(r, radius + pad * 0.65, color.alpha(a));
            }
        }
    }

    /// Draws a smooth GPU-only SDF neon outer halo around `rect` (meant to be called **before**
    /// filling the card, pill, or row so the interior stays untouched and only the smooth outer
    /// falloff blooms past the rounded edges). No-op on the CPU software fallback.
    pub fn focus_glow(&mut self, rect: Rect, radius: f32, spread: f32, color: Rgba) {
        let radius = radius.min(self.radius_cap);
        if color.3 == 0 || spread <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::Shadow {
                rect: rect_arr(rect),
                radius,
                spread,
                offset_y: 0.0,
                color: rgba_arr(color),
            });
        }
    }

    /// Draws a single crisp focus outline around `rect`. (Pair with [`Self::focus_glow`] drawn
    /// beneath the card/pill fill for a true smooth GPU outer halo without concentric rings.)
    pub fn glow_outline(&mut self, rect: Rect, radius: f32, width: f32, color: Rgba) {
        let radius = radius.min(self.radius_cap);
        if color.3 == 0 || width <= 0.0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        self.outline(rect, radius, width, color);
    }

    /// Draws a crisp 1-pixel horizontal hairline divider.
    pub fn hairline_h(&mut self, x: f32, y: f32, w: f32, color: Rgba) {
        self.fill(Rect::new(x, y.round(), w, 1.0), color);
    }

    /// Draws a crisp 1-pixel vertical hairline divider.
    pub fn hairline_v(&mut self, x: f32, y: f32, h: f32, color: Rgba) {
        self.fill(Rect::new(x.round(), y, 1.0, h), color);
    }

    /// Draws a subtle procedural architectural dot-grid over `rect` (used by FORGE-01).
    pub fn dot_grid(&mut self, rect: Rect, spacing: f32, color: Rgba) {
        if color.3 == 0 || spacing < 4.0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            frame.commands.push(UiCmd::DotGrid {
                rect: rect_arr(rect),
                spacing,
                color: rgba_arr(color),
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let step = spacing.round().max(4.0) as i32;
        let col_a = u32::from(color.3);
        let start_y = y0 + ((step - (y0 % step)) % step);
        let start_x = x0 + ((step - (x0 % step)) % step);
        let mut y = start_y;
        while y < y1 {
            let mut x = start_x;
            while x < x1 {
                self.blend_alpha_unchecked(x, y, color, col_a);
                x += step;
            }
            y += step;
        }
    }

    /// Fills a rectangle with 45-degree chamfered corners cut by `cut` pixels (used by FORGE-01).
    pub fn chamfered(&mut self, rect: Rect, cut: f32, color: Rgba) {
        if color.3 == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let c = rgba_arr(color);
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius: 0.0,
                chamfer: cut.max(0.0),
                stroke: 0.0,
                color0: c,
                color1: c,
                grad: UiGrad::Solid,
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            let clip = self.clip_inspect_rect();
            if let Target::Inspect(rec) = &mut self.target {
                rec.push_paint(to_inspect_rect(rect), rgba_arr(color), clip);
            }
            return;
        }
        let cut = cut.min(rect.w * 0.45).min(rect.h * 0.45).max(0.0);
        if cut <= 0.5 {
            self.fill(rect, color);
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let y0 = (rect.y.floor() as i32).max(cy0);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if y0 >= y1 {
            return;
        }
        let col_a = u32::from(color.3);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let from_top = (cut - (py - rect.y)).max(0.0);
            let from_bot = (cut - (rect.y + rect.h - py)).max(0.0);
            let inset = from_top.max(from_bot);
            let rx0 = ((rect.x + inset).round() as i32).max(cx0);
            let rx1 = ((rect.x + rect.w - inset).round() as i32).min(cx1);
            if rx0 < rx1 {
                self.blend_span_alpha(y, rx0, rx1, color, col_a);
            }
        }
    }

    /// Draws an outline around a 45-degree chamfered rectangle (used by FORGE-01).
    pub fn chamfered_outline(&mut self, rect: Rect, cut: f32, width: f32, color: Rgba) {
        if color.3 == 0 || rect.w <= 0.0 || rect.h <= 0.0 || width <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let c = rgba_arr(color);
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius: 0.0,
                chamfer: cut.max(0.0),
                stroke: width,
                color0: c,
                color1: c,
                grad: UiGrad::Solid,
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            return;
        }
        let cut = cut.min(rect.w * 0.45).min(rect.h * 0.45).max(0.0);
        if cut <= 0.5 {
            self.outline(rect, 0.0, width, color);
            return;
        }
        let inner = rect.inset(width);
        let inner_cut = (cut - width * 0.42).max(0.0);
        let (cx0, cy0, cx1, cy1) = self.clip;
        let y0 = (rect.y.floor() as i32).max(cy0);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if y0 >= y1 {
            return;
        }
        let col_a = u32::from(color.3);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let out_in = (cut - (py - rect.y)).max(cut - (rect.y + rect.h - py)).max(0.0);
            let ox0 = ((rect.x + out_in).round() as i32).max(cx0);
            let ox1 = ((rect.x + rect.w - out_in).round() as i32).min(cx1);
            if ox0 >= ox1 {
                continue;
            }
            if py < inner.y || py >= inner.y + inner.h || inner.w <= 0.0 {
                self.blend_span_alpha(y, ox0, ox1, color, col_a);
            } else {
                let in_in =
                    (inner_cut - (py - inner.y)).max(inner_cut - (inner.y + inner.h - py)).max(0.0);
                let ix0 = ((inner.x + in_in).round() as i32).clamp(ox0, ox1);
                let ix1 = ((inner.x + inner.w - in_in).round() as i32).clamp(ix0, ox1);
                if ox0 < ix0 {
                    self.blend_span_alpha(y, ox0, ix0, color, col_a);
                }
                if ix1 < ox1 {
                    self.blend_span_alpha(y, ix1, ox1, color, col_a);
                }
            }
        }
    }

    /// Draws a discrete segmented LED bar (e.g. 5-segment hardware compatibility meter).
    pub fn led_bar(
        &mut self,
        rect: Rect,
        filled: usize,
        total: usize,
        on_color: Rgba,
        off_color: Rgba,
        gap: f32,
    ) {
        if total == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let seg_w = ((rect.w - gap * (total.saturating_sub(1)) as f32) / total as f32).max(2.0);
        let radius = (rect.h * 0.25).min(2.0);
        for i in 0..total {
            let sx = rect.x + i as f32 * (seg_w + gap);
            let seg = Rect::new(sx, rect.y, seg_w, rect.h);
            let col = if i < filled { on_color } else { off_color };
            self.rounded(seg, radius, col);
        }
    }

    /// Fills a rectangle with corners rounded by `radius`.
    pub fn rounded(&mut self, rect: Rect, radius: f32, color: Rgba) {
        let radius = radius.min(self.radius_cap);
        if color.3 == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let c = rgba_arr(color);
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius: radius.max(0.0),
                chamfer: 0.0,
                stroke: 0.0,
                color0: c,
                color1: c,
                grad: UiGrad::Solid,
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            let clip = self.clip_inspect_rect();
            if let Target::Inspect(rec) = &mut self.target {
                rec.push_paint(to_inspect_rect(rect), rgba_arr(color), clip);
            }
            return;
        }
        let radius = radius.min(rect.w / 2.0).min(rect.h / 2.0).max(0.0);
        if radius <= 0.0 {
            self.fill(rect, color);
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let left_r = rect.x + radius;
        let right_r = rect.x + rect.w - radius;
        let top_r = rect.y + radius;
        let bot_r = rect.y + rect.h - radius;
        let full_x0 = (rect.x.ceil() as i32).clamp(x0, x1);
        let full_x1 = ((rect.x + rect.w).floor() as i32).clamp(full_x0, x1);
        let mid_x0 = (left_r.ceil() as i32).clamp(full_x0, full_x1);
        let mid_x1 = (right_r.floor() as i32).clamp(mid_x0, full_x1);
        let base_a = f32::from(color.3);
        let r_outer = radius + 0.5;
        let r_outer_sq = r_outer * r_outer;

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let cover_y = (py + 0.5 - rect.y).min(rect.y + rect.h - (py - 0.5)).clamp(0.0, 1.0);
            if cover_y <= 0.0 {
                continue;
            }
            let dy = (top_r - py).max(py - bot_r).max(0.0);
            if dy <= 0.0 {
                // Interior flat band: full horizontal span needs zero corner math!
                let row_a = (base_a * cover_y) as u32;
                if full_x0 < full_x1 {
                    self.blend_span_alpha(y, full_x0, full_x1, color, row_a);
                }
                for x in x0..full_x0 {
                    let px = x as f32 + 0.5;
                    let cx = (px + 0.5 - rect.x).min(rect.x + rect.w - (px - 0.5)).clamp(0.0, 1.0);
                    self.blend_alpha_unchecked(x, y, color, (base_a * cx * cover_y) as u32);
                }
                for x in full_x1..x1 {
                    let px = x as f32 + 0.5;
                    let cx = (px + 0.5 - rect.x).min(rect.x + rect.w - (px - 0.5)).clamp(0.0, 1.0);
                    self.blend_alpha_unchecked(x, y, color, (base_a * cx * cover_y) as u32);
                }
                continue;
            }
            // Corner row: middle flat span between left & right corners needs zero sqrt!
            if mid_x0 < mid_x1 {
                self.blend_span_alpha(y, mid_x0, mid_x1, color, (base_a * cover_y) as u32);
            }
            let dy_sq = dy * dy;
            for x in x0..mid_x0 {
                let px = x as f32 + 0.5;
                let cover_x = (px + 0.5 - rect.x).min(rect.x + rect.w - (px - 0.5)).clamp(0.0, 1.0);
                let mut cover = cover_x * cover_y;
                let dx = (left_r - px).max(0.0);
                if dx > 0.0 {
                    let d_sq = dx * dx + dy_sq;
                    if d_sq >= r_outer_sq {
                        continue;
                    }
                    cover *= (r_outer - d_sq.sqrt()).clamp(0.0, 1.0);
                }
                self.blend_alpha_unchecked(x, y, color, (base_a * cover) as u32);
            }
            for x in mid_x1..x1 {
                let px = x as f32 + 0.5;
                let cover_x = (px + 0.5 - rect.x).min(rect.x + rect.w - (px - 0.5)).clamp(0.0, 1.0);
                let mut cover = cover_x * cover_y;
                let dx = (px - right_r).max(0.0);
                if dx > 0.0 {
                    let d_sq = dx * dx + dy_sq;
                    if d_sq >= r_outer_sq {
                        continue;
                    }
                    cover *= (r_outer - d_sq.sqrt()).clamp(0.0, 1.0);
                }
                self.blend_alpha_unchecked(x, y, color, (base_a * cover) as u32);
            }
        }
    }

    /// A line around a rectangle with rounded corners, `width` thick, inside it.
    pub fn outline(&mut self, rect: Rect, radius: f32, width: f32, color: Rgba) {
        let radius = radius.min(self.radius_cap);
        if color.3 == 0 || rect.w <= 0.0 || rect.h <= 0.0 || width <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let c = rgba_arr(color);
            frame.commands.push(UiCmd::Rect {
                rect: rect_arr(rect),
                radius: radius.max(0.0),
                chamfer: 0.0,
                stroke: width,
                color0: c,
                color1: c,
                grad: UiGrad::Solid,
            });
            return;
        }
        let radius = radius.min(rect.w / 2.0).min(rect.h / 2.0).max(0.0);
        let inner = rect.inset(width);
        let inner_radius = (radius - width).max(0.0);
        if matches!(self.target, Target::Inspect(_)) {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        // Partition into 4 small corner squares + 4 straight-edge spans + hollow interior.
        // Only the 4 corner squares run rounded-corner SDF math; straight edges use fast spans.
        let corner_reach = radius.max(width) + 1.0;
        let mid_x0 = ((rect.x + corner_reach).ceil() as i32).clamp(x0, x1);
        let mid_x1 = ((rect.x + rect.w - corner_reach).floor() as i32).clamp(mid_x0, x1);
        let mid_y0 = ((rect.y + corner_reach).ceil() as i32).clamp(y0, y1);
        let mid_y1 = ((rect.y + rect.h - corner_reach).floor() as i32).clamp(mid_y0, y1);
        let base_a = f32::from(color.3);

        let edge_cov = |pos: f32, start: f32, len: f32| -> f32 {
            if len <= 0.0 {
                0.0
            } else {
                (pos + 0.5 - start).min(start + len - (pos - 0.5)).clamp(0.0, 1.0)
            }
        };
        let inside = |r: &Rect, rad: f32, px: f32, py: f32| -> f32 {
            let cx = edge_cov(px, r.x, r.w);
            let cy = edge_cov(py, r.y, r.h);
            let mut cover = cx * cy;
            if rad > 0.0 && cover > 0.0 {
                let dx = (r.x + rad - px).max(px - (r.x + r.w - rad)).max(0.0);
                let dy = (r.y + rad - py).max(py - (r.y + r.h - rad)).max(0.0);
                if dx > 0.0 && dy > 0.0 {
                    cover *= (rad + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                }
            }
            cover
        };

        // 1. Top and bottom bands: 4 corner squares + fast horizontal straight-edge spans.
        for &(band_y0, band_y1) in &[(y0, mid_y0), (mid_y1, y1)] {
            for y in band_y0..band_y1 {
                let py = y as f32 + 0.5;
                if mid_x0 < mid_x1 {
                    let cy_out = edge_cov(py, rect.y, rect.h);
                    let cy_in = edge_cov(py, inner.y, inner.h);
                    let cov = cy_out - cy_in;
                    if cov > 0.0 {
                        self.blend_span_alpha(y, mid_x0, mid_x1, color, (base_a * cov) as u32);
                    }
                }
                for x in x0..mid_x0 {
                    let px = x as f32 + 0.5;
                    let cover =
                        inside(&rect, radius, px, py) - inside(&inner, inner_radius, px, py);
                    if cover > 0.0 {
                        self.blend_alpha_unchecked(x, y, color, (base_a * cover) as u32);
                    }
                }
                for x in mid_x1..x1 {
                    let px = x as f32 + 0.5;
                    let cover =
                        inside(&rect, radius, px, py) - inside(&inner, inner_radius, px, py);
                    if cover > 0.0 {
                        self.blend_alpha_unchecked(x, y, color, (base_a * cover) as u32);
                    }
                }
            }
        }

        // 2. Straight vertical middle band: only `width`-thick left & right columns (skip hollow interior).
        if mid_y0 < mid_y1 {
            let left_end = if inner.w > 0.0 {
                ((inner.x + 1.0).ceil() as i32).clamp(x0, mid_x0)
            } else {
                mid_x0
            };
            let right_start = if inner.w > 0.0 {
                ((inner.x + inner.w - 1.0).floor() as i32).clamp(mid_x1, x1)
            } else {
                mid_x1
            };
            let mut left_alphas = [0u32; 32];
            let mut right_alphas = [0u32; 32];
            let left_len = (left_end - x0).max(0) as usize;
            let right_len = (x1 - right_start).max(0) as usize;
            let use_left_lut = left_len <= left_alphas.len();
            let use_right_lut = right_len <= right_alphas.len();
            if use_left_lut {
                for (i, out) in left_alphas[..left_len].iter_mut().enumerate() {
                    let px = (x0 + i as i32) as f32 + 0.5;
                    let cov =
                        (edge_cov(px, rect.x, rect.w) - edge_cov(px, inner.x, inner.w)).max(0.0);
                    *out = (base_a * cov) as u32;
                }
            }
            if use_right_lut {
                for (i, out) in right_alphas[..right_len].iter_mut().enumerate() {
                    let px = (right_start + i as i32) as f32 + 0.5;
                    let cov =
                        (edge_cov(px, rect.x, rect.w) - edge_cov(px, inner.x, inner.w)).max(0.0);
                    *out = (base_a * cov) as u32;
                }
            }
            for y in mid_y0..mid_y1 {
                if use_left_lut {
                    for (i, &a) in left_alphas[..left_len].iter().enumerate() {
                        if a > 0 {
                            self.blend_alpha_unchecked(x0 + i as i32, y, color, a);
                        }
                    }
                } else {
                    for x in x0..left_end {
                        let px = x as f32 + 0.5;
                        let cov = edge_cov(px, rect.x, rect.w) - edge_cov(px, inner.x, inner.w);
                        if cov > 0.0 {
                            self.blend_alpha_unchecked(x, y, color, (base_a * cov) as u32);
                        }
                    }
                }
                if use_right_lut {
                    for (i, &a) in right_alphas[..right_len].iter().enumerate() {
                        if a > 0 {
                            self.blend_alpha_unchecked(right_start + i as i32, y, color, a);
                        }
                    }
                } else {
                    for x in right_start..x1 {
                        let px = x as f32 + 0.5;
                        let cov = edge_cov(px, rect.x, rect.w) - edge_cov(px, inner.x, inner.w);
                        if cov > 0.0 {
                            self.blend_alpha_unchecked(x, y, color, (base_a * cov) as u32);
                        }
                    }
                }
            }
        }
    }
}

/// Maximum pixel count eligible for the per-image 2-slot scaled surface cache (~4 MB RGBA).
const SCALED_CACHE_MAX_PIXELS: usize = 1_048_576;

struct ScaledCache {
    slots: [Option<(u32, u32, Vec<u8>)>; 2],
    next_evict: usize,
}

impl ScaledCache {
    fn new() -> Self {
        Self { slots: [None, None], next_evict: 0 }
    }
}

fn build_mips(top: &(u32, u32, Vec<u8>)) -> Vec<(u32, u32, Vec<u8>)> {
    let mut mips = Vec::new();
    let mut cur_w = top.0;
    let mut cur_h = top.1;
    let mut cur_pixels: &[u8] = &top.2;
    while cur_w >= 16 && cur_h >= 16 {
        let (nw, nh) = (cur_w / 2, cur_h / 2);
        let mut half = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            let row0 = (y * 2 * cur_w * 4) as usize;
            let row1 = ((y * 2 + 1) * cur_w * 4) as usize;
            let dst_row = (y * nw * 4) as usize;
            for x in 0..nw {
                let x0 = (x * 2 * 4) as usize;
                let x1 = x0 + 4;
                let di = dst_row + (x * 4) as usize;
                for c in 0..4 {
                    let sum = u32::from(cur_pixels[row0 + x0 + c])
                        + u32::from(cur_pixels[row0 + x1 + c])
                        + u32::from(cur_pixels[row1 + x0 + c])
                        + u32::from(cur_pixels[row1 + x1 + c]);
                    half[di + c] = (sum >> 2) as u8;
                }
            }
        }
        mips.push((nw, nh, half));
        let last = mips.last().unwrap();
        cur_w = last.0;
        cur_h = last.1;
        cur_pixels = &last.2;
    }
    mips
}

/// A picture, with lazily built mipmaps for software downscales and zero CPU mip overhead on GPU.
pub struct Image {
    /// Top-level width, height, and RGBA8 pixels.
    top: (u32, u32, Vec<u8>),
    /// Half-resolution mipmap chain built lazily only when software downscaling or `blur_small` needs it.
    mips: OnceLock<Vec<(u32, u32, Vec<u8>)>>,
    /// True when every pixel has alpha 255 (enables zero-blend fast path for cover art).
    opaque: bool,
    /// Two-slot cache of bilinearly scaled `(width, height, rgba)` copies so repeated frames at
    /// up to two layout sizes (e.g. grid tile + detail preview) blit via `copy_from_slice`.
    scaled: Mutex<ScaledCache>,
    /// Stable VRAM texture ID used on the GPU fast path.
    tex_id: u64,
    /// Last GPU context epoch for which this image's top-level RGBA data was uploaded to VRAM.
    uploaded_epoch: AtomicU64,
}

impl Drop for Image {
    fn drop(&mut self) {
        if self.uploaded_epoch.load(Ordering::Acquire) != 0 {
            queue_tex_release(self.tex_id);
        }
    }
}

impl Image {
    /// Its pixels, four bytes each, and its size.
    pub fn pixels(&self) -> (&[u8], u32, u32) {
        (&self.top.2, self.top.0, self.top.1)
    }

    /// A picture of `size`, with four bytes for each pixel.
    pub fn new(rgba: Vec<u8>, (width, height): (u32, u32)) -> Self {
        let opaque = rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255);
        Self {
            top: (width, height, rgba),
            mips: OnceLock::new(),
            opaque,
            scaled: Mutex::new(ScaledCache::new()),
            tex_id: next_tex_id(),
            uploaded_epoch: AtomicU64::new(0),
        }
    }

    /// Picks the smallest mipmap level at least `(min_w, min_h)`, lazily generating mips only
    /// when a half-size level can actually satisfy the request.
    fn mip_for(&self, min_w: f32, min_h: f32) -> &(u32, u32, Vec<u8>) {
        if ((self.top.0 / 2) as f32) < min_w || ((self.top.1 / 2) as f32) < min_h {
            return &self.top;
        }
        let mips = self.mips.get_or_init(|| build_mips(&self.top));
        mips.iter()
            .rev()
            .find(|(w, h, _)| *w as f32 >= min_w && *h as f32 >= min_h)
            .unwrap_or(&self.top)
    }

    fn exact_level(&self, tw: u32, th: u32) -> Option<&[u8]> {
        if self.top.0 == tw && self.top.1 == th {
            return Some(&self.top.2);
        }
        self.mips
            .get()
            .and_then(|mips| mips.iter().find(|(w, h, _)| *w == tw && *h == th))
            .map(|(_, _, p)| p.as_slice())
    }

    /// A PNG's picture.
    pub fn png(bytes: &[u8]) -> Option<Self> {
        #[cfg(not(target_family = "wasm"))]
        {
            forge_app::desktop::decode_png(bytes).map(|(rgba, size)| Self::new(rgba, size))
        }
        #[cfg(target_family = "wasm")]
        {
            let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
            decoder
                .set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
            let mut reader = decoder.read_info().ok()?;
            let buf_len = reader.output_buffer_size()?;
            let mut buf = vec![0u8; buf_len];
            let info = reader.next_frame(&mut buf).ok()?;
            let raw = &buf[..info.buffer_size()];
            let pixels = (info.width as usize).checked_mul(info.height as usize)?;
            let rgba = match info.color_type {
                png::ColorType::Rgba => raw.to_vec(),
                png::ColorType::Rgb => {
                    let mut out = Vec::with_capacity(pixels * 4);
                    for px in raw.chunks_exact(3) {
                        out.extend_from_slice(&[px[0], px[1], px[2], 255]);
                    }
                    out
                }
                png::ColorType::GrayscaleAlpha => {
                    let mut out = Vec::with_capacity(pixels * 4);
                    for px in raw.chunks_exact(2) {
                        out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
                    }
                    out
                }
                png::ColorType::Grayscale => {
                    let mut out = Vec::with_capacity(pixels * 4);
                    for &g in raw {
                        out.extend_from_slice(&[g, g, g, 255]);
                    }
                    out
                }
                png::ColorType::Indexed => return None,
            };
            Some(Self::new(rgba, (info.width, info.height)))
        }
    }

    /// Its width for its height.
    pub fn shape(&self) -> f32 {
        self.top.0 as f32 / self.top.1.max(1) as f32
    }

    /// How much memory its pixels take.
    pub fn bytes(&self) -> usize {
        self.top.2.len()
    }

    /// Its top-level dimensions in pixels.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.top.0, self.top.1)
    }

    /// Its stable texture ID (unique per decoded `Image`, used for GPU caching and fade-in tracking).
    #[must_use]
    pub const fn tex_id(&self) -> u64 {
        self.tex_id
    }

    /// Builds a tiny, smooth box-blurred ambient copy of this image (e.g. `64x36`) once so
    /// full-screen blurred Hero / cover backdrops render in a single cheap bilinear blit.
    #[must_use]
    pub fn blur_small(&self, target_w: u32, target_h: u32) -> Self {
        let tw = target_w.clamp(8, 128);
        let th = target_h.clamp(8, 128);
        let (sw, sh, src) = self.mip_for(tw as f32, th as f32);
        let (sw, sh) = ((*sw).max(1), (*sh).max(1));
        let mut buf = vec![0u8; (tw * th * 4) as usize];
        for y in 0..th {
            let sy = ((y as f32 + 0.5) / th as f32 * sh as f32).clamp(0.0, (sh - 1) as f32) as u32;
            for x in 0..tw {
                let sx =
                    ((x as f32 + 0.5) / tw as f32 * sw as f32).clamp(0.0, (sw - 1) as f32) as u32;
                let si = ((sy * sw + sx) * 4) as usize;
                let di = ((y * tw + x) * 4) as usize;
                buf[di..di + 3].copy_from_slice(&src[si..si + 3]);
                buf[di + 3] = 255;
            }
        }
        // Two separable 5-tap box blur passes give a clean, silky ambient backdrop.
        let mut tmp = vec![0u8; buf.len()];
        for _ in 0..2 {
            // Horizontal pass.
            for y in 0..th as i32 {
                for x in 0..tw as i32 {
                    let mut acc = [0u32; 3];
                    for dx in -2..=2 {
                        let nx = (x + dx).clamp(0, tw as i32 - 1) as usize;
                        let si = (y as usize * tw as usize + nx) * 4;
                        acc[0] += u32::from(buf[si]);
                        acc[1] += u32::from(buf[si + 1]);
                        acc[2] += u32::from(buf[si + 2]);
                    }
                    let di = (y as usize * tw as usize + x as usize) * 4;
                    tmp[di] = (acc[0] / 5) as u8;
                    tmp[di + 1] = (acc[1] / 5) as u8;
                    tmp[di + 2] = (acc[2] / 5) as u8;
                    tmp[di + 3] = 255;
                }
            }
            // Vertical pass.
            for y in 0..th as i32 {
                for x in 0..tw as i32 {
                    let mut acc = [0u32; 3];
                    for dy in -2..=2 {
                        let ny = (y + dy).clamp(0, th as i32 - 1) as usize;
                        let si = (ny * tw as usize + x as usize) * 4;
                        acc[0] += u32::from(tmp[si]);
                        acc[1] += u32::from(tmp[si + 1]);
                        acc[2] += u32::from(tmp[si + 2]);
                    }
                    let di = (y as usize * tw as usize + x as usize) * 4;
                    buf[di] = (acc[0] / 5) as u8;
                    buf[di + 1] = (acc[1] / 5) as u8;
                    buf[di + 2] = (acc[2] / 5) as u8;
                    buf[di + 3] = 255;
                }
            }
        }
        Self {
            top: (tw, th, buf),
            mips: OnceLock::new(),
            opaque: true,
            scaled: Mutex::new(ScaledCache::new()),
            tex_id: next_tex_id(),
            uploaded_epoch: AtomicU64::new(0),
        }
    }

    /// Whether a frame that is recorded for this context finds this picture's texture there.
    pub fn is_uploaded(&self, epoch: u64) -> bool {
        epoch != 0 && self.uploaded_epoch.load(Ordering::Acquire) == epoch
    }

    /// Uploads these pixels to the texture of another picture of this size, which shows them from
    /// then on where it was drawn.
    pub fn upload_over(&self, shown: &Self, frame: &mut UiFrame) {
        frame.uploads.push(UiTextureUpload::Full {
            id: shown.tex_id,
            width: self.top.0,
            height: self.top.1,
            format: UiTextureFormat::Rgba8,
            pixels: self.top.2.clone(),
        });
    }

    /// Ensures this image's top-level pixels are queued for upload to VRAM for `frame.epoch`,
    /// returning its stable GPU texture ID.
    fn ensure_gpu_uploaded(&self, frame: &mut UiFrame) -> u64 {
        let epoch = frame.epoch;
        if epoch != 0 && self.uploaded_epoch.load(Ordering::Acquire) != epoch {
            let (w, h, ref rgba) = self.top;
            frame.uploads.push(UiTextureUpload::Full {
                id: self.tex_id,
                width: w,
                height: h,
                format: UiTextureFormat::Rgba8,
                pixels: rgba.clone(),
            });
            self.uploaded_epoch.store(epoch, Ordering::Release);
        }
        self.tex_id
    }

    /// Runs `f` with a bilinearly scaled RGBA buffer of exact size `(tw, th)`, reusing a 2-slot
    /// cache so repeated draws at up to two display sizes avoid resampling every pixel.
    fn with_scaled<R>(&self, tw: u32, th: u32, f: impl FnOnce(&[u8]) -> R) -> R {
        if let Some(pixels) = self.exact_level(tw, th) {
            return f(pixels);
        }
        let mut guard = self.scaled.lock().unwrap_or_else(PoisonError::into_inner);
        let hit_idx = guard
            .slots
            .iter()
            .position(|slot| slot.as_ref().is_some_and(|(cw, ch, _)| *cw == tw && *ch == th));
        let idx = if let Some(i) = hit_idx {
            guard.next_evict = 1 - i;
            i
        } else {
            let (sw, sh, src) = self.mip_for(tw as f32, th as f32);
            let (sw, sh) = ((*sw as i32).max(1), (*sh as i32).max(1));
            let tw_u = tw as usize;
            let th_u = th as usize;
            let mut x_table = Vec::with_capacity(tw_u);
            let inv_w = (sw as f32) / (tw as f32);
            let inv_h = (sh as f32) / (th as f32);
            let max_sx = (sw - 1) as f32;
            let max_sy = (sh - 1) as f32;
            for x in 0..tw_u {
                let sx = ((x as f32 + 0.5) * inv_w - 0.5).clamp(0.0, max_sx);
                let ix = sx as i32;
                let fx = (((sx - ix as f32) * 256.0 + 0.5) as u32).min(256);
                let jx = (ix + 1).min(sw - 1);
                x_table.push(((ix as usize) * 4, (jx as usize) * 4, fx));
            }
            let src_stride = (sw as usize) * 4;
            let mut out = vec![0u8; tw_u * th_u * 4];
            for y in 0..th_u {
                let sy = ((y as f32 + 0.5) * inv_h - 0.5).clamp(0.0, max_sy);
                let iy = sy as i32;
                let fy = (((sy - iy as f32) * 256.0 + 0.5) as u32).min(256);
                let jy = (iy + 1).min(sh - 1);
                let inv_fy = 256 - fy;
                let row0 = &src[iy as usize * src_stride..(iy as usize + 1) * src_stride];
                let row1 = &src[jy as usize * src_stride..(jy as usize + 1) * src_stride];
                let dst_row = &mut out[y * tw_u * 4..(y + 1) * tw_u * 4];
                if self.opaque {
                    for (dst, &(ix4, jx4, fx)) in
                        dst_row.as_chunks_mut::<4>().0.iter_mut().zip(&x_table)
                    {
                        let inv_fx = 256 - fx;
                        let w00 = inv_fx * inv_fy;
                        let w10 = fx * inv_fy;
                        let w01 = inv_fx * fy;
                        let w11 = fx * fy;
                        dst[0] = ((u32::from(row0[ix4]) * w00
                            + u32::from(row0[jx4]) * w10
                            + u32::from(row1[ix4]) * w01
                            + u32::from(row1[jx4]) * w11
                            + 32768)
                            >> 16) as u8;
                        dst[1] = ((u32::from(row0[ix4 + 1]) * w00
                            + u32::from(row0[jx4 + 1]) * w10
                            + u32::from(row1[ix4 + 1]) * w01
                            + u32::from(row1[jx4 + 1]) * w11
                            + 32768)
                            >> 16) as u8;
                        dst[2] = ((u32::from(row0[ix4 + 2]) * w00
                            + u32::from(row0[jx4 + 2]) * w10
                            + u32::from(row1[ix4 + 2]) * w01
                            + u32::from(row1[jx4 + 2]) * w11
                            + 32768)
                            >> 16) as u8;
                        dst[3] = 255;
                    }
                } else {
                    for (dst, &(ix4, jx4, fx)) in
                        dst_row.as_chunks_mut::<4>().0.iter_mut().zip(&x_table)
                    {
                        let inv_fx = 256 - fx;
                        let w00 = inv_fx * inv_fy;
                        let w10 = fx * inv_fy;
                        let w01 = inv_fx * fy;
                        let w11 = fx * fy;
                        for c in 0..4 {
                            dst[c] = ((u32::from(row0[ix4 + c]) * w00
                                + u32::from(row0[jx4 + c]) * w10
                                + u32::from(row1[ix4 + c]) * w01
                                + u32::from(row1[jx4 + c]) * w11
                                + 32768)
                                >> 16) as u8;
                        }
                    }
                }
            }
            let evict = guard.slots.iter().position(Option::is_none).unwrap_or(guard.next_evict);
            guard.slots[evict] = Some((tw, th, out));
            guard.next_evict = 1 - evict;
            evict
        };
        let (_, _, ref buf) = *guard.slots[idx].as_ref().unwrap();
        f(buf)
    }
}

impl Canvas<'_> {
    /// Blits a tiny opaque RGBA buffer (e.g. a pre-baked `96x54` backdrop) across `rect` in a
    /// single write-only bilinear pass with zero alpha blending.
    pub fn image_opaque_upscale(&mut self, rect: Rect, rgba: &[u8], src_w: u32, src_h: u32) {
        if src_w == 0 || src_h == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            frame.uploads.push(UiTextureUpload::Full {
                id: BACKDROP_TEX_ID,
                width: src_w,
                height: src_h,
                format: UiTextureFormat::Rgba8,
                pixels: rgba[..(src_w as usize * src_h as usize * 4)].to_vec(),
            });
            frame.commands.push(UiCmd::Image {
                rect: rect_arr(rect),
                uv: [0.0, 0.0, 1.0, 1.0],
                radius: 0.0,
                tint: [255, 255, 255, 255],
                tex_id: BACKDROP_TEX_ID,
                mask: false,
                fade: [0.0; 4],
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let Target::Cpu(dst_pixels) = &mut self.target else { return };
        let (w, h) = (src_w as i32, src_h as i32);
        let span = (x1 - x0) as usize;
        let mut x_table = Vec::with_capacity(span);
        let inv_w = (w as f32) / rect.w;
        let inv_h = (h as f32) / rect.h;
        let max_sx = (w - 1) as f32;
        let max_sy = (h - 1) as f32;
        for i in 0..span {
            let x = x0 + i as i32;
            let sx = ((x as f32 + 0.5 - rect.x) * inv_w - 0.5).clamp(0.0, max_sx);
            let ix = sx as i32;
            let fx = (((sx - ix as f32) * 256.0 + 0.5) as u32).min(256);
            let jx = (ix + 1).min(w - 1);
            x_table.push(((ix as usize) * 4, (jx as usize) * 4, fx));
        }
        let src_stride = (w as usize) * 4;
        let dst_stride = (self.width as usize) * 4;
        let mut vrow = vec![[0u8; 3]; w as usize];
        for y in y0..y1 {
            let sy = ((y as f32 + 0.5 - rect.y) * inv_h - 0.5).clamp(0.0, max_sy);
            let iy = sy as i32;
            let fy = (((sy - iy as f32) * 256.0 + 0.5) as u32).min(256);
            let jy = (iy + 1).min(h - 1);
            let inv_fy = 256 - fy;
            let row0 = &rgba[iy as usize * src_stride..(iy as usize + 1) * src_stride];
            let row1 = &rgba[jy as usize * src_stride..(jy as usize + 1) * src_stride];
            for (sx, out) in vrow.iter_mut().enumerate() {
                let s4 = sx * 4;
                out[0] =
                    ((u32::from(row0[s4]) * inv_fy + u32::from(row1[s4]) * fy + 128) >> 8) as u8;
                out[1] = ((u32::from(row0[s4 + 1]) * inv_fy + u32::from(row1[s4 + 1]) * fy + 128)
                    >> 8) as u8;
                out[2] = ((u32::from(row0[s4 + 2]) * inv_fy + u32::from(row1[s4 + 2]) * fy + 128)
                    >> 8) as u8;
            }
            let dst_start = y as usize * dst_stride + (x0 as usize) * 4;
            let dst_slice = &mut dst_pixels[dst_start..dst_start + span * 4];
            for (dst, &(ix4, jx4, fx)) in dst_slice.as_chunks_mut::<4>().0.iter_mut().zip(&x_table)
            {
                let a = vrow[ix4 >> 2];
                let b = vrow[jx4 >> 2];
                let inv_fx = 256 - fx;
                dst[0] = ((u32::from(a[0]) * inv_fx + u32::from(b[0]) * fx + 128) >> 8) as u8;
                dst[1] = ((u32::from(a[1]) * inv_fx + u32::from(b[1]) * fx + 128) >> 8) as u8;
                dst[2] = ((u32::from(a[2]) * inv_fx + u32::from(b[2]) * fx + 128) >> 8) as u8;
                dst[3] = 255;
            }
        }
    }

    /// Draws a picture over `rect`, smoothly, and as opaque as `alpha` (0 to 1) says.
    pub fn image(&mut self, rect: Rect, image: &Image, alpha: f32) {
        let alpha_u32 = (alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        if alpha_u32 == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let tex_id = image.ensure_gpu_uploaded(frame);
            frame.commands.push(UiCmd::Image {
                rect: rect_arr(rect),
                uv: [0.0, 0.0, 1.0, 1.0],
                radius: 0.0,
                tint: [255, 255, 255, alpha_u32.min(255) as u8],
                tex_id,
                mask: false,
                fade: [0.0; 4],
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let dw = rect.w.round().max(1.0) as u32;
        let dh = rect.h.round().max(1.0) as u32;
        let dst_stride = (self.width as usize) * 4;
        if (dw as usize).saturating_mul(dh as usize) <= SCALED_CACHE_MAX_PIXELS {
            let rx0 = rect.x.floor() as i32;
            let ry0 = rect.y.floor() as i32;
            let dw_i = dw as i32;
            let dh_i = dh as i32;
            let src_stride = (dw as usize) * 4;
            let fast_opaque = image.opaque && alpha_u32 >= 255;
            image.with_scaled(dw, dh, |scaled| {
                let bx0 = x0.max(rx0);
                let bx1 = x1.min(rx0 + dw_i);
                if bx0 >= bx1 {
                    return;
                }
                let sx_off = ((bx0 - rx0) as usize) * 4;
                let copy_len = ((bx1 - bx0) as usize) * 4;
                for y in y0..y1 {
                    let sy = (y - ry0).clamp(0, dh_i - 1) as usize;
                    let src_row =
                        &scaled[sy * src_stride + sx_off..sy * src_stride + sx_off + copy_len];
                    let dst_off = y as usize * dst_stride + (bx0 as usize) * 4;
                    if fast_opaque {
                        if let Target::Cpu(dst_pixels) = &mut self.target {
                            dst_pixels[dst_off..dst_off + copy_len].copy_from_slice(src_row);
                        }
                    } else if image.opaque {
                        if let Target::Cpu(dst_pixels) = &mut self.target {
                            let inv = 255 - alpha_u32;
                            let dst_chunks =
                                dst_pixels[dst_off..dst_off + copy_len].as_chunks_mut::<4>().0;
                            let src_chunks = src_row.as_chunks::<4>().0;
                            for (dst, src) in dst_chunks.iter_mut().zip(src_chunks) {
                                dst[0] =
                                    div255(u32::from(dst[0]) * inv + u32::from(src[0]) * alpha_u32);
                                dst[1] =
                                    div255(u32::from(dst[1]) * inv + u32::from(src[1]) * alpha_u32);
                                dst[2] =
                                    div255(u32::from(dst[2]) * inv + u32::from(src[2]) * alpha_u32);
                                dst[3] = 255;
                            }
                        }
                    } else {
                        let src_chunks = src_row.as_chunks::<4>().0;
                        for (i, src) in src_chunks.iter().enumerate() {
                            let sa = u32::from(src[3]);
                            let a = if alpha_u32 >= 255 {
                                sa
                            } else {
                                u32::from(div255(sa * alpha_u32))
                            };
                            if a > 0 {
                                self.blend_alpha_unchecked(
                                    bx0 + i as i32,
                                    y,
                                    Rgba(src[0], src[1], src[2], 255),
                                    a,
                                );
                            }
                        }
                    }
                }
            });
            return;
        }
        // Fallback for >1MP uncached images: precomputed x_table bilinear pass.
        let (w, h, pixels) = image.mip_for(rect.w, rect.h);
        let (w, h) = (*w as i32, *h as i32);
        if w <= 0 || h <= 0 {
            return;
        }
        // Precompute horizontal bilinear coordinates once for all rows (fixed-point 0..=256).
        let span = (x1 - x0) as usize;
        let mut stack_x = [(0usize, 0usize, 0u32); 1024];
        let mut heap_x = Vec::new();
        let x_table: &mut [(usize, usize, u32)] = if span <= stack_x.len() {
            &mut stack_x[..span]
        } else {
            heap_x.resize(span, (0, 0, 0));
            &mut heap_x
        };
        for (i, slot) in x_table.iter_mut().enumerate() {
            let x = x0 + i as i32;
            let sx =
                ((x as f32 + 0.5 - rect.x) / rect.w * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
            let ix = sx as i32;
            let fx = ((sx - ix as f32) * 256.0 + 0.5) as u32;
            let jx = (ix + 1).min(w - 1);
            *slot = ((ix as usize) * 4, (jx as usize) * 4, fx.min(256));
        }
        let src_stride = (w as usize) * 4;
        let dst_stride = (self.width as usize) * 4;
        let fast_opaque = image.opaque && alpha_u32 >= 255;
        for y in y0..y1 {
            let sy =
                ((y as f32 + 0.5 - rect.y) / rect.h * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
            let iy = sy as i32;
            let fy = (((sy - iy as f32) * 256.0 + 0.5) as u32).min(256);
            let jy = (iy + 1).min(h - 1);
            let inv_fy = 256 - fy;
            let row0 = &pixels[iy as usize * src_stride..(iy as usize + 1) * src_stride];
            let row1 = &pixels[jy as usize * src_stride..(jy as usize + 1) * src_stride];
            let dst_row = y as usize * dst_stride;
            if fast_opaque {
                for (i, &(ix4, jx4, fx)) in x_table.iter().enumerate() {
                    let inv_fx = 256 - fx;
                    let w00 = inv_fx * inv_fy;
                    let w10 = fx * inv_fy;
                    let w01 = inv_fx * fy;
                    let w11 = fx * fy;
                    let r = ((u32::from(row0[ix4]) * w00
                        + u32::from(row0[jx4]) * w10
                        + u32::from(row1[ix4]) * w01
                        + u32::from(row1[jx4]) * w11
                        + 32768)
                        >> 16) as u8;
                    let g = ((u32::from(row0[ix4 + 1]) * w00
                        + u32::from(row0[jx4 + 1]) * w10
                        + u32::from(row1[ix4 + 1]) * w01
                        + u32::from(row1[jx4 + 1]) * w11
                        + 32768)
                        >> 16) as u8;
                    let b = ((u32::from(row0[ix4 + 2]) * w00
                        + u32::from(row0[jx4 + 2]) * w10
                        + u32::from(row1[ix4 + 2]) * w01
                        + u32::from(row1[jx4 + 2]) * w11
                        + 32768)
                        >> 16) as u8;
                    let di = dst_row + (x0 as usize + i) * 4;
                    if let Target::Cpu(dst_pixels) = &mut self.target {
                        dst_pixels[di..di + 4].copy_from_slice(&[r, g, b, 255]);
                    }
                }
                continue;
            }
            for (i, &(ix4, jx4, fx)) in x_table.iter().enumerate() {
                let inv_fx = 256 - fx;
                let w00 = inv_fx * inv_fy;
                let w10 = fx * inv_fy;
                let w01 = inv_fx * fy;
                let w11 = fx * fy;
                let sa = (u32::from(row0[ix4 + 3]) * w00
                    + u32::from(row0[jx4 + 3]) * w10
                    + u32::from(row1[ix4 + 3]) * w01
                    + u32::from(row1[jx4 + 3]) * w11
                    + 32768)
                    >> 16;
                let a = if alpha_u32 >= 255 { sa } else { u32::from(div255(sa * alpha_u32)) };
                if a == 0 {
                    continue;
                }
                let r = ((u32::from(row0[ix4]) * w00
                    + u32::from(row0[jx4]) * w10
                    + u32::from(row1[ix4]) * w01
                    + u32::from(row1[jx4]) * w11
                    + 32768)
                    >> 16) as u8;
                let g = ((u32::from(row0[ix4 + 1]) * w00
                    + u32::from(row0[jx4 + 1]) * w10
                    + u32::from(row1[ix4 + 1]) * w01
                    + u32::from(row1[jx4 + 1]) * w11
                    + 32768)
                    >> 16) as u8;
                let b = ((u32::from(row0[ix4 + 2]) * w00
                    + u32::from(row0[jx4 + 2]) * w10
                    + u32::from(row1[ix4 + 2]) * w01
                    + u32::from(row1[jx4 + 2]) * w11
                    + 32768)
                    >> 16) as u8;
                let di = dst_row + (x0 as usize + i) * 4;
                if a >= 255 {
                    if let Target::Cpu(dst_pixels) = &mut self.target {
                        dst_pixels[di..di + 4].copy_from_slice(&[r, g, b, 255]);
                    }
                } else {
                    self.blend_alpha_unchecked(x0 + i as i32, y, Rgba(r, g, b, 255), a);
                }
            }
        }
    }

    /// Direct mutable access to the underlying CPU RGBA pixel buffer (panics on GPU/inspect canvas).
    pub fn pixels_mut(&mut self) -> &mut [u8] {
        match &mut self.target {
            Target::Cpu(pixels) => pixels,
            Target::Gpu(_) | Target::Inspect(_) => {
                panic!("pixels_mut called on non-CPU Canvas")
            }
        }
    }

    /// Draws `image` scaled to fill `rect` completely (center-cropped aspect-fill), ideal for
    /// widescreen Hero banners and uniform-ratio poster cards.
    pub fn image_cover(&mut self, rect: Rect, image: &Image, alpha: f32) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let alpha_u8 = (alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            if alpha_u8 == 0 {
                return;
            }
            let img_shape = image.shape().max(0.01);
            let box_shape = rect.w / rect.h;
            let uv = if img_shape > box_shape {
                let keep = box_shape / img_shape;
                let margin = (1.0 - keep) * 0.5;
                [margin, 0.0, 1.0 - margin, 1.0]
            } else {
                let keep = img_shape / box_shape;
                let margin = (1.0 - keep) * 0.5;
                [0.0, margin, 1.0, 1.0 - margin]
            };
            let tex_id = image.ensure_gpu_uploaded(frame);
            frame.commands.push(UiCmd::Image {
                rect: rect_arr(rect),
                uv,
                radius: 0.0,
                tint: [255, 255, 255, alpha_u8],
                tex_id,
                mask: false,
                fade: [0.0; 4],
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            return;
        }
        let img_shape = image.shape().max(0.01);
        let box_shape = rect.w / rect.h;
        let draw_rect = if img_shape > box_shape {
            let w = rect.h * img_shape;
            Rect::new(rect.x + (rect.w - w) * 0.5, rect.y, w, rect.h)
        } else {
            let h = rect.w / img_shape;
            Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, rect.w, h)
        };
        let prev = self.clip;
        let nx0 = (rect.x.floor() as i32).max(prev.0);
        let ny0 = (rect.y.floor() as i32).max(prev.1);
        let nx1 = ((rect.x + rect.w).ceil() as i32).min(prev.2);
        let ny1 = ((rect.y + rect.h).ceil() as i32).min(prev.3);
        self.clip = (nx0, ny0, nx1, ny1);
        self.image(draw_rect, image, alpha);
        self.clip = prev;
    }

    /// Draws `image` aspect-fitted centered inside `rect` (ideal for transparent game title logos).
    pub fn image_contain(&mut self, rect: Rect, image: &Image, alpha: f32) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let shape = image.shape().max(0.01);
        let (mut w, mut h) = (rect.w, rect.w / shape);
        if h > rect.h {
            (w, h) = (rect.h * shape, rect.h);
        }
        let place = Rect::new(rect.x + (rect.w - w) * 0.5, rect.y + (rect.h - h) * 0.5, w, h);
        self.image(place, image, alpha);
    }

    /// Draws `image` aspect-fitted centered inside `rect` with rounded corners and zero cropping.
    pub fn image_contain_rounded(&mut self, rect: Rect, radius: f32, image: &Image, alpha: f32) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let shape = image.shape().max(0.01);
        let (mut w, mut h) = (rect.w, rect.w / shape);
        if h > rect.h {
            (w, h) = (rect.h * shape, rect.h);
        }
        let place = Rect::new(rect.x + (rect.w - w) * 0.5, rect.y + (rect.h - h) * 0.5, w, h);
        self.image_rounded(place, radius.min(self.radius_cap), image, alpha, false);
    }

    /// Draws `image` clipped to a rounded rectangle with smooth anti-aliased corners.
    ///
    /// When `cover` is `true`, uses aspect-fill cropping; when `false`, stretches to `rect`.
    pub fn image_rounded(
        &mut self,
        rect: Rect,
        radius: f32,
        image: &Image,
        alpha: f32,
        cover: bool,
    ) {
        self.image_feathered(rect, radius, image, alpha, cover, [0.0; 4]);
    }

    /// Draws `image` inside `rect` with optional rounded corners (`radius`) and true per-pixel
    /// smoothstep alpha edge feathering `fade = [left, right, top, bottom]` (`0.0..=1.0` of the
    /// rect width/height). Works identically on GPU (OpenGL/Metal) and CPU software mode without
    /// hard edges or scrim color mismatch against ambient backdrops.
    pub fn image_feathered(
        &mut self,
        rect: Rect,
        radius: f32,
        image: &Image,
        alpha: f32,
        cover: bool,
        fade: [f32; 4],
    ) {
        let alpha_u32 = (alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        if alpha_u32 == 0 || rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            return;
        }
        let radius = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
        let fade = [
            fade[0].clamp(0.0, 1.0),
            fade[1].clamp(0.0, 1.0),
            fade[2].clamp(0.0, 1.0),
            fade[3].clamp(0.0, 1.0),
        ];
        let has_fade = fade.iter().any(|&f| f > 0.001);
        if let Target::Gpu(frame) = &mut self.target {
            let uv = if cover {
                let img_shape = image.shape().max(0.01);
                let box_shape = rect.w / rect.h;
                if img_shape > box_shape {
                    let keep = box_shape / img_shape;
                    let margin = (1.0 - keep) * 0.5;
                    [margin, 0.0, 1.0 - margin, 1.0]
                } else {
                    let keep = img_shape / box_shape;
                    let margin = (1.0 - keep) * 0.5;
                    [0.0, margin, 1.0, 1.0 - margin]
                }
            } else {
                [0.0, 0.0, 1.0, 1.0]
            };
            let tex_id = image.ensure_gpu_uploaded(frame);
            frame.commands.push(UiCmd::Image {
                rect: rect_arr(rect),
                uv,
                radius,
                tint: [255, 255, 255, alpha_u32.min(255) as u8],
                tex_id,
                mask: false,
                fade,
            });
            return;
        }
        if radius <= 0.5 && !has_fade {
            if cover {
                self.image_cover(rect, image, alpha);
            } else {
                self.image(rect, image, alpha);
            }
            return;
        }
        let draw_rect = if cover {
            let img_shape = image.shape().max(0.01);
            let box_shape = rect.w / rect.h;
            if img_shape > box_shape {
                let w = rect.h * img_shape;
                Rect::new(rect.x + (rect.w - w) * 0.5, rect.y, w, rect.h)
            } else {
                let h = rect.w / img_shape;
                Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, rect.w, h)
            }
        } else {
            rect
        };
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = (rect.x.floor() as i32).max(cx0);
        let y0 = (rect.y.floor() as i32).max(cy0);
        let x1 = ((rect.x + rect.w).ceil() as i32).min(cx1);
        let y1 = ((rect.y + rect.h).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let smoothstep = |edge: f32, v: f32| -> f32 {
            let t = (v / edge).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let span = (x1 - x0) as usize;
        let x_fade: Vec<f32> = if fade[0] > 0.001 || fade[1] > 0.001 {
            (0..span)
                .map(|i| {
                    let u = ((x0 + i as i32) as f32 + 0.5 - rect.x) / rect.w;
                    let mut m = 1.0f32;
                    if fade[0] > 0.001 {
                        m *= smoothstep(fade[0], u);
                    }
                    if fade[1] > 0.001 {
                        m *= smoothstep(fade[1], 1.0 - u);
                    }
                    m
                })
                .collect()
        } else {
            Vec::new()
        };
        let y_fade_at = |py: f32| -> f32 {
            if fade[2] <= 0.001 && fade[3] <= 0.001 {
                return 1.0;
            }
            let v = (py - rect.y) / rect.h;
            let mut m = 1.0f32;
            if fade[2] > 0.001 {
                m *= smoothstep(fade[2], v);
            }
            if fade[3] > 0.001 {
                m *= smoothstep(fade[3], 1.0 - v);
            }
            m
        };
        let left_r = rect.x + radius;
        let right_r = rect.x + rect.w - radius;
        let top_r = rect.y + radius;
        let bot_r = rect.y + rect.h - radius;
        let r_outer = radius + 0.5;
        let r_outer_sq = r_outer * r_outer;
        let dst_stride = (self.width as usize) * 4;
        let fast_opaque = image.opaque && alpha_u32 == 255 && !has_fade;

        // Fast cached 1:1 path for cards/thumbnails/heroes (<= 1MP): zero per-frame bilinear math!
        let dw = draw_rect.w.round().max(1.0) as u32;
        let dh = draw_rect.h.round().max(1.0) as u32;
        if (dw as usize).saturating_mul(dh as usize) <= SCALED_CACHE_MAX_PIXELS {
            let rx0 = draw_rect.x.floor() as i32;
            let ry0 = draw_rect.y.floor() as i32;
            let dw_i = dw as i32;
            let dh_i = dh as i32;
            let src_stride = (dw as usize) * 4;
            let mid_x0 = (left_r.ceil() as i32).clamp(x0, x1);
            let mid_x1 = (right_r.floor() as i32).clamp(mid_x0, x1);
            image.with_scaled(dw, dh, |scaled| {
                for y in y0..y1 {
                    let py = y as f32 + 0.5;
                    let yf = y_fade_at(py);
                    if yf <= 0.002 {
                        continue;
                    }
                    let sy = (y - ry0).clamp(0, dh_i - 1) as usize;
                    let src_row = &scaled[sy * src_stride..(sy + 1) * src_stride];
                    let dy = if radius > 0.5 { (top_r - py).max(py - bot_r).max(0.0) } else { 0.0 };
                    if fast_opaque && dy == 0.0 {
                        let bx0 = x0.max(rx0);
                        let bx1 = x1.min(rx0 + dw_i);
                        if bx0 < bx1 {
                            let sx_off = ((bx0 - rx0) as usize) * 4;
                            let len = ((bx1 - bx0) as usize) * 4;
                            let dst_off = y as usize * dst_stride + (bx0 as usize) * 4;
                            if let Target::Cpu(dst_pixels) = &mut self.target {
                                dst_pixels[dst_off..dst_off + len]
                                    .copy_from_slice(&src_row[sx_off..sx_off + len]);
                            }
                        }
                        continue;
                    }
                    if fast_opaque && mid_x0 < mid_x1 {
                        let bx0 = mid_x0.max(rx0);
                        let bx1 = mid_x1.min(rx0 + dw_i);
                        if bx0 < bx1 {
                            let sx_off = ((bx0 - rx0) as usize) * 4;
                            let len = ((bx1 - bx0) as usize) * 4;
                            let dst_off = y as usize * dst_stride + (bx0 as usize) * 4;
                            if let Target::Cpu(dst_pixels) = &mut self.target {
                                dst_pixels[dst_off..dst_off + len]
                                    .copy_from_slice(&src_row[sx_off..sx_off + len]);
                            }
                        }
                    }
                    let dy_sq = dy * dy;
                    let ranges: [(i32, i32); 2] =
                        if fast_opaque { [(x0, mid_x0), (mid_x1, x1)] } else { [(x0, x1), (0, 0)] };
                    for (rx_a, rx_b) in ranges {
                        for x in rx_a..rx_b {
                            let mut mask = yf;
                            if !x_fade.is_empty() {
                                mask *= x_fade[(x - x0) as usize];
                                if mask <= 0.002 {
                                    continue;
                                }
                            }
                            if dy > 0.0 {
                                let px = x as f32 + 0.5;
                                let dx = (left_r - px).max(px - right_r).max(0.0);
                                if dx > 0.0 {
                                    let d_sq = dx * dx + dy_sq;
                                    if d_sq >= r_outer_sq {
                                        continue;
                                    }
                                    mask *= (r_outer - d_sq.sqrt()).clamp(0.0, 1.0);
                                }
                            }
                            let sx = (x - rx0).clamp(0, dw_i - 1) as usize * 4;
                            let sa = if image.opaque { 255 } else { u32::from(src_row[sx + 3]) };
                            let eff_a = ((sa * alpha_u32) as f32 / 255.0 * mask + 0.5) as u32;
                            if eff_a > 0 {
                                self.blend_alpha_unchecked(
                                    x,
                                    y,
                                    Rgba(src_row[sx], src_row[sx + 1], src_row[sx + 2], 255),
                                    eff_a.min(255),
                                );
                            }
                        }
                    }
                }
            });
            return;
        }

        let (w, h, pixels) = image.mip_for(draw_rect.w, draw_rect.h);
        let (w, h) = (*w as i32, *h as i32);
        if w <= 0 || h <= 0 {
            return;
        }
        let src_stride = (w as usize) * 4;
        let inv_draw_w = (w as f32) / draw_rect.w;
        let inv_draw_h = (h as f32) / draw_rect.h;
        let max_sx = (w - 1) as f32;
        let max_sy = (h - 1) as f32;
        let mut x_table = Vec::with_capacity(span);
        for i in 0..span {
            let x = x0 + i as i32;
            let sx = ((x as f32 + 0.5 - draw_rect.x) * inv_draw_w - 0.5).clamp(0.0, max_sx);
            let ix = sx as i32;
            let fx = (((sx - ix as f32) * 256.0 + 0.5) as u32).min(256);
            let jx = (ix + 1).min(w - 1);
            x_table.push(((ix as usize) * 4, (jx as usize) * 4, fx));
        }
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let yf = y_fade_at(py);
            if yf <= 0.002 {
                continue;
            }
            let sy = ((py - draw_rect.y) * inv_draw_h - 0.5).clamp(0.0, max_sy);
            let iy = sy as i32;
            let fy = (((sy - iy as f32) * 256.0 + 0.5) as u32).min(256);
            let jy = (iy + 1).min(h - 1);
            let inv_fy = 256 - fy;
            let row0 = &pixels[iy as usize * src_stride..(iy as usize + 1) * src_stride];
            let row1 = &pixels[jy as usize * src_stride..(jy as usize + 1) * src_stride];
            let dy = if radius > 0.5 { (top_r - py).max(py - bot_r).max(0.0) } else { 0.0 };
            if fast_opaque && dy == 0.0 {
                let dst_start = y as usize * dst_stride + (x0 as usize) * 4;
                if let Target::Cpu(dst_pixels) = &mut self.target {
                    let dst_slice = &mut dst_pixels[dst_start..dst_start + span * 4];
                    for (dst, &(ix4, jx4, fx)) in
                        dst_slice.as_chunks_mut::<4>().0.iter_mut().zip(&x_table)
                    {
                        let inv_fx = 256 - fx;
                        let w00 = inv_fx * inv_fy;
                        let w10 = fx * inv_fy;
                        let w01 = inv_fx * fy;
                        let w11 = fx * fy;
                        dst[0] = ((u32::from(row0[ix4]) * w00
                            + u32::from(row0[jx4]) * w10
                            + u32::from(row1[ix4]) * w01
                            + u32::from(row1[jx4]) * w11
                            + 32768)
                            >> 16) as u8;
                        dst[1] = ((u32::from(row0[ix4 + 1]) * w00
                            + u32::from(row0[jx4 + 1]) * w10
                            + u32::from(row1[ix4 + 1]) * w01
                            + u32::from(row1[jx4 + 1]) * w11
                            + 32768)
                            >> 16) as u8;
                        dst[2] = ((u32::from(row0[ix4 + 2]) * w00
                            + u32::from(row0[jx4 + 2]) * w10
                            + u32::from(row1[ix4 + 2]) * w01
                            + u32::from(row1[jx4 + 2]) * w11
                            + 32768)
                            >> 16) as u8;
                        dst[3] = 255;
                    }
                }
                continue;
            }
            let dy_sq = dy * dy;
            for (i, &(ix4, jx4, fx)) in x_table.iter().enumerate() {
                let mut mask = yf;
                if !x_fade.is_empty() {
                    mask *= x_fade[i];
                    if mask <= 0.002 {
                        continue;
                    }
                }
                let x = x0 + i as i32;
                if dy > 0.0 {
                    let px = x as f32 + 0.5;
                    let dx = (left_r - px).max(px - right_r).max(0.0);
                    if dx > 0.0 {
                        let d_sq = dx * dx + dy_sq;
                        if d_sq >= r_outer_sq {
                            continue;
                        }
                        mask *= (r_outer - d_sq.sqrt()).clamp(0.0, 1.0);
                    }
                }
                let inv_fx = 256 - fx;
                let w00 = inv_fx * inv_fy;
                let w10 = fx * inv_fy;
                let w01 = inv_fx * fy;
                let w11 = fx * fy;
                let sa = if image.opaque {
                    255
                } else {
                    (u32::from(row0[ix4 + 3]) * w00
                        + u32::from(row0[jx4 + 3]) * w10
                        + u32::from(row1[ix4 + 3]) * w01
                        + u32::from(row1[jx4 + 3]) * w11
                        + 32768)
                        >> 16
                };
                let eff_a = ((sa * alpha_u32) as f32 / 255.0 * mask + 0.5) as u32;
                if eff_a == 0 {
                    continue;
                }
                let r = ((u32::from(row0[ix4]) * w00
                    + u32::from(row0[jx4]) * w10
                    + u32::from(row1[ix4]) * w01
                    + u32::from(row1[jx4]) * w11
                    + 32768)
                    >> 16) as u8;
                let g = ((u32::from(row0[ix4 + 1]) * w00
                    + u32::from(row0[jx4 + 1]) * w10
                    + u32::from(row1[ix4 + 1]) * w01
                    + u32::from(row1[jx4 + 1]) * w11
                    + 32768)
                    >> 16) as u8;
                let b = ((u32::from(row0[ix4 + 2]) * w00
                    + u32::from(row0[jx4 + 2]) * w10
                    + u32::from(row1[ix4 + 2]) * w01
                    + u32::from(row1[jx4 + 2]) * w11
                    + 32768)
                    >> 16) as u8;
                self.blend_alpha_unchecked(x, y, Rgba(r, g, b, 255), eff_a.min(255));
            }
        }
    }

    /// Alpha-blends a raw top-left RGBA buffer of size `(bw, bh)` directly onto `(ox, oy)`
    /// without building mipmaps (ideal for live interactive touch-controller previews).
    pub fn blit_rgba(&mut self, (ox, oy): (i32, i32), rgba: &[u8], (bw, bh): (u32, u32)) {
        if bw == 0 || bh == 0 || rgba.len() < bw as usize * bh as usize * 4 {
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            frame.uploads.push(UiTextureUpload::Full {
                id: BLIT_TEX_ID,
                width: bw,
                height: bh,
                format: UiTextureFormat::Rgba8,
                pixels: rgba[..(bw as usize * bh as usize * 4)].to_vec(),
            });
            frame.commands.push(UiCmd::Image {
                rect: [ox as f32, oy as f32, bw as f32, bh as f32],
                uv: [0.0, 0.0, 1.0, 1.0],
                radius: 0.0,
                tint: [255, 255, 255, 255],
                tex_id: BLIT_TEX_ID,
                mask: false,
                fade: [0.0; 4],
            });
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = ox.max(cx0);
        let y0 = oy.max(cy0);
        let x1 = (ox + bw as i32).min(cx1);
        let y1 = (oy + bh as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let Target::Cpu(dst_pixels) = &mut self.target else { return };
        let dst_w = self.width as usize;
        let src_w = bw as usize;
        for y in y0..y1 {
            let sy = (y - oy) as usize;
            let dy = y as usize;
            let srow = sy * src_w;
            let drow = dy * dst_w;
            for x in x0..x1 {
                let sx = (x - ox) as usize;
                let si = (srow + sx) * 4;
                let a = u32::from(rgba[si + 3]);
                if a == 0 {
                    continue;
                }
                let di = (drow + x as usize) * 4;
                if a == 255 {
                    dst_pixels[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
                } else {
                    let inv = 255 - a;
                    dst_pixels[di] =
                        div255(u32::from(rgba[si]) * a + u32::from(dst_pixels[di]) * inv);
                    dst_pixels[di + 1] =
                        div255(u32::from(rgba[si + 1]) * a + u32::from(dst_pixels[di + 1]) * inv);
                    dst_pixels[di + 2] =
                        div255(u32::from(rgba[si + 2]) * a + u32::from(dst_pixels[di + 2]) * inv);
                    dst_pixels[di + 3] = 255;
                }
            }
        }
    }

    /// Fills an anti-aliased circle centred at `(cx, cy)` with radius `r`.
    pub fn circle(&mut self, (cx, cy): (f32, f32), r: f32, color: Rgba) {
        if r <= 0.0 || color.3 == 0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let c = rgba_arr(color);
            frame.commands.push(UiCmd::Rect {
                rect: [cx - r, cy - r, r * 2.0, r * 2.0],
                radius: r,
                chamfer: 0.0,
                stroke: 0.0,
                color0: c,
                color1: c,
                grad: UiGrad::Solid,
            });
            return;
        }
        if matches!(self.target, Target::Inspect(_)) {
            let clip = self.clip_inspect_rect();
            if let Target::Inspect(rec) = &mut self.target {
                rec.push_paint(
                    InspectRect::new(cx - r, cy - r, r * 2.0, r * 2.0),
                    rgba_arr(color),
                    clip,
                );
            }
            return;
        }
        let (cx0, cy0, cx1, cy1) = self.clip;
        let x0 = ((cx - r - 1.0).floor() as i32).max(cx0);
        let y0 = ((cy - r - 1.0).floor() as i32).max(cy0);
        let x1 = ((cx + r + 1.0).ceil() as i32).min(cx1);
        let y1 = ((cy + r + 1.0).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let r_inner = (r - 0.5).max(0.0);
        let r_inner_sq = r_inner * r_inner;
        let r_outer = r + 0.5;
        let r_outer_sq = r_outer * r_outer;
        let base_a = f32::from(color.3);
        let col_a = u32::from(color.3);
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            let dy_sq = dy * dy;
            if dy_sq >= r_outer_sq {
                continue;
            }
            let (full_x0, full_x1) = if dy_sq < r_inner_sq {
                let hw = (r_inner_sq - dy_sq).sqrt();
                let fx0 = ((cx - hw).ceil() as i32).clamp(x0, x1);
                let fx1 = ((cx + hw).floor() as i32).clamp(fx0, x1);
                if fx0 < fx1 {
                    self.blend_span_alpha(y, fx0, fx1, color, col_a);
                }
                (fx0, fx1)
            } else {
                (x1, x1)
            };
            for x in x0..full_x0 {
                let dx = x as f32 + 0.5 - cx;
                let d_sq = dx * dx + dy_sq;
                if d_sq < r_outer_sq {
                    let cover = (r_outer - d_sq.sqrt()).clamp(0.0, 1.0);
                    self.blend_alpha_unchecked(x, y, color, (base_a * cover) as u32);
                }
            }
            for x in full_x1..x1 {
                let dx = x as f32 + 0.5 - cx;
                let d_sq = dx * dx + dy_sq;
                if d_sq < r_outer_sq {
                    let cover = (r_outer - d_sq.sqrt()).clamp(0.0, 1.0);
                    self.blend_alpha_unchecked(x, y, color, (base_a * cover) as u32);
                }
            }
        }
    }

    /// Draws an anti-aliased circular outline centred at `(cx, cy)` with radius `r` and width
    /// `thickness`.
    pub fn ring(&mut self, (cx, cy): (f32, f32), r: f32, thickness: f32, color: Rgba) {
        if r <= 0.0 || thickness <= 0.0 || color.3 == 0 {
            return;
        }
        if let Target::Gpu(frame) = &mut self.target {
            let outer_r = r + thickness * 0.5;
            let c = rgba_arr(color);
            frame.commands.push(UiCmd::Rect {
                rect: [cx - outer_r, cy - outer_r, outer_r * 2.0, outer_r * 2.0],
                radius: outer_r,
                chamfer: 0.0,
                stroke: thickness,
                color0: c,
                color1: c,
                grad: UiGrad::Solid,
            });
            return;
        }
        let half = thickness * 0.5;
        let reach = half + 0.5;
        let (cx0, cy0, cx1, cy1) = self.clip;
        let outer = r + reach;
        let outer_sq = outer * outer;
        let hole = (r - reach).max(0.0);
        let hole_sq = hole * hole;
        let x0 = ((cx - outer - 0.5).floor() as i32).max(cx0);
        let y0 = ((cy - outer - 0.5).floor() as i32).max(cy0);
        let x1 = ((cx + outer + 0.5).ceil() as i32).min(cx1);
        let y1 = ((cy + outer + 0.5).ceil() as i32).min(cy1);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let base_a = f32::from(color.3);
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - cy;
            let dy_sq = dy * dy;
            if dy_sq >= outer_sq {
                continue;
            }
            let (skip_x0, skip_x1) = if dy_sq < hole_sq {
                let hw = (hole_sq - dy_sq).sqrt();
                let sx0 = ((cx - hw).ceil() as i32).clamp(x0, x1);
                let sx1 = ((cx + hw).floor() as i32).clamp(sx0, x1);
                (sx0, sx1)
            } else {
                (x1, x1)
            };
            for x in x0..skip_x0 {
                let dx = x as f32 + 0.5 - cx;
                let d_sq = dx * dx + dy_sq;
                if d_sq < outer_sq {
                    let dist = (d_sq.sqrt() - r).abs();
                    if dist < reach {
                        self.blend_alpha_unchecked(
                            x,
                            y,
                            color,
                            (base_a * (reach - dist).clamp(0.0, 1.0)) as u32,
                        );
                    }
                }
            }
            for x in skip_x1..x1 {
                let dx = x as f32 + 0.5 - cx;
                let d_sq = dx * dx + dy_sq;
                if d_sq < outer_sq {
                    let dist = (d_sq.sqrt() - r).abs();
                    if dist < reach {
                        self.blend_alpha_unchecked(
                            x,
                            y,
                            color,
                            (base_a * (reach - dist).clamp(0.0, 1.0)) as u32,
                        );
                    }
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

/// The faces of the built-in fonts: Noto Sans, Noto Sans Mono, Noto Serif, Phosphor UI icons,
/// and PromptFont controller and keyboard prompt glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// Noto Sans Regular.
    Regular,
    /// Noto Sans Bold.
    Bold,
    /// Noto Sans Mono Regular (tabular monospace for hardware spec plates and telemetry).
    Mono,
    /// Noto Sans Mono Bold.
    MonoBold,
    /// Noto Serif Regular (editorial display typography for FOLIO).
    Serif,
    /// Noto Serif Bold.
    SerifBold,
    /// Phosphor Icons Regular (MIT).
    Icons,
    /// PromptFont gamepad/keyboard/mouse glyphs (SIL OFL 1.1).
    Prompts,
}

/// Internal cache key face distinguishing built-in Noto faces from the CJK fallback font.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum GlyphFace {
    Builtin(Face),
    Cjk,
}

const ATLAS_SIZE: u32 = 1024;
/// Upper bound on cached CPU glyph bitmaps before resetting on font-size churn.
const MAX_CPU_GLYPHS: usize = 4096;

/// GPU shelf-packed `Alpha8` glyph atlas shared across all faces inside a [`Text`] instance.
struct GlyphAtlas {
    tex_id: u64,
    epoch: u64,
    cursor_x: u32,
    cursor_y: u32,
    row_h: u32,
    uvs: HashMap<(GlyphFace, GlyphId, u32), [f32; 4]>,
    /// Previous atlas textures rotated out mid-frame; freed on the next frame so earlier draw
    /// commands in the current frame keep valid texture references.
    retired: Vec<u64>,
    last_frame_cmds: usize,
}

impl GlyphAtlas {
    fn new() -> Self {
        Self {
            tex_id: next_tex_id(),
            epoch: 0,
            cursor_x: 1,
            cursor_y: 1,
            row_h: 0,
            uvs: HashMap::new(),
            retired: Vec::new(),
            last_frame_cmds: 0,
        }
    }

    fn reset(&mut self, frame: &mut UiFrame, rotate_tex: bool) {
        if rotate_tex && self.epoch == frame.epoch {
            self.retired.push(self.tex_id);
            self.tex_id = next_tex_id();
        }
        self.epoch = frame.epoch;
        self.cursor_x = 1;
        self.cursor_y = 1;
        self.row_h = 0;
        self.uvs.clear();
        frame.uploads.push(UiTextureUpload::Full {
            id: self.tex_id,
            width: ATLAS_SIZE,
            height: ATLAS_SIZE,
            format: UiTextureFormat::Alpha8,
            pixels: vec![0u8; (ATLAS_SIZE * ATLAS_SIZE) as usize],
        });
    }

    fn uv_for(
        &mut self,
        frame: &mut UiFrame,
        key: (GlyphFace, GlyphId, u32),
        gw: u32,
        gh: u32,
        cover: &[u8],
    ) -> Option<[f32; 4]> {
        if gw == 0 || gh == 0 || gw + 2 > ATLAS_SIZE || gh + 2 > ATLAS_SIZE {
            return None;
        }
        // Release retired mid-frame overflow textures once a new frame has begun.
        if !self.retired.is_empty() && frame.commands.len() < self.last_frame_cmds {
            frame.releases.append(&mut self.retired);
        }
        self.last_frame_cmds = frame.commands.len();
        if self.epoch != frame.epoch {
            self.retired.clear();
            self.reset(frame, false);
        }
        if let Some(&uv) = self.uvs.get(&key) {
            return Some(uv);
        }
        if self.cursor_x + gw + 1 > ATLAS_SIZE {
            self.cursor_x = 1;
            self.cursor_y += self.row_h + 1;
            self.row_h = 0;
        }
        if self.cursor_y + gh + 1 > ATLAS_SIZE {
            // Rotate to a fresh texture ID so earlier glyph commands in this frame are not wiped.
            self.reset(frame, !frame.commands.is_empty());
        }
        let (ax, ay) = (self.cursor_x, self.cursor_y);
        self.cursor_x += gw + 1;
        self.row_h = self.row_h.max(gh);
        frame.uploads.push(UiTextureUpload::SubRect {
            id: self.tex_id,
            x: ax,
            y: ay,
            width: gw,
            height: gh,
            format: UiTextureFormat::Alpha8,
            pixels: cover.to_vec(),
        });
        let inv = 1.0 / ATLAS_SIZE as f32;
        let uv = [ax as f32 * inv, ay as f32 * inv, (ax + gw) as f32 * inv, (ay + gh) as f32 * inv];
        self.uvs.insert(key, uv);
        Some(uv)
    }
}

impl Drop for GlyphAtlas {
    fn drop(&mut self) {
        if self.epoch != 0 {
            queue_tex_release(self.tex_id);
        }
        for id in self.retired.drain(..) {
            queue_tex_release(id);
        }
    }
}

struct SharedFonts {
    regular: FontRef<'static>,
    bold: FontRef<'static>,
    mono: FontRef<'static>,
    mono_bold: FontRef<'static>,
    serif: FontRef<'static>,
    serif_bold: FontRef<'static>,
    icons: FontRef<'static>,
    prompts: FontRef<'static>,
    cjk: Option<FontRef<'static>>,
}

fn shared_fonts() -> &'static SharedFonts {
    static FONTS: std::sync::OnceLock<SharedFonts> = std::sync::OnceLock::new();
    FONTS.get_or_init(|| {
        let font = |bytes| FontRef::try_from_slice(bytes).expect("the built-in font is a font");
        #[cfg(has_cjk_subset_font)]
        let cjk = Some(font(include_bytes!("../assets/fonts/NotoSansCJK-Subset.otf")));
        #[cfg(not(has_cjk_subset_font))]
        let cjk = None;
        SharedFonts {
            regular: font(include_bytes!("../assets/fonts/NotoSans-Regular.ttf")),
            bold: font(include_bytes!("../assets/fonts/NotoSans-Bold.ttf")),
            mono: font(include_bytes!("../assets/fonts/NotoSansMono-Regular.ttf")),
            mono_bold: font(include_bytes!("../assets/fonts/NotoSansMono-Bold.ttf")),
            serif: font(include_bytes!("../assets/fonts/NotoSerif-Regular.ttf")),
            serif_bold: font(include_bytes!("../assets/fonts/NotoSerif-Bold.ttf")),
            icons: font(include_bytes!("../assets/fonts/Phosphor.ttf")),
            prompts: font(include_bytes!("../assets/fonts/PromptFont.ttf")),
            cjk,
        }
    })
}

/// Returns `true` for CJK ideographs, kana, and fullwidth characters that allow line breaks
/// between adjacent characters without spaces.
fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x3000..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0xFF00..=0xFFEF
    )
}

/// Characters that should stay attached to the preceding CJK character instead of starting a line.
fn is_cjk_closing_punct(c: char) -> bool {
    matches!(
        c,
        '。' | '、'
            | '！'
            | '？'
            | '：'
            | '；'
            | '，'
            | '．'
            | '）'
            | '】'
            | '」'
            | '』'
            | '》'
            | '〉'
            | '…'
            | '・'
    )
}

/// Text: its fonts, and the glyphs made so far.
pub struct Text {
    fonts: &'static SharedFonts,
    glyphs: HashMap<(GlyphFace, GlyphId, u32), Option<Glyph>>,
    atlas: GlyphAtlas,
    least: f32,
}

impl Default for Text {
    fn default() -> Self {
        Self::new()
    }
}

impl Text {
    /// Built-in fonts: Noto Sans, Noto Sans Mono, Noto Serif, Phosphor Icons, and PromptFont.
    pub fn new() -> Self {
        Self { fonts: shared_fonts(), glyphs: HashMap::new(), atlas: GlyphAtlas::new(), least: 0.0 }
    }

    /// The least size that words are drawn at from now on, in pixels, whatever is asked for: a
    /// phone's screen is read from an arm away. It holds for what is measured too.
    pub fn set_least(&mut self, size: f32) {
        self.least = size;
    }

    fn size(&self, size: f32, face: Face) -> f32 {
        if matches!(face, Face::Icons | Face::Prompts) { size } else { size.max(self.least) }
    }

    fn font(&self, face: Face) -> &FontRef<'static> {
        match face {
            Face::Regular => &self.fonts.regular,
            Face::Bold => &self.fonts.bold,
            Face::Mono => &self.fonts.mono,
            Face::MonoBold => &self.fonts.mono_bold,
            Face::Serif => &self.fonts.serif,
            Face::SerifBold => &self.fonts.serif_bold,
            Face::Icons => &self.fonts.icons,
            Face::Prompts => &self.fonts.prompts,
        }
    }

    fn font_for(&self, face: GlyphFace) -> &FontRef<'static> {
        match face {
            GlyphFace::Builtin(f) => self.font(f),
            GlyphFace::Cjk => self.fonts.cjk.as_ref().unwrap_or(&self.fonts.regular),
        }
    }

    fn resolve_glyph(&self, face: Face, c: char) -> (GlyphFace, GlyphId) {
        let primary = self.font(face);
        let id = primary.glyph_id(c);
        if id != GlyphId(0) || matches!(face, Face::Icons | Face::Prompts) {
            return (GlyphFace::Builtin(face), id);
        }
        if let Some(cjk) = &self.fonts.cjk {
            let cid = cjk.glyph_id(c);
            if cid != GlyphId(0) {
                return (GlyphFace::Cjk, cid);
            }
        }
        (GlyphFace::Builtin(face), id)
    }

    /// Returns `true` when `c` has a non-missing glyph in `face` or the bundled CJK fallback font.
    #[must_use]
    pub fn has_glyph(&self, c: char, face: Face) -> bool {
        let (_, id) = self.resolve_glyph(face, c);
        id != GlyphId(0)
    }

    /// How wide `text` is at `size` pixels.
    pub fn width(&self, text: &str, size: f32, face: Face) -> f32 {
        let size = self.size(size, face);
        let scale = PxScale::from(size);
        let mut width = 0.0;
        let mut before: Option<(GlyphFace, GlyphId)> = None;
        for c in text.chars() {
            let (gf, id) = self.resolve_glyph(face, c);
            let scaled = self.font_for(gf).as_scaled(scale);
            if let Some((bf, bid)) = before
                && bf == gf
            {
                width += scaled.kern(bid, id);
            }
            width += scaled.h_advance(id);
            before = Some((gf, id));
        }
        width
    }

    /// Where the ink of `glyph` is at `size` pixels, from its pen's place on the baseline. An
    /// icon's ink is seldom in the middle of its advance or of its line.
    pub fn ink(&self, glyph: &str, size: f32, face: Face) -> Rect {
        let font = self.font(face);
        let scaled = font.as_scaled(PxScale::from(size));
        let (h, v) = (scaled.h_scale_factor(), scaled.v_scale_factor());
        let Some(b) =
            glyph.chars().next().and_then(|c| font.outline(font.glyph_id(c))).map(|o| o.bounds)
        else {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        };
        let (x0, x1) = (b.min.x.min(b.max.x) * h, b.min.x.max(b.max.x) * h);
        let (y0, y1) = (-b.min.y.max(b.max.y) * v, -b.min.y.min(b.max.y) * v);
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    /// How far the font goes above its baseline, and below it, at `size` pixels.
    pub fn metrics(&self, size: f32, face: Face) -> (f32, f32) {
        let size = self.size(size, face);
        let font = self.font(face).as_scaled(PxScale::from(size));
        (font.ascent(), -font.descent())
    }

    /// `text`, cut to `width` pixels with "…" when it is wider (zero allocation when it fits).
    pub fn fit<'a>(
        &self,
        text: &'a str,
        size: f32,
        face: Face,
        width: f32,
    ) -> std::borrow::Cow<'a, str> {
        use std::borrow::Cow;
        let size = self.size(size, face);
        if width <= 0.0 || text.is_empty() {
            return Cow::Borrowed("");
        }
        let scale = PxScale::from(size);
        let primary = self.font(face).as_scaled(scale);
        let ell_id = primary.glyph_id('…');
        let ell_w = primary.h_advance(ell_id);
        let mut total = 0.0f32;
        let mut before: Option<(GlyphFace, GlyphId)> = None;
        let mut best_end: Option<usize> = None;
        for (idx, c) in text.char_indices() {
            let (gf, id) = self.resolve_glyph(face, c);
            let scaled = self.font_for(gf).as_scaled(scale);
            if let Some((bf, prev)) = before
                && bf == gf
            {
                total += scaled.kern(prev, id);
            }
            total += scaled.h_advance(id);
            before = Some((gf, id));
            let end = idx + c.len_utf8();
            let ell_kern =
                if gf == GlyphFace::Builtin(face) { primary.kern(id, ell_id) } else { 0.0 };
            if total + ell_w <= width && total + ell_kern + ell_w <= width {
                best_end = Some(end);
            }
        }
        if total <= width {
            return Cow::Borrowed(text);
        }
        let Some(end) = best_end else {
            return if ell_w <= width { Cow::Borrowed("…") } else { Cow::Borrowed("") };
        };
        let trimmed = text[..end].trim_end();
        let mut out = String::with_capacity(trimmed.len() + '…'.len_utf8());
        out.push_str(trimmed);
        out.push('…');
        Cow::Owned(out)
    }

    /// Returns the rightmost slice of `text` that fits within `width` pixels so an actively edited
    /// text input keeps the typing caret visible at the end.
    pub fn fit_tail<'a>(&self, text: &'a str, size: f32, face: Face, width: f32) -> &'a str {
        let size = self.size(size, face);
        if width <= 0.0 || text.is_empty() {
            return "";
        }
        if self.width(text, size, face) <= width {
            return text;
        }
        let scale = PxScale::from(size);
        let mut total = 0.0f32;
        let mut after: Option<(GlyphFace, GlyphId)> = None;
        let mut start = text.len();
        for (idx, c) in text.char_indices().rev() {
            let (gf, id) = self.resolve_glyph(face, c);
            let scaled = self.font_for(gf).as_scaled(scale);
            let kern = after
                .and_then(|(af, next)| (af == gf).then(|| scaled.kern(id, next)))
                .unwrap_or(0.0);
            let step = scaled.h_advance(id) + kern;
            if total + step > width {
                break;
            }
            total += step;
            after = Some((gf, id));
            start = idx;
        }
        &text[start..]
    }

    /// `text` broken into lines no wider than `width`, at most `lines` of them; the last one is
    /// cut when there is more (linear in character count, with CJK character-break support).
    pub fn wrap(&self, text: &str, size: f32, face: Face, width: f32, lines: usize) -> Vec<String> {
        let size = self.size(size, face);
        if lines == 0 || width <= 0.0 || text.is_empty() {
            return Vec::new();
        }
        let scale = PxScale::from(size);
        let primary = self.font(face).as_scaled(scale);
        let space_id = primary.glyph_id(' ');
        let space_w = primary.h_advance(space_id);

        // Tokenize into `(slice, preceded_by_space)` segments: whitespace separates Latin/Cyrillic/
        // Hangul words, while CJK characters break individually (keeping closing punctuation glued).
        let mut tokens: Vec<(&str, bool)> = Vec::new();
        let mut chars = text.char_indices().peekable();
        let mut had_space = false;
        while let Some((start, c)) = chars.next() {
            if c.is_whitespace() {
                had_space = true;
                continue;
            }
            if is_cjk_char(c) {
                let mut end = start + c.len_utf8();
                while let Some(&(next_idx, next_c)) = chars.peek() {
                    if is_cjk_closing_punct(next_c) {
                        end = next_idx + next_c.len_utf8();
                        chars.next();
                    } else {
                        break;
                    }
                }
                tokens.push((&text[start..end], had_space));
                had_space = false;
            } else {
                let mut end = start + c.len_utf8();
                while let Some(&(next_idx, next_c)) = chars.peek() {
                    if next_c.is_whitespace() || is_cjk_char(next_c) {
                        break;
                    }
                    end = next_idx + next_c.len_utf8();
                    chars.next();
                }
                tokens.push((&text[start..end], had_space));
                had_space = false;
            }
        }

        type GlyphRun = (f32, Option<(GlyphFace, GlyphId)>, Option<(GlyphFace, GlyphId)>);
        let measure_seg = |seg: &str| -> GlyphRun {
            let mut w = 0.0f32;
            let mut first = None;
            let mut prev: Option<(GlyphFace, GlyphId)> = None;
            for c in seg.chars() {
                let (gf, id) = self.resolve_glyph(face, c);
                let scaled = self.font_for(gf).as_scaled(scale);
                if first.is_none() {
                    first = Some((gf, id));
                }
                if let Some((pf, pid)) = prev
                    && pf == gf
                {
                    w += scaled.kern(pid, id);
                }
                w += scaled.h_advance(id);
                prev = Some((gf, id));
            }
            (w, first, prev)
        };

        let mut all: Vec<String> = Vec::with_capacity(lines.min(8));
        let mut line = String::new();
        let mut line_w = 0.0f32;
        let mut line_last: Option<(GlyphFace, GlyphId)> = None;
        let mut overflowed = false;

        for (seg, sep_space) in tokens {
            if all.len() + 1 == lines && overflowed {
                if sep_space && !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(seg);
                continue;
            }
            let (seg_w, first_id, last_id) = measure_seg(seg);
            if line.is_empty() {
                line.push_str(seg);
                line_w = seg_w;
                line_last = last_id;
                continue;
            }
            let join_w = if sep_space {
                let k1 = line_last
                    .and_then(|(lf, lid)| {
                        (lf == GlyphFace::Builtin(face)).then(|| primary.kern(lid, space_id))
                    })
                    .unwrap_or(0.0);
                let k2 = first_id
                    .and_then(|(ff, fid)| {
                        (ff == GlyphFace::Builtin(face)).then(|| primary.kern(space_id, fid))
                    })
                    .unwrap_or(0.0);
                k1 + space_w + k2 + seg_w
            } else {
                let k = match (line_last, first_id) {
                    (Some((lf, lid)), Some((ff, fid))) if lf == ff => {
                        self.font_for(lf).as_scaled(scale).kern(lid, fid)
                    }
                    _ => 0.0,
                };
                k + seg_w
            };
            if line_w + join_w <= width {
                if sep_space {
                    line.push(' ');
                }
                line.push_str(seg);
                line_w += join_w;
                line_last = last_id;
            } else if all.len() + 1 == lines {
                if sep_space {
                    line.push(' ');
                }
                line.push_str(seg);
                overflowed = true;
            } else {
                all.push(std::mem::take(&mut line));
                line.push_str(seg);
                line_w = seg_w;
                line_last = last_id;
            }
        }
        if !line.is_empty() {
            all.push(line);
        }
        if let Some(last) = all.last_mut()
            && (overflowed || line_w > width)
        {
            *last = self.fit(last, size, face, width).into_owned();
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
        let size = self.size(size, face);
        let y = if face == Face::Icons { y + size * 0.175 } else { y };
        if matches!(canvas.target, Target::Inspect(_)) {
            let w = self.width(text, size, face);
            let clip = canvas.clip_inspect_rect();
            let rect = InspectRect::new(x, y - size * 0.82, w, size * 1.1);
            // Skip text runs completely outside the active clip rect (culled by the rasterizer).
            let in_clip = clip.w > 0.0
                && clip.h > 0.0
                && rect.x + rect.w > clip.x
                && rect.x < clip.x + clip.w
                && rect.y + rect.h > clip.y
                && rect.y < clip.y + clip.h;
            let scroll_clip = canvas.in_scroll_clip();
            if in_clip
                && face != Face::Icons
                && let Target::Inspect(rec) = &mut canvas.target
            {
                let recorded = if scroll_clip {
                    // Inside a scroll viewport, partial scissor clipping at the container edge is
                    // expected; record the visible portion so contrast checks still run without
                    // forcing views to pop text out before it scrolls off screen.
                    let vx0 = rect.x.max(clip.x);
                    let vy0 = rect.y.max(clip.y);
                    let vx1 = (rect.x + rect.w).min(clip.x + clip.w);
                    let vy1 = (rect.y + rect.h).min(clip.y + clip.h);
                    InspectRect::new(vx0, vy0, (vx1 - vx0).max(0.0), (vy1 - vy0).max(0.0))
                } else {
                    rect
                };
                if recorded.w > 0.5 && recorded.h > 0.5 {
                    rec.push_text(text, recorded, size, rgba_arr(color), clip);
                }
            }
            return w;
        }
        let scale = PxScale::from(size);
        let mut pen = x;
        let mut before: Option<(GlyphFace, GlyphId)> = None;
        let key = (size * 4.0).round() as u32;
        for c in text.chars() {
            let (gf, id) = self.resolve_glyph(face, c);
            let font = self.font_for(gf).clone();
            let scaled = font.as_scaled(scale);
            let advance = scaled.h_advance(id);
            let kern =
                before.and_then(|(bf, b)| (bf == gf).then(|| scaled.kern(b, id))).unwrap_or(0.0);
            pen += kern;
            if self.glyphs.len() >= MAX_CPU_GLYPHS && !self.glyphs.contains_key(&(gf, id, key)) {
                self.glyphs.clear();
            }
            let glyph = self.glyphs.entry((gf, id, key)).or_insert_with(|| {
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
            if let Some(glyph) = glyph
                && glyph.width > 0
            {
                let (ox, oy) = (pen.round() as i32 + glyph.left, y.round() as i32 + glyph.top);
                let gw = glyph.width as i32;
                let gh = (glyph.cover.len() as u32 / glyph.width) as i32;
                if let Target::Gpu(frame) = &mut canvas.target {
                    if let Some(uv) = self.atlas.uv_for(
                        frame,
                        (gf, id, key),
                        glyph.width,
                        gh as u32,
                        &glyph.cover,
                    ) {
                        frame.commands.push(UiCmd::Image {
                            rect: [ox as f32, oy as f32, gw as f32, gh as f32],
                            uv,
                            radius: 0.0,
                            tint: rgba_arr(color),
                            tex_id: self.atlas.tex_id,
                            mask: true,
                            fade: [0.0; 4],
                        });
                    }
                    pen += advance;
                    before = Some((gf, id));
                    continue;
                }
                let (cx0, cy0, cx1, cy1) = canvas.clip;
                let gx0 = (cx0 - ox).max(0);
                let gy0 = (cy0 - oy).max(0);
                let gx1 = (cx1 - ox).min(gw);
                let gy1 = (cy1 - oy).min(gh);
                let color_a = u32::from(color.3);
                for gy in gy0..gy1 {
                    let row = gy as usize * glyph.width as usize;
                    let dy = oy + gy;
                    for gx in gx0..gx1 {
                        let c = glyph.cover[row + gx as usize];
                        if c > 0 {
                            let a = if color_a == 255 {
                                u32::from(c)
                            } else {
                                u32::from(div255(color_a * u32::from(c)))
                            };
                            canvas.blend_alpha_unchecked(ox + gx, dy, color, a);
                        }
                    }
                }
            }
            pen += advance;
            before = Some((gf, id));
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

impl Text {
    /// Draws one icon with the middle of its ink at a point, as a button's icon has to be.
    pub fn draw_icon(
        &mut self,
        canvas: &mut Canvas<'_>,
        (cx, cy): (f32, f32),
        icon: &str,
        size: f32,
        color: Rgba,
    ) {
        let ink = self.ink(icon, size, Face::Icons);
        // [`Text::draw`] sets icons lower, for the text beside them.
        let at = (cx - ink.x - ink.w / 2.0, cy - ink.y - ink.h / 2.0 - size * 0.175);
        self.draw(canvas, at, icon, size, Face::Icons, color);
    }
}

/// Draws a browser-style text input field with clear focus ring, placeholder text, tail-scrolling
/// for long values, and a blinking I-beam caret (visible even when empty).
#[allow(clippy::too_many_arguments)]
pub fn draw_text_input(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    rect: Rect,
    u: f32,
    value: &str,
    placeholder: &str,
    focused: bool,
    font_size: f32,
    colours: &crate::theme::Colours,
) {
    let radius = 8.0 * u;
    let fill = if focused { colours.background } else { colours.raised };
    canvas.rounded(rect, radius, fill);
    if focused {
        canvas.rounded(rect, radius, colours.accent.alpha(16));
    }
    canvas.outline(
        rect,
        radius,
        if focused { 2.0 * u } else { 1.0 * u },
        if focused { colours.accent } else { colours.high },
    );

    let pad_x = 12.0 * u;
    let max_w = (rect.w - pad_x * 2.0 - 4.0 * u).max(16.0 * u);
    let (ascent, descent) = text.metrics(font_size, Face::Regular);
    let baseline = rect.y + (rect.h + ascent - descent) * 0.5;
    let text_x = rect.x + pad_x;

    let caret_x = if value.is_empty() {
        if !placeholder.is_empty() {
            let ph = text.fit(placeholder, font_size, Face::Regular, max_w);
            text.draw(
                canvas,
                (text_x + 3.0 * u, baseline),
                &ph,
                font_size,
                Face::Regular,
                colours.dim,
            );
        }
        text_x
    } else {
        let visible = text.fit_tail(value, font_size, Face::Regular, max_w);
        let tw =
            text.draw(canvas, (text_x, baseline), visible, font_size, Face::Regular, colours.text);
        (text_x + tw + 1.5 * u).min(rect.x + rect.w - pad_x)
    };

    if focused && caret_visible(Instant::now()) {
        let caret_h = (font_size * 1.25).min(rect.h - 10.0 * u).max(12.0 * u);
        let caret_y = rect.y + (rect.h - caret_h) * 0.5;
        canvas.fill(Rect::new(caret_x, caret_y, (2.0 * u).max(1.5), caret_h), colours.accent);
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
    fn words_are_never_smaller_than_the_least_and_icons_are_as_asked_for() {
        let mut text = Text::new();
        let small = text.width("Library", 9.0, Face::Regular);
        let icon = text.width("\u{e001}", 9.0, Face::Icons);
        text.set_least(33.0);
        assert_eq!(
            text.width("Library", 9.0, Face::Regular),
            text.width("Library", 33.0, Face::Regular)
        );
        assert!(text.width("Library", 9.0, Face::Regular) > small);
        assert_eq!(text.width("\u{e001}", 9.0, Face::Icons), icon);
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
    fn fit_tail_keeps_end_of_long_text_visible() {
        let text = Text::new();
        let long = "VeryLongProfileNameForNintendo64GoldenEye60FPS";
        let tail = text.fit_tail(long, 16.0, Face::Regular, 100.0);
        assert!(tail.ends_with("60FPS"));
        assert!(text.width(tail, 16.0, Face::Regular) <= 100.0);
        assert_eq!(text.fit_tail("Short", 16.0, Face::Regular, 200.0), "Short");
    }

    #[test]
    fn caret_is_visible_immediately_after_reset() {
        caret_reset();
        let now = Instant::now();
        assert!(caret_visible(now));
        assert!(next_caret_blink(now) > now);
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

    #[test]
    fn mono_and_serif_faces_render_and_canvas_primitives_draw() {
        let mut pixels = vec![0u8; 64 * 64 * 4];
        let mut canvas = Canvas::new(&mut pixels, (64, 64));
        canvas.clear(Rgba::hex(0x101218));
        canvas.fill_grad_v(
            Rect::new(0.0, 0.0, 64.0, 32.0),
            Rgba::hex(0xff0000),
            Rgba::hex(0x0000ff),
        );
        canvas.chamfered(Rect::new(8.0, 36.0, 24.0, 20.0), 4.0, Rgba::hex(0xff9f1c));
        canvas.dot_grid(Rect::new(0.0, 0.0, 64.0, 64.0), 8.0, Rgba(255, 255, 255, 40));
        canvas.led_bar(
            Rect::new(36.0, 40.0, 24.0, 6.0),
            3,
            5,
            Rgba::hex(0x34c759),
            Rgba::hex(0x2a2d36),
            2.0,
        );
        let mut text = Text::new();
        assert!(
            text.draw(&mut canvas, (4.0, 20.0), "SNES", 14.0, Face::MonoBold, Rgba::hex(0xffffff))
                > 10.0
        );
        assert!(
            text.draw(
                &mut canvas,
                (4.0, 56.0),
                "Folio",
                16.0,
                Face::SerifBold,
                Rgba::hex(0xffffff)
            ) > 10.0
        );
        let img = Image::new(pixels.clone(), (64, 64));
        let blurred = img.blur_small(16, 16);
        assert_eq!(blurred.dimensions(), (16, 16));
    }

    #[test]
    fn lazy_mips_and_rounded_gradients_work() {
        let rgba = vec![200u8; 64 * 64 * 4];
        let img = Image::new(rgba, (64, 64));
        assert!(img.mips.get().is_none(), "GPU-only Image::new must not eagerly build CPU mips");
        // Uploading to GPU must also leave CPU mips unbuilt.
        let mut frame = UiFrame { size: (64, 64), epoch: 1, ..UiFrame::default() };
        let mut gpu = Canvas::recording(&mut frame);
        gpu.image_rounded(Rect::new(0.0, 0.0, 32.0, 32.0), 4.0, &img, 1.0, false);
        assert!(img.mips.get().is_none(), "GPU draw must not trigger CPU mipmap generation");
        // CPU downscale lazily populates mips and 2-slot scaled cache.
        let mut pixels = vec![0u8; 64 * 64 * 4];
        {
            let mut cpu = Canvas::new(&mut pixels, (64, 64));
            cpu.clear(Rgba::hex(0x000000));
            cpu.rounded_grad_v(
                Rect::new(4.0, 4.0, 56.0, 24.0),
                6.0,
                Rgba::hex(0xff0000),
                Rgba::hex(0x00ff00),
            );
            cpu.rounded_grad_h(
                Rect::new(4.0, 34.0, 56.0, 24.0),
                6.0,
                Rgba::hex(0x0000ff),
                Rgba::hex(0xffff00),
            );
        }
        // Corner pixel outside radius should stay black; interior pixel should be filled.
        assert_eq!(&pixels[(4 * 64 + 4) * 4..(4 * 64 + 4) * 4 + 3], &[0, 0, 0]);
        assert!(pixels[(10 * 64 + 32) * 4] > 100);
        let mut cpu = Canvas::new(&mut pixels, (64, 64));
        cpu.image_rounded(Rect::new(0.0, 0.0, 20.0, 20.0), 4.0, &img, 1.0, false);
        assert!(img.mips.get().is_some(), "CPU downscale should lazily build mips");
    }

    #[test]
    fn image_feathered_melts_edges_to_zero_on_cpu_and_records_fade_on_gpu() {
        let solid = Image::new(vec![255u8; 32 * 32 * 4], (32, 32));
        // GPU path records fade directly in UiCmd::Image without extra scrim quads.
        let mut frame = UiFrame { size: (64, 64), epoch: 1, ..UiFrame::default() };
        {
            let mut gpu = Canvas::recording(&mut frame);
            gpu.image_feathered(
                Rect::new(0.0, 0.0, 64.0, 64.0),
                0.0,
                &solid,
                1.0,
                true,
                [0.7, 0.0, 0.0, 0.75],
            );
        }
        assert_eq!(frame.commands.len(), 1);
        match frame.commands[0] {
            UiCmd::Image { fade, .. } => assert_eq!(fade, [0.7, 0.0, 0.0, 0.75]),
            ref other => panic!("expected UiCmd::Image, got {other:?}"),
        }

        // CPU path melts left and bottom edges smoothly to background while keeping top-right bright.
        let mut pixels = vec![0u8; 64 * 64 * 4];
        {
            let mut cpu = Canvas::new(&mut pixels, (64, 64));
            cpu.clear(Rgba::hex(0x102030));
            cpu.image_feathered(
                Rect::new(0.0, 0.0, 64.0, 64.0),
                0.0,
                &solid,
                1.0,
                true,
                [0.7, 0.0, 0.0, 0.75],
            );
        }
        let px = |x: usize, y: usize| pixels[(y * 64 + x) * 4];
        // Left edge & bottom edge should be untouched background (0x10 = 16).
        assert!(px(0, 10) <= 20, "left edge must melt to background (got {})", px(0, 10));
        assert!(px(50, 63) <= 20, "bottom edge must melt to background (got {})", px(50, 63));
        // Bottom-left corner must be completely melted to background.
        assert_eq!(px(0, 63), 0x10);
        // Top-right interior should be bright white (~255).
        assert!(px(60, 4) >= 245, "top-right should remain vivid (got {})", px(60, 4));
        // Midpoint along horizontal fade should be strictly between edge and interior.
        assert!(px(24, 4) > 40 && px(24, 4) < 220);
    }

    #[test]
    fn scroll_clip_allows_edge_slicing_while_static_clip_flags_overflow() {
        let mut text = Text::new();
        let viewport = Rect::new(20.0, 20.0, 120.0, 40.0);
        let dm = forge_app::shell::DisplayMetrics::default();

        // Inside a scroll viewport, text sliding across the clip edge is clipped cleanly without
        // emitting a `text_clipped` layout warning.
        let mut scroll_rec = forge_app::ui_inspect::UiRecorder::new();
        {
            let mut canvas = Canvas::inspecting(&mut scroll_rec, (200, 100));
            canvas.clear(Rgba::hex(0x10141c));
            canvas.push_scroll_clip(viewport);
            text.draw(
                &mut canvas,
                (100.0, 44.0),
                "Scrolling Label",
                16.0,
                Face::Bold,
                Rgba::hex(0xffffff),
            );
            canvas.pop_clip();
        }
        let scroll_lints = scroll_rec.finish((200, 100), dm).lints;
        assert!(
            !scroll_lints.iter().any(|w| w.code == "text_clipped"),
            "scroll clip must not flag edge-sliced text: {scroll_lints:?}"
        );

        // Inside a static non-scroll clip, overflowing text still flags `text_clipped`.
        let mut static_rec = forge_app::ui_inspect::UiRecorder::new();
        {
            let mut canvas = Canvas::inspecting(&mut static_rec, (200, 100));
            canvas.clear(Rgba::hex(0x10141c));
            canvas.push_clip(viewport);
            text.draw(
                &mut canvas,
                (100.0, 44.0),
                "Overflowing Label",
                16.0,
                Face::Bold,
                Rgba::hex(0xffffff),
            );
            canvas.pop_clip();
        }
        let static_lints = static_rec.finish((200, 100), dm).lints;
        assert!(
            static_lints.iter().any(|w| w.code == "text_clipped"),
            "static clip must still flag overflowing text: {static_lints:?}"
        );
    }

    #[test]
    fn wrap_breaks_cjk_without_inserting_spaces() {
        let text = Text::new();
        let sample = "日本語のゲームライブラリ設定画面です。";
        let lines = text.wrap(sample, 16.0, Face::Regular, 90.0, 4);
        assert!(lines.len() >= 2, "expected CJK text to wrap across multiple lines: {lines:?}");
        for line in &lines {
            assert!(!line.contains(' '), "CJK wrap must not insert spaces: {lines:?}");
            assert!(
                !line.starts_with('。'),
                "closing punctuation must not start a line: {lines:?}"
            );
        }
    }
}
