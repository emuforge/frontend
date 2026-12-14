//! **FOLIO: Living Museum & Editorial Shelf** (matches `folio-editorial-archive.html` / `folio.png`).
//!
//! Architectural structure:
//! - **Full-Height Persistent Left Atelier Rail (`228px`, top-to-bottom!)** housing the `FOLIO /
//!   EMUFORGE ARCHIVE` serif masthead, `Favorites`, `All Games`, every owned system with count,
//!   and pinned bottom `Search Archive`, `Settings`, and quiet `REG-Vault` quota hairline.
//! - **Right Editorial Canvas**:
//!   - Minimal hairline top bar with active collection title + count and inline 4-tab view switcher
//!     (`[Gallery | Hero Showcase | Index & Dossier | Table]`) + `Scrape` + `Menu`.
//!   - **Editorial Spotlight Card** (ambient color wash, vertical cover or Swiss-typographic
//!     Archival Sleeve, monospace catalog ID, **large 32px Noto Serif title**, quiet compatibility
//!     seal, synopsis, and warm brass primary `[▶ Continue / Play]` + `[★ Favorite]` + `[Versions]`)
//!     flowing directly into the **Curated Collection Shelf** cover wall!

use crate::SYSTEMS;
use crate::cards;
use crate::draw::{Canvas, Face, Rect, Rgba};
use crate::home::{FocusZone, Hit, Home, Layout, TabKind, short_system_code};
use crate::icons::ui;
use crate::meta::Meta;

use super::{
    draw_csd_if_windowed, draw_empty_or_no_match, draw_keycap, draw_search_results,
    draw_top_strips_after, reserve_top_strips, tab_info,
};

/// Renders the complete FOLIO desktop shell and returns the overlay bounding rect.
pub fn draw(home: &mut Home, canvas: &mut Canvas<'_>, u: f32) -> Rect {
    let size = canvas.size();
    let rail_w = if size.0 >= 780.0 * u { 226.0 * u } else { 0.0 };
    let top_h = 54.0 * u;
    let bot_h = 36.0 * u;

    // 1. Full-height Left Atelier Rail (top to bottom!)
    if rail_w > 0.0 {
        draw_atelier_rail(home, canvas, Rect::new(0.0, 0.0, rail_w, size.1), u);
    }

    // 2. Right Editorial Top Bar
    let main_x = rail_w;
    let main_w = size.0 - rail_w;
    draw_editorial_topbar(home, canvas, Rect::new(main_x, 0.0, main_w, top_h), u);

    let mut content = Rect::new(main_x, top_h, main_w, (size.1 - top_h - bot_h).max(120.0 * u));
    let strips = reserve_top_strips(home, &mut content, u);

    if !draw_empty_or_no_match(home, canvas, content, u) {
        if home.search.keys.is_some() {
            draw_search_results(home, canvas, content, u);
        } else {
            match home.layout {
                Layout::Showcase => draw_folio_spotlight_and_shelf(home, canvas, content, u),
                Layout::Tiles => draw_folio_hero_exhibition(home, canvas, content, u),
                Layout::List => draw_folio_dossier(home, canvas, content, u),
                Layout::Compact => home.draw_compact(canvas, content, u),
            }
        }
    }

    draw_top_strips_after(home, canvas, strips, u);
    draw_editorial_footer(home, canvas, Rect::new(main_x, size.1 - bot_h, main_w, bot_h), u);
    Rect::new(main_x, top_h, main_w, size.1 - top_h - bot_h)
}

fn draw_atelier_rail(home: &mut Home, canvas: &mut Canvas<'_>, rail: Rect, u: f32) {
    let c = home.theme.colours;
    let light = crate::style::is_light(c.background);
    canvas.fill(rail, if light { c.panel } else { c.panel.darken(0.12) });
    canvas.hairline_v(rail.x + rail.w - 1.0, rail.y, rail.h, c.high);

    // Top masthead (`FOLIO` / `EMUFORGE ARCHIVE`)
    let mast = Rect::new(rail.x, rail.y, rail.w, 64.0 * u);
    home.hits.push((mast, Hit::TitleBarDrag));
    let pad = 16.0 * u;
    canvas.rounded(
        Rect::new(rail.x + pad, rail.y + 16.0 * u, 26.0 * u, 26.0 * u),
        6.0 * u,
        c.accent.alpha(34),
    );
    canvas.outline(
        Rect::new(rail.x + pad, rail.y + 16.0 * u, 26.0 * u, 26.0 * u),
        6.0 * u,
        1.0,
        c.accent.alpha(160),
    );
    home.text.draw_centred(
        canvas,
        (rail.x + pad + 13.0 * u, rail.y + 34.5 * u),
        "F",
        15.0 * u,
        Face::SerifBold,
        c.accent,
    );
    home.text.draw(
        canvas,
        (rail.x + pad + 35.0 * u, rail.y + 30.0 * u),
        "FOLIO",
        18.0 * u,
        Face::SerifBold,
        c.text,
    );
    home.text.draw(
        canvas,
        (rail.x + pad + 35.0 * u, rail.y + 46.0 * u),
        "EMUFORGE ARCHIVE",
        9.0 * u,
        Face::Mono,
        c.dim,
    );
    canvas.hairline_h(rail.x, mast.y + mast.h, rail.w, c.high.alpha(120));

    // Bottom pinned utilities: Search Archive, Settings, REG-Vault quota hairline
    let foot_h = 132.0 * u;
    let foot_y = rail.y + rail.h - foot_h;
    canvas.hairline_h(rail.x, foot_y, rail.w, c.high.alpha(140));

    // Scrollable collection & systems index in middle
    let list_area = Rect::new(
        rail.x,
        mast.y + mast.h + 10.0 * u,
        rail.w,
        (foot_y - (mast.y + mast.h + 18.0 * u)).max(60.0),
    );
    canvas.clip(list_area);
    let mut y = list_area.y;
    let row_h = 34.0 * u;
    let tabs = home.tabs();
    let mut drew_sys_heading = false;
    let fav_col = Rgba::hex(0xd4a359);

    for (at, &kind) in tabs.iter().enumerate() {
        if matches!(kind, TabKind::System(_)) && !drew_sys_heading {
            drew_sys_heading = true;
            y += 10.0 * u;
            home.text.draw(
                canvas,
                (rail.x + pad, y + 12.0 * u),
                "SYSTEMS",
                10.0 * u,
                Face::MonoBold,
                c.dim,
            );
            y += 22.0 * u;
        }
        if y + row_h > list_area.y + list_area.h {
            break;
        }
        let r = Rect::new(rail.x + 8.0 * u, y, rail.w - 16.0 * u, row_h);
        let active = at == home.tab;
        if active {
            canvas.rounded(r, 7.0 * u, c.raised);
            canvas.fill(Rect::new(r.x, r.y + 6.0 * u, 3.0 * u, r.h - 12.0 * u), c.accent);
        }
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        let mut tx = r.x + 12.0 * u;
        let bl = r.y + r.h * 0.5 + 4.5 * u;
        if is_fav {
            home.text.draw(
                canvas,
                (tx, bl),
                ui::STAR,
                14.5 * u,
                Face::Icons,
                if active { fav_col } else { c.dim },
            );
            tx += 22.0 * u;
        } else if let Some(im) = img {
            let isz = 17.0 * u;
            canvas.image(
                Rect::new(tx, r.y + (r.h - isz) * 0.5, isz, isz),
                im,
                if active { 1.0 } else { 0.72 },
            );
            tx += isz + 9.0 * u;
        } else {
            home.text.draw(
                canvas,
                (tx, bl),
                ui::GRID,
                14.0 * u,
                Face::Icons,
                if active { c.accent } else { c.dim },
            );
            tx += 22.0 * u;
        }
        let cnt_s = cnt.to_string();
        let cw = home.text.width(&cnt_s, 11.5 * u, Face::Mono);
        let fit = home.text.fit(
            &lbl,
            13.5 * u,
            if active { Face::Bold } else { Face::Regular },
            (r.x + r.w - tx - cw - 14.0 * u).max(30.0),
        );
        home.text.draw(
            canvas,
            (tx, bl),
            &fit,
            13.5 * u,
            if active { Face::Bold } else { Face::Regular },
            if active { c.text } else { c.dim },
        );
        home.text.draw(
            canvas,
            (r.x + r.w - cw - 10.0 * u, bl),
            &cnt_s,
            11.5 * u,
            Face::Mono,
            if active { c.accent } else { c.dim },
        );
        home.hits.push((r, Hit::Tab(at)));
        y += row_h + 2.0 * u;
    }
    canvas.unclip();

    // Bottom pinned actions: Search Archive + Settings + REG-Vault hairline meter
    let s_r = Rect::new(rail.x + 8.0 * u, foot_y + 8.0 * u, rail.w - 16.0 * u, 32.0 * u);
    if home.search.open || home.focus == FocusZone::TopBar(0) {
        canvas.rounded(s_r, 6.0 * u, c.raised);
    }
    home.text.draw(
        canvas,
        (s_r.x + 12.0 * u, s_r.y + 21.0 * u),
        ui::SEARCH,
        14.0 * u,
        Face::Icons,
        c.dim,
    );
    home.text.draw(
        canvas,
        (s_r.x + 34.0 * u, s_r.y + 20.5 * u),
        "Search Archive",
        13.0 * u,
        Face::Regular,
        c.dim,
    );
    home.text.draw(
        canvas,
        (s_r.x + s_r.w - 16.0 * u, s_r.y + 20.5 * u),
        "/",
        11.5 * u,
        Face::Mono,
        c.dim,
    );
    home.hits.push((s_r, Hit::Search));

    let g_r = Rect::new(rail.x + 8.0 * u, s_r.y + s_r.h + 2.0 * u, rail.w - 16.0 * u, 32.0 * u);
    if home.focus == FocusZone::TopBar(2) {
        canvas.rounded(g_r, 6.0 * u, c.raised);
    }
    home.text.draw(
        canvas,
        (g_r.x + 12.0 * u, g_r.y + 21.0 * u),
        ui::GEAR,
        14.0 * u,
        Face::Icons,
        c.dim,
    );
    home.text.draw(
        canvas,
        (g_r.x + 34.0 * u, g_r.y + 20.5 * u),
        "Settings",
        13.0 * u,
        Face::Regular,
        c.dim,
    );
    home.hits.push((g_r, Hit::Settings));

    // Quiet REG-Vault daily metadata quota hairline
    let qy = g_r.y + g_r.h + 12.0 * u;
    let used = home.meta.as_ref().map_or(0, Meta::regvault_today);
    let limit = home.meta.as_ref().map_or(1000, Meta::regvault_limit).max(1);
    let frac = (used as f32 / limit as f32).clamp(0.0, 1.0);
    home.text.draw(
        canvas,
        (rail.x + pad, qy + 10.0 * u),
        "REG-Vault",
        10.5 * u,
        Face::Regular,
        c.dim,
    );
    let qtxt = format!("{used} / {limit}");
    let qw = home.text.width(&qtxt, 10.5 * u, Face::Mono);
    home.text.draw(
        canvas,
        (rail.x + rail.w - pad - qw, qy + 10.0 * u),
        &qtxt,
        10.5 * u,
        Face::Mono,
        c.text,
    );
    let track = Rect::new(rail.x + pad, qy + 17.0 * u, rail.w - pad * 2.0, 3.0 * u);
    canvas.rounded(track, 1.5 * u, c.high);
    if frac > 0.0 {
        canvas.rounded(
            Rect::new(track.x, track.y, (track.w * frac).max(4.0 * u), track.h),
            1.5 * u,
            c.accent,
        );
    }
    home.text.draw(
        canvas,
        (rail.x + pad, qy + 32.0 * u),
        "Daily metadata quota",
        9.5 * u,
        Face::Regular,
        c.dim,
    );
}

fn draw_editorial_topbar(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
    let c = home.theme.colours;
    canvas.fill(bar, c.background.alpha(225));
    canvas.hairline_h(bar.x, bar.y + bar.h - 1.0, bar.w, c.high.alpha(140));
    home.hits.push((bar, Hit::TitleBarDrag));

    let cy = bar.y + bar.h * 0.5;
    let bl = cy + 5.0 * u;
    let title = match home.tabs().get(home.tab).copied() {
        Some(TabKind::Favorites) => "Favorites".to_owned(),
        Some(TabKind::All) => "All Games".to_owned(),
        Some(TabKind::System(s)) => SYSTEMS[s].name.to_owned(),
        None => "Archive".to_owned(),
    };
    let lx = bar.x + 24.0 * u;
    let tw = home.text.draw(canvas, (lx, bl + 1.0 * u), &title, 20.0 * u, Face::SerifBold, c.text);
    let meta = format!("{} TITLES  ·  CURATED VIEW", home.visible().len());
    home.text.draw(canvas, (lx + tw + 14.0 * u, bl), &meta, 10.5 * u, Face::Mono, c.dim);

    let mut right = draw_csd_if_windowed(home, canvas, bar, u);
    let bh = 30.0 * u;
    let by = cy - bh * 0.5;

    // Menu button
    let mw = 68.0 * u;
    let mr = Rect::new(right - mw, by, mw, bh);
    canvas.rounded(mr, 7.0 * u, c.panel);
    canvas.outline(mr, 7.0 * u, 1.0, c.high);
    home.text.draw_centred(
        canvas,
        (mr.x + mr.w * 0.5, bl - 0.5 * u),
        "Menu",
        12.0 * u,
        Face::Bold,
        c.text,
    );
    home.hits.push((mr, Hit::StartMenu));
    right = mr.x - 8.0 * u;

    // 4-tab inline View Switcher pill: [ Gallery | Hero | Dossier | Table ]
    let tabs = [
        ("Gallery", Layout::Showcase),
        ("Hero Showcase", Layout::Tiles),
        ("Dossier", Layout::List),
        ("Table", Layout::Compact),
    ];
    let mut widths = Vec::new();
    for (lbl, _) in tabs {
        widths.push(home.text.width(lbl, 12.0 * u, Face::Bold) + 22.0 * u);
    }
    let total_w: f32 = widths.iter().sum::<f32>() + 6.0 * u;
    if right - total_w > lx + tw + 24.0 * u {
        let pill = Rect::new(right - total_w, by, total_w, bh);
        canvas.rounded(pill, 8.0 * u, c.panel);
        canvas.outline(pill, 8.0 * u, 1.0, c.high);
        let mut tx = pill.x + 3.0 * u;
        for ((lbl, layout), w) in tabs.into_iter().zip(widths) {
            let sr = Rect::new(tx, pill.y + 3.0 * u, w, pill.h - 6.0 * u);
            let active = home.layout == layout;
            if active {
                canvas.rounded(sr, 6.0 * u, c.raised);
                canvas.outline(sr, 6.0 * u, 1.0, c.accent.alpha(160));
            }
            home.text.draw_centred(
                canvas,
                (sr.x + sr.w * 0.5, sr.y + sr.h * 0.5 + 4.0 * u),
                lbl,
                12.0 * u,
                if active { Face::Bold } else { Face::Regular },
                if active { c.text } else { c.dim },
            );
            home.hits.push((sr, Hit::SetLayout(layout)));
            tx += w;
        }
    }
}

/// FOLIO's signature **Gallery + Editorial Spotlight** view (matches `folio.png`!).
fn draw_folio_spotlight_and_shelf(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let pad = 24.0 * u;
    let inner_w = area.w - pad * 2.0;

    let spot_h = (area.h * 0.48).clamp(210.0 * u, 286.0 * u);
    let spot = Rect::new(area.x + pad, area.y + 18.0 * u, inner_w, spot_h);

    // 1. Editorial Spotlight Card with quiet hairline & ambient wash
    crate::style::draw_surface(canvas, spot, &theme, u, c.panel.alpha(232), true);
    if let Some(group) = home.chosen_group().cloned() {
        let game = home.entry(group.chosen()).clone();
        let display = home.display_name(&game);
        let (facts, _) = home.facts_of(&game);
        let (hero_img, logo_img, box_img, blur_img) = home.artwork_of(&game);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[game.system];
        let sys_col = c.system(game.system);
        let is_fav = home.is_group_favorite(&group);

        // Soft Hero / blur backdrop tint inside the spotlight card!
        if let Some(himg) = hero_img.as_deref().or(blur_img.as_deref()) {
            canvas.image_rounded(
                spot,
                10.0 * u,
                himg,
                if crate::style::is_light(c.background) { 0.14 } else { 0.28 },
                true,
            );
            canvas.clip(spot);
            canvas.fade_h(spot, c.panel.alpha(242), true);
            canvas.unclip();
        }
        canvas.radial_glow(
            (spot.x + spot.w * 0.25, spot.y + spot.h * 0.4),
            spot.w * 0.45,
            sys_col.alpha(28),
        );

        let sp = spot.inset(22.0 * u);
        let art_h = sp.h;
        let art_w = (art_h * 0.76).min(sp.w * 0.26);
        let art_r = Rect::new(sp.x, sp.y, art_w, art_h);
        if let Some(cover) = box_img.as_deref() {
            canvas.shadow(art_r, 8.0 * u, 10.0 * u, 4.0 * u, Rgba(0, 0, 0, 105));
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

        // Right editorial typography column
        let ix = art_r.x + art_r.w + 28.0 * u;
        let iw = (sp.x + sp.w - ix).max(180.0 * u);
        let cat_id = format!(
            "EF-{}-{:02}  /  {}  /  {}",
            short_system_code(sys.folder),
            home.chosen + 1,
            sys.label.to_ascii_uppercase(),
            year.map(|v| v.to_string()).unwrap_or_else(|| "ARCHIVE".into())
        );
        home.text.draw(canvas, (ix, sp.y + 14.0 * u), &cat_id, 10.5 * u, Face::Mono, c.dim);

        let mut ty = sp.y + 50.0 * u;
        if let Some(limg) = logo_img.as_deref() {
            let lh = 56.0 * u;
            canvas.image_contain(
                Rect::new(ix, sp.y + 22.0 * u, (iw * 0.65).min(280.0 * u), lh),
                limg,
                1.0,
            );
            ty = sp.y + 92.0 * u;
        } else {
            for line in home.text.wrap(&display, 31.0 * u, Face::SerifBold, iw, 2) {
                home.text.draw(canvas, (ix, ty), &line, 31.0 * u, Face::SerifBold, c.text);
                ty += 36.0 * u;
            }
        }

        // Metadata line + quiet museum Compatibility Seal
        let mut bits = Vec::new();
        if let Some(f) = &facts {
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
        let mtxt = if bits.is_empty() { sys.name.to_owned() } else { bits.join("   ·   ") };
        let mw = home.text.draw(
            canvas,
            (ix, ty),
            &home.text.fit(&mtxt, 13.5 * u, Face::Regular, iw - 110.0 * u),
            13.5 * u,
            Face::Regular,
            c.dim,
        );
        if let Some(st) = stage {
            let light = crate::style::is_light(c.background);
            let col = c.stages[st.at()];
            let lbl = st.words().to_ascii_uppercase();
            let sw = home.text.width(&lbl, 10.0 * u, Face::MonoBold) + 22.0 * u;
            let sr = Rect::new(ix + mw + 14.0 * u, ty - 14.0 * u, sw, 20.0 * u);
            if sr.x + sr.w <= ix + iw {
                canvas.rounded(sr, 4.0 * u, col.alpha(if light { 22 } else { 28 }));
                canvas.outline(sr, 4.0 * u, 1.0, col.alpha(165));
                canvas.circle((sr.x + 8.0 * u, sr.y + 10.0 * u), 2.8 * u, col);
                let sfg = if light { col.darken(0.24) } else { col.lighten(0.24) };
                home.text.draw(
                    canvas,
                    (sr.x + 15.0 * u, sr.y + 13.5 * u),
                    &lbl,
                    10.0 * u,
                    Face::MonoBold,
                    sfg,
                );
            }
        }
        ty += 24.0 * u;

        let btn_h = 38.0 * u;
        let btn_y = sp.y + sp.h - btn_h;
        if let Some(f) = &facts
            && ty + 18.0 * u < btn_y - 6.0 * u
        {
            let _ = cards::description(
                canvas,
                &mut home.text,
                (ix, ty),
                (iw, btn_y - 10.0 * u),
                f,
                &theme,
                u,
            );
        }

        // Warm Brass primary Play + Favorite + Versions & Core + More...
        let mut bx = ix;
        let play_lbl = if game.plays > 0 { "Continue" } else { "Play" };
        let pw = home.text.width(play_lbl, 14.0 * u, Face::Bold) + 46.0 * u;
        let pr = Rect::new(bx, btn_y, pw, btn_h);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            pr,
            Some(ui::PLAY),
            play_lbl,
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((pr, Hit::DetailPlay));
        bx += pw + 10.0 * u;

        let fav_lbl = if is_fav { "Favorited" } else { "Favorite" };
        let fw = home.text.width(fav_lbl, 13.0 * u, Face::Bold) + 40.0 * u;
        if bx + fw <= ix + iw {
            let fr = Rect::new(bx, btn_y, fw, btn_h);
            canvas.rounded(fr, 7.0 * u, if is_fav { c.accent.alpha(28) } else { c.background });
            canvas.outline(fr, 7.0 * u, 1.0, if is_fav { c.accent } else { c.high });
            let fcol = if is_fav { c.accent } else { c.text };
            home.text.draw(
                canvas,
                (fr.x + 12.0 * u, fr.y + btn_h * 0.5 + 4.8 * u),
                ui::STAR,
                14.0 * u,
                Face::Icons,
                fcol,
            );
            home.text.draw(
                canvas,
                (fr.x + 30.0 * u, fr.y + btn_h * 0.5 + 4.8 * u),
                fav_lbl,
                13.0 * u,
                Face::Bold,
                fcol,
            );
            home.hits.push((fr, Hit::DetailFavorite));
            bx += fw + 10.0 * u;
        }

        let vlbl = format!("Versions ({}) & Core", group.versions.len());
        let vw = home.text.width(&vlbl, 14.5 * u, Face::Bold) + 32.0 * u;
        if bx + vw <= ix + iw {
            let vr = Rect::new(bx, btn_y, vw, btn_h);
            crate::style::draw_button(
                canvas,
                &mut home.text,
                vr,
                None,
                &vlbl,
                false,
                false,
                &theme,
                u,
            );
            home.hits.push((vr, Hit::Versions));
            bx += vw + 10.0 * u;
        }

        let mw = home.text.width("More...", 14.5 * u, Face::Bold) + 28.0 * u;
        if bx + mw <= ix + iw + 2.0 {
            let mr = Rect::new(bx, btn_y, mw, btn_h);
            crate::style::draw_button(
                canvas,
                &mut home.text,
                mr,
                None,
                "More...",
                false,
                false,
                &theme,
                u,
            );
            home.hits.push((mr, Hit::DetailActions));
        }
    }

    // 2. Curated Collection Shelf Cover Wall below Spotlight
    let shelf_head_y = spot.y + spot.h + 24.0 * u;
    home.text.draw(
        canvas,
        (area.x + pad, shelf_head_y),
        "Curated Collection Shelf",
        17.0 * u,
        Face::SerifBold,
        c.text,
    );

    let shelf = Rect::new(
        area.x + pad,
        shelf_head_y + 14.0 * u,
        inner_w,
        (area.y + area.h - (shelf_head_y + 22.0 * u)).max(110.0 * u),
    );
    let shown = home.visible();
    let gap = 16.0 * u;
    let card_h = (shelf.h - 4.0 * u).max(110.0 * u);
    let card_w = (card_h * 0.78).clamp(132.0 * u, 196.0 * u);
    let cols = (((shelf.w + gap) / (card_w + gap)).floor() as usize).max(1);
    home.seen = (1, cols);
    home.top = home.top.clamp(0.0, shown.len().saturating_sub(cols) as f32);
    canvas.clip(Rect::new(
        shelf.x - 4.0 * u,
        shelf.y - 4.0 * u,
        shelf.w + 8.0 * u,
        shelf.h + 8.0 * u,
    ));
    let first = home.top.floor() as usize;
    let offset = (home.top - first as f32) * (card_w + gap);

    for (at, &group_at) in shown.iter().enumerate().skip(first).take(cols + 2) {
        let x = shelf.x + (at - first) as f32 * (card_w + gap) - offset;
        let rect = Rect::new(x, shelf.y, card_w, card_h);
        let group = home.groups[group_at].clone();
        let game = home.entry(group.chosen()).clone();
        let active = at == home.chosen;
        let is_fav = home.is_group_favorite(&group);

        // Clean museum archival sleeve: full-bleed cover art + quiet serif title below (no clashing badges).
        let (facts, pic) = home.facts_of(&game);
        let disp = home.display_name(&game);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[game.system];
        let label_h = 26.0 * u;
        let art_r = Rect::new(rect.x, rect.y, rect.w, (rect.h - label_h).max(60.0 * u));
        canvas.rounded(rect, 6.0 * u, c.panel);
        if let Some(img) = pic {
            canvas.image_rounded(art_r, 6.0 * u, &img, 1.0, true);
        } else {
            crate::style::draw_no_art_card(
                canvas,
                &mut home.text,
                art_r,
                &disp,
                sys.label,
                short_system_code(sys.folder),
                year,
                home.logos.systems[game.system].as_ref(),
                c.system(game.system),
                &theme,
                u,
                false,
            );
        }
        canvas.outline(rect, 6.0 * u, 1.0, c.high.alpha(140));
        let tfit = home.text.fit(&disp, 12.5 * u, Face::Bold, (rect.w - 14.0 * u).max(24.0));
        home.text.draw_centred(
            canvas,
            (rect.x + rect.w * 0.5, art_r.y + art_r.h + 17.5 * u),
            &tfit,
            12.5 * u,
            Face::Bold,
            if active { c.text } else { c.dim },
        );
        if is_fav {
            let sr = Rect::new(rect.x + rect.w - 26.0 * u, rect.y + 8.0 * u, 20.0 * u, 20.0 * u);
            canvas.circle((sr.x + 10.0 * u, sr.y + 10.0 * u), 10.0 * u, Rgba(12, 13, 16, 185));
            home.text.draw_centred(
                canvas,
                (sr.x + 10.0 * u, sr.y + 14.5 * u),
                ui::STAR,
                11.5 * u,
                Face::Icons,
                c.accent,
            );
        }
        if active {
            // Double-ring editorial focus frame!
            canvas.outline(rect, 6.0 * u, 2.0 * u, c.background);
            canvas.outline(
                Rect::new(rect.x - 2.0 * u, rect.y - 2.0 * u, rect.w + 4.0 * u, rect.h + 4.0 * u),
                8.0 * u,
                2.0 * u,
                c.accent,
            );
        }
        home.hits.push((rect, Hit::Game(at)));
    }
    canvas.unclip();
}

/// FOLIO's Hero Exhibition Cinema view (widescreen Hero + Logo + exhibition filmstrip).
fn draw_folio_hero_exhibition(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let pad = 24.0 * u;
    let strip_h = (area.h * 0.34).clamp(138.0 * u, 205.0 * u);
    let banner = Rect::new(
        area.x + pad,
        area.y + 16.0 * u,
        area.w - pad * 2.0,
        (area.h - strip_h - 36.0 * u).max(170.0 * u),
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
            banner,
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
        let pr = Rect::new(
            banner.x + banner.w - 138.0 * u,
            banner.y + banner.h - 52.0 * u,
            120.0 * u,
            36.0 * u,
        );
        crate::style::draw_button(
            canvas,
            &mut home.text,
            pr,
            Some(ui::PLAY),
            "Play",
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((pr, Hit::DetailPlay));
    }

    home.draw_tiles(
        canvas,
        Rect::new(
            area.x + 8.0 * u,
            banner.y + banner.h + 6.0 * u,
            area.w - 16.0 * u,
            strip_h + 10.0 * u,
        ),
        u,
    );
}

/// FOLIO's Index & Dossier split (55% numbered editorial list / 45% Curatorial Dossier).
fn draw_folio_dossier(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let pad = 22.0 * u;
    let list_w = (area.w - pad * 2.0 - 20.0 * u) * 0.54;
    let list = Rect::new(area.x + pad, area.y + 12.0 * u, list_w, area.h - 24.0 * u);
    let shown = home.visible();
    let row_h = 54.0 * u;
    let rows = ((list.h / row_h).floor() as usize).max(1);
    home.seen = (rows, 1);
    home.top = home.top.clamp(0.0, shown.len().saturating_sub(rows) as f32);
    canvas.clip(list);
    let first = home.top.floor() as usize;
    let offset = (home.top - first as f32) * row_h;
    for (line, &at) in shown.iter().enumerate().skip(first).take(rows + 1) {
        let y = list.y + (line - first) as f32 * row_h - offset;
        let row = Rect::new(list.x, y, list.w, row_h - 4.0 * u);
        let group = home.groups[at].clone();
        let entry = home.entry(group.chosen()).clone();
        let active = line == home.chosen;
        if active {
            canvas.rounded(row, 8.0 * u, c.raised);
            canvas.fill(Rect::new(row.x, row.y + 8.0 * u, 3.0 * u, row.h - 16.0 * u), c.accent);
        } else {
            canvas.hairline_h(
                row.x + 8.0 * u,
                row.y + row.h + 1.0,
                row.w - 16.0 * u,
                c.high.alpha(85),
            );
        }
        let num = format!("{:02}", line + 1);
        home.text.draw(
            canvas,
            (row.x + 14.0 * u, row.y + 29.0 * u),
            &num,
            12.0 * u,
            Face::Mono,
            c.dim,
        );
        let name = home.display_name(&entry);
        let nfit = home.text.fit(&name, 16.5 * u, Face::SerifBold, (row.w - 110.0 * u).max(60.0));
        home.text.draw(
            canvas,
            (row.x + 42.0 * u, row.y + 25.0 * u),
            &nfit,
            16.5 * u,
            Face::SerifBold,
            c.text,
        );
        let sub = format!("{}  ·  {}", SYSTEMS[entry.system].label, entry.tags());
        let sfit = home.text.fit(&sub, 11.5 * u, Face::Regular, (row.w - 110.0 * u).max(60.0));
        home.text.draw(
            canvas,
            (row.x + 42.0 * u, row.y + 42.0 * u),
            &sfit,
            11.5 * u,
            Face::Regular,
            c.dim,
        );
        home.hits.push((row, Hit::Game(line)));
    }
    canvas.unclip();

    // Right Curatorial Dossier panel with Hero header + serif title + facts
    let panel = Rect::new(
        list.x + list.w + 20.0 * u,
        list.y,
        (area.x + area.w - pad - (list.x + list.w + 20.0 * u)).max(220.0 * u),
        list.h,
    );
    crate::style::draw_surface(canvas, panel, &theme, u, c.panel, true);
    if let Some(group) = home.chosen_group().cloned() {
        let game = home.entry(group.chosen()).clone();
        let display = home.display_name(&game);
        let (facts, _) = home.facts_of(&game);
        let (hero_img, logo_img, box_img, blur_img) = home.artwork_of(&game);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[game.system];
        let inner = panel.inset(18.0 * u);
        let hdr = Rect::new(inner.x, inner.y, inner.w, (inner.h * 0.36).min(inner.w * 0.52));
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
        let mut y = hdr.y + hdr.h + 28.0 * u;
        for line in home.text.wrap(&display, 23.0 * u, Face::SerifBold, inner.w, 2) {
            home.text.draw(canvas, (inner.x, y), &line, 23.0 * u, Face::SerifBold, c.text);
            y += 27.0 * u;
        }
        let pr = Rect::new(inner.x, y - 4.0 * u, 110.0 * u, 34.0 * u);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            pr,
            Some(ui::PLAY),
            "Play",
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((pr, Hit::DetailPlay));
        let ar = Rect::new(pr.x + pr.w + 8.0 * u, pr.y, 92.0 * u, 34.0 * u);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            ar,
            None,
            "More...",
            false,
            false,
            &theme,
            u,
        );
        home.hits.push((ar, Hit::DetailActions));
        y = pr.y + pr.h + 20.0 * u;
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

fn draw_editorial_footer(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    canvas.fill(bar, c.background);
    canvas.hairline_h(bar.x, bar.y, bar.w, c.high.alpha(140));
    let cy = bar.y + bar.h * 0.5;
    let mut x = bar.x + 20.0 * u;
    if let Some((said, _)) = &home.said {
        let fit = home.text.fit(said, 12.0 * u, Face::Bold, bar.w * 0.72);
        home.text.draw(canvas, (x, cy + 4.0 * u), &fit, 12.0 * u, Face::Bold, c.accent);
    } else {
        for (key, lbl) in [
            ("A", "Play"),
            ("X", "Versions & Core"),
            ("Y", "Search"),
            ("LB/RB", "Systems"),
            ("Tab", "Switch View"),
            ("Start", "Menu"),
        ] {
            if x + 100.0 * u > bar.x + bar.w - 170.0 * u {
                break;
            }
            let kw = draw_keycap(canvas, &mut home.text, x, cy, key, &theme, u);
            x += kw + 6.0 * u;
            x += home.text.draw(canvas, (x, cy + 4.0 * u), lbl, 11.5 * u, Face::Regular, c.dim)
                + 15.0 * u;
        }
    }
    let hint = "Right-click any title for actions";
    let hw = home.text.width(hint, 11.0 * u, Face::Regular);
    if bar.w > 720.0 * u {
        home.text.draw(
            canvas,
            (bar.x + bar.w - hw - 18.0 * u, cy + 4.0 * u),
            hint,
            11.0 * u,
            Face::Regular,
            c.dim,
        );
    }
}
