//! **GPU-only UI animations** with strict zero-CPU-when-idle guarantees.
//!
//! Every animation runs exclusively on the hardware GPU 2D fast path (`gpu_accelerated == true`).
//! When running on the CPU software fallback (`gpu_accelerated == false`), every trigger snaps
//! instantaneously to its resting state (`1.0` / target) and schedules zero animation wakeups.
//!
//! While active on the GPU path, animations request frames at display cadence (~60 fps, 16 ms)
//! and immediately drop their wakeup timer the moment all targets settle within epsilon.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::draw::{Image, Rect};

/// Target frame interval (~60 fps) while a GPU UI transition is in flight.
pub const FRAME: Duration = Duration::from_millis(16);

/// Ease-out cubic curve (`0.0..=1.0 -> 0.0..=1.0`) for snappy, tactile 10-foot pop-in.
#[inline]
#[must_use]
pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

/// Ease-out quintic curve for silky glide & blade slides.
#[inline]
#[must_use]
pub fn ease_out_quint(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv * inv * inv
}

/// Scales `rect` around its center by `scale` (`1.0` = unchanged, `1.09` = 9% mini-zoom).
#[inline]
#[must_use]
pub fn scale_rect(rect: Rect, scale: f32) -> Rect {
    if (scale - 1.0).abs() < 1e-4 {
        return rect;
    }
    let nw = rect.w * scale;
    let nh = rect.h * scale;
    Rect::new(rect.x - (nw - rect.w) * 0.5, rect.y - (nh - rect.h) * 0.5, nw, nh)
}

/// Linearly scales `alpha` (`0..=255`) by `factor` (`0.0..=1.0`).
#[inline]
#[must_use]
pub fn fade_alpha(alpha: u8, factor: f32) -> u8 {
    (f32::from(alpha) * factor.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8
}

/// One-shot `0.0 -> 1.0` progress timer used for mini-zooms, crossfades, and drawer/modal pop-ins.
#[derive(Clone, Debug)]
pub struct Fade {
    progress: f32,
    duration_secs: f32,
    active: bool,
    started: Option<Instant>,
    last: Option<Instant>,
}

impl Fade {
    /// Creates a settled (`1.0`, inactive) fade with the given duration in milliseconds.
    #[must_use]
    pub const fn settled(duration_ms: f32) -> Self {
        Self {
            progress: 1.0,
            duration_secs: duration_ms / 1000.0,
            active: false,
            started: None,
            last: None,
        }
    }

    /// Starts the fade from `0.0` on GPU (`enabled == true`), or snaps instantly to `1.0` on CPU.
    pub fn trigger(&mut self, enabled: bool) {
        if !enabled || self.duration_secs <= 0.0 {
            self.snap_done();
            return;
        }
        let now = Instant::now();
        self.progress = 0.0;
        self.active = true;
        self.started = Some(now);
        self.last = Some(now);
    }

    /// Immediately settles the fade at `1.0` and drops any pending wakeup.
    pub fn snap_done(&mut self) {
        self.progress = 1.0;
        self.active = false;
        self.started = None;
        self.last = None;
    }

    /// Linear progress `0.0..=1.0`.
    #[must_use]
    pub fn raw(&self) -> f32 {
        self.progress
    }

    /// Smooth ease-out cubic value `0.0..=1.0`.
    #[must_use]
    pub fn eased(&self) -> f32 {
        ease_out_cubic(self.progress)
    }

    /// Smooth ease-out quintic value `0.0..=1.0`.
    #[must_use]
    pub fn quint(&self) -> f32 {
        ease_out_quint(self.progress)
    }

    /// Whether the transition is currently running.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Next animation frame deadline, or `None` when settled or disabled on CPU.
    #[must_use]
    pub fn next_frame(&self, enabled: bool) -> Option<Instant> {
        if !enabled || !self.active {
            return None;
        }
        Some(self.last.map_or_else(Instant::now, |prev| prev + FRAME))
    }

    /// Advances the fade to `now`. Returns `true` if `progress` changed.
    pub fn tick(&mut self, now: Instant, enabled: bool) -> bool {
        if !self.active {
            return false;
        }
        if !enabled {
            self.snap_done();
            return true;
        }
        let elapsed = self
            .started
            .map_or(self.duration_secs, |s| now.saturating_duration_since(s).as_secs_f32());
        let next = (elapsed / self.duration_secs).clamp(0.0, 1.0);
        self.last = Some(now);
        if next >= 1.0 - 1e-3 {
            self.snap_done();
        } else {
            self.progress = next;
        }
        true
    }
}

/// Exponentially damped smooth float value (e.g. horizontal carousel glide or system rail pill).
#[derive(Clone, Debug)]
pub struct Smooth {
    value: f32,
    target: f32,
    speed: f32,
    eps: f32,
    active: bool,
    last: Option<Instant>,
}

impl Smooth {
    /// Creates a settled smoother at `initial` with decay rate `speed` and settle threshold `eps`.
    #[must_use]
    pub const fn new(initial: f32, speed: f32, eps: f32) -> Self {
        Self { value: initial, target: initial, speed, eps, active: false, last: None }
    }

    /// Updates the target; glides smoothly when `enabled` (GPU), snaps immediately on CPU.
    pub fn set_target(&mut self, target: f32, enabled: bool) {
        if !target.is_finite() {
            return;
        }
        if !enabled || (self.value - target).abs() <= self.eps {
            self.snap(target);
            return;
        }
        self.target = target;
        if !self.active {
            self.active = true;
            self.last = Some(Instant::now());
        }
    }

    /// Immediately jumps to `value` without animating.
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.active = false;
        self.last = None;
    }

    /// Current interpolated visual value.
    #[must_use]
    pub const fn value(&self) -> f32 {
        self.value
    }

    /// Whether the value is still gliding toward its target.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Next animation frame deadline, or `None` when settled or disabled on CPU.
    #[must_use]
    pub fn next_frame(&self, enabled: bool) -> Option<Instant> {
        if !enabled || !self.active {
            return None;
        }
        Some(self.last.map_or_else(Instant::now, |prev| prev + FRAME))
    }

    /// Advances the exponential glide to `now`. Returns `true` if `value` changed.
    pub fn tick(&mut self, now: Instant, enabled: bool) -> bool {
        if !self.active {
            return false;
        }
        if !enabled {
            self.snap(self.target);
            return true;
        }
        let dt = self
            .last
            .map_or(0.016, |prev| now.saturating_duration_since(prev).as_secs_f32())
            .clamp(0.001, 0.05);
        self.last = Some(now);
        let factor = (-self.speed * dt).exp();
        self.value = self.target + (self.value - self.target) * factor;
        if (self.value - self.target).abs() <= self.eps {
            self.snap(self.target);
        }
        true
    }
}

/// Complete GPU-only animation bundle for the Home screen.
#[derive(Clone)]
pub struct HomeAnim {
    /// Focused card mini-zoom & lift pop (`0.0 -> 1.0`, 190 ms).
    pub focus_pop: Fade,
    /// Previously focused game index (settles smoothly back from zoomed to resting scale).
    pub prev_chosen: Option<usize>,
    /// Hero stage & ambient backdrop crossfade (`0.0 -> 1.0`, 260 ms).
    pub hero_fade: Fade,
    /// Outgoing blurred backdrop during a Hero crossfade (freed once settled).
    pub prev_blur: Option<Arc<Image>>,
    /// Outgoing widescreen Hero banner during a Hero crossfade (freed once settled).
    pub prev_hero: Option<Arc<Image>>,
    /// Smoothly gliding carousel / list scroll offset tracking `Home::top`.
    pub scroll: Smooth,
    /// View switch fade-in (`0.0 -> 1.0`, 180 ms).
    pub view_fade: Fade,
    /// Overlay / modal / drawer pop-in (`0.0 -> 1.0`, 190 ms).
    pub overlay_fade: Fade,
}

impl Default for HomeAnim {
    fn default() -> Self {
        Self {
            focus_pop: Fade::settled(190.0),
            prev_chosen: None,
            hero_fade: Fade::settled(260.0),
            prev_blur: None,
            prev_hero: None,
            scroll: Smooth::new(0.0, 15.0, 0.004),
            view_fade: Fade::settled(180.0),
            overlay_fade: Fade::settled(190.0),
        }
    }
}

impl HomeAnim {
    /// Triggers focused-card mini-zoom + Hero crossfade when selection changes on GPU.
    pub fn on_focus_change(
        &mut self,
        old_chosen: Option<usize>,
        prev_blur: Option<Arc<Image>>,
        prev_hero: Option<Arc<Image>>,
        gpu: bool,
    ) {
        if !gpu {
            self.snap_all();
            return;
        }
        self.prev_chosen = old_chosen;
        self.prev_blur = prev_blur;
        self.prev_hero = prev_hero;
        self.focus_pop.trigger(true);
        self.hero_fade.trigger(true);
    }

    /// Triggers view-mode transition fade on GPU.
    pub fn on_view_change(&mut self, top: f32, gpu: bool) {
        self.scroll.snap(top);
        self.prev_chosen = None;
        self.view_fade.trigger(gpu);
        self.focus_pop.trigger(gpu);
    }

    /// Triggers modal / drawer / sheet entrance pop-in on GPU.
    pub fn on_overlay_open(&mut self, gpu: bool) {
        self.overlay_fade.trigger(gpu);
    }

    /// Snaps every animation immediately (used when switching to CPU software fallback).
    pub fn snap_all(&mut self) {
        self.focus_pop.snap_done();
        self.prev_chosen = None;
        self.hero_fade.snap_done();
        self.prev_blur = None;
        self.prev_hero = None;
        self.scroll.snap(self.scroll.target);
        self.view_fade.snap_done();
        self.overlay_fade.snap_done();
    }

    /// Returns the focused card zoom/lift factor (`0.0..=1.0`) for item `at` vs `chosen`.
    #[must_use]
    pub fn card_focus_t(&self, at: usize, chosen: usize, gpu: bool) -> f32 {
        if !gpu {
            return if at == chosen { 1.0 } else { 0.0 };
        }
        if at == chosen {
            self.focus_pop.eased()
        } else if self.prev_chosen == Some(at) && self.focus_pop.is_active() {
            1.0 - self.focus_pop.eased()
        } else {
            0.0
        }
    }

    /// Advances all Home animations to `now`; returns `true` when a repaint is needed.
    pub fn tick(&mut self, now: Instant, gpu: bool) -> bool {
        let mut dirty = false;
        dirty |= self.focus_pop.tick(now, gpu);
        if !self.focus_pop.is_active() {
            self.prev_chosen = None;
        }
        dirty |= self.hero_fade.tick(now, gpu);
        if !self.hero_fade.is_active() {
            self.prev_blur = None;
            self.prev_hero = None;
        }
        dirty |= self.scroll.tick(now, gpu);
        dirty |= self.view_fade.tick(now, gpu);
        dirty |= self.overlay_fade.tick(now, gpu);
        dirty
    }

    /// Earliest next wakeup deadline across all active Home animations, or `None` when idle/CPU.
    #[must_use]
    pub fn next_frame(&self, gpu: bool) -> Option<Instant> {
        if !gpu {
            return None;
        }
        [
            self.focus_pop.next_frame(true),
            self.hero_fade.next_frame(true),
            self.scroll.next_frame(true),
            self.view_fade.next_frame(true),
            self.overlay_fade.next_frame(true),
        ]
        .into_iter()
        .flatten()
        .min()
    }
}

/// GPU-only transition state for the Settings screen.
#[derive(Clone, Debug)]
pub struct SetupAnim {
    /// Content panel entrance fade/rise when opening Settings or switching categories (160 ms).
    pub panel_fade: Fade,
}

impl Default for SetupAnim {
    fn default() -> Self {
        Self { panel_fade: Fade::settled(160.0) }
    }
}

impl SetupAnim {
    /// Triggers the category/panel fade-in on GPU; snaps instantly on CPU.
    pub fn trigger(&mut self, gpu: bool) {
        self.panel_fade.trigger(gpu);
    }

    /// Advances active Settings animations.
    pub fn tick(&mut self, now: Instant, gpu: bool) -> bool {
        self.panel_fade.tick(now, gpu)
    }

    /// Earliest wakeup deadline, or `None` when idle or on CPU.
    #[must_use]
    pub fn next_frame(&self, gpu: bool) -> Option<Instant> {
        self.panel_fade.next_frame(gpu)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_mode_snaps_immediately_and_schedules_no_wakeups() {
        let mut anim = HomeAnim::default();
        anim.on_focus_change(Some(0), None, None, false);
        anim.scroll.set_target(4.0, false);
        anim.on_view_change(4.0, false);
        anim.on_overlay_open(false);

        assert!(!anim.focus_pop.is_active());
        assert!(!anim.hero_fade.is_active());
        assert!(!anim.scroll.is_active());
        assert_eq!(anim.focus_pop.eased(), 1.0);
        assert_eq!(anim.scroll.value(), 4.0);
        assert_eq!(anim.next_frame(false), None);
        assert!(!anim.tick(Instant::now(), false));
    }

    #[test]
    fn gpu_animations_advance_smoothly_and_settle_to_zero_wakeups() {
        let mut anim = HomeAnim::default();
        anim.on_focus_change(Some(0), None, None, true);
        anim.scroll.set_target(3.0, true);
        assert!(anim.next_frame(true).is_some());
        assert!(anim.card_focus_t(1, 1, true) < 0.5);
        assert!(anim.card_focus_t(0, 1, true) > 0.5);

        let start = Instant::now();
        for step in 1..=60 {
            anim.tick(start + Duration::from_millis(step * 16), true);
        }
        assert_eq!(anim.next_frame(true), None, "must stop waking once settled");
        assert_eq!(anim.focus_pop.eased(), 1.0);
        assert_eq!(anim.hero_fade.eased(), 1.0);
        assert!((anim.scroll.value() - 3.0).abs() < 1e-3);
        assert_eq!(anim.prev_chosen, None);
    }

    #[test]
    fn scale_rect_expands_symmetrically_around_center() {
        let r = Rect::new(100.0, 200.0, 100.0, 140.0);
        let z = scale_rect(r, 1.1);
        assert!((z.w - 110.0).abs() < 1e-3);
        assert!((z.h - 154.0).abs() < 1e-3);
        assert!((z.x + z.w * 0.5 - (r.x + r.w * 0.5)).abs() < 1e-3);
        assert!((z.y + z.h * 0.5 - (r.y + r.h * 0.5)).abs() < 1e-3);
    }
}
