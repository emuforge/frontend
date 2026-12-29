//! **FOLIO: Editorial Library Shell** (matches `folio-editorial-archive.html` and `folio-notes.md`).
//!
//! Spatial architecture:
//! - **Collapsible Full-Height Left Atelier Rail (`228px` expanded / `64px` icon rail)** housing
//!   the `FOLIO` serif masthead, collapse toggle, `Favorites`, `All Games`, scrollable list of
//!   every owned system with live count, and pinned bottom `Search`, `Settings`, plus a quiet
//!   `REG-Vault` progress meter **only while a scrape/scan is active**.
//! - **Right Editorial Canvas**:
//!   - Hairline editorial header with active collection serif title, mono title count, inline
//!     4-tab view switcher (`Gallery | Hero | Dossier | Table`), and `Menu`.
//!   - **Four Switchable Views**:
//!     1. **Gallery (`Layout::Showcase`)**: ambient-washed Spotlight card (uncropped cover or
//!        Swiss-typographic sleeve, system/year line, serif display title, Compatibility Seal,
//!        synopsis, and focusable Play / Favorite / Versions / More actions) above a multi-column
//!        cover wall.
//!     2. **Hero (`Layout::Tiles`)**: widescreen Hero banner (+ transparent Logo when available,
//!        with cover/sleeve fallback) above a tall strip of full uncropped `ArtSlot::Cover` icons.
//!     3. **Dossier (`Layout::List`)**: 54/46 split pairing a numbered game list with a sticky
//!        detail reading pane and facts grid.
//!     4. **Table (`Layout::Compact`)**: compact selected-title action header above a sortable
//!        tabular catalog.
//!   - Quiet contextual keycap prompt footer (displaying toasts inline on desktop).
//! - **Mobile & Handheld Touch Adaptation ([`draw_mobile`])**:
//!   - Portrait: compact editorial top bar, horizontal scrollable system pill strip, compact
//!     Spotlight / Hero + 2-column cover wall or touch rows, and a 62dp bottom navigation dock
//!     with Systems sheet.
//!   - Landscape: compact scrollable left Atelier Rail beside the right multi-column canvas.

use forge_app::ui_inspect::UiRegionKind;

use crate::SYSTEMS;
use crate::cards;
use crate::draw::{Canvas, Face, Rect, Rgba};
use crate::home::{FocusZone, FolioNav, Hit, Home, Layout, TabKind, short_system_code};
use crate::icons::ui;
use crate::meta::Meta;
use crate::mobile::FrameMetrics;

use super::{
    draw_art_or_no_art, draw_compat_seal, draw_csd_if_windowed, draw_empty_or_no_match,
    draw_mini_thumb, draw_overlays, draw_prompt_footer, draw_search_results, draw_top_strips_after,
    push_clipped_hit, regvault_scan, reserve_top_strips, tab_info,
};

/// FOLIO-specific display label for each [`Layout`] slot.
#[must_use]
pub(crate) fn folio_view_label(layout: Layout) -> &'static str {
    use crate::i18n::t;
    match layout {
        Layout::Showcase => t("layouts.editorial"),
        Layout::Tiles => t("layouts.cover_wall"),
        Layout::List => t("layouts.index"),
        Layout::Compact => t("layouts.compact"),
    }
}

/// Returns FOLIO's warm rail ground colour (darker charcoal in dark mode, warm cotton in light).
#[inline]
fn rail_ground(theme: &crate::theme::Theme) -> Rgba {
    let c = theme.colours;
    if crate::style::is_light(c.background) {
        c.background.darken(0.03)
    } else {
        c.panel.darken(0.18)
    }
}

/// Renders the complete FOLIO desktop/handheld shell and returns the overlay bounding rect.
pub fn draw(home: &mut Home, canvas: &mut Canvas<'_>, u: f32) -> Rect {
    let size = canvas.size();
    home.folio_nav = FolioNav::default();
    home.mobile_carousel_rect = Rect::new(0.0, 0.0, 0.0, 0.0);

    let show_rail = size.0 >= 760.0 * u;
    let collapsed = home.sidebar_collapsed;
    let rail_w = if !show_rail {
        0.0
    } else if collapsed {
        64.0 * u
    } else {
        228.0 * u
    };
    let top_h = 56.0 * u;
    let bot_h = 36.0 * u;

    // 1. Collapsible full-height Left Atelier Rail.
    if rail_w > 0.0 {
        let rail = Rect::new(0.0, 0.0, rail_w, size.1);
        canvas.push_region(UiRegionKind::Rail, "folio_rail", "Atelier Rail", rail);
        draw_atelier_rail(home, canvas, rail, collapsed, u);
    }

    // 2. Right Editorial Header Bar.
    let main_x = rail_w;
    let main_w = (size.0 - rail_w).max(240.0 * u);
    let top_bar = Rect::new(main_x, 0.0, main_w, top_h);
    canvas.push_region(UiRegionKind::TopBar, "folio_topbar", "Editorial Header", top_bar);
    draw_editorial_topbar(home, canvas, top_bar, u);

    // 3. Main Editorial Canvas (with top scrape/search/OSK strips reserved cleanly).
    let mut content = Rect::new(main_x, top_h, main_w, (size.1 - top_h - bot_h).max(140.0 * u));
    let strips = reserve_top_strips(home, &mut content, u);

    if !draw_empty_or_no_match(home, canvas, content, u) {
        if home.search.keys.is_some() {
            draw_search_results(home, canvas, content, u);
        } else {
            match home.layout {
                Layout::Showcase => draw_folio_spotlight_and_gallery(home, canvas, content, u),
                Layout::Tiles => draw_folio_hero_exhibition(home, canvas, content, u),
                Layout::List => draw_folio_dossier(home, canvas, content, u),
                Layout::Compact => draw_folio_table(home, canvas, content, u),
            }
        }
    }

    draw_top_strips_after(home, canvas, strips, u);

    // 4. Quiet Contextual Input Legend Footer (also displays desktop toasts inline).
    let footer = Rect::new(main_x, size.1 - bot_h, main_w, bot_h);
    canvas.push_region(UiRegionKind::BottomBar, "folio_footer", "Gamepad Prompts", footer);
    let theme = home.theme;
    let toast = home.said.as_ref().map(|(s, _)| s.as_str());
    let (west_full, _, _) = home.west_action_label();
    draw_prompt_footer(
        canvas,
        &mut home.text,
        footer,
        &theme,
        &[
            ("A", crate::i18n::t("common.play")),
            ("X", west_full.as_str()),
            ("Y", crate::i18n::t("common.search")),
            ("Sel", crate::i18n::t("common.details")),
            ("LB/RB", crate::i18n::t("common.systems")),
            ("Start", crate::i18n::t("common.menu")),
        ],
        Some(crate::i18n::t("home.right_click_actions")),
        toast,
        u,
    );

    Rect::new(0.0, 0.0, size.0, size.1)
}

fn draw_atelier_rail(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    rail: Rect,
    collapsed: bool,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    canvas.fill(rail, rail_ground(&theme));
    canvas.hairline_v(rail.x + rail.w - 1.0, rail.y, rail.h, c.high.alpha(160));

    home.folio_nav.has_rail = true;
    home.folio_nav.rail_has_toggle = true;

    // Top masthead (`FOLIO` / `EMUFORGE ARCHIVE` + collapse toggle button).
    let mast_h = 60.0 * u;
    let mast = Rect::new(rail.x, rail.y, rail.w, mast_h);
    let pad = 14.0 * u;
    let toggle_sz = 26.0 * u;
    let toggle_r = if collapsed {
        Rect::new(
            rail.x + (rail.w - toggle_sz) * 0.5,
            rail.y + (mast_h - toggle_sz) * 0.5,
            toggle_sz,
            toggle_sz,
        )
    } else {
        Rect::new(
            rail.x + rail.w - pad - toggle_sz,
            rail.y + (mast_h - toggle_sz) * 0.5,
            toggle_sz,
            toggle_sz,
        )
    };
    if !collapsed {
        let drag_r = Rect::new(mast.x, mast.y, (toggle_r.x - mast.x - 4.0 * u).max(20.0), mast.h);
        home.hits.push((drag_r, Hit::TitleBarDrag));
        let mark = Rect::new(rail.x + pad, rail.y + (mast_h - 28.0 * u) * 0.5, 28.0 * u, 28.0 * u);
        crate::style::draw_shell_logo(
            canvas,
            &mut home.text,
            mark,
            crate::theme::UiStyle::Folio,
            c.accent,
            c.raised,
            c.text,
            u,
        );
        home.text.draw(
            canvas,
            (mark.x + mark.w + 9.0 * u, rail.y + 27.5 * u),
            "FOLIO",
            17.0 * u,
            Face::SerifBold,
            c.text,
        );
        home.text.draw(
            canvas,
            (mark.x + mark.w + 9.0 * u, rail.y + 42.5 * u),
            "EMUFORGE",
            8.5 * u,
            Face::Mono,
            c.dim,
        );
    }

    let toggle_foc = home.focus == FocusZone::Sidebar(0);
    canvas.rounded(toggle_r, 6.0 * u, if toggle_foc { c.raised } else { c.panel.alpha(180) });
    if toggle_foc {
        crate::style::draw_focus_ring(canvas, toggle_r, 6.0 * u, c.accent, &theme, u);
    } else {
        canvas.outline(toggle_r, 6.0 * u, 1.0, c.high.alpha(140));
    }
    home.text.draw_centred(
        canvas,
        (toggle_r.x + toggle_r.w * 0.5, toggle_r.y + toggle_r.h * 0.5 + 4.5 * u),
        if collapsed { ui::CARET_RIGHT } else { ui::CARET_LEFT },
        13.0 * u,
        Face::Icons,
        if toggle_foc { c.accent } else { c.dim },
    );
    home.hits.push((toggle_r, Hit::ToggleSidebar));
    canvas.hairline_h(rail.x, mast.y + mast.h, rail.w, c.high.alpha(130));

    // Bottom pinned utilities: Search Archive + Settings (+ REG-Vault meter ONLY while scraping).
    let scraping = regvault_scan(home);
    let foot_h = if scraping && !collapsed { 134.0 * u } else { 82.0 * u };
    let foot_y = rail.y + rail.h - foot_h;
    canvas.hairline_h(rail.x, foot_y, rail.w, c.high.alpha(135));

    // Scrollable collection & systems index in middle (supports all systems cleanly).
    let list_area = Rect::new(
        rail.x,
        mast.y + mast.h + 8.0 * u,
        rail.w,
        (foot_y - (mast.y + mast.h + 16.0 * u)).max(48.0 * u),
    );
    let row_h = 34.0 * u;
    let tabs = home.tabs();
    let mut row_offsets = Vec::with_capacity(tabs.len());
    let mut heading_y = None;
    let mut cur_y = 0.0_f32;
    let mut saw_sys = false;
    for &kind in &tabs {
        if matches!(kind, TabKind::System(_)) && !saw_sys {
            saw_sys = true;
            if !collapsed {
                cur_y += 8.0 * u;
                heading_y = Some(cur_y);
                cur_y += 20.0 * u;
            } else {
                cur_y += 6.0 * u;
                heading_y = Some(cur_y);
                cur_y += 7.0 * u;
            }
        }
        row_offsets.push(cur_y);
        cur_y += row_h + 2.0 * u;
    }
    let total_h = cur_y;
    home.mobile_tab_strip = list_area;
    home.tabs_max_scroll = (total_h - list_area.h).max(0.0);

    // Keep the active tab (or keyboard/gamepad focused sidebar tab) cleanly inside list_area.
    let target_tab = match home.focus {
        FocusZone::Sidebar(slot) if slot >= 1 && slot - 1 < tabs.len() => slot - 1,
        _ => home.tab.min(tabs.len().saturating_sub(1)),
    };
    if let Some(&ty) = row_offsets.get(target_tab)
        && (home.tabs_follow || matches!(home.focus, FocusZone::Sidebar(_)))
    {
        if ty < home.tabs_moved {
            home.tabs_moved = ty;
        } else if ty + row_h > home.tabs_moved + list_area.h {
            home.tabs_moved = ty + row_h - list_area.h;
        }
    }
    home.tabs_moved = home.tabs_moved.clamp(0.0, home.tabs_max_scroll);

    canvas.push_scroll_clip(list_area.taller(crate::style::OPTION_GAP * u));
    if let Some(hy) = heading_y {
        let draw_hy = list_area.y + hy - home.tabs_moved;
        if !collapsed {
            if draw_hy >= list_area.y - 0.5 && draw_hy + 16.0 * u <= list_area.y + list_area.h {
                home.text.draw(
                    canvas,
                    (rail.x + pad, draw_hy + 11.0 * u),
                    "SYSTEMS",
                    9.5 * u,
                    Face::MonoBold,
                    c.dim,
                );
            }
        } else if draw_hy >= list_area.y && draw_hy <= list_area.y + list_area.h {
            canvas.hairline_h(rail.x + 14.0 * u, draw_hy, rail.w - 28.0 * u, c.high.alpha(120));
        }
    }

    for (at, (&kind, &off_y)) in tabs.iter().zip(row_offsets.iter()).enumerate() {
        let y = list_area.y + off_y - home.tabs_moved;
        if y < list_area.y - 0.5 || y + row_h > list_area.y + list_area.h + 0.5 {
            continue;
        }
        let r = Rect::new(rail.x + 8.0 * u, y, rail.w - 16.0 * u, row_h);
        let active = at == home.tab;
        let focused = home.focus == FocusZone::Sidebar(home.folio_nav.rail_tab_slot(at));
        if active || focused {
            canvas.rounded(r, 7.0 * u, c.raised);
        }
        if active {
            canvas.fill(Rect::new(r.x, r.y + 6.0 * u, 3.0 * u, r.h - 12.0 * u), c.accent);
        }
        if focused {
            crate::style::draw_focus_ring(canvas, r, 7.0 * u, c.accent, &theme, u);
        }
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        let bl = r.y + r.h * 0.5 + 4.5 * u;
        if collapsed {
            let cx = r.x + r.w * 0.5;
            if is_fav {
                home.text.draw_centred(
                    canvas,
                    (cx, bl),
                    ui::STAR,
                    15.0 * u,
                    Face::Icons,
                    if active { c.accent } else { c.dim },
                );
            } else if let Some(im) = img {
                let isz = 19.0 * u;
                canvas.image(
                    Rect::new(cx - isz * 0.5, r.y + (r.h - isz) * 0.5, isz, isz),
                    im,
                    if active { 1.0 } else { 0.78 },
                );
            } else {
                home.text.draw_centred(
                    canvas,
                    (cx, bl),
                    ui::GRID,
                    14.5 * u,
                    Face::Icons,
                    if active { c.accent } else { c.dim },
                );
            }
        } else {
            let mut tx = r.x + 12.0 * u;
            if is_fav {
                home.text.draw(
                    canvas,
                    (tx, bl),
                    ui::STAR,
                    14.0 * u,
                    Face::Icons,
                    if active { c.accent } else { c.dim },
                );
                tx += 22.0 * u;
            } else if let Some(im) = img {
                let isz = 17.0 * u;
                canvas.image(
                    Rect::new(tx, r.y + (r.h - isz) * 0.5, isz, isz),
                    im,
                    if active { 1.0 } else { 0.76 },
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
            let cw = home.text.width(&cnt_s, 11.0 * u, Face::Mono);
            let face = if active { Face::Bold } else { Face::Regular };
            let fit =
                home.text.fit(&lbl, 13.0 * u, face, (r.x + r.w - tx - cw - 14.0 * u).max(24.0));
            home.text.draw(
                canvas,
                (tx, bl),
                &fit,
                13.0 * u,
                face,
                if active { c.text } else { c.dim },
            );
            home.text.draw(
                canvas,
                (r.x + r.w - cw - 10.0 * u, bl),
                &cnt_s,
                11.0 * u,
                Face::Mono,
                if active { c.accent } else { c.dim },
            );
        }
        push_clipped_hit(&mut home.hits, r, list_area, 16.0 * u, Hit::Tab(at));
    }
    if home.tabs_max_scroll > 0.5 {
        let thumb_h =
            ((list_area.h / total_h.max(1.0)) * list_area.h).clamp(24.0 * u, list_area.h * 0.7);
        let frac = (home.tabs_moved / home.tabs_max_scroll).clamp(0.0, 1.0);
        let thumb_y = list_area.y + frac * (list_area.h - thumb_h);
        canvas.rounded(
            Rect::new(rail.x + rail.w - 4.0 * u, thumb_y, 2.5 * u, thumb_h),
            1.25 * u,
            c.dim.alpha(110),
        );
    }
    canvas.pop_clip();
    home.folio_nav.rail_tabs = tabs.len();

    // Pinned bottom actions: Search + Settings.
    let s_r = Rect::new(rail.x + 8.0 * u, foot_y + 8.0 * u, rail.w - 16.0 * u, 32.0 * u);
    let s_foc = home.focus == FocusZone::Sidebar(home.folio_nav.rail_search_slot());
    if home.search.open || s_foc {
        canvas.rounded(s_r, 6.0 * u, c.raised);
    }
    if s_foc {
        crate::style::draw_focus_ring(canvas, s_r, 6.0 * u, c.accent, &theme, u);
    }
    if collapsed {
        home.text.draw_centred(
            canvas,
            (s_r.x + s_r.w * 0.5, s_r.y + 21.0 * u),
            ui::SEARCH,
            15.0 * u,
            Face::Icons,
            if s_foc || home.search.open { c.accent } else { c.dim },
        );
    } else {
        home.text.draw(
            canvas,
            (s_r.x + 12.0 * u, s_r.y + 21.0 * u),
            ui::SEARCH,
            14.0 * u,
            Face::Icons,
            if s_foc || home.search.open { c.accent } else { c.dim },
        );
        home.text.draw(
            canvas,
            (s_r.x + 34.0 * u, s_r.y + 20.5 * u),
            crate::i18n::t("common.search"),
            12.5 * u,
            Face::Regular,
            if s_foc { c.text } else { c.dim },
        );
        home.text.draw(
            canvas,
            (s_r.x + s_r.w - 16.0 * u, s_r.y + 20.5 * u),
            "/",
            11.0 * u,
            Face::Mono,
            c.dim,
        );
    }
    home.hits.push((s_r, Hit::Search));

    let g_r = Rect::new(rail.x + 8.0 * u, s_r.y + s_r.h + 2.0 * u, rail.w - 16.0 * u, 32.0 * u);
    if !home.picker_hides(Hit::Settings) {
        let g_foc = home.focus == FocusZone::Sidebar(home.folio_nav.rail_settings_slot());
        if g_foc {
            canvas.rounded(g_r, 6.0 * u, c.raised);
            crate::style::draw_focus_ring(canvas, g_r, 6.0 * u, c.accent, &theme, u);
        }
        if collapsed {
            home.text.draw_centred(
                canvas,
                (g_r.x + g_r.w * 0.5, g_r.y + 21.0 * u),
                ui::GEAR,
                15.0 * u,
                Face::Icons,
                if g_foc { c.accent } else { c.dim },
            );
        } else {
            home.text.draw(
                canvas,
                (g_r.x + 12.0 * u, g_r.y + 21.0 * u),
                ui::GEAR,
                14.0 * u,
                Face::Icons,
                if g_foc { c.accent } else { c.dim },
            );
            home.text.draw(
                canvas,
                (g_r.x + 34.0 * u, g_r.y + 20.5 * u),
                crate::i18n::t("common.settings"),
                12.5 * u,
                Face::Regular,
                if g_foc { c.text } else { c.dim },
            );
        }
        home.hits.push((g_r, Hit::Settings));
    }

    // Quiet REG-Vault quota hairline ONLY while an active scrape/scan is running.
    if scraping && !collapsed {
        let qy = g_r.y + g_r.h + 10.0 * u;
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
            "Active metadata scrape",
            9.5 * u,
            Face::Regular,
            c.dim,
        );
    }
}

fn draw_editorial_topbar(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    canvas.fill(bar, c.background);
    canvas.hairline_h(bar.x, bar.y + bar.h - 1.0, bar.w, c.high.alpha(150));

    let cy = bar.y + bar.h * 0.5;
    let bl = cy + 5.0 * u;
    let active_tab = home.tabs().get(home.tab).copied();
    let title = match active_tab {
        Some(TabKind::Favorites) => crate::i18n::t("common.favorites").to_owned(),
        Some(TabKind::All) => crate::i18n::t("home.all_games").to_owned(),
        Some(TabKind::System(s)) => SYSTEMS[s].name.to_owned(),
        None => crate::i18n::t("common.library").to_owned(),
    };

    let mut right = draw_csd_if_windowed(home, canvas, bar, u);
    let bh = 32.0 * u;
    let by = cy - bh * 0.5;

    // Menu button (rightmost action before CSD).
    // The room's games menu only switches the game: no quick menu or settings there.
    let show_menu = !home.picker_hides(Hit::StartMenu);
    let mw = 68.0 * u;
    let mr = Rect::new(right - mw, by, mw, bh);
    let has_rail = home.folio_nav.has_rail;

    // Decide whether the 4-tab inline View Switcher fits cleanly without crowding the title.
    let lx = bar.x + 24.0 * u;
    let view_tabs = [
        (crate::i18n::t("layouts.folio_gallery"), Layout::Showcase),
        (crate::i18n::t("layouts.folio_hero"), Layout::Tiles),
        (crate::i18n::t("layouts.folio_dossier"), Layout::List),
        (crate::i18n::t("layouts.folio_table"), Layout::Compact),
    ];
    let widths: Vec<f32> = view_tabs
        .iter()
        .map(|(l, _)| home.text.width(l, 12.0 * u, Face::Bold) + 20.0 * u)
        .collect();
    let tab_gap = crate::style::OPTION_GAP * u;
    let tabs_w = widths.iter().sum::<f32>() + tab_gap * 3.0 + 6.0 * u;
    let title_min = 130.0 * u;
    let pill_right = if show_menu { mr.x - 10.0 * u } else { right };
    let pill_right = crate::live_rooms::draw_light(home, canvas, pill_right, cy, bh, u);

    let use_tabs = if pill_right - tabs_w >= lx + title_min {
        Some((view_tabs, widths, tabs_w))
    } else {
        None
    };

    home.folio_nav.has_view_tabs = use_tabs.is_some();
    home.folio_nav.topbar_count = if use_tabs.is_some() {
        5
    } else if has_rail {
        2
    } else {
        4
    };

    let menu_slot = if use_tabs.is_some() {
        4
    } else if has_rail {
        1
    } else {
        3
    };
    if show_menu {
        let menu_foc = home.focus == FocusZone::TopBar(menu_slot);
        canvas.rounded(mr, 7.0 * u, if menu_foc { c.raised } else { c.panel });
        if menu_foc {
            crate::style::draw_focus_ring(canvas, mr, 7.0 * u, c.accent, &theme, u);
        } else {
            canvas.outline(mr, 7.0 * u, 1.0, c.high);
        }
        home.text.draw_centred(
            canvas,
            (mr.x + mr.w * 0.5, bl - 0.5 * u),
            crate::i18n::t("common.menu"),
            12.0 * u,
            Face::Bold,
            c.text,
        );
        home.hits.push((mr, Hit::StartMenu));
    }
    right = pill_right;

    if let Some((spec, widths, total_w)) = use_tabs {
        let pill = Rect::new(right - total_w, by, total_w, bh);
        canvas.rounded(pill, 8.0 * u, c.panel);
        canvas.outline(pill, 8.0 * u, 1.0, c.high);
        let mut tx = pill.x + 3.0 * u;
        for (slot, ((lbl, layout), w)) in spec.into_iter().zip(widths).enumerate() {
            let sr = Rect::new(tx, pill.y + 3.0 * u, w, pill.h - 6.0 * u);
            let active = home.layout == layout;
            let foc = home.focus == FocusZone::TopBar(slot);
            if active || foc {
                canvas.rounded(sr, 6.0 * u, c.raised);
            }
            if foc {
                crate::style::draw_focus_ring(canvas, sr, 6.0 * u, c.accent, &theme, u);
            } else if active {
                canvas.outline(sr, 6.0 * u, 1.0, c.accent.alpha(160));
            }
            home.text.draw_centred(
                canvas,
                (sr.x + sr.w * 0.5, sr.y + sr.h * 0.5 + 4.0 * u),
                lbl,
                12.0 * u,
                if active { Face::Bold } else { Face::Regular },
                if active || foc { c.text } else { c.dim },
            );
            home.hits.push((sr, Hit::SetLayout(layout)));
            tx += w + tab_gap;
        }
        right = pill.x - 12.0 * u;
    } else {
        // Compact TopBar controls when viewport is narrow (<760u): ViewCycle (+ Search/Settings if no rail).
        if !has_rail {
            let gw = 34.0 * u;
            if !home.picker_hides(Hit::Settings) {
                let gr = Rect::new(right - gw, by, gw, bh);
                let gf = home.focus == FocusZone::TopBar(2);
                canvas.rounded(gr, 7.0 * u, if gf { c.raised } else { c.panel });
                if gf {
                    crate::style::draw_focus_ring(canvas, gr, 7.0 * u, c.accent, &theme, u);
                } else {
                    canvas.outline(gr, 7.0 * u, 1.0, c.high);
                }
                home.text.draw_centred(
                    canvas,
                    (gr.x + gr.w * 0.5, bl - 0.5 * u),
                    ui::GEAR,
                    14.0 * u,
                    Face::Icons,
                    c.text,
                );
                home.hits.push((gr, Hit::Settings));
                right = gr.x - 8.0 * u;
            }

            let sr = Rect::new(right - gw, by, gw, bh);
            let sf = home.focus == FocusZone::TopBar(1);
            canvas.rounded(sr, 7.0 * u, if sf { c.raised } else { c.panel });
            if sf {
                crate::style::draw_focus_ring(canvas, sr, 7.0 * u, c.accent, &theme, u);
            } else {
                canvas.outline(sr, 7.0 * u, 1.0, c.high);
            }
            home.text.draw_centred(
                canvas,
                (sr.x + sr.w * 0.5, bl - 0.5 * u),
                ui::SEARCH,
                14.0 * u,
                Face::Icons,
                c.text,
            );
            home.hits.push((sr, Hit::Search));
            right = sr.x - 8.0 * u;
        }

        let vlbl = folio_view_label(home.layout);
        let vw = home.text.width(vlbl, 12.0 * u, Face::Bold) + 22.0 * u;
        let vr = Rect::new(right - vw, by, vw, bh);
        let vf = home.focus == FocusZone::TopBar(0);
        canvas.rounded(vr, 7.0 * u, if vf { c.raised } else { c.panel });
        if vf {
            crate::style::draw_focus_ring(canvas, vr, 7.0 * u, c.accent, &theme, u);
        } else {
            canvas.outline(vr, 7.0 * u, 1.0, c.high);
        }
        home.text.draw_centred(
            canvas,
            (vr.x + vr.w * 0.5, bl - 0.5 * u),
            vlbl,
            12.0 * u,
            Face::Bold,
            c.text,
        );
        home.hits.push((vr, Hit::ViewCycle));
        right = vr.x - 12.0 * u;
    }

    // Left emulator wordmark (when viewing a system collection) + serif title + mono count.
    let mut title_x = lx;
    if let Some(TabKind::System(s)) = active_tab
        && (right - title_x) >= 220.0 * u
        && let Some(wm) = crate::style::emulator_wordmark_by_folder(SYSTEMS[s].folder)
    {
        let wm_h = 26.0 * u;
        let drawn_w = crate::style::draw_wordmark_badge(
            canvas,
            &wm,
            title_x,
            cy - wm_h * 0.5,
            wm_h,
            106.0 * u,
        );
        if drawn_w > 0.0 {
            title_x += drawn_w + 12.0 * u;
        }
    }
    let avail_title = (right - title_x).max(60.0 * u);
    let vis_n = home.visible().len();
    let meta = if vis_n == 1 {
        crate::i18n::t("home.search.one_title").to_uppercase()
    } else {
        crate::i18n::tf("home.search.n_titles", &[("count", &vis_n.to_string())]).to_uppercase()
    };
    let meta_w = home.text.width(&meta, 10.5 * u, Face::Mono);
    let title_fit = home.text.fit(
        &title,
        20.0 * u,
        Face::SerifBold,
        if avail_title > meta_w + 96.0 * u { avail_title - meta_w - 16.0 * u } else { avail_title },
    );
    let tw = home.text.draw(
        canvas,
        (title_x, bl + 1.0 * u),
        &title_fit,
        20.0 * u,
        Face::SerifBold,
        c.text,
    );
    if title_x + tw + 14.0 * u + meta_w <= right {
        home.text.draw(canvas, (title_x + tw + 14.0 * u, bl), &meta, 10.5 * u, Face::Mono, c.dim);
    }

    // TitleBarDrag only on the open non-button left strip so it never overlaps interactive hits.
    if right > bar.x + 20.0 * u {
        home.hits.push((Rect::new(bar.x, bar.y, right - bar.x, bar.h), Hit::TitleBarDrag));
    }
}

/// Draws FOLIO's horizontal Spotlight/Hero/Dossier action buttons (`Play`, `Favorite`,
/// `Versions & Core`, `More...`), returning the highest focusable `Details(idx)` drawn.
#[allow(clippy::too_many_arguments)]
fn draw_folio_action_row(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    x0: f32,
    y: f32,
    max_w: f32,
    btn_h: f32,
    play_lbl: &str,
    is_fav: bool,
    versions_count: usize,
    u: f32,
) -> usize {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let mut bx = x0;
    let mut gap = 9.0 * u;

    let btn_fs = (btn_h * 0.41).clamp(12.0 * u, 15.0 * u);

    // 0: Primary warm brass Play / Stream button.
    let (primary_hit, _) = home.primary_launch();
    let play_lbl = if home.picker_open() {
        crate::i18n::t("room.change_game")
    } else if primary_hit == Hit::DetailStream {
        crate::i18n::t("common.stream")
    } else {
        play_lbl
    };
    let extra_btns = home.extra_launch_buttons();
    let fav_lbl =
        if is_fav { crate::i18n::t("common.favorited") } else { crate::i18n::t("common.favorite") };
    let more_lbl = crate::i18n::t("common.more_dots");
    let _ = versions_count;
    let (long_v, short_v, _) = home.west_action_label();
    let bold = |label: &str, more: f32| home.text.width(label, btn_fs, Face::Bold) + more * u;
    let mut pw = bold(play_lbl, 46.0).min(max_w);
    let mut extra_widths: Vec<f32> = extra_btns.iter().map(|(lbl, _, _)| bold(lbl, 26.0)).collect();
    let extra_w: f32 = extra_widths.iter().sum::<f32>() + (extra_widths.len() as f32) * gap;
    // All buttons are always there: where the row is short, with shorter labels, and then with icons.
    let icon_w = btn_h.max(34.0 * u);
    let show_fav = !home.picker_hides(Hit::DetailFavorite);
    let show_more = !home.picker_hides(Hit::DetailActions);
    let sizes = [
        [bold(fav_lbl, 42.0), bold(&long_v, 30.0), bold(more_lbl, 28.0)],
        [bold(fav_lbl, 42.0), bold(short_v, 26.0), bold(more_lbl, 28.0)],
        [icon_w, bold(short_v, 26.0), icon_w],
        [icon_w; 3],
    ]
    .map(|[f, v, m]| [if show_fav { f } else { 0.0 }, v, if show_more { m } else { 0.0 }]);
    let fits = |s: &[f32; 3]| pw + extra_w + gap * 3.0 + s.iter().sum::<f32>() <= max_w + 1.0;
    let size = sizes.iter().position(fits).unwrap_or(sizes.len() - 1);
    let [mut fw, mut vw, mut mw] = sizes[size];
    let tight = !fits(&sizes[size]);
    if tight {
        // Still too wide: closer together, with the words nearer to the buttons' edges.
        gap = 6.0 * u;
        let least_icon = 28.0 * u;
        let mut widths = vec![pw, fw, vw, mw];
        let mut least =
            vec![bold(play_lbl, 12.0), fw.min(least_icon), least_icon, mw.min(least_icon)];
        widths.extend(&extra_widths);
        least.extend(extra_btns.iter().map(|(lbl, _, _)| bold(lbl, 12.0)));
        let gaps = widths.iter().filter(|w| **w > 0.0).count().saturating_sub(1) as f32 * gap;
        crate::style::squeeze(&mut widths, &least, max_w - gaps);
        [pw, fw, vw, mw] = [widths[0], widths[1], widths[2], widths[3]];
        extra_widths.copy_from_slice(&widths[4..]);
    }
    let pr = Rect::new(bx, y, pw, btn_h);
    crate::style::draw_button(
        canvas,
        &mut home.text,
        pr,
        (!tight).then_some(ui::PLAY),
        play_lbl,
        true,
        home.focus == FocusZone::Details(0),
        &theme,
        u,
    );
    home.hits.push((pr, primary_hit));
    bx += pw + gap;

    for ((lbl, hit, slot), w) in extra_btns.into_iter().zip(extra_widths) {
        let sr = Rect::new(bx, y, w, btn_h);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            sr,
            None,
            lbl,
            false,
            home.focus == FocusZone::Launch(slot),
            &crate::style::launch_theme(&theme),
            u,
        );
        home.hits.push((sr, hit));
        bx += w + gap;
    }

    // 1: Favorite toggle button.
    if show_fav {
        let fr = Rect::new(bx, y, fw, btn_h);
        let foc = home.focus == FocusZone::Details(1);
        let fill = if is_fav { c.accent.alpha(if light { 26 } else { 32 }) } else { c.raised };
        canvas.rounded(fr, 7.0 * u, fill);
        if foc {
            crate::style::draw_focus_ring(canvas, fr, 7.0 * u, c.accent, &theme, u);
        } else {
            canvas.outline(fr, 7.0 * u, 1.0, if is_fav { c.accent } else { c.high });
        }
        let fcol = if is_fav { c.accent } else { c.text };
        home.text.draw(
            canvas,
            (
                if size < 2 { fr.x + 12.0 * u } else { fr.x + (fw - btn_fs * 1.04) * 0.5 },
                fr.y + btn_h * 0.5 + btn_fs * 0.34,
            ),
            ui::STAR,
            btn_fs * 1.04,
            Face::Icons,
            fcol,
        );
        if size < 2 {
            home.text.draw(
                canvas,
                (fr.x + 31.0 * u, fr.y + btn_h * 0.5 + btn_fs * 0.34),
                fav_lbl,
                btn_fs,
                Face::Bold,
                fcol,
            );
        }
        home.hits.push((fr, Hit::DetailFavorite));
        bx += fw + gap;
    }

    // 2: Dynamic Versions / Core / Actions button (compact label when room is tighter).
    {
        let (icon, vlbl) = match size {
            0 => (None, long_v.as_str()),
            1 | 2 => (None, short_v),
            _ => (Some(ui::LIST), ""),
        };
        let vr = Rect::new(bx, y, vw, btn_h);
        let foc = home.focus == FocusZone::Details(2);
        crate::style::draw_button(canvas, &mut home.text, vr, icon, vlbl, false, foc, &theme, u);
        home.hits.push((vr, Hit::Versions));
        bx += vw + gap;
    }

    // 3: More... actions button.
    if show_more {
        let (icon, label) = if size < 2 { (None, more_lbl) } else { (Some(ui::DOTS), "") };
        let mr = Rect::new(bx, y, mw, btn_h);
        let foc = home.focus == FocusZone::Details(3);
        crate::style::draw_button(canvas, &mut home.text, mr, icon, label, false, foc, &theme, u);
        home.hits.push((mr, Hit::DetailActions));
    }

    3
}

/// View 1: FOLIO's signature **Gallery + Editorial Spotlight** view.
fn draw_folio_spotlight_and_gallery(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let pad = 24.0 * u;
    let inner_w = (area.w - pad * 2.0).max(200.0 * u);

    let spot_h = (area.h * 0.43).clamp(210.0 * u, 268.0 * u);
    let spot = Rect::new(area.x + pad, area.y + 16.0 * u, inner_w, spot_h);
    canvas.push_region(UiRegionKind::Details, "folio_spotlight", "Editorial Spotlight", spot);

    // 1. Editorial Spotlight Card with quiet hairline & ambient system wash.
    crate::style::draw_surface(canvas, spot, &theme, u, c.panel, true);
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

        canvas.push_clip(spot);
        let hero_w = spot.w * 0.68;
        let spot_hero = Rect::new(spot.x + spot.w - hero_w, spot.y, hero_w, spot.h);
        let _ = crate::style::draw_blended_hero(
            canvas,
            spot_hero,
            theme.sizes.panel_radius * u,
            hero_img.as_deref().or(blur_img.as_deref()),
            home.anim.prev_hero.as_deref(),
            &home.anim,
            if light { 0.22 } else { 0.38 },
            [0.68, 0.0, 0.0, 0.0],
        );
        if canvas.is_gpu() {
            canvas.radial_glow(
                (spot.x + spot.w * 0.18, spot.y + spot.h * 0.42),
                spot.w * 0.42,
                sys_col.alpha(if light { 22 } else { 30 }),
            );
        }
        canvas.pop_clip();

        let sp = spot.inset(20.0 * u);
        let art_h = sp.h;
        let art_w = (art_h * 0.76).min(sp.w * 0.24);
        let art_r = Rect::new(sp.x, sp.y, art_w, art_h);
        if box_img.is_some() && canvas.is_gpu() {
            canvas.shadow(
                art_r,
                7.0 * u,
                10.0 * u,
                4.0 * u,
                Rgba(0, 0, 0, if light { 38 } else { 95 }),
            );
        }
        draw_art_or_no_art(
            canvas,
            &mut home.text,
            &home.anim,
            art_r,
            7.0 * u,
            box_img.as_deref(),
            &display,
            sys.label,
            short_system_code(sys.folder),
            year,
            home.logos.systems[game.system].as_ref(),
            sys_col,
            c.raised,
            3.0 * u,
            &theme,
            u,
            false,
        );
        canvas.outline(art_r, 7.0 * u, 1.0, c.high.alpha(165));

        // Right editorial typography column.
        let ix = art_r.x + art_r.w + 26.0 * u;
        let iw = (sp.x + sp.w - ix).max(180.0 * u);
        let mut kx = ix;
        if iw >= 240.0 * u
            && let Some(wm) = crate::style::emulator_wordmark_by_folder(sys.folder)
        {
            let wm_h = 20.0 * u;
            let drawn =
                crate::style::draw_wordmark_badge(canvas, &wm, kx, sp.y - 1.0 * u, wm_h, 84.0 * u);
            if drawn > 0.0 {
                kx += drawn + 10.0 * u;
            }
        }
        let sub = game.subsystem();
        let fmt = game.file_format();
        let cat_id = match year {
            Some(v) => format!("{}  ·  {fmt}  ·  {v}", sub.label.to_ascii_uppercase()),
            None => format!("{}  ·  {fmt}", sub.label.to_ascii_uppercase()),
        };
        let cat_fit = home.text.fit(&cat_id, 10.5 * u, Face::Mono, (ix + iw - kx).max(60.0 * u));
        home.text.draw(canvas, (kx, sp.y + 13.0 * u), &cat_fit, 10.5 * u, Face::Mono, c.dim);

        let mut ty = sp.y + 46.0 * u;
        let gpu = canvas.is_gpu();
        let has_logo_or_prev = logo_img.is_some()
            || (gpu && home.anim.prev_logo.is_some() && home.anim.hero_out_alpha(true) > 0.01);
        if has_logo_or_prev && spot_h >= 210.0 * u {
            let lh = (if spot_h < 240.0 * u { 42.0 * u } else { 52.0 * u }).min(spot_h * 0.26);
            let lw = (iw * 0.65).min(300.0 * u);
            let _ = crate::style::draw_fade_logo(
                canvas,
                Rect::new(ix, sp.y + 24.0 * u, lw, lh),
                logo_img.as_deref(),
                home.anim.prev_logo.as_deref(),
                &home.anim,
                1.0,
            );
            ty = sp.y + 24.0 * u + lh + 18.0 * u;
        } else {
            let title_sz = if spot_h < 230.0 * u { 26.0 * u } else { 32.0 * u };
            for line in home.text.wrap(&display, title_sz, Face::SerifBold, iw, 2) {
                home.text.draw(canvas, (ix, ty), &line, title_sz, Face::SerifBold, c.text);
                ty += title_sz * 1.15;
            }
        }

        // Metadata line + inline museum Compatibility Seal.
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
        let mtxt = if bits.is_empty() { sys.name.to_owned() } else { bits.join("  ·  ") };
        let seal_reserve = if stage.is_some() { 116.0 * u } else { 0.0 };
        let mw = home.text.draw(
            canvas,
            (ix, ty),
            &home.text.fit(&mtxt, 13.0 * u, Face::Regular, (iw - seal_reserve).max(80.0 * u)),
            13.0 * u,
            Face::Regular,
            c.dim,
        );
        let mut badge_x = ix + mw + 12.0 * u;
        if let Some(st) = stage {
            let w = draw_compat_seal(
                canvas,
                &mut home.text,
                badge_x,
                ty - 4.0 * u,
                (ix + iw - badge_x).max(0.0),
                st,
                &theme,
                u,
            );
            if w > 0.0 {
                badge_x += w + 8.0 * u;
            }
        }
        if crate::remote::id_of(&game.path).is_none() {
            let _ = crate::shells::draw_id_badge(
                canvas,
                &mut home.text,
                badge_x,
                ty - 4.0 * u,
                (ix + iw - badge_x).max(0.0),
                game.id_kind,
                home.library.is_working(),
                &theme,
                u,
            );
        }
        ty += 22.0 * u;

        let btn_h = 36.0 * u;
        let btn_y = sp.y + sp.h - btn_h;
        if let Some(f) = &facts
            && ty + 20.0 * u < btn_y - 6.0 * u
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

        let max_idx = draw_folio_action_row(
            home,
            canvas,
            ix,
            btn_y,
            iw,
            btn_h,
            "Play",
            is_fav,
            group.versions.len(),
            u,
        );
        home.folio_nav.has_details = true;
        home.folio_nav.details_above = true;
        home.folio_nav.details_max = max_idx;
    }

    // 2. Multi-column Gallery Wall below Spotlight.
    let shown = home.visible();
    let shelf_head_y = spot.y + spot.h + 12.0 * u;
    canvas.hairline_h(area.x + pad, shelf_head_y, inner_w, c.high.alpha(120));

    let shelf = Rect::new(
        area.x + pad,
        shelf_head_y + 12.0 * u,
        inner_w,
        (area.y + area.h - (shelf_head_y + 18.0 * u)).max(150.0 * u),
    );
    canvas.push_region(UiRegionKind::Library, "folio_gallery", "Library Gallery", shelf);

    // Multi-column gallery grid with full uncropped cover frames (2:3 portrait + 1:1 icons fit cleanly).
    let gap_x = 18.0 * u;
    let gap_y = 18.0 * u;
    let target_w = 158.0 * u;
    let cols = (((shelf.w + gap_x) / (target_w + gap_x)).floor() as usize).max(2);
    let card_w = ((shelf.w - gap_x * (cols - 1) as f32) / cols as f32).max(108.0 * u);
    let label_h = 38.0 * u;
    let art_h = (card_w * 1.28).min((shelf.h - label_h - 6.0 * u).max(112.0 * u));
    let card_h = art_h + label_h;
    let step_y = card_h + gap_y;
    let rows_fit = ((shelf.h + gap_y) / step_y).floor().max(1.0) as usize;
    home.seen = (rows_fit, cols);
    let total_rows = shown.len().div_ceil(cols);
    let max_top = total_rows.saturating_sub(rows_fit) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = step_y;

    let shadow_pad = 14.0 * u;
    let clip_r =
        Rect::new(area.x, (shelf.y - shadow_pad).max(area.y), area.w, shelf.h + shadow_pad);
    canvas.push_scroll_clip(clip_r);
    let first_row = home.top.floor().max(0.0) as usize;
    let start_row = first_row.saturating_sub(2);
    let end_row = (first_row + rows_fit + 4).min(total_rows);

    for row_i in start_row..end_row {
        let cy = shelf.y + (row_i as f32 - home.top) * step_y;
        for col_i in 0..cols {
            let at = row_i * cols + col_i;
            if at >= shown.len() {
                break;
            }
            let cx = shelf.x + col_i as f32 * (card_w + gap_x);
            let rect = Rect::new(cx, cy, card_w, card_h);
            draw_folio_cover_card(home, canvas, rect, shown[at], at, shelf, 28.0 * u, u);
        }
    }
    let fade_h = 20.0 * u;
    let top_fade = fade_h * ((home.top * step_y) / fade_h).clamp(0.0, 1.0);
    let bot_fade = fade_h * (((max_top - home.top) * step_y) / fade_h).clamp(0.0, 1.0);
    crate::style::draw_scroll_edge_fade(
        canvas,
        clip_r,
        c.background,
        [0.0, top_fade, 0.0, bot_fade],
    );
    canvas.pop_clip();
}

/// Shared museum cover card used by FOLIO's Gallery Wall, Hero Filmstrip, and Mobile Wall.
/// Always renders full uncropped `ArtSlot::Cover` icons or the Swiss-typographic Archival Sleeve.
#[allow(clippy::too_many_arguments)]
fn draw_folio_cover_card(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    rect: Rect,
    group_at: usize,
    visible_idx: usize,
    clip_bounds: Rect,
    min_hit_dim: f32,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let group = home.groups[group_at].clone();
    let game = home.entry(group.chosen()).clone();
    let active = visible_idx == home.chosen;
    let focused = active && home.focus == FocusZone::Games && home.search.keys.is_none();
    let is_fav = home.is_group_favorite(&group);

    let (facts, pic) = home.facts_of(&game);
    let disp = home.display_name(&game);
    let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
    let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
    let sys = &SYSTEMS[game.system];

    let label_h = 36.0 * u;
    let art_r = Rect::new(rect.x, rect.y, rect.w, (rect.h - label_h).max(76.0 * u));

    if canvas.is_gpu() && active {
        canvas.shadow(
            art_r,
            7.0 * u,
            12.0 * u,
            5.0 * u,
            Rgba(0, 0, 0, if light { 34 } else { 115 }),
        );
    }
    draw_art_or_no_art(
        canvas,
        &mut home.text,
        &home.anim,
        art_r,
        7.0 * u,
        pic.as_deref(),
        &disp,
        sys.label,
        short_system_code(sys.folder),
        year,
        home.logos.systems[game.system].as_ref(),
        c.system(game.system),
        c.panel,
        4.0 * u,
        &theme,
        u,
        false,
    );
    canvas.outline(art_r, 7.0 * u, 1.0, if active { c.accent } else { c.high.alpha(150) });

    if is_fav {
        let sr = Rect::new(art_r.x + art_r.w - 24.0 * u, art_r.y + 6.0 * u, 18.0 * u, 18.0 * u);
        canvas.circle(
            (sr.x + 9.0 * u, sr.y + 9.0 * u),
            9.0 * u,
            if light { Rgba(251, 250, 247, 224) } else { Rgba(14, 15, 18, 198) },
        );
        home.text.draw_centred(
            canvas,
            (sr.x + 9.0 * u, sr.y + 13.0 * u),
            ui::STAR,
            10.5 * u,
            Face::Icons,
            c.accent,
        );
    }

    if let Some(st) = stage {
        let dot_col = c.stages[st.at()];
        let dot_c = (art_r.x + art_r.w - 11.0 * u, art_r.y + art_r.h - 11.0 * u);
        canvas.circle(
            dot_c,
            5.0 * u,
            if light { Rgba(251, 250, 247, 220) } else { Rgba(14, 15, 18, 210) },
        );
        canvas.circle(dot_c, 3.2 * u, dot_col);
    }
    let ver_count = home.groups[group_at].versions.len();
    crate::shells::draw_versions_badge(canvas, &mut home.text, art_r, ver_count, false, &theme, u);

    if focused {
        crate::style::draw_focus_ring(canvas, art_r, 7.0 * u, c.accent, &theme, u);
    } else if active {
        canvas.outline(art_r, 7.0 * u, 2.0 * u, c.accent.alpha(180));
    }

    // Quiet serif title + mono system/year caption below cover (clipped smoothly by scroll clip).
    let cap_x = rect.x + 2.0 * u;
    let cap_w = (rect.w - 4.0 * u).max(24.0 * u);
    let ty = art_r.y + art_r.h + 15.5 * u;
    let tfit = home.text.fit(&disp, 13.0 * u, Face::SerifBold, cap_w);
    home.text.draw(
        canvas,
        (cap_x, ty),
        &tfit,
        13.0 * u,
        Face::SerifBold,
        if active { c.text } else { c.text.alpha(225) },
    );
    let sy = art_r.y + art_r.h + 31.0 * u;
    let yr_s = year.map(|v| v.to_string()).unwrap_or_default();
    let yw = if yr_s.is_empty() { 0.0 } else { home.text.width(&yr_s, 10.0 * u, Face::Mono) };
    let show_yr = !yr_s.is_empty() && cap_w - yw > 44.0 * u;
    let sys_room = if show_yr { (cap_w - yw - 8.0 * u).max(16.0 * u) } else { cap_w };
    let sys_fit = home.text.fit(sys.label, 10.5 * u, Face::Regular, sys_room);
    home.text.draw(canvas, (cap_x, sy), &sys_fit, 10.5 * u, Face::Regular, c.dim);
    if show_yr {
        home.text.draw(
            canvas,
            (rect.x + rect.w - yw - 2.0 * u, sy),
            &yr_s,
            10.0 * u,
            Face::Mono,
            c.dim,
        );
    }

    push_clipped_hit(&mut home.hits, rect, clip_bounds, min_hit_dim, Hit::Game(visible_idx));
}

/// View 2: FOLIO's **Hero Exhibition Showcase** (widescreen `ArtSlot::Hero` + transparent Logo
/// with 3-tier archival placard fallback above a tall uncropped `ArtSlot::Cover` filmstrip).
fn draw_folio_hero_exhibition(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let pad = 24.0 * u;
    let inner_w = (area.w - pad * 2.0).max(200.0 * u);

    // Reserve generous vertical height for the lower cover strip so 2:3 & 1:1 covers never crop.
    let strip_h = (area.h * 0.42).clamp(196.0 * u, 256.0 * u);
    let stage_h = (area.h - strip_h - 32.0 * u).max(195.0 * u);
    let banner = Rect::new(area.x + pad, area.y + 14.0 * u, inner_w, stage_h);
    canvas.push_region(UiRegionKind::Details, "folio_hero_stage", "Hero Stage", banner);

    if let Some(group) = home.chosen_group().cloned() {
        let game = home.entry(group.chosen()).clone();
        let display = home.display_name(&game);
        let (facts, _) = home.facts_of(&game);
        let (hero_img, logo_img, box_img, _) = home.artwork_of(&game);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[game.system];
        let sys_col = c.system(game.system);
        let is_fav = home.is_group_favorite(&group);
        let r = 12.0 * u;

        let gpu = canvas.is_gpu();
        let show_hero_tier = hero_img.is_some()
            || (gpu && home.anim.prev_hero.is_some() && home.anim.hero_out_alpha(true) > 0.01);
        if show_hero_tier {
            // Tier 1: Widescreen Hero Banner + GPU crossfade/fade-in + cinema screening-room scrim.
            canvas.rounded(banner, r, Rgba::hex(0x0a0b0f));
            let _ = crate::style::draw_blended_hero(
                canvas,
                banner.inset(crate::draw::UNDER_SHADES),
                r - crate::draw::UNDER_SHADES,
                hero_img.as_deref(),
                home.anim.prev_hero.as_deref(),
                &home.anim,
                1.0,
                [0.0; 4],
            );
            let scrim_col = Rgba::hex(0x0a0b0f);
            canvas.rounded_grad_h(banner, r, scrim_col.alpha(238), scrim_col.alpha(28));
            canvas.rounded_grad_v(banner, r, scrim_col.alpha(14), scrim_col.alpha(228));
            canvas.outline(banner, r, 1.0, if light { c.high } else { Rgba(255, 255, 255, 34) });

            let hero_ink = Rgba::hex(0xf2efe9);
            let hero_dim = Rgba::hex(0xc4bfb5);

            let sp = banner.inset(24.0 * u);
            let col_w = (sp.w * 0.66).min(620.0 * u).max(240.0 * u);
            let btn_h = 36.0 * u;
            let btn_y = sp.y + sp.h - btn_h;

            let max_idx = draw_folio_action_row(
                home,
                canvas,
                sp.x,
                btn_y,
                col_w,
                btn_h,
                "Play",
                is_fav,
                group.versions.len(),
                u,
            );
            home.folio_nav.has_details = true;
            home.folio_nav.details_above = true;
            home.folio_nav.details_max = max_idx;

            // Anchor editorial stack cleanly above the action buttons.
            let meta_y = btn_y - 18.0 * u;
            let meta_line = match year {
                Some(v) => format!("{}  ·  {v}", sys.name),
                None => sys.name.to_owned(),
            };
            let seal_r = if stage.is_some() { 114.0 * u } else { 0.0 };
            let mfit =
                home.text.fit(&meta_line, 12.5 * u, Face::Regular, (col_w - seal_r).max(90.0 * u));
            let mw =
                home.text.draw(canvas, (sp.x, meta_y), &mfit, 12.5 * u, Face::Regular, hero_dim);
            if let Some(st) = stage {
                let dark_seal_theme = crate::theme::Theme {
                    colours: crate::theme::Colours {
                        background: Rgba::hex(0x0e0f12),
                        ..theme.colours
                    },
                    ..theme
                };
                let _ = draw_compat_seal(
                    canvas,
                    &mut home.text,
                    sp.x + mw + 12.0 * u,
                    meta_y - 4.0 * u,
                    (col_w - mw - 12.0 * u).max(0.0),
                    st,
                    &dark_seal_theme,
                    u,
                );
            }

            if logo_img.is_some()
                || (gpu && home.anim.prev_logo.is_some() && home.anim.hero_out_alpha(true) > 0.01)
            {
                let lh = (meta_y - sp.y - 26.0 * u).clamp(44.0 * u, 88.0 * u);
                let logo_r = Rect::new(sp.x, meta_y - 18.0 * u - lh, col_w.min(360.0 * u), lh);
                let _ = crate::style::draw_fade_logo(
                    canvas,
                    logo_r,
                    logo_img.as_deref(),
                    home.anim.prev_logo.as_deref(),
                    &home.anim,
                    1.0,
                );
            } else {
                let tsz = 32.0 * u;
                let lines = home.text.wrap(&display, tsz, Face::SerifBold, col_w, 2);
                let mut ty =
                    meta_y - 22.0 * u - (lines.len().saturating_sub(1) as f32) * (tsz * 1.15);
                for line in lines {
                    home.text.draw(canvas, (sp.x, ty), &line, tsz, Face::SerifBold, hero_ink);
                    ty += tsz * 1.15;
                }
            }
        } else {
            // Tier 2 & Tier 3: Widescreen Exhibition Placard with uncropped Box Art or Archival Sleeve.
            crate::style::draw_surface(canvas, banner, &theme, u, c.panel, true);
            canvas.push_clip(banner);
            if canvas.is_gpu() {
                canvas.radial_glow(
                    (banner.x + banner.w * 0.2, banner.y + banner.h * 0.45),
                    banner.w * 0.48,
                    sys_col.alpha(if light { 22 } else { 32 }),
                );
            }
            canvas.pop_clip();

            let sp = banner.inset(24.0 * u);
            let art_h = sp.h;
            let art_w = (art_h * 0.74).min(sp.w * 0.24);
            let art_r = Rect::new(sp.x, sp.y, art_w, art_h);
            draw_art_or_no_art(
                canvas,
                &mut home.text,
                &home.anim,
                art_r,
                7.0 * u,
                box_img.as_deref(),
                &display,
                sys.label,
                short_system_code(sys.folder),
                year,
                home.logos.systems[game.system].as_ref(),
                sys_col,
                c.raised,
                3.0 * u,
                &theme,
                u,
                false,
            );
            canvas.outline(art_r, 7.0 * u, 1.0, c.high.alpha(165));

            let ix = art_r.x + art_r.w + 28.0 * u;
            let iw = (sp.x + sp.w - ix).max(180.0 * u);
            let mut kx = ix;
            if iw >= 240.0 * u
                && let Some(wm) = crate::style::emulator_wordmark_by_folder(sys.folder)
            {
                let wm_h = 21.0 * u;
                let drawn = crate::style::draw_wordmark_badge(
                    canvas,
                    &wm,
                    kx,
                    sp.y - 1.0 * u,
                    wm_h,
                    88.0 * u,
                );
                if drawn > 0.0 {
                    kx += drawn + 10.0 * u;
                }
            }
            let kicker = match year {
                Some(v) => format!("{}  ·  {v}", sys.name.to_ascii_uppercase()),
                None => sys.name.to_ascii_uppercase(),
            };
            let kfit = home.text.fit(&kicker, 10.5 * u, Face::Mono, (ix + iw - kx).max(60.0 * u));
            home.text.draw(canvas, (kx, sp.y + 14.0 * u), &kfit, 10.5 * u, Face::Mono, c.dim);
            let mut ty = sp.y + 50.0 * u;
            for line in home.text.wrap(&display, 30.0 * u, Face::SerifBold, iw, 2) {
                home.text.draw(canvas, (ix, ty), &line, 30.0 * u, Face::SerifBold, c.text);
                ty += 34.0 * u;
            }
            if let Some(st) = stage {
                let _ =
                    draw_compat_seal(canvas, &mut home.text, ix, ty + 2.0 * u, iw, st, &theme, u);
                ty += 26.0 * u;
            }
            let btn_h = 36.0 * u;
            let btn_y = sp.y + sp.h - btn_h;
            if let Some(f) = &facts
                && ty + 18.0 * u < btn_y - 8.0 * u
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
            let max_idx = draw_folio_action_row(
                home,
                canvas,
                ix,
                btn_y,
                iw,
                btn_h,
                "Play",
                is_fav,
                group.versions.len(),
                u,
            );
            home.folio_nav.has_details = true;
            home.folio_nav.details_above = true;
            home.folio_nav.details_max = max_idx;
        }
    }

    // Lower cover strip (full uncropped ArtSlot::Cover icons, never Hero banners).
    let shown = home.visible();
    let strip_y = banner.y + banner.h + 14.0 * u;
    let strip = Rect::new(
        area.x + pad,
        strip_y,
        inner_w,
        (area.y + area.h - strip_y - 6.0 * u).max(150.0 * u),
    );
    canvas.push_region(UiRegionKind::Library, "folio_hero_filmstrip", "Library Strip", strip);
    home.mobile_carousel_rect = strip;
    home.folio_nav.horizontal_strip = true;

    let gap = 16.0 * u;
    let card_h = (strip.h - 6.0 * u).max(146.0 * u);
    let card_w = ((card_h - 36.0 * u) * 0.78).clamp(112.0 * u, 168.0 * u);
    let cols = (((strip.w + gap) / (card_w + gap)).floor() as usize).max(1);
    home.seen = (1, cols);
    let max_top = shown.len().saturating_sub(cols) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = card_w + gap;

    let shadow_pad = 14.0 * u;
    let clip_r = Rect::new(
        area.x,
        (strip.y - shadow_pad).max(area.y),
        area.w,
        strip.h + shadow_pad + 6.0 * u,
    );
    canvas.push_scroll_clip(clip_r);
    let first = home.top.floor().max(0.0) as usize;
    let start = first.saturating_sub(2);
    let end = (first + cols + 4).min(shown.len());
    let step = card_w + gap;
    let cull_pad = card_w * 0.25 + 16.0 * u;
    let card_y = strip.y + (strip.h - card_h).max(0.0);

    for (at, &group_at) in shown.iter().enumerate().take(end).skip(start) {
        let cx = strip.x + (at as f32 - home.top) * step - home.games_over.offset;
        if cx + card_w <= clip_r.x - cull_pad || cx >= clip_r.x + clip_r.w + cull_pad {
            continue;
        }
        let rect = Rect::new(cx, card_y, card_w, card_h);
        draw_folio_cover_card(home, canvas, rect, group_at, at, clip_r, 28.0 * u, u);
    }
    canvas.pop_clip();
}

/// View 3: FOLIO's **Index & Dossier** split (54% numbered editorial catalog / 46% Curatorial Dossier).
fn draw_folio_dossier(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let pad = 22.0 * u;
    let gap = 22.0 * u;
    let list_w = ((area.w - pad * 2.0 - gap) * 0.54).max(240.0 * u);
    let list =
        Rect::new(area.x + pad, area.y + 14.0 * u, list_w, (area.h - 28.0 * u).max(120.0 * u));
    canvas.push_region(UiRegionKind::Library, "folio_index_list", "Catalog Index", list);

    let shown = home.visible();
    let row_h = 58.0 * u;
    let rows = ((list.h / row_h).floor() as usize).max(1);
    home.seen = (rows, 1);
    let max_top = shown.len().saturating_sub(rows) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = row_h;

    let list_clip = Rect::new(area.x, list.y, (list.x + list.w + gap - area.x).max(list.w), list.h);
    canvas.push_scroll_clip(list_clip.taller(crate::style::OPTION_GAP * u));
    let first = home.top.floor().max(0.0) as usize;
    let start = first.saturating_sub(2);
    let end = (first + rows + 4).min(shown.len());
    for (line, &at) in shown.iter().enumerate().take(end).skip(start) {
        let y = list.y + (line as f32 - home.top) * row_h;
        let row = Rect::new(list.x, y, list.w, row_h - 4.0 * u);
        if row.y + row.h <= list.y - 16.0 * u || row.y >= list.y + list.h + 16.0 * u {
            continue;
        }
        let group = home.groups[at].clone();
        let entry = home.entry(group.chosen()).clone();
        let active = line == home.chosen;
        let focused = active && home.focus == FocusZone::Games && home.search.keys.is_none();

        if active {
            canvas.rounded(row, 8.0 * u, c.raised);
            canvas.fill(Rect::new(row.x, row.y + 8.0 * u, 3.0 * u, row.h - 16.0 * u), c.accent);
        } else {
            canvas.hairline_h(
                row.x + 8.0 * u,
                row.y + row.h + 1.0,
                row.w - 16.0 * u,
                c.high.alpha(90),
            );
        }
        if focused {
            crate::style::draw_focus_ring(canvas, row, 8.0 * u, c.accent, &theme, u);
        }

        let num = format!("{:02}", line + 1);
        home.text.draw(
            canvas,
            (row.x + 12.0 * u, row.y + row.h * 0.5 + 4.0 * u),
            &num,
            11.0 * u,
            Face::Mono,
            c.dim,
        );

        let th = row.h - 10.0 * u;
        let tw = (th * 0.76).max(32.0 * u);
        let thumb = Rect::new(row.x + 38.0 * u, row.y + 5.0 * u, tw, th);
        draw_mini_thumb(home, canvas, thumb, &entry, 4.0 * u, u);

        let tx = thumb.x + thumb.w + 12.0 * u;
        let max_tw = (row.x + row.w - tx - 26.0 * u).max(60.0 * u);
        let name = home.display_name(&entry);
        let nfit = home.text.fit(&name, 15.5 * u, Face::SerifBold, max_tw);
        home.text.draw(canvas, (tx, row.y + 24.0 * u), &nfit, 15.5 * u, Face::SerifBold, c.text);

        let facts = home.facts_only_of(&entry);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let sub = match year {
            Some(yr) => format!("{}  ·  {yr}", SYSTEMS[entry.system].label),
            None => format!("{}  ·  {}", SYSTEMS[entry.system].label, entry.tags()),
        };
        let sfit = home.text.fit(&sub, 11.5 * u, Face::Regular, max_tw);
        home.text.draw(canvas, (tx, row.y + 42.0 * u), &sfit, 11.5 * u, Face::Regular, c.dim);

        if let Some(st) = stage {
            canvas.circle(
                (row.x + row.w - 14.0 * u, row.y + row.h * 0.5),
                4.0 * u,
                c.stages[st.at()],
            );
        }
        push_clipped_hit(&mut home.hits, row, list, 24.0 * u, Hit::Game(line));
    }
    let fade_h = 18.0 * u;
    let top_fade = fade_h * ((home.top * row_h) / fade_h).clamp(0.0, 1.0);
    let bot_fade = fade_h * (((max_top - home.top) * row_h) / fade_h).clamp(0.0, 1.0);
    crate::style::draw_scroll_edge_fade(
        canvas,
        list_clip,
        c.background,
        [0.0, top_fade, 0.0, bot_fade],
    );
    canvas.pop_clip();

    // Right Curatorial Dossier panel.
    let panel = Rect::new(
        list.x + list.w + gap,
        list.y,
        (area.x + area.w - pad - (list.x + list.w + gap)).max(240.0 * u),
        list.h,
    );
    canvas.push_region(UiRegionKind::Details, "folio_dossier", "Curatorial Dossier", panel);
    crate::style::draw_surface(canvas, panel, &theme, u, c.panel, true);

    if let Some(group) = home.chosen_group().cloned() {
        let game = home.entry(group.chosen()).clone();
        let display = home.display_name(&game);
        let (facts, _) = home.facts_of(&game);
        let (hero_img, logo_img, box_img, _) = home.artwork_of(&game);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[game.system];
        let is_fav = home.is_group_favorite(&group);

        let inner = panel.inset(20.0 * u);
        let light = crate::style::is_light(c.background);
        let cov_w = (112.0 * u).min(inner.w * 0.34);
        let cov_h = (cov_w * 1.32).min(inner.h * 0.34);
        let dossier_hero =
            Rect::new(panel.x, panel.y, panel.w, (cov_h + 48.0 * u).min(panel.h * 0.55));
        let _ = crate::style::draw_blended_hero(
            canvas,
            dossier_hero,
            theme.sizes.panel_radius * u,
            hero_img.as_deref(),
            home.anim.prev_hero.as_deref(),
            &home.anim,
            if light { 0.22 } else { 0.36 },
            [0.0, 0.0, 0.0, 0.76],
        );
        canvas.push_clip(inner);

        // Top block: framed cover + catalog ID + logo/serif title + compat seal.
        let cov_r = Rect::new(inner.x, inner.y, cov_w, cov_h);
        draw_art_or_no_art(
            canvas,
            &mut home.text,
            &home.anim,
            cov_r,
            6.0 * u,
            box_img.as_deref(),
            &display,
            sys.label,
            short_system_code(sys.folder),
            year,
            home.logos.systems[game.system].as_ref(),
            c.system(game.system),
            c.raised,
            3.0 * u,
            &theme,
            u,
            false,
        );
        canvas.outline(cov_r, 6.0 * u, 1.0, c.high.alpha(160));

        let tx = cov_r.x + cov_r.w + 16.0 * u;
        let tw = (inner.x + inner.w - tx).max(100.0 * u);
        let cat_id = match year {
            Some(v) => format!("{}  ·  {v}", sys.label.to_ascii_uppercase()),
            None => sys.label.to_ascii_uppercase(),
        };
        home.text.draw(canvas, (tx, inner.y + 13.0 * u), &cat_id, 10.0 * u, Face::Mono, c.dim);
        let mut ty = inner.y + 39.0 * u;
        if logo_img.is_some()
            || (canvas.is_gpu()
                && home.anim.prev_logo.is_some()
                && home.anim.hero_out_alpha(true) > 0.01)
        {
            let lh = (cov_h - 46.0 * u).clamp(32.0 * u, 50.0 * u);
            let _ = crate::style::draw_fade_logo(
                canvas,
                Rect::new(tx, inner.y + 22.0 * u, tw, lh),
                logo_img.as_deref(),
                home.anim.prev_logo.as_deref(),
                &home.anim,
                1.0,
            );
            ty = inner.y + 22.0 * u + lh + 10.0 * u;
        } else {
            for line in home.text.wrap(&display, 21.0 * u, Face::SerifBold, tw, 3) {
                home.text.draw(canvas, (tx, ty), &line, 21.0 * u, Face::SerifBold, c.text);
                ty += 25.0 * u;
            }
        }
        if let Some(st) = stage {
            let _ = draw_compat_seal(canvas, &mut home.text, tx, ty + 4.0 * u, tw, st, &theme, u);
        }

        // Action row beneath header.
        let mut y = cov_r.y + cov_r.h + 16.0 * u;
        let btn_h = 34.0 * u;
        let max_idx = draw_folio_action_row(
            home,
            canvas,
            inner.x,
            y,
            inner.w,
            btn_h,
            "Play",
            is_fav,
            group.versions.len(),
            u,
        );
        home.folio_nav.has_details = true;
        home.folio_nav.details_right = true;
        home.folio_nav.details_max = max_idx;
        y += btn_h + 16.0 * u;

        // 2-column archival facts grid.
        canvas.hairline_h(inner.x, y, inner.w, c.high.alpha(130));
        y += 14.0 * u;
        let dev =
            facts.as_ref().and_then(|f| f.developer.as_ref()).map_or("-", |v| v.value.as_str());
        let pub_s =
            facts.as_ref().and_then(|f| f.publisher.as_ref()).map_or("-", |v| v.value.as_str());
        let genre = facts
            .as_ref()
            .and_then(|f| f.genres.as_ref())
            .map_or_else(|| "-".to_owned(), |g| g.value.join(", "));
        let yr_s = year.map_or_else(|| "-".to_owned(), |v| v.to_string());
        let fact_rows = [
            ("SYSTEM", sys.name, "YEAR", yr_s.as_str()),
            ("DEVELOPER", dev, "PUBLISHER", pub_s),
            ("GENRE", genre.as_str(), "VERSIONS", ""),
        ];
        let ver_s = format!("{} ROM(s)", group.versions.len());
        let half_w = (inner.w - 14.0 * u) * 0.5;
        for (idx, (k1, v1, k2, v2)) in fact_rows.into_iter().enumerate() {
            if y + 32.0 * u > inner.y + inner.h {
                break;
            }
            let v2_use = if idx == 2 { ver_s.as_str() } else { v2 };
            home.text.draw(canvas, (inner.x, y + 9.0 * u), k1, 9.5 * u, Face::Mono, c.dim);
            let f1 = home.text.fit(v1, 12.5 * u, Face::Regular, half_w);
            home.text.draw(canvas, (inner.x, y + 25.0 * u), &f1, 12.5 * u, Face::Regular, c.text);

            let rx = inner.x + half_w + 14.0 * u;
            home.text.draw(canvas, (rx, y + 9.0 * u), k2, 9.5 * u, Face::Mono, c.dim);
            let f2 = home.text.fit(v2_use, 12.5 * u, Face::Regular, half_w);
            home.text.draw(canvas, (rx, y + 25.0 * u), &f2, 12.5 * u, Face::Regular, c.text);
            y += 38.0 * u;
        }
        canvas.hairline_h(inner.x, y, inner.w, c.high.alpha(130));
        y += 16.0 * u;

        if let Some(f) = &facts
            && y + 24.0 * u < inner.y + inner.h
        {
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
        canvas.pop_clip();
    }
}

/// View 4: FOLIO's **Archival Table** (compact selected-title action header + Swiss tabular database).
fn draw_folio_table(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let pad = 22.0 * u;
    let inner_w = (area.w - pad * 2.0).max(200.0 * u);

    // Compact selected-title action bar above the table (`Details` zone above `Games`).
    let bar_h = 52.0 * u;
    let bar = Rect::new(area.x + pad, area.y + 12.0 * u, inner_w, bar_h);
    canvas.push_region(UiRegionKind::Details, "folio_table_bar", "Selected Archive Entry", bar);
    crate::style::draw_surface(canvas, bar, &theme, u, c.panel, false);

    if let Some(group) = home.chosen_group().cloned() {
        let game = home.entry(group.chosen()).clone();
        let disp = home.display_name(&game);
        let is_fav = home.is_group_favorite(&group);
        let light = crate::style::is_light(c.background);
        let hero_img = home.hero_of(&game);
        let hero_w = bar.w * 0.56;
        let _ = crate::style::draw_blended_hero(
            canvas,
            Rect::new(bar.x + bar.w - hero_w, bar.y, hero_w, bar.h),
            theme.sizes.panel_radius * u,
            hero_img.as_deref(),
            home.anim.prev_hero.as_deref(),
            &home.anim,
            if light { 0.20 } else { 0.34 },
            [0.68, 0.0, 0.0, 0.0],
        );
        let acts_w = (inner_w * 0.54).clamp(240.0 * u, 460.0 * u);
        let title_w = (inner_w - acts_w - 30.0 * u).max(90.0 * u);
        let tfit = home.text.fit(&disp, 16.5 * u, Face::SerifBold, title_w);
        home.text.draw(
            canvas,
            (bar.x + 16.0 * u, bar.y + bar.h * 0.5 + 5.5 * u),
            &tfit,
            16.5 * u,
            Face::SerifBold,
            c.text,
        );

        let max_idx = draw_folio_action_row(
            home,
            canvas,
            bar.x + bar.w - acts_w - 10.0 * u,
            bar.y + (bar.h - 34.0 * u) * 0.5,
            acts_w,
            34.0 * u,
            "Play",
            is_fav,
            group.versions.len(),
            u,
        );
        home.folio_nav.has_details = true;
        home.folio_nav.details_above = true;
        home.folio_nav.details_max = max_idx;
    }

    // Swiss tabular catalog container.
    let tbl = Rect::new(
        area.x + pad,
        bar.y + bar.h + 12.0 * u,
        inner_w,
        (area.y + area.h - (bar.y + bar.h + 24.0 * u)).max(120.0 * u),
    );
    canvas.push_region(UiRegionKind::Library, "folio_table", "Archival Table", tbl);
    crate::style::draw_surface(canvas, tbl, &theme, u, c.panel, false);

    let hdr_h = 34.0 * u;
    let hdr = Rect::new(tbl.x, tbl.y, tbl.w, hdr_h);
    canvas.fill(hdr, c.background.alpha(160));
    canvas.hairline_h(tbl.x, tbl.y + hdr_h, tbl.w, c.high);

    let col_num = tbl.x + 14.0 * u;
    let col_title = tbl.x + 48.0 * u;
    let col_status_w = 112.0 * u;
    let col_year_w = 64.0 * u;
    let col_sys_w = (tbl.w * 0.20).clamp(90.0 * u, 165.0 * u);
    let col_status = tbl.x + tbl.w - col_status_w - 12.0 * u;
    let col_year = col_status - col_year_w - 10.0 * u;
    let col_sys = col_year - col_sys_w - 10.0 * u;
    let title_col_w = (col_sys - col_title - 12.0 * u).max(100.0 * u);

    let hbl = hdr.y + hdr_h * 0.5 + 3.5 * u;
    home.text.draw(canvas, (col_num, hbl), "#", 10.0 * u, Face::MonoBold, c.dim);
    home.text.draw(
        canvas,
        (col_title, hbl),
        if home.sort_mode == 0 { "TITLE *" } else { "TITLE" },
        10.0 * u,
        Face::MonoBold,
        if home.sort_mode == 0 { c.accent } else { c.dim },
    );
    home.hits.push((Rect::new(col_title - 4.0, hdr.y, title_col_w, hdr_h), Hit::SortBy(0)));
    home.text.draw(
        canvas,
        (col_sys, hbl),
        if home.sort_mode == 3 { "SYSTEM *" } else { "SYSTEM" },
        10.0 * u,
        Face::MonoBold,
        if home.sort_mode == 3 { c.accent } else { c.dim },
    );
    home.hits.push((Rect::new(col_sys - 4.0, hdr.y, col_sys_w, hdr_h), Hit::SortBy(3)));
    home.text.draw(
        canvas,
        (col_year, hbl),
        if home.sort_mode == 1 { "YEAR *" } else { "YEAR" },
        10.0 * u,
        Face::MonoBold,
        if home.sort_mode == 1 { c.accent } else { c.dim },
    );
    home.hits.push((Rect::new(col_year - 4.0, hdr.y, col_year_w, hdr_h), Hit::SortBy(1)));
    home.text.draw(
        canvas,
        (col_status, hbl),
        if home.sort_mode == 2 { "STATUS *" } else { "STATUS" },
        10.0 * u,
        Face::MonoBold,
        if home.sort_mode == 2 { c.accent } else { c.dim },
    );
    home.hits.push((Rect::new(col_status - 4.0, hdr.y, col_status_w, hdr_h), Hit::SortBy(2)));

    let body = Rect::new(tbl.x, tbl.y + hdr_h, tbl.w, (tbl.h - hdr_h).max(40.0 * u));
    let shown = home.visible();
    let row_h = 40.0 * u;
    let rows = ((body.h / row_h).floor() as usize).max(1);
    home.seen = (rows, 1);
    let max_top = shown.len().saturating_sub(rows) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = row_h;

    canvas.push_scroll_clip(body);
    let first = home.top.floor() as usize;
    let offset = (home.top - first as f32) * row_h;
    for (line, &at) in shown.iter().enumerate().skip(first).take(rows + 1) {
        let y = body.y + (line - first) as f32 * row_h - offset;
        let row = Rect::new(body.x + 2.0, y, body.w - 4.0, row_h);
        if row.y < body.y - 0.5 || row.y + row.h > body.y + body.h + 0.5 {
            continue;
        }
        let group = home.groups[at].clone();
        let entry = home.entry(group.chosen()).clone();
        let active = line == home.chosen;
        let focused = active && home.focus == FocusZone::Games && home.search.keys.is_none();

        if active {
            canvas.fill(row, c.raised);
            canvas.fill(Rect::new(row.x, row.y + 4.0 * u, 3.0 * u, row.h - 8.0 * u), c.accent);
        }
        canvas.hairline_h(row.x, row.y + row.h - 1.0, row.w, c.high.alpha(85));
        if focused {
            crate::style::draw_focus_ring(canvas, row.inset(2.0), 4.0 * u, c.accent, &theme, u);
        }

        let rbl = row.y + row.h * 0.5 + 4.5 * u;
        let num = format!("{:02}", line + 1);
        home.text.draw(canvas, (col_num, rbl), &num, 11.0 * u, Face::Mono, c.dim);

        let name = home.display_name(&entry);
        let tfit = home.text.fit(&name, 14.5 * u, Face::SerifBold, title_col_w);
        home.text.draw(canvas, (col_title, rbl), &tfit, 14.5 * u, Face::SerifBold, c.text);

        let sys_fmt = format!("{} · {}", entry.subsystem().label, entry.file_format());
        let sfit = home.text.fit(&sys_fmt, 12.0 * u, Face::Regular, col_sys_w);
        home.text.draw(canvas, (col_sys, rbl), &sfit, 12.0 * u, Face::Regular, c.dim);

        let facts = home.facts_only_of(&entry);
        let yr = facts
            .as_ref()
            .and_then(|f| f.year.as_ref())
            .map_or_else(|| "-".to_owned(), |v| v.value.to_string());
        home.text.draw(canvas, (col_year, rbl), &yr, 11.5 * u, Face::Mono, c.dim);

        if let Some(st) = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s) {
            let _ = draw_compat_seal(
                canvas,
                &mut home.text,
                col_status,
                row.y + row.h * 0.5,
                col_status_w,
                st,
                &theme,
                u,
            );
        } else {
            home.text.draw(canvas, (col_status, rbl), "-", 11.5 * u, Face::Mono, c.dim);
        }

        push_clipped_hit(&mut home.hits, row, body, 22.0 * u, Hit::Game(line));
    }
    canvas.pop_clip();
}

// -------------------------------------------------------------------------------------------------
// FOLIO Mobile & Handheld Touch Shell (mobile-portrait & mobile-landscape)
// -------------------------------------------------------------------------------------------------

/// Renders FOLIO's touch-first responsive mobile layout (`mobile-portrait` and `mobile-landscape`).
pub(crate) fn draw_mobile(home: &mut Home, canvas: &mut Canvas<'_>, fm: FrameMetrics) {
    let theme = home.theme;
    let c = theme.colours;
    let size = fm.size;
    let safe = fm.safe;
    let u = fm.u;
    let min_touch = (44.0 * fm.dp).max(44.0 * u);
    home.last_u = u;
    home.hits.clear();
    home.folio_nav = FolioNav::default();
    home.mobile_carousel_rect = Rect::new(0.0, 0.0, 0.0, 0.0);

    let active_sys_col = home
        .chosen_group()
        .map(|g| c.system(g.system))
        .or_else(|| home.active_tab_system().map(|s| c.system(s)))
        .unwrap_or(c.accent);
    crate::style::draw_backdrop(
        canvas,
        Rect::new(0.0, 0.0, size.0, size.1),
        &theme,
        u,
        None,
        active_sys_col,
    );

    if fm.portrait {
        draw_mobile_portrait(home, canvas, fm, min_touch);
    } else {
        // Mobile landscape already displays the left Atelier Rail, so close portrait Systems sheet.
        home.systems_sheet = false;
        draw_mobile_landscape(home, canvas, fm, min_touch);
    }

    crate::live_rooms::draw_strip(home, canvas, u);
    if home.systems_sheet {
        draw_mobile_systems_sheet(home, canvas, fm, min_touch);
    }
    draw_overlays(home, canvas, safe, u);
}

fn draw_mobile_portrait(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    fm: FrameMetrics,
    min_touch: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let safe = fm.safe;
    let u = fm.u;
    let pad = 12.0 * u;

    // 1. Compact Editorial Header Bar (safe top, >= 44dp controls).
    let top_h = (min_touch + 6.0 * u).max(50.0 * u);
    let top_r = Rect::new(safe.x, safe.y, safe.w, top_h);
    canvas.push_region(UiRegionKind::TopBar, "folio_mobile_top", "Editorial Header", top_r);
    canvas.hairline_h(safe.x, top_r.y + top_r.h - 1.0, safe.w, c.high.alpha(140));

    let btn_sz = min_touch;
    let btn_y = top_r.y + (top_r.h - btn_sz) * 0.5;
    let show_menu = !home.picker_hides(Hit::StartMenu);
    let menu_r = Rect::new(safe.x + safe.w - pad - btn_sz, btn_y, btn_sz, btn_sz);
    let view_right = if show_menu { menu_r.x - 8.0 * u } else { safe.x + safe.w - pad };
    let view_r = Rect::new(view_right - btn_sz, btn_y, btn_sz, btn_sz);

    let active_tab = home.tabs().get(home.tab).copied();
    let title = match active_tab {
        Some(TabKind::Favorites) => crate::i18n::t("tabs.favorites"),
        Some(TabKind::All) => crate::i18n::t("tabs.all"),
        Some(TabKind::System(s)) => SYSTEMS[s].label,
        None => "FOLIO",
    };
    let mut hx = safe.x + pad;
    let avail_header = view_r.x - hx - 8.0 * u;
    if let Some(TabKind::System(s)) = active_tab
        && avail_header >= 150.0 * u
        && let Some(wm) = crate::style::emulator_wordmark_by_folder(SYSTEMS[s].folder)
    {
        let wm_h = 22.0 * u;
        let drawn = crate::style::draw_wordmark_badge(
            canvas,
            &wm,
            hx,
            top_r.y + (top_r.h - wm_h) * 0.5,
            wm_h,
            84.0 * u,
        );
        if drawn > 0.0 {
            hx += drawn + 8.0 * u;
        }
    } else if avail_header >= 120.0 * u {
        let mark_s = 24.0 * u;
        let mark = Rect::new(hx, top_r.y + (top_r.h - mark_s) * 0.5, mark_s, mark_s);
        crate::style::draw_shell_logo(
            canvas,
            &mut home.text,
            mark,
            crate::theme::UiStyle::Folio,
            c.accent,
            c.raised,
            c.text,
            u,
        );
        hx += mark_s + 8.0 * u;
    }
    let tfit = home.text.fit(title, 19.0 * u, Face::SerifBold, (view_r.x - hx - 8.0 * u).max(60.0));
    home.text.draw(
        canvas,
        (hx, top_r.y + top_r.h * 0.5 + 6.0 * u),
        &tfit,
        19.0 * u,
        Face::SerifBold,
        c.text,
    );

    // View cycle button (TopBar(0)) + Menu button (TopBar(3)).
    for (r, icon, hit, foc) in [
        (view_r, home.layout.icon(), Hit::ViewCycle, home.focus == FocusZone::TopBar(0)),
        (menu_r, ui::DOTS, Hit::StartMenu, home.focus == FocusZone::TopBar(3)),
    ]
    .into_iter()
    .filter(|&(_, _, hit, _)| !home.picker_hides(hit))
    .collect::<Vec<_>>()
    {
        canvas.rounded(r, 8.0 * u, if foc { c.raised } else { c.panel });
        if foc {
            crate::style::draw_focus_ring(canvas, r, 8.0 * u, c.accent, &theme, u);
        } else {
            canvas.outline(r, 8.0 * u, 1.0, c.high);
        }
        home.text.draw_centred(
            canvas,
            (r.x + r.w * 0.5, r.y + r.h * 0.5 + 5.5 * u),
            icon,
            16.0 * u,
            Face::Icons,
            c.text,
        );
        home.hits.push((r, hit));
    }
    home.folio_nav.has_view_tabs = false;
    home.folio_nav.topbar_count = 4;

    // 2. Horizontal Scrollable System Pill Strip (>= 44dp touch height).
    let strip_h = min_touch + 8.0 * u;
    let strip = Rect::new(safe.x, top_r.y + top_r.h, safe.w, strip_h);
    canvas.push_region(UiRegionKind::TabStrip, "folio_mobile_tabs", "Systems", strip);
    canvas.fill(strip, rail_ground(&theme));
    canvas.hairline_h(strip.x, strip.y + strip.h - 1.0, strip.w, c.high.alpha(130));
    draw_mobile_system_strip(home, canvas, strip, pad, min_touch, u);

    // 3. Bottom Navigation Dock (62dp, 4 touch-sized tabs inside safe bottom).
    let dock_h = (min_touch + 14.0 * u).max(58.0 * u);
    let dock = Rect::new(safe.x, safe.y + safe.h - dock_h, safe.w, dock_h);
    canvas.push_region(UiRegionKind::BottomBar, "folio_mobile_dock", "Mobile Navigation", dock);
    canvas.fill(dock, rail_ground(&theme));
    canvas.hairline_h(dock.x, dock.y, dock.w, c.high.alpha(150));
    home.folio_nav.has_mobile_dock = true;

    let dock_items: Vec<(&str, &str, Hit, bool)> = [
        (
            crate::i18n::t("common.library"),
            ui::GRID,
            Hit::MobileLibraryTab,
            !home.systems_sheet && !home.search.open,
        ),
        (
            crate::i18n::t("common.search"),
            ui::SEARCH,
            Hit::Search,
            home.search.open || home.focus == FocusZone::TopBar(1),
        ),
        (crate::i18n::t("common.systems"), ui::LIST, Hit::MobileSystemsSheet, home.systems_sheet),
        (
            crate::i18n::t("common.settings"),
            ui::GEAR,
            Hit::Settings,
            home.focus == FocusZone::TopBar(2),
        ),
    ]
    .into_iter()
    .filter(|&(_, _, hit, _)| !home.picker_hides(hit))
    .collect();
    let slot_w = dock.w / dock_items.len() as f32;
    for (i, (lbl, icon, hit, active)) in dock_items.into_iter().enumerate() {
        let r = Rect::new(
            dock.x + i as f32 * slot_w + 4.0 * u,
            dock.y + 4.0 * u,
            slot_w - 8.0 * u,
            (dock.h - 8.0 * u).max(min_touch),
        );
        if active {
            canvas.rounded(r, 9.0 * u, c.accent.alpha(26));
        }
        let col = if active { c.accent } else { c.dim };
        home.text.draw_centred(
            canvas,
            (r.x + r.w * 0.5, r.y + r.h * 0.44 + 4.0 * u),
            icon,
            17.0 * u,
            Face::Icons,
            col,
        );
        home.text.draw_centred(
            canvas,
            (r.x + r.w * 0.5, r.y + r.h - 8.0 * u),
            lbl,
            10.5 * u,
            if active { Face::Bold } else { Face::Regular },
            col,
        );
        home.hits.push((r, hit));
    }

    // 4. Main Editorial Canvas between system strip and bottom dock.
    let mut content =
        Rect::new(safe.x, strip.y + strip.h, safe.w, (dock.y - (strip.y + strip.h)).max(120.0 * u));
    let strips = reserve_top_strips(home, &mut content, u);
    if !draw_empty_or_no_match(home, canvas, content, u) {
        if home.search.keys.is_some() {
            draw_search_results(home, canvas, content, u);
        } else {
            draw_mobile_content(home, canvas, content, true, min_touch, u);
        }
    }
    draw_top_strips_after(home, canvas, strips, u);
}

fn draw_mobile_landscape(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    fm: FrameMetrics,
    min_touch: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let safe = fm.safe;
    let u = fm.u;

    // Compact Left Atelier Rail inside safe.x (full safe height, >= 44dp touch targets).
    let rail_w = (168.0 * u).min(safe.w * 0.24);
    let rail = Rect::new(safe.x, safe.y, rail_w, safe.h);
    canvas.push_region(UiRegionKind::Rail, "folio_mobile_rail", "Atelier Rail", rail);
    canvas.fill(rail, rail_ground(&theme));
    canvas.hairline_v(rail.x + rail.w - 1.0, rail.y, rail.h, c.high.alpha(150));

    home.folio_nav.has_rail = true;
    home.folio_nav.rail_has_toggle = false;

    let head_h = 40.0 * u;
    home.text.draw(
        canvas,
        (rail.x + 12.0 * u, rail.y + 26.0 * u),
        "FOLIO",
        16.0 * u,
        Face::SerifBold,
        c.text,
    );
    canvas.hairline_h(rail.x, rail.y + head_h, rail.w, c.high.alpha(120));

    let bot_h = min_touch * 2.0 + 16.0 * u;
    let bot_y = rail.y + rail.h - bot_h;
    canvas.hairline_h(rail.x, bot_y, rail.w, c.high.alpha(120));

    let list_r = Rect::new(
        rail.x,
        rail.y + head_h + 4.0 * u,
        rail.w,
        (bot_y - (rail.y + head_h + 8.0 * u)).max(min_touch),
    );
    let tabs = home.tabs();
    let row_h = min_touch;
    let step_h = row_h + 4.0 * u;
    let total_h = tabs.len() as f32 * step_h;
    home.mobile_tab_strip = list_r;
    home.tabs_max_scroll = (total_h - list_r.h).max(0.0);
    let target_tab = match home.focus {
        FocusZone::Sidebar(slot) if slot < tabs.len() => slot,
        _ => home.tab.min(tabs.len().saturating_sub(1)),
    };
    let target_y = target_tab as f32 * step_h;
    if home.tabs_follow || matches!(home.focus, FocusZone::Sidebar(_)) {
        if target_y < home.tabs_moved {
            home.tabs_moved = target_y;
        } else if target_y + row_h > home.tabs_moved + list_r.h {
            home.tabs_moved = target_y + row_h - list_r.h;
        }
    }
    home.tabs_moved = home.tabs_moved.clamp(0.0, home.tabs_max_scroll);

    canvas.push_scroll_clip(list_r.taller(crate::style::OPTION_GAP * u));
    for (at, &kind) in tabs.iter().enumerate() {
        let y = list_r.y + at as f32 * step_h - home.tabs_moved - home.tabs_over.offset;
        if y < list_r.y - 0.5 || y + row_h > list_r.y + list_r.h + 0.5 {
            continue;
        }
        let r = Rect::new(rail.x + 6.0 * u, y, rail.w - 12.0 * u, row_h);
        let active = at == home.tab;
        let foc = home.focus == FocusZone::Sidebar(at);
        if active || foc {
            canvas.rounded(r, 7.0 * u, c.raised);
        }
        if active {
            canvas.fill(Rect::new(r.x, r.y + 6.0 * u, 3.0 * u, r.h - 12.0 * u), c.accent);
        }
        if foc {
            crate::style::draw_focus_ring(canvas, r, 7.0 * u, c.accent, &theme, u);
        }
        let (lbl, cnt, _, _) = tab_info(home, kind);
        let bl = r.y + r.h * 0.5 + 4.5 * u;
        let cs = cnt.to_string();
        let cw = home.text.width(&cs, 10.5 * u, Face::Mono);
        let fit = home.text.fit(
            &lbl,
            12.5 * u,
            if active { Face::Bold } else { Face::Regular },
            (r.w - cw - 24.0 * u).max(24.0),
        );
        home.text.draw(
            canvas,
            (r.x + 10.0 * u, bl),
            &fit,
            12.5 * u,
            if active { Face::Bold } else { Face::Regular },
            if active { c.text } else { c.dim },
        );
        home.text.draw(
            canvas,
            (r.x + r.w - cw - 8.0 * u, bl),
            &cs,
            10.5 * u,
            Face::Mono,
            if active { c.accent } else { c.dim },
        );
        push_clipped_hit(&mut home.hits, r, list_r, min_touch, Hit::Tab(at));
    }
    if home.tabs_max_scroll > 0.5 {
        let thumb_h = ((list_r.h / total_h.max(1.0)) * list_r.h).clamp(20.0 * u, list_r.h * 0.7);
        let frac = (home.tabs_moved / home.tabs_max_scroll).clamp(0.0, 1.0);
        let thumb_y = list_r.y + frac * (list_r.h - thumb_h);
        canvas.rounded(
            Rect::new(rail.x + rail.w - 3.5 * u, thumb_y, 2.5 * u, thumb_h),
            1.25 * u,
            c.dim.alpha(110),
        );
    }
    canvas.pop_clip();
    home.folio_nav.rail_tabs = tabs.len();

    let s_r = Rect::new(rail.x + 6.0 * u, bot_y + 4.0 * u, rail.w - 12.0 * u, min_touch);
    let g_r = Rect::new(rail.x + 6.0 * u, s_r.y + s_r.h + 4.0 * u, rail.w - 12.0 * u, min_touch);
    for (r, icon, lbl, hit, foc) in [
        (
            s_r,
            ui::SEARCH,
            "Search",
            Hit::Search,
            home.focus == FocusZone::Sidebar(home.folio_nav.rail_search_slot()),
        ),
        (
            g_r,
            ui::GEAR,
            "Settings",
            Hit::Settings,
            home.focus == FocusZone::Sidebar(home.folio_nav.rail_settings_slot()),
        ),
    ]
    .into_iter()
    .filter(|&(_, _, _, hit, _)| !home.picker_hides(hit))
    .collect::<Vec<_>>()
    {
        if foc {
            canvas.rounded(r, 7.0 * u, c.raised);
            crate::style::draw_focus_ring(canvas, r, 7.0 * u, c.accent, &theme, u);
        }
        let bl = r.y + r.h * 0.5 + 4.5 * u;
        home.text.draw(
            canvas,
            (r.x + 10.0 * u, bl),
            icon,
            14.0 * u,
            Face::Icons,
            if foc { c.accent } else { c.dim },
        );
        home.text.draw(
            canvas,
            (r.x + 30.0 * u, bl),
            lbl,
            12.5 * u,
            Face::Regular,
            if foc { c.text } else { c.dim },
        );
        home.hits.push((r, hit));
    }

    // Right Editorial Canvas.
    let main_x = rail.x + rail.w;
    let main_w = (safe.x + safe.w - main_x).max(200.0 * u);
    let top_h = (min_touch + 4.0 * u).max(48.0 * u);
    let top_r = Rect::new(main_x, safe.y, main_w, top_h);
    canvas.push_region(UiRegionKind::TopBar, "folio_mobile_top", "Editorial Header", top_r);
    canvas.hairline_h(top_r.x, top_r.y + top_r.h - 1.0, top_r.w, c.high.alpha(140));

    let pad = 12.0 * u;
    let menu_r = Rect::new(
        top_r.x + top_r.w - pad - min_touch,
        top_r.y + (top_h - min_touch) * 0.5,
        min_touch,
        min_touch,
    );
    let vlbl = folio_view_label(home.layout);
    let vw = (home.text.width(vlbl, 12.0 * u, Face::Bold) + 22.0 * u).max(min_touch);
    let show_menu = !home.picker_hides(Hit::StartMenu);
    let view_right = if show_menu { menu_r.x - 8.0 * u } else { top_r.x + top_r.w - pad };
    let view_r = Rect::new(view_right - vw, menu_r.y, vw, min_touch);

    let title = match home.tabs().get(home.tab).copied() {
        Some(TabKind::Favorites) => "Favorites",
        Some(TabKind::All) => "All Games",
        Some(TabKind::System(s)) => SYSTEMS[s].name,
        None => "Archive",
    };
    let middle = top_r.y + top_h * 0.5;
    let title_r =
        crate::live_rooms::draw_light(home, canvas, view_r.x - 8.0 * u, middle, min_touch, u);
    let tfit =
        home.text.fit(title, 18.0 * u, Face::SerifBold, (title_r - (top_r.x + pad)).max(60.0));
    home.text.draw(
        canvas,
        (top_r.x + pad, top_r.y + top_h * 0.5 + 5.5 * u),
        &tfit,
        18.0 * u,
        Face::SerifBold,
        c.text,
    );

    let vf = home.focus == FocusZone::TopBar(0);
    canvas.rounded(view_r, 8.0 * u, if vf { c.raised } else { c.panel });
    if vf {
        crate::style::draw_focus_ring(canvas, view_r, 8.0 * u, c.accent, &theme, u);
    } else {
        canvas.outline(view_r, 8.0 * u, 1.0, c.high);
    }
    home.text.draw_centred(
        canvas,
        (view_r.x + view_r.w * 0.5, view_r.y + view_r.h * 0.5 + 4.5 * u),
        vlbl,
        12.0 * u,
        Face::Bold,
        c.text,
    );
    home.hits.push((view_r, Hit::ViewCycle));

    if show_menu {
        let mf = home.focus == FocusZone::TopBar(1);
        canvas.rounded(menu_r, 8.0 * u, if mf { c.raised } else { c.panel });
        if mf {
            crate::style::draw_focus_ring(canvas, menu_r, 8.0 * u, c.accent, &theme, u);
        } else {
            canvas.outline(menu_r, 8.0 * u, 1.0, c.high);
        }
        home.text.draw_centred(
            canvas,
            (menu_r.x + menu_r.w * 0.5, menu_r.y + menu_r.h * 0.5 + 5.5 * u),
            ui::DOTS,
            16.0 * u,
            Face::Icons,
            c.text,
        );
        home.hits.push((menu_r, Hit::StartMenu));
    }

    home.folio_nav.has_view_tabs = false;
    home.folio_nav.topbar_count = 2;

    let mut content = Rect::new(
        main_x,
        top_r.y + top_r.h,
        main_w,
        (safe.y + safe.h - (top_r.y + top_r.h)).max(120.0 * u),
    );
    let strips = reserve_top_strips(home, &mut content, u);
    if !draw_empty_or_no_match(home, canvas, content, u) {
        if home.search.keys.is_some() {
            draw_search_results(home, canvas, content, u);
        } else {
            draw_mobile_content(home, canvas, content, false, min_touch, u);
        }
    }
    draw_top_strips_after(home, canvas, strips, u);
}

fn draw_mobile_system_strip(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    strip: Rect,
    pad: f32,
    min_touch: f32,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let tabs = home.tabs();
    let pill_h = min_touch;
    let py = strip.y + (strip.h - pill_h) * 0.5;
    let gap = 8.0 * u;

    let mut widths = Vec::with_capacity(tabs.len());
    let mut total_w = pad * 2.0;
    for &kind in &tabs {
        let (lbl, cnt, _, _) = tab_info(home, kind);
        let txt = format!("{lbl} ({cnt})");
        let w = (home.text.width(&txt, 12.0 * u, Face::Bold) + 22.0 * u).max(min_touch);
        widths.push((txt, w));
        total_w += w + gap;
    }
    home.mobile_tab_strip = strip;
    home.tabs_max_scroll = (total_w - strip.w).max(0.0);
    if home.tabs_follow {
        let mut ax = pad;
        for (i, (_, w)) in widths.iter().enumerate() {
            if i == home.tab {
                if ax < home.tabs_moved {
                    home.tabs_moved = (ax - pad).max(0.0);
                } else if ax + w > home.tabs_moved + strip.w - pad {
                    home.tabs_moved = (ax + w - strip.w + pad).clamp(0.0, home.tabs_max_scroll);
                }
                break;
            }
            ax += w + gap;
        }
    }
    home.tabs_moved = home.tabs_moved.clamp(0.0, home.tabs_max_scroll);

    canvas.push_scroll_clip(strip);
    let mut x = strip.x + pad - home.tabs_moved - home.tabs_over.offset;
    for (at, (txt, w)) in widths.into_iter().enumerate() {
        let r = Rect::new(x, py, w, pill_h);
        let active = at == home.tab;
        if r.x + r.w > strip.x - 16.0 * u && r.x < strip.x + strip.w + 16.0 * u {
            canvas.rounded(r, pill_h * 0.5, if active { c.accent } else { c.panel });
            if !active {
                canvas.outline(r, pill_h * 0.5, 1.0, c.high);
            }
            home.text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                &txt,
                12.0 * u,
                if active { Face::Bold } else { Face::Regular },
                if active { c.on_accent } else { c.text },
            );
            push_clipped_hit(&mut home.hits, r, strip, min_touch, Hit::Tab(at));
        }
        x += w + gap;
    }
    canvas.pop_clip();
}

/// The row of actions on a phone, at `at`, as [`draw_folio_action_row`] has them.
fn draw_mobile_actions(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    at: (f32, f32),
    w: f32,
    min_touch: f32,
    u: f32,
) {
    let Some(group) = home.chosen_group() else { return };
    let (fav, versions) = (home.is_group_favorite(group), group.versions.len());
    let last =
        draw_folio_action_row(home, canvas, at.0, at.1, w, min_touch, "Play", fav, versions, u);
    home.folio_nav.has_details = true;
    home.folio_nav.details_above = true;
    home.folio_nav.details_max = last;
}

fn draw_mobile_content(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    area: Rect,
    portrait: bool,
    min_touch: f32,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let light = crate::style::is_light(c.background);
    let pad = 12.0 * u;
    let inner_w = (area.w - pad * 2.0).max(160.0 * u);
    let shown = home.visible();
    // Play, Favorite, Versions and More are over the games in every layout and either way up.
    let has_actions = home.chosen_group().is_some();
    let actions_h = if has_actions { min_touch + 10.0 * u } else { 0.0 };
    let with_spot = home.layout == Layout::Tiles || (home.layout == Layout::Showcase && portrait);
    let mut area = area;
    if !with_spot && has_actions {
        draw_mobile_actions(home, canvas, (area.x + pad, area.y + 10.0 * u), inner_w, min_touch, u);
        area.y += actions_h;
        area.h -= actions_h;
    }

    match home.layout {
        Layout::Showcase => {
            // Compact Editorial Spotlight (portrait only; in landscape go straight to dense Wall + action strip).
            let mut grid_top = area.y + 10.0 * u;
            if portrait && let Some(group) = home.chosen_group().cloned() {
                let game = home.entry(group.chosen()).clone();
                let disp = home.display_name(&game);
                let (facts, _) = home.facts_of(&game);
                let (hero_img, _, box_img, _) = home.artwork_of(&game);
                let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
                let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
                let sys = &SYSTEMS[game.system];

                let spot_h = 112.0 * u;
                let spot = Rect::new(area.x + pad, area.y + 10.0 * u, inner_w, spot_h);
                canvas.push_region(
                    UiRegionKind::Details,
                    "folio_mobile_spotlight",
                    "Spotlight",
                    spot,
                );
                crate::style::draw_surface(canvas, spot, &theme, u, c.panel, true);
                let _ = crate::style::draw_blended_hero(
                    canvas,
                    Rect::new(spot.x + spot.w * 0.30, spot.y, spot.w * 0.70, spot.h),
                    theme.sizes.panel_radius * u,
                    hero_img.as_deref(),
                    home.anim.prev_hero.as_deref(),
                    &home.anim,
                    if light { 0.20 } else { 0.34 },
                    [0.68, 0.0, 0.0, 0.0],
                );

                let sp = spot.inset(12.0 * u);
                let cw = (sp.h * 0.74).min(94.0 * u);
                let cov = Rect::new(sp.x, sp.y, cw, sp.h);
                draw_art_or_no_art(
                    canvas,
                    &mut home.text,
                    &home.anim,
                    cov,
                    6.0 * u,
                    box_img.as_deref(),
                    &disp,
                    sys.label,
                    short_system_code(sys.folder),
                    year,
                    home.logos.systems[game.system].as_ref(),
                    c.system(game.system),
                    c.raised,
                    2.0 * u,
                    &theme,
                    u,
                    false,
                );

                let tx = cov.x + cov.w + 12.0 * u;
                let tw = (sp.x + sp.w - tx).max(100.0 * u);
                let sub = format!(
                    "{}{}",
                    sys.label.to_ascii_uppercase(),
                    year.map(|v| format!(" · {v}")).unwrap_or_default()
                );
                home.text.draw(canvas, (tx, sp.y + 11.0 * u), &sub, 9.5 * u, Face::Mono, c.dim);
                let mut ty = sp.y + 32.0 * u;
                for line in home.text.wrap(&disp, 17.5 * u, Face::SerifBold, tw, 2) {
                    home.text.draw(canvas, (tx, ty), &line, 17.5 * u, Face::SerifBold, c.text);
                    ty += 21.0 * u;
                }
                if let Some(st) = stage {
                    let _ = draw_compat_seal(
                        canvas,
                        &mut home.text,
                        tx,
                        ty + 2.0 * u,
                        tw,
                        st,
                        &theme,
                        u,
                    );
                }

                let at = (spot.x, spot.y + spot.h + 10.0 * u);
                draw_mobile_actions(home, canvas, at, inner_w, min_touch, u);
                grid_top = at.1 + min_touch + 12.0 * u;
            }

            // Multi-column mobile Gallery Wall (2 cols portrait, 3-4 cols landscape).
            let grid = Rect::new(
                area.x + pad,
                grid_top,
                inner_w,
                (area.y + area.h - grid_top - 8.0 * u).max(120.0 * u),
            );
            canvas.push_region(UiRegionKind::Library, "folio_mobile_wall", "Gallery Wall", grid);
            let cols = if portrait {
                2
            } else if inner_w >= 540.0 * u {
                4
            } else {
                3
            };
            let gap = 12.0 * u;
            let card_w = ((grid.w - gap * (cols - 1) as f32) / cols as f32).max(min_touch);
            let card_h = (card_w * 1.24 + 36.0 * u).min((grid.h - 4.0 * u).max(138.0 * u));
            let step_y = card_h + gap;
            let rows_fit = ((grid.h + gap) / step_y).floor().max(1.0) as usize;
            home.seen = (rows_fit, cols);
            let total_rows = shown.len().div_ceil(cols);
            let max_top = total_rows.saturating_sub(rows_fit) as f32;
            home.games_max_top = max_top;
            home.top = home.top.clamp(0.0, max_top);
            home.scroll_step_px = step_y;

            let shadow_pad = 12.0 * u;
            let clip_r =
                Rect::new(area.x, (grid.y - shadow_pad).max(area.y), area.w, grid.h + shadow_pad);
            canvas.push_scroll_clip(clip_r);
            let first_row = home.top.floor().max(0.0) as usize;
            let start_row = first_row.saturating_sub(2);
            let end_row = (first_row + rows_fit + 4).min(total_rows);
            for row_i in start_row..end_row {
                let cy = grid.y + (row_i as f32 - home.top) * step_y - home.games_over.offset;
                for col_i in 0..cols {
                    let at = row_i * cols + col_i;
                    if at >= shown.len() {
                        break;
                    }
                    let cx = grid.x + col_i as f32 * (card_w + gap);
                    let rect = Rect::new(cx, cy, card_w, card_h);
                    draw_folio_cover_card(home, canvas, rect, shown[at], at, grid, min_touch, u);
                }
            }
            let fade_h = 20.0 * u;
            let top_fade =
                fade_h * ((home.top * step_y + home.games_over.offset) / fade_h).clamp(0.0, 1.0);
            let bot_fade = fade_h
                * (((max_top - home.top) * step_y - home.games_over.offset) / fade_h)
                    .clamp(0.0, 1.0);
            crate::style::draw_scroll_edge_fade(
                canvas,
                clip_r,
                c.background,
                [0.0, top_fade, 0.0, bot_fade],
            );
            canvas.pop_clip();
        }
        Layout::Tiles => {
            // Mobile Hero Exhibition: Hero stage above uncropped Cover filmstrip.
            let strip_h = if portrait {
                (area.h * 0.42).clamp(168.0 * u, 215.0 * u)
            } else {
                (area.h * 0.48).clamp(124.0 * u, 165.0 * u)
            };
            let banner = Rect::new(
                area.x + pad,
                area.y + 8.0 * u,
                inner_w,
                (area.h - strip_h - 24.0 * u - actions_h).max(72.0 * u),
            );
            canvas.push_region(
                UiRegionKind::Details,
                "folio_mobile_hero",
                "Hero Exhibition",
                banner,
            );

            if let Some(group) = home.chosen_group().cloned() {
                let game = home.entry(group.chosen()).clone();
                let disp = home.display_name(&game);
                let (facts, _) = home.facts_of(&game);
                let (hero_img, logo_img, box_img, _) = home.artwork_of(&game);
                let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
                let sys = &SYSTEMS[game.system];
                let r = 10.0 * u;

                if let Some(himg) = hero_img.as_deref() {
                    let scrim = Rgba::hex(0x0a0b0f);
                    canvas.rounded(banner, r, scrim);
                    let (under, under_r) =
                        (banner.inset(crate::draw::UNDER_SHADES), r - crate::draw::UNDER_SHADES);
                    canvas.image_rounded(under, under_r, himg, 1.0, true);
                    canvas.rounded_grad_v(banner, r, scrim.alpha(24), scrim.alpha(236));
                    canvas.outline(
                        banner,
                        r,
                        1.0,
                        if light { c.high } else { Rgba(255, 255, 255, 34) },
                    );
                } else {
                    crate::style::draw_surface(canvas, banner, &theme, u, c.panel, true);
                }

                let sp = banner.inset(12.0 * u);
                let at = (banner.x, banner.y + banner.h + 10.0 * u);
                draw_mobile_actions(home, canvas, at, inner_w, min_touch, u);
                let title_w = sp.w;
                if hero_img.is_some()
                    && let Some(limg) = logo_img.as_deref()
                {
                    canvas.image_contain(
                        Rect::new(sp.x, sp.y + 4.0 * u, title_w, (sp.h - 12.0 * u).min(56.0 * u)),
                        limg,
                        1.0,
                    );
                } else if hero_img.is_none() && box_img.is_some() {
                    let cw = (sp.h * 0.72).min(78.0 * u);
                    draw_art_or_no_art(
                        canvas,
                        &mut home.text,
                        &home.anim,
                        Rect::new(sp.x, sp.y, cw, sp.h),
                        6.0 * u,
                        box_img.as_deref(),
                        &disp,
                        sys.label,
                        short_system_code(sys.folder),
                        year,
                        home.logos.systems[game.system].as_ref(),
                        c.system(game.system),
                        c.raised,
                        2.0 * u,
                        &theme,
                        u,
                        false,
                    );
                    let tx = sp.x + cw + 10.0 * u;
                    let tw2 = (sp.x + sp.w - tx).max(60.0 * u);
                    let tfit = home.text.fit(&disp, 17.0 * u, Face::SerifBold, tw2);
                    home.text.draw(
                        canvas,
                        (tx, sp.y + sp.h * 0.5 + 4.0 * u),
                        &tfit,
                        17.0 * u,
                        Face::SerifBold,
                        c.text,
                    );
                } else {
                    let tfit = home.text.fit(&disp, 19.0 * u, Face::SerifBold, title_w);
                    let ink = if hero_img.is_some() { Rgba::hex(0xf2efe9) } else { c.text };
                    home.text.draw(
                        canvas,
                        (sp.x, sp.y + sp.h - 14.0 * u),
                        &tfit,
                        19.0 * u,
                        Face::SerifBold,
                        ink,
                    );
                }
            }

            let strip = Rect::new(
                area.x + pad,
                banner.y + banner.h + 10.0 * u + actions_h,
                inner_w,
                strip_h,
            );
            canvas.push_region(
                UiRegionKind::Library,
                "folio_mobile_filmstrip",
                "Library Strip",
                strip,
            );
            home.mobile_carousel_rect = strip;
            home.folio_nav.horizontal_strip = true;
            let gap = 12.0 * u;
            let card_h = (strip.h - 4.0 * u).max(118.0 * u);
            let card_w = ((card_h - 36.0 * u) * 0.78).clamp(92.0 * u, 138.0 * u);
            let cols = (((strip.w + gap) / (card_w + gap)).floor() as usize).max(1);
            home.seen = (1, cols);
            let max_top = shown.len().saturating_sub(cols) as f32;
            home.games_max_top = max_top;
            home.top = home.top.clamp(0.0, max_top);
            home.scroll_step_px = card_w + gap;

            let shadow_pad = 12.0 * u;
            let clip_l = area.x;
            let clip_r_x = area.x + area.w;
            let clip_rect = Rect::new(
                clip_l,
                (strip.y - shadow_pad).max(area.y),
                area.w,
                strip.h + shadow_pad + 6.0 * u,
            );
            canvas.push_scroll_clip(clip_rect);
            let first = home.top.floor().max(0.0) as usize;
            let start = first.saturating_sub(2);
            let end = (first + cols + 4).min(shown.len());
            let step = card_w + gap;
            let cull_pad = card_w * 0.25 + 16.0 * u;
            let card_y = strip.y + (strip.h - card_h).max(0.0);
            for (at, &group_at) in shown.iter().enumerate().take(end).skip(start) {
                let cx = strip.x + (at as f32 - home.top) * step - home.games_over.offset;
                if cx + card_w <= clip_l - cull_pad || cx >= clip_r_x + cull_pad {
                    continue;
                }
                let rect = Rect::new(cx, card_y, card_w, card_h);
                draw_folio_cover_card(home, canvas, rect, group_at, at, clip_rect, min_touch, u);
            }
            canvas.pop_clip();
        }
        Layout::List | Layout::Compact => {
            // Touch-sized Editorial Index List (>= 56dp rows, uncropped mini thumbs).
            let list = Rect::new(
                area.x + pad,
                area.y + 8.0 * u,
                inner_w,
                (area.h - 16.0 * u).max(120.0 * u),
            );
            canvas.push_region(UiRegionKind::Library, "folio_mobile_list", "Archive Index", list);
            let row_h = (min_touch + 16.0 * u).max(60.0 * u);
            let rows = ((list.h / row_h).floor() as usize).max(1);
            home.seen = (rows, 1);
            let max_top = shown.len().saturating_sub(rows) as f32;
            home.games_max_top = max_top;
            home.top = home.top.clamp(0.0, max_top);
            home.scroll_step_px = row_h;

            let list_clip = Rect::new(area.x, list.y, area.w, list.h);
            canvas.push_scroll_clip(list_clip.taller(crate::style::OPTION_GAP * u));
            let first = home.top.floor().max(0.0) as usize;
            let start = first.saturating_sub(2);
            let end = (first + rows + 4).min(shown.len());
            for (line, &at) in shown.iter().enumerate().take(end).skip(start) {
                let y = list.y + (line as f32 - home.top) * row_h - home.games_over.offset;
                let row = Rect::new(list.x, y, list.w, row_h - 6.0 * u);
                if row.y + row.h <= list.y - 16.0 * u || row.y >= list.y + list.h + 16.0 * u {
                    continue;
                }
                let group = home.groups[at].clone();
                let entry = home.entry(group.chosen()).clone();
                let active = line == home.chosen;
                canvas.rounded(row, 8.0 * u, if active { c.raised } else { c.panel });
                if active {
                    canvas.fill(
                        Rect::new(row.x, row.y + 6.0 * u, 3.0 * u, row.h - 12.0 * u),
                        c.accent,
                    );
                } else {
                    canvas.outline(row, 8.0 * u, 1.0, c.high.alpha(120));
                }
                let th = row.h - 10.0 * u;
                let thumb = Rect::new(row.x + 10.0 * u, row.y + 5.0 * u, th * 0.78, th);
                draw_mini_thumb(home, canvas, thumb, &entry, 5.0 * u, u);
                let play_r = Rect::new(
                    row.x + row.w - min_touch - 6.0 * u,
                    row.y + (row.h - min_touch) * 0.5,
                    min_touch,
                    min_touch,
                );
                canvas.rounded(play_r, 8.0 * u, c.accent);
                home.text.draw_centred(
                    canvas,
                    (play_r.x + play_r.w * 0.5, play_r.y + play_r.h * 0.5 + 5.0 * u),
                    ui::PLAY,
                    15.0 * u,
                    Face::Icons,
                    c.on_accent,
                );
                let tx = thumb.x + thumb.w + 10.0 * u;
                let tw = (play_r.x - tx - 8.0 * u).max(60.0 * u);
                let disp = home.display_name(&entry);
                let tfit = home.text.fit(&disp, 15.0 * u, Face::SerifBold, tw);
                home.text.draw(
                    canvas,
                    (tx, row.y + 23.0 * u),
                    &tfit,
                    15.0 * u,
                    Face::SerifBold,
                    c.text,
                );
                let sfit = home.text.fit(SYSTEMS[entry.system].label, 11.5 * u, Face::Regular, tw);
                home.text.draw(
                    canvas,
                    (tx, row.y + 42.0 * u),
                    &sfit,
                    11.5 * u,
                    Face::Regular,
                    c.dim,
                );

                let left_r =
                    Rect::new(row.x, row.y, (play_r.x - row.x - 4.0 * u).max(min_touch), row.h);
                push_clipped_hit(&mut home.hits, left_r, list, min_touch, Hit::Game(line));
                push_clipped_hit(&mut home.hits, play_r, list, min_touch, Hit::GamePlay(line));
            }
            let fade_h = 18.0 * u;
            let top_fade =
                fade_h * ((home.top * row_h + home.games_over.offset) / fade_h).clamp(0.0, 1.0);
            let bot_fade = fade_h
                * (((max_top - home.top) * row_h - home.games_over.offset) / fade_h)
                    .clamp(0.0, 1.0);
            crate::style::draw_scroll_edge_fade(
                canvas,
                list_clip,
                c.background,
                [0.0, top_fade, 0.0, bot_fade],
            );
            canvas.pop_clip();
        }
    }
}

fn draw_mobile_systems_sheet(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    fm: FrameMetrics,
    min_touch: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let safe = fm.safe;
    let u = fm.u;
    canvas.fill(Rect::new(0.0, 0.0, fm.size.0, fm.size.1), c.shade);
    home.hits.push((Rect::new(0.0, 0.0, fm.size.0, fm.size.1), Hit::MobileSystemsClose));

    let mw = (safe.w - 24.0 * u).min(420.0 * u);
    let mh = (safe.h * 0.72).min(520.0 * u);
    let modal = Rect::new(safe.x + (safe.w - mw) * 0.5, safe.y + (safe.h - mh) * 0.5, mw, mh);
    canvas.push_region(UiRegionKind::Modal, "folio_systems_sheet", "Systems", modal);
    crate::style::draw_surface(canvas, modal, &theme, u, c.panel, true);
    home.hits.push((modal, Hit::Outside));

    let hdr_h = min_touch + 10.0 * u;
    home.text.draw(
        canvas,
        (modal.x + 16.0 * u, modal.y + hdr_h * 0.5 + 6.0 * u),
        "Collections & Systems",
        18.0 * u,
        Face::SerifBold,
        c.text,
    );
    let close_r = Rect::new(
        modal.x + modal.w - min_touch - 8.0 * u,
        modal.y + (hdr_h - min_touch) * 0.5,
        min_touch,
        min_touch,
    );
    canvas.rounded(close_r, 8.0 * u, c.raised);
    home.text.draw_centred(
        canvas,
        (close_r.x + close_r.w * 0.5, close_r.y + close_r.h * 0.5 + 5.0 * u),
        ui::CLOSE,
        15.0 * u,
        Face::Icons,
        c.text,
    );
    home.hits.push((close_r, Hit::MobileSystemsClose));
    canvas.hairline_h(modal.x, modal.y + hdr_h, modal.w, c.high);

    let body = Rect::new(
        modal.x + 10.0 * u,
        modal.y + hdr_h + 8.0 * u,
        modal.w - 20.0 * u,
        (modal.h - hdr_h - 16.0 * u).max(min_touch),
    );
    let tabs = home.tabs();
    let row_h = min_touch + 4.0 * u;
    let total_h = tabs.len() as f32 * (row_h + 6.0 * u);
    home.systems_sheet_max = (total_h - body.h).max(0.0);
    home.systems_sheet_scroll = home.systems_sheet_scroll.clamp(0.0, home.systems_sheet_max);

    canvas.push_scroll_clip(body);
    let mut y = body.y - (home.systems_sheet_scroll + home.systems_sheet_over.offset);
    for (at, &kind) in tabs.iter().enumerate() {
        let r = Rect::new(body.x, y, body.w, row_h);
        let active = at == home.tab;
        if r.y >= body.y - 0.5 && r.y + r.h <= body.y + body.h + 0.5 {
            canvas.rounded(r, 8.0 * u, if active { c.raised } else { c.background });
            if active {
                canvas.fill(Rect::new(r.x, r.y + 6.0 * u, 3.0 * u, r.h - 12.0 * u), c.accent);
            }
            let (lbl, cnt, _, _) = tab_info(home, kind);
            let bl = r.y + r.h * 0.5 + 4.5 * u;
            home.text.draw(
                canvas,
                (r.x + 14.0 * u, bl),
                &lbl,
                14.0 * u,
                if active { Face::Bold } else { Face::Regular },
                c.text,
            );
            let cs = cnt.to_string();
            let cw = home.text.width(&cs, 12.0 * u, Face::Mono);
            home.text.draw(
                canvas,
                (r.x + r.w - cw - 12.0 * u, bl),
                &cs,
                12.0 * u,
                Face::Mono,
                if active { c.accent } else { c.dim },
            );
            push_clipped_hit(&mut home.hits, r, body, min_touch, Hit::MobileSystemPick(at));
        }
        y += row_h + 6.0 * u;
    }
    canvas.pop_clip();
}
