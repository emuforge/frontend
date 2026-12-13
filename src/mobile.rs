//! Companion mobile & touch layout metrics shared across the frontend's screens.
//!
//! Computes DPI-aware UI units (targeting >= 44-48 dp touch controls), safe-area rectangles that
//! avoid notches, camera punch-holes, status bars, and bottom gesture pills, and responsive
//! portrait/landscape form-factor decisions while keeping desktop layouts untouched.

use std::time::{Duration, Instant};

use forge_app::shell::DisplayMetrics;
use forge_app::touch_controls::{ScreenPlacement, ViewportLayout};

use crate::draw::{Canvas, Rect, Rgba};

/// Frame interval for smooth ~60 fps rubber-band spring-back animations.
pub const ANIM_FRAME: Duration = Duration::from_millis(16);

/// Mobile-style rubber-band overscroll state for any 1D scrollable axis.
///
/// Sign convention matches scroll offset:
/// - Negative `offset`: pulled past the start (`0.0`) edge (content shifts down/right).
/// - Positive `offset`: pulled past the end (`max`) edge (content shifts up/left).
///
/// Renderers simply use `scroll_pos + overscroll.offset` as the visual scroll coordinate.
#[derive(Clone, Debug, Default)]
pub struct Overscroll {
    /// Current elastic displacement in pixels.
    pub offset: f32,
    /// True while the user's finger is actively dragging.
    pulling: bool,
    /// Last spring tick timestamp.
    last: Option<Instant>,
}

impl Overscroll {
    /// Applies a raw scroll delta `by` (in pixels) to `pos` bounded by `0.0..=max`.
    /// Any overflow beyond the edge stretches `self.offset` with progressive rubber-band
    /// resistance up to `max_pull` pixels.
    pub fn apply(&mut self, pos: &mut f32, max: f32, by: f32, max_pull: f32) {
        if !by.is_finite() || by == 0.0 {
            return;
        }
        let max = max.max(0.0);
        let max_pull = max_pull.max(12.0);
        self.pulling = true;
        self.last = None;

        let mut rem = by;
        // Pulling back toward the valid range unwinds active overscroll 1:1 first so reversing
        // direction feels immediate and responsive.
        if self.offset != 0.0 && self.offset.signum() != rem.signum() {
            let next = self.offset + rem;
            if next.signum() == self.offset.signum() {
                self.offset = next;
                return;
            }
            rem = next;
            self.offset = 0.0;
        }

        let target = *pos + rem;
        if target < 0.0 {
            let over = target; // negative
            *pos = 0.0;
            let resist = 1.0 / (1.0 + (self.offset.abs() / max_pull) * 2.4);
            self.offset = (self.offset + over * resist * 0.55).clamp(-max_pull, max_pull);
        } else if target > max {
            let over = target - max; // positive
            *pos = max;
            let resist = 1.0 / (1.0 + (self.offset.abs() / max_pull) * 2.4);
            self.offset = (self.offset + over * resist * 0.55).clamp(-max_pull, max_pull);
        } else {
            *pos = target;
        }
    }

    /// Releases the active pull so the offset begins springing back toward `0.0`.
    pub fn release(&mut self) {
        self.pulling = false;
        if self.offset != 0.0 {
            self.last = Some(Instant::now());
        }
    }

    /// Immediately cancels any elastic displacement (e.g. on tab/page switch).
    pub fn reset(&mut self) {
        self.offset = 0.0;
        self.pulling = false;
        self.last = None;
    }

    /// Whether the spring-back animation is currently running.
    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.pulling && self.offset != 0.0
    }

    /// Monotonic deadline for the next animation frame (never drifts forward on repeated calls).
    #[must_use]
    pub fn next_frame(&self) -> Option<Instant> {
        if !self.is_animating() {
            return None;
        }
        Some(self.last.map_or_else(Instant::now, |prev| prev + ANIM_FRAME))
    }

    /// Advances the spring-back animation to `now`. Returns `true` if `offset` changed.
    pub fn tick(&mut self, now: Instant) -> bool {
        if self.pulling || self.offset == 0.0 {
            return false;
        }
        let dt = self
            .last
            .map_or(0.016, |prev| now.saturating_duration_since(prev).as_secs_f32())
            .clamp(0.001, 0.05);
        self.last = Some(now);
        // Smooth exponential spring (~160 ms settle time).
        self.offset *= (-16.0 * dt).exp();
        if self.offset.abs() < 0.45 {
            self.offset = 0.0;
            self.last = None;
        }
        true
    }
}

/// Computed layout metrics for one frame of a screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameMetrics {
    /// Full window pixel size `(width, height)`.
    pub size: (f32, f32),
    /// Physical pixels per logical dp (Android density, or `1.0` on standard desktop).
    pub dp: f32,
    /// Whether this frame should render with the mobile/touch companion UI.
    pub mobile: bool,
    /// Whether the window is taller than wide.
    pub portrait: bool,
    /// Safe drawing rectangle inside system bars, camera cutouts, and gesture pill insets.
    pub safe: Rect,
    /// DPI-scaled design unit (`1.0` = 1 logical dp on mobile, scaled cleanly for narrow screens).
    pub u: f32,
}

impl FrameMetrics {
    /// Computes responsive metrics from the window size and host [`DisplayMetrics`].
    #[must_use]
    pub fn compute(size: (f32, f32), host: DisplayMetrics, force_touch: bool) -> Self {
        let dp = host.scale.clamp(1.0, 4.5);
        let logical_w = size.0 / dp;
        let portrait = size.1 > size.0;
        let mobile = force_touch || host.touch || logical_w < 700.0;

        // Apply host safe-area insets with minimum comfortable breathing room on touch devices so
        // system gesture bars and rounded phone corners never clip interactive controls.
        let [mut l, mut t, mut r, mut b] = host.insets;
        if mobile {
            let min_edge = 6.0 * dp;
            l = l.max(min_edge);
            r = r.max(min_edge);
            if t < 1.0 {
                t = if portrait { 24.0 * dp } else { 8.0 * dp };
            }
            if b < 1.0 {
                b = 18.0 * dp;
            }
        }
        let safe_w = (size.0 - l - r).max(160.0);
        let safe_h = (size.1 - t - b).max(160.0);
        let safe = Rect::new(l, t, safe_w, safe_h);

        // On mobile, 1 unit = 1 logical dp (clamped slightly on very narrow <360 dp phones so
        // text and headers never overflow).
        let u = if mobile {
            let narrow_fit = (safe_w / 360.0).min(dp);
            narrow_fit.max(1.0)
        } else {
            (size.1 / 720.0).min(size.0 / 960.0).max(0.75)
        };

        Self { size, dp, mobile, portrait, safe, u }
    }

    /// Number of cover-art grid columns suited to this mobile viewport.
    #[must_use]
    pub fn grid_columns(&self) -> usize {
        let safe_dp_w = self.safe.w / self.u;
        if self.portrait {
            if safe_dp_w >= 560.0 { 3 } else { 2 }
        } else if safe_dp_w >= 820.0 {
            5
        } else if safe_dp_w >= 620.0 {
            4
        } else {
            3
        }
    }
}

/// Which corner of the game screen rectangle is being dragged to resize it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenCorner {
    /// Top-left corner (anchors bottom-right).
    TopLeft,
    /// Top-right corner (anchors bottom-left).
    TopRight,
    /// Bottom-left corner (anchors top-right).
    BottomLeft,
    /// Bottom-right corner (anchors top-left).
    BottomRight,
}

/// Hit-tests the four corner resize handles of `game_rect` (`[x, y, w, h]`), returning the
/// closest grabbed corner and its opposite anchor point in preview-local coordinates.
#[must_use]
pub fn hit_screen_corner(
    local: (f32, f32),
    game_rect: [f32; 4],
    radius: f32,
) -> Option<(ScreenCorner, (f32, f32))> {
    let [gx, gy, gw, gh] = game_rect;
    let corners = [
        (ScreenCorner::TopLeft, (gx, gy), (gx + gw, gy + gh)),
        (ScreenCorner::TopRight, (gx + gw, gy), (gx, gy + gh)),
        (ScreenCorner::BottomLeft, (gx, gy + gh), (gx + gw, gy)),
        (ScreenCorner::BottomRight, (gx + gw, gy + gh), (gx, gy)),
    ];
    let r2 = radius * radius;
    let mut best: Option<(f32, ScreenCorner, (f32, f32))> = None;
    for (corner, pt, anchor) in corners {
        let dx = local.0 - pt.0;
        let dy = local.1 - pt.1;
        let d2 = dx * dx + dy * dy;
        if d2 <= r2 && best.is_none_or(|(bd, _, _)| d2 < bd) {
            best = Some((d2, corner, anchor));
        }
    }
    best.map(|(_, c, a)| (c, a))
}

/// Computes an aspect-locked [`ScreenPlacement`] while dragging `corner` with opposite `anchor`.
#[must_use]
pub fn resize_screen_from_corner(
    vp: &ViewportLayout,
    corner: ScreenCorner,
    anchor: (f32, f32),
    local: (f32, f32),
) -> ScreenPlacement {
    let (dir_x, dir_y) = match corner {
        ScreenCorner::TopLeft => (-1.0_f32, -1.0_f32),
        ScreenCorner::TopRight => (1.0, -1.0),
        ScreenCorner::BottomLeft => (-1.0, 1.0),
        ScreenCorner::BottomRight => (1.0, 1.0),
    };
    let dx = ((local.0 - anchor.0) * dir_x).max(0.0);
    let dy = ((local.1 - anchor.1) * dir_y).max(0.0);
    let base_w = vp.screen_base[2].max(32.0);
    let base_h = vp.screen_base[3].max(32.0);
    let denom = (base_w * base_w + base_h * base_h).max(1.0);
    let scale = ((dx * base_w + dy * base_h) / denom).clamp(0.25, 1.0);
    let new_w = base_w * scale;
    let new_h = base_h * scale;
    let cx = anchor.0 + dir_x * new_w * 0.5;
    let cy = anchor.1 + dir_y * new_h * 0.5;
    let nx = ((cx - vp.safe[0]) / vp.safe[2].max(1.0)).clamp(0.0, 1.0);
    let ny = ((cy - vp.safe[1]) / vp.safe[3].max(1.0)).clamp(0.0, 1.0);
    ScreenPlacement { x: nx, y: ny, scale }
}

/// Draws four crisp corner L-bracket resize handles on the game screen box inside touch editors.
pub fn draw_screen_handles(canvas: &mut Canvas<'_>, rect: Rect, u: f32, selected: bool) {
    let arm = (14.0 * u).min(rect.w * 0.24).min(rect.h * 0.24).max(5.0);
    let thick = (if selected { 3.5 } else { 2.5 } * u).max(2.0);
    let col = if selected { Rgba::hex(0xffffff) } else { Rgba(92, 178, 255, 220) };
    let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.w, rect.y + rect.h);
    // Top-left
    canvas.fill(Rect::new(x0, y0, arm, thick), col);
    canvas.fill(Rect::new(x0, y0, thick, arm), col);
    // Top-right
    canvas.fill(Rect::new(x1 - arm, y0, arm, thick), col);
    canvas.fill(Rect::new(x1 - thick, y0, thick, arm), col);
    // Bottom-left
    canvas.fill(Rect::new(x0, y1 - thick, arm, thick), col);
    canvas.fill(Rect::new(x0, y1 - arm, thick, arm), col);
    // Bottom-right
    canvas.fill(Rect::new(x1 - arm, y1 - thick, arm, thick), col);
    canvas.fill(Rect::new(x1 - thick, y1 - arm, thick, arm), col);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_6_portrait_and_landscape_compute_safe_areas_and_touch_units() {
        let portrait_host = DisplayMetrics {
            scale: 2.625,
            insets: [0.0, 118.0, 0.0, 63.0],
            touch: true,
            dark_mode: Some(true),
        };
        let fm = FrameMetrics::compute((1080.0, 2400.0), portrait_host, true);
        assert!(fm.mobile);
        assert!(fm.portrait);
        assert!(fm.u >= 2.5, "touch unit should track Android density, got {}", fm.u);
        assert_eq!(fm.safe.y, 118.0);
        assert!(fm.safe.y + fm.safe.h <= 2400.0 - 63.0 + 0.5);
        assert_eq!(fm.grid_columns(), 2);

        let land_host = DisplayMetrics {
            scale: 2.625,
            insets: [118.0, 0.0, 0.0, 63.0],
            touch: true,
            dark_mode: Some(true),
        };
        let lm = FrameMetrics::compute((2400.0, 1080.0), land_host, true);
        assert!(lm.mobile);
        assert!(!lm.portrait);
        assert_eq!(lm.safe.x, 118.0);
        assert!(lm.grid_columns() >= 4);
    }

    #[test]
    fn desktop_window_stays_non_mobile() {
        let fm = FrameMetrics::compute((1280.0, 800.0), DisplayMetrics::default(), false);
        assert!(!fm.mobile);
        assert!(!fm.portrait);
    }

    #[test]
    fn overscroll_resists_past_edges_and_springs_back_on_release() {
        let mut over = Overscroll::default();
        let mut pos = 0.0_f32;
        // Pull past top edge (negative delta)
        over.apply(&mut pos, 200.0, -80.0, 64.0);
        assert_eq!(pos, 0.0);
        assert!(over.offset < 0.0 && over.offset > -64.0);
        let first_pull = over.offset;
        // Pulling further encounters stronger resistance and stays bounded by max_pull
        over.apply(&mut pos, 200.0, -400.0, 64.0);
        assert!(over.offset < first_pull && over.offset >= -64.0);
        assert!(!over.is_animating(), "stays stretched while finger is still pulling");

        // Releasing starts smooth spring-back to zero
        over.release();
        assert!(over.is_animating());
        let start = Instant::now();
        for step in 1..=40 {
            over.tick(start + Duration::from_millis(step * 16));
        }
        assert_eq!(over.offset, 0.0);
        assert!(!over.is_animating());

        // Bottom edge overscroll works symmetrically even when content doesn't overflow (max = 0)
        over.apply(&mut pos, 0.0, 120.0, 64.0);
        assert_eq!(pos, 0.0);
        assert!(over.offset > 0.0 && over.offset <= 64.0);
    }

    #[test]
    fn screen_corner_handles_hit_and_resize_preserving_aspect_and_anchor() {
        let layout = forge_app::touch_controls::TouchLayout::default_for("nes");
        let vp = forge_app::touch_controls::compute_viewport_for(
            (1080, 2400),
            [0.0, 100.0, 0.0, 60.0],
            4.0 / 3.0,
            &layout,
        );
        let [gx, gy, gw, gh] = vp.game_rect;
        // Grabbing near bottom-right corner anchors top-left.
        let (corner, anchor) =
            hit_screen_corner((gx + gw - 3.0, gy + gh - 3.0), vp.game_rect, 24.0)
                .expect("bottom-right corner hit");
        assert_eq!(corner, ScreenCorner::BottomRight);
        assert!((anchor.0 - gx).abs() < 0.5 && (anchor.1 - gy).abs() < 0.5);

        // Drag halfway toward top-left -> scale ~ 0.50, opposite corner anchored near (gx, gy).
        let placed = resize_screen_from_corner(&vp, corner, anchor, (gx + gw * 0.5, gy + gh * 0.5));
        assert!((placed.scale - 0.5).abs() < 0.02, "expected ~0.5 scale, got {}", placed.scale);
        let mut custom = layout.clone();
        custom.set_screen(forge_app::touch_controls::TouchOrientation::Portrait, Some(placed));
        let vp2 = forge_app::touch_controls::compute_viewport_for(
            (1080, 2400),
            [0.0, 100.0, 0.0, 60.0],
            4.0 / 3.0,
            &custom,
        );
        assert!((vp2.game_rect[0] - gx).abs() < 2.0, "top-left x stays anchored");
        assert!((vp2.game_rect[1] - gy).abs() < 2.0, "top-left y stays anchored");
        assert!((vp2.game_rect[2] - gw * 0.5).abs() < 2.0, "width halved");
        assert!((vp2.game_rect[3] - gh * 0.5).abs() < 2.0, "height halved");
    }
}
