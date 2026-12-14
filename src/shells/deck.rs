//! **DECK: Big Picture & Handheld Flow** (default landing shell).
//!
//! Spatial rhythm matching `deck-big-picture.html`:
//! - **Floating translucent top pill bar** (brand capsule, unified `[LB] ... [RB]` system rail,
//!   right utility pills for Search, View, Hero View, Settings) over the open atmospheric canvas.
//! - **Open, borderless full-bleed Hero stage** directly over the ambient blurred Hero backdrop
//!   (massive bold title or transparent SteamGridDB Logo, status pills, glowing cyan PLAY CTA,
//!   Favorite, Versions & Core, Actions, and a floating glass right-side stats card).
//! - **Anchored lower full-bleed cover carousel** (edge-to-edge art with overlaid gradient title
//!   footer and 3px glowing 10-foot focus ring) plus Big Picture Grid, Couch List, and Table.
//! - **Floating centered bottom glass prompt capsule** (`(A) Play  (X) Versions  (Y) Search ...`).

use crate::SYSTEMS;
use crate::cards;
use crate::draw::{Canvas, Face, Rect, Rgba};
use crate::home::{FocusZone, Hit, Home, Layout, TabKind, ago, short_system_code};
use crate::icons::ui;

use super::{draw_csd_if_windowed, draw_empty_or_no_match, draw_top_strips, tab_info};

/// Renders the complete DECK desktop shell and returns the overlay bounding rect.
pub fn draw(home: &mut Home, canvas: &mut Canvas<'_>, u: f32) -> Rect {
    let size = canvas.size();
    let top_h = 68.0 * u;
    let bottom_pad = 58.0 * u;

    let mut content = Rect::new(0.0, top_h, size.0, (size.1 - top_h - bottom_pad).max(120.0 * u));
    draw_top_strips(home, canvas, &mut content, u);

    if !draw_empty_or_no_match(home, canvas, content, u) {
        match home.layout {
            Layout::Showcase => draw_deck_stage_and_carousel(home, canvas, content, u),
            Layout::Tiles => draw_deck_grid(home, canvas, content, u),
            Layout::List => draw_deck_couch_list(home, canvas, content, u),
            Layout::Compact => home.draw_compact(canvas, content, u),
        }
    }

    // 1. Floating translucent pill header bar drawn ON TOP of the full-bleed Hero stage!
    draw_floating_topbar(home, canvas, Rect::new(0.0, 0.0, size.0, top_h), u);

    // 2. Floating centered glass bottom prompt capsule!
    draw_floating_prompt_capsule(home, canvas, size, u);

    Rect::new(0.0, top_h, size.0, size.1 - top_h)
}

fn draw_floating_topbar(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let glass = if light { Rgba(255, 255, 255, 232) } else { Rgba(13, 20, 34, 224) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 38) };

    home.hits.push((bar, Hit::TitleBarDrag));

    let pad_x = 22.0 * u;
    let pill_h = 40.0 * u;
    let py = bar.y + (bar.h - pill_h) * 0.5;
    let cy = py + pill_h * 0.5;
    let baseline = cy + 4.8 * u;

    // Left brand pill: [ icon  emuforge ]
    let brand_w = 132.0 * u;
    let brand_r = Rect::new(pad_x, py, brand_w, pill_h);
    canvas.rounded(brand_r, pill_h * 0.5, glass);
    canvas.outline(brand_r, pill_h * 0.5, 1.0, border);
    if let Some(name) = &home.logos.name {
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
            17.0 * u,
            Face::Bold,
            c.text,
        );
    }

    // Far-right CSD window buttons (when windowed desktop)
    let mut right = draw_csd_if_windowed(home, canvas, bar, u);

    // Right utility pills (right to left): Fullscreen, Settings, Hero View, View Cycle, Search
    let fs_icon = if home.is_fullscreen { ui::EXIT_FULLSCREEN } else { ui::FULLSCREEN };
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
            canvas.glow_outline(r, pill_h * 0.5, 2.0 * u, c.text);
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

    draw_circle_pill(
        home,
        canvas,
        &mut right,
        fs_icon,
        Hit::FullscreenToggle,
        home.is_fullscreen,
        3,
    );
    draw_circle_pill(home, canvas, &mut right, ui::GEAR, Hit::Settings, false, 2);

    // Labeled View pill (`Hero` / `Grid` / `List` / `Table`)
    let view_lbl = match home.layout {
        Layout::Showcase => "Hero View",
        Layout::Tiles => "Big Grid",
        Layout::List => "Couch List",
        Layout::Compact => "Table",
    };
    let vw = home.text.width(view_lbl, 13.0 * u, Face::Bold) + 42.0 * u;
    let view_r = Rect::new(right - vw, py, vw, pill_h);
    let view_foc = home.focus == FocusZone::TopBar(1);
    canvas.rounded(view_r, pill_h * 0.5, if view_foc { c.accent } else { glass });
    if view_foc {
        canvas.glow_outline(view_r, pill_h * 0.5, 2.0 * u, c.text);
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

    draw_circle_pill(home, canvas, &mut right, ui::SEARCH, Hit::Search, home.search.open, 0);

    // Center unified floating System Capsule Rail: [ LB | Favs | All | NES | SNES | ... | RB ]
    let rail_x = brand_r.x + brand_r.w + 14.0 * u;
    let rail_w = (right - rail_x - 8.0 * u).max(160.0 * u);
    let rail = Rect::new(rail_x, py, rail_w, pill_h);
    canvas.rounded(rail, pill_h * 0.5, glass);
    canvas.outline(rail, pill_h * 0.5, 1.0, border);

    let bumper_w = 34.0 * u;
    let lb_r = Rect::new(rail.x + 4.0 * u, rail.y + 4.0 * u, bumper_w, rail.h - 8.0 * u);
    let rb_r = Rect::new(
        rail.x + rail.w - bumper_w - 4.0 * u,
        rail.y + 4.0 * u,
        bumper_w,
        rail.h - 8.0 * u,
    );
    for (br, lbl, delta) in [(lb_r, "LB", -1isize), (rb_r, "RB", 1isize)] {
        canvas.rounded(br, br.h * 0.5, c.raised.alpha(180));
        canvas.outline(br, br.h * 0.5, 1.0, border);
        home.text.draw_centred(
            canvas,
            (br.x + br.w * 0.5, baseline - 0.5 * u),
            lbl,
            11.0 * u,
            Face::MonoBold,
            c.dim,
        );
        home.hits.push((br, Hit::TabStep(delta)));
    }

    let inner = Rect::new(
        lb_r.x + lb_r.w + 6.0 * u,
        rail.y + 3.0 * u,
        (rb_r.x - (lb_r.x + lb_r.w) - 12.0 * u).max(40.0),
        rail.h - 6.0 * u,
    );
    let tabs = home.tabs();
    let mut widths = Vec::with_capacity(tabs.len());
    let gap = 4.0 * u;
    let icon_sz = 18.0 * u;
    for (at, &kind) in tabs.iter().enumerate() {
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        let active = at == home.tab;
        let show_txt = active || tabs.len() <= 6;
        let w = if !show_txt && (img.is_some() || is_fav) {
            icon_sz + 20.0 * u
        } else {
            let short = if is_fav {
                "Favs".to_owned()
            } else if kind == TabKind::All {
                "All".to_owned()
            } else {
                lbl
            };
            let tw = home.text.width(&short, 13.0 * u, Face::Bold);
            let cw = home.text.width(&cnt.to_string(), 11.0 * u, Face::MonoBold) + 12.0 * u;
            tw + cw + 22.0 * u + if img.is_some() || is_fav { icon_sz + 5.0 * u } else { 0.0 }
        };
        widths.push(w);
    }
    let whole: f32 = widths.iter().map(|w| w + gap).sum();
    let starts: Vec<f32> =
        widths.iter().scan(0.0, |acc, &w| Some(std::mem::replace(acc, *acc + w + gap))).collect();
    if whole > inner.w && !tabs.is_empty() {
        let cur = home.tab.min(tabs.len() - 1);
        let (st, w) = (starts[cur], widths[cur]);
        if st < home.tabs_moved {
            home.tabs_moved = st;
        } else if st + w > home.tabs_moved + inner.w {
            home.tabs_moved = st + w - inner.w;
        }
        home.tabs_moved = home.tabs_moved.clamp(0.0, (whole - gap - inner.w).max(0.0));
    } else {
        home.tabs_moved = 0.0;
    }

    canvas.clip(inner);
    let fav_col = Rgba::hex(0xf5b942);
    for (at, &kind) in tabs.iter().enumerate() {
        let x = inner.x + starts[at] - home.tabs_moved;
        let r = Rect::new(x, inner.y, widths[at], inner.h);
        if r.x + r.w < inner.x || r.x > inner.x + inner.w {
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
            canvas.rounded(r, r.h * 0.5, pill_col);
        }
        let fg = if active {
            if kind == TabKind::All { c.on_accent } else { Rgba::hex(0xffffff) }
        } else {
            c.dim
        };
        let show_txt = active || tabs.len() <= 6;
        let mut tx = r.x + 10.0 * u;
        if is_fav {
            if !show_txt {
                home.text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, baseline),
                    ui::STAR,
                    15.0 * u,
                    Face::Icons,
                    if active { fg } else { fav_col },
                );
            } else {
                home.text.draw(
                    canvas,
                    (tx, baseline),
                    ui::STAR,
                    14.5 * u,
                    Face::Icons,
                    if active { fg } else { fav_col },
                );
                tx += icon_sz + 3.0 * u;
                tx += home.text.draw(canvas, (tx, baseline), "Favs", 13.0 * u, Face::Bold, fg)
                    + 6.0 * u;
                let cnt_s = cnt.to_string();
                let cw = home.text.width(&cnt_s, 10.5 * u, Face::MonoBold) + 10.0 * u;
                let cr = Rect::new(tx, r.y + (r.h - 18.0 * u) * 0.5, cw, 18.0 * u);
                canvas.rounded(cr, 9.0 * u, if active { Rgba(0, 0, 0, 55) } else { c.raised });
                home.text.draw_centred(
                    canvas,
                    (cr.x + cr.w * 0.5, cr.y + 13.0 * u),
                    &cnt_s,
                    10.5 * u,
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
                let short = if kind == TabKind::All { "All".to_owned() } else { lbl };
                tx += home.text.draw(canvas, (tx, baseline), &short, 13.0 * u, Face::Bold, fg)
                    + 6.0 * u;
                let cnt_s = cnt.to_string();
                let cw = home.text.width(&cnt_s, 10.5 * u, Face::MonoBold) + 10.0 * u;
                let cr = Rect::new(tx, r.y + (r.h - 18.0 * u) * 0.5, cw, 18.0 * u);
                canvas.rounded(cr, 9.0 * u, if active { Rgba(0, 0, 0, 55) } else { c.raised });
                home.text.draw_centred(
                    canvas,
                    (cr.x + cr.w * 0.5, cr.y + 13.0 * u),
                    &cnt_s,
                    10.5 * u,
                    Face::MonoBold,
                    fg,
                );
            }
        }
        let x0 = r.x.max(inner.x);
        let x1 = (r.x + r.w).min(inner.x + inner.w);
        if x1 > x0 {
            home.hits.push((Rect::new(x0, r.y, x1 - x0, r.h), Hit::Tab(at)));
        }
    }
    canvas.unclip();
}

/// DECK's signature open full-bleed Hero stage + anchored lower Cover Carousel (matches `deck.png`!).
fn draw_deck_stage_and_carousel(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let shown = home.visible();
    let pad_x = 28.0 * u;

    let carousel_h = (area.h * 0.43).clamp(172.0 * u, 250.0 * u);
    let header_strip_h = 30.0 * u;
    let stage_h = (area.h - carousel_h - header_strip_h - 12.0 * u).max(165.0 * u);
    let stage = Rect::new(area.x, area.y, area.w, stage_h);

    if let Some(group) = home.chosen_group().cloned() {
        let game = home.entry(group.chosen()).clone();
        let display = home.display_name(&game);
        let (facts, _) = home.facts_of(&game);
        let (hero_img, logo_img, _box_img, _blur_img) = home.artwork_of(&game);
        let stage_compat = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let sys = &SYSTEMS[game.system];
        let sys_col = c.system(game.system);
        let is_fav = home.is_group_favorite(&group);

        // If a real SteamGridDB Hero exists, paint it full-bleed across the open stage with
        // silky left & bottom fades so there is ZERO boxy frame around it!
        let has_hero = hero_img.is_some();
        if let Some(himg) = hero_img.as_deref() {
            let full_stage = Rect::new(area.x, area.y - 68.0 * u, area.w, stage.h + 110.0 * u);
            canvas.image_cover(full_stage, himg, if light { 0.40 } else { 0.65 });
            canvas.fade_h(
                Rect::new(full_stage.x, full_stage.y, full_stage.w * 0.72, full_stage.h),
                c.background,
                true,
            );
            canvas.fade_v(
                Rect::new(
                    full_stage.x,
                    full_stage.y + full_stage.h * 0.42,
                    full_stage.w,
                    full_stage.h * 0.58,
                ),
                c.background,
                false,
            );
        }

        // Right-aligned floating glass Stats Card (matches deck.png!)
        let stats_w = (300.0 * u).min(stage.w * 0.30);
        let show_stats = stage.w >= 760.0 * u;
        let info_w = if show_stats {
            (stage.w - pad_x * 2.0 - stats_w - 28.0 * u).max(260.0 * u)
        } else {
            (stage.w - pad_x * 2.0).max(220.0 * u)
        };

        let glass = if light { Rgba(255, 255, 255, 200) } else { Rgba(15, 22, 38, 178) };
        let glass_border = if light { c.high } else { Rgba(255, 255, 255, 30) };

        // 1. Top Pill Badges Row: [SNES]  [PLAYABLE]  [N Versions]  [SGDB Hero + Logo]
        let mut bx = pad_x;
        let pill_y = stage.y + 10.0 * u;
        let ph = 25.0 * u;

        // System pill
        let sys_w = home.text.width(sys.label, 12.0 * u, Face::Bold)
            + 26.0 * u
            + if home.logos.systems[game.system].is_some() { 16.0 * u } else { 0.0 };
        let sys_r = Rect::new(bx, pill_y, sys_w, ph);
        canvas.rounded(sys_r, ph * 0.5, glass);
        canvas.outline(sys_r, ph * 0.5, 1.0, glass_border);
        let mut stx = sys_r.x + 10.0 * u;
        if let Some(im) = &home.logos.systems[game.system] {
            canvas.image(Rect::new(stx, sys_r.y + 4.5 * u, 16.0 * u, 16.0 * u), im, 1.0);
            stx += 20.0 * u;
        }
        home.text.draw(canvas, (stx, sys_r.y + 16.8 * u), sys.label, 12.0 * u, Face::Bold, c.text);
        bx += sys_w + 8.0 * u;

        // Compatibility Stage pill
        if let Some(st) = stage_compat {
            let col = c.stages[st.at()];
            let lbl = st.words().to_ascii_uppercase();
            let sw = home.text.width(&lbl, 11.5 * u, Face::Bold) + 24.0 * u;
            let sr = Rect::new(bx, pill_y, sw, ph);
            canvas.rounded(sr, ph * 0.5, col.alpha(if light { 28 } else { 38 }));
            canvas.outline(sr, ph * 0.5, 1.0, col.alpha(190));
            let sfg = if light { col.darken(0.24) } else { col.lighten(0.22) };
            home.text.draw_centred(
                canvas,
                (sr.x + sr.w * 0.5, sr.y + 16.8 * u),
                &lbl,
                11.5 * u,
                Face::Bold,
                sfg,
            );
            bx += sw + 8.0 * u;
        }

        if group.versions.len() > 1 {
            let vlbl = format!("{} Versions", group.versions.len());
            let vw = home.text.width(&vlbl, 11.5 * u, Face::Bold) + 20.0 * u;
            let vr = Rect::new(bx, pill_y, vw, ph);
            canvas.rounded(vr, ph * 0.5, glass);
            canvas.outline(vr, ph * 0.5, 1.0, glass_border);
            home.text.draw_centred(
                canvas,
                (vr.x + vr.w * 0.5, vr.y + 16.8 * u),
                &vlbl,
                11.5 * u,
                Face::Bold,
                c.dim,
            );
            bx += vw + 8.0 * u;
        }
        if has_hero {
            let hlbl = if logo_img.is_some() { "SGDB Hero + Logo" } else { "SGDB Hero" };
            let hw = home.text.width(hlbl, 11.5 * u, Face::Bold) + 20.0 * u;
            let hr = Rect::new(bx, pill_y, hw, ph);
            canvas.rounded(hr, ph * 0.5, c.accent.alpha(36));
            canvas.outline(hr, ph * 0.5, 1.0, c.accent.alpha(140));
            home.text.draw_centred(
                canvas,
                (hr.x + hr.w * 0.5, hr.y + 16.8 * u),
                hlbl,
                11.5 * u,
                Face::Bold,
                c.accent,
            );
        }

        // 2. Massive Display Title or Composited Transparent SteamGridDB Logo!
        let mut y = pill_y + ph + 14.0 * u;
        if let Some(limg) = logo_img.as_deref() {
            let lh = (stage.h * 0.28).clamp(52.0 * u, 92.0 * u);
            let lw = (info_w * 0.80).min(380.0 * u);
            canvas.image_contain(Rect::new(pad_x, y, lw, lh), limg, 1.0);
            y += lh + 16.0 * u;
        } else {
            let tsz = 44.0 * u;
            let lines = home.text.wrap(&display, tsz, Face::Bold, info_w, 2);
            y += tsz * 0.84;
            for line in &lines {
                home.text.draw(canvas, (pad_x, y), line, tsz, Face::Bold, c.text);
                y += tsz * 1.10;
            }
            // Signature sleek accent underline bar beneath title
            canvas.rounded(Rect::new(pad_x, y - 38.0 * u, 108.0 * u, 3.5 * u), 2.0 * u, sys_col);
            canvas.rounded(
                Rect::new(pad_x + 114.0 * u, y - 38.0 * u, 42.0 * u, 3.5 * u),
                2.0 * u,
                c.accent,
            );
            y -= 14.0 * u;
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
                    "1 Player".into()
                } else {
                    format!("{} Players", p.value)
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
        let mline = home.text.fit(&bits.join("   ·   "), 14.0 * u, Face::Regular, info_w);
        home.text.draw(canvas, (pad_x, y), &mline, 14.0 * u, Face::Regular, c.dim);
        y += 24.0 * u;

        // 4. Concise 2-line Description
        let cta_h = 44.0 * u;
        let cta_y = (stage.y + stage.h - cta_h - 10.0 * u).max(y + 10.0 * u);
        if let Some(f) = &facts
            && let Some(desc) = &f.description
            && y + 18.0 * u < cta_y
        {
            let max_lines = if cta_y - y > 46.0 * u { 2 } else { 1 };
            for line in home.text.wrap(&desc.value, 14.5 * u, Face::Regular, info_w, max_lines) {
                home.text.draw(
                    canvas,
                    (pad_x, y),
                    &line,
                    14.5 * u,
                    Face::Regular,
                    c.text.alpha(220),
                );
                y += 20.5 * u;
            }
        }

        // 5. Big Glowing Pill CTA Row: [ (A) ▶ PLAY ]  [ ★ Favorite ]  [ (X) Versions ]  [ ··· Actions ]
        let mut cx = pad_x;
        let play_lbl = if game.plays > 0 { "CONTINUE" } else { "PLAY" };
        let play_w = home.text.width(play_lbl, 15.0 * u, Face::Bold) + 84.0 * u;
        let play_r = Rect::new(cx, cta_y, play_w, cta_h);
        let play_foc = home.focus == FocusZone::Details(0);
        canvas.shadow(play_r, cta_h * 0.5, 6.0 * u, 2.0 * u, c.accent.alpha(55));
        canvas.rounded(play_r, cta_h * 0.5, c.accent);
        if play_foc {
            canvas.glow_outline(play_r, cta_h * 0.5, 2.5 * u, Rgba::hex(0xffffff));
        }
        // Small circular (A) pill inside Play CTA
        canvas.circle((play_r.x + 24.0 * u, play_r.y + cta_h * 0.5), 11.0 * u, Rgba(0, 0, 0, 48));
        home.text.draw_centred(
            canvas,
            (play_r.x + 24.0 * u, play_r.y + cta_h * 0.5 + 4.0 * u),
            "A",
            11.5 * u,
            Face::Bold,
            c.on_accent,
        );
        home.text.draw(
            canvas,
            (play_r.x + 42.0 * u, play_r.y + cta_h * 0.5 + 5.5 * u),
            ui::PLAY,
            15.0 * u,
            Face::Icons,
            c.on_accent,
        );
        home.text.draw(
            canvas,
            (play_r.x + 62.0 * u, play_r.y + cta_h * 0.5 + 5.5 * u),
            play_lbl,
            15.0 * u,
            Face::Bold,
            c.on_accent,
        );
        home.hits.push((play_r, Hit::DetailPlay));
        cx += play_w + 10.0 * u;

        // Favorite pill
        let fav_col = Rgba::hex(0xf5b942);
        let fav_lbl = if is_fav { "Favorited" } else { "Favorite" };
        let fw = home.text.width(fav_lbl, 13.5 * u, Face::Bold) + 46.0 * u;
        if cx + fw <= pad_x + info_w + 40.0 * u {
            let fr = Rect::new(cx, cta_y, fw, cta_h);
            canvas.rounded(fr, cta_h * 0.5, if is_fav { fav_col.alpha(34) } else { glass });
            canvas.outline(fr, cta_h * 0.5, 1.2, if is_fav { fav_col } else { glass_border });
            home.text.draw(
                canvas,
                (fr.x + 15.0 * u, fr.y + cta_h * 0.5 + 5.0 * u),
                ui::STAR,
                14.5 * u,
                Face::Icons,
                if is_fav { fav_col } else { c.dim },
            );
            home.text.draw(
                canvas,
                (fr.x + 35.0 * u, fr.y + cta_h * 0.5 + 5.0 * u),
                fav_lbl,
                13.5 * u,
                Face::Bold,
                if is_fav { fav_col } else { c.text },
            );
            home.hits.push((fr, Hit::DetailFavorite));
            cx += fw + 10.0 * u;
        }

        // Versions & Core pill
        let v_lbl = "Versions & Core";
        let vw = home.text.width(v_lbl, 13.5 * u, Face::Bold) + 46.0 * u;
        if cx + vw <= pad_x + info_w + 80.0 * u {
            let vr = Rect::new(cx, cta_y, vw, cta_h);
            canvas.rounded(vr, cta_h * 0.5, glass);
            canvas.outline(vr, cta_h * 0.5, 1.0, glass_border);
            canvas.circle((vr.x + 20.0 * u, vr.y + cta_h * 0.5), 9.5 * u, c.raised);
            home.text.draw_centred(
                canvas,
                (vr.x + 20.0 * u, vr.y + cta_h * 0.5 + 3.8 * u),
                "X",
                10.5 * u,
                Face::Bold,
                c.text,
            );
            home.text.draw(
                canvas,
                (vr.x + 36.0 * u, vr.y + cta_h * 0.5 + 5.0 * u),
                v_lbl,
                13.5 * u,
                Face::Bold,
                c.text,
            );
            home.hits.push((vr, Hit::Versions));
            cx += vw + 10.0 * u;
        }

        // Actions pill (`··· Actions`)
        let act_w = 104.0 * u;
        if cx + act_w <= stage.x + stage.w - pad_x {
            let ar = Rect::new(cx, cta_y, act_w, cta_h);
            canvas.rounded(ar, cta_h * 0.5, glass);
            canvas.outline(ar, cta_h * 0.5, 1.0, glass_border);
            home.text.draw_centred(
                canvas,
                (ar.x + ar.w * 0.5, ar.y + cta_h * 0.5 + 5.0 * u),
                "... Actions",
                13.5 * u,
                Face::Bold,
                c.text,
            );
            home.hits.push((ar, Hit::DetailActions));
        }

        // 6. Floating Glass Right-Side Stats Card (`PLAYS | LAST RUN | REGION` + `Active Core`)
        if show_stats {
            let sh = 122.0 * u;
            let sr =
                Rect::new(stage.x + stage.w - pad_x - stats_w, cta_y + cta_h - sh, stats_w, sh);
            canvas.rounded(sr, 16.0 * u, glass);
            canvas.outline(sr, 16.0 * u, 1.0, glass_border);
            let inner = sr.inset(12.0 * u);
            let cell_gap = 8.0 * u;
            let cell_w = (inner.w - cell_gap * 2.0) / 3.0;
            let cell_h = 56.0 * u;
            let plays_val = if game.plays == 0 { "New".into() } else { format!("{}x", game.plays) };
            let last_val = game.played.map(ago).unwrap_or_else(|| "Unplayed".into());
            let reg_val = {
                let t = game.tags();
                if t.is_empty() { short_system_code(sys.folder).to_owned() } else { t }
            };
            for (i, (k, v)) in [("PLAYS", plays_val), ("LAST RUN", last_val), ("REGION", reg_val)]
                .into_iter()
                .enumerate()
            {
                let cr =
                    Rect::new(inner.x + i as f32 * (cell_w + cell_gap), inner.y, cell_w, cell_h);
                canvas.rounded(
                    cr,
                    10.0 * u,
                    if light { c.raised.alpha(160) } else { Rgba(255, 255, 255, 13) },
                );
                home.text.draw(
                    canvas,
                    (cr.x + 8.0 * u, cr.y + 18.0 * u),
                    k,
                    9.5 * u,
                    Face::MonoBold,
                    c.dim,
                );
                let vf = home.text.fit(&v, 13.0 * u, Face::Bold, (cr.w - 14.0 * u).max(20.0));
                home.text.draw(
                    canvas,
                    (cr.x + 8.0 * u, cr.y + 40.0 * u),
                    &vf,
                    13.0 * u,
                    Face::Bold,
                    c.text,
                );
            }
            // Active Core row
            let core_y = inner.y + cell_h + 14.0 * u;
            home.text.draw(
                canvas,
                (inner.x + 4.0 * u, core_y + 16.0 * u),
                "Active Core",
                12.0 * u,
                Face::Regular,
                c.dim,
            );
            let core_name = crate::games::player_for(game.system, &game.path).name().to_owned();
            let cw = (home.text.width(&core_name, 11.5 * u, Face::MonoBold) + 18.0 * u)
                .min(inner.w * 0.62);
            let cr = Rect::new(inner.x + inner.w - cw, core_y, cw, 24.0 * u);
            canvas.rounded(cr, 7.0 * u, c.accent.alpha(34));
            let cf =
                home.text.fit(&core_name, 11.5 * u, Face::MonoBold, (cr.w - 12.0 * u).max(20.0));
            home.text.draw_centred(
                canvas,
                (cr.x + cr.w * 0.5, cr.y + 16.0 * u),
                &cf,
                11.5 * u,
                Face::MonoBold,
                c.accent,
            );
        }
    }

    // Section strip above carousel: `ALL GAMES [14 TITLES]` + `<` `>` arrows
    let strip_y = stage.y + stage.h + 4.0 * u;
    let tab_title = match home.tabs().get(home.tab).copied() {
        Some(TabKind::Favorites) => "FAVORITES".to_owned(),
        Some(TabKind::All) => "ALL GAMES".to_owned(),
        Some(TabKind::System(s)) => SYSTEMS[s].label.to_ascii_uppercase(),
        None => "LIBRARY".to_owned(),
    };
    let tw = home.text.draw(
        canvas,
        (pad_x, strip_y + 18.0 * u),
        &tab_title,
        12.5 * u,
        Face::Bold,
        c.dim,
    );
    let cnt_lbl = format!("{} TITLES", shown.len());
    let cw = home.text.width(&cnt_lbl, 11.0 * u, Face::MonoBold) + 16.0 * u;
    let cnt_r = Rect::new(pad_x + tw + 10.0 * u, strip_y + 4.0 * u, cw, 20.0 * u);
    canvas.rounded(cnt_r, 10.0 * u, c.raised.alpha(190));
    home.text.draw_centred(
        canvas,
        (cnt_r.x + cnt_r.w * 0.5, cnt_r.y + 14.0 * u),
        &cnt_lbl,
        11.0 * u,
        Face::MonoBold,
        c.dim,
    );

    // Carousel < > circular arrows on right
    let arr_s = 26.0 * u;
    let right_arr = Rect::new(area.x + area.w - pad_x - arr_s, strip_y + 1.0 * u, arr_s, arr_s);
    let left_arr = Rect::new(right_arr.x - arr_s - 8.0 * u, strip_y + 1.0 * u, arr_s, arr_s);
    for (r, ic, delta) in
        [(left_arr, ui::CARET_LEFT, -1isize), (right_arr, ui::CARET_RIGHT, 1isize)]
    {
        canvas.rounded(r, arr_s * 0.5, c.raised.alpha(180));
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

    // 7. Full-Bleed Lower Cover Carousel (edge-to-edge art with overlaid title scrim & luminous 3px focus ring!)
    let strip =
        Rect::new(pad_x, strip_y + header_strip_h + 4.0 * u, area.w - pad_x * 2.0, carousel_h);
    let gap = 16.0 * u;
    let card_h = (strip.h - 10.0 * u).max(120.0 * u);
    let card_w = (card_h * 0.80).clamp(138.0 * u, 210.0 * u);
    let cols = (((strip.w + gap) / (card_w + gap)).floor() as usize).max(1);
    home.seen = (1, cols);
    home.top = home.top.clamp(0.0, shown.len().saturating_sub(cols) as f32);
    canvas.clip(Rect::new(
        strip.x - 8.0 * u,
        strip.y - 8.0 * u,
        strip.w + 16.0 * u,
        strip.h + 16.0 * u,
    ));
    let first = home.top.floor() as usize;
    let offset = (home.top - first as f32) * (card_w + gap);

    for (at, &group_at) in shown.iter().enumerate().skip(first).take(cols + 2) {
        let active = at == home.chosen;
        let x = strip.x + (at - first) as f32 * (card_w + gap) - offset;
        let lift = if active { 0.0 } else { 6.0 * u };
        let rect = Rect::new(x, strip.y + lift, card_w, card_h - lift);
        let group = home.groups[group_at].clone();
        let game = home.entry(group.chosen()).clone();
        draw_deck_fullbleed_card(home, canvas, rect, &game, active, u);
        home.hits.push((rect, Hit::Game(at)));
    }
    canvas.unclip();
}

/// Edge-to-edge full-bleed cover card matching `deck.png`: NO gray outer frame, subtle bottom
/// gradient scrim with white title + console badge right over the art, glowing 3px focus ring!
fn draw_deck_fullbleed_card(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    rect: Rect,
    game: &crate::library::Entry,
    active: bool,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let r = 14.0 * u;
    let display = home.display_name(game);
    let (facts, pic) = home.facts_of(game);
    let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
    let sys = &SYSTEMS[game.system];
    let sys_col = c.system(game.system);

    if active {
        canvas.shadow(rect, r, 6.0 * u, 3.0 * u, c.accent.alpha(42));
    } else {
        canvas.shadow(rect, r, 5.0 * u, 3.0 * u, Rgba(0, 0, 0, 75));
    }

    if let Some(img) = pic {
        canvas.image_rounded(rect, r, &img, 1.0, true);
        // Smooth dark bottom scrim for overlaid title & console chip
        let scrim = Rect::new(rect.x, rect.y + rect.h * 0.48, rect.w, rect.h * 0.52);
        canvas.clip(rect);
        canvas.fade_v(scrim, Rgba(6, 10, 20, 235), false);
        canvas.unclip();
        let tfit = home.text.fit(&display, 14.0 * u, Face::Bold, (rect.w - 20.0 * u).max(30.0));
        home.text.draw(
            canvas,
            (rect.x + 11.0 * u, rect.y + rect.h - 32.0 * u),
            &tfit,
            14.0 * u,
            Face::Bold,
            Rgba::hex(0xffffff),
        );

        let badge = short_system_code(sys.folder);
        let bw = home.text.width(badge, 10.0 * u, Face::MonoBold) + 12.0 * u;
        let br = Rect::new(rect.x + 11.0 * u, rect.y + rect.h - 24.0 * u, bw, 16.0 * u);
        canvas.rounded(br, 4.0 * u, Rgba(0, 0, 0, 155));
        home.text.draw_centred(
            canvas,
            (br.x + br.w * 0.5, br.y + 11.5 * u),
            badge,
            10.0 * u,
            Face::MonoBold,
            Rgba::hex(0xe2e8f0),
        );
        if let Some(yr) = year {
            home.text.draw(
                canvas,
                (br.x + br.w + 6.0 * u, br.y + 11.5 * u),
                &yr.to_string(),
                10.5 * u,
                Face::Mono,
                Rgba::hex(0xcbd5e1),
            );
        }
    } else {
        crate::style::draw_no_art_card(
            canvas,
            &mut home.text,
            rect,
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

    if active {
        canvas.glow_outline(rect, r, 3.0 * u, c.accent);
    } else {
        canvas.outline(rect, r, 1.0, Rgba(255, 255, 255, 26));
    }
}

fn draw_deck_grid(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let shown = home.visible();
    let inner =
        Rect::new(area.x + 26.0 * u, area.y + 10.0 * u, area.w - 52.0 * u, area.h - 14.0 * u);
    let gap = 16.0 * u;
    let least = 175.0 * u;
    let cols = (((inner.w + gap) / (least + gap)).floor() as usize).max(1);
    let tile_w = (inner.w - gap * (cols as f32 - 1.0)) / cols as f32;
    let tile_h = tile_w * 1.28;
    let rows = (((inner.h + gap) / (tile_h + gap)).floor() as usize).max(1);
    home.seen = (rows, cols);
    home.top = home.top.clamp(0.0, shown.len().div_ceil(cols).saturating_sub(rows) as f32);
    canvas.clip(inner);
    let first = home.top.floor() as usize;
    let offset = (home.top - first as f32) * (tile_h + gap);
    for (at, &group_at) in shown.iter().enumerate().skip(first * cols).take((rows + 1) * cols) {
        let (row, col) = (at / cols - first, at % cols);
        let tile = Rect::new(
            inner.x + col as f32 * (tile_w + gap),
            inner.y + row as f32 * (tile_h + gap) - offset,
            tile_w,
            tile_h,
        );
        let group = home.groups[group_at].clone();
        let game = home.entry(group.chosen()).clone();
        draw_deck_fullbleed_card(home, canvas, tile, &game, at == home.chosen, u);
        home.hits.push((tile, Hit::Game(at)));
    }
    canvas.unclip();
}

fn draw_deck_couch_list(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let glass = if light { Rgba(255, 255, 255, 200) } else { Rgba(15, 22, 38, 195) };
    let pad = 26.0 * u;
    let list_w = (area.w - pad * 2.0 - 20.0 * u) * 0.56;
    let list = Rect::new(area.x + pad, area.y + 8.0 * u, list_w, area.h - 14.0 * u);
    let shown = home.visible();
    let row_h = 66.0 * u;
    let rows = ((list.h / row_h).floor() as usize).max(1);
    home.seen = (rows, 1);
    home.top = home.top.clamp(0.0, shown.len().saturating_sub(rows) as f32);
    canvas.clip(list);
    let first = home.top.floor() as usize;
    let offset = (home.top - first as f32) * row_h;
    for (line, &at) in shown.iter().enumerate().skip(first).take(rows + 1) {
        let y = list.y + (line - first) as f32 * row_h - offset;
        let row = Rect::new(list.x, y, list.w, row_h - 8.0 * u);
        let group = home.groups[at].clone();
        let entry = home.entry(group.chosen()).clone();
        let active = line == home.chosen;
        canvas.rounded(row, 14.0 * u, if active { c.raised } else { glass });
        if active {
            canvas.glow_outline(row, 14.0 * u, 2.2 * u, c.accent);
        } else {
            canvas.outline(row, 14.0 * u, 1.0, Rgba(255, 255, 255, 18));
        }
        let thumb = Rect::new(row.x + 9.0 * u, row.y + 7.0 * u, row.h - 14.0 * u, row.h - 14.0 * u);
        super::draw_mini_thumb(home, canvas, thumb, &entry, 8.0 * u, u);
        let tx = thumb.x + thumb.w + 14.0 * u;
        let (facts, _) = home.facts_of(&entry);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let max_w =
            (row.x + row.w - tx - if stage.is_some() { 94.0 * u } else { 16.0 * u }).max(60.0);
        let name = home.display_name(&entry);
        let nfit = home.text.fit(&name, 16.5 * u, Face::Bold, max_w);
        home.text.draw(canvas, (tx, row.y + 25.0 * u), &nfit, 16.5 * u, Face::Bold, c.text);
        let sub = format!("{}  ·  {}", SYSTEMS[entry.system].label, entry.tags());
        let sfit = home.text.fit(&sub, 12.5 * u, Face::Regular, max_w);
        home.text.draw(canvas, (tx, row.y + 45.0 * u), &sfit, 12.5 * u, Face::Regular, c.dim);
        if let Some(st) = stage {
            let col = c.stages[st.at()];
            let lbl = st.words();
            let pw = home.text.width(lbl, 11.0 * u, Face::Bold) + 18.0 * u;
            let pr = Rect::new(
                row.x + row.w - pw - 12.0 * u,
                row.y + (row.h - 22.0 * u) * 0.5,
                pw,
                22.0 * u,
            );
            canvas.rounded(pr, 11.0 * u, col.alpha(42));
            home.text.draw_centred(
                canvas,
                (pr.x + pr.w * 0.5, pr.y + 15.0 * u),
                lbl,
                11.0 * u,
                Face::Bold,
                col.lighten(0.25),
            );
        }
        home.hits.push((row, Hit::Game(line)));
    }
    canvas.unclip();

    // Right frosted Hero Details Card
    let panel = Rect::new(
        list.x + list.w + 20.0 * u,
        list.y,
        (area.x + area.w - pad - (list.x + list.w + 20.0 * u)).max(220.0 * u),
        list.h,
    );
    canvas.rounded(panel, 16.0 * u, glass);
    canvas.outline(panel, 16.0 * u, 1.0, Rgba(255, 255, 255, 26));
    if let Some(group) = home.chosen_group().cloned() {
        let game = home.entry(group.chosen()).clone();
        let display = home.display_name(&game);
        let (facts, _) = home.facts_of(&game);
        let (hero_img, logo_img, box_img, blur_img) = home.artwork_of(&game);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[game.system];
        let inner = panel.inset(16.0 * u);
        let hdr = Rect::new(inner.x, inner.y, inner.w, (inner.h * 0.42).min(inner.w * 0.54));
        crate::style::draw_hero_header(
            canvas,
            &mut home.text,
            hdr,
            hero_img.as_deref(),
            logo_img.as_deref(),
            box_img.as_deref(),
            blur_img.as_deref(),
            &display,
            sys.label,
            short_system_code(sys.folder),
            year,
            home.logos.systems[game.system].as_ref(),
            c.system(game.system),
            stage,
            &theme,
            u,
        );
        let mut y = hdr.y + hdr.h + 26.0 * u;
        for line in home.text.wrap(&display, 22.0 * u, Face::Bold, inner.w, 2) {
            home.text.draw(canvas, (inner.x, y), &line, 22.0 * u, Face::Bold, c.text);
            y += 26.0 * u;
        }
        let btn_r = Rect::new(inner.x, y - 4.0 * u, 128.0 * u, 36.0 * u);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            btn_r,
            Some(ui::PLAY),
            "Play Now",
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((btn_r, Hit::DetailPlay));
        let act_r = Rect::new(btn_r.x + btn_r.w + 8.0 * u, btn_r.y, 108.0 * u, 36.0 * u);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            act_r,
            None,
            "Actions",
            false,
            false,
            &theme,
            u,
        );
        home.hits.push((act_r, Hit::DetailActions));
        y = btn_r.y + btn_r.h + 20.0 * u;
        if let Some(f) = &facts {
            let _ = cards::description(
                canvas,
                &mut home.text,
                (inner.x, y),
                (inner.w, inner.y + inner.h),
                f,
                &theme,
                u,
            );
        }
    }
}

/// Floating centered glass bottom prompt capsule (`(A) Play  (X) Versions  (Y) Search  [Select] View  [Start] Menu`).
fn draw_floating_prompt_capsule(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    size: (f32, f32),
    u: f32,
) {
    let c = home.theme.colours;
    let light = crate::style::is_light(c.background);
    let glass = if light { Rgba(255, 255, 255, 232) } else { Rgba(13, 19, 34, 224) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 34) };
    let cap_h = 38.0 * u;

    // Show toast notice inside the capsule when present.
    if let Some((said, _)) = &home.said {
        let w = (home.text.width(said, 13.5 * u, Face::Bold) + 36.0 * u).min(size.0 - 40.0 * u);
        let r = Rect::new((size.0 - w) * 0.5, size.1 - cap_h - 10.0 * u, w, cap_h);
        canvas.shadow(r, cap_h * 0.5, 10.0 * u, 3.0 * u, Rgba(0, 0, 0, 90));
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

    let items: [(&str, Rgba, &str, bool); 5] = [
        ("A", Rgba::hex(0x22c55e), "Play", true),
        ("X", Rgba::hex(0x3b82f6), "Versions & Core", true),
        ("Y", Rgba::hex(0xeab308), "Search", true),
        ("Select", c.raised, "View", false),
        ("Start", c.raised, "Menu", false),
    ];
    let mut total_w = 24.0 * u;
    for (badge, _, lbl, round) in items {
        let bw =
            if round { 22.0 * u } else { home.text.width(badge, 11.0 * u, Face::Bold) + 14.0 * u };
        total_w += bw + 6.0 * u + home.text.width(lbl, 12.5 * u, Face::Regular) + 18.0 * u;
    }
    let cap_w = total_w.min(size.0 - 32.0 * u);
    let cap = Rect::new((size.0 - cap_w) * 0.5, size.1 - cap_h - 10.0 * u, cap_w, cap_h);
    canvas.shadow(cap, cap_h * 0.5, 12.0 * u, 4.0 * u, Rgba(0, 0, 0, 100));
    canvas.rounded(cap, cap_h * 0.5, glass);
    canvas.outline(cap, cap_h * 0.5, 1.0, border);

    let mut x = cap.x + 16.0 * u;
    let cy = cap.y + cap.h * 0.5;
    for (badge, col, lbl, round) in items {
        let bw =
            if round { 22.0 * u } else { home.text.width(badge, 11.0 * u, Face::Bold) + 14.0 * u };
        if x + bw + 40.0 * u > cap.x + cap.w {
            break;
        }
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
            canvas.rounded(br, 5.0 * u, col);
            canvas.outline(br, 5.0 * u, 1.0, border);
            home.text.draw_centred(
                canvas,
                (br.x + br.w * 0.5, cy + 4.0 * u),
                badge,
                10.5 * u,
                Face::Bold,
                c.text,
            );
        }
        x += bw + 7.0 * u;
        x += home.text.draw(canvas, (x, cy + 4.5 * u), lbl, 12.5 * u, Face::Regular, c.text)
            + 18.0 * u;
    }
}
