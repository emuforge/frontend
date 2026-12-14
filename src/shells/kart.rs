//! **KART: Tactile Hardware OS** (matches `kart-hardware-os.html` / `kart.png`).
//!
//! Precision Japanese AV/gaming hardware layout:
//! - **2-Tier Hardware Header**:
//!   - Row 1 (`54px`): `EMUFORGE / KART-01 // DECK` mono brand | Center `[LB] ... [RB]` Console
//!     Hardware Rail with razor-sharp 2.5px vermilion bottom LED underline & vertical hairlines |
//!     Right hairline `[Search]`, `[Menu]`, `[Settings]` hardware buttons.
//!   - Row 2 (`36px`): Left vermilion status LED `● COLLECTION // N TITLES` | Right 4-segment
//!     inline view switcher `[ SHELF | HERO | GRID | SPECS ]`.
//! - **SHELF Split Workspace** (55% left thumbnail-equipped media list with `[● PLAYABLE]` mono
//!   plates & star / 45% right full-height Hardware Inspector with cover beside Launch/Versions,
//!   **2x3 hairline Spec Grid**, bordered synopsis card, and 3 bottom hardware action buttons).
//! - **Hardware Keycap Footer Strip** (`[A] Play  [X] Versions ...` + `ZERO-CPU IDLE // READY`).

use crate::SYSTEMS;
use crate::cards;
use crate::draw::{Canvas, Face, Rect, Rgba};
use crate::home::{FocusZone, Hit, Home, Layout, TabKind, bytes, short_system_code};
use crate::icons::ui;

use super::{
    console_bus_code, draw_csd_if_windowed, draw_empty_or_no_match, draw_keycap, draw_mini_thumb,
    draw_search_results, draw_top_strips_after, reserve_top_strips, tab_info,
};

/// Renders the complete KART desktop shell and returns the overlay bounding rect.
pub fn draw(home: &mut Home, canvas: &mut Canvas<'_>, u: f32) -> Rect {
    let size = canvas.size();
    let row1_h = 54.0 * u;
    let row2_h = 36.0 * u;
    let top_h = row1_h + row2_h;
    let bot_h = 36.0 * u;

    draw_hardware_header(
        home,
        canvas,
        Rect::new(0.0, 0.0, size.0, row1_h),
        Rect::new(0.0, row1_h, size.0, row2_h),
        u,
    );

    let mut content = Rect::new(0.0, top_h, size.0, (size.1 - top_h - bot_h).max(120.0 * u));
    let strips = reserve_top_strips(home, &mut content, u);

    if !draw_empty_or_no_match(home, canvas, content, u) {
        if home.search.keys.is_some() {
            draw_search_results(home, canvas, content, u);
        } else {
            match home.layout {
                Layout::List => draw_kart_shelf(home, canvas, content, u),
                Layout::Showcase => draw_kart_hero_cinema(home, canvas, content, u),
                Layout::Tiles => home.draw_tiles(canvas, content, u),
                Layout::Compact => home.draw_compact(canvas, content, u),
            }
        }
    }

    draw_top_strips_after(home, canvas, strips, u);
    draw_hardware_footer(home, canvas, Rect::new(0.0, size.1 - bot_h, size.0, bot_h), u);
    Rect::new(0.0, top_h, size.0, size.1 - top_h - bot_h)
}

fn draw_hardware_header(home: &mut Home, canvas: &mut Canvas<'_>, row1: Rect, row2: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;

    // Row 1: Matte obsidian/titanium top deck + 1px bottom hairline.
    canvas.fill(row1, c.panel);
    canvas.hairline_h(row1.x, row1.y + row1.h - 1.0, row1.w, c.high);
    home.hits.push((row1, Hit::TitleBarDrag));

    // Left hardware brand plate (`EMUFORGE` / `KART-01 // DECK`)
    let brand_w = 158.0 * u;
    let lx = 16.0 * u;
    canvas.circle((lx + 4.0 * u, row1.y + 19.0 * u), 4.0 * u, c.accent);
    home.text.draw(
        canvas,
        (lx + 15.0 * u, row1.y + 24.0 * u),
        "EMUFORGE",
        14.5 * u,
        Face::MonoBold,
        c.text,
    );
    home.text.draw(
        canvas,
        (lx + 15.0 * u, row1.y + 40.0 * u),
        "KART-01 // DECK",
        9.5 * u,
        Face::Mono,
        c.dim,
    );
    let lx = brand_w;
    canvas.hairline_v(lx, row1.y + 8.0 * u, row1.h - 16.0 * u, c.high);

    // Right controls + CSD
    let mut right = draw_csd_if_windowed(home, canvas, row1, u);
    let btn_h = 30.0 * u;
    let btn_y = row1.y + (row1.h - btn_h) * 0.5;
    let by = btn_y + btn_h * 0.5 + 4.2 * u;

    // Settings gear button
    let gear_r = Rect::new(right - btn_h, btn_y, btn_h, btn_h);
    let gear_foc = home.focus == FocusZone::TopBar(2);
    canvas.rounded(gear_r, 5.0 * u, if gear_foc { c.accent } else { c.background });
    canvas.outline(gear_r, 5.0 * u, 1.0, if gear_foc { c.accent } else { c.high });
    home.text.draw_centred(
        canvas,
        (gear_r.x + gear_r.w * 0.5, by),
        ui::GEAR,
        14.5 * u,
        Face::Icons,
        if gear_foc { c.on_accent } else { c.text },
    );
    home.hits.push((gear_r, Hit::Settings));
    right = gear_r.x - 6.0 * u;

    // Menu button
    let menu_w = 72.0 * u;
    let menu_r = Rect::new(right - menu_w, btn_y, menu_w, btn_h);
    canvas.rounded(menu_r, 5.0 * u, c.background);
    canvas.outline(menu_r, 5.0 * u, 1.0, c.high);
    home.text.draw(canvas, (menu_r.x + 10.0 * u, by), ui::LIST, 13.0 * u, Face::Icons, c.dim);
    home.text.draw(canvas, (menu_r.x + 28.0 * u, by), "Menu", 12.0 * u, Face::Bold, c.text);
    home.hits.push((menu_r, Hit::StartMenu));
    right = menu_r.x - 6.0 * u;

    // Search button
    let srch_w = 82.0 * u;
    let srch_r = Rect::new(right - srch_w, btn_y, srch_w, btn_h);
    let srch_lit = home.search.open || home.focus == FocusZone::TopBar(0);
    canvas.rounded(srch_r, 5.0 * u, if srch_lit { c.accent } else { c.background });
    canvas.outline(srch_r, 5.0 * u, 1.0, if srch_lit { c.accent } else { c.high });
    let sfg = if srch_lit { c.on_accent } else { c.text };
    home.text.draw(canvas, (srch_r.x + 10.0 * u, by), ui::SEARCH, 13.0 * u, Face::Icons, sfg);
    home.text.draw(canvas, (srch_r.x + 28.0 * u, by), "Search", 12.0 * u, Face::Bold, sfg);
    home.hits.push((srch_r, Hit::Search));
    right = srch_r.x - 12.0 * u;

    // Center Console Hardware Rail: [LB]  ★ Favorites 7 | All Games 14 | NES 2 | SNES 3 ... [RB]
    let cy = row1.y + row1.h * 0.5;
    let lb_w = draw_keycap(canvas, &mut home.text, lx + 12.0 * u, cy, "LB", &theme, u);
    home.hits.push((
        Rect::new(lx + 10.0 * u, row1.y + 8.0 * u, lb_w + 4.0 * u, row1.h - 16.0 * u),
        Hit::TabStep(-1),
    ));
    let rb_w = 28.0 * u;
    let rb_x = right - rb_w;
    draw_keycap(canvas, &mut home.text, rb_x, cy, "RB", &theme, u);
    home.hits.push((
        Rect::new(rb_x - 2.0 * u, row1.y + 8.0 * u, rb_w + 4.0 * u, row1.h - 16.0 * u),
        Hit::TabStep(1),
    ));

    let rail = Rect::new(
        lx + 12.0 * u + lb_w + 10.0 * u,
        row1.y,
        (rb_x - (lx + 12.0 * u + lb_w + 20.0 * u)).max(60.0),
        row1.h,
    );
    let tabs = home.tabs();
    let mut widths = Vec::with_capacity(tabs.len());
    let icon_sz = 17.0 * u;
    for &kind in &tabs {
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        let tw = home.text.width(&lbl, 13.0 * u, Face::Bold);
        let cw = home.text.width(&cnt.to_string(), 10.5 * u, Face::MonoBold) + 12.0 * u;
        widths.push(
            tw + cw + 24.0 * u + if img.is_some() || is_fav { icon_sz + 6.0 * u } else { 0.0 },
        );
    }
    let whole: f32 = widths.iter().sum();
    let starts: Vec<f32> =
        widths.iter().scan(0.0, |acc, &w| Some(std::mem::replace(acc, *acc + w))).collect();
    if whole > rail.w && !tabs.is_empty() {
        let cur = home.tab.min(tabs.len() - 1);
        let (st, w) = (starts[cur], widths[cur]);
        if st < home.tabs_moved {
            home.tabs_moved = st;
        } else if st + w > home.tabs_moved + rail.w {
            home.tabs_moved = st + w - rail.w;
        }
        home.tabs_moved = home.tabs_moved.clamp(0.0, (whole - rail.w).max(0.0));
    } else {
        home.tabs_moved = 0.0;
    }

    canvas.clip(rail);
    let fav_col = Rgba::hex(0xf5b942);
    for (at, &kind) in tabs.iter().enumerate() {
        let x = rail.x + starts[at] - home.tabs_moved;
        let r = Rect::new(x, rail.y, widths[at], rail.h);
        if r.x + r.w < rail.x || r.x > rail.x + rail.w {
            continue;
        }
        let active = at == home.tab;
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        if active {
            canvas.fill(Rect::new(r.x, r.y + 1.0, r.w, r.h - 2.0), c.raised.alpha(160));
            canvas.fill(Rect::new(r.x, r.y + r.h - 3.0 * u, r.w, 3.0 * u), c.accent);
        }
        canvas.hairline_v(r.x + r.w - 1.0, r.y + 12.0 * u, r.h - 24.0 * u, c.high.alpha(110));
        let mut tx = r.x + 12.0 * u;
        let bl = cy + 4.5 * u;
        if is_fav {
            home.text.draw(
                canvas,
                (tx, bl),
                ui::STAR,
                14.0 * u,
                Face::Icons,
                if active { fav_col } else { c.dim },
            );
            tx += icon_sz + 4.0 * u;
        } else if let Some(im) = img {
            canvas.image(
                Rect::new(tx, cy - icon_sz * 0.5, icon_sz, icon_sz),
                im,
                if active { 1.0 } else { 0.72 },
            );
            tx += icon_sz + 6.0 * u;
        }
        tx += home.text.draw(
            canvas,
            (tx, bl),
            &lbl,
            13.0 * u,
            Face::Bold,
            if active { c.text } else { c.dim },
        ) + 7.0 * u;
        let cnt_s = cnt.to_string();
        let cw = home.text.width(&cnt_s, 10.5 * u, Face::MonoBold) + 10.0 * u;
        let cr = Rect::new(tx, cy - 9.0 * u, cw, 18.0 * u);
        canvas.rounded(cr, 3.0 * u, if active { c.background } else { c.raised.alpha(140) });
        home.text.draw_centred(
            canvas,
            (cr.x + cr.w * 0.5, cr.y + 12.5 * u),
            &cnt_s,
            10.5 * u,
            Face::MonoBold,
            if active { c.text } else { c.dim },
        );

        let x0 = r.x.max(rail.x);
        let x1 = (r.x + r.w).min(rail.x + rail.w);
        if x1 > x0 {
            home.hits.push((Rect::new(x0, r.y, x1 - x0, r.h), Hit::Tab(at)));
        }
    }
    canvas.unclip();

    // Row 2: Sub-telemetry bar (`● ALL GAMES // 14 TITLES`) + 4-segment inline view switcher (`SHELF | HERO | GRID | SPECS`)
    canvas.fill(row2, c.background);
    canvas.hairline_h(row2.x, row2.y + row2.h - 1.0, row2.w, c.high);
    let cy2 = row2.y + row2.h * 0.5;
    canvas.circle((18.0 * u, cy2), 3.8 * u, c.accent);
    let col_name = match home.tabs().get(home.tab).copied() {
        Some(TabKind::Favorites) => "FAVORITES".to_owned(),
        Some(TabKind::All) => "ALL GAMES".to_owned(),
        Some(TabKind::System(s)) => SYSTEMS[s].label.to_ascii_uppercase(),
        None => "LIBRARY".to_owned(),
    };
    let sub_txt = format!("{col_name} // {} TITLES", home.visible().len());
    home.text.draw(canvas, (28.0 * u, cy2 + 4.0 * u), &sub_txt, 11.0 * u, Face::MonoBold, c.dim);

    // 4-segment inline View Switcher on the right: [ SHELF | HERO | GRID | SPECS ]
    let segs = [
        ("SHELF", Layout::List),
        ("HERO", Layout::Showcase),
        ("GRID", Layout::Tiles),
        ("SPECS", Layout::Compact),
    ];
    let seg_w = 56.0 * u;
    let sw_w = seg_w * 4.0;
    let sw_h = 24.0 * u;
    let sw_r = Rect::new(row2.x + row2.w - sw_w - 16.0 * u, cy2 - sw_h * 0.5, sw_w, sw_h);
    canvas.rounded(sw_r, 4.0 * u, c.panel);
    canvas.outline(sw_r, 4.0 * u, 1.0, c.high);
    for (i, (lbl, layout)) in segs.into_iter().enumerate() {
        let sr = Rect::new(sw_r.x + i as f32 * seg_w, sw_r.y, seg_w, sw_h);
        let active = home.layout == layout;
        if active {
            canvas.rounded(sr.inset(1.5), 3.0 * u, c.raised);
        }
        home.text.draw_centred(
            canvas,
            (sr.x + sr.w * 0.5, sr.y + sw_h * 0.5 + 3.8 * u),
            lbl,
            10.5 * u,
            Face::MonoBold,
            if active { c.text } else { c.dim },
        );
        home.hits.push((sr, Hit::SetLayout(layout)));
    }
}

/// KART's signature SHELF split workspace (55% left thumbnail list / 45% right Hardware Inspector Deck).
fn draw_kart_shelf(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let split_x = area.x + (area.w * 0.54).round();
    canvas.hairline_v(split_x, area.y, area.h, c.high);

    // Left 54%: Tactile Media List with miniature 44x44 square thumbnails + `[● PLAYABLE]` plates + star!
    let list = Rect::new(
        area.x + 14.0 * u,
        area.y + 10.0 * u,
        split_x - area.x - 28.0 * u,
        area.h - 20.0 * u,
    );
    let shown = home.visible();
    let row_h = 68.0 * u;
    let rows = ((list.h / row_h).floor() as usize).max(1);
    home.seen = (rows, 1);
    home.top = home.top.clamp(0.0, shown.len().saturating_sub(rows) as f32);
    canvas.clip(list);
    let first = home.top.floor() as usize;
    let offset = (home.top - first as f32) * row_h;
    let fav_col = Rgba::hex(0xf5b942);

    for (line, &at) in shown.iter().enumerate().skip(first).take(rows + 1) {
        let y = list.y + (line - first) as f32 * row_h - offset;
        let row = Rect::new(list.x, y, list.w, row_h - 6.0 * u);
        let group = home.groups[at].clone();
        let entry = home.entry(group.chosen()).clone();
        let active = line == home.chosen;
        let sys = &SYSTEMS[entry.system];
        let sys_col = c.system(entry.system);

        if active {
            canvas.rounded(row, 6.0 * u, c.panel);
            canvas.outline(row, 6.0 * u, 1.5, c.accent);
        } else {
            canvas.hairline_h(
                row.x + 6.0 * u,
                row.y + row.h + 2.0 * u,
                row.w - 12.0 * u,
                c.high.alpha(80),
            );
        }

        // Miniature 44x44 cover thumbnail
        let th_s = 46.0 * u;
        let thumb = Rect::new(row.x + 10.0 * u, row.y + (row.h - th_s) * 0.5, th_s, th_s);
        draw_mini_thumb(home, canvas, thumb, &entry, 5.0 * u, u);

        let (facts, _) = home.facts_of(&entry);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let is_fav = home.is_group_favorite(&group);

        // Right-aligned `[● PLAYABLE]` plate + Favorite star
        let mut rx = row.x + row.w - 12.0 * u;
        rx -= 18.0 * u;
        home.text.draw_centred(
            canvas,
            (rx + 9.0 * u, row.y + row.h * 0.5 + 5.0 * u),
            ui::STAR,
            14.5 * u,
            Face::Icons,
            if is_fav { fav_col } else { c.high },
        );
        rx -= 10.0 * u;

        if let Some(st) = stage {
            let col = c.stages[st.at()];
            let lbl = st.words().to_ascii_uppercase();
            let pw = home.text.width(&lbl, 10.0 * u, Face::MonoBold) + 22.0 * u;
            let pr = Rect::new(rx - pw, row.y + (row.h - 22.0 * u) * 0.5, pw, 22.0 * u);
            canvas.rounded(pr, 4.0 * u, c.background);
            canvas.outline(pr, 4.0 * u, 1.0, c.high);
            canvas.circle((pr.x + 8.0 * u, pr.y + pr.h * 0.5), 3.0 * u, col);
            home.text.draw(
                canvas,
                (pr.x + 15.0 * u, pr.y + 14.5 * u),
                &lbl,
                10.0 * u,
                Face::MonoBold,
                c.dim,
            );
            rx = pr.x - 10.0 * u;
        }

        // Title + monospace hardware spec sub-strip
        let tx = thumb.x + thumb.w + 14.0 * u;
        let max_w = (rx - tx).max(80.0 * u);
        let title = home.display_name(&entry);
        let tfit = home.text.fit(&title, 15.5 * u, Face::Bold, max_w);
        home.text.draw(canvas, (tx, row.y + 25.0 * u), &tfit, 15.5 * u, Face::Bold, c.text);

        let mut sx = tx;
        let sub_y = row.y + 45.0 * u;
        let scode = sys.label.to_ascii_uppercase();
        sx += home.text.draw(canvas, (sx, sub_y), &scode, 11.0 * u, Face::MonoBold, sys_col)
            + 8.0 * u;
        if let Some(yr) = year {
            sx += home.text.draw(canvas, (sx, sub_y), &yr.to_string(), 11.0 * u, Face::Mono, c.dim)
                + 8.0 * u;
        }
        let tags = entry.tags();
        let chip_txt = if !tags.is_empty() {
            if group.versions.len() > 1 {
                format!("{tags} +{}", group.versions.len() - 1)
            } else {
                tags
            }
        } else if group.versions.len() > 1 {
            format!("{} VER", group.versions.len())
        } else {
            String::new()
        };
        if !chip_txt.is_empty() && sx + 48.0 * u < rx {
            let cw = (home.text.width(&chip_txt, 10.0 * u, Face::Mono) + 10.0 * u).min(rx - sx);
            let cr = Rect::new(sx, sub_y - 11.5 * u, cw, 16.0 * u);
            canvas.rounded(cr, 3.0 * u, c.background);
            canvas.outline(cr, 3.0 * u, 1.0, c.high);
            let cf = home.text.fit(&chip_txt, 10.0 * u, Face::Mono, cw - 6.0 * u);
            home.text.draw_centred(
                canvas,
                (cr.x + cr.w * 0.5, sub_y - 0.5 * u),
                &cf,
                10.0 * u,
                Face::Mono,
                c.dim,
            );
            sx += cw + 6.0 * u;
        }
        let core = crate::games::player_for(entry.system, &entry.path).name().to_ascii_uppercase();
        if sx + 48.0 * u < rx {
            let cw = (home.text.width(&core, 10.0 * u, Face::Mono) + 10.0 * u).min(rx - sx);
            let cr = Rect::new(sx, sub_y - 11.5 * u, cw, 16.0 * u);
            canvas.rounded(cr, 3.0 * u, c.background);
            canvas.outline(cr, 3.0 * u, 1.0, c.high);
            let cf = home.text.fit(&core, 10.0 * u, Face::Mono, cw - 6.0 * u);
            home.text.draw_centred(
                canvas,
                (cr.x + cr.w * 0.5, sub_y - 0.5 * u),
                &cf,
                10.0 * u,
                Face::Mono,
                c.dim,
            );
        }

        home.hits.push((row, Hit::Game(line)));
    }
    canvas.unclip();

    // Right 46%: Full-Height Hardware Inspector Deck (matches kart.png!)
    let insp = Rect::new(split_x + 1.0, area.y, area.x + area.w - split_x - 1.0, area.h);
    let inner = insp.inset(20.0 * u);
    let Some(group) = home.chosen_group().cloned() else { return };
    let game = home.entry(group.chosen()).clone();
    let display = home.display_name(&game);
    let (facts, _) = home.facts_of(&game);
    let (hero_img, logo_img, box_img, blur_img) = home.artwork_of(&game);
    let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
    let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
    let sys = &SYSTEMS[game.system];
    let sys_col = c.system(game.system);
    let core_name = crate::games::player_for(game.system, &game.path).name().to_owned();

    // Top block: Hero banner if SteamGridDB Hero exists, OR vertical cover beside Title/Launch/Versions!
    let mut y = inner.y;
    if hero_img.is_some() {
        let hh = (inner.h * 0.30).clamp(130.0 * u, 185.0 * u);
        let hrect = Rect::new(inner.x, y, inner.w, hh);
        crate::style::draw_hero_header(
            canvas,
            &mut home.text,
            hrect,
            hero_img.as_deref(),
            logo_img.as_deref(),
            box_img.as_deref(),
            blur_img.as_deref(),
            &display,
            sys.label,
            short_system_code(sys.folder),
            year,
            home.logos.systems[game.system].as_ref(),
            sys_col,
            stage,
            &theme,
            u,
        );
        y += hh + 14.0 * u;
        let serial =
            format!("{} // {}", short_system_code(sys.folder), console_bus_code(sys.folder));
        home.text.draw(
            canvas,
            (inner.x, y + 11.0 * u),
            &serial,
            10.5 * u,
            Face::MonoBold,
            c.accent,
        );
        let tfit = home.text.fit(&display, 21.0 * u, Face::Bold, inner.w);
        home.text.draw(canvas, (inner.x, y + 36.0 * u), &tfit, 21.0 * u, Face::Bold, c.text);
        let btn_y = y + 48.0 * u;
        let lbtn = Rect::new(inner.x, btn_y, 126.0 * u, 36.0 * u);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            lbtn,
            Some(ui::PLAY),
            "Launch",
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((lbtn, Hit::DetailPlay));
        let vbtn = Rect::new(lbtn.x + lbtn.w + 8.0 * u, btn_y, 124.0 * u, 36.0 * u);
        let vlbl = format!("Versions ({})", group.versions.len());
        crate::style::draw_button(
            canvas,
            &mut home.text,
            vbtn,
            None,
            &vlbl,
            false,
            false,
            &theme,
            u,
        );
        home.hits.push((vbtn, Hit::Versions));
        y = btn_y + 48.0 * u;
    } else {
        let art_w = (156.0 * u).min(inner.w * 0.36);
        let art_h = (art_w * 1.28).min(inner.h * 0.40);
        let art_r = Rect::new(inner.x, y, art_w, art_h);
        if let Some(cover) = box_img.as_deref() {
            cards::picture(canvas, art_r, cover, &theme, u);
        } else {
            crate::style::draw_no_art_card(
                canvas,
                &mut home.text,
                art_r,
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
        let ix = art_r.x + art_r.w + 18.0 * u;
        let iw = (inner.x + inner.w - ix).max(140.0 * u);
        let serial =
            format!("{} // {}", short_system_code(sys.folder), console_bus_code(sys.folder));
        home.text.draw(canvas, (ix, y + 14.0 * u), &serial, 10.5 * u, Face::MonoBold, c.accent);
        let mut ty = y + 40.0 * u;
        for line in home.text.wrap(&display, 21.0 * u, Face::Bold, iw, 2) {
            home.text.draw(canvas, (ix, ty), &line, 21.0 * u, Face::Bold, c.text);
            ty += 25.0 * u;
        }
        // Inline status + region + core chips
        let chip_y = ty - 6.0 * u;
        let mut cx = ix;
        if let Some(st) = stage {
            let col = c.stages[st.at()];
            let lbl = st.words().to_ascii_uppercase();
            let pw = home.text.width(&lbl, 10.0 * u, Face::MonoBold) + 22.0 * u;
            let pr = Rect::new(cx, chip_y, pw, 22.0 * u);
            canvas.rounded(pr, 4.0 * u, c.panel);
            canvas.outline(pr, 4.0 * u, 1.0, c.high);
            canvas.circle((pr.x + 8.0 * u, pr.y + 11.0 * u), 3.0 * u, col);
            home.text.draw(
                canvas,
                (pr.x + 15.0 * u, pr.y + 14.5 * u),
                &lbl,
                10.0 * u,
                Face::MonoBold,
                c.text,
            );
            cx += pw + 6.0 * u;
        }
        let c_up = core_name.to_ascii_uppercase();
        let cw = (home.text.width(&c_up, 10.0 * u, Face::MonoBold) + 14.0 * u)
            .min((ix + iw - cx).max(40.0));
        let cr = Rect::new(cx, chip_y, cw, 22.0 * u);
        canvas.rounded(cr, 4.0 * u, c.panel);
        canvas.outline(cr, 4.0 * u, 1.0, c.high);
        let cfit = home.text.fit(&c_up, 10.0 * u, Face::MonoBold, cw - 8.0 * u);
        home.text.draw_centred(
            canvas,
            (cr.x + cr.w * 0.5, cr.y + 14.5 * u),
            &cfit,
            10.0 * u,
            Face::MonoBold,
            c.dim,
        );

        // Vermilion [A Launch] + [X Versions] + [...] buttons
        let btn_y = chip_y + 34.0 * u;
        let lbtn = Rect::new(ix, btn_y, 118.0 * u, 38.0 * u);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            lbtn,
            Some(ui::PLAY),
            "Launch",
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((lbtn, Hit::DetailPlay));
        let vbtn_w =
            (118.0 * u).min((ix + iw - (lbtn.x + lbtn.w + 8.0 * u) - 42.0 * u).max(80.0 * u));
        let vbtn = Rect::new(lbtn.x + lbtn.w + 8.0 * u, btn_y, vbtn_w, 38.0 * u);
        let vlbl = format!("Versions ({})", group.versions.len());
        crate::style::draw_button(
            canvas,
            &mut home.text,
            vbtn,
            None,
            &vlbl,
            false,
            false,
            &theme,
            u,
        );
        home.hits.push((vbtn, Hit::Versions));
        let more_r = Rect::new(vbtn.x + vbtn.w + 6.0 * u, btn_y, 36.0 * u, 38.0 * u);
        if more_r.x + more_r.w <= inner.x + inner.w + 2.0 {
            crate::style::draw_button(
                canvas,
                &mut home.text,
                more_r,
                Some(ui::DOTS),
                "",
                false,
                false,
                &theme,
                u,
            );
            home.hits.push((more_r, Hit::DetailActions));
        }
        y = art_r.y + art_r.h + 18.0 * u;
    }

    // 2x3 Machined Hairline Spec Grid (signature KART spec table!)
    let grid_h = 114.0 * u;
    let grid = Rect::new(inner.x, y, inner.w, grid_h);
    canvas.rounded(grid, 6.0 * u, c.panel);
    canvas.outline(grid, 6.0 * u, 1.0, c.high);
    let col_w = grid.w / 3.0;
    let cell_h = grid.h * 0.5;
    canvas.hairline_h(grid.x, grid.y + cell_h, grid.w, c.high);
    canvas.hairline_v(grid.x + col_w, grid.y, grid.h, c.high);
    canvas.hairline_v(grid.x + col_w * 2.0, grid.y, grid.h, c.high);

    let yr_reg = format!(
        "{} // {}",
        year.map(|v| v.to_string()).unwrap_or_else(|| "----".into()),
        if game.tags().is_empty() { short_system_code(sys.folder).to_owned() } else { game.tags() }
    );
    let dev = facts
        .as_ref()
        .and_then(|f| f.developer.as_ref())
        .map(|d| d.value.clone())
        .unwrap_or_else(|| "-".into());
    let pub_val = facts
        .as_ref()
        .and_then(|f| f.publisher.as_ref())
        .map(|p| p.value.clone())
        .or_else(|| game.title.filter(|t| !t.publisher.is_empty()).map(|t| t.publisher.to_owned()))
        .unwrap_or_else(|| "-".into());
    let genre = facts
        .as_ref()
        .and_then(|f| f.genres.as_ref())
        .map(|g| g.value.join(", "))
        .unwrap_or_else(|| "-".into());
    let cells = [
        ("CORE ENGINE", core_name),
        ("RELEASE / REG", yr_reg),
        ("DEVELOPER", dev),
        ("PUBLISHER", pub_val),
        ("GENRE", genre),
        ("ROM SIZE", bytes(game.size)),
    ];
    for (idx, (k, v)) in cells.into_iter().enumerate() {
        let cx = grid.x + (idx % 3) as f32 * col_w;
        let cy = grid.y + (idx / 3) as f32 * cell_h;
        home.text.draw(canvas, (cx + 10.0 * u, cy + 20.0 * u), k, 9.5 * u, Face::MonoBold, c.dim);
        let vf = home.text.fit(&v, 13.0 * u, Face::Bold, (col_w - 18.0 * u).max(24.0));
        home.text.draw(canvas, (cx + 10.0 * u, cy + 41.0 * u), &vf, 13.0 * u, Face::Bold, c.text);
    }
    y += grid_h + 14.0 * u;

    // Bordered Synopsis Card + 3 bottom hardware action buttons
    let actions_h = 34.0 * u;
    let actions_y = inner.y + inner.h - actions_h;
    let syn_h = (actions_y - y - 12.0 * u).max(0.0);
    if syn_h >= 52.0 * u {
        let syn = Rect::new(inner.x, y, inner.w, syn_h);
        canvas.rounded(syn, 6.0 * u, c.panel);
        canvas.outline(syn, 6.0 * u, 1.0, c.high);
        let si = syn.inset(12.0 * u);
        if let Some(f) = &facts {
            let _ = cards::description(
                canvas,
                &mut home.text,
                (si.x, si.y + 12.0 * u),
                (si.w, si.y + si.h),
                f,
                &theme,
                u,
            );
        } else {
            home.text.draw(
                canvas,
                (si.x, si.y + 18.0 * u),
                "No cached metadata yet. Press Scrape to fetch facts & artwork.",
                13.0 * u,
                Face::Regular,
                c.dim,
            );
        }
    }

    // 3 equal hardware action buttons at bottom
    let gap = 8.0 * u;
    let bw = (inner.w - gap * 2.0) / 3.0;
    for (i, (lbl, hit)) in [
        ("Edit Metadata", Hit::DetailEdit),
        ("Re-search", Hit::DetailResearch),
        ("Scrape Now", Hit::DetailScrape),
    ]
    .into_iter()
    .enumerate()
    {
        let br = Rect::new(inner.x + i as f32 * (bw + gap), actions_y, bw, actions_h);
        crate::style::draw_button(canvas, &mut home.text, br, None, lbl, false, false, &theme, u);
        home.hits.push((br, hit));
    }
}

/// KART's optional widescreen Hero Cinema bay + lower Cartridge Dock.
fn draw_kart_hero_cinema(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let pad = 18.0 * u;
    let dock_h = (area.h * 0.34).clamp(140.0 * u, 210.0 * u);
    let bay = Rect::new(
        area.x + pad,
        area.y + 14.0 * u,
        area.w - pad * 2.0,
        (area.h - dock_h - 32.0 * u).max(160.0 * u),
    );

    if let Some(group) = home.chosen_group().cloned() {
        let game = home.entry(group.chosen()).clone();
        let display = home.display_name(&game);
        let (facts, _) = home.facts_of(&game);
        let (hero_img, logo_img, box_img, blur_img) = home.artwork_of(&game);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[game.system];
        crate::style::draw_hero_header(
            canvas,
            &mut home.text,
            bay,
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
        // Bottom-right hardware Launch & Versions bar over cinema bay
        let by = bay.y + bay.h - 48.0 * u;
        let lbtn = Rect::new(bay.x + bay.w - 252.0 * u, by, 118.0 * u, 34.0 * u);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            lbtn,
            Some(ui::PLAY),
            "Launch",
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((lbtn, Hit::DetailPlay));
        let vbtn = Rect::new(bay.x + bay.w - 126.0 * u, by, 112.0 * u, 34.0 * u);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            vbtn,
            None,
            "Versions",
            false,
            false,
            &theme,
            u,
        );
        home.hits.push((vbtn, Hit::Versions));
    }

    // Bottom Cartridge Dock strip
    let dock = Rect::new(pad, bay.y + bay.h + 12.0 * u, area.w - pad * 2.0, dock_h);
    let shown = home.visible();
    let gap = 12.0 * u;
    let cw = (dock.h * 0.78).max(110.0 * u);
    let cols = (((dock.w + gap) / (cw + gap)).floor() as usize).max(1);
    home.seen = (1, cols);
    home.top = home.top.clamp(0.0, shown.len().saturating_sub(cols) as f32);
    canvas.clip(dock);
    let first = home.top.floor() as usize;
    let offset = (home.top - first as f32) * (cw + gap);
    for (at, &group_at) in shown.iter().enumerate().skip(first).take(cols + 2) {
        let x = dock.x + (at - first) as f32 * (cw + gap) - offset;
        let rect = Rect::new(x, dock.y, cw, dock.h);
        let group = home.groups[group_at].clone();
        let game = home.entry(group.chosen()).clone();
        canvas.rounded(rect, 6.0 * u, c.panel);
        home.draw_card(canvas, rect.inset(4.0 * u), &game, u, false);
        if at == home.chosen {
            crate::style::draw_focus_ring(canvas, rect, 6.0 * u, c.accent, &theme, u);
        } else {
            canvas.outline(rect, 6.0 * u, 1.0, c.high);
        }
        home.hits.push((rect, Hit::Game(at)));
    }
    canvas.unclip();
}

fn draw_hardware_footer(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    canvas.fill(bar, c.panel);
    canvas.hairline_h(bar.x, bar.y, bar.w, c.high);
    let cy = bar.y + bar.h * 0.5;
    let mut x = 16.0 * u;
    if let Some((said, _)) = &home.said {
        let fit = home.text.fit(said, 12.0 * u, Face::MonoBold, bar.w * 0.70);
        home.text.draw(canvas, (x, cy + 4.0 * u), &fit, 12.0 * u, Face::MonoBold, c.accent);
    } else {
        for (key, lbl) in [
            ("A", "Play"),
            ("X", "Versions & Core"),
            ("Y", "Search"),
            ("LB/RB", "Systems"),
            ("TAB", "View"),
            ("START", "Quick Menu"),
        ] {
            if x + 110.0 * u > bar.w - 190.0 * u {
                break;
            }
            let kw = draw_keycap(canvas, &mut home.text, x, cy, key, &theme, u);
            x += kw + 6.0 * u;
            x += home.text.draw(canvas, (x, cy + 4.0 * u), lbl, 11.5 * u, Face::Regular, c.dim)
                + 16.0 * u;
        }
    }
    // Right side kept clean; active toasts render via shells::draw_overlays.
}
