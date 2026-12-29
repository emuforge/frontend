//! **DECK: Big Picture & Handheld Flow** (default landing shell).
//!
//! Spatial rhythm matching `deck-big-picture.html`:
//! - **Floating translucent top pill bar** (clickable brand capsule opening Quick Menu, unified
//!   `[LB] ... [RB]` system rail, and right utility pills for Search, View Switcher,
//!   Settings, and Fullscreen) over the open atmospheric canvas.
//! - **Four dedicated DECK views**:
//!   1. **Carousel** (`Layout::Showcase`): open full-bleed Hero stage + portrait cover carousel.
//!   2. **Hero Banner** (`Layout::Compact`): framed rounded widescreen Hero Banner card + 16:9
//!      widescreen Hero strip.
//!   3. **Big Grid** (`Layout::Tiles`): compact Hero stage header + multi-column portrait grid.
//!   4. **Couch List** (`Layout::List`): compact Hero stage header + full-width single-column
//!      spacious rows with inline Play buttons.
//! - **GPU-only animations**: smooth focused-card mini-zoom & lift, horizontal carousel glide,
//!   Hero artwork crossfades, and subtle entrance fades (all snapped cleanly on CPU fallback).
//! - **Floating centered clickable glass bottom prompt capsule** (`(A) Play  (X) Versions & Core
//!   (Y) Search  [Select] View  [Start] Menu`).

use crate::SYSTEMS;
use crate::anim::{fade_alpha, scale_rect};
use crate::draw::{Canvas, Face, Rect, Rgba};
use crate::home::{DeckNav, FocusZone, Hit, Home, Layout, TabKind, ago, short_system_code};
use crate::icons::ui;

use crate::meta_ui::{self, ArtHit, EditHit, ResearchHit};
use crate::mobile::FrameMetrics;
use forge_app::ui_inspect::UiRegionKind;

use super::{
    draw_contained_cover_alpha, draw_csd_if_windowed, draw_empty_or_no_match, draw_search_results,
    draw_top_strips_after, push_clipped_hit, reserve_top_strips, tab_info,
};

/// How the DECK Hero Stage is presented for the active view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeroMode {
    /// Open borderless full-bleed Hero stage (Carousel view).
    Full,
    /// Framed rounded widescreen Hero Banner card (Hero Banner view).
    Banner,
    /// Compact Hero header without description or stats card (Big Grid & Couch List views).
    Compact,
}

/// DECK-specific display label for each [`Layout`] slot.
#[must_use]
pub(crate) fn deck_view_label(layout: Layout) -> &'static str {
    use crate::i18n::t;
    match layout {
        Layout::Showcase => t("layouts.carousel"),
        Layout::Compact => t("layouts.showcase"),
        Layout::Tiles => t("layouts.big_grid"),
        Layout::List => t("layouts.couch_list"),
    }
}

/// Renders the complete DECK desktop shell and returns the full-window overlay bounding rect.
pub fn draw(home: &mut Home, canvas: &mut Canvas<'_>, u: f32) -> Rect {
    let size = canvas.size();
    let top_h = 66.0 * u;
    let bottom_pad = 58.0 * u;
    home.deck_nav = DeckNav::default();

    let mut content = Rect::new(0.0, top_h, size.0, (size.1 - top_h - bottom_pad).max(140.0 * u));
    let strips = reserve_top_strips(home, &mut content, u);

    if !draw_empty_or_no_match(home, canvas, content, u) {
        if home.search.keys.is_some() {
            draw_search_results(home, canvas, content, u);
        } else {
            match home.layout {
                Layout::Showcase => draw_deck_carousel_view(home, canvas, content, u),
                Layout::Compact => draw_deck_hero_banner_view(home, canvas, content, u),
                Layout::Tiles => draw_deck_grid_view(home, canvas, content, u),
                Layout::List => draw_deck_couch_list_view(home, canvas, content, u),
            }
        }
    }

    // Draw quota bar, search bar, and gamepad OSK ON TOP of Hero backdrops and cards!
    draw_top_strips_after(home, canvas, strips, u);

    // 1. Floating translucent pill header bar drawn ON TOP of the full-bleed Hero stage!
    let top_bar = Rect::new(0.0, 0.0, size.0, top_h);
    canvas.push_region(UiRegionKind::TopBar, "deck_top_bar", "DECK Top Bar", top_bar);
    draw_floating_topbar(home, canvas, top_bar, u);

    // 2. Floating centered clickable glass bottom prompt capsule!
    draw_floating_prompt_capsule(home, canvas, size, u);

    Rect::new(0.0, 0.0, size.0, size.1)
}

fn draw_floating_topbar(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let glass = if light { Rgba(255, 255, 255, 232) } else { Rgba(13, 20, 34, 224) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 36) };

    home.hits.push((bar, Hit::TitleBarDrag));

    let pad_x = 22.0 * u;
    let pill_h = 40.0 * u;
    let py = bar.y + (bar.h - pill_h) * 0.5;
    let cy = py + pill_h * 0.5;
    let baseline = cy + 4.8 * u;

    // Left clickable Brand pill (`[icon] emuforge`) -> opens DECK Quick Menu drawer!
    let brand_w = 140.0 * u;
    let brand_r = Rect::new(pad_x, py, brand_w, pill_h);
    let brand_foc = home.focus == FocusZone::TopBar(5);
    if canvas.is_gpu() {
        canvas.shadow(brand_r, pill_h * 0.5, 8.0 * u, 3.0 * u, Rgba(0, 0, 0, 50));
    }
    canvas.rounded(brand_r, pill_h * 0.5, if brand_foc { c.accent.alpha(42) } else { glass });
    if brand_foc {
        crate::style::draw_focus_ring(canvas, brand_r, pill_h * 0.5, c.accent, &theme, u);
    } else {
        canvas.outline(brand_r, pill_h * 0.5, 1.0, border);
    }
    let mut bx = brand_r.x + 8.0 * u;
    if let Some(ic) = &home.logos.icon {
        let isz = 26.0 * u;
        canvas.image_rounded(Rect::new(bx, cy - isz * 0.5, isz, isz), 7.0 * u, ic, 1.0, false);
        bx += isz + 8.0 * u;
        let ew = home.text.draw(canvas, (bx, baseline), "emu", 15.5 * u, Face::Bold, c.text);
        home.text.draw(canvas, (bx + ew, baseline), "forge", 15.5 * u, Face::Bold, c.accent);
    } else if let Some(name) = &home.logos.name {
        let lh = 22.0 * u;
        let lw = (lh * name.shape()).min(brand_w - 22.0 * u);
        canvas.image(
            Rect::new(brand_r.x + (brand_r.w - lw) * 0.5, cy - lh * 0.5, lw, lh),
            name,
            1.0,
        );
    } else {
        home.text.draw_centred(
            canvas,
            (brand_r.x + brand_r.w * 0.5, baseline),
            "emuforge",
            16.5 * u,
            Face::Bold,
            c.text,
        );
    }
    // The room's games menu only switches the game: no quick menu, settings or window here.
    if !home.picker_hides(Hit::StartMenu) {
        home.hits.push((brand_r, Hit::StartMenu));
    }

    // Far-right CSD window buttons (when windowed desktop)
    let mut right = draw_csd_if_windowed(home, canvas, bar, u);

    let circle_w = pill_h;
    let draw_circle_pill = |home: &mut Home,
                            canvas: &mut Canvas<'_>,
                            right: &mut f32,
                            icon: &str,
                            hit: Hit,
                            lit: bool,
                            focus_idx: usize| {
        let r = Rect::new(*right - circle_w, py, circle_w, pill_h);
        let focused = home.focus == FocusZone::TopBar(focus_idx);
        canvas.rounded(r, pill_h * 0.5, if lit || focused { c.accent } else { glass });
        if focused {
            if canvas.is_gpu() {
                canvas.glow_outline(r, pill_h * 0.5, 2.0 * u, c.text);
            } else {
                canvas.outline(r, pill_h * 0.5, 2.0 * u, c.text);
            }
        } else {
            canvas.outline(r, pill_h * 0.5, 1.0, if lit { c.accent } else { border });
        }
        home.text.draw_centred(
            canvas,
            (r.x + r.w * 0.5, baseline),
            icon,
            16.5 * u,
            Face::Icons,
            if lit || focused { c.on_accent } else { c.text },
        );
        home.hits.push((r, hit));
        *right = r.x - 8.0 * u;
    };

    // Fullscreen & Settings circular pills
    let fs_icon = if home.is_fullscreen { ui::EXIT_FULLSCREEN } else { ui::FULLSCREEN };
    if !home.picker_hides(Hit::FullscreenToggle) {
        draw_circle_pill(
            home,
            canvas,
            &mut right,
            fs_icon,
            Hit::FullscreenToggle,
            home.is_fullscreen,
            3,
        );
    }
    if !home.picker_hides(Hit::Settings) {
        draw_circle_pill(home, canvas, &mut right, ui::GEAR, Hit::Settings, false, 2);
    }

    // Labeled View Switcher pill (`Carousel` / `Hero Banner` / `Big Grid` / `Couch List`)
    let view_lbl = deck_view_label(home.layout);
    let vw = home.text.width(view_lbl, 13.0 * u, Face::Bold) + 42.0 * u;
    let view_r = Rect::new(right - vw, py, vw, pill_h);
    let view_foc = home.focus == FocusZone::TopBar(1);
    canvas.rounded(view_r, pill_h * 0.5, if view_foc { c.accent } else { glass });
    if view_foc {
        if canvas.is_gpu() {
            canvas.glow_outline(view_r, pill_h * 0.5, 2.0 * u, c.text);
        } else {
            canvas.outline(view_r, pill_h * 0.5, 2.0 * u, c.text);
        }
    } else {
        canvas.outline(view_r, pill_h * 0.5, 1.0, border);
    }
    let vfg = if view_foc { c.on_accent } else { c.text };
    home.text.draw(
        canvas,
        (view_r.x + 13.0 * u, baseline),
        home.layout.icon(),
        14.5 * u,
        Face::Icons,
        vfg,
    );
    home.text.draw(canvas, (view_r.x + 32.0 * u, baseline), view_lbl, 13.0 * u, Face::Bold, vfg);
    home.hits.push((view_r, Hit::ViewCycle));
    right = view_r.x - 8.0 * u;

    // Search circular pill
    draw_circle_pill(home, canvas, &mut right, ui::SEARCH, Hit::Search, home.search.open, 0);
    let right = crate::live_rooms::draw_light(home, canvas, right, cy, pill_h, u);

    // Center unified floating System Capsule Rail: [ LB | Favs | All | NES | SNES | ... | RB ]
    let rail_x = brand_r.x + brand_r.w + 14.0 * u;
    let rail_w = (right - rail_x - 8.0 * u).max(160.0 * u);
    let rail = Rect::new(rail_x, py, rail_w, pill_h);
    canvas.push_region(UiRegionKind::TabStrip, "deck_tabs", "System Capsules", rail);
    if canvas.is_gpu() {
        canvas.shadow(rail, pill_h * 0.5, 10.0 * u, 3.0 * u, Rgba(0, 0, 0, 55));
    }
    canvas.rounded(rail, pill_h * 0.5, glass);
    canvas.outline(rail, pill_h * 0.5, 1.0, border);

    let bumper_w = 32.0 * u;
    let bumper_h = 24.0 * u;
    let bumper_y = rail.y + (rail.h - bumper_h) * 0.5;
    let bumper_pad = 10.0 * u;
    let lb_r = Rect::new(rail.x + bumper_pad, bumper_y, bumper_w, bumper_h);
    let rb_r = Rect::new(rail.x + rail.w - bumper_w - bumper_pad, bumper_y, bumper_w, bumper_h);
    for (br, lbl, delta) in [(lb_r, "LB", -1isize), (rb_r, "RB", 1isize)] {
        canvas.rounded(br, bumper_h * 0.5, c.raised.alpha(180));
        canvas.outline(br, bumper_h * 0.5, 1.0, border);
        home.text.draw_centred(
            canvas,
            (br.x + br.w * 0.5, bumper_y + bumper_h * 0.5 + 3.8 * u),
            lbl,
            10.5 * u,
            Face::MonoBold,
            c.dim,
        );
        home.hits.push((br, Hit::TabStep(delta)));
    }

    let inner = Rect::new(
        lb_r.x + lb_r.w + 8.0 * u,
        rail.y + 3.0 * u,
        (rb_r.x - (lb_r.x + lb_r.w) - 16.0 * u).max(40.0),
        rail.h - 6.0 * u,
    );
    draw_system_pills_inside(home, canvas, inner, u, false);
}

/// A way to play beside PLAY (Stream, Co-op), in the accent's colour.
#[allow(clippy::too_many_arguments)]
fn draw_launch_pill(
    canvas: &mut Canvas<'_>,
    text: &mut crate::draw::Text,
    r: Rect,
    label: &str,
    size: f32,
    focused: bool,
    theme: &crate::theme::Theme,
    u: f32,
) {
    let c = crate::style::launch_theme(theme).colours;
    canvas.rounded(r, r.h * 0.5, c.raised);
    if focused {
        crate::style::draw_focus_ring(canvas, r, r.h * 0.5, c.accent, theme, u);
    } else {
        canvas.outline(r, r.h * 0.5, 1.4, c.high);
    }
    let at = (r.x + r.w * 0.5, r.y + r.h * 0.5 + size * 0.36);
    text.draw_centred(canvas, at, label, size, Face::Bold, c.text);
}

/// Renders the scrollable horizontal system capsule pills inside `inner`.
/// Shared by both Desktop top rail and Mobile compact top rail.
pub(crate) fn draw_system_pills_inside(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    inner: Rect,
    u: f32,
    compact_mobile: bool,
) {
    let c = home.theme.colours;
    let tabs = home.tabs();
    let mut widths = Vec::with_capacity(tabs.len());
    let gap = 4.0 * u;
    let icon_sz = if compact_mobile { 15.0 * u } else { 18.0 * u };
    let font_sz = if compact_mobile { 12.0 * u } else { 13.0 * u };
    let cnt_sz = if compact_mobile { 10.0 * u } else { 10.5 * u };
    let baseline = inner.y + inner.h * 0.5 + font_sz * 0.36;

    for (at, &kind) in tabs.iter().enumerate() {
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        let active = at == home.tab;
        let is_all = kind == TabKind::All;
        let has_glyph_icon = is_fav || is_all || img.is_some();
        let show_txt = active || (!compact_mobile && tabs.len() <= 6);
        let w = if !show_txt && has_glyph_icon {
            if compact_mobile { (icon_sz + 24.0 * u).max(38.0 * u) } else { icon_sz + 18.0 * u }
        } else {
            let short = if is_fav {
                crate::i18n::t("tabs.favorites").to_owned()
            } else if is_all {
                crate::i18n::t("tabs.all").to_owned()
            } else if compact_mobile {
                match kind {
                    TabKind::System(s) => short_system_code(SYSTEMS[s].folder).to_owned(),
                    _ => lbl,
                }
            } else {
                lbl
            };
            let tw = home.text.width(&short, font_sz, Face::Bold);
            let cw = home.text.width(&cnt.to_string(), cnt_sz, Face::MonoBold) + 12.0 * u;
            tw + cw + 20.0 * u + if has_glyph_icon { icon_sz + 5.0 * u } else { 0.0 }
        };
        widths.push(w);
    }
    let whole: f32 = widths.iter().map(|w| w + gap).sum::<f32>() - gap;
    let starts: Vec<f32> =
        widths.iter().scan(0.0, |acc, &w| Some(std::mem::replace(acc, *acc + w + gap))).collect();
    let max_scroll = (whole - inner.w).max(0.0);
    if compact_mobile {
        home.tabs_max_scroll = max_scroll;
    }
    if whole > inner.w && !tabs.is_empty() && (!compact_mobile || home.tabs_follow) {
        let cur = home.tab.min(tabs.len() - 1);
        let (st, w) = (starts[cur], widths[cur]);
        if st < home.tabs_moved {
            home.tabs_moved = st;
        } else if st + w > home.tabs_moved + inner.w {
            home.tabs_moved = st + w - inner.w;
        }
        home.tabs_moved = home.tabs_moved.clamp(0.0, max_scroll);
    } else if whole <= inner.w {
        home.tabs_moved = 0.0;
    } else {
        home.tabs_moved = home.tabs_moved.clamp(0.0, max_scroll);
    }

    canvas.push_scroll_clip(inner);
    let fav_col = Rgba::hex(0xf5b942);
    let scroll_vis =
        if compact_mobile { home.tabs_moved + home.tabs_over.offset } else { home.tabs_moved };

    for (at, &kind) in tabs.iter().enumerate() {
        let x = inner.x + starts[at] - scroll_vis;
        let r = Rect::new(x, inner.y, widths[at], inner.h);
        if r.x + r.w <= inner.x - 16.0 * u || r.x >= inner.x + inner.w + 16.0 * u {
            continue;
        }
        let active = at == home.tab;
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        let pill_col = match kind {
            TabKind::Favorites => fav_col,
            TabKind::All => c.accent,
            TabKind::System(s) => c.system(s),
        };
        if active {
            if canvas.is_gpu() {
                canvas.shadow(r, r.h * 0.5, 6.0 * u, 1.0 * u, pill_col.alpha(85));
            }
            canvas.rounded(r, r.h * 0.5, pill_col);
        }
        let fg = if active {
            if kind == TabKind::All { c.on_accent } else { Rgba::hex(0xffffff) }
        } else {
            c.dim
        };
        let show_txt = active || (!compact_mobile && tabs.len() <= 6);
        let mut tx = r.x + 9.0 * u;
        if is_fav {
            if !show_txt {
                home.text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, baseline),
                    ui::STAR,
                    font_sz + 1.5 * u,
                    Face::Icons,
                    if active { fg } else { fav_col },
                );
            } else {
                home.text.draw(
                    canvas,
                    (tx, baseline),
                    ui::STAR,
                    font_sz + 1.0 * u,
                    Face::Icons,
                    if active { fg } else { fav_col },
                );
                tx += icon_sz + 3.0 * u;
                tx += home.text.draw(
                    canvas,
                    (tx, baseline),
                    crate::i18n::t("tabs.favorites"),
                    font_sz,
                    Face::Bold,
                    fg,
                ) + 5.0 * u;
                let cnt_s = cnt.to_string();
                let cw = home.text.width(&cnt_s, cnt_sz, Face::MonoBold) + 10.0 * u;
                let ch = 17.0 * u;
                let cr = Rect::new(tx, r.y + (r.h - ch) * 0.5, cw, ch);
                canvas.rounded(cr, ch * 0.5, if active { Rgba(0, 0, 0, 58) } else { c.raised });
                home.text.draw_centred(
                    canvas,
                    (cr.x + cr.w * 0.5, cr.y + ch * 0.5 + cnt_sz * 0.36),
                    &cnt_s,
                    cnt_sz,
                    Face::MonoBold,
                    fg,
                );
            }
        } else if kind == TabKind::All {
            if !show_txt {
                home.text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, baseline),
                    ui::GRID,
                    font_sz + 1.5 * u,
                    Face::Icons,
                    if active { fg } else { c.text.alpha(210) },
                );
            } else {
                home.text.draw(
                    canvas,
                    (tx, baseline),
                    ui::GRID,
                    font_sz + 1.0 * u,
                    Face::Icons,
                    fg,
                );
                tx += icon_sz + 4.0 * u;
                tx += home.text.draw(
                    canvas,
                    (tx, baseline),
                    crate::i18n::t("tabs.all"),
                    font_sz,
                    Face::Bold,
                    fg,
                ) + 5.0 * u;
                let cnt_s = cnt.to_string();
                let cw = home.text.width(&cnt_s, cnt_sz, Face::MonoBold) + 10.0 * u;
                let ch = 17.0 * u;
                let cr = Rect::new(tx, r.y + (r.h - ch) * 0.5, cw, ch);
                canvas.rounded(cr, ch * 0.5, if active { Rgba(0, 0, 0, 58) } else { c.raised });
                home.text.draw_centred(
                    canvas,
                    (cr.x + cr.w * 0.5, cr.y + ch * 0.5 + cnt_sz * 0.36),
                    &cnt_s,
                    cnt_sz,
                    Face::MonoBold,
                    fg,
                );
            }
        } else {
            if let Some(im) = img {
                if !show_txt {
                    canvas.image(
                        Rect::new(
                            r.x + (r.w - icon_sz) * 0.5,
                            r.y + (r.h - icon_sz) * 0.5,
                            icon_sz,
                            icon_sz,
                        ),
                        im,
                        1.0,
                    );
                } else {
                    canvas.image(
                        Rect::new(tx, r.y + (r.h - icon_sz) * 0.5, icon_sz, icon_sz),
                        im,
                        1.0,
                    );
                    tx += icon_sz + 5.0 * u;
                }
            }
            if show_txt {
                let short = if kind == TabKind::All {
                    crate::i18n::t("tabs.all").to_owned()
                } else if compact_mobile {
                    match kind {
                        TabKind::System(s) => short_system_code(SYSTEMS[s].folder).to_owned(),
                        _ => lbl,
                    }
                } else {
                    lbl
                };
                tx += home.text.draw(canvas, (tx, baseline), &short, font_sz, Face::Bold, fg)
                    + 5.0 * u;
                let cnt_s = cnt.to_string();
                let cw = home.text.width(&cnt_s, cnt_sz, Face::MonoBold) + 10.0 * u;
                let ch = 17.0 * u;
                let cr = Rect::new(tx, r.y + (r.h - ch) * 0.5, cw, ch);
                canvas.rounded(cr, ch * 0.5, if active { Rgba(0, 0, 0, 58) } else { c.raised });
                home.text.draw_centred(
                    canvas,
                    (cr.x + cr.w * 0.5, cr.y + ch * 0.5 + cnt_sz * 0.36),
                    &cnt_s,
                    cnt_sz,
                    Face::MonoBold,
                    fg,
                );
            }
        }
        let min_hit = if compact_mobile { 36.0 * u } else { 1.0 };
        push_clipped_hit(&mut home.hits, r, inner, min_hit, Hit::Tab(at));
    }
    canvas.pop_clip();
}

/// Shared DECK Hero Stage rendered across Carousel (`Full`), Hero Banner (`Banner`), and
/// Big Grid / Couch List (`Compact`).
pub(crate) fn draw_deck_hero_stage(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    stage: Rect,
    mode: HeroMode,
    mobile: bool,
    u: f32,
) {
    let Some(group) = home.chosen_group().cloned() else { return };
    canvas.push_region(UiRegionKind::Details, "deck_hero", "Hero Stage", stage);
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let gpu = canvas.is_gpu();
    let hero_t = home.anim.hero_in_alpha(gpu);
    let hero_out = home.anim.hero_out_alpha(gpu);
    let view_t = if gpu { home.anim.view_fade.eased() } else { 1.0 };
    let settle_y = if gpu { (1.0 - hero_t) * 6.0 * u } else { 0.0 };
    let content_alpha = if gpu { (0.35 + 0.65 * hero_t) * (0.4 + 0.6 * view_t) } else { 1.0 };

    let game = home.entry(group.chosen()).clone();
    let display = home.display_name(&game);
    let (facts, _) = home.facts_of(&game);
    let (hero_img, logo_img, box_img, blur_img) = home.artwork_of(&game);
    let stage_compat = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
    let sys = &SYSTEMS[game.system];
    let sys_col = c.system(game.system);
    let is_fav = home.is_group_favorite(&group);

    let pad_x = if mobile { 14.0 * u } else { 32.0 * u };
    let mut inner = stage;
    let dark_banner_ink = mode == HeroMode::Banner;

    // Background layer for Full vs framed Banner vs top-right blended Compact (Couch List).
    match mode {
        HeroMode::Full => {
            // Open borderless full-bleed Hero wash with true smoothstep alpha feathering
            // (melts organically into the ambient blurred backdrop with zero scrim seams).
            let full_stage = Rect::new(stage.x, stage.y - 66.0 * u, stage.w, stage.h + 110.0 * u);
            let target_a = if light { 0.36 } else { 0.62 };
            let _ = crate::style::draw_blended_hero(
                canvas,
                full_stage,
                0.0,
                hero_img.as_deref(),
                home.anim.prev_hero.as_deref(),
                &home.anim,
                target_a,
                [0.72, 0.0, 0.0, 0.68],
            );
        }
        HeroMode::Banner => {
            // Framed rounded 22px SteamGridDB Widescreen Hero Banner Card!
            let card_r = Rect::new(
                stage.x + pad_x,
                stage.y + 4.0 * u,
                (stage.w - pad_x * 2.0).max(160.0 * u),
                (stage.h - 10.0 * u).max(88.0 * u),
            );
            let rad = if mobile { 18.0 * u } else { 22.0 * u };
            if gpu {
                canvas.shadow(card_r, rad, 18.0 * u, 8.0 * u, Rgba(0, 0, 0, 115));
            }
            canvas.rounded(card_r, rad, Rgba::hex(0x0b1020));
            let (under, under_r) =
                (card_r.inset(crate::draw::UNDER_SHADES), rad - crate::draw::UNDER_SHADES);
            if gpu
                && let Some(prev) = home.anim.prev_hero.as_deref()
                && hero_out > 0.01
            {
                canvas.image_rounded(under, under_r, prev, hero_out, true);
            }
            if let Some(himg) = hero_img.as_deref() {
                let arrive = home.anim.art_alpha(himg.tex_id(), gpu);
                canvas.image_rounded(under, under_r, himg, hero_t * arrive, true);
            } else if let Some(bimg) = blur_img.as_deref().or(box_img.as_deref()) {
                let arrive = home.anim.art_alpha(bimg.tex_id(), gpu);
                canvas.image_rounded(under, under_r, bimg, 0.78 * hero_t * arrive, true);
            } else {
                canvas.rounded_grad_h(card_r, rad, sys_col.darken(0.28), c.accent.darken(0.42));
            }
            // Rounded directional left + bottom cinematic scrims (zero square-corner bleed!).
            canvas.rounded_grad_h(card_r, rad, Rgba(8, 12, 24, 218), Rgba(8, 12, 24, 44));
            canvas.rounded_grad_v(card_r, rad, Rgba(8, 12, 24, 18), Rgba(8, 12, 24, 216));
            canvas.outline(card_r, rad, 1.2, Rgba(255, 255, 255, 48));
            inner = card_r.inset(if mobile || stage.h < 150.0 * u { 12.0 * u } else { 24.0 * u });
        }
        HeroMode::Compact => {
            // Couch List: frameless top-right Hero art with aggressive per-pixel smoothstep alpha
            // feathering on left & bottom so it melts completely into any ambient backdrop.
            let hero_w = (stage.w * 0.68).min(stage.w - pad_x);
            let hero_r = Rect::new(
                stage.x + stage.w - hero_w,
                stage.y - 66.0 * u,
                hero_w,
                stage.h + 88.0 * u,
            );
            let target_a = if light { 0.32 } else { 0.54 };
            let _ = crate::style::draw_blended_hero(
                canvas,
                hero_r,
                0.0,
                hero_img.as_deref(),
                home.anim.prev_hero.as_deref(),
                &home.anim,
                target_a,
                [0.74, 0.0, 0.0, 0.78],
            );
        }
    }

    let left_x = if mode == HeroMode::Banner { inner.x } else { stage.x + pad_x };
    let right_edge =
        if mode == HeroMode::Banner { inner.x + inner.w } else { stage.x + stage.w - pad_x };
    let total_w = (right_edge - left_x).max(160.0 * u);

    let show_stats =
        !mobile && mode != HeroMode::Compact && total_w >= 720.0 * u && stage.h >= 150.0 * u;
    let compact_side_cta = !mobile && stage.h < 145.0 * u;
    let stats_w = (308.0 * u).min(total_w * 0.32);
    let info_w = if show_stats {
        (total_w - stats_w - 24.0 * u).max(240.0 * u)
    } else if compact_side_cta {
        (total_w * 0.48).clamp(180.0 * u, 420.0 * u)
    } else {
        total_w
    };

    let glass = if dark_banner_ink {
        Rgba(12, 18, 34, 185)
    } else if light {
        Rgba(255, 255, 255, 206)
    } else {
        Rgba(15, 22, 38, 186)
    };
    let glass_border = if dark_banner_ink {
        Rgba(255, 255, 255, 46)
    } else if light {
        c.high
    } else {
        Rgba(255, 255, 255, 32)
    };
    let ink_main = if dark_banner_ink { Rgba::hex(0xf8fafc) } else { c.text };
    let ink_soft = if dark_banner_ink { Rgba::hex(0xcbd5e1) } else { c.dim };

    // 1. Top Pill Badges Row: [SNES] [PLAYABLE] [N Versions] [SGDB Hero + Logo]
    let ph = if mobile { 23.0 * u } else { 25.0 * u };
    let mut bx = left_x;
    let mut pill_y = (if mode == HeroMode::Banner {
        inner.y
    } else if mode == HeroMode::Full && !mobile {
        stage.y + 18.0 * u
    } else {
        stage.y + 8.0 * u
    }) + settle_y * 0.45;

    let push_pill = |canvas: &mut Canvas<'_>,
                     home: &mut Home,
                     bx: &mut f32,
                     pill_y: &mut f32,
                     label: &str,
                     bg: Rgba,
                     bd: Rgba,
                     fg: Rgba,
                     icon_sys: Option<usize>| {
        let fsz = if mobile { 10.8 * u } else { 11.5 * u };
        let has_ic = icon_sys.is_some_and(|s| home.logos.systems[s].is_some());
        let pw = home.text.width(label, fsz, Face::Bold)
            + 20.0 * u
            + if has_ic { 18.0 * u } else { 0.0 };
        if *bx + pw > left_x + info_w && *bx > left_x {
            *bx = left_x;
            *pill_y += ph + 6.0 * u;
        }
        let pr = Rect::new(*bx, *pill_y, pw.min(info_w), ph);
        canvas.rounded(pr, ph * 0.5, bg);
        canvas.outline(pr, ph * 0.5, 1.0, bd);
        let mut tx = pr.x + 10.0 * u;
        if let Some(s) = icon_sys
            && let Some(im) = &home.logos.systems[s]
        {
            let isz = 14.0 * u;
            canvas.image(Rect::new(tx, pr.y + (ph - isz) * 0.5, isz, isz), im, 1.0);
            tx += isz + 5.0 * u;
        }
        let fit = home.text.fit(label, fsz, Face::Bold, (pr.x + pr.w - tx - 8.0 * u).max(16.0));
        home.text.draw(canvas, (tx, pr.y + ph * 0.5 + fsz * 0.36), &fit, fsz, Face::Bold, fg);
        *bx += pr.w + 7.0 * u;
    };

    if info_w >= 280.0 * u
        && let Some(wm) = crate::style::emulator_wordmark_by_folder(sys.folder)
    {
        let drawn = crate::style::draw_wordmark_badge(
            canvas,
            &wm,
            bx,
            pill_y,
            ph,
            (info_w * 0.34).min(96.0 * u),
        );
        if drawn > 0.0 {
            bx += drawn + 7.0 * u;
        }
    }
    let sub = game.subsystem();
    let fmt = game.file_format();
    push_pill(
        canvas,
        home,
        &mut bx,
        &mut pill_y,
        sub.label,
        glass,
        glass_border,
        ink_main,
        Some(game.system),
    );
    push_pill(canvas, home, &mut bx, &mut pill_y, &fmt, glass, glass_border, ink_soft, None);
    if let Some(st) = stage_compat {
        let col = c.stages[st.at()];
        let lbl = st.words().to_ascii_uppercase();
        let sfg = if light && !dark_banner_ink { col.darken(0.24) } else { col.lighten(0.24) };
        push_pill(
            canvas,
            home,
            &mut bx,
            &mut pill_y,
            &lbl,
            col.alpha(if light && !dark_banner_ink { 28 } else { 42 }),
            col.alpha(190),
            sfg,
            None,
        );
    }
    if group.versions.len() > 1 {
        let vlbl = crate::i18n::tf(
            "home.versions.n_versions",
            &[("count", &group.versions.len().to_string())],
        );
        push_pill(canvas, home, &mut bx, &mut pill_y, &vlbl, glass, glass_border, ink_soft, None);
    }
    if crate::remote::id_of(&game.path).is_none() {
        use crate::library::IdKind;
        let (id_lbl, id_col) = match game.id_kind {
            IdKind::Hash => (game.id_kind.label().to_uppercase(), Rgba::hex(0x22c55e)),
            IdKind::Manual => (game.id_kind.label().to_uppercase(), c.accent),
            IdKind::Name => (game.id_kind.label().to_uppercase(), Rgba::hex(0x38bdf8)),
            IdKind::None if home.library.is_working() => {
                (crate::i18n::t("meta.scan.scanning").to_uppercase(), Rgba::hex(0xf59e0b))
            }
            IdKind::None => (game.id_kind.label().to_uppercase(), Rgba::hex(0xf59e0b)),
        };
        let id_fg =
            if light && !dark_banner_ink { id_col.darken(0.32) } else { id_col.lighten(0.24) };
        push_pill(
            canvas,
            home,
            &mut bx,
            &mut pill_y,
            &id_lbl,
            id_col.alpha(if light && !dark_banner_ink { 28 } else { 42 }),
            id_col.alpha(185),
            id_fg,
            None,
        );
    }

    // 2. Massive Display Title or Composited Transparent SteamGridDB Logo!
    let mut y = pill_y + ph + if mode == HeroMode::Compact { 6.0 * u } else { 12.0 * u } + settle_y;
    let cta_h = if mobile {
        44.0 * u
    } else if mode == HeroMode::Compact {
        42.0 * u
    } else {
        48.0 * u
    };
    let bottom_limit = if mode == HeroMode::Banner { inner.y + inner.h } else { stage.y + stage.h };

    if logo_img.is_some() || (gpu && home.anim.prev_logo.is_some() && hero_out > 0.01) {
        let lh = if mobile {
            42.0 * u
        } else if compact_side_cta {
            34.0 * u
        } else if mode == HeroMode::Compact {
            46.0 * u
        } else {
            (stage.h * 0.25).clamp(50.0 * u, 82.0 * u)
        };
        let lw = (info_w * 0.78).min(if mobile { 240.0 * u } else { 380.0 * u });
        let _ = crate::style::draw_fade_logo(
            canvas,
            Rect::new(left_x, y, lw, lh),
            logo_img.as_deref(),
            home.anim.prev_logo.as_deref(),
            &home.anim,
            if gpu { 0.4 + 0.6 * view_t } else { 1.0 },
        );
        // The next line is placed by its baseline: an opaque logo, as a marquee, needs its height.
        y += lh + if mode == HeroMode::Compact { 15.0 * u } else { 18.0 * u };
    } else {
        let tsz = if mobile {
            23.0 * u
        } else if compact_side_cta {
            22.0 * u
        } else if mode == HeroMode::Compact {
            28.0 * u
        } else {
            42.0 * u
        };
        let max_title_lines = if mode == HeroMode::Compact || mobile { 1 } else { 2 };
        let lines = home.text.wrap(&display, tsz, Face::Bold, info_w, max_title_lines);
        let title_col = ink_main.alpha(fade_alpha(255, content_alpha));
        y += tsz * 0.84;
        for line in &lines {
            home.text.draw(canvas, (left_x, y), line, tsz, Face::Bold, title_col);
            y += tsz * 1.08;
        }
        // Signature sleek dual-segment accent underline beneath title, clear of descenders!
        let last_baseline = y - tsz * 1.08;
        let bar_y = last_baseline + tsz * 0.28 + 3.0 * u;
        let bar_h = (3.5 * u).max(2.5);
        canvas.rounded(Rect::new(left_x, bar_y, 96.0 * u, bar_h), bar_h * 0.5, sys_col);
        canvas.rounded(
            Rect::new(left_x + 102.0 * u, bar_y, 38.0 * u, bar_h),
            bar_h * 0.5,
            c.accent,
        );
        y = bar_y
            + bar_h
            + (if compact_side_cta {
                11.0 * u
            } else if mobile {
                13.0 * u
            } else {
                18.0 * u
            });
    }

    // 3. Metadata line (`1994 · Nintendo · Action-Adventure · 1 Player`)
    let mut bits = Vec::new();
    if let Some(f) = &facts {
        if let Some(yr) = &f.year {
            bits.push(yr.value.to_string());
        }
        if let Some(dev) = f.developer.as_ref().or(f.publisher.as_ref()) {
            bits.push(dev.value.clone());
        }
        if let Some(g) = &f.genres {
            bits.push(g.value.join(", "));
        }
        if let Some(p) = &f.players {
            bits.push(if p.value == 1 {
                crate::i18n::t("home.players_one").into()
            } else {
                crate::i18n::tf("home.players_many", &[("count", &p.value.to_string())])
            });
        }
    }
    if bits.is_empty() {
        bits.push(sys.name.to_owned());
        let tags = game.tags();
        if !tags.is_empty() {
            bits.push(tags);
        }
    }
    let meta_sz = if mobile { 12.0 * u } else { 13.5 * u };
    let mline_raw = bits.join("   ·   ");
    let mline = home.text.fit(&mline_raw, meta_sz, Face::Regular, info_w);
    home.text.draw(
        canvas,
        (left_x, y),
        &mline,
        meta_sz,
        Face::Regular,
        ink_soft.alpha(fade_alpha(255, content_alpha)),
    );
    y += if mode == HeroMode::Compact { 16.0 * u } else { 22.0 * u };

    // 4. Concise 2-line Description (Full & Banner modes only)
    let row2_h_mob = 40.0 * u;
    let cta_rows_h = if mobile { cta_h + 8.0 * u + row2_h_mob } else { cta_h };
    let max_cta_y =
        (bottom_limit - cta_rows_h - if mode == HeroMode::Banner { 2.0 * u } else { 6.0 * u })
            .max(stage.y + 4.0 * u);

    if mode != HeroMode::Compact
        && !compact_side_cta
        && let Some(f) = &facts
        && let Some(desc) = &f.description
        && y + 18.0 * u < max_cta_y
    {
        let dsz = if mobile { 12.5 * u } else { 14.0 * u };
        let lh = if mobile { 17.5 * u } else { 20.0 * u };
        let max_lines = if max_cta_y - y > lh * 1.9 { 2 } else { 1 };
        let dcol = ink_main.alpha(fade_alpha(215, content_alpha));
        for line in home.text.wrap(&desc.value, dsz, Face::Regular, info_w, max_lines) {
            home.text.draw(canvas, (left_x, y), &line, dsz, Face::Regular, dcol);
            y += lh;
        }
    }

    // Group the CTA button row directly beneath the title, metadata, and description
    // (or centered on the right in short compact landscape headers).
    let cta_gap = if mode == HeroMode::Compact { 6.0 * u } else { 12.0 * u };
    let cta_y = if compact_side_cta {
        if mode == HeroMode::Banner {
            inner.y + (inner.h - cta_h) * 0.5
        } else {
            stage.y + (stage.h - cta_h) * 0.5
        }
    } else {
        (y + cta_gap).min(max_cta_y)
    };

    // 5. Glowing Pill CTA Row(s)
    let play_lbl_owned = if home.picker_open() {
        crate::i18n::t("room.change_game").to_uppercase()
    } else {
        crate::i18n::t("common.play").to_uppercase()
    };
    let play_lbl = play_lbl_owned.as_str();
    let fav_col = Rgba::hex(0xf5b942);
    let fav_lbl =
        if is_fav { crate::i18n::t("common.favorited") } else { crate::i18n::t("common.favorite") };
    home.deck_nav.has_details = true;
    home.deck_nav.is_slim_grid = false;

    if mobile {
        // Row 1: every way to play, and the favorite beside PLAY where that is the only one.
        // Row 2: [★ Favorite] (with several ways to play), [Versions & Core], [... Actions].
        home.deck_nav.details_two_rows = true;
        home.deck_nav.details_max = 3;
        let gap = 8.0 * u;
        let show_fav = !home.picker_hides(Hit::DetailFavorite);
        let fav_w = (home.text.width(fav_lbl, 12.5 * u, Face::Bold) + 40.0 * u).min(info_w * 0.42);
        let extra_btns = home.extra_launch_buttons();
        // PLAY has a little more than the others, for its icon.
        let share = (info_w - gap * extra_btns.len() as f32) / (extra_btns.len() as f32 + 1.2);
        let fav_beside = show_fav && extra_btns.is_empty();
        let play_w = if !extra_btns.is_empty() {
            share * 1.2
        } else if show_fav {
            (info_w - fav_w - gap).max(110.0 * u)
        } else {
            info_w
        };
        let (primary_hit, _) = home.primary_launch();
        let play_lbl = if primary_hit == Hit::DetailStream && !home.picker_open() {
            crate::i18n::t("common.stream")
        } else {
            play_lbl
        };
        let play_r = Rect::new(left_x, cta_y, play_w, cta_h);
        if gpu {
            canvas.shadow(play_r, cta_h * 0.5, 10.0 * u, 3.0 * u, c.accent.alpha(85));
        }
        canvas.rounded(play_r, cta_h * 0.5, c.accent);
        if home.focus == FocusZone::Details(0) {
            crate::style::draw_focus_ring(
                canvas,
                play_r,
                cta_h * 0.5,
                Rgba::hex(0xffffff),
                &theme,
                u,
            );
        }
        let pw_txt = home.text.width(play_lbl, 14.0 * u, Face::Bold);
        let pstart = play_r.x + (play_r.w - (16.0 * u + pw_txt)) * 0.5;
        home.text.draw(
            canvas,
            (pstart, play_r.y + cta_h * 0.5 + 5.0 * u),
            ui::PLAY,
            14.0 * u,
            Face::Icons,
            c.on_accent,
        );
        home.text.draw(
            canvas,
            (pstart + 18.0 * u, play_r.y + cta_h * 0.5 + 5.0 * u),
            play_lbl,
            14.0 * u,
            Face::Bold,
            c.on_accent,
        );
        home.hits.push((play_r, primary_hit));
        let mut x = play_r.x + play_r.w + gap;
        for &(lbl, hit, slot) in &extra_btns {
            let r = Rect::new(x, cta_y, share, cta_h);
            let focused = home.focus == FocusZone::Launch(slot);
            draw_launch_pill(canvas, &mut home.text, r, lbl, 14.0 * u, focused, &theme, u);
            home.hits.push((r, hit));
            x += share + gap;
        }

        if fav_beside {
            let fav_r = Rect::new(play_r.x + play_r.w + gap, cta_y, fav_w, cta_h);
            let fav_foc = home.focus == FocusZone::Details(1);
            canvas.rounded(fav_r, cta_h * 0.5, if is_fav { fav_col.alpha(34) } else { glass });
            if fav_foc {
                crate::style::draw_focus_ring(canvas, fav_r, cta_h * 0.5, c.accent, &theme, u);
            } else {
                canvas.outline(
                    fav_r,
                    cta_h * 0.5,
                    1.2,
                    if is_fav { fav_col } else { glass_border },
                );
            }
            home.text.draw(
                canvas,
                (fav_r.x + 12.0 * u, fav_r.y + cta_h * 0.5 + 4.5 * u),
                ui::STAR,
                13.5 * u,
                Face::Icons,
                if is_fav { fav_col } else { ink_soft },
            );
            let ffit = home.text.fit(fav_lbl, 12.5 * u, Face::Bold, (fav_r.w - 36.0 * u).max(20.0));
            home.text.draw(
                canvas,
                (fav_r.x + 30.0 * u, fav_r.y + cta_h * 0.5 + 4.5 * u),
                &ffit,
                12.5 * u,
                Face::Bold,
                if is_fav { fav_col } else { ink_main },
            );
            home.hits.push((fav_r, Hit::DetailFavorite));
        }

        let row2_y = cta_y + cta_h + 8.0 * u;
        let row2_h = row2_h_mob;
        let mut row2: Vec<(&str, Hit, FocusZone)> = Vec::new();
        if show_fav && !fav_beside {
            row2.push((fav_lbl, Hit::DetailFavorite, FocusZone::Details(1)));
        }
        let (west_full, west_short, _) = home.west_action_label();
        let (v_lbl, a_lbl) = if row2.is_empty() {
            (west_full.as_str(), crate::i18n::t("common.actions_dots"))
        } else {
            (west_short, "...")
        };
        row2.push((v_lbl, Hit::Versions, FocusZone::Details(2)));
        if !home.picker_hides(Hit::DetailActions) {
            row2.push((a_lbl, Hit::DetailActions, FocusZone::Details(3)));
        }
        let words = |lbl: &str| home.text.width(lbl, 12.5 * u, Face::Bold);
        let mut widths: Vec<f32> =
            row2.iter().map(|(lbl, ..)| (words(lbl) + 26.0 * u).max(row2_h)).collect();
        let least: Vec<f32> =
            row2.iter().map(|(lbl, ..)| (words(lbl) + 10.0 * u).max(34.0 * u)).collect();
        let gaps = gap * (row2.len() - 1) as f32;
        crate::style::squeeze(&mut widths, &least, info_w - gaps);
        let mut x = left_x;
        for ((lbl, hit, zone), w) in row2.into_iter().zip(widths) {
            let r = Rect::new(x, row2_y, w, row2_h);
            let lit = hit == Hit::DetailFavorite && is_fav;
            canvas.rounded(r, row2_h * 0.5, if lit { fav_col.alpha(34) } else { glass });
            if home.focus == zone {
                crate::style::draw_focus_ring(canvas, r, row2_h * 0.5, c.accent, &theme, u);
            } else {
                canvas.outline(r, row2_h * 0.5, 1.0, if lit { fav_col } else { glass_border });
            }
            let at = (r.x + r.w * 0.5, r.y + row2_h * 0.5 + 4.2 * u);
            let ink = if lit { fav_col } else { ink_main };
            home.text.draw_centred(canvas, at, lbl, 12.5 * u, Face::Bold, ink);
            home.hits.push((r, hit));
            x += w + gap;
        }
    } else {
        // Desktop / Landscape single-row CTA bar:
        // [(A) ▶ PLAY] [★ Favorited] [(X) Versions & Core] [... Actions]
        home.deck_nav.details_two_rows = false;
        let mut cx = if compact_side_cta { left_x + info_w + 14.0 * u } else { left_x };
        // The stats card is beside the row.
        let cta_right =
            if show_stats && !compact_side_cta { left_x + info_w + 16.0 * u } else { right_edge };
        let (west_full, west_short, _) = home.west_action_label();
        let v_lbl = west_full.as_str();
        let bold = |label: &str, size: f32, more: f32| {
            home.text.width(label, size * u, Face::Bold) + more * u
        };
        let (primary_hit, _) = home.primary_launch();
        let stream_upper = crate::i18n::t("common.stream").to_uppercase();
        let play_lbl = if primary_hit == Hit::DetailStream && !home.picker_open() {
            stream_upper.as_str()
        } else {
            play_lbl
        };
        let extra_btns = home.extra_launch_buttons();
        // A gamepad's keys on the buttons, which a phone does without.
        let keys = !home.is_mobile_mode();
        let play_w = bold(play_lbl, 15.0, if keys { 82.0 } else { 56.0 });
        let extra_widths: Vec<f32> =
            extra_btns.iter().map(|(lbl, _, _)| bold(lbl, 13.5, 28.0)).collect();
        let extra_launch: f32 =
            extra_widths.iter().sum::<f32>() + (extra_widths.len() as f32) * 10.0 * u;
        // All buttons are always there: where the row is short, with shorter labels, and then with icons.
        let show_fav = !home.picker_hides(Hit::DetailFavorite);
        let show_act = !home.picker_hides(Hit::DetailActions);
        let actions_dots = crate::i18n::t("common.actions_dots");
        let sizes = [
            [
                bold(fav_lbl, 13.5, 46.0),
                bold(v_lbl, 13.5, 48.0),
                bold(actions_dots, 13.5, 24.0).max(104.0 * u),
            ],
            [cta_h, bold(west_short, 13.5, 48.0), cta_h],
            [cta_h; 3],
        ]
        .map(|[f, v, a]| [if show_fav { f } else { 0.0 }, v, if show_act { a } else { 0.0 }]);
        let room = cta_right - cx - 30.0 * u;
        let size = sizes
            .iter()
            .position(|s| play_w + extra_launch + s.iter().sum::<f32>() <= room)
            .unwrap_or(sizes.len() - 1);
        let [fw, vw, act_w] = sizes[size];
        let play_w = play_w.min(room - extra_launch - (fw + vw + act_w)).max(64.0 * u);
        let play_r = Rect::new(cx, cta_y, play_w, cta_h);
        let play_foc = home.focus == FocusZone::Details(0);
        if gpu {
            canvas.shadow(play_r, cta_h * 0.5, 12.0 * u, 3.0 * u, c.accent.alpha(80));
        }
        canvas.rounded(play_r, cta_h * 0.5, c.accent);
        if play_foc {
            crate::style::draw_focus_ring(
                canvas,
                play_r,
                cta_h * 0.5,
                Rgba::hex(0xffffff),
                &theme,
                u,
            );
        }
        // Where the row is short, the button's key is left out, and then its icon.
        let words = home.text.width(play_lbl, 15.0 * u, Face::Bold);
        let (key, icon) = (keys && play_r.w >= words + 80.0 * u, play_r.w >= words + 32.0 * u);
        let y = play_r.y + cta_h * 0.5;
        if key {
            let at = (play_r.x + 24.0 * u, y);
            canvas.circle(at, 11.0 * u, Rgba(0, 0, 0, 52));
            let base = (at.0, y + 4.0 * u);
            home.text.draw_centred(canvas, base, "A", 11.0 * u, Face::Bold, c.on_accent);
        }
        let x = match (key, icon) {
            (true, _) => play_r.x + 62.0 * u,
            (false, true) => play_r.x + (play_r.w - words) * 0.5 + 10.0 * u,
            (false, false) => play_r.x + (play_r.w - words) * 0.5,
        };
        if key || icon {
            let at = (x - 20.0 * u, y + 5.5 * u);
            home.text.draw(canvas, at, ui::PLAY, 15.0 * u, Face::Icons, c.on_accent);
        }
        home.text.draw(canvas, (x, y + 5.5 * u), play_lbl, 15.0 * u, Face::Bold, c.on_accent);
        home.hits.push((play_r, primary_hit));
        cx += play_r.w + 10.0 * u;

        for ((lbl, hit, slot), w) in extra_btns.into_iter().zip(extra_widths) {
            let r = Rect::new(cx, cta_y, w, cta_h);
            let foc = home.focus == FocusZone::Launch(slot);
            draw_launch_pill(canvas, &mut home.text, r, lbl, 13.5 * u, foc, &theme, u);
            home.hits.push((r, hit));
            cx += w + 10.0 * u;
        }

        if show_fav {
            let fr = Rect::new(cx, cta_y, fw, cta_h);
            let fav_foc = home.focus == FocusZone::Details(1);
            canvas.rounded(fr, cta_h * 0.5, if is_fav { fav_col.alpha(34) } else { glass });
            if fav_foc {
                crate::style::draw_focus_ring(canvas, fr, cta_h * 0.5, c.accent, &theme, u);
            } else {
                canvas.outline(fr, cta_h * 0.5, 1.2, if is_fav { fav_col } else { glass_border });
            }
            home.text.draw(
                canvas,
                (
                    if size == 0 { fr.x + 15.0 * u } else { fr.x + (fw - 14.5 * u) * 0.5 },
                    fr.y + cta_h * 0.5 + 5.0 * u,
                ),
                ui::STAR,
                14.5 * u,
                Face::Icons,
                if is_fav { fav_col } else { ink_soft },
            );
            if size == 0 {
                home.text.draw(
                    canvas,
                    (fr.x + 35.0 * u, fr.y + cta_h * 0.5 + 5.0 * u),
                    fav_lbl,
                    13.5 * u,
                    Face::Bold,
                    if is_fav { fav_col } else { ink_main },
                );
            }
            home.hits.push((fr, Hit::DetailFavorite));
            cx += fw + 10.0 * u;
        }

        {
            let vr = Rect::new(cx, cta_y, vw, cta_h);
            let ver_x = if size < 2 { vr.x + 20.0 * u } else { vr.x + vw * 0.5 };
            let ver_foc = home.focus == FocusZone::Details(2);
            canvas.rounded(vr, cta_h * 0.5, glass);
            if ver_foc {
                crate::style::draw_focus_ring(canvas, vr, cta_h * 0.5, c.accent, &theme, u);
            } else {
                canvas.outline(vr, cta_h * 0.5, 1.0, glass_border);
            }
            let mid = vr.y + cta_h * 0.5;
            if keys {
                let fill = if dark_banner_ink { Rgba(255, 255, 255, 28) } else { c.raised };
                canvas.circle((ver_x, mid), 9.5 * u, fill);
                let base = (ver_x, mid + 3.8 * u);
                home.text.draw_centred(canvas, base, "X", 10.5 * u, Face::Bold, ink_main);
            } else {
                home.text.draw_icon(canvas, (ver_x, mid), ui::DISC, 16.0 * u, ink_soft);
            }
            if size < 2 {
                home.text.draw(
                    canvas,
                    (vr.x + 36.0 * u, mid + 5.0 * u),
                    if size == 0 { v_lbl } else { west_short },
                    13.5 * u,
                    Face::Bold,
                    ink_main,
                );
            }
            home.hits.push((vr, Hit::Versions));
            cx += vw + 10.0 * u;
        }

        if show_act {
            let ar = Rect::new(cx, cta_y, act_w, cta_h);
            let act_foc = home.focus == FocusZone::Details(3);
            canvas.rounded(ar, cta_h * 0.5, glass);
            if act_foc {
                crate::style::draw_focus_ring(canvas, ar, cta_h * 0.5, c.accent, &theme, u);
            } else {
                canvas.outline(ar, cta_h * 0.5, 1.0, glass_border);
            }
            home.text.draw_centred(
                canvas,
                (ar.x + ar.w * 0.5, ar.y + cta_h * 0.5 + 5.0 * u),
                if size == 0 { actions_dots } else { "..." },
                13.5 * u,
                Face::Bold,
                ink_main,
            );
            home.hits.push((ar, Hit::DetailActions));
        }
        home.deck_nav.details_max = 3;
    }

    // 6. Floating Glass Right-Side Stats Card (`PLAYS | LAST RUN | REGION` + `Active Core`)
    if show_stats {
        let sh = 122.0 * u;
        let min_sy = if mode == HeroMode::Banner { inner.y } else { stage.y + 18.0 * u };
        let sr = Rect::new(right_edge - stats_w, (cta_y + cta_h - sh).max(min_sy), stats_w, sh);
        if gpu {
            canvas.shadow(sr, 18.0 * u, 14.0 * u, 6.0 * u, Rgba(0, 0, 0, 85));
        }
        canvas.rounded(sr, 18.0 * u, glass);
        canvas.outline(sr, 18.0 * u, 1.0, glass_border);
        let si = sr.inset(12.0 * u);
        let cell_gap = 8.0 * u;
        let cell_w = (si.w - cell_gap * 2.0) / 3.0;
        let cell_h = 56.0 * u;
        let plays_val = if game.plays == 0 { "New".into() } else { format!("{}x", game.plays) };
        let last_val = game.played.map(ago).unwrap_or_else(|| "Unplayed".into());
        let reg_val = {
            let t = game.tags();
            if t.is_empty() { short_system_code(sys.folder).to_owned() } else { t }
        };
        let cell_bg = if dark_banner_ink {
            Rgba(255, 255, 255, 16)
        } else if light {
            c.raised.alpha(165)
        } else {
            Rgba(255, 255, 255, 14)
        };
        for (i, (k, v)) in [
            ("PLAYS", plays_val),
            ("LAST RUN", last_val),
            (if game.is_arcade() { "SET" } else { "REGION" }, reg_val),
        ]
        .into_iter()
        .enumerate()
        {
            let cr = Rect::new(si.x + i as f32 * (cell_w + cell_gap), si.y, cell_w, cell_h);
            canvas.rounded(cr, 11.0 * u, cell_bg);
            home.text.draw(
                canvas,
                (cr.x + 8.0 * u, cr.y + 18.0 * u),
                k,
                9.5 * u,
                Face::MonoBold,
                ink_soft,
            );
            let vf = home.text.fit(&v, 13.0 * u, Face::Bold, (cr.w - 14.0 * u).max(20.0));
            home.text.draw(
                canvas,
                (cr.x + 8.0 * u, cr.y + 40.0 * u),
                &vf,
                13.0 * u,
                Face::Bold,
                ink_main,
            );
        }
        let core_y = si.y + cell_h + 14.0 * u;
        canvas.hairline_h(si.x, core_y - 6.0 * u, si.w, glass_border);
        home.text.draw(
            canvas,
            (si.x + 4.0 * u, core_y + 16.0 * u),
            crate::i18n::t("home.active_core"),
            12.0 * u,
            Face::Regular,
            ink_soft,
        );
        let core_name = crate::games::player_for(game.system, &game.path).name().to_owned();
        let cw =
            (home.text.width(&core_name, 11.5 * u, Face::MonoBold) + 18.0 * u).min(si.w * 0.62);
        let cr = Rect::new(si.x + si.w - cw, core_y, cw, 24.0 * u);
        canvas.rounded(cr, 7.0 * u, c.accent.alpha(36));
        let cf = home.text.fit(&core_name, 11.5 * u, Face::MonoBold, (cr.w - 12.0 * u).max(20.0));
        home.text.draw_centred(
            canvas,
            (cr.x + cr.w * 0.5, cr.y + 16.0 * u),
            &cf,
            11.5 * u,
            Face::MonoBold,
            if dark_banner_ink { Rgba::hex(0x7dd3fc) } else { c.accent },
        );
    }
}

/// Shared DECK section header strip: `ALL GAMES [14 TITLES]` + optional `<` `>` circular arrows.
pub(crate) fn draw_rail_header(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    rect: Rect,
    count: usize,
    show_arrows: bool,
    u: f32,
) {
    let c = home.theme.colours;
    let tab_title = match home.tabs().get(home.tab).copied() {
        Some(TabKind::Favorites) => crate::i18n::t("common.favorites").to_uppercase(),
        Some(TabKind::All) => crate::i18n::t("home.all_games").to_uppercase(),
        Some(TabKind::System(s)) => SYSTEMS[s].label.to_ascii_uppercase(),
        None => crate::i18n::t("common.library").to_uppercase(),
    };
    let cy = rect.y + rect.h * 0.5;
    let tw =
        home.text.draw(canvas, (rect.x, cy + 4.5 * u), &tab_title, 12.5 * u, Face::Bold, c.dim);
    let cnt_lbl = if count == 1 {
        crate::i18n::t("home.search.one_title").to_uppercase()
    } else {
        crate::i18n::tf("home.search.n_titles", &[("count", &count.to_string())]).to_uppercase()
    };
    let cw = home.text.width(&cnt_lbl, 10.8 * u, Face::MonoBold) + 16.0 * u;
    let cnt_r = Rect::new(rect.x + tw + 10.0 * u, cy - 10.0 * u, cw, 20.0 * u);
    canvas.rounded(cnt_r, 10.0 * u, c.raised.alpha(190));
    home.text.draw_centred(
        canvas,
        (cnt_r.x + cnt_r.w * 0.5, cnt_r.y + 13.8 * u),
        &cnt_lbl,
        10.8 * u,
        Face::MonoBold,
        c.dim,
    );

    if show_arrows {
        let arr_s = 28.0 * u;
        let right_arr = Rect::new(rect.x + rect.w - arr_s, cy - arr_s * 0.5, arr_s, arr_s);
        let left_arr = Rect::new(right_arr.x - arr_s - 8.0 * u, cy - arr_s * 0.5, arr_s, arr_s);
        for (r, ic, delta) in
            [(left_arr, ui::CARET_LEFT, -1isize), (right_arr, ui::CARET_RIGHT, 1isize)]
        {
            canvas.rounded(r, arr_s * 0.5, c.raised.alpha(190));
            canvas.outline(r, arr_s * 0.5, 1.0, c.high);
            home.text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                ic,
                13.0 * u,
                Face::Icons,
                c.text,
            );
            home.hits.push((r, Hit::CarouselStep(delta)));
        }
    }
}

/// View 1 (Carousel): Open full-bleed Hero stage + anchored portrait Cover Carousel.
fn draw_deck_carousel_view(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let shown = home.visible();
    let pad_x = 32.0 * u;
    let carousel_h = (area.h * 0.48).clamp(210.0 * u, 310.0 * u);
    let hdr_h = 30.0 * u;
    let stage_h = (area.h - carousel_h - hdr_h - 6.0 * u).max(175.0 * u);

    let stage = Rect::new(area.x, area.y, area.w, stage_h);
    draw_deck_hero_stage(home, canvas, stage, HeroMode::Full, false, u);

    let hdr = Rect::new(area.x + pad_x, stage.y + stage.h + 2.0 * u, area.w - pad_x * 2.0, hdr_h);
    draw_rail_header(home, canvas, hdr, shown.len(), true, u);

    let strip_y = hdr.y + hdr.h + 6.0 * u;
    let strip = Rect::new(
        area.x + pad_x,
        strip_y,
        area.w - pad_x * 2.0,
        (area.y + area.h - strip_y).max(120.0 * u),
    );
    canvas.push_region(UiRegionKind::Library, "deck_carousel", "Cover Carousel", strip);
    home.mobile_carousel_rect = strip;
    draw_deck_portrait_carousel(home, canvas, strip, &shown, false, u);
}

/// Shared horizontal portrait cover carousel used by both Desktop and Mobile DECK.
pub(crate) fn draw_deck_portrait_carousel(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    strip: Rect,
    shown: &[usize],
    mobile: bool,
    u: f32,
) {
    let gpu = canvas.is_gpu();
    let compact_strip = mobile && strip.h < 156.0 * u;
    let caption_h = if compact_strip {
        22.0 * u
    } else if mobile {
        32.0 * u
    } else {
        36.0 * u
    };
    let lift_room = if compact_strip {
        12.0 * u
    } else if mobile {
        18.0 * u
    } else {
        22.0 * u
    };
    let gap = if mobile { 12.0 * u } else { 20.0 * u };
    let zoom_delta = if compact_strip {
        0.025
    } else if mobile {
        0.045
    } else {
        0.068
    };
    let lift_px = if compact_strip {
        -2.5 * u
    } else if mobile {
        -5.0 * u
    } else {
        -7.0 * u
    };
    let frame_h = (strip.h - caption_h - lift_room).clamp(64.0 * u, 246.0 * u);
    let card_w = if compact_strip {
        (frame_h * 0.80).clamp(72.0 * u, 118.0 * u)
    } else if mobile {
        (frame_h * 0.75).clamp(112.0 * u, 152.0 * u)
    } else {
        (frame_h * 0.75).clamp(146.0 * u, 198.0 * u)
    };
    let cols = (((strip.w + gap) / (card_w + gap)).floor() as usize).max(1);
    home.seen = (1, cols);
    let max_top = shown.len().saturating_sub(cols) as f32;
    home.games_max_top = max_top;
    home.scroll_step_px = card_w + gap;
    home.top = home.top.clamp(0.0, max_top);
    let vis_top = if gpu { home.anim.scroll.value().clamp(0.0, max_top) } else { home.top };

    // Extend horizontal clip edge-to-edge so scrolling carousel cards glide cleanly off the
    // window edges without floating vertical cutoffs or fade-bar seams, while vertical padding
    // keeps focused card glows completely uncut.
    let win_w = canvas.size().0;
    let clip_pad_y = if compact_strip { 12.0 * u } else { 24.0 * u };
    let clip_r =
        Rect::new(0.0, (strip.y - clip_pad_y).max(0.0), win_w, strip.h + clip_pad_y + 8.0 * u);
    canvas.push_scroll_clip(clip_r);

    // Pin cards cleanly to the bottom of `strip` so extra height breathes in the middle, not below.
    let content_h = lift_room + frame_h + caption_h;
    let base_y = strip.y + (strip.h - content_h).max(0.0) + lift_room * 0.85;

    let first = vis_top.floor().max(0.0) as usize;
    let start = first.saturating_sub(2);
    let end = (first + cols + 4).min(shown.len());
    let step = card_w + gap;
    let over_x = if mobile { home.games_over.offset } else { 0.0 };
    let cull_pad = card_w * 0.25 + 16.0 * u;
    let mut deferred_focused: Option<(usize, Rect, usize)> = None;
    let min_hit = if mobile { 36.0 * u } else { 1.0 };

    for (at, &group_at) in shown.iter().enumerate().take(end).skip(start) {
        let x = strip.x + (at as f32 - vis_top) * step - over_x;
        let base_rect = Rect::new(x, base_y, card_w, frame_h);
        if base_rect.x + base_rect.w <= clip_r.x - cull_pad
            || base_rect.x >= clip_r.x + clip_r.w + cull_pad
        {
            continue;
        }
        if at == home.chosen {
            deferred_focused = Some((at, base_rect, group_at));
            continue;
        }
        let focus_t = home.anim.card_focus_t(at, home.chosen, gpu);
        let zoom = 1.0 + zoom_delta * focus_t;
        let lift = lift_px * focus_t;
        let draw_r =
            scale_rect(Rect::new(base_rect.x, base_rect.y + lift, base_rect.w, base_rect.h), zoom);
        let group = home.groups[group_at].clone();
        let is_fav = home.is_group_favorite(&group);
        let game = home.entry(group.chosen()).clone();
        let ver_count = home.groups[group_at].versions.len();
        draw_deck_cover_card(
            home, canvas, draw_r, &game, is_fav, ver_count, false, focus_t, caption_h, u,
        );
        push_clipped_hit(
            &mut home.hits,
            Rect::new(base_rect.x, strip.y, base_rect.w, strip.h),
            clip_r,
            min_hit,
            Hit::Game(at),
        );
    }

    // Draw focused card LAST so its GPU mini-zoom & glow pop cleanly over neighbors!
    if let Some((at, base_rect, group_at)) = deferred_focused {
        let focus_t = home.anim.card_focus_t(at, home.chosen, gpu);
        let zoom = 1.0 + zoom_delta * focus_t;
        let lift = lift_px * focus_t;
        let draw_r =
            scale_rect(Rect::new(base_rect.x, base_rect.y + lift, base_rect.w, base_rect.h), zoom);
        let group = home.groups[group_at].clone();
        let is_fav = home.is_group_favorite(&group);
        let game = home.entry(group.chosen()).clone();
        let ver_count = home.groups[group_at].versions.len();
        draw_deck_cover_card(
            home, canvas, draw_r, &game, is_fav, ver_count, true, focus_t, caption_h, u,
        );
        push_clipped_hit(
            &mut home.hits,
            Rect::new(draw_r.x, strip.y, draw_r.w, strip.h),
            clip_r,
            min_hit,
            Hit::Game(at),
        );
    }
    canvas.pop_clip();
}

/// View 2 (Hero Banner): Framed widescreen Hero Banner (`ArtSlot::Hero` + Logo) above an uncropped
/// Cover/Icon shelf (`ArtSlot::Cover`), avoiding redundant Hero art in both places.
fn draw_deck_hero_banner_view(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let shown = home.visible();
    let pad_x = 32.0 * u;
    let strip_h = (area.h * 0.44).clamp(198.0 * u, 286.0 * u);
    let hdr_h = 30.0 * u;
    let stage_h = (area.h - strip_h - hdr_h - 6.0 * u).max(200.0 * u);

    let stage = Rect::new(area.x, area.y, area.w, stage_h);
    draw_deck_hero_stage(home, canvas, stage, HeroMode::Banner, false, u);

    let hdr = Rect::new(area.x + pad_x, stage.y + stage.h + 2.0 * u, area.w - pad_x * 2.0, hdr_h);
    draw_rail_header(home, canvas, hdr, shown.len(), true, u);

    let strip_y = hdr.y + hdr.h + 4.0 * u;
    let strip = Rect::new(
        area.x + pad_x,
        strip_y,
        area.w - pad_x * 2.0,
        (area.y + area.h - strip_y).max(120.0 * u),
    );
    canvas.push_region(UiRegionKind::Library, "deck_hero_shelf", "Cover Shelf", strip);
    home.mobile_carousel_rect = strip;
    draw_deck_portrait_carousel(home, canvas, strip, &shown, false, u);
}

/// Slim single-row inspector strip for Big Grid so the cover wall gets 2.5 to 3+ full rows
/// instead of losing half the viewport to a full Hero stage.
fn draw_deck_slim_inspector(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    bar: Rect,
    count: usize,
    mobile: bool,
    u: f32,
) {
    let Some(group) = home.chosen_group().cloned() else { return };
    canvas.push_region(UiRegionKind::Details, "deck_slim_inspector", "Selected Game", bar);
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let glass = if light { Rgba(255, 255, 255, 214) } else { Rgba(15, 22, 38, 198) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 30) };
    let game = home.entry(group.chosen()).clone();
    let display = home.display_name(&game);
    let is_fav = home.is_group_favorite(&group);
    let (facts, _) = home.facts_of(&game);
    let sys = &SYSTEMS[game.system];

    let rad = 14.0 * u;
    canvas.rounded(bar, rad, glass);
    if !mobile && bar.w >= 480.0 * u {
        let hero_img = home.hero_of(&game);
        let hero_w = bar.w * 0.56;
        let hero_r = Rect::new(bar.x + bar.w - hero_w, bar.y, hero_w, bar.h);
        let _ = crate::style::draw_blended_hero(
            canvas,
            hero_r,
            rad,
            hero_img.as_deref(),
            home.anim.prev_hero.as_deref(),
            &home.anim,
            if light { 0.22 } else { 0.40 },
            [0.68, 0.0, 0.0, 0.0],
        );
    }
    canvas.outline(bar, rad, 1.0, border);

    let pad = 10.0 * u;
    let btn_h = if mobile {
        (bar.h - 10.0 * u).clamp(38.0 * u, 42.0 * u)
    } else {
        (bar.h - 14.0 * u).clamp(30.0 * u, 36.0 * u)
    };
    let btn_y = bar.y + (bar.h - btn_h) * 0.5;
    let cy = bar.y + bar.h * 0.5;

    // Where the bar is short, Actions is its three dots.
    let wide = !mobile && bar.w >= 620.0 * u;
    home.deck_nav.has_details = true;
    home.deck_nav.is_slim_grid = true;
    home.deck_nav.details_two_rows = false;
    home.deck_nav.details_max = 2;

    // Right side: compact Play + Favorite + Actions (drawn right-to-left: Actions=2, Fav=1, Play=0)
    let mut right = bar.x + bar.w - pad;
    if !home.picker_hides(Hit::DetailActions) {
        let act_w = if wide { 88.0 * u } else { btn_h };
        let ar = Rect::new(right - act_w, btn_y, act_w, btn_h);
        let act_foc = home.focus == FocusZone::Details(2);
        canvas.rounded(ar, btn_h * 0.5, c.raised);
        if act_foc {
            crate::style::draw_focus_ring(canvas, ar, btn_h * 0.5, c.accent, &theme, u);
        } else {
            canvas.outline(ar, btn_h * 0.5, 1.0, border);
        }
        home.text.draw_centred(
            canvas,
            (ar.x + ar.w * 0.5, cy + 4.2 * u),
            if wide { crate::i18n::t("common.actions") } else { ui::DOTS },
            if wide { 12.0 * u } else { 15.0 * u },
            if wide { Face::Bold } else { Face::Icons },
            c.text,
        );
        home.hits.push((ar, Hit::DetailActions));
        right = ar.x - 6.0 * u;
    }
    if !home.picker_hides(Hit::DetailFavorite) {
        let fav_col = Rgba::hex(0xf5b942);
        let fr = Rect::new(right - btn_h, btn_y, btn_h, btn_h);
        let fav_foc = home.focus == FocusZone::Details(1);
        canvas.rounded(fr, btn_h * 0.5, if is_fav { fav_col.alpha(38) } else { c.raised });
        if fav_foc {
            crate::style::draw_focus_ring(canvas, fr, btn_h * 0.5, c.accent, &theme, u);
        } else {
            canvas.outline(fr, btn_h * 0.5, 1.0, if is_fav { fav_col } else { border });
        }
        home.text.draw_centred(
            canvas,
            (fr.x + fr.w * 0.5, cy + 4.5 * u),
            ui::STAR,
            13.0 * u,
            Face::Icons,
            if is_fav { fav_col } else { c.dim },
        );
        home.hits.push((fr, Hit::DetailFavorite));
        right = fr.x - 6.0 * u;
    }

    let (primary_hit, play_lbl) = home.primary_launch();
    let play_w = (home.text.width(play_lbl, 12.5 * u, Face::Bold) + 34.0 * u).max(if mobile {
        76.0 * u
    } else {
        64.0 * u
    });
    for (lbl, hit, slot) in home.extra_launch_buttons().into_iter().rev() {
        let sw = (home.text.width(lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(58.0 * u);
        let sr = Rect::new(right - sw, btn_y, sw, btn_h);
        let foc = home.focus == FocusZone::Launch(slot);
        draw_launch_pill(canvas, &mut home.text, sr, lbl, 12.0 * u, foc, &theme, u);
        home.hits.push((sr, hit));
        right = sr.x - 6.0 * u;
    }
    let pr = Rect::new(right - play_w, btn_y, play_w, btn_h);
    let play_foc = home.focus == FocusZone::Details(0);
    canvas.rounded(pr, btn_h * 0.5, c.accent);
    if play_foc {
        crate::style::draw_focus_ring(canvas, pr, btn_h * 0.5, Rgba::hex(0xffffff), &theme, u);
    }
    let ps = pr.x + 11.0 * u;
    home.text.draw(canvas, (ps, cy + 4.5 * u), ui::PLAY, 12.5 * u, Face::Icons, c.on_accent);
    home.text.draw(
        canvas,
        (ps + 15.0 * u, cy + 4.5 * u),
        play_lbl,
        12.5 * u,
        Face::Bold,
        c.on_accent,
    );
    home.hits.push((pr, primary_hit));
    right = pr.x - 10.0 * u;

    // Left side: console badge + title + compact metadata + collection count chip
    let mut lx = bar.x + pad;
    let scode = short_system_code(sys.folder);
    let has_ic = home.logos.systems[game.system].is_some();
    let chip_h = 22.0 * u;
    let chip_w = home.text.width(scode, 10.5 * u, Face::Bold)
        + 14.0 * u
        + if has_ic { 16.0 * u } else { 0.0 };
    let chip_r = Rect::new(lx, cy - chip_h * 0.5, chip_w, chip_h);
    canvas.rounded(chip_r, chip_h * 0.5, c.system(game.system).alpha(44));
    canvas.outline(chip_r, chip_h * 0.5, 1.0, c.system(game.system).alpha(160));
    let mut cx = chip_r.x + 7.0 * u;
    if let Some(im) = &home.logos.systems[game.system] {
        canvas.image(Rect::new(cx, cy - 6.5 * u, 13.0 * u, 13.0 * u), im, 1.0);
        cx += 16.0 * u;
    }
    home.text.draw(canvas, (cx, cy + 3.8 * u), scode, 10.5 * u, Face::Bold, c.text);
    lx += chip_w + 10.0 * u;

    let cnt_lbl = if count == 1 { "1 title".to_owned() } else { format!("{count} titles") };
    let cnt_w =
        if !mobile { home.text.width(&cnt_lbl, 11.0 * u, Face::MonoBold) + 16.0 * u } else { 0.0 };
    let text_right = (right - cnt_w - if cnt_w > 0.0 { 10.0 * u } else { 0.0 }).max(lx + 40.0 * u);

    let tfit = home.text.fit(
        &display,
        if mobile { 14.0 * u } else { 15.5 * u },
        Face::Bold,
        text_right - lx,
    );
    let tw = home.text.draw(
        canvas,
        (lx, cy + 5.2 * u),
        &tfit,
        if mobile { 14.0 * u } else { 15.5 * u },
        Face::Bold,
        c.text,
    );
    lx += tw + 10.0 * u;

    if !mobile && lx + 70.0 * u < text_right {
        let mut meta_bits = Vec::new();
        if let Some(yr) = facts.as_ref().and_then(|f| f.year.as_ref()) {
            meta_bits.push(yr.value.to_string());
        }
        if let Some((st, _)) = facts.as_ref().and_then(|f| f.stage.as_ref()) {
            meta_bits.push(st.words().to_owned());
        }
        if !meta_bits.is_empty() {
            let mtxt = format!("·  {}", meta_bits.join("  ·  "));
            let mfit = home.text.fit(&mtxt, 12.0 * u, Face::Regular, text_right - lx);
            home.text.draw(canvas, (lx, cy + 4.5 * u), &mfit, 12.0 * u, Face::Regular, c.dim);
        }
    }

    if cnt_w > 0.0 && right - cnt_w > bar.x + pad + chip_w + 80.0 * u {
        let cr = Rect::new(right - cnt_w, cy - 10.0 * u, cnt_w, 20.0 * u);
        canvas.rounded(cr, 10.0 * u, c.raised.alpha(190));
        home.text.draw_centred(
            canvas,
            (cr.x + cr.w * 0.5, cy + 3.8 * u),
            &cnt_lbl,
            10.5 * u,
            Face::MonoBold,
            c.dim,
        );
    }
}

/// View 3 (Big Grid): Slim single-row inspector bar + full-viewport multi-row cover art wall!
fn draw_deck_grid_view(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let shown = home.visible();
    let pad_x = 32.0 * u;
    let bar_h = 48.0 * u;

    let bar = Rect::new(area.x + pad_x, area.y + 4.0 * u, area.w - pad_x * 2.0, bar_h);
    draw_deck_slim_inspector(home, canvas, bar, shown.len(), false, u);

    let grid_y = bar.y + bar.h + 2.0 * u;
    let grid_area = Rect::new(
        area.x + pad_x,
        grid_y,
        area.w - pad_x * 2.0,
        (area.y + area.h - grid_y).max(120.0 * u),
    );
    canvas.push_region(UiRegionKind::Library, "deck_grid", "Big Grid", grid_area);
    draw_deck_grid_inner(home, canvas, grid_area, &shown, false, u);
}

/// Shared DECK portrait cover grid used by Desktop (`Big Grid`) and Mobile (`Big Grid`).
pub(crate) fn draw_deck_grid_inner(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    area: Rect,
    shown: &[usize],
    mobile: bool,
    u: f32,
) {
    let gpu = canvas.is_gpu();
    let gap = if mobile { 12.0 * u } else { 14.0 * u };
    let caption_h = if mobile { 28.0 * u } else { 30.0 * u };
    let cols = if mobile {
        if area.w >= 760.0 * u {
            6
        } else if area.w >= 540.0 * u {
            4
        } else if area.w >= 390.0 * u {
            3
        } else {
            2
        }
    } else {
        (((area.w + gap) / (136.0 * u + gap)).floor() as usize).max(3)
    };
    let zoom_delta = 0.04f32;
    let lift_px = 4.0 * u;
    let ring_pad = 5.0 * u;
    // Leave full clearance for the 16*u focus halo and shadow so top-row & edge tiles are never
    // sliced by a hard cutoff line.
    let glow_pad = 18.0 * u;
    let raw_tile_w = (area.w - gap * (cols.saturating_sub(1) as f32)) / cols as f32;
    let zoom_pad_x = (raw_tile_w * (zoom_delta * 0.5) + ring_pad).ceil();
    let clip_pad_x = (raw_tile_w * (zoom_delta * 0.5) + glow_pad).ceil().min(area.x);
    let inner_pad_x = (zoom_pad_x - clip_pad_x).max(0.0);
    let grid_x = area.x + inner_pad_x;
    let grid_w = (area.w - inner_pad_x * 2.0).max(80.0 * u);
    let tile_w = (grid_w - gap * (cols.saturating_sub(1) as f32)) / cols as f32;
    let frame_h = tile_w * 1.32;
    let zoom_pad_y = (lift_px + frame_h * (zoom_delta * 0.5) + glow_pad).ceil();
    let step_y = frame_h + caption_h + gap;
    home.scroll_step_px = step_y;

    let total_rows = shown.len().div_ceil(cols);
    let avail_h = (area.h - zoom_pad_y).max(step_y);
    let rows_fit = ((avail_h + gap) / step_y).max(1.0);
    home.seen = (rows_fit.floor().max(1.0) as usize, cols);
    let max_top = (total_rows as f32 - rows_fit).max(0.0);
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    let vis_top = if gpu { home.anim.scroll.value().clamp(0.0, max_top) } else { home.top };

    let clip_r = Rect::new(0.0, area.y, canvas.size().0, area.h);
    canvas.push_scroll_clip(clip_r);
    let first = vis_top.floor().max(0.0) as usize;
    let start_row = first.saturating_sub(2);
    let end_row = (first + rows_fit.ceil() as usize + 4).min(total_rows);
    let over_y = if mobile { home.games_over.offset } else { 0.0 };
    let cull_pad = 24.0 * u;
    let mut deferred_focused: Option<(usize, Rect, usize)> = None;
    let min_hit = if mobile { 36.0 * u } else { 1.0 };

    for (at, &group_at) in
        shown.iter().enumerate().take((end_row * cols).min(shown.len())).skip(start_row * cols)
    {
        let (abs_row, col) = (at / cols, at % cols);
        let x = grid_x + col as f32 * (tile_w + gap);
        let y = area.y + zoom_pad_y + (abs_row as f32 - vis_top) * step_y - over_y;
        let base_r = Rect::new(x, y, tile_w, frame_h);
        if base_r.y + frame_h + caption_h <= area.y - cull_pad
            || base_r.y >= area.y + area.h + cull_pad
        {
            continue;
        }
        if at == home.chosen {
            deferred_focused = Some((at, base_r, group_at));
            continue;
        }
        let focus_t = home.anim.card_focus_t(at, home.chosen, gpu);
        let draw_r = scale_rect(
            Rect::new(base_r.x, base_r.y - lift_px * focus_t, base_r.w, base_r.h),
            1.0 + zoom_delta * focus_t,
        );
        let group = home.groups[group_at].clone();
        let is_fav = home.is_group_favorite(&group);
        let game = home.entry(group.chosen()).clone();
        let ver_count = home.groups[group_at].versions.len();
        draw_deck_cover_card(
            home, canvas, draw_r, &game, is_fav, ver_count, false, focus_t, caption_h, u,
        );
        push_clipped_hit(
            &mut home.hits,
            Rect::new(base_r.x, base_r.y, base_r.w, frame_h + caption_h),
            area,
            min_hit,
            Hit::Game(at),
        );
    }

    if let Some((at, base_r, group_at)) = deferred_focused {
        let focus_t = home.anim.card_focus_t(at, home.chosen, gpu);
        let draw_r = scale_rect(
            Rect::new(base_r.x, base_r.y - lift_px * focus_t, base_r.w, base_r.h),
            1.0 + zoom_delta * focus_t,
        );
        let group = home.groups[group_at].clone();
        let is_fav = home.is_group_favorite(&group);
        let game = home.entry(group.chosen()).clone();
        let ver_count = home.groups[group_at].versions.len();
        draw_deck_cover_card(
            home, canvas, draw_r, &game, is_fav, ver_count, true, focus_t, caption_h, u,
        );
        push_clipped_hit(
            &mut home.hits,
            Rect::new(draw_r.x, draw_r.y, draw_r.w, draw_r.h + caption_h),
            area,
            min_hit,
            Hit::Game(at),
        );
    }
    let fade_h = 22.0 * u;
    let top_fade = fade_h * ((vis_top * step_y + over_y) / fade_h).clamp(0.0, 1.0);
    let bot_fade = fade_h * (((max_top - vis_top) * step_y - over_y) / fade_h).clamp(0.0, 1.0);
    crate::style::draw_scroll_edge_fade(
        canvas,
        clip_r,
        home.theme.colours.background,
        [0.0, top_fade, 0.0, bot_fade],
    );
    canvas.pop_clip();
}

/// View 4 (Couch List): Compact Hero stage header + full-width single-column Couch List.
fn draw_deck_couch_list_view(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let shown = home.visible();
    let pad_x = 32.0 * u;
    let stage_h = (158.0 * u).min(area.h * 0.34);
    let hdr_h = 28.0 * u;

    let stage = Rect::new(area.x, area.y, area.w, stage_h);
    draw_deck_hero_stage(home, canvas, stage, HeroMode::Compact, false, u);

    let hdr = Rect::new(area.x + pad_x, stage.y + stage.h + 2.0 * u, area.w - pad_x * 2.0, hdr_h);
    draw_rail_header(home, canvas, hdr, shown.len(), false, u);

    let list_area = Rect::new(
        area.x + pad_x,
        hdr.y + hdr.h + 6.0 * u,
        area.w - pad_x * 2.0,
        (area.y + area.h - (hdr.y + hdr.h + 6.0 * u)).max(100.0 * u),
    );
    canvas.push_region(UiRegionKind::Library, "deck_list", "Couch List", list_area);
    draw_deck_couch_list_inner(home, canvas, list_area, &shown, false, u);
}

/// Shared DECK full-width Couch List rows used by Desktop and Mobile.
pub(crate) fn draw_deck_couch_list_inner(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    area: Rect,
    shown: &[usize],
    mobile: bool,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let gpu = canvas.is_gpu();
    let glass = if light { Rgba(255, 255, 255, 212) } else { Rgba(15, 22, 38, 198) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 28) };

    let row_h = if mobile { 68.0 * u } else { 72.0 * u };
    let gap = 10.0 * u;
    let zoom_delta = 0.01f32;
    let ring_pad = 4.0 * u;
    let glow_pad = 15.0 * u;
    let zoom_pad_x = (area.w * (zoom_delta * 0.5) + ring_pad).ceil();
    let zoom_pad_y = (row_h * (zoom_delta * 0.5) + glow_pad).ceil();
    let row_x = area.x + zoom_pad_x;
    let row_w = (area.w - zoom_pad_x * 2.0).max(120.0 * u);
    let step = row_h + gap;
    home.scroll_step_px = step;

    let avail_h = (area.h - zoom_pad_y).max(step);
    let rows_fit = ((avail_h + gap) / step).max(1.0);
    home.seen = (rows_fit.floor().max(1.0) as usize, 1);
    let max_top = (shown.len() as f32 - rows_fit).max(0.0);
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    let vis_top = if gpu { home.anim.scroll.value().clamp(0.0, max_top) } else { home.top };

    let clip_r = Rect::new(0.0, area.y, canvas.size().0, area.h);
    canvas.push_scroll_clip(clip_r);
    let first = vis_top.floor().max(0.0) as usize;
    let start = first.saturating_sub(2);
    let end = (first + rows_fit.ceil() as usize + 4).min(shown.len());
    let over_y = if mobile { home.games_over.offset } else { 0.0 };
    let cull_pad = 24.0 * u;
    let show_meta_cols = !mobile && row_w >= 680.0 * u;
    let min_hit = if mobile { 36.0 * u } else { 1.0 };

    for (line, &group_at) in shown.iter().enumerate().take(end).skip(start) {
        let y = area.y + zoom_pad_y + (line as f32 - vis_top) * step - over_y;
        let base_row = Rect::new(row_x, y, row_w, row_h);
        if base_row.y + row_h <= area.y - cull_pad || base_row.y >= area.y + area.h + cull_pad {
            continue;
        }
        let active = line == home.chosen;
        let focus_t = home.anim.card_focus_t(line, home.chosen, gpu);
        let row = if gpu && focus_t > 0.01 {
            scale_rect(base_row, 1.0 + zoom_delta * focus_t)
        } else {
            base_row
        };
        let group = home.groups[group_at].clone();
        let is_fav = home.is_group_favorite(&group);
        let entry = home.entry(group.chosen()).clone();
        let facts = home.facts_only_of(&entry);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let dev = facts
            .as_ref()
            .and_then(|f| f.developer.as_ref().or(f.publisher.as_ref()))
            .map(|d| d.value.as_str());

        let rad = 16.0 * u;
        if active || focus_t > 0.05 {
            let glow_a = fade_alpha(120, focus_t.max(if active { 1.0 } else { 0.0 }));
            canvas.focus_glow(row, rad, 14.0 * u, c.accent.alpha(glow_a));
        }
        canvas.rounded(row, rad, if active { c.raised } else { glass });
        if active || focus_t > 0.05 {
            let glow_col =
                c.accent.alpha(fade_alpha(255, focus_t.max(if active { 1.0 } else { 0.0 })));
            canvas.outline(row, rad, 2.4 * u, glow_col);
        } else {
            canvas.outline(row, rad, 1.0, border);
        }

        // Cover thumbnail on left
        let thumb_h = row.h - 14.0 * u;
        let thumb_w = (thumb_h * 0.78).max(40.0 * u);
        let thumb = Rect::new(row.x + 12.0 * u, row.y + 7.0 * u, thumb_w, thumb_h);
        super::draw_mini_thumb(home, canvas, thumb, &entry, 9.0 * u, u);

        // Right-aligned glowing `▶ Play` pill button
        let play_w = if mobile { 82.0 * u } else { 94.0 * u };
        let play_h = if mobile { 40.0 * u } else { 36.0 * u };
        let play_r = Rect::new(
            row.x + row.w - play_w - 14.0 * u,
            row.y + (row.h - play_h) * 0.5,
            play_w,
            play_h,
        );
        canvas.rounded(play_r, 11.0 * u, c.accent);
        let pl_sz = 13.0 * u;
        let play_lbl = crate::i18n::t("common.play");
        let pw_txt = home.text.width(play_lbl, pl_sz, Face::Bold);
        let ps = play_r.x + (play_r.w - (14.0 * u + pw_txt)) * 0.5;
        home.text.draw(
            canvas,
            (ps, play_r.y + play_h * 0.5 + 4.5 * u),
            ui::PLAY,
            13.0 * u,
            Face::Icons,
            c.on_accent,
        );
        home.text.draw(
            canvas,
            (ps + 16.0 * u, play_r.y + play_h * 0.5 + 4.5 * u),
            play_lbl,
            pl_sz,
            Face::Bold,
            c.on_accent,
        );

        // Optional desktop middle metadata columns: [SNES chip]  [PLAYABLE pill]  [Plays]
        let mut right_edge = play_r.x - 14.0 * u;
        if show_meta_cols {
            let plays_lbl = if entry.plays == 0 {
                "New".to_owned()
            } else if entry.plays == 1 {
                "1 Play".to_owned()
            } else {
                format!("{} Plays", entry.plays)
            };
            let pl_col_w = 78.0 * u;
            home.text.draw(
                canvas,
                (right_edge - pl_col_w, row.y + row.h * 0.5 + 4.2 * u),
                &plays_lbl,
                12.0 * u,
                Face::MonoBold,
                c.dim,
            );
            right_edge -= pl_col_w + 14.0 * u;

            let st_col_w = 104.0 * u;
            if let Some(st) = stage {
                let col = c.stages[st.at()];
                let lbl = st.words().to_ascii_uppercase();
                let sw = (home.text.width(&lbl, 10.8 * u, Face::Bold) + 20.0 * u).min(st_col_w);
                let sr = Rect::new(
                    right_edge - st_col_w,
                    row.y + (row.h - 24.0 * u) * 0.5,
                    sw,
                    24.0 * u,
                );
                canvas.rounded(sr, 12.0 * u, col.alpha(if light { 28 } else { 40 }));
                canvas.outline(sr, 12.0 * u, 1.0, col.alpha(180));
                home.text.draw_centred(
                    canvas,
                    (sr.x + sr.w * 0.5, sr.y + 15.5 * u),
                    &lbl,
                    10.8 * u,
                    Face::Bold,
                    if light { col.darken(0.24) } else { col.lighten(0.25) },
                );
            }
            right_edge -= st_col_w + 14.0 * u;

            // System / subsystem chip
            let sys_col_w = 104.0 * u;
            let scode = entry.subsystem().short;
            let has_ic = home.logos.systems[entry.system].is_some();
            let chip_w = (home.text.width(scode, 11.5 * u, Face::Bold)
                + 20.0 * u
                + if has_ic { 18.0 * u } else { 0.0 })
            .min(sys_col_w);
            let cr = Rect::new(
                right_edge - sys_col_w,
                row.y + (row.h - 26.0 * u) * 0.5,
                chip_w,
                26.0 * u,
            );
            canvas.rounded(cr, 13.0 * u, c.background.alpha(175));
            canvas.outline(cr, 13.0 * u, 1.0, border);
            let mut ctx_x = cr.x + 9.0 * u;
            if let Some(im) = &home.logos.systems[entry.system] {
                canvas.image(Rect::new(ctx_x, cr.y + 6.0 * u, 14.0 * u, 14.0 * u), im, 1.0);
                ctx_x += 18.0 * u;
            }
            home.text.draw(canvas, (ctx_x, cr.y + 16.5 * u), scode, 11.5 * u, Face::Bold, c.text);
            right_edge -= sys_col_w + 14.0 * u;
        }

        // Title + Subtitle
        let mut tx = thumb.x + thumb.w + 14.0 * u;
        let max_tw = (right_edge - tx).max(60.0 * u);
        if is_fav {
            home.text.draw(
                canvas,
                (tx, row.y + 29.0 * u),
                ui::STAR,
                14.5 * u,
                Face::Icons,
                Rgba::hex(0xfbbf24),
            );
            tx += 19.0 * u;
        }
        let name = home.display_name(&entry);
        let tfit = home.text.fit(&name, 15.5 * u, Face::Bold, (right_edge - tx).max(40.0 * u));
        home.text.draw(canvas, (tx, row.y + 29.0 * u), &tfit, 15.5 * u, Face::Bold, c.text);

        let mut sub_parts = Vec::new();
        let entry_sub = entry.subsystem();
        sub_parts.push(entry_sub.label.to_owned());
        sub_parts.push(entry.file_format().into_owned());
        if let Some(d) = dev {
            sub_parts.push(d.to_owned());
        }
        if let Some(yr) = year {
            sub_parts.push(yr.to_string());
        }
        if group.versions.len() > 1 {
            sub_parts.push(format!("{} ver", group.versions.len()));
        }
        let sub = sub_parts.join("  ·  ");
        let sfit = home.text.fit(&sub, 12.0 * u, Face::Regular, max_tw);
        home.text.draw(
            canvas,
            (thumb.x + thumb.w + 14.0 * u, row.y + 50.0 * u),
            &sfit,
            12.0 * u,
            Face::Regular,
            c.dim,
        );

        push_clipped_hit(
            &mut home.hits,
            Rect::new(base_row.x, base_row.y, play_r.x - base_row.x, base_row.h),
            area,
            min_hit,
            Hit::Game(line),
        );
        push_clipped_hit(
            &mut home.hits,
            Rect::new(play_r.x, base_row.y, base_row.x + base_row.w - play_r.x, base_row.h),
            area,
            min_hit,
            Hit::GamePlay(line),
        );
    }
    let fade_h = 20.0 * u;
    let top_fade = fade_h * ((vis_top * step + over_y) / fade_h).clamp(0.0, 1.0);
    let bot_fade = fade_h * (((max_top - vis_top) * step - over_y) / fade_h).clamp(0.0, 1.0);
    crate::style::draw_scroll_edge_fade(
        canvas,
        clip_r,
        c.background,
        [0.0, top_fade, 0.0, bot_fade],
    );
    canvas.pop_clip();
}

/// Portrait DECK cover card matching `deck-desktop-carousel.png` & `deck-desktop-grid.png`:
/// crisp rounded artwork frame, top-left compatibility dot, top-right favorite star badge,
/// bottom-left frosted system chip, glowing 3px focus ring, and clean caption below the frame!
#[allow(clippy::too_many_arguments)]
fn draw_deck_cover_card(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    frame: Rect,
    game: &crate::library::Entry,
    is_fav: bool,
    versions_count: usize,
    active: bool,
    focus_t: f32,
    caption_h: f32,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let gpu = canvas.is_gpu();
    let r = 15.0 * u;
    let display = home.display_name(game);
    let (facts, pic) = home.facts_of(game);
    let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
    let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
    let sys = &SYSTEMS[game.system];
    let sys_col = c.system(game.system);

    if gpu {
        if active || focus_t > 0.08 {
            canvas.focus_glow(
                frame,
                r,
                16.0 * u,
                c.accent.alpha(fade_alpha(135, focus_t.max(if active { 1.0 } else { 0.0 }))),
            );
        } else {
            canvas.shadow(frame, r, 10.0 * u, 4.0 * u, Rgba(0, 0, 0, 78));
        }
    }

    if let Some(img) = pic {
        let light = crate::style::is_light(c.background);
        let cover_bg = if light { c.raised } else { Rgba(12, 18, 32, 244) };
        let a = home.anim.art_alpha(img.tex_id(), gpu);
        draw_contained_cover_alpha(canvas, frame, r, &img, cover_bg, 3.0 * u, a);
    } else {
        crate::style::draw_no_art_card(
            canvas,
            &mut home.text,
            frame,
            &display,
            sys.label,
            short_system_code(sys.folder),
            year,
            home.logos.systems[game.system].as_ref(),
            sys_col,
            &theme,
            u,
            false,
        );
    }

    // Top-left compatibility stage dot (`compat-dot`)
    if let Some(st) = stage {
        let dot_col = c.stages[st.at()];
        let dc = (frame.x + 14.0 * u, frame.y + 14.0 * u);
        canvas.circle(dc, 6.2 * u, Rgba(8, 12, 22, 220));
        canvas.circle(dc, 4.5 * u, dot_col);
    }

    // Top-right favorite star badge (`fav-badge`)
    if is_fav {
        let bs = 22.0 * u;
        let fr = Rect::new(frame.x + frame.w - bs - 8.0 * u, frame.y + 8.0 * u, bs, bs);
        canvas.rounded(fr, bs * 0.5, Rgba(10, 14, 26, 190));
        home.text.draw_centred(
            canvas,
            (fr.x + fr.w * 0.5, fr.y + fr.h * 0.5 + 4.2 * u),
            ui::STAR,
            12.0 * u,
            Face::Icons,
            Rgba::hex(0xfbbf24),
        );
    }

    // Bottom-left frosted dark system chip (`[icon] SNES`), clipped smoothly by outer scroll clip.
    let scode = short_system_code(sys.folder);
    let has_ic = home.logos.systems[game.system].is_some();
    let chip_h = 20.0 * u;
    let chip_w = (home.text.width(scode, 9.8 * u, Face::Bold)
        + 14.0 * u
        + if has_ic { 15.0 * u } else { 0.0 })
    .min(frame.w - 16.0 * u);
    let cr = Rect::new(frame.x + 8.0 * u, frame.y + frame.h - chip_h - 8.0 * u, chip_w, chip_h);
    canvas.rounded(cr, 7.0 * u, Rgba(10, 14, 26, 206));
    canvas.outline(cr, 7.0 * u, 1.0, Rgba(255, 255, 255, 36));
    let mut ctx_x = cr.x + 6.0 * u;
    if let Some(im) = &home.logos.systems[game.system] {
        canvas.image(Rect::new(ctx_x, cr.y + 3.5 * u, 12.5 * u, 12.5 * u), im, 1.0);
        ctx_x += 15.5 * u;
    }
    home.text.draw(
        canvas,
        (ctx_x, cr.y + 13.5 * u),
        scode,
        9.8 * u,
        Face::Bold,
        Rgba::hex(0xf8fafc),
    );
    crate::shells::draw_versions_badge(
        canvas,
        &mut home.text,
        frame,
        versions_count,
        true,
        &theme,
        u,
    );

    // Glowing 3px 10-foot focus ring (GPU SDF glow or CPU 3-ring alpha glow)!
    if active || focus_t > 0.05 {
        let col = c.accent.alpha(fade_alpha(255, focus_t.max(if active { 1.0 } else { 0.0 })));
        crate::style::draw_focus_ring(canvas, frame, r, col, &theme, u);
    } else {
        canvas.outline(frame, r, 1.2, Rgba(255, 255, 255, 30));
    }

    // Caption below the cover frame (Title + `1994 · Playable`), clipped smoothly by outer scroll clip.
    if caption_h >= 18.0 * u {
        let cap_x = frame.x + 2.0 * u;
        let cap_w = (frame.w - 4.0 * u).max(24.0 * u);
        let cap_y = frame.y + frame.h + 15.0 * u;
        let tfit = home.text.fit(&display, 13.0 * u, Face::Bold, cap_w);
        home.text.draw(canvas, (cap_x, cap_y), &tfit, 13.0 * u, Face::Bold, c.text);

        let sub_y = cap_y + 15.0 * u;
        if caption_h >= 28.0 * u {
            let mut sub_bits = Vec::new();
            if let Some(yr) = year {
                sub_bits.push(yr.to_string());
            }
            if let Some(st) = stage {
                sub_bits.push(st.words().to_owned());
            } else {
                sub_bits.push(sys.label.to_owned());
            }
            let sub_raw = sub_bits.join("  ·  ");
            let sfit = home.text.fit(&sub_raw, 11.0 * u, Face::Regular, cap_w);
            home.text.draw(canvas, (cap_x, sub_y), &sfit, 11.0 * u, Face::Regular, c.dim);
        }
    }
}

/// Floating centered clickable glass bottom prompt capsule (`(A) Play  (X) Versions ...`).
fn draw_floating_prompt_capsule(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    size: (f32, f32),
    u: f32,
) {
    let c = home.theme.colours;
    let light = crate::style::is_light(c.background);
    let glass = if light { Rgba(255, 255, 255, 232) } else { Rgba(13, 19, 34, 230) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 38) };
    let cap_h = 38.0 * u;

    // Show toast notice inside the capsule when present.
    if let Some((said, _)) = &home.said {
        let w = (home.text.width(said, 13.5 * u, Face::Bold) + 36.0 * u).min(size.0 - 40.0 * u);
        let r = Rect::new((size.0 - w) * 0.5, size.1 - cap_h - 10.0 * u, w, cap_h);
        if canvas.is_gpu() {
            canvas.shadow(r, cap_h * 0.5, 10.0 * u, 3.0 * u, Rgba(0, 0, 0, 90));
        }
        canvas.rounded(r, cap_h * 0.5, glass);
        canvas.outline(r, cap_h * 0.5, 1.0, c.accent);
        let fit = home.text.fit(said, 13.5 * u, Face::Bold, w - 24.0 * u);
        home.text.draw_centred(
            canvas,
            (r.x + r.w * 0.5, r.y + cap_h * 0.5 + 4.8 * u),
            &fit,
            13.5 * u,
            Face::Bold,
            c.accent,
        );
        return;
    }

    let (_, west_short, _) = home.west_action_label();
    let items: [(&str, Rgba, &str, bool, Hit); 5] = [
        ("A", Rgba::hex(0x22c55e), crate::i18n::t("common.play"), true, Hit::Hint(0)),
        ("X", Rgba::hex(0x3b82f6), west_short, true, Hit::Hint(1)),
        ("Y", Rgba::hex(0xeab308), crate::i18n::t("common.search"), true, Hit::Hint(2)),
        ("Select", c.raised, crate::i18n::t("common.details"), false, Hit::Hint(4)),
        ("Start", c.raised, crate::i18n::t("common.menu"), false, Hit::Hint(3)),
    ];
    let mut total_w = 24.0 * u;
    for (badge, _, lbl, round, _) in items {
        let bw =
            if round { 22.0 * u } else { home.text.width(badge, 11.0 * u, Face::Bold) + 14.0 * u };
        total_w += bw + 6.0 * u + home.text.width(lbl, 12.5 * u, Face::Regular) + 18.0 * u;
    }
    let cap_w = total_w.min(size.0 - 32.0 * u);
    let cap = Rect::new((size.0 - cap_w) * 0.5, size.1 - cap_h - 10.0 * u, cap_w, cap_h);
    canvas.push_region(UiRegionKind::BottomBar, "deck_prompts", "Gamepad Prompts", cap);
    if canvas.is_gpu() {
        canvas.shadow(cap, cap_h * 0.5, 12.0 * u, 4.0 * u, Rgba(0, 0, 0, 100));
    }
    canvas.rounded(cap, cap_h * 0.5, glass);
    canvas.outline(cap, cap_h * 0.5, 1.0, border);

    let mut x = cap.x + 14.0 * u;
    let cy = cap.y + cap.h * 0.5;
    for (badge, col, lbl, round, hit) in items {
        let bw =
            if round { 22.0 * u } else { home.text.width(badge, 11.0 * u, Face::Bold) + 14.0 * u };
        let lw = home.text.width(lbl, 12.5 * u, Face::Regular);
        let item_w = bw + 7.0 * u + lw;
        if x + item_w > cap.x + cap.w - 8.0 * u {
            break;
        }
        let item_r = Rect::new(x - 4.0 * u, cap.y + 3.0 * u, item_w + 8.0 * u, cap.h - 6.0 * u);
        if round {
            canvas.circle((x + bw * 0.5, cy), 10.5 * u, col);
            home.text.draw_centred(
                canvas,
                (x + bw * 0.5, cy + 4.0 * u),
                badge,
                11.0 * u,
                Face::Bold,
                Rgba::hex(0x090d16),
            );
        } else {
            let br = Rect::new(x, cy - 10.5 * u, bw, 21.0 * u);
            canvas.rounded(br, 6.0 * u, col);
            canvas.outline(br, 6.0 * u, 1.0, border);
            home.text.draw_centred(
                canvas,
                (br.x + br.w * 0.5, cy + 4.0 * u),
                badge,
                10.5 * u,
                Face::Bold,
                c.text,
            );
        }
        home.text.draw(
            canvas,
            (x + bw + 7.0 * u, cy + 4.5 * u),
            lbl,
            12.5 * u,
            Face::Regular,
            c.text,
        );
        home.hits.push((item_r, hit));
        x += item_w + 18.0 * u;
    }
}

/// Renders the **DECK Mobile / Handheld UI** matching `deck-big-picture.html` mobile mode:
/// - Compact floating top pill bar (`[icon]` Quick Menu, scrollable system pills, Search, View, Settings)
/// - Adaptive Hero Stage + all 4 DECK views (Carousel, Hero Banner, Big Grid, Couch List)
/// - Persistent Thumb-Zone Bottom Navigation Bar (`Library`, `Systems`, `Search`, `Settings`)
/// - 2-column (or 3-column landscape) Systems touch sheet modal + GPU pop/fade animations.
pub fn draw_mobile(home: &mut Home, canvas: &mut Canvas<'_>, fm: FrameMetrics) {
    let theme = home.theme;
    let c = theme.colours;
    let size = fm.size;
    let safe = fm.safe;
    let u = fm.u;
    home.last_u = u;
    home.hits.clear();
    home.deck_nav = DeckNav::default();
    home.mobile_carousel_rect = Rect::new(0.0, 0.0, 0.0, 0.0);

    let active_sys_col = home
        .chosen_group()
        .map(|g| c.system(g.system))
        .or_else(|| home.active_tab_system().map(|s| c.system(s)))
        .unwrap_or(c.accent);
    let focused_blur = if canvas.is_gpu() {
        home.chosen_group().cloned().and_then(|g| {
            let entry = home.entry(g.chosen()).clone();
            entry
                .identity
                .as_ref()
                .and_then(|id| home.meta.as_mut().and_then(|m| m.hero_blur(entry.system, &id.id)))
        })
    } else {
        None
    };
    let prev_blur = if canvas.is_gpu() { home.anim.prev_blur.clone() } else { None };
    let fade_t = home.anim.hero_in_alpha(canvas.is_gpu());
    crate::style::draw_backdrop_crossfade(
        canvas,
        Rect::new(0.0, 0.0, size.0, size.1),
        &theme,
        u,
        focused_blur.as_deref(),
        prev_blur.as_deref(),
        fade_t,
        active_sys_col,
    );

    let wide_mobile = safe.w >= 640.0 * u;
    let top_h = if wide_mobile { 56.0 * u } else { 54.0 * u };
    // Over the system's keyboard on a phone on its side, the room is the results'.
    let typing_low = home.system_keyboard && safe.h < 300.0 * u;
    let nav_h = if typing_low { 0.0 } else { 62.0 * u };
    let safe_bottom = safe.y + safe.h;
    let nav_top = (safe_bottom - nav_h).max(safe.y + top_h + 100.0 * u);

    let mut cur_y = safe.y + top_h;
    let pad = if wide_mobile { 18.0 * u } else { 14.0 * u };

    if let Some(progress) = crate::shells::scan_of(home) {
        let h = meta_ui::SCAN_STRIP_H * u;
        let bar = Rect::new(safe.x + pad, cur_y + 2.0 * u, safe.w - pad * 2.0, h);
        crate::shells::draw_scan(home, canvas, bar, &progress, u);
        cur_y += h + 6.0 * u;
    }

    // Search input bar + scope toggle when Search is open.
    if home.search.open || !home.search.query.is_empty() {
        let sh = 44.0 * u;
        let sbar = Rect::new(safe.x + pad, cur_y + 2.0 * u, safe.w - pad * 2.0, sh);
        home.draw_mobile_search_bar(canvas, sbar, u);
        cur_y += sh + 6.0 * u;

        let scope_h = 44.0 * u;
        let scope_r = Rect::new(safe.x + pad, cur_y, safe.w - pad * 2.0, scope_h);
        home.draw_mobile_search_scope(canvas, scope_r, u);
        cur_y += scope_h + 6.0 * u;
    }

    let mut body_h = (nav_top - cur_y).max(80.0 * u);

    // Reserve space for the touch/gamepad OSK above the bottom nav bar, then draw the OSK AFTER
    // the search results so cards never paint over the keyboard!
    let keys_area = if home.search.keys.is_some() {
        let kh = (4.0 * 46.0 * u + 16.0 * u).min(body_h * 0.56);
        body_h = (body_h - kh).max(60.0 * u);
        Some(Rect::new(safe.x, cur_y + body_h, safe.w, kh))
    } else {
        None
    };

    let body = Rect::new(safe.x, cur_y, safe.w, body_h);
    if home.library.games.is_empty() {
        home.draw_mobile_empty(canvas, body, fm);
    } else if home.visible().is_empty() {
        let words = if home.search.query.is_empty() {
            "No games in this collection yet".to_owned()
        } else {
            format!("No game matches \"{}\"", home.search.query)
        };
        home.text.draw_centred(
            canvas,
            (body.x + body.w * 0.5, body.y + 64.0 * u),
            &words,
            16.0 * u,
            Face::Regular,
            c.dim,
        );
    } else if keys_area.is_some() {
        let shown = home.visible();
        let list_area = Rect::new(
            body.x + pad,
            body.y + 4.0 * u,
            body.w - pad * 2.0,
            (body.h - 8.0 * u).max(52.0 * u),
        );
        draw_deck_couch_list_inner(home, canvas, list_area, &shown, true, u);
    } else {
        draw_deck_mobile_body(home, canvas, body, wide_mobile, u);
    }

    if let Some(ka) = keys_area {
        canvas.fill(Rect::new(0.0, ka.y, size.0, nav_top - ka.y), c.panel.alpha(248));
        canvas.hairline_h(0.0, ka.y, size.0, c.high);
        home.draw_mobile_keyboard(canvas, ka, u);
    }

    // Floating compact top pill bar drawn over the full-bleed Hero stage!
    let top_r = Rect::new(safe.x, safe.y, safe.w, top_h);
    canvas.push_region(UiRegionKind::TopBar, "deck_mobile_top", "Mobile Top Bar", top_r);
    draw_deck_mobile_topbar(home, canvas, top_r, wide_mobile, u);

    // Floating toast notice clear of the bottom tab bar.
    if home.said.as_ref().is_some_and(|(_, at)| at.elapsed() >= crate::home::SAID) {
        home.said = None;
    }
    if let Some((said, _)) = &home.said {
        let toast_h = 36.0 * u;
        let max_w = (safe.w - pad * 2.0).min(420.0 * u);
        let fitted = home.text.fit(said, 13.0 * u, Face::Bold, max_w - 28.0 * u);
        let tw = (home.text.width(&fitted, 13.0 * u, Face::Bold) + 28.0 * u).min(max_w);
        let tr = Rect::new(safe.x + (safe.w - tw) * 0.5, nav_top - toast_h - 10.0 * u, tw, toast_h);
        if canvas.is_gpu() {
            canvas.shadow(tr, toast_h * 0.5, 10.0 * u, 3.0 * u, Rgba(0, 0, 0, 95));
        }
        canvas.rounded(tr, toast_h * 0.5, c.panel.alpha(242));
        canvas.outline(tr, toast_h * 0.5, 1.2, c.accent);
        home.text.draw_centred(
            canvas,
            (tr.x + tr.w * 0.5, tr.y + tr.h * 0.5 + 4.5 * u),
            &fitted,
            13.0 * u,
            Face::Bold,
            c.accent,
        );
    }

    // Persistent Thumb-Zone Bottom Navigation Bar (`Library`, `Systems`, `Search`, `Settings`).
    if !typing_low {
        let nav = Rect::new(safe.x, nav_top, safe.w, nav_h);
        canvas.push_region(UiRegionKind::BottomBar, "deck_mobile_nav", "Mobile Navigation", nav);
        draw_mobile_bottom_nav(home, canvas, nav, size, u);
    }

    crate::live_rooms::draw_strip(home, canvas, u);

    // Modals & bottom sheets on top of everything.
    let full = Rect::new(0.0, 0.0, size.0, size.1);
    if home.systems_sheet {
        draw_mobile_systems_sheet(home, canvas, fm);
    }
    if home.start_menu.is_some() {
        home.draw_start_menu(canvas, full, u);
    }
    if let Some(menu) = home.context.clone() {
        let mut chits = Vec::new();
        meta_ui::draw_context_menu(
            canvas,
            &mut home.text,
            &theme,
            u,
            full,
            &menu,
            Some(fm.safe),
            &mut chits,
        );
        for (r, h) in chits {
            home.hits.push((r, Hit::Context(h)));
        }
    }
    if home.info_overlay.is_some() {
        home.draw_mobile_detail_sheet(canvas, fm);
    }
    if home.versions.is_some() {
        home.draw_mobile_versions(canvas, fm);
    }
    if let Some(modal) = home.edit_modal.clone() {
        home.hits.push((full, Hit::Edit(EditHit::Outside)));
        let mut ehits = Vec::new();
        meta_ui::draw_edit_modal(canvas, &mut home.text, &theme, u, safe, &modal, &mut ehits);
        for (r, h) in ehits {
            home.hits.push((r, Hit::Edit(h)));
        }
    }
    if let Some(modal) = home.research_modal.clone() {
        home.hits.push((full, Hit::Research(ResearchHit::Outside)));
        let mut rhits = Vec::new();
        meta_ui::draw_research_modal(canvas, &mut home.text, &theme, u, safe, &modal, &mut rhits);
        for (r, h) in rhits {
            home.hits.push((r, Hit::Research(h)));
        }
    }
    if let Some(modal) = home.identify_modal.clone() {
        home.hits.push((full, Hit::Identify(crate::meta_ui::IdentifyHit::Outside)));
        let mut ihits = Vec::new();
        meta_ui::draw_identify_modal(
            canvas,
            &mut home.text,
            &theme,
            u,
            safe,
            &modal,
            home.library.is_working(),
            &mut ihits,
        );
        for (r, h) in ihits {
            home.hits.push((r, Hit::Identify(h)));
        }
    }
    if let Some(mut modal) = home.art_modal.take() {
        home.hits.push((full, Hit::Art(ArtHit::Outside)));
        let mut ahits = Vec::new();
        meta_ui::draw_art_modal(canvas, &mut home.text, &theme, u, safe, &mut modal, &mut ahits);
        for (r, h) in ahits {
            home.hits.push((r, Hit::Art(h)));
        }
        home.art_modal = Some(modal);
    }
    home.draw_transfer(canvas, safe, u);
    home.draw_letter(canvas, safe, u);
    home.draw_save_picker(canvas, full, safe, u);
    crate::live_rooms::draw(home, canvas, full, safe, u);
    if let Some(yes) = home.quit_confirm {
        home.draw_quit_confirm(canvas, full, u, yes);
    }
}

fn draw_deck_mobile_topbar(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    bar: Rect,
    wide_mobile: bool,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let glass = if light { Rgba(255, 255, 255, 232) } else { Rgba(13, 20, 34, 224) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 36) };

    if crate::OWN_WINDOW && !home.is_fullscreen {
        home.hits.push((bar, Hit::TitleBarDrag));
    }

    let pad = if wide_mobile { 16.0 * u } else { 10.0 * u };
    let pill_h = 42.0 * u;
    let py = bar.y + (bar.h - pill_h) * 0.5;
    let cy = py + pill_h * 0.5;
    let baseline = cy + 4.5 * u;

    // Left circular emuforge icon pill -> opens DECK Quick Menu drawer!
    let brand_r = Rect::new(bar.x + pad, py, pill_h, pill_h);
    let brand_foc = home.focus == FocusZone::TopBar(5);
    canvas.rounded(brand_r, pill_h * 0.5, if brand_foc { c.accent.alpha(42) } else { glass });
    if brand_foc {
        crate::style::draw_focus_ring(canvas, brand_r, pill_h * 0.5, c.accent, &theme, u);
    } else {
        canvas.outline(brand_r, pill_h * 0.5, 1.0, border);
    }
    if let Some(ic) = &home.logos.icon {
        let isz = 24.0 * u;
        canvas.image_rounded(
            Rect::new(brand_r.x + (pill_h - isz) * 0.5, cy - isz * 0.5, isz, isz),
            6.0 * u,
            ic,
            1.0,
            false,
        );
    } else {
        home.text.draw_centred(
            canvas,
            (brand_r.x + pill_h * 0.5, baseline),
            "E",
            15.0 * u,
            Face::Bold,
            c.accent,
        );
    }
    if !home.picker_hides(Hit::StartMenu) {
        home.hits.push((brand_r, Hit::StartMenu));
    }

    // Right edge (keep desktop CSD buttons accessible when windowed on wide desktop in Mobile Mode)
    let mut right = if wide_mobile && !home.is_fullscreen && crate::OWN_WINDOW {
        draw_csd_if_windowed(home, canvas, bar, u)
    } else {
        bar.x + bar.w - pad
    };

    // Settings circle pill
    if !home.picker_hides(Hit::Settings) {
        let gear_r = Rect::new(right - pill_h, py, pill_h, pill_h);
        let gear_foc = home.focus == FocusZone::TopBar(2);
        canvas.rounded(gear_r, pill_h * 0.5, if gear_foc { c.accent } else { glass });
        if gear_foc {
            crate::style::draw_focus_ring(canvas, gear_r, pill_h * 0.5, c.text, &theme, u);
        } else {
            canvas.outline(gear_r, pill_h * 0.5, 1.0, border);
        }
        home.text.draw_centred(
            canvas,
            (gear_r.x + gear_r.w * 0.5, baseline),
            ui::GEAR,
            16.0 * u,
            Face::Icons,
            if gear_foc { c.on_accent } else { c.text },
        );
        home.hits.push((gear_r, Hit::Settings));
        right = gear_r.x - 7.0 * u;
    }

    // View pill (`[icon] Carousel` / `Hero Banner` / `Big Grid` / `Couch List`)
    let vlbl = deck_view_label(home.layout);
    let vw = (home.text.width(vlbl, 12.0 * u, Face::Bold) + 36.0 * u).min(126.0 * u);
    let view_r = Rect::new(right - vw, py, vw, pill_h);
    let view_foc = home.focus == FocusZone::TopBar(1);
    canvas.rounded(view_r, pill_h * 0.5, if view_foc { c.accent } else { glass });
    if view_foc {
        crate::style::draw_focus_ring(canvas, view_r, pill_h * 0.5, c.text, &theme, u);
    } else {
        canvas.outline(view_r, pill_h * 0.5, 1.0, border);
    }
    let vfg = if view_foc { c.on_accent } else { c.text };
    home.text.draw(
        canvas,
        (view_r.x + 11.0 * u, baseline),
        home.layout.icon(),
        13.5 * u,
        Face::Icons,
        vfg,
    );
    let vfit = home.text.fit(vlbl, 12.0 * u, Face::Bold, (vw - 34.0 * u).max(20.0));
    home.text.draw(canvas, (view_r.x + 28.0 * u, baseline), &vfit, 12.0 * u, Face::Bold, vfg);
    home.hits.push((view_r, Hit::ViewCycle));
    right = view_r.x - 7.0 * u;

    // Search circle pill
    let search_foc = home.focus == FocusZone::TopBar(0);
    let search_lit = home.search.open || !home.search.query.is_empty() || search_foc;
    let search_r = Rect::new(right - pill_h, py, pill_h, pill_h);
    canvas.rounded(search_r, pill_h * 0.5, if search_lit { c.accent } else { glass });
    if search_foc {
        crate::style::draw_focus_ring(canvas, search_r, pill_h * 0.5, c.text, &theme, u);
    } else {
        canvas.outline(search_r, pill_h * 0.5, 1.0, if search_lit { c.accent } else { border });
    }
    home.text.draw_centred(
        canvas,
        (search_r.x + search_r.w * 0.5, baseline),
        ui::SEARCH,
        15.5 * u,
        Face::Icons,
        if search_lit { c.on_accent } else { c.text },
    );
    home.hits.push((search_r, Hit::Search));
    right = crate::live_rooms::draw_light(home, canvas, search_r.x - 7.0 * u, cy, pill_h, u);

    // Compact floating System Capsule Rail in remaining center space!
    let rail_x = brand_r.x + brand_r.w + 7.0 * u;
    let rail_w = (right - rail_x).max(0.0);
    if rail_w >= 56.0 * u {
        let rail = Rect::new(rail_x, py, rail_w, pill_h);
        home.mobile_tab_strip = rail;
        canvas.push_region(UiRegionKind::TabStrip, "deck_mobile_tabs", "System Capsules", rail);
        canvas.rounded(rail, pill_h * 0.5, glass);
        canvas.outline(rail, pill_h * 0.5, 1.0, border);
        let inner = Rect::new(
            rail.x + 3.0 * u,
            rail.y + 2.0 * u,
            (rail.w - 6.0 * u).max(20.0),
            rail.h - 4.0 * u,
        );
        draw_system_pills_inside(home, canvas, inner, u, true);
    } else {
        home.mobile_tab_strip = Rect::new(0.0, 0.0, 0.0, 0.0);
    }
}

fn draw_deck_mobile_body(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    body: Rect,
    wide_mobile: bool,
    u: f32,
) {
    let shown = home.visible();
    let pad = if wide_mobile { 22.0 * u } else { 14.0 * u };
    let short_landscape = wide_mobile && body.h < 340.0 * u;
    let hdr_h = if short_landscape { 22.0 * u } else { 26.0 * u };
    let stacked_hero = !wide_mobile;

    let has_desc = shown.get(home.chosen).copied().is_some_and(|gi| {
        let entry = home.entry(home.groups[gi].chosen()).clone();
        home.facts_only_of(&entry).as_ref().and_then(|f| f.description.as_ref()).is_some()
    });

    match home.layout {
        Layout::Showcase => {
            let (stage_h, hero_mode, target_strip_h) = if short_landscape {
                let sh = (body.h * 0.42).clamp(92.0 * u, 114.0 * u);
                (sh, HeroMode::Compact, (body.h - sh - hdr_h - 8.0 * u).max(88.0 * u))
            } else if wide_mobile {
                let ch = (body.h * 0.48).clamp(192.0 * u, 260.0 * u);
                ((body.h - ch - hdr_h - 8.0 * u).max(160.0 * u), HeroMode::Full, ch)
            } else {
                let sh = if has_desc {
                    (body.h * 0.41).clamp(242.0 * u, 294.0 * u)
                } else {
                    (body.h * 0.35).clamp(216.0 * u, 248.0 * u)
                };
                let ch = (body.h * 0.36).clamp(196.0 * u, 252.0 * u);
                (sh, HeroMode::Full, ch)
            };
            let stage = Rect::new(body.x, body.y, body.w, stage_h);
            draw_deck_hero_stage(home, canvas, stage, hero_mode, stacked_hero, u);

            // Anchor the carousel and its rail header to the bottom thumb zone so any extra
            // vertical room on tall candy-bar screens breathes naturally in the middle.
            let bottom_pad = if short_landscape { 2.0 * u } else { 8.0 * u };
            let min_hdr_y = stage.y + stage.h + 2.0 * u;
            let max_strip_h =
                (body.y + body.h - bottom_pad - (min_hdr_y + hdr_h + 4.0 * u)).max(0.0);
            let strip_h = target_strip_h.min(max_strip_h);
            let strip_y = (body.y + body.h - bottom_pad - strip_h).max(min_hdr_y + hdr_h + 4.0 * u);
            let hdr_y = (strip_y - hdr_h - 4.0 * u).max(min_hdr_y);

            let hdr = Rect::new(body.x + pad, hdr_y, body.w - pad * 2.0, hdr_h);
            draw_rail_header(home, canvas, hdr, shown.len(), false, u);

            let strip = Rect::new(body.x + pad, strip_y, body.w - pad * 2.0, strip_h);
            home.mobile_carousel_rect = strip;
            home.scroll_step_px = 148.0 * u;
            canvas.push_region(
                UiRegionKind::Library,
                "deck_mobile_carousel",
                "Cover Carousel",
                strip,
            );
            draw_deck_portrait_carousel(home, canvas, strip, &shown, true, u);
        }
        Layout::Compact => {
            let (stage_h, target_strip_h) = if short_landscape {
                let sh = (body.h * 0.45).clamp(100.0 * u, 122.0 * u);
                (sh, (body.h - sh - hdr_h - 8.0 * u).max(88.0 * u))
            } else if wide_mobile {
                let ch = (body.h * 0.46).clamp(182.0 * u, 250.0 * u);
                ((body.h - ch - hdr_h - 8.0 * u).max(176.0 * u), ch)
            } else {
                let sh = if has_desc {
                    (body.h * 0.43).clamp(254.0 * u, 316.0 * u)
                } else {
                    (body.h * 0.38).clamp(230.0 * u, 268.0 * u)
                };
                let ch = (body.h * 0.36).clamp(196.0 * u, 252.0 * u);
                (sh, ch)
            };
            let stage = Rect::new(body.x, body.y, body.w, stage_h);
            draw_deck_hero_stage(home, canvas, stage, HeroMode::Banner, stacked_hero, u);

            let bottom_pad = if short_landscape { 2.0 * u } else { 8.0 * u };
            let min_hdr_y = stage.y + stage.h + 2.0 * u;
            let max_strip_h =
                (body.y + body.h - bottom_pad - (min_hdr_y + hdr_h + 4.0 * u)).max(0.0);
            let strip_h = target_strip_h.min(max_strip_h);
            let strip_y = (body.y + body.h - bottom_pad - strip_h).max(min_hdr_y + hdr_h + 4.0 * u);
            let hdr_y = (strip_y - hdr_h - 4.0 * u).max(min_hdr_y);

            let hdr = Rect::new(body.x + pad, hdr_y, body.w - pad * 2.0, hdr_h);
            draw_rail_header(home, canvas, hdr, shown.len(), false, u);

            let strip = Rect::new(body.x + pad, strip_y, body.w - pad * 2.0, strip_h);
            home.mobile_carousel_rect = strip;
            home.scroll_step_px = 148.0 * u;
            canvas.push_region(
                UiRegionKind::Library,
                "deck_mobile_hero_shelf",
                "Cover Shelf",
                strip,
            );
            draw_deck_portrait_carousel(home, canvas, strip, &shown, true, u);
        }
        Layout::Tiles => {
            let bar_h = 52.0 * u;
            let bar = Rect::new(body.x + pad, body.y + 4.0 * u, body.w - pad * 2.0, bar_h);
            draw_deck_slim_inspector(home, canvas, bar, shown.len(), true, u);

            let grid_y = bar.y + bar.h + 2.0 * u;
            let grid_area = Rect::new(
                body.x + pad,
                grid_y,
                body.w - pad * 2.0,
                (body.y + body.h - grid_y).max(0.0),
            );
            canvas.push_region(UiRegionKind::Library, "deck_mobile_grid", "Big Grid", grid_area);
            draw_deck_grid_inner(home, canvas, grid_area, &shown, true, u);
        }
        Layout::List => {
            let stage_h = if short_landscape {
                (body.h * 0.40).clamp(92.0 * u, 112.0 * u)
            } else if stacked_hero {
                (226.0 * u).min(body.h * 0.40)
            } else {
                (148.0 * u).min(body.h * 0.34)
            };
            let stage = Rect::new(body.x, body.y, body.w, stage_h);
            draw_deck_hero_stage(home, canvas, stage, HeroMode::Compact, stacked_hero, u);

            let hdr =
                Rect::new(body.x + pad, stage.y + stage.h + 2.0 * u, body.w - pad * 2.0, hdr_h);
            draw_rail_header(home, canvas, hdr, shown.len(), false, u);

            let list_y = hdr.y + hdr.h + 4.0 * u;
            let list_area = Rect::new(
                body.x + pad,
                list_y,
                body.w - pad * 2.0,
                (body.y + body.h - list_y).max(0.0),
            );
            canvas.push_region(UiRegionKind::Library, "deck_mobile_list", "Couch List", list_area);
            draw_deck_couch_list_inner(home, canvas, list_area, &shown, true, u);
        }
    }
}

/// Persistent Thumb-Zone Bottom Navigation Bar (`Library | Systems | Search | Settings`)
/// matching `deck-mobile-carousel.png`.
fn draw_mobile_bottom_nav(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    bar: Rect,
    size: (f32, f32),
    u: f32,
) {
    let c = home.theme.colours;
    let light = crate::style::is_light(c.background);
    let bg = if light { Rgba(255, 255, 255, 245) } else { Rgba(14, 21, 38, 245) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 26) };

    // Extend bar background cleanly to bottom edge of screen (behind gesture inset).
    canvas.fill(Rect::new(0.0, bar.y, size.0, (size.1 - bar.y).max(bar.h)), bg);
    canvas.fill(Rect::new(0.0, bar.y, size.0, 1.0), border);

    let items: Vec<(&str, &str, bool, Hit)> = [
        (
            ui::GRID,
            crate::i18n::t("common.library"),
            !home.systems_sheet && !home.search.open,
            Hit::MobileLibraryTab,
        ),
        (
            ui::CONTROLLER,
            crate::i18n::t("common.systems"),
            home.systems_sheet,
            Hit::MobileSystemsSheet,
        ),
        (ui::SEARCH, crate::i18n::t("common.search"), home.search.open, Hit::Search),
        (ui::GEAR, crate::i18n::t("common.settings"), false, Hit::Settings),
    ]
    .into_iter()
    .filter(|(.., hit)| !home.picker_hides(*hit))
    .collect();

    let inner_w = bar.w.min(540.0 * u);
    let start_x = bar.x + (bar.w - inner_w) * 0.5;
    let gap = 6.0 * u;
    let n = items.len() as f32;
    let tab_w = (inner_w - 16.0 * u - gap * (n - 1.0)) / n;
    let tab_h = bar.h - 12.0 * u;
    let tab_y = bar.y + 6.0 * u;

    for (i, (icon, label, active, hit)) in items.into_iter().enumerate() {
        let r = Rect::new(start_x + 8.0 * u + i as f32 * (tab_w + gap), tab_y, tab_w, tab_h);
        if active {
            canvas.rounded(r, 13.0 * u, c.accent.alpha(if light { 28 } else { 36 }));
        }
        let col = if active { c.accent } else { c.dim };
        home.text.draw_centred(
            canvas,
            (r.x + r.w * 0.5, r.y + tab_h * 0.44 + 4.0 * u),
            icon,
            19.0 * u,
            Face::Icons,
            col,
        );
        home.text.draw_centred(
            canvas,
            (r.x + r.w * 0.5, r.y + tab_h - 6.0 * u),
            label,
            10.8 * u,
            Face::Bold,
            col,
        );
        home.hits.push((r, hit));
    }
}

/// 2-column (or 3-column on wide landscape) Systems Touch Sheet modal matching `deck-mobile-systems.png`.
fn draw_mobile_systems_sheet(home: &mut Home, canvas: &mut Canvas<'_>, fm: FrameMetrics) {
    let c = home.theme.colours;
    let light = crate::style::is_light(c.background);
    let gpu = canvas.is_gpu();
    let anim_t = if gpu { home.anim.overlay_fade.eased() } else { 1.0 };
    let u = fm.u;
    let safe = fm.safe;

    let full = Rect::new(0.0, 0.0, fm.size.0, fm.size.1);
    canvas.fill(full, Rgba(4, 7, 15, fade_alpha(190, anim_t)));
    home.hits.push((full, Hit::MobileSystemsClose));

    let pad = 16.0 * u;
    let modal_w = (safe.w - pad * 2.0).min(520.0 * u);
    let tabs = home.tabs();
    let cols: usize = if modal_w >= 440.0 * u { 3 } else { 2 };
    let rows = tabs.len().div_ceil(cols).max(1);
    let head_h = 56.0 * u;
    let tile_h = 62.0 * u;
    let gap = 10.0 * u;
    let grid_h = rows as f32 * tile_h + (rows.saturating_sub(1) as f32) * gap;
    let max_h = (safe.h - 48.0 * u).max(200.0 * u);
    let modal_h = (head_h + grid_h + 32.0 * u).min(max_h);

    let base_modal = Rect::new(
        safe.x + (safe.w - modal_w) * 0.5,
        safe.y + (safe.h - modal_h) * 0.5,
        modal_w,
        modal_h,
    );
    let modal = if gpu && anim_t < 0.999 {
        scale_rect(base_modal, 0.94 + 0.06 * anim_t)
    } else {
        base_modal
    };
    let glass = if light { Rgba(255, 255, 255, 248) } else { Rgba(16, 23, 42, 248) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 42) };
    if gpu {
        canvas.shadow(modal, 22.0 * u, 20.0 * u, 8.0 * u, Rgba(0, 0, 0, 140));
    }
    canvas.rounded(modal, 22.0 * u, glass);
    canvas.outline(modal, 22.0 * u, 1.2, border);
    canvas.push_region(UiRegionKind::Modal, "deck_systems_sheet", "Systems", modal);
    // Eat clicks inside the modal panel so they don't hit MobileSystemsClose behind it.
    home.hits.push((modal, Hit::InfoPanel));

    // Header
    home.text.draw(
        canvas,
        (modal.x + 20.0 * u, modal.y + 34.0 * u),
        "Systems",
        19.0 * u,
        Face::Bold,
        c.text,
    );
    let close_s = 40.0 * u;
    let close_r =
        Rect::new(modal.x + modal.w - close_s - 12.0 * u, modal.y + 8.0 * u, close_s, close_s);
    canvas.rounded(close_r, close_s * 0.5, c.raised);
    canvas.outline(close_r, close_s * 0.5, 1.0, border);
    home.text.draw_centred(
        canvas,
        (close_r.x + close_r.w * 0.5, close_r.y + close_r.h * 0.5 + 4.5 * u),
        ui::CLOSE,
        13.5 * u,
        Face::Icons,
        c.text,
    );
    home.hits.push((close_r, Hit::MobileSystemsClose));
    canvas.hairline_h(modal.x, modal.y + head_h, modal.w, border);

    // Scrollable tile grid
    let body = Rect::new(
        modal.x + 16.0 * u,
        modal.y + head_h + 14.0 * u,
        modal.w - 32.0 * u,
        (modal.h - head_h - 26.0 * u).max(60.0 * u),
    );
    home.systems_sheet_max = (grid_h - body.h).max(0.0);
    home.systems_sheet_scroll = home.systems_sheet_scroll.clamp(0.0, home.systems_sheet_max);
    let tile_w = (body.w - gap * (cols.saturating_sub(1) as f32)) / cols as f32;

    canvas.push_scroll_clip(body);
    let fav_col = Rgba::hex(0xf5b942);
    for (at, &kind) in tabs.iter().enumerate() {
        let row = at / cols;
        let col = at % cols;
        let tx = body.x + col as f32 * (tile_w + gap);
        let ty = body.y + row as f32 * (tile_h + gap)
            - (home.systems_sheet_scroll + home.systems_sheet_over.offset);
        let r = Rect::new(tx, ty, tile_w, tile_h);
        if r.y + r.h < body.y || r.y > body.y + body.h {
            continue;
        }
        let active = at == home.tab;
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        let tile_bg = if active {
            c.accent.alpha(if light { 34 } else { 44 })
        } else if light {
            c.raised.alpha(165)
        } else {
            Rgba(255, 255, 255, 16)
        };
        canvas.rounded(r, 15.0 * u, tile_bg);
        if active {
            crate::style::draw_focus_ring(canvas, r, 15.0 * u, c.accent, &home.theme, u);
        } else {
            canvas.outline(r, 15.0 * u, 1.0, border);
        }

        let icon_s = 26.0 * u;
        let ix = r.x + 12.0 * u;
        let iy = r.y + (r.h - icon_s) * 0.5;
        if let Some(im) = img {
            canvas.image(Rect::new(ix, iy, icon_s, icon_s), im, 1.0);
        } else {
            let ic = if is_fav { ui::STAR } else { ui::GRID };
            let ic_col = if is_fav { fav_col } else { c.accent };
            home.text.draw_centred(
                canvas,
                (ix + icon_s * 0.5, r.y + r.h * 0.5 + 6.0 * u),
                ic,
                19.0 * u,
                Face::Icons,
                ic_col,
            );
        }
        let text_x = ix + icon_s + 10.0 * u;
        let max_tw = (r.x + r.w - text_x - 8.0 * u).max(30.0 * u);
        let lfit = home.text.fit(&lbl, 13.0 * u, Face::Bold, max_tw);
        home.text.draw(canvas, (text_x, r.y + 27.0 * u), &lfit, 13.0 * u, Face::Bold, c.text);
        let cnt_lbl = if cnt == 1 { "1 Game".to_owned() } else { format!("{cnt} Games") };
        let cfit = home.text.fit(&cnt_lbl, 11.0 * u, Face::Regular, max_tw);
        home.text.draw(canvas, (text_x, r.y + 45.0 * u), &cfit, 11.0 * u, Face::Regular, c.dim);

        let y0 = r.y.max(body.y);
        let y1 = (r.y + r.h).min(body.y + body.h);
        if y1 - y0 >= 36.0 * u {
            home.hits.push((Rect::new(r.x, y0, r.w, y1 - y0), Hit::MobileSystemPick(at)));
        }
    }
    canvas.pop_clip();
}

#[cfg(test)]
mod tests {
    use forge_app::shell::View;
    use forge_app::ui_gpu::{UiCmd, UiFrame};

    use crate::home::{Home, Layout};
    use crate::library::Library;
    use crate::theme::UiStyle;

    fn sample_deck_home(layout: Layout) -> (tempfile::TempDir, Home) {
        let root = tempfile::tempdir().expect("tempdir");
        let nes_dir = root.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        let mut rom = b"NES\x1a".to_vec();
        rom.resize(16 + 64, 1);
        for i in 0..12 {
            std::fs::write(nes_dir.join(format!("Game {i:02} (USA).nes")), &rom).expect("rom");
        }
        let lib = Library::in_memory(&[(0, nes_dir)]).expect("library");
        let mut home = Home::new(lib, Vec::new(), false, None);
        home.set_gpu_accelerated(true);
        home.theme.style = UiStyle::Deck;
        home.set_layout(layout);
        (root, home)
    }

    #[test]
    fn deck_big_grid_and_couch_list_zoomed_cards_stay_inside_clip() {
        for layout in [Layout::Tiles, Layout::List] {
            let (_root, mut home) = sample_deck_home(layout);
            let mut frame = UiFrame::default();
            frame.begin((1280, 720), 1);
            assert!(home.draw_gpu(&mut frame));

            // Find the library clip region and verify every non-shadow Rect inside it (including
            // zoomed focused cards/rows and their focus outlines) stays inside the clip bounds.
            let mut active_clip: Option<[i32; 4]> = None;
            let mut checked = 0usize;
            for cmd in &frame.commands {
                match *cmd {
                    UiCmd::Clip(c) => active_clip = Some(c),
                    UiCmd::Unclip => active_clip = None,
                    UiCmd::Rect { rect, stroke, .. } => {
                        let Some([cx, cy, cw, ch]) = active_clip else { continue };
                        // Only inspect the library clip (starts below top bar and is tall).
                        if cy < 80 || ch < 200 {
                            continue;
                        }
                        // Focus rings and card bodies have height >= 50px.
                        if rect[3] < 50.0 {
                            continue;
                        }
                        let half_stroke = stroke * 0.5;
                        assert!(
                            rect[0] - half_stroke >= cx as f32 - 0.5,
                            "{layout:?}: left edge {} clipped by clip_x {cx}",
                            rect[0] - half_stroke
                        );
                        assert!(
                            rect[0] + rect[2] + half_stroke <= (cx + cw) as f32 + 0.5,
                            "{layout:?}: right edge {} clipped by clip_right {}",
                            rect[0] + rect[2] + half_stroke,
                            cx + cw
                        );
                        assert!(
                            rect[1] - half_stroke >= cy as f32 - 0.5,
                            "{layout:?}: top edge {} clipped by clip_y {cy}",
                            rect[1] - half_stroke
                        );
                        checked += 1;
                    }
                    _ => {}
                }
            }
            assert!(checked >= 4, "{layout:?}: expected to verify zoomed cards/rows");
        }
    }

    #[test]
    fn deck_hero_play_button_always_reads_play_even_after_previous_plays() {
        let (_root, mut home) = sample_deck_home(Layout::Showcase);
        home.library.games[0].plays = 7;

        let mut rec = forge_app::ui_inspect::UiRecorder::new();
        {
            let mut canvas = crate::draw::Canvas::inspecting(&mut rec, (1280, 720));
            home.draw_all(&mut canvas);
        }
        let snap = rec.finish((1280, 720), forge_app::shell::DisplayMetrics::default());
        assert!(
            snap.texts.iter().any(|t| t.text.trim() == "PLAY"),
            "expected PLAY label on hero CTA"
        );
        assert!(
            !snap.texts.iter().any(|t| t.text.trim().eq_ignore_ascii_case("CONTINUE")),
            "CONTINUE label must not be rendered on play CTA"
        );
    }

    #[test]
    fn deck_horizontal_carousel_pads_neighbors_past_integer_scroll_boundary() {
        let (_root, mut home) = sample_deck_home(Layout::Showcase);
        home.mobile_mode = true;
        // First draw settles layout metrics (`scroll_step_px`, `seen`).
        let mut init = forge_app::ui_inspect::UiRecorder::new();
        {
            let mut canvas = crate::draw::Canvas::inspecting(&mut init, (412, 915));
            home.draw_all(&mut canvas);
        }
        // Scroll just past index 1 with a slight elastic pull so card 0 still peeks into the left
        // side of the padded clip rect; it must remain rendered instead of popping out.
        home.top = 1.02;
        home.anim.scroll.snap(1.02);
        home.games_over.offset = -8.0;

        let mut rec = forge_app::ui_inspect::UiRecorder::new();
        {
            let mut canvas = crate::draw::Canvas::inspecting(&mut rec, (412, 915));
            home.draw_all(&mut canvas);
        }
        let snap = rec.finish((412, 915), forge_app::shell::DisplayMetrics::default());
        assert!(
            snap.texts.iter().any(|t| t.text.contains("Game 00")),
            "left peeking neighbor card (Game 00) must still render inside scroll clip"
        );
    }

    #[test]
    fn deck_mobile_carousels_pin_to_bottom_and_big_grid_preserves_top_glow_clearance() {
        for layout in [Layout::Showcase, Layout::Compact] {
            let (_root, mut home) = sample_deck_home(layout);
            home.mobile_mode = true;
            let mut rec = forge_app::ui_inspect::UiRecorder::new();
            {
                let mut canvas = crate::draw::Canvas::inspecting(&mut rec, (412, 915));
                home.draw_all(&mut canvas);
            }
            // Bottom nav occupies ~64px at the bottom of 915px; the carousel strip must dock
            // right above it (within 24px) rather than floating mid-screen.
            let strip = home.mobile_carousel_rect;
            assert!(
                strip.y + strip.h >= 820.0,
                "{layout:?}: expected carousel pinned near bottom nav, got strip={strip:?}"
            );
            assert!(
                strip.y >= 540.0,
                "{layout:?}: expected extra candy-bar space in the middle above carousel, got y={}",
                strip.y
            );
        }

        // DECK Big Grid top focused card must leave >= 16px inside the scroll clip for its halo.
        let (_root, mut home) = sample_deck_home(Layout::Tiles);
        let mut frame = UiFrame::default();
        frame.begin((1280, 720), 1);
        assert!(home.draw_gpu(&mut frame));
        let mut active_clip: Option<[i32; 4]> = None;
        let mut min_top_clearance = f32::INFINITY;
        for cmd in &frame.commands {
            match *cmd {
                UiCmd::Clip(c) => active_clip = Some(c),
                UiCmd::Unclip => active_clip = None,
                UiCmd::Shadow { rect, .. } => {
                    let Some([_, cy, _, ch]) = active_clip else { continue };
                    if cy < 80 || ch < 200 || rect[3] < 80.0 {
                        continue;
                    }
                    min_top_clearance = min_top_clearance.min(rect[1] - cy as f32);
                }
                _ => {}
            }
        }
        assert!(
            min_top_clearance >= 15.0,
            "expected >= 15px top glow clearance inside Big Grid clip, got {min_top_clearance}"
        );
    }
}
