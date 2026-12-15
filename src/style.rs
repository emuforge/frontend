//! **Multi-shell visual craft**: renders shared UI surfaces, hybrid ambient Hero backdrops,
//! Hero + transparent Logo headers, compatibility indicators, focus rings, and signature no-art
//! game cards across all four switchable [`UiStyle`] shells (`DECK`, `KART`, `FOLIO`, `FORGE-01`).

use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::meta::Stage;
use crate::theme::{Theme, UiStyle};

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
                canvas.fill_grad_v(
                    Rect::new(area.x, area.y, area.w, 120.0 * u),
                    system_col.alpha(if light { 14 } else { 20 }),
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

    // Crisp native-resolution overlays (1px dot matrix / 2px top voltage bar).
    match theme.style {
        UiStyle::Kart => {
            canvas.fill(Rect::new(area.x, area.y, area.w, (2.0 * u).max(2.0)), c.accent);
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
            canvas.rounded(rect, r, fill);
            canvas.outline(rect, r, 1.0, c.high);
            if elevated {
                // Crisp top milled highlight edge.
                canvas.hairline_h(
                    rect.x + r,
                    rect.y + 1.0,
                    (rect.w - r * 2.0).max(0.0),
                    if light { Rgba(255, 255, 255, 170) } else { Rgba(255, 255, 255, 28) },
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
            canvas.outline(rect, radius, (2.0 * u).max(1.5), accent);
            // Crisp hardware LED indicator pip at top-left edge.
            let pip =
                Rect::new(rect.x + 8.0 * u, rect.y + 1.0, (20.0 * u).min(rect.w * 0.3), 3.0 * u);
            canvas.rounded(pip, 1.5 * u, accent);
        }
        UiStyle::Folio => {
            // Double-ring 10-foot editorial focus indicator (inner ground separator + outer brass ring).
            canvas.outline(rect, radius, (2.0 * u).max(1.5), theme.colours.background);
            let outer = Rect::new(
                rect.x - 2.0 * u,
                rect.y - 2.0 * u,
                rect.w + 4.0 * u,
                rect.h + 4.0 * u,
            );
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
    } else {
        if primary && theme.style == UiStyle::Deck {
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
    if let Some(ic) = icon {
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
            let sz = 10.5 * u;
            let upper = words.to_ascii_uppercase();
            let w = text.width(&upper, sz, Face::MonoBold) + 18.0 * u;
            let h = 19.0 * u;
            let r =
                Rect::new(card.x + pad, card.y + card.h - h - pad, w.min(card.w - pad * 2.0), h);
            canvas.rounded(r, 3.0 * u, Rgba(12, 13, 16, 225));
            canvas.fill(Rect::new(r.x, r.y, 3.0 * u, r.h), col);
            canvas.outline(r, 3.0 * u, 1.0, Rgba(255, 255, 255, 36));
            let fit = text.fit(&upper, sz, Face::MonoBold, (r.w - 12.0 * u).max(8.0));
            text.draw(
                canvas,
                (r.x + 8.0 * u, r.y + r.h * 0.5 + sz * 0.36),
                &fit,
                sz,
                Face::MonoBold,
                Rgba::hex(0xf0f2f5),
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
            let clip = canvas.clip_rect();
            let vis_w = (clip.x + clip.w - card.x).min(card.w).max(0.0);
            let vis_bottom = (clip.y + clip.h).min(card.y + card.h);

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

            let text_room = (vis_w - pad_x * 2.0).max(0.0);
            let draw_x = card.x + pad_x;
            // Only paint text inside the visible portion of the clip so peeking cards never clip.
            if text_room >= 24.0 * u && draw_x >= clip.x - 1.0 {
                // System · Year uppercase eyebrow.
                let badge = format!(
                    "{}{}",
                    sys_label.to_ascii_uppercase(),
                    year.map(|y| format!("  ·  {y}")).unwrap_or_default()
                );
                let bsz = (if big { 11.5 } else { 9.8 }) * u;
                let badge_y = card.y + 34.0 * u;
                if badge_y - bsz >= clip.y && badge_y + bsz * 0.3 <= vis_bottom {
                    let bfit = text.fit(&badge, bsz, Face::Bold, text_room);
                    text.draw(
                        canvas,
                        (draw_x, badge_y),
                        &bfit,
                        bsz,
                        Face::Bold,
                        Rgba::hex(0xffffff).alpha(215),
                    );
                }

                // Bold left-aligned hero display title.
                let tsz = (if big { 26.0 } else { 16.5 }) * u;
                let lines = text.wrap(
                    title,
                    tsz,
                    Face::Bold,
                    text_room,
                    if big { 3 } else { 4 },
                );
                let lh = tsz * 1.16;
                let mut ty = card.y + 52.0 * u + tsz * 0.72;
                let ink = Rgba::hex(0xffffff);
                let max_ty = (card.y + card.h - 54.0 * u).min(vis_bottom - tsz * 0.35);
                for line in lines {
                    if ty > max_ty {
                        break;
                    }
                    if ty - tsz * 0.85 >= clip.y {
                        text.draw(canvas, (draw_x, ty), &line, tsz, Face::Bold, ink);
                    }
                    ty += lh;
                }

                // Compact UNSCRAPED ROM pill above bottom edge (leaves room for DECK's system chip).
                if card.h >= 120.0 * u && text_room >= 60.0 * u {
                    let pill_lbl = "UNSCRAPED ROM";
                    let psz = (if big { 10.0 } else { 8.5 }) * u;
                    let pw = (text.width(pill_lbl, psz, Face::MonoBold) + 14.0 * u).min(text_room);
                    let ph = 18.0 * u;
                    let pr = Rect::new(draw_x, card.y + card.h - ph - 32.0 * u, pw, ph);
                    if pr.y >= clip.y && pr.y + pr.h <= vis_bottom {
                        canvas.rounded(pr, 5.0 * u, Rgba(0, 0, 0, 96));
                        canvas.outline(pr, 5.0 * u, 1.0, Rgba(255, 255, 255, 68));
                        let pfit =
                            text.fit(pill_lbl, psz, Face::MonoBold, (pw - 8.0 * u).max(12.0));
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
            }
            let _ = sys_code;
            canvas.pop_clip();
            canvas.outline(card, r, 1.0, sys_col.alpha(128));
        }
        UiStyle::Kart => {
            // Physical Japanese cartridge / cassette shell with embossed top grip ridges & spec label.
            let shell = if light { c.raised } else { c.panel.lighten(0.05) };
            canvas.rounded(card, r, shell);
            canvas.outline(card, r, 1.0, c.high);
            // Top cartridge grip grooves
            let groove_y = card.y + 7.0 * u;
            let groove_col = if light { Rgba(0, 0, 0, 28) } else { Rgba(255, 255, 255, 22) };
            for i in 0..3 {
                canvas.fill(
                    Rect::new(
                        card.x + 12.0 * u,
                        groove_y + i as f32 * 4.0 * u,
                        (card.w - 24.0 * u).max(12.0),
                        1.5,
                    ),
                    groove_col,
                );
            }
            // Recessed physical sticker label
            let sticker = Rect::new(
                card.x + 10.0 * u,
                card.y + 22.0 * u,
                (card.w - 20.0 * u).max(20.0),
                (card.h - 32.0 * u).max(24.0),
            );
            canvas.rounded(sticker, 4.0 * u, c.background);
            canvas.fill(Rect::new(sticker.x, sticker.y, sticker.w, (4.0 * u).max(3.0)), sys_col);
            canvas.outline(sticker, 4.0 * u, 1.0, c.high);

            let spec = format!(
                "{sys_code} // {}",
                year.map(|y| y.to_string()).unwrap_or_else(|| sys_label.to_ascii_uppercase())
            );
            let ssz = (if big { 11.5 } else { 9.5 }) * u;
            let spec_fit = text.fit(&spec, ssz, Face::MonoBold, (sticker.w - 16.0 * u).max(16.0));
            text.draw(
                canvas,
                (sticker.x + 8.0 * u, sticker.y + 19.0 * u),
                &spec_fit,
                ssz,
                Face::MonoBold,
                c.dim,
            );

            let tsz = (if big { 24.0 } else { 15.0 }) * u;
            let lines = text.wrap(
                title,
                tsz,
                Face::Bold,
                (sticker.w - 16.0 * u).max(24.0),
                if big { 3 } else { 4 },
            );
            let lh = tsz * 1.22;
            let mut ty =
                sticker.y + sticker.h * 0.52 - (lines.len() as f32 * lh) * 0.5 + tsz * 0.85;
            for line in lines {
                text.draw(canvas, (sticker.x + 8.0 * u, ty), &line, tsz, Face::Bold, c.text);
                ty += lh;
            }
            if let Some(logo) = sys_logo {
                let sz = (if big { 28.0 } else { 20.0 }) * u;
                canvas.image(
                    Rect::new(
                        sticker.x + sticker.w - sz - 8.0 * u,
                        sticker.y + sticker.h - sz - 8.0 * u,
                        sz,
                        sz,
                    ),
                    logo,
                    0.9,
                );
            }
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
            canvas.fill(
                Rect::new(card.x, card.y + band_h, card.w, cr.min(body_r.h)),
                sleeve_top,
            );
            canvas.push_clip(card);
            let clip = canvas.clip_rect();
            let vis_right = (clip.x + clip.w).min(card.x + card.w);
            let vis_bottom = (clip.y + clip.h).min(card.y + card.h);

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
            let iw = (vis_right - pad - ix).max(0.0);
            let ih = (card.y + card.h - pad - iy).max(0.0);

            if iw >= 32.0 * u && ih >= 48.0 * u && ix >= clip.x - 1.0 {
                // Top catalog header row (system code left, year/ARCHIVE right) + hairline rule.
                let hsz = (if big { 10.0 } else { 8.5 }) * u;
                let hdr_y = iy + hsz * 0.95;
                let rule_y = iy + hsz + 7.0 * u;
                if hdr_y - hsz >= clip.y && rule_y <= vis_bottom {
                    let yr_s = year.map(|y| y.to_string()).unwrap_or_default();
                    let yw = if yr_s.is_empty() { 0.0 } else { text.width(&yr_s, hsz, Face::Mono) };
                    let code_room = if yr_s.is_empty() {
                        iw
                    } else {
                        (iw - yw - 8.0 * u).max(16.0 * u)
                    };
                    let cfit = text.fit(sys_code, hsz, Face::MonoBold, code_room);
                    text.draw(canvas, (ix, hdr_y), &cfit, hsz, Face::MonoBold, sleeve_dim);
                    if !yr_s.is_empty() && ix + iw - yw > ix + 18.0 * u {
                        text.draw(canvas, (ix + iw - yw, hdr_y), &yr_s, hsz, Face::Mono, sleeve_dim);
                    }
                    canvas.hairline_h(ix, rule_y, iw, sleeve_rule);
                }

                // Footer zone reserved at the bottom (hairline + system label + framed crest).
                let foot_h = if ih >= 110.0 * u { (if big { 34.0 } else { 28.0 }) * u } else { 0.0 };
                let foot_top = card.y + card.h - pad - foot_h;

                // Oversized left-aligned editorial serif title.
                let tsz = (if big { 24.0 } else { 15.0 } * u).min((iw * 0.16).max(11.5 * u));
                let title_top = rule_y + 10.0 * u;
                let title_lim = (foot_top - 14.0 * u).min(vis_bottom - tsz * 0.35);
                let max_lines = if big { 3 } else { 4 };
                let lines = text.wrap(title, tsz, Face::SerifBold, iw, max_lines);
                let lh = tsz * 1.18;
                let mut ty = title_top + tsz * 0.85;
                let mut last_y = title_top;
                for line in lines {
                    if ty > title_lim {
                        break;
                    }
                    if ty - tsz * 0.85 >= clip.y {
                        text.draw(canvas, (ix, ty), &line, tsz, Face::SerifBold, sleeve_ink);
                        last_y = ty;
                    }
                    ty += lh;
                }

                // Short Swiss system-color accent rule beneath the title.
                let rule2_y = (last_y + 9.0 * u).min(foot_top - 8.0 * u);
                if rule2_y >= clip.y && rule2_y + 2.5 * u <= vis_bottom && rule2_y > title_top {
                    canvas.fill(
                        Rect::new(ix, rule2_y, (24.0 * u).min(iw * 0.35), (2.0 * u).max(1.5)),
                        sys_col,
                    );
                }

                // Footer: hairline + system label + geometric crest badge.
                if foot_h > 0.0 && foot_top >= clip.y && foot_top + foot_h <= vis_bottom {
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
        canvas.image_rounded(rect, r, hero_img, 1.0, true);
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
        canvas.shadow(place, 6.0 * u, 8.0 * u, 4.0 * u, Rgba(0, 0, 0, 120));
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
