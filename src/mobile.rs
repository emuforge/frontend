//! Companion mobile & touch layout metrics shared across the frontend's screens.
//!
//! Computes DPI-aware UI units (targeting >= 44-48 dp touch controls), safe-area rectangles that
//! avoid notches, camera punch-holes, status bars, and bottom gesture pills, and responsive
//! portrait/landscape form-factor decisions while keeping desktop layouts untouched.

use std::time::{Duration, Instant};

use forge_app::shell::DisplayMetrics;

use crate::draw::Rect;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_6_portrait_and_landscape_compute_safe_areas_and_touch_units() {
        let portrait_host =
            DisplayMetrics { scale: 2.625, insets: [0.0, 118.0, 0.0, 63.0], touch: true };
        let fm = FrameMetrics::compute((1080.0, 2400.0), portrait_host, true);
        assert!(fm.mobile);
        assert!(fm.portrait);
        assert!(fm.u >= 2.5, "touch unit should track Android density, got {}", fm.u);
        assert_eq!(fm.safe.y, 118.0);
        assert!(fm.safe.y + fm.safe.h <= 2400.0 - 63.0 + 0.5);
        assert_eq!(fm.grid_columns(), 2);

        let land_host =
            DisplayMetrics { scale: 2.625, insets: [118.0, 0.0, 0.0, 63.0], touch: true };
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
}
