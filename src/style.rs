//! **Multi-shell visual craft**: renders shared UI surfaces, hybrid ambient Hero backdrops,
//! Hero + transparent Logo headers, compatibility indicators, focus rings, and signature no-art
//! game cards across all four switchable [`UiStyle`] shells (`DECK`, `KART`, `FOLIO`, `FORGE-01`).

use std::sync::{Arc, OnceLock};

use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::meta::Stage;
use crate::theme::{EMULATOR_THEMES, Theme, UiStyle};

/// Returns `true` when `bg` is a daylight/light surface (used to adapt glass and scrim opacity).
#[must_use]
pub fn is_light(bg: Rgba) -> bool {
    let luma = 0.2126 * f32::from(bg.0) + 0.7152 * f32::from(bg.1) + 0.0722 * f32::from(bg.2);
    luma > 132.0
}

/// Accessible status-green ink with >= 5:1 contrast on both dark and light surfaces.
#[must_use]
pub fn ok_ink(bg: Rgba) -> Rgba {
    if is_light(bg) { Rgba::hex(0x15803d) } else { Rgba::hex(0x34c759) }
}

/// Accessible warning-amber ink with >= 4.5:1 contrast on both dark and light surfaces.
#[must_use]
pub fn warn_ink(bg: Rgba) -> Rgba {
    if is_light(bg) { Rgba::hex(0x9a5b00) } else { Rgba::hex(0xf0b429) }
}

/// Super Famicom / Arcade 4-button signature racing stripe colours used by KART.
pub const KART_STRIPE: [Rgba; 4] =
    [Rgba::hex(0xe63946), Rgba::hex(0xf4b938), Rgba::hex(0x22b573), Rgba::hex(0x2d7ff9)];

/// KART warm brass/gold trim colour (borders, LEDs, focus accents).
#[must_use]
pub fn kart_gold(bg: Rgba) -> Rgba {
    if is_light(bg) { Rgba::hex(0xc48400) } else { Rgba::hex(0xf4b938) }
}

/// KART accessible gold ink with WCAG-AA contrast on both dark charcoal-walnut and light ivory.
#[must_use]
pub fn kart_gold_ink(bg: Rgba) -> Rgba {
    if is_light(bg) { Rgba::hex(0x7c5100) } else { Rgba::hex(0xf4b938) }
}

/// Draws KART's 4-segment Super Famicom / Arcade racing stripe across `rect`.
pub fn draw_kart_stripe(canvas: &mut Canvas<'_>, rect: Rect) {
    let seg_w = rect.w / 4.0;
    for (i, col) in KART_STRIPE.into_iter().enumerate() {
        let x0 = rect.x + i as f32 * seg_w;
        let x1 = if i == 3 { rect.x + rect.w } else { rect.x + (i + 1) as f32 * seg_w };
        canvas.fill(Rect::new(x0, rect.y, (x1 - x0).max(1.0), rect.h), col);
    }
}

/// Draws a slider in `track`, the whole of which can be dragged: `at` is how far it is, from 0 to 1.
pub fn draw_slider(
    canvas: &mut Canvas<'_>,
    track: Rect,
    at: f32,
    focused: bool,
    theme: &Theme,
    u: f32,
) {
    let c = &theme.colours;
    let square = theme.style == UiStyle::Forge01;
    let round = |r: f32| if square { 0.0 } else { r };
    let knob = if square { (9.0 * u, 20.0 * u) } else { (18.0 * u, 18.0 * u) };
    let bar_h = 6.0 * u;
    let mid = track.y + track.h * 0.5;
    let bar = Rect::new(track.x, mid - bar_h * 0.5, track.w, bar_h);
    let left = track.x + (track.w - knob.0) * at.clamp(0.0, 1.0);
    canvas.rounded(bar, round(bar_h * 0.5), c.dim.alpha(90));
    let full = Rect::new(bar.x, bar.y, left + knob.0 * 0.5 - bar.x, bar_h);
    canvas.rounded(full, round(bar_h * 0.5), c.accent);
    let r = Rect::new(left, mid - knob.1 * 0.5, knob.0, knob.1);
    if focused {
        canvas.rounded(r.inset(-4.0 * u), round(knob.0), c.accent.alpha(80));
    }
    canvas.rounded(r, round(knob.0 * 0.5), c.accent);
    let hole = r.inset(if square { 2.0 } else { 4.0 } * u);
    canvas.rounded(hole, round(hole.w * 0.5), if focused { c.on_accent } else { c.panel });
}

/// Draws the full-window canvas background for the active [`UiStyle`], optionally washed with the
/// highlighted game's cached blurred Hero/cover art when `theme.ambient_hero` is enabled.
///
/// On the GPU fast path (`canvas.is_gpu()`), every backdrop layer (Hero wash, smooth fades, and
/// atmospheric radial glows) executes directly in hardware shaders at native window resolution.
/// On CPU software fallback (`!canvas.is_gpu()`), heavy multi-pass ambient blurs and radial glows
/// are skipped in favor of a fast clean solid backdrop so GPU-less machines stay responsive.
pub fn draw_backdrop(
    canvas: &mut Canvas<'_>,
    area: Rect,
    theme: &Theme,
    u: f32,
    focused_blur: Option<&Image>,
    system_col: Rgba,
) {
    draw_backdrop_crossfade(canvas, area, theme, u, focused_blur, None, 1.0, system_col);
}

/// Draws the full-window canvas background with an optional GPU-only crossfade from `prev_blur`
/// to `focused_blur` (`fade_t` in `0.0..=1.0`). On CPU fallback (`!canvas.is_gpu()`), crossfade
/// and blur layers are completely bypassed.
#[allow(clippy::too_many_arguments)]
pub fn draw_backdrop_crossfade(
    canvas: &mut Canvas<'_>,
    area: Rect,
    theme: &Theme,
    u: f32,
    focused_blur: Option<&Image>,
    prev_blur: Option<&Image>,
    fade_t: f32,
    system_col: Rgba,
) {
    let c = &theme.colours;
    let light = is_light(c.background);
    canvas.clear(c.background);

    if canvas.is_gpu() {
        // GPU fast path: full native-resolution hardware-shaded Hero wash, crossfade & glows!
        let t = fade_t.clamp(0.0, 1.0);
        if theme.ambient_hero && (focused_blur.is_some() || (prev_blur.is_some() && t < 1.0)) {
            let (h_frac, alpha, top_a, bot_a) = match theme.style {
                UiStyle::Deck => {
                    (0.78, if light { 0.22 } else { 0.44 }, if light { 110 } else { 85 }, 248)
                }
                UiStyle::Kart => {
                    (0.46, if light { 0.14 } else { 0.24 }, if light { 150 } else { 135 }, 255)
                }
                UiStyle::Folio => {
                    (0.56, if light { 0.12 } else { 0.24 }, if light { 165 } else { 130 }, 255)
                }
                UiStyle::Forge01 => {
                    (0.50, if light { 0.12 } else { 0.20 }, if light { 170 } else { 150 }, 255)
                }
            };
            let wash = Rect::new(area.x, area.y, area.w, (area.h * h_frac).max(200.0 * u));
            if let Some(prev) = prev_blur
                && t < 0.999
            {
                canvas.image_cover(wash, prev, alpha * (1.0 - t));
            }
            if let Some(blur) = focused_blur {
                canvas.image_cover(wash, blur, alpha * t);
            }
            canvas.fade_v(wash, c.background, false);
            canvas.fill_grad_v(wash, c.background.alpha(top_a), c.background.alpha(bot_a));
        }
        match theme.style {
            UiStyle::Deck => {
                let glow_r = area.w.max(area.h) * 0.52;
                canvas.radial_glow(
                    (area.x + area.w * 0.22, area.y + area.h * 0.12),
                    glow_r,
                    system_col.alpha(if light { 26 } else { 42 }),
                );
                canvas.radial_glow(
                    (area.x + area.w * 0.85, area.y + area.h * 0.25),
                    glow_r * 0.72,
                    c.accent.alpha(if light { 20 } else { 28 }),
                );
            }
            UiStyle::Kart => {
                let glow_r = area.w.max(area.h) * 0.45;
                let shelf_glow =
                    if light { Rgba(255, 255, 255, 42) } else { Rgba(244, 185, 56, 20) };
                canvas.radial_glow(
                    (area.x + area.w * 0.32, area.y + area.h * 0.06),
                    glow_r,
                    shelf_glow,
                );
                canvas.fill_grad_v(
                    Rect::new(area.x, area.y, area.w, 120.0 * u),
                    system_col.alpha(if light { 12 } else { 18 }),
                    system_col.alpha(0),
                );
            }
            UiStyle::Folio => {
                let glow_r = area.w.max(area.h) * 0.48;
                canvas.radial_glow(
                    (area.x + area.w * 0.70, area.y + area.h * 0.14),
                    glow_r,
                    c.accent.alpha(if light { 18 } else { 22 }),
                );
            }
            UiStyle::Forge01 => {}
        }
    }

    // Crisp native-resolution overlays (4-color Super Famicom stripe / 1px dot matrix).
    match theme.style {
        UiStyle::Kart => {
            draw_kart_stripe(canvas, Rect::new(area.x, area.y, area.w, (3.0 * u).max(3.0)));
        }
        UiStyle::Forge01 => {
            // 16px architectural dot-matrix: (w/16)*(h/16) single-pixel blends, cheap on CPU too.
            canvas.dot_grid(
                area,
                (16.0 * u).max(10.0),
                if light { Rgba(20, 21, 24, 26) } else { Rgba(255, 255, 255, 14) },
            );
        }
        UiStyle::Deck | UiStyle::Folio => {}
    }
}

/// Draws a style-tailored panel or card surface.
pub fn draw_surface(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    theme: &Theme,
    u: f32,
    fill: Rgba,
    elevated: bool,
) {
    let c = &theme.colours;
    let light = is_light(c.background);
    match theme.style {
        UiStyle::Deck => {
            let r = theme.sizes.panel_radius * u;
            if elevated && canvas.is_gpu() {
                canvas.shadow(
                    rect,
                    r,
                    10.0 * u,
                    5.0 * u,
                    if light { Rgba(15, 23, 42, 30) } else { Rgba(0, 0, 0, 95) },
                );
            }
            canvas.rounded(rect, r, fill);
            canvas.outline(rect, r, 1.0 * u, if light { c.high } else { Rgba(255, 255, 255, 22) });
        }
        UiStyle::Kart => {
            let r = theme.sizes.panel_radius * u;
            if elevated && canvas.is_gpu() {
                canvas.shadow(
                    rect,
                    r,
                    10.0 * u,
                    5.0 * u,
                    if light { Rgba(34, 28, 20, 34) } else { Rgba(0, 0, 0, 115) },
                );
            }
            canvas.rounded(rect, r, fill);
            canvas.outline(rect, r, 1.0, c.high);
            // Tactile cabinet top bevel highlight.
            canvas.hairline_h(
                rect.x + r,
                rect.y + 1.0,
                (rect.w - r * 2.0).max(0.0),
                if light { Rgba(255, 255, 255, 210) } else { Rgba(255, 250, 240, 26) },
            );
            if elevated {
                canvas.hairline_h(
                    rect.x + r,
                    rect.y + rect.h - 1.5,
                    (rect.w - r * 2.0).max(0.0),
                    if light { Rgba(45, 38, 28, 48) } else { Rgba(0, 0, 0, 125) },
                );
            }
        }
        UiStyle::Folio => {
            let r = theme.sizes.panel_radius * u;
            if elevated && canvas.is_gpu() {
                canvas.shadow(
                    rect,
                    r,
                    8.0 * u,
                    4.0 * u,
                    if light { Rgba(25, 24, 22, 22) } else { Rgba(0, 0, 0, 75) },
                );
            }
            canvas.rounded(rect, r, fill);
            canvas.outline(
                rect,
                r,
                1.0,
                if light { Rgba(25, 24, 22, 26) } else { Rgba(255, 255, 255, 20) },
            );
        }
        UiStyle::Forge01 => {
            let cut = (6.0 * u).min(rect.h * 0.25);
            canvas.chamfered(rect, cut, fill);
            canvas.chamfered_outline(rect, cut, 1.0, c.high);
        }
    }
}

/// The least room between two options in a row, as parts of the interface's unit: the focus ring goes
/// around its option, and what is beside it is not to be under it or over it.
pub const OPTION_GAP: f32 = 4.0;

/// Draws an unmistakable style-tailored focus indicator around `rect`.
pub fn draw_focus_ring(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    radius: f32,
    accent: Rgba,
    theme: &Theme,
    u: f32,
) {
    match theme.style {
        UiStyle::Deck => {
            if canvas.is_gpu() {
                canvas.glow_outline(rect, radius, (3.0 * u).max(2.5), accent);
            } else {
                // 3-ring concentric alpha glow approximation (deck-notes.md §4.3).
                let outer2 = Rect::new(
                    rect.x - 4.0 * u,
                    rect.y - 4.0 * u,
                    rect.w + 8.0 * u,
                    rect.h + 8.0 * u,
                );
                let outer1 = Rect::new(
                    rect.x - 2.0 * u,
                    rect.y - 2.0 * u,
                    rect.w + 4.0 * u,
                    rect.h + 4.0 * u,
                );
                canvas.outline(outer2, radius + 4.0 * u, (2.0 * u).max(1.5), accent.alpha(34));
                canvas.outline(outer1, radius + 2.0 * u, (2.0 * u).max(1.5), accent.alpha(76));
                canvas.outline(rect, radius, (3.0 * u).max(2.5), accent);
            }
        }
        UiStyle::Kart => {
            let gold = kart_gold(theme.colours.background);
            let outer =
                Rect::new(rect.x - 2.0 * u, rect.y - 2.0 * u, rect.w + 4.0 * u, rect.h + 4.0 * u);
            canvas.outline(outer, radius + 2.0 * u, (2.2 * u).max(2.0), accent);
            canvas.outline(rect, radius, (1.8 * u).max(1.5), gold);
        }
        UiStyle::Folio => {
            // Double-ring 10-foot editorial focus indicator (inner ground separator + outer brass ring).
            canvas.outline(rect, radius, (2.0 * u).max(1.5), theme.colours.background);
            let outer =
                Rect::new(rect.x - 2.0 * u, rect.y - 2.0 * u, rect.w + 4.0 * u, rect.h + 4.0 * u);
            canvas.outline(outer, radius + 2.0 * u, (2.0 * u).max(1.5), accent);
        }
        UiStyle::Forge01 => {
            let cut = (6.0 * u).min(rect.h * 0.25);
            canvas.chamfered_outline(rect, cut, (2.0 * u).max(1.5), accent);
            // Tactical corner viewfinder ticks.
            let t = (10.0 * u).min(rect.w * 0.18).min(rect.h * 0.18);
            let w = (2.0 * u).max(1.5);
            canvas.fill(Rect::new(rect.x + cut, rect.y, t, w), accent);
            canvas.fill(Rect::new(rect.x + rect.w - cut - t, rect.y + rect.h - w, t, w), accent);
        }
    }
}

/// The theme for the ways to play beside Play (Stream, Co-op): their buttons have the accent's edge
/// and a touch of its colour, between Play's and the plain ones.
#[must_use]
pub fn launch_theme(theme: &Theme) -> Theme {
    let mut theme = *theme;
    let c = &mut theme.colours;
    c.raised = c.raised.lerp(c.accent, if is_light(c.background) { 0.20 } else { 0.26 });
    c.high = c.accent;
    theme
}

/// Draws a style-tailored interactive button with optional icon, primary fill, and focus halo.
#[allow(clippy::too_many_arguments)]
pub fn draw_button(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    rect: Rect,
    icon: Option<&str>,
    label: &str,
    primary: bool,
    focused: bool,
    theme: &Theme,
    u: f32,
) {
    let c = &theme.colours;
    let lit = primary || focused;
    let fill = if lit { c.accent } else { c.raised };
    let fg = if lit { c.on_accent } else { c.text };
    let r = match theme.style {
        UiStyle::Deck => (rect.h * 0.36).min(12.0 * u),
        UiStyle::Kart => 6.0 * u,
        UiStyle::Folio => 7.0 * u,
        UiStyle::Forge01 => 3.0 * u,
    };
    if theme.style == UiStyle::Forge01 {
        let cut = (5.0 * u).min(rect.h * 0.28);
        canvas.chamfered(rect, cut, fill);
        canvas.chamfered_outline(
            rect,
            cut,
            if focused { 2.0 * u } else { 1.0 },
            if focused {
                c.text
            } else if primary {
                c.accent
            } else {
                c.high
            },
        );
    } else if theme.style == UiStyle::Kart {
        // Chunky 3D Sanwa / Super Famicom tactile push-button with bottom bevel lip.
        let light = is_light(c.background);
        let lip_h = (3.0 * u).max(2.0);
        let lip_col = if lit {
            c.accent.darken(0.32)
        } else if light {
            Rgba(45, 38, 28, 62)
        } else {
            Rgba(0, 0, 0, 155)
        };
        let face_r = Rect::new(rect.x, rect.y, rect.w, (rect.h - lip_h * 0.5).max(12.0));
        canvas.rounded(
            Rect::new(rect.x, rect.y + lip_h * 0.5, rect.w, rect.h - lip_h * 0.5),
            r,
            lip_col,
        );
        canvas.rounded(face_r, r, fill);
        canvas.hairline_h(
            face_r.x + r,
            face_r.y + 1.0,
            (face_r.w - r * 2.0).max(0.0),
            if lit {
                Rgba(255, 255, 255, 86)
            } else if light {
                Rgba(255, 255, 255, 215)
            } else {
                Rgba(255, 250, 240, 28)
            },
        );
        if focused {
            let ring_col = if primary { kart_gold(c.background) } else { c.accent };
            draw_focus_ring(canvas, rect, r, ring_col, theme, u);
        } else {
            canvas.outline(face_r, r, 1.0, if primary { Rgba(255, 255, 255, 56) } else { c.high });
        }
    } else {
        if primary && theme.style == UiStyle::Deck && canvas.is_gpu() {
            canvas.shadow(rect, r, 6.0 * u, 3.0 * u, c.accent.alpha(65));
        }
        canvas.rounded(rect, r, fill);
        if focused {
            draw_focus_ring(canvas, rect, r, if primary { c.text } else { c.accent }, theme, u);
        } else if !primary {
            canvas.outline(rect, r, 1.0, c.high);
        }
    }
    let font_size = (rect.h * 0.41).clamp(12.0 * u, 15.0 * u);
    let label_face = match theme.style {
        UiStyle::Forge01 => Face::MonoBold,
        _ => Face::Bold,
    };
    let by = rect.y + rect.h * 0.5 + font_size * 0.34;
    if let Some(ic) = icon.filter(|_| label.is_empty()) {
        let centre = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        text.draw_icon(canvas, centre, ic, font_size * 1.2, fg);
    } else if let Some(ic) = icon {
        let ic_size = font_size * 1.06;
        let iw = text.width(ic, ic_size, Face::Icons);
        let lw = text.width(label, font_size, label_face);
        let gap = 6.0 * u;
        let start_x = rect.x + (rect.w - (iw + gap + lw)).max(8.0 * u) * 0.5;
        let fit_w = (rect.x + rect.w - (start_x + iw + gap) - 6.0 * u).max(16.0 * u);
        let fit_lbl = text.fit(label, font_size, label_face, fit_w);
        text.draw(canvas, (start_x, by), ic, ic_size, Face::Icons, fg);
        text.draw(canvas, (start_x + iw + gap, by), &fit_lbl, font_size, label_face, fg);
    } else {
        let fit_lbl = text.fit(label, font_size, label_face, (rect.w - 14.0 * u).max(12.0));
        text.draw_centred(canvas, (rect.x + rect.w * 0.5, by), &fit_lbl, font_size, label_face, fg);
    }
}

/// Draws the compatibility stage indicator in the active [`UiStyle`]'s language at the bottom-left
/// of `card` (or at `(x, y)` inside details/metadata strips).
pub fn draw_stage_badge(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    card: Rect,
    stage: Stage,
    theme: &Theme,
    u: f32,
) {
    let c = &theme.colours;
    let col = c.stages[stage.at()];
    let words = stage.words();
    let pad = 7.0 * u;

    match theme.style {
        UiStyle::Deck => {
            let sz = 11.5 * u;
            let w = text.width(words, sz, Face::Bold) + 22.0 * u;
            let h = 21.0 * u;
            let r =
                Rect::new(card.x + pad, card.y + card.h - h - pad, w.min(card.w - pad * 2.0), h);
            canvas.rounded(r, h * 0.5, Rgba(8, 12, 22, 210));
            canvas.outline(r, h * 0.5, 1.0, col.alpha(200));
            canvas.circle((r.x + 9.0 * u, r.y + r.h * 0.5), 3.5 * u, col);
            let fit = text.fit(words, sz, Face::Bold, (r.w - 18.0 * u).max(8.0));
            text.draw(
                canvas,
                (r.x + 16.0 * u, r.y + r.h * 0.5 + sz * 0.36),
                &fit,
                sz,
                Face::Bold,
                Rgba::hex(0xf8fafc),
            );
        }
        UiStyle::Kart => {
            // Golden Seal of Quality compatibility badge (pill with status dot).
            let light = is_light(c.background);
            let sz = 10.0 * u;
            let upper = words.to_ascii_uppercase();
            let w = text.width(&upper, sz, Face::MonoBold) + 22.0 * u;
            let h = 20.0 * u;
            let r =
                Rect::new(card.x + pad, card.y + card.h - h - pad, w.min(card.w - pad * 2.0), h);
            let bg = if light { Rgba(246, 242, 231, 240) } else { Rgba(13, 11, 16, 230) };
            let fg = if light { col.darken(0.36) } else { col.lighten(0.30) };
            canvas.rounded(r, h * 0.5, bg);
            canvas.outline(r, h * 0.5, 1.2, col.alpha(if light { 215 } else { 200 }));
            canvas.circle((r.x + 8.5 * u, r.y + r.h * 0.5), 3.0 * u, fg);
            let fit = text.fit(&upper, sz, Face::MonoBold, (r.w - 18.0 * u).max(8.0));
            text.draw(
                canvas,
                (r.x + 15.0 * u, r.y + r.h * 0.5 + sz * 0.36),
                &fit,
                sz,
                Face::MonoBold,
                fg,
            );
        }
        UiStyle::Folio => {
            let light = is_light(c.background);
            let sz = 10.0 * u;
            let upper = words.to_ascii_uppercase();
            let w = text.width(&upper, sz, Face::MonoBold) + 22.0 * u;
            let h = 20.0 * u;
            let r =
                Rect::new(card.x + pad, card.y + card.h - h - pad, w.min(card.w - pad * 2.0), h);
            let bg = if light { Rgba(251, 250, 247, 236) } else { Rgba(14, 15, 18, 224) };
            let fg = if light { col.darken(0.34) } else { col.lighten(0.32) };
            canvas.rounded(r, 4.0 * u, bg);
            canvas.outline(r, 4.0 * u, 1.0, col.alpha(if light { 200 } else { 185 }));
            canvas.circle((r.x + 8.0 * u, r.y + r.h * 0.5), 2.8 * u, fg);
            let fit = text.fit(&upper, sz, Face::MonoBold, (r.w - 18.0 * u).max(8.0));
            text.draw(
                canvas,
                (r.x + 15.0 * u, r.y + r.h * 0.5 + sz * 0.36),
                &fit,
                sz,
                Face::MonoBold,
                fg,
            );
        }
        UiStyle::Forge01 => {
            // Signature 5-segment discrete hardware LED compatibility meter!
            let leds = (stage.at() + 1).min(5);
            let sz = 10.0 * u;
            let bar_w = 38.0 * u;
            let upper = words.to_ascii_uppercase();
            let tw = text.width(&upper, sz, Face::MonoBold);
            let w = (bar_w + tw + 18.0 * u).min(card.w - pad * 2.0);
            let h = 20.0 * u;
            let r = Rect::new(card.x + pad, card.y + card.h - h - pad, w, h);
            canvas.chamfered(r, 3.0 * u, Rgba(10, 12, 16, 232));
            canvas.chamfered_outline(r, 3.0 * u, 1.0, col.alpha(180));
            canvas.led_bar(
                Rect::new(r.x + 6.0 * u, r.y + (r.h - 6.0 * u) * 0.5, bar_w, 6.0 * u),
                leds,
                5,
                col,
                Rgba(255, 255, 255, 34),
                2.0 * u,
            );
            let tx = r.x + 10.0 * u + bar_w;
            let rem = (r.x + r.w - tx - 5.0 * u).max(0.0);
            if rem > 16.0 * u {
                let fit = text.fit(&upper, sz, Face::MonoBold, rem);
                text.draw(
                    canvas,
                    (tx, r.y + r.h * 0.5 + sz * 0.36),
                    &fit,
                    sz,
                    Face::MonoBold,
                    Rgba::hex(0xf4f6fa),
                );
            }
        }
    }
}

/// Draws a signature **No-Art Fallback Card** tailored to the active [`UiStyle`] so offline or
/// unscraped libraries look intentionally crafted rather than empty placeholders.
#[allow(clippy::too_many_arguments)]
pub fn draw_no_art_card(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    card: Rect,
    title: &str,
    sys_label: &str,
    sys_code: &str,
    year: Option<u16>,
    sys_logo: Option<&Image>,
    sys_col: Rgba,
    theme: &Theme,
    u: f32,
    big: bool,
) {
    let c = &theme.colours;
    let light = is_light(c.background);
    let r = theme.cards.radius * u;

    match theme.style {
        UiStyle::Deck => {
            // Vibrant console-colored Hero Cartridge / Poster card matching deck-big-picture.html:
            // multi-stop console gradient, 5 top cartridge grip ridges, subtle sheen bands,
            // crisp uppercase system/year eyebrow, bold wrapped title, UNSCRAPED ROM pill,
            // and soft lower-right console emblem watermark.
            let top = if light { sys_col.lighten(0.18) } else { sys_col.darken(0.18) };
            let bot = if light {
                c.panel.lerp(c.accent, 0.16)
            } else {
                Rgba::hex(0x0f172a).lerp(c.accent, 0.22)
            };
            // Rounded vertical gradient + subtle rounded horizontal sheen (zero square corners!).
            canvas.rounded_grad_v(card, r, top.alpha(238), bot);
            if canvas.is_gpu() {
                canvas.rounded_grad_h(card, r, Rgba(255, 255, 255, 14), sys_col.alpha(34));
            }
            canvas.push_clip(card);

            // Subtle console-striped cartridge sheen bands (matching deck-big-picture.html).
            let stripe_col = Rgba(255, 255, 255, if light { 22 } else { 15 });
            let band_step = (26.0 * u).max(14.0);
            let band_h = (8.0 * u).max(4.0);
            let mut sy = card.y + 22.0 * u;
            while sy < card.y + card.h - 24.0 * u {
                canvas.fill(Rect::new(card.x, sy, card.w, band_h), stripe_col);
                sy += band_step;
            }

            // 5 small pill ridges along the top cartridge grip edge.
            let pad_x = (12.0 * u).min(card.w * 0.1);
            let ridge_y = card.y + 11.0 * u;
            let ridge_gap = 4.0 * u;
            let ridge_w = ((card.w - pad_x * 2.0 - ridge_gap * 4.0) / 5.0).max(4.0);
            for i in 0..5 {
                let rx = card.x + pad_x + i as f32 * (ridge_w + ridge_gap);
                canvas.rounded(
                    Rect::new(rx, ridge_y, ridge_w, (3.5 * u).max(2.0)),
                    2.0 * u,
                    Rgba(255, 255, 255, 92),
                );
            }

            // Subtle console emblem watermark in the lower-right corner.
            if let Some(logo) = sys_logo {
                let sz = (if big { 86.0 } else { 62.0 } * u).min(card.w * 0.48);
                canvas.image(
                    Rect::new(card.x + card.w - sz * 0.85, card.y + card.h - sz - 18.0 * u, sz, sz),
                    logo,
                    0.22,
                );
            }

            let text_room = (card.w - pad_x * 2.0).max(0.0);
            let draw_x = card.x + pad_x;
            if text_room >= 24.0 * u {
                // System · Year uppercase eyebrow.
                let badge = format!(
                    "{}{}",
                    sys_label.to_ascii_uppercase(),
                    year.map(|y| format!("  ·  {y}")).unwrap_or_default()
                );
                let bsz = (if big { 11.5 } else { 9.8 }) * u;
                let badge_y = card.y + 34.0 * u;
                let bfit = text.fit(&badge, bsz, Face::Bold, text_room);
                text.draw(
                    canvas,
                    (draw_x, badge_y),
                    &bfit,
                    bsz,
                    Face::Bold,
                    Rgba::hex(0xffffff).alpha(215),
                );

                // Bold left-aligned hero display title.
                let tsz = (if big { 26.0 } else { 16.5 }) * u;
                let lines = text.wrap(title, tsz, Face::Bold, text_room, if big { 3 } else { 4 });
                let lh = tsz * 1.16;
                let mut ty = card.y + 52.0 * u + tsz * 0.72;
                let ink = Rgba::hex(0xffffff);
                let max_ty = card.y + card.h - 54.0 * u;
                for line in lines {
                    if ty > max_ty {
                        break;
                    }
                    text.draw(canvas, (draw_x, ty), &line, tsz, Face::Bold, ink);
                    ty += lh;
                }

                // Compact UNSCRAPED ROM pill above bottom edge (leaves room for DECK's system chip).
                if card.h >= 120.0 * u && text_room >= 60.0 * u {
                    let pill_lbl = "UNSCRAPED ROM";
                    let psz = (if big { 10.0 } else { 8.5 }) * u;
                    let pw = (text.width(pill_lbl, psz, Face::MonoBold) + 14.0 * u).min(text_room);
                    let ph = 18.0 * u;
                    let pr = Rect::new(draw_x, card.y + card.h - ph - 32.0 * u, pw, ph);
                    canvas.rounded(pr, 5.0 * u, Rgba(0, 0, 0, 96));
                    canvas.outline(pr, 5.0 * u, 1.0, Rgba(255, 255, 255, 68));
                    let pfit = text.fit(pill_lbl, psz, Face::MonoBold, (pw - 8.0 * u).max(12.0));
                    text.draw_centred(
                        canvas,
                        (pr.x + pr.w * 0.5, pr.y + ph * 0.5 + psz * 0.36),
                        &pfit,
                        psz,
                        Face::MonoBold,
                        Rgba::hex(0xf8fafc),
                    );
                }
            }
            let _ = sys_code;
            canvas.pop_clip();
            canvas.outline(card, r, 1.0, sys_col.alpha(128));
        }
        UiStyle::Kart => {
            // Console-accurate Molded Game Pak Cartridge vs Optical Disc Jewel/Keep Case
            // matching kart-hardware-os.html!
            let is_disc = matches!(sys_code, "PS1" | "PSX" | "XBOX" | "XBX");
            let cr = r.min(6.0 * u);
            canvas.push_clip(card);

            if is_disc {
                // Optical Disc Jewel Case / Xbox Emerald Keep Case.
                let is_xbox = matches!(sys_code, "XBOX" | "XBX");
                let spine_bg = if is_xbox { Rgba::hex(0x1c6b17) } else { Rgba::hex(0x111216) };
                let spine_w = (card.w * 0.18).clamp(14.0 * u, 28.0 * u);
                canvas.rounded_grad_v(card, cr, Rgba::hex(0x25222c), Rgba::hex(0x121017));
                canvas.fill(Rect::new(card.x, card.y, spine_w, card.h), spine_bg);
                canvas.hairline_v(card.x + spine_w, card.y, card.h, Rgba(255, 255, 255, 48));

                let fx = card.x + spine_w + 8.0 * u;
                let fw = (card.x + card.w - 8.0 * u - fx).max(0.0);
                // Subtle optical disc ring motif in top-right of front cover.
                if card.w >= 88.0 * u && card.h >= 90.0 * u {
                    let ring_r = (if big { 17.0 } else { 12.0 } * u).min(card.w * 0.14);
                    let rcx = card.x + card.w - ring_r - 8.0 * u;
                    let rcy = card.y + ring_r + 8.0 * u;
                    if rcx - ring_r > fx {
                        canvas.circle((rcx, rcy), ring_r, Rgba(255, 255, 255, 22));
                        canvas.circle((rcx, rcy), ring_r * 0.34, Rgba::hex(0x16131c));
                    }
                }
                if fw >= 26.0 * u {
                    let hsz = (if big { 10.5 } else { 8.5 }) * u;
                    let hy = card.y + 16.0 * u;
                    let code_fit = text.fit(sys_code, hsz, Face::MonoBold, fw);
                    text.draw(
                        canvas,
                        (fx, hy),
                        &code_fit,
                        hsz,
                        Face::MonoBold,
                        sys_col.lighten(0.28),
                    );
                    let tsz = (if big { 20.0 } else { 13.5 } * u).min((fw * 0.16).max(10.5 * u));
                    let lines = text.wrap(title, tsz, Face::Bold, fw, if big { 3 } else { 4 });
                    let lh = tsz * 1.18;
                    let mut ty = card.y + card.h * 0.44 - (lines.len() as f32 * lh) * 0.35 + tsz;
                    let max_ty = card.y + card.h - 26.0 * u;
                    for line in lines {
                        if ty > max_ty {
                            break;
                        }
                        text.draw(canvas, (fx, ty), &line, tsz, Face::Bold, Rgba::hex(0xfffaf0));
                        ty += lh;
                    }
                    let foot_y = card.y + card.h - 10.0 * u;
                    if card.h >= 90.0 * u {
                        canvas.hairline_h(fx, foot_y - 11.0 * u, fw, Rgba(255, 255, 255, 36));
                        let ftxt = year
                            .map(|y| format!("{y} · DISC"))
                            .unwrap_or_else(|| "OPTICAL DISC".into());
                        let ffit = text.fit(&ftxt, 8.5 * u, Face::Mono, fw);
                        text.draw(
                            canvas,
                            (fx, foot_y),
                            &ffit,
                            8.5 * u,
                            Face::Mono,
                            Rgba::hex(0xb8b0a2),
                        );
                    }
                }
            } else {
                // Molded ABS Cartridge Shell (top grip ribs, recessed cream sticker with console
                // color header band, title, publisher/year footer, gold seal dot, bottom notch).
                let (shell_top, shell_bot) = if light {
                    (Rgba::hex(0xdcd5c5), Rgba::hex(0xb5ac99))
                } else {
                    (Rgba::hex(0x3c3844), Rgba::hex(0x1c1922))
                };
                canvas.rounded_grad_v(card, cr, shell_top, shell_bot);
                canvas.hairline_h(
                    card.x + cr,
                    card.y + 1.0,
                    (card.w - cr * 2.0).max(0.0),
                    Rgba(255, 255, 255, if light { 120 } else { 42 }),
                );

                // 3 top molded plastic grip ribs
                let pad_x = (card.w * 0.075).clamp(6.0 * u, 12.0 * u);
                let rib_y = card.y + (card.h * 0.055).clamp(5.0 * u, 10.0 * u);
                let rib_step = (3.5 * u).max(2.5);
                let rib_w = (card.w - pad_x * 2.0).max(12.0);
                for i in 0..3 {
                    let ry = rib_y + i as f32 * rib_step;
                    canvas.fill(Rect::new(card.x + pad_x, ry, rib_w, 1.5), Rgba(0, 0, 0, 96));
                    canvas.fill(
                        Rect::new(card.x + pad_x, ry + 1.5, rib_w, 1.0),
                        Rgba(255, 255, 255, 42),
                    );
                }

                // Recessed paper sticker label inside the molded cart
                let st_top = rib_y + rib_step * 3.0 + 4.0 * u;
                let st_bot_margin = (card.h * 0.095).clamp(11.0 * u, 18.0 * u);
                let sticker = Rect::new(
                    card.x + pad_x,
                    st_top,
                    rib_w,
                    (card.y + card.h - st_bot_margin - st_top).max(24.0 * u),
                );
                let sr = (4.0 * u).min(cr);
                let band_h = (if big { 19.0 } else { 15.0 } * u).min(sticker.h * 0.24);
                let band_col = if is_light(sys_col) { sys_col.darken(0.28) } else { sys_col };
                canvas.rounded_grad_v(sticker, sr, Rgba::hex(0xfbf7ec), Rgba::hex(0xede6d3));
                canvas.rounded(
                    Rect::new(sticker.x, sticker.y, sticker.w, band_h + sr),
                    sr,
                    band_col,
                );
                canvas.fill(
                    Rect::new(
                        sticker.x,
                        sticker.y + band_h,
                        sticker.w,
                        sr.min((sticker.h - band_h).max(0.0)),
                    ),
                    Rgba::hex(0xfbf7ec),
                );
                canvas.outline(sticker, sr, 1.0, Rgba(27, 24, 21, 88));

                let sx = sticker.x + 6.0 * u;
                let sw = (sticker.w - 12.0 * u).max(0.0);
                if sw >= 24.0 * u {
                    let bsz = (if big { 9.5 } else { 8.0 }) * u;
                    let by = sticker.y + band_h * 0.5 + bsz * 0.35;
                    let band_txt = year
                        .map(|y| format!("{sys_code} · {y}"))
                        .unwrap_or_else(|| sys_label.to_ascii_uppercase());
                    let bfit = text.fit(&band_txt, bsz, Face::MonoBold, sw);
                    text.draw(canvas, (sx, by), &bfit, bsz, Face::MonoBold, Rgba::hex(0xffffff));

                    // Bold dark ink title on cream paper sticker
                    let tsz = (if big { 19.0 } else { 12.5 } * u).min((sw * 0.16).max(10.0 * u));
                    let body_top = sticker.y + band_h + 6.0 * u;
                    let foot_h = if sticker.h >= 72.0 * u { 18.0 * u } else { 0.0 };
                    let title_lim = sticker.y + sticker.h - foot_h - 4.0 * u;
                    let lines = text.wrap(title, tsz, Face::Bold, sw, 3);
                    let lh = tsz * 1.16;
                    let mut ty = body_top + tsz * 0.85;
                    for line in lines {
                        if ty > title_lim {
                            break;
                        }
                        text.draw(canvas, (sx, ty), &line, tsz, Face::Bold, Rgba::hex(0x171411));
                        ty += lh;
                    }

                    // Sticker footer with console label + official gold quality seal
                    if foot_h > 0.0 {
                        let fy = sticker.y + sticker.h - 6.0 * u;
                        let rule_y = sticker.y + sticker.h - foot_h;
                        canvas.hairline_h(sx, rule_y, sw, Rgba(27, 24, 21, 42));
                        let seal_r = (5.5 * u).min(foot_h * 0.38);
                        let scx = sticker.x + sticker.w - seal_r - 6.0 * u;
                        let scy = rule_y + foot_h * 0.5;
                        if scx - seal_r > sx + 16.0 * u {
                            canvas.circle((scx, scy), seal_r, Rgba::hex(0xf4c44e));
                            canvas.outline(
                                Rect::new(scx - seal_r, scy - seal_r, seal_r * 2.0, seal_r * 2.0),
                                seal_r,
                                1.2,
                                Rgba::hex(0x9a6700),
                            );
                        }
                        let flbl = text.fit(
                            sys_label,
                            8.0 * u,
                            Face::MonoBold,
                            (sw - seal_r * 2.0 - 8.0 * u).max(16.0 * u),
                        );
                        text.draw(
                            canvas,
                            (sx, fy),
                            &flbl,
                            8.0 * u,
                            Face::MonoBold,
                            Rgba::hex(0x4a4339),
                        );
                    }
                }

                // Bottom molded cartridge insertion notch
                let arrow_y = sticker.y + sticker.h + (st_bot_margin * 0.45);
                if arrow_y + 3.0 * u <= card.y + card.h {
                    let aw = (14.0 * u).min(card.w * 0.16);
                    canvas.rounded(
                        Rect::new(card.x + (card.w - aw) * 0.5, arrow_y, aw, 3.0 * u),
                        1.5 * u,
                        if light { Rgba(27, 24, 21, 68) } else { Rgba(245, 239, 224, 62) },
                    );
                }
            }
            let _ = sys_logo;
            canvas.pop_clip();
            canvas.outline(card, cr, 1.0, c.high);
        }
        UiStyle::Folio => {
            // Swiss-typographic Criterion / Penguin Classics archival sleeve:
            // 7px system-color top folio band, left archival spine strip, hairline rules,
            // oversized left-aligned serif title, system accent rule, and footer crest.
            let sleeve_top = if light { Rgba::hex(0xf4f0e6) } else { Rgba::hex(0x181a20) };
            let sleeve_bot = if light { Rgba::hex(0xeae4d6) } else { Rgba::hex(0x121419) };
            let sleeve_ink = if light { Rgba::hex(0x1c1a17) } else { Rgba::hex(0xece8df) };
            let sleeve_dim = if light { Rgba::hex(0x5a554c) } else { Rgba::hex(0x969186) };
            let sleeve_rule = if light { Rgba(28, 26, 23, 42) } else { Rgba(236, 232, 223, 42) };
            let spine_tint = if light { Rgba(28, 26, 23, 14) } else { Rgba(0, 0, 0, 34) };
            let cr = r.min(7.0 * u);

            // Top system-color folio band with crisp rounded top corners (zero square bleed).
            let band_h = (if big { 8.0 } else { 6.0 } * u).min(card.h * 0.08).max(4.0);
            canvas.rounded(Rect::new(card.x, card.y, card.w, band_h + cr), cr, sys_col);
            let body_r = Rect::new(card.x, card.y + band_h, card.w, (card.h - band_h).max(0.0));
            canvas.rounded_grad_v(body_r, cr, sleeve_top, sleeve_bot);
            // Flatten top corners of the body right underneath the colored folio band.
            canvas.fill(Rect::new(card.x, card.y + band_h, card.w, cr.min(body_r.h)), sleeve_top);
            canvas.push_clip(card);

            // Left vertical archival spine strip.
            let spine_w = if card.w >= 110.0 * u { (16.0 * u).min(card.w * 0.13) } else { 0.0 };
            if spine_w > 0.0 {
                canvas.fill(
                    Rect::new(card.x, card.y + band_h, spine_w, (card.h - band_h).max(0.0)),
                    spine_tint,
                );
                canvas.hairline_v(
                    card.x + spine_w,
                    card.y + band_h,
                    (card.h - band_h).max(0.0),
                    sleeve_rule,
                );
            }

            let pad = (if big { 14.0 } else { 10.0 } * u).min(card.w * 0.08);
            let ix = card.x + spine_w + pad;
            let iy = card.y + band_h + pad;
            let iw = (card.x + card.w - pad - ix).max(0.0);
            let ih = (card.y + card.h - pad - iy).max(0.0);

            if iw >= 32.0 * u && ih >= 48.0 * u {
                // Top catalog header row (system code left, year/ARCHIVE right) + hairline rule.
                let hsz = (if big { 10.0 } else { 8.5 }) * u;
                let hdr_y = iy + hsz * 0.95;
                let rule_y = iy + hsz + 7.0 * u;
                let yr_s = year.map(|y| y.to_string()).unwrap_or_default();
                let yw = if yr_s.is_empty() { 0.0 } else { text.width(&yr_s, hsz, Face::Mono) };
                let code_room =
                    if yr_s.is_empty() { iw } else { (iw - yw - 8.0 * u).max(16.0 * u) };
                let cfit = text.fit(sys_code, hsz, Face::MonoBold, code_room);
                text.draw(canvas, (ix, hdr_y), &cfit, hsz, Face::MonoBold, sleeve_dim);
                if !yr_s.is_empty() && ix + iw - yw > ix + 18.0 * u {
                    text.draw(canvas, (ix + iw - yw, hdr_y), &yr_s, hsz, Face::Mono, sleeve_dim);
                }
                canvas.hairline_h(ix, rule_y, iw, sleeve_rule);

                // Footer zone reserved at the bottom (hairline + system label + framed crest).
                let foot_h =
                    if ih >= 110.0 * u { (if big { 34.0 } else { 28.0 }) * u } else { 0.0 };
                let foot_top = card.y + card.h - pad - foot_h;

                // Oversized left-aligned editorial serif title.
                let tsz = (if big { 24.0 } else { 15.0 } * u).min((iw * 0.16).max(11.5 * u));
                let title_top = rule_y + 10.0 * u;
                let title_lim = foot_top - 14.0 * u;
                let max_lines = if big { 3 } else { 4 };
                let lines = text.wrap(title, tsz, Face::SerifBold, iw, max_lines);
                let lh = tsz * 1.18;
                let mut ty = title_top + tsz * 0.85;
                let mut last_y = title_top;
                for line in lines {
                    if ty > title_lim {
                        break;
                    }
                    text.draw(canvas, (ix, ty), &line, tsz, Face::SerifBold, sleeve_ink);
                    last_y = ty;
                    ty += lh;
                }

                // Short Swiss system-color accent rule beneath the title.
                let rule2_y = (last_y + 9.0 * u).min(foot_top - 8.0 * u);
                if rule2_y > title_top {
                    canvas.fill(
                        Rect::new(ix, rule2_y, (24.0 * u).min(iw * 0.35), (2.0 * u).max(1.5)),
                        sys_col,
                    );
                }

                // Footer: hairline + system label + geometric crest badge.
                if foot_h > 0.0 {
                    canvas.hairline_h(ix, foot_top, iw, sleeve_rule);
                    let crest_sz = (if big { 24.0 } else { 20.0 } * u).min(foot_h - 6.0 * u);
                    let crest_r = Rect::new(
                        ix + iw - crest_sz,
                        foot_top + (foot_h - crest_sz) * 0.5 + 2.0 * u,
                        crest_sz,
                        crest_sz,
                    );
                    let msz = (if big { 10.0 } else { 8.5 }) * u;
                    let mfit = text.fit(
                        sys_label,
                        msz,
                        Face::Bold,
                        (crest_r.x - ix - 8.0 * u).max(16.0 * u),
                    );
                    text.draw(
                        canvas,
                        (ix, crest_r.y + crest_r.h * 0.5 + msz * 0.36),
                        &mfit,
                        msz,
                        Face::Bold,
                        sleeve_dim,
                    );
                    canvas.outline(crest_r, 3.0 * u, 1.0, sleeve_rule);
                    if let Some(logo) = sys_logo {
                        let isz = crest_sz * 0.72;
                        canvas.image(
                            Rect::new(
                                crest_r.x + (crest_r.w - isz) * 0.5,
                                crest_r.y + (crest_r.h - isz) * 0.5,
                                isz,
                                isz,
                            ),
                            logo,
                            0.9,
                        );
                    } else {
                        let csz = (crest_sz * 0.38).max(7.5 * u);
                        let cf = text.fit(sys_code, csz, Face::MonoBold, crest_r.w - 4.0);
                        text.draw_centred(
                            canvas,
                            (crest_r.x + crest_r.w * 0.5, crest_r.y + crest_r.h * 0.5 + csz * 0.36),
                            &cf,
                            csz,
                            Face::MonoBold,
                            sleeve_ink,
                        );
                    }
                }
            }
            canvas.pop_clip();
            canvas.outline(
                card,
                cr,
                1.0,
                if light { Rgba(25, 24, 22, 34) } else { Rgba(255, 255, 255, 26) },
            );
        }
        UiStyle::Forge01 => {
            // Engineered ROM PCB Blueprint card with chamfered corners, dot-grid & gold edge pins!
            let cut = (6.0 * u).min(card.h * 0.2);
            let pcb_bg = if light { Rgba::hex(0xf4f2ea) } else { Rgba::hex(0x11141a) };
            canvas.chamfered(card, cut, pcb_bg);
            canvas.push_clip(card);
            canvas.dot_grid(card, (10.0 * u).max(8.0), sys_col.alpha(if light { 26 } else { 32 }));

            // Top bus header bar
            let hdr_h = (if big { 24.0 } else { 18.0 }) * u;
            canvas.fill(
                Rect::new(card.x, card.y, card.w, hdr_h),
                sys_col.alpha(if light { 35 } else { 52 }),
            );
            let hsz = (if big { 11.0 } else { 9.5 }) * u;
            let bus = format!(
                "ROM // {sys_code}{}",
                year.map(|y| format!(" // {y}")).unwrap_or_default()
            );
            let bfit = text.fit(&bus, hsz, Face::MonoBold, (card.w - 18.0 * u).max(16.0));
            text.draw(
                canvas,
                (card.x + 10.0 * u, card.y + hdr_h * 0.72),
                &bfit,
                hsz,
                Face::MonoBold,
                sys_col,
            );

            let tsz = (if big { 24.0 } else { 14.5 }) * u;
            let lines = text.wrap(
                title,
                tsz,
                Face::MonoBold,
                (card.w - 20.0 * u).max(24.0),
                if big { 3 } else { 4 },
            );
            let lh = tsz * 1.24;
            let mut ty = card.y + card.h * 0.50 - (lines.len() as f32 * lh) * 0.5 + tsz * 0.85;
            for line in lines {
                text.draw(canvas, (card.x + 10.0 * u, ty), &line, tsz, Face::MonoBold, c.text);
                ty += lh;
            }

            // Gold PCB edge-connector pins along the bottom edge
            let pin_h = (if big { 10.0 } else { 7.0 }) * u;
            let pin_w = (if big { 5.0 } else { 4.0 }) * u;
            let pin_gap = (if big { 4.0 } else { 3.0 }) * u;
            let pin_y = card.y + card.h - pin_h - 4.0 * u;
            let gold = Rgba::hex(0xe5a93c).alpha(190);
            let mut px = card.x + 10.0 * u;
            let max_px = card.x + card.w - 10.0 * u - pin_w;
            while px <= max_px {
                canvas.fill(Rect::new(px, pin_y, pin_w, pin_h), gold);
                px += pin_w + pin_gap;
            }
            canvas.pop_clip();
            canvas.chamfered_outline(card, cut, 1.0, sys_col.alpha(160));
        }
    }
}

/// Draws a unified **Hero Artwork Header** (used in both Hero Showcase and Details panels):
///
/// 1. When a SteamGridDB **Hero** banner exists: full-bleed aspect-fill banner + smooth bottom
///    gradient scrim + composited transparent **Title Logo** (when available).
/// 2. When no Hero exists but **Box Art** exists: blurred ambient fill behind sharp framed cover.
/// 3. When no art exists at all: renders the active style's signature [`draw_no_art_card`].
///
/// Returns `true` when a transparent Title Logo was already rendered inside the Hero header (so
/// callers can avoid duplicating the plain text title right beneath it if desired).
#[allow(clippy::too_many_arguments)]
pub fn draw_hero_header(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    rect: Rect,
    hero: Option<&Image>,
    logo: Option<&Image>,
    box_art: Option<&Image>,
    blur: Option<&Image>,
    title: &str,
    sys_label: &str,
    sys_code: &str,
    year: Option<u16>,
    sys_logo: Option<&Image>,
    sys_col: Rgba,
    stage: Option<Stage>,
    theme: &Theme,
    u: f32,
) -> bool {
    let c = &theme.colours;
    let r = theme.cards.radius * u;
    let mut drew_logo = false;

    if let Some(hero_img) = hero {
        // Tier 1: Full-bleed widescreen SteamGridDB Hero + smooth rounded scrim + transparent Logo!
        canvas.rounded(rect, r, Rgba(8, 10, 16, 255));
        let under = crate::draw::UNDER_SHADES;
        canvas.image_rounded(rect.inset(under), r - under, hero_img, 1.0, true);
        canvas.rounded_grad_v(rect, r, Rgba(8, 10, 16, 0), Rgba(8, 10, 16, 225));
        if let Some(logo_img) = logo {
            let max_w = (rect.w * 0.56).min(360.0 * u);
            let max_h = (rect.h * 0.46).min(120.0 * u);
            let logo_box =
                Rect::new(rect.x + 18.0 * u, rect.y + rect.h - max_h - 16.0 * u, max_w, max_h);
            canvas.image_contain(logo_box, logo_img, 1.0);
            drew_logo = true;
        }
        if theme.style == UiStyle::Forge01 {
            canvas.chamfered_outline(rect, (6.0 * u).min(rect.h * 0.2), 1.0, sys_col.alpha(160));
        } else {
            canvas.outline(rect, r, 1.0, Rgba(255, 255, 255, 34));
        }
    } else if let Some(cover) = box_art {
        // Tier 2: Ambient blurred cover wash + crisp inset box art with soft drop shadow.
        canvas.rounded(rect, r, c.raised);
        if let Some(b) = blur {
            canvas.image_rounded(rect, r, b, 0.55, true);
            canvas.rounded_grad_v(
                rect,
                r,
                Rgba(c.background.0, c.background.1, c.background.2, 0),
                c.background.alpha(145),
            );
        } else {
            canvas.rounded_grad_v(rect, r, sys_col.alpha(42), c.panel.alpha(220));
        }
        let inset = rect.inset(10.0 * u);
        let shape = cover.shape().max(0.1);
        let (mut w, mut h) = (inset.w, inset.w / shape);
        if h > inset.h {
            (w, h) = (inset.h * shape, inset.h);
        }
        let place = Rect::new(inset.x + (inset.w - w) * 0.5, inset.y + (inset.h - h) * 0.5, w, h);
        if canvas.is_gpu() {
            canvas.shadow(place, 6.0 * u, 8.0 * u, 4.0 * u, Rgba(0, 0, 0, 120));
        }
        canvas.image_rounded(place, 6.0 * u, cover, 1.0, false);
        if let Some(logo_img) = logo {
            let lw = (rect.w * 0.34).min(180.0 * u);
            let lh = (rect.h * 0.32).min(72.0 * u);
            canvas.image_contain(
                Rect::new(rect.x + rect.w - lw - 12.0 * u, rect.y + rect.h - lh - 10.0 * u, lw, lh),
                logo_img,
                1.0,
            );
            drew_logo = true;
        }
        canvas.outline(rect, r, 1.0, c.high);
    } else {
        // Tier 3: Signature style-crafted No-Art Card.
        draw_no_art_card(
            canvas, text, rect, title, sys_label, sys_code, year, sys_logo, sys_col, theme, u, true,
        );
    }

    if let Some(st) = stage {
        draw_stage_badge(canvas, text, rect, st, theme, u);
    }
    drew_logo
}

/// Draws a Hero artwork banner inside `rect` (rounded to `radius`) with GPU-only smooth
/// debounced crossfade (`prev_hero -> hero`), arrival fade-in (`art_alpha`), and true per-pixel
/// smoothstep alpha feathering `fade = [left, right, top, bottom]` (`0.0..=1.0`).
///
/// Because feathering modulates the image's own alpha directly to `0.0`, frameless embeds melt
/// seamlessly into any ambient backdrop, gradient, or glass surface with zero hard edges or
/// scrim color mismatch.
///
/// Returns `true` when any hero image (incoming or outgoing) was drawn.
#[allow(clippy::too_many_arguments)]
pub fn draw_blended_hero(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    radius: f32,
    hero: Option<&Image>,
    prev_hero: Option<&Image>,
    anim: &crate::anim::HomeAnim,
    max_alpha: f32,
    fade: [f32; 4],
) -> bool {
    let gpu = canvas.is_gpu();
    let in_a = anim.hero_in_alpha(gpu);
    let out_a = anim.hero_out_alpha(gpu);
    let draw_prev = gpu && out_a > 0.01 && prev_hero.is_some();
    let draw_cur = hero.is_some() && in_a > 0.01;
    if !draw_prev && !draw_cur {
        return false;
    }
    if draw_prev && let Some(prev) = prev_hero {
        canvas.image_feathered(rect, radius, prev, max_alpha * out_a, true, fade);
    }
    if draw_cur && let Some(cur) = hero {
        let arrive = anim.art_alpha(cur.tex_id(), gpu);
        canvas.image_feathered(rect, radius, cur, max_alpha * in_a * arrive, true, fade);
    }
    true
}

/// Draws a transparent game `logo` inside `rect` (aspect-fitted, left-aligned) with GPU-only
/// debounced crossfade from `prev_logo` and arrival fade-in.
///
/// Returns `true` when any logo (incoming or outgoing) was drawn.
pub fn draw_fade_logo(
    canvas: &mut Canvas<'_>,
    rect: Rect,
    logo: Option<&Image>,
    prev_logo: Option<&Image>,
    anim: &crate::anim::HomeAnim,
    alpha_scale: f32,
) -> bool {
    let gpu = canvas.is_gpu();
    let in_a = anim.hero_in_alpha(gpu);
    let out_a = anim.hero_out_alpha(gpu);
    let mut drew = false;
    let draw_left = |canvas: &mut Canvas<'_>, img: &Image, a: f32| {
        if a <= 0.01 {
            return;
        }
        let shape = img.shape().max(0.2);
        let mut h = rect.h;
        let mut w = h * shape;
        if w > rect.w {
            w = rect.w;
            h = (w / shape).min(rect.h);
        }
        let place = Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, w, h);
        canvas.image(place, img, a);
    };
    if gpu
        && out_a > 0.01
        && let Some(prev) = prev_logo
    {
        draw_left(canvas, prev, alpha_scale * out_a);
        drew = true;
    }
    if in_a > 0.01
        && let Some(cur) = logo
    {
        let arrive = anim.art_alpha(cur.tex_id(), gpu);
        draw_left(canvas, cur, alpha_scale * in_a * arrive);
        drew = true;
    }
    drew
}

/// **Places buttons in as many rows as they need**, so that none is ever left out or drawn over
/// another: each of `widths`, from `at`, in rows no wider than `w`. Returns their places and the
/// height of the rows.
pub fn flow(widths: &[f32], at: (f32, f32), w: f32, h: f32, gap: f32) -> (Vec<Rect>, f32) {
    let (mut x, mut y) = at;
    let mut places = Vec::with_capacity(widths.len());
    for &width in widths {
        let width = width.min(w);
        if x > at.0 && x + width > at.0 + w + 0.5 {
            x = at.0;
            y += h + gap;
        }
        places.push(Rect::new(x, y, width, h));
        x += width + gap;
    }
    (places, if widths.is_empty() { 0.0 } else { y + h - at.1 })
}

/// Takes what `widths` are wider than `room` off them, off each as far as it is over its `least`.
pub fn squeeze(widths: &mut [f32], least: &[f32], room: f32) {
    let over = widths.iter().sum::<f32>() - room;
    let spare: f32 = widths.iter().zip(least).map(|(w, l)| (w - l).max(0.0)).sum();
    if over > 0.0 && spare > 0.0 {
        let part = (over / spare).min(1.0);
        widths.iter_mut().zip(least).for_each(|(w, l)| *w -= (*w - l).max(0.0) * part);
    }
}

/// Draws a compact 8-dot circular loading spinner centered at `center`.
///
/// Uses smooth continuous rotation on GPU canvases and snaps to 8 discrete octants in CPU mode
/// so software rendering stays crisp with minimal wake-ups.
pub fn draw_spinner(
    canvas: &mut Canvas<'_>,
    center: (f32, f32),
    radius: f32,
    elapsed_secs: f32,
    colour: Rgba,
) {
    const DOTS: usize = 8;
    let phase = if canvas.is_gpu() {
        elapsed_secs * 1.4
    } else {
        (elapsed_secs * 7.0).floor() / DOTS as f32
    };
    let dot_r = (radius * 0.22).max(1.8);
    for i in 0..DOTS {
        let frac = i as f32 / DOTS as f32;
        let angle = (frac + phase) * std::f32::consts::TAU;
        let cx = center.0 + angle.cos() * radius;
        let cy = center.1 + angle.sin() * radius;
        let alpha = ((0.18 + 0.82 * frac) * f32::from(colour.3)).round().clamp(0.0, 255.0) as u8;
        canvas.circle((cx, cy), dot_r, Rgba(colour.0, colour.1, colour.2, alpha));
    }
}

/// The buttons at the bottom of a dialog, which end at `bottom`: in one row with the first `left`
/// of them on the left and the others on the right, or else in rows that each are filled.
/// Returns their places and where they start.
pub fn dialog_buttons(
    widths: &[f32],
    left: usize,
    (x, w): (f32, f32),
    bottom: f32,
    h: f32,
    gap: f32,
) -> (Vec<Rect>, f32) {
    let (mut places, height) = flow(widths, (x, 0.0), w, h, gap);
    let top = bottom - height;
    let one_row = height <= h + 0.5;
    let mut from = 0;
    while from < places.len() {
        let row = places[from].y;
        let to = places[from..].iter().position(|r| r.y != row).map_or(places.len(), |n| from + n);
        let room = x + w - (places[to - 1].x + places[to - 1].w);
        if one_row {
            places[left.min(to)..to].iter_mut().for_each(|r| r.x += room);
        } else {
            let more = room / (to - from) as f32;
            for (i, r) in places[from..to].iter_mut().enumerate() {
                r.x += more * i as f32;
                r.w += more;
            }
        }
        from = to;
    }
    places.iter_mut().for_each(|r| r.y += top);
    (places, top)
}

/// The Selkies logo (`assets/third-party/selkies.svg`, from the Selkies project), shown where a
/// game is streamed through Selkies; rasterized once, on first display.
pub fn selkies_logo() -> Option<Arc<Image>> {
    static LOGO: OnceLock<Option<Arc<Image>>> = OnceLock::new();
    LOGO.get_or_init(|| rasterize_wordmark(include_str!("../assets/third-party/selkies.svg")))
        .clone()
}

/// Process-wide lazy cache of rasterized `<id>-text.svg` emulator wordmarks.
///
/// Each entry is rasterized at most once on first display (never at startup) via `resvg`,
/// preserving the original aspect ratio at 96px tall for crisp HiDPI rendering.
static WORDMARK_CACHE: [OnceLock<Option<Arc<Image>>>; EMULATOR_THEMES.len()] =
    [const { OnceLock::new() }; EMULATOR_THEMES.len()];

fn rasterize_wordmark(svg: &str) -> Option<Arc<Image>> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg.as_bytes(), &opt).ok()?;
    let size = tree.size();
    let th = 96u32;
    let tw =
        ((th as f32) * (size.width() / size.height().max(1.0))).round().clamp(96.0, 512.0) as u32;
    #[cfg(not(target_family = "wasm"))]
    {
        crate::controllers_view::rasterize_svg(svg.as_bytes(), tw, th).map(Arc::new)
    }
    #[cfg(target_family = "wasm")]
    {
        let mut pixmap = resvg::tiny_skia::Pixmap::new(tw, th)?;
        let sx = tw as f32 / size.width().max(1.0);
        let sy = th as f32 / size.height().max(1.0);
        let scale = sx.min(sy);
        let dx = (tw as f32 - size.width() * scale) * 0.5;
        let dy = (th as f32 - size.height() * scale) * 0.5;
        let ts = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(dx, dy);
        resvg::render(&tree, ts, &mut pixmap.as_mut());
        let mut rgba = pixmap.take();
        // Unpremultiply alpha for straight-alpha Image::new.
        for px in rgba.chunks_exact_mut(4) {
            let a = px[3];
            if a > 0 && a < 255 {
                let inv = 255.0 / f32::from(a);
                px[0] = (f32::from(px[0]) * inv).min(255.0) as u8;
                px[1] = (f32::from(px[1]) * inv).min(255.0) as u8;
                px[2] = (f32::from(px[2]) * inv).min(255.0) as u8;
            }
        }
        Some(Arc::new(Image::new(rgba, (tw, th))))
    }
}

/// Returns the lazily rasterized emulator text wordmark (`<id>-text.svg`) for an
/// [`EMULATOR_THEMES`] index.
#[must_use]
pub fn emulator_wordmark_at(index: usize) -> Option<Arc<Image>> {
    let slot = WORDMARK_CACHE.get(index)?;
    slot.get_or_init(|| rasterize_wordmark(EMULATOR_THEMES[index].svg)).clone()
}

/// Returns the lazily rasterized emulator text wordmark (`<id>-text.svg`) for a system folder
/// name (e.g. `"nes"`, `"snes"`, `"md"`, `"psx"`) or emulator id (`"nesemu"`, `"xbemu"`).
#[must_use]
pub fn emulator_wordmark_by_folder(folder_or_id: &str) -> Option<Arc<Image>> {
    let idx = EMULATOR_THEMES.iter().position(|p| {
        p.folder.eq_ignore_ascii_case(folder_or_id) || p.id.eq_ignore_ascii_case(folder_or_id)
    })?;
    emulator_wordmark_at(idx)
}

/// Draws an emulator text wordmark pill at `(x, y)` within `height` and `max_w`, preserving aspect
/// ratio and adding a crisp subtle rim so dark pills stay separated on dark themes.
///
/// Returns the rendered width in pixels (0.0 if `max_w` or `height` is too small).
pub fn draw_wordmark_badge(
    canvas: &mut Canvas<'_>,
    img: &Image,
    x: f32,
    y: f32,
    height: f32,
    max_w: f32,
) -> f32 {
    if height < 8.0 || max_w < 16.0 {
        return 0.0;
    }
    let shape = img.shape().clamp(1.2, 5.0);
    let mut w = height * shape;
    let mut h = height;
    if w > max_w {
        w = max_w;
        h = (w / shape).max(8.0);
    }
    let r = (h * 0.22).clamp(3.0, 8.0);
    let rect = Rect::new(x, y + (height - h) * 0.5, w, h);
    canvas.image_rounded(rect, r, img, 1.0, false);
    canvas.outline(rect, r, 1.0, Rgba(255, 255, 255, 34));
    w
}

/// Draws the bespoke geometric/letter emblem for one of the four UI styles (`DECK`, `KART`,
/// `FOLIO`, `FORGE-01`) inside `rect` using pure vector primitives (zero startup asset decode).
#[allow(clippy::too_many_arguments)]
pub fn draw_shell_logo(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    rect: Rect,
    style: UiStyle,
    accent: Rgba,
    surface: Rgba,
    ink: Rgba,
    u: f32,
) {
    let s = rect.w.min(rect.h).max(12.0);
    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let light = is_light(surface);
    match style {
        UiStyle::Deck => {
            // Sleek handheld deck silhouette: wide pill chassis, recessed visor screen, twin thumb
            // pads, and geometric "D" emblem.
            let w = rect.w.min(s * 1.38);
            let h = (w * 0.72).min(rect.h);
            let body = Rect::new(cx - w * 0.5, cy - h * 0.5, w, h);
            let rad = h * 0.34;
            canvas.rounded(body, rad, surface);
            canvas.outline(body, rad, (1.4 * u).max(1.0), accent);

            let pad_x = w * 0.19;
            let scr_w = (w - pad_x * 2.0).max(6.0);
            let scr_h = (h * 0.64).max(6.0);
            let scr = Rect::new(cx - scr_w * 0.5, cy - scr_h * 0.5, scr_w, scr_h);
            canvas.rounded(scr, (scr_h * 0.22).max(2.0), accent.alpha(if light { 34 } else { 44 }));
            canvas.outline(scr, (scr_h * 0.22).max(2.0), 1.0, accent.alpha(160));

            let dot_r = (h * 0.11).clamp(1.6, 4.0 * u);
            canvas.circle((body.x + pad_x * 0.54, cy), dot_r, ink.alpha(195));
            canvas.circle((body.x + body.w - pad_x * 0.54, cy), dot_r, accent);

            let fsz = (scr_h * 0.72).max(8.0);
            text.draw_centred(canvas, (cx, cy + fsz * 0.35), "D", fsz, Face::Bold, ink);
        }
        UiStyle::Kart => {
            // Retro game cartridge emblem: stepped grip ribs, bold accent label band with "K",
            // and 4 brass connector pins along the bottom edge.
            let w = (s * 0.96).min(rect.w);
            let h = (s * 1.02).min(rect.h);
            let body = Rect::new(cx - w * 0.5, cy - h * 0.5, w, h);
            let rad = (3.5 * u).min(w * 0.16);
            canvas.rounded(body, rad, surface);
            canvas.outline(body, rad, (1.4 * u).max(1.0), accent);

            // Top horizontal grip ribs.
            let rib_w = w * 0.56;
            let rib_h = (1.5 * u).max(1.0);
            canvas.fill(
                Rect::new(cx - rib_w * 0.5, body.y + h * 0.12, rib_w, rib_h),
                accent.alpha(145),
            );
            canvas.fill(
                Rect::new(cx - rib_w * 0.5, body.y + h * 0.21, rib_w, rib_h),
                accent.alpha(95),
            );

            // Center collector label band.
            let lbl = Rect::new(body.x + w * 0.14, body.y + h * 0.32, w * 0.72, h * 0.44);
            canvas.rounded(lbl, (2.0 * u).max(1.5), accent);
            let fsz = (lbl.h * 0.78).max(8.0);
            let on_acc = if is_light(accent) { Rgba::hex(0x111114) } else { Rgba::hex(0xfffaf0) };
            text.draw_centred(
                canvas,
                (lbl.x + lbl.w * 0.5, lbl.y + lbl.h * 0.5 + fsz * 0.35),
                "K",
                fsz,
                Face::MonoBold,
                on_acc,
            );

            // 4 golden edge-connector pins.
            let gold = kart_gold(surface);
            let pin_w = (w * 0.11).max(2.0);
            let pin_h = (h * 0.13).max(2.0);
            let pin_gap = (w * 0.06).max(1.0);
            let pins_w = pin_w * 4.0 + pin_gap * 3.0;
            let px0 = cx - pins_w * 0.5;
            let py = body.y + body.h - pin_h - 1.5;
            for i in 0..4 {
                canvas.fill(Rect::new(px0 + i as f32 * (pin_w + pin_gap), py, pin_w, pin_h), gold);
            }
        }
        UiStyle::Folio => {
            // Editorial archival folio frame: double-ruled gallery plaque, warm accent bookmark
            // notch on top-right, and centered serif "F" monogram.
            let w = (s * 0.94).min(rect.w);
            let h = (s * 1.04).min(rect.h);
            let body = Rect::new(cx - w * 0.5, cy - h * 0.5, w, h);
            let rad = (4.5 * u).min(w * 0.18);
            canvas.rounded(body, rad, surface);
            canvas.outline(body, rad, (1.4 * u).max(1.0), accent);

            let inner = body.inset((2.8 * u).max(2.0));
            canvas.outline(inner, (rad - 1.5).max(1.5), 1.0, accent.alpha(95));

            // Bookmark ribbon notch hanging from top-right.
            let bm_w = (w * 0.17).clamp(3.0, 6.0 * u);
            let bm_h = (h * 0.28).clamp(5.0, 10.0 * u);
            canvas.fill(
                Rect::new(body.x + body.w - bm_w - w * 0.16, body.y + 1.0, bm_w, bm_h),
                accent,
            );

            let fsz = (h * 0.58).max(9.0);
            text.draw_centred(canvas, (cx, cy + fsz * 0.35), "F", fsz, Face::SerifBold, accent);
        }
        UiStyle::Forge01 => {
            // Precision industrial telemetry casing: chamfered steel frame, bold corner bar,
            // monospace "01", and 3-segment LED status bar.
            let w = rect.w.min(s * 1.24);
            let h = (s * 0.96).min(rect.h);
            let body = Rect::new(cx - w * 0.5, cy - h * 0.5, w, h);
            let ch = (5.0 * u).min(h * 0.24);
            canvas.chamfered(body, ch, surface);
            canvas.chamfered_outline(body, ch, (1.4 * u).max(1.0), accent);

            // Top accent registration stripe.
            canvas.fill(
                Rect::new(
                    body.x + ch + 1.0,
                    body.y + 1.0,
                    (body.w - ch * 2.0 - 2.0).max(4.0),
                    (2.2 * u).max(1.5),
                ),
                accent,
            );

            let fsz = (h * 0.44).max(8.5);
            text.draw_centred(canvas, (cx, cy + fsz * 0.22), "01", fsz, Face::MonoBold, ink);

            // Miniature 3-segment LED telemetry bar along bottom.
            let bar_w = (body.w * 0.56).max(10.0);
            let bar_h = (2.6 * u).clamp(2.0, 3.5 * u);
            canvas.led_bar(
                Rect::new(
                    cx - bar_w * 0.5,
                    body.y + body.h - bar_h - (3.5 * u).max(2.5),
                    bar_w,
                    bar_h,
                ),
                2,
                3,
                accent,
                ink.alpha(60),
                (1.5 * u).max(1.0),
            );
        }
    }
}

/// Paints soft background-matched fade gradients along borderless scroll edges of `clip` for
/// floating-item shells (DECK, FOLIO) so scrolling items dissolve cleanly instead of hitting a
/// hard scissor cutoff. `edges` specifies `[left, top, right, bottom]` fade depths in pixels.
///
/// Outer edges are snapped outside the integer scissor bounds with a 2px solid anchor before the
/// gradient ramp so fractional coordinates and pixel-center sampling can never leak a 1px sliver
/// of scrolled content past the fade.
pub(crate) fn draw_scroll_edge_fade(
    canvas: &mut Canvas<'_>,
    clip: Rect,
    bg: Rgba,
    edges: [f32; 4],
) {
    let [left, top, right, bottom] = edges;
    let solid = bg.alpha(255);
    let clear = bg.alpha(0);
    let x0 = clip.x.floor() - 1.0;
    let y0 = clip.y.floor() - 1.0;
    let x1 = (clip.x + clip.w).ceil() + 1.0;
    let y1 = (clip.y + clip.h).ceil() + 1.0;
    let cw = (x1 - x0).max(0.0);
    let ch = (y1 - y0).max(0.0);
    if top > 0.5 && clip.h > 4.0 {
        let h = top.min(clip.h * 0.45);
        canvas.fill(Rect::new(x0, y0, cw, 2.0), solid);
        canvas.rounded_grad_v(Rect::new(x0, y0 + 2.0, cw, h), 0.0, solid, clear);
    }
    if bottom > 0.5 && clip.h > 4.0 {
        let h = bottom.min(clip.h * 0.45);
        canvas.rounded_grad_v(Rect::new(x0, y1 - 2.0 - h, cw, h), 0.0, clear, solid);
        canvas.fill(Rect::new(x0, y1 - 2.0, cw, 2.0), solid);
    }
    if left > 0.5 && clip.w > 4.0 {
        let w = left.min(clip.w * 0.35);
        canvas.fill(Rect::new(x0, y0, 2.0, ch), solid);
        canvas.rounded_grad_h(Rect::new(x0 + 2.0, y0, w, ch), 0.0, solid, clear);
    }
    if right > 0.5 && clip.w > 4.0 {
        let w = right.min(clip.w * 0.35);
        canvas.rounded_grad_h(Rect::new(x1 - 2.0 - w, y0, w, ch), 0.0, clear, solid);
        canvas.fill(Rect::new(x1 - 2.0, y0, 2.0, ch), solid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_take_more_rows_and_are_never_left_out() {
        let widths = [148.0, 134.0, 98.0, 118.0];
        for w in [120.0, 200.0, 300.0, 400.0, 528.0, 716.0] {
            let (places, top) = dialog_buttons(&widths, 2, (10.0, w), 500.0, 36.0, 10.0);
            assert_eq!(places.len(), widths.len());
            for (i, a) in places.iter().enumerate() {
                assert!(a.x >= 9.9 && a.x + a.w <= 10.0 + w + 0.1, "{w}: outside: {a:?}");
                assert!(a.y >= top && a.y + a.h <= 500.1, "{w}: {a:?}");
                for b in &places[i + 1..] {
                    let apart = a.x + a.w <= b.x + 0.1 || b.x + b.w <= a.x + 0.1 || a.y != b.y;
                    assert!(apart, "{w}: {a:?} is over {b:?}");
                }
            }
        }
        // With room for all of them, the last ones are on the right.
        let (wide, _) = dialog_buttons(&widths, 2, (0.0, 716.0), 500.0, 36.0, 10.0);
        assert_eq!((wide[0].x, wide[3].x + wide[3].w), (0.0, 716.0));
    }

    #[test]
    fn all_four_shell_logos_and_all_21_emulator_wordmarks_render() {
        let mut pixels = vec![0u8; 256 * 128 * 4];
        let mut text = Text::new();
        {
            let mut canvas = Canvas::new(&mut pixels, (256, 128));
            canvas.clear(Rgba::hex(0x0d1422));
            for (i, &style) in UiStyle::ALL.iter().enumerate() {
                let r = Rect::new(8.0 + i as f32 * 56.0, 12.0, 44.0, 34.0);
                draw_shell_logo(
                    &mut canvas,
                    &mut text,
                    r,
                    style,
                    style.swatch(),
                    Rgba::hex(0x182236),
                    Rgba::hex(0xf4f7fb),
                    1.0,
                );
            }
            for (idx, pal) in EMULATOR_THEMES.iter().enumerate() {
                let first = emulator_wordmark_at(idx)
                    .unwrap_or_else(|| panic!("wordmark missing for {}", pal.id));
                let second = emulator_wordmark_by_folder(pal.folder)
                    .unwrap_or_else(|| panic!("wordmark folder lookup failed for {}", pal.folder));
                assert!(
                    Arc::ptr_eq(&first, &second),
                    "wordmark cache must reuse Arc for {}",
                    pal.id
                );
                assert!(first.shape() > 1.5, "wordmark {} should be landscape", pal.id);
                let drawn = draw_wordmark_badge(&mut canvas, &first, 8.0, 64.0, 26.0, 110.0);
                assert!(drawn > 20.0, "wordmark {} should draw nonzero width", pal.id);
            }
        }
        assert!(pixels.chunks(4).any(|p| p[0] > 80 || p[1] > 80 || p[2] > 80));
    }
}
