//! Companion mobile & touch layout metrics shared across the frontend's screens.
//!
//! Computes DPI-aware UI units (targeting >= 44-48 dp touch controls), safe-area rectangles that
//! avoid notches, camera punch-holes, status bars, and bottom gesture pills, and responsive
//! portrait/landscape form-factor decisions while keeping desktop layouts untouched.

use std::time::Duration;

use forge_app::clock::Instant;
use forge_app::shell::DisplayMetrics;
use forge_app::touch_controls::{ScreenPlacement, ViewportLayout};

use crate::draw::{Canvas, Rect, Rgba};

/// Frame interval for smooth ~60 fps rubber-band spring-back and inertial fling animations.
pub const ANIM_FRAME: Duration = Duration::from_millis(16);

/// Number of recent drag delta samples tracked for fling velocity estimation.
const VEL_HISTORY: usize = 6;
/// Sliding window of drag samples averaged on release to compute fling velocity.
const VEL_WINDOW: Duration = Duration::from_millis(95);
/// If the finger rests for longer than this before lifting, release cleanly with zero fling.
const PAUSE_CUTOFF: Duration = Duration::from_millis(85);
/// Window during which a quick follow-up flick in the same direction stacks onto the prior coast.
const CHAIN_WINDOW: Duration = Duration::from_millis(240);
/// Exponential deceleration rate (1/s) while coasting (~1.0-1.4 s natural mobile glide).
const FLING_FRICTION: f32 = 2.8;

/// Mobile-style rubber-band overscroll and inertial fling state for any 1D scrollable axis.
///
/// Sign convention matches scroll offset:
/// - Negative `offset`: pulled past the start (`0.0`) edge (content shifts down/right).
/// - Positive `offset`: pulled past the end (`max`) edge (content shifts up/left).
///
/// Renderers simply use `scroll_pos + overscroll.offset` as the visual scroll coordinate.
#[derive(Clone, Debug)]
pub struct Overscroll {
    /// Current elastic displacement in pixels.
    pub offset: f32,
    /// Active inertial coasting velocity in pixels per second.
    pub velocity: f32,
    /// Velocity caught when a finger touches down mid-coast, used to boost chained flings.
    carried_velocity: f32,
    /// Timestamp when `carried_velocity` was captured.
    carried_at: Option<Instant>,
    /// Last `max_pull` passed to [`Self::apply`], used to scale velocity thresholds with DPI.
    max_pull: f32,
    /// True while the user's finger is actively dragging.
    pulling: bool,
    /// Last animation tick timestamp.
    last: Option<Instant>,
    /// Ring buffer of recent `(timestamp, delta_px)` drag samples.
    samples: [(Option<Instant>, f32); VEL_HISTORY],
    /// Next write index into [`Self::samples`].
    sample_next: usize,
}

impl Default for Overscroll {
    fn default() -> Self {
        Self {
            offset: 0.0,
            velocity: 0.0,
            carried_velocity: 0.0,
            carried_at: None,
            max_pull: 64.0,
            pulling: false,
            last: None,
            samples: [(None, 0.0); VEL_HISTORY],
            sample_next: 0,
        }
    }
}

impl Overscroll {
    /// Catches any active inertial coast when a finger touches down, preserving the caught
    /// velocity briefly so an immediate follow-up flick in the same direction accelerates faster.
    pub fn touch_down(&mut self) {
        self.touch_down_at(Instant::now());
    }

    /// Deterministic version of [`Self::touch_down`] with an explicit timestamp.
    pub fn touch_down_at(&mut self, now: Instant) {
        if self.velocity != 0.0 {
            self.carried_velocity = self.velocity;
            self.carried_at = Some(now);
            self.velocity = 0.0;
            if self.offset == 0.0 {
                self.last = None;
            }
        }
    }

    /// Immediately stops inertial coasting (e.g. on tap or gamepad input) without snapping
    /// active rubber-band spring-back.
    pub fn stop_fling(&mut self) {
        self.velocity = 0.0;
        self.carried_velocity = 0.0;
        self.carried_at = None;
        if self.offset == 0.0 {
            self.last = None;
        }
    }

    /// Applies a raw scroll delta `by` (in pixels) to `pos` bounded by `0.0..=max`.
    /// Any overflow beyond the edge stretches `self.offset` with progressive rubber-band
    /// resistance up to `max_pull` pixels.
    pub fn apply(&mut self, pos: &mut f32, max: f32, by: f32, max_pull: f32) {
        self.apply_at(pos, max, by, max_pull, Instant::now());
    }

    /// Deterministic version of [`Self::apply`] with an explicit timestamp.
    pub fn apply_at(&mut self, pos: &mut f32, max: f32, by: f32, max_pull: f32, now: Instant) {
        if !by.is_finite() || by == 0.0 {
            return;
        }
        let max = max.max(0.0);
        let max_pull = max_pull.max(12.0);
        self.max_pull = max_pull;
        if !self.pulling {
            if self.velocity != 0.0 {
                self.carried_velocity = self.velocity;
                self.carried_at = Some(now);
                self.velocity = 0.0;
            }
            if self.carried_at.is_some_and(|at| now.saturating_duration_since(at) > CHAIN_WINDOW) {
                self.carried_velocity = 0.0;
                self.carried_at = None;
            }
            self.samples = [(None, 0.0); VEL_HISTORY];
            self.sample_next = 0;
        }
        if self.carried_velocity != 0.0 && self.carried_velocity.signum() != by.signum() {
            self.carried_velocity = 0.0;
            self.carried_at = None;
        }
        self.samples[self.sample_next] = (Some(now), by);
        self.sample_next = (self.sample_next + 1) % VEL_HISTORY;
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

    /// Releases the active pull so overscroll springs back and a fast flick coasts with inertia.
    pub fn release(&mut self) {
        self.release_at(Instant::now());
    }

    /// Deterministic version of [`Self::release`] with an explicit timestamp.
    pub fn release_at(&mut self, now: Instant) {
        let was_pulling = self.pulling;
        self.pulling = false;
        if was_pulling && self.offset == 0.0 {
            let mut sum = 0.0_f32;
            let mut oldest: Option<Instant> = None;
            let mut newest: Option<Instant> = None;
            let mut count = 0usize;
            for (ts, delta) in self.samples {
                let Some(ts) = ts else { continue };
                if now.saturating_duration_since(ts) <= VEL_WINDOW {
                    sum += delta;
                    count += 1;
                    oldest = Some(oldest.map_or(ts, |o| o.min(ts)));
                    newest = Some(newest.map_or(ts, |n| n.max(ts)));
                }
            }
            if let (Some(o), Some(n)) = (oldest, newest)
                && now.saturating_duration_since(n) <= PAUSE_CUTOFF
            {
                let span = if count >= 2 {
                    n.saturating_duration_since(o).as_secs_f32().max(0.016)
                } else {
                    0.028
                };
                let raw_vel = sum / span;
                let min_vel = (self.max_pull * 2.2).max(140.0);
                let max_vel = (self.max_pull * 150.0).max(4000.0);
                if raw_vel.abs() >= min_vel {
                    let boost = if self.carried_velocity != 0.0
                        && self.carried_velocity.signum() == raw_vel.signum()
                        && self
                            .carried_at
                            .is_none_or(|at| now.saturating_duration_since(at) <= CHAIN_WINDOW)
                    {
                        self.carried_velocity * 0.72
                    } else {
                        0.0
                    };
                    self.velocity = (raw_vel + boost).clamp(-max_vel, max_vel);
                }
            }
        }
        self.samples = [(None, 0.0); VEL_HISTORY];
        self.sample_next = 0;
        self.carried_velocity = 0.0;
        self.carried_at = None;
        if self.offset != 0.0 || self.velocity != 0.0 {
            self.last = Some(now);
        }
    }

    /// Immediately cancels any elastic displacement and inertial coasting (e.g. on tab/page switch).
    pub fn reset(&mut self) {
        self.offset = 0.0;
        self.velocity = 0.0;
        self.carried_velocity = 0.0;
        self.carried_at = None;
        self.pulling = false;
        self.last = None;
        self.samples = [(None, 0.0); VEL_HISTORY];
        self.sample_next = 0;
    }

    /// Whether rubber-band spring-back or inertial coasting is currently running.
    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.pulling && (self.offset != 0.0 || self.velocity != 0.0)
    }

    /// Monotonic deadline for the next animation frame (never drifts forward on repeated calls).
    #[must_use]
    pub fn next_frame(&self) -> Option<Instant> {
        if !self.is_animating() {
            return None;
        }
        Some(self.last.map_or_else(Instant::now, |prev| prev + ANIM_FRAME))
    }

    /// Advances inertial coasting (updating `pos` within `0.0..=max`) and rubber-band spring-back
    /// to `now`. Returns `true` if `pos` or `offset` changed.
    pub fn tick_pos(&mut self, pos: &mut f32, max: f32, now: Instant) -> bool {
        if self.pulling || (self.offset == 0.0 && self.velocity == 0.0) {
            return false;
        }
        let dt = self
            .last
            .map_or(0.016, |prev| now.saturating_duration_since(prev).as_secs_f32())
            .clamp(0.001, 0.05);
        self.last = Some(now);

        let max = max.max(0.0);
        if self.velocity != 0.0 {
            let next = *pos + self.velocity * dt;
            if next < 0.0 || next > max {
                *pos = next.clamp(0.0, max);
                let bounce_cap = self.max_pull * 0.55;
                let impulse = (self.velocity * 0.045).clamp(-bounce_cap, bounce_cap);
                self.offset = (self.offset + impulse).clamp(-bounce_cap, bounce_cap);
                self.velocity = 0.0;
            } else {
                *pos = next;
                self.velocity *= (-FLING_FRICTION * dt).exp();
                let stop_vel = (self.max_pull * 0.25).max(16.0);
                if self.velocity.abs() < stop_vel {
                    self.velocity = 0.0;
                }
            }
        }
        if self.offset != 0.0 && self.velocity == 0.0 {
            // Smooth exponential spring (~160 ms settle time).
            self.offset *= (-16.0 * dt).exp();
            if self.offset.abs() < 0.45 {
                self.offset = 0.0;
            }
        }
        if self.offset == 0.0 && self.velocity == 0.0 {
            self.last = None;
        }
        true
    }

    /// Advances rubber-band spring-back only (for tests/callers without a scroll position).
    pub fn tick(&mut self, now: Instant) -> bool {
        let mut dummy = 0.0;
        self.tick_pos(&mut dummy, 0.0, now)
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

    /// The least size of words on this screen, in pixels ([`crate::draw::Text::set_least`]).
    #[must_use]
    pub fn least_text(&self) -> f32 {
        if self.mobile { 11.0 * self.u } else { 0.0 }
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

/// The height of a menu's row under a finger, in points.
pub const TOUCH_ROW: f32 = 48.0;

/// How the rows of a menu stand in `height` on a touch screen: in how many columns, and how high
/// each is. All of them are there without scrolling, in one column where it is high enough.
#[must_use]
pub fn menu_rows(items: usize, height: f32, u: f32) -> (usize, f32) {
    let row = TOUCH_ROW * u;
    let fits = ((height / row) as usize).max(1);
    let columns = items.div_ceil(fits).clamp(1, 3);
    (columns, (height / items.div_ceil(columns).max(1) as f32).min(row))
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

/// Draws a whole window's touch controls over what is there. `scratch` is a picture for the GPU, which
/// is kept from one time to the next.
pub fn draw_touch_controls(
    canvas: &mut Canvas<'_>,
    scratch: &mut Vec<u8>,
    layout: &forge_app::touch_controls::TouchLayout,
    vp: &forge_app::touch_controls::ViewportLayout,
    selected: Option<&str>,
) {
    let draw = forge_app::touch_controls::render_rgba_over;
    if canvas.is_gpu() {
        let (width, height) = vp.window;
        scratch.clear();
        scratch.resize(width as usize * height as usize * 4, 0);
        draw(scratch, layout, vp, None, selected);
        canvas.blit_rgba((0, 0), scratch, (width, height));
    } else if !canvas.is_inspecting() {
        draw(canvas.pixels_mut(), layout, vp, None, selected);
    }
}

/// What the buttons beside each other say of a layout's controllers, and change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchChoice {
    /// Which of the system's controllers, or the one that the game reads.
    Controller,
    /// What an arcade game is steered with.
    Steering,
    /// For which shape of picture, where no game runs.
    Shape,
}

impl TouchChoice {
    /// Goes to the next one.
    pub fn turn(self, layout: &mut forge_app::touch_controls::TouchLayout) {
        match self {
            Self::Controller => layout.choose_next(),
            Self::Steering => layout.turn_steering(),
            Self::Shape => layout.turn_shape(),
        }
    }
}

/// Draws the choices that a system has in one row, and says where each is. A running game decides the
/// shape of its picture, so there is no choice `in_game`.
pub fn draw_touch_choices(
    canvas: &mut Canvas<'_>,
    text: &mut crate::draw::Text,
    theme: &crate::theme::Theme,
    area: Rect,
    layout: &forge_app::touch_controls::TouchLayout,
    u: f32,
    in_game: bool,
) -> Vec<(Rect, TouchChoice)> {
    let c = &theme.colours;
    let mut choices = vec![(TouchChoice::Controller, layout.choice_label(), 1.9)];
    let steers = layout.steers_label().map(|says| (TouchChoice::Steering, says.to_owned(), 1.0));
    let shape = layout.shape_label().filter(|_| !in_game);
    let shape = shape.map(|says| (TouchChoice::Shape, says.to_owned(), 0.9));
    choices.extend(steers.into_iter().chain(shape));
    if let [(_, says, _)] = choices.as_mut_slice() {
        *says = format!("Controller: {says}");
    }
    let gap = 5.0 * u;
    let parts: f32 = choices.iter().map(|(.., part)| part).sum();
    let room = area.w - gap * (choices.len() - 1) as f32;
    let mut x = area.x;
    let mut places = Vec::new();
    for (choice, says, part) in choices {
        let r = Rect::new(x, area.y, room * part / parts, area.h);
        canvas.rounded(r, 9.0 * u, c.raised);
        let face = crate::draw::Face::Bold;
        let says = format!("{says}  <>");
        let says = text.fit(&says, 12.0 * u, face, r.w - 10.0 * u);
        let at = (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u);
        text.draw_centred(canvas, at, &says, 12.0 * u, face, c.text);
        places.push((r, choice));
        x += r.w + gap;
    }
    places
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
    fn the_rows_of_a_menu_are_high_enough_for_a_thumb_and_take_columns_for_it() {
        // Upright there is room for all of them, and on its side they stand in two columns.
        assert_eq!(menu_rows(11, 700.0 * 3.0, 3.0), (1, TOUCH_ROW * 3.0));
        let (columns, row) = menu_rows(11, 340.0 * 3.0, 3.0);
        assert_eq!((columns, row), (2, TOUCH_ROW * 3.0));
        // Never higher than the menu, however little there is.
        let (columns, row) = menu_rows(11, 100.0 * 3.0, 3.0);
        assert!(row * 11_usize.div_ceil(columns) as f32 <= 100.0 * 3.0 + 0.5);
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
    fn kinetic_fling_coasts_chains_faster_stops_on_pause_and_bounces_at_edges() {
        let mut over = Overscroll::default();
        let mut pos = 0.0_f32;
        let max = 5000.0_f32;
        let t0 = Instant::now();

        // 1. Fast flick across 3 frames (~60ms, 90px -> ~1500 px/s).
        over.apply_at(&mut pos, max, 30.0, 64.0, t0);
        over.apply_at(&mut pos, max, 30.0, 64.0, t0 + Duration::from_millis(20));
        over.apply_at(&mut pos, max, 30.0, 64.0, t0 + Duration::from_millis(40));
        let pos_at_release = pos;
        over.release_at(t0 + Duration::from_millis(45));
        assert!(over.is_animating(), "fast flick must start inertial coasting");
        let first_vel = over.velocity;
        assert!(first_vel > 1000.0, "expected strong initial velocity, got {first_vel}");

        // Coast for a few frames and confirm position keeps moving forward smoothly.
        let mut t = t0 + Duration::from_millis(45);
        for _ in 0..4 {
            t += Duration::from_millis(16);
            assert!(over.tick_pos(&mut pos, max, t));
        }
        assert!(pos > pos_at_release + 60.0, "coasting should advance pos past {pos_at_release}");

        // 2. Touch down mid-coast catches immediately, then quick second flick in the SAME
        //    direction stacks velocity higher than a single flick!
        t += Duration::from_millis(10);
        over.touch_down_at(t);
        assert_eq!(over.velocity, 0.0, "touch down must catch/freeze active coast");
        over.apply_at(&mut pos, max, 30.0, 64.0, t + Duration::from_millis(16));
        over.apply_at(&mut pos, max, 30.0, 64.0, t + Duration::from_millis(32));
        over.apply_at(&mut pos, max, 30.0, 64.0, t + Duration::from_millis(48));
        over.release_at(t + Duration::from_millis(52));
        assert!(
            over.velocity > first_vel * 1.25,
            "chained flick should boost speed ({} vs first {})",
            over.velocity,
            first_vel
        );

        // 3. Dragging and pausing before lift produces zero fling.
        let mut paused = Overscroll::default();
        let mut p2 = 100.0_f32;
        paused.apply_at(&mut p2, max, 40.0, 64.0, t0);
        paused.apply_at(&mut p2, max, 40.0, 64.0, t0 + Duration::from_millis(20));
        paused.release_at(t0 + Duration::from_millis(150));
        assert_eq!(paused.velocity, 0.0, "pausing finger before lift must not fling");
        assert!(!paused.is_animating());

        // 4. Flinging into an edge clamps pos, transfers a damped bounce into overscroll, and settles.
        let mut edge = Overscroll::default();
        let mut p3 = 4960.0_f32;
        edge.apply_at(&mut p3, max, 15.0, 64.0, t0);
        edge.apply_at(&mut p3, max, 15.0, 64.0, t0 + Duration::from_millis(16));
        edge.release_at(t0 + Duration::from_millis(20));
        assert!(edge.velocity > 0.0);
        let mut te = t0 + Duration::from_millis(20);
        let mut saw_bounce = false;
        for _ in 0..80 {
            te += Duration::from_millis(16);
            edge.tick_pos(&mut p3, max, te);
            if edge.offset > 0.0 {
                saw_bounce = true;
            }
        }
        assert!(saw_bounce, "hitting scroll boundary during fling should produce elastic bounce");
        assert_eq!(p3, max);
        assert_eq!(edge.offset, 0.0);
        assert!(!edge.is_animating(), "animation must settle completely to zero idle wakeups");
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
