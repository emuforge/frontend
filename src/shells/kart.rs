//! **KART: Golden-Age Cartridge Rack & Arcade Cabinet OS** (matches `kart-hardware-os.html`).
//!
//! Spatial architecture:
//! - **Signature 4-Color Super Famicom / Arcade Racing Stripe** (`3px` across the top edge).
//! - **Top Illuminated Arcade Marquee Header (`52px`)**:
//!   - Left: cabinet brand emblem, `emuforge`, and `KART` pill badge.
//!   - Center: active collection marquee readout pill (LED dot, collection name, live count) +
//!     inline 4-view collector switcher (`RACK | MARQUEE | SPINES | CATALOG`, collapsing to a
//!     compact cycle button on narrow widths).
//!   - Right: tactile beveled `Search`, `Menu`, and `Settings` cabinet buttons + window controls.
//! - **Four Collector Views**:
//!   1. **Rack (`Layout::Tiles`, default)**: illuminated physical cartridge shelves on the left
//!      with beveled shelf ledges beneath every row of molded cartridges/covers, paired with a
//!      beveled Sony PVM CRT monitor and instruction booklet bay on the right.
//!   2. **Marquee (`Layout::Showcase`)**: backlit candy-cab hero lightbox (widescreen Hero art +
//!      transparent Logo when available, or dark arcade fallback with cartridge preview) above a
//!      scrollable horizontal cartridge caddy strip.
//!   3. **Spines (`Layout::List`)**: end-label cartridge spine wall (grip notches, console color
//!      bar, console plate, title/publisher, region, compatibility seal) paired with the PVM bay.
//!   4. **Catalog (`Layout::Compact`)**: selected-title dock above a full-width tabular ledger.
//! - **Bottom Physical Console Switch Deck (`54px`)**: `[LB]` bumper, horizontally scrollable
//!   console switches with top LED bars and live counts, and `[RB]` bumper.
//! - **Slim Arcade Instruction Footer (`30px`)**: keycap prompts and inline desktop toasts.
//! - **Handheld & Mobile Touch Mode ([`draw_mobile`])**:
//!   - Portrait: compact marquee header, horizontal console switch strip, 2-column illuminated
//!     shelves (or Marquee / Spines / Catalog), docked launch bar (`Ver` + `Play`), 4-tab bottom
//!     thumb dock, and tactile Systems sheet.
//!   - Landscape: compact vertical left console switch rail beside the multi-column library stage.

use forge_app::ui_inspect::UiRegionKind;

use crate::SYSTEMS;
use crate::cards;
use crate::draw::{Canvas, Face, Rect, Rgba};
use crate::home::{FocusZone, Hit, Home, KartNav, Layout, TabKind, bytes, short_system_code};
use crate::icons::ui;
use crate::mobile::FrameMetrics;
use crate::style::{draw_kart_stripe, is_light, kart_gold, kart_gold_ink};

use super::{
    console_bus_code, draw_art_or_no_art, draw_compat_seal, draw_csd_if_windowed,
    draw_empty_or_no_match, draw_keycap, draw_mini_thumb, draw_overlays, draw_prompt_footer,
    draw_search_results, draw_top_strips_after, push_clipped_hit, reserve_top_strips, tab_info,
};

/// KART-specific display label for each [`Layout`] slot.
#[must_use]
pub(crate) fn kart_view_label(layout: Layout) -> &'static str {
    use crate::i18n::t;
    match layout {
        Layout::Tiles => t("layouts.rack"),
        Layout::Showcase => t("layouts.cabinet"),
        Layout::List => t("layouts.shelf"),
        Layout::Compact => t("layouts.ticker"),
    }
}

/// Recessed dark well colour (`--bg-well`) adapted to KART Dark (charcoal-walnut) and Light (ivory).
#[inline]
fn well_bg(theme: &crate::theme::Theme) -> Rgba {
    let c = theme.colours;
    if is_light(c.background) { c.background.darken(0.08) } else { c.background.darken(0.28) }
}

/// Tactile beveled cabinet button (`cab-btn`) with optional focus ring.
#[allow(clippy::too_many_arguments)]
fn draw_cab_btn(
    canvas: &mut Canvas<'_>,
    text: &mut crate::draw::Text,
    rect: Rect,
    icon: Option<&str>,
    label: &str,
    active: bool,
    focused: bool,
    theme: &crate::theme::Theme,
    u: f32,
) {
    let c = theme.colours;
    let light = is_light(c.background);
    let r = 6.0 * u;
    let lip = 2.0 * u;
    let fill = if active { c.accent } else { c.raised };
    let fg = if active { c.on_accent } else { c.text };

    canvas.rounded(
        Rect::new(rect.x, rect.y + lip, rect.w, (rect.h - lip).max(8.0)),
        r,
        if active {
            c.accent.darken(0.32)
        } else if light {
            Rgba(45, 38, 28, 56)
        } else {
            Rgba(0, 0, 0, 145)
        },
    );
    let face = Rect::new(rect.x, rect.y, rect.w, (rect.h - lip * 0.5).max(8.0));
    canvas.rounded(face, r, fill);
    canvas.hairline_h(
        face.x + r,
        face.y + 1.0,
        (face.w - r * 2.0).max(0.0),
        if light { Rgba(255, 255, 255, 210) } else { Rgba(255, 250, 240, 26) },
    );
    if focused {
        crate::style::draw_focus_ring(canvas, rect, r, c.accent, theme, u);
    } else {
        canvas.outline(face, r, 1.0, if active { kart_gold(c.background) } else { c.high });
    }

    let sz = (rect.h * 0.38).clamp(10.5 * u, 12.5 * u);
    let by = face.y + face.h * 0.5 + sz * 0.36;
    if let Some(ic) = icon {
        let isz = (sz + 1.5 * u).min(face.h * 0.52);
        if label.is_empty() {
            let middle = (face.x + face.w * 0.5, face.y + face.h * 0.5);
            text.draw_icon(canvas, middle, ic, isz * 1.15, fg);
        } else {
            let iw = text.width(ic, isz, Face::Icons);
            let lw = text.width(label, sz, Face::Bold);
            let gap = 5.0 * u;
            let sx = face.x + ((face.w - (iw + gap + lw)) * 0.5).max(6.0 * u);
            let fit = text.fit(
                label,
                sz,
                Face::Bold,
                (face.x + face.w - (sx + iw + gap) - 5.0 * u).max(12.0),
            );
            text.draw(canvas, (sx, by), ic, isz, Face::Icons, fg);
            text.draw(canvas, (sx + iw + gap, by), &fit, sz, Face::Bold, fg);
        }
    } else {
        let fit = text.fit(label, sz, Face::Bold, (face.w - 10.0 * u).max(12.0));
        text.draw_centred(canvas, (face.x + face.w * 0.5, by), &fit, sz, Face::Bold, fg);
    }
}

/// Renders the complete KART desktop/handheld shell and returns the overlay bounding rect.
pub fn draw(home: &mut Home, canvas: &mut Canvas<'_>, u: f32) -> Rect {
    let size = canvas.size();
    home.kart_nav = KartNav::default();

    let stripe_h = (3.0 * u).max(3.0);
    let top_h = 52.0 * u;
    let deck_h = 54.0 * u;
    let foot_h = 30.0 * u;

    // 1. Signature 4-color Super Famicom / Arcade Racing Stripe.
    draw_kart_stripe(canvas, Rect::new(0.0, 0.0, size.0, stripe_h));

    // 2. Top Illuminated Arcade Marquee Header.
    let header = Rect::new(0.0, stripe_h, size.0, top_h);
    canvas.push_region(
        UiRegionKind::TopBar,
        "kart_marquee_header",
        "Arcade Marquee Header",
        header,
    );
    draw_marquee_header(home, canvas, header, u);

    // 3. Center Stage (with active scrape, search, and OSK strips reserved cleanly).
    let content_top = stripe_h + top_h;
    let bottom_chrome = deck_h + foot_h;
    let mut content =
        Rect::new(0.0, content_top, size.0, (size.1 - content_top - bottom_chrome).max(120.0 * u));
    let strips = reserve_top_strips(home, &mut content, u);

    if !draw_empty_or_no_match(home, canvas, content, u) {
        if home.search.keys.is_some() {
            draw_search_results(home, canvas, content, u);
        } else {
            match home.layout {
                Layout::Tiles => draw_kart_rack(home, canvas, content, u),
                Layout::Showcase => draw_kart_marquee(home, canvas, content, u),
                Layout::List => draw_kart_spines(home, canvas, content, u),
                Layout::Compact => draw_kart_catalog(home, canvas, content, u),
            }
        }
    }

    draw_top_strips_after(home, canvas, strips, u);

    // 4. Bottom Physical Console Switch Deck.
    let deck = Rect::new(0.0, size.1 - bottom_chrome, size.0, deck_h);
    canvas.push_region(UiRegionKind::Rail, "kart_console_deck", "Console Switch Deck", deck);
    draw_console_deck(home, canvas, deck, u);

    // 5. Slim Arcade Instruction Footer (also displays desktop toasts inline).
    let footer = Rect::new(0.0, size.1 - foot_h, size.0, foot_h);
    canvas.push_region(UiRegionKind::BottomBar, "kart_footer", "Instruction Strip", footer);
    let theme = home.theme;
    let toast = home.said.as_ref().map(|(s, _)| s.as_str());
    let (_, west_short, _) = home.west_action_label();
    draw_prompt_footer(
        canvas,
        &mut home.text,
        footer,
        &theme,
        &[
            ("A", crate::i18n::t("common.play")),
            ("X", west_short),
            ("Y", crate::i18n::t("common.search")),
            ("Tab", crate::i18n::t("common.view")),
            ("Start", crate::i18n::t("common.menu")),
            ("LB/RB", crate::i18n::t("common.systems")),
        ],
        Some(crate::i18n::t("home.right_click_actions")),
        toast,
        u,
    );

    Rect::new(0.0, content_top, size.0, (size.1 - content_top - foot_h).max(120.0 * u))
}

fn draw_marquee_header(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = is_light(c.background);
    let gold = kart_gold(c.background);
    let gold_ink = kart_gold_ink(c.background);

    // Illuminated marquee top cabinet gradient + bottom hairline + warm glow strip.
    canvas.fill_grad_v(bar, c.raised, c.panel);
    canvas.hairline_h(
        bar.x,
        bar.y + 1.0,
        bar.w,
        if light { Rgba(255, 255, 255, 200) } else { Rgba(255, 250, 240, 24) },
    );
    canvas.hairline_h(bar.x, bar.y + bar.h - 1.0, bar.w, c.high);
    canvas.fill_grad_h(
        Rect::new(bar.x + bar.w * 0.15, bar.y + bar.h - 2.0, bar.w * 0.70, 2.0),
        c.accent.alpha(140),
        gold.alpha(140),
    );
    home.hits.push((bar, Hit::TitleBarDrag));

    let cy = bar.y + bar.h * 0.5;
    let mut lx = bar.x + 14.0 * u;

    // Left Brand Emblem + `emuforge` + red `KART` pill.
    let emb_s = 30.0 * u;
    let emb_r = Rect::new(lx, cy - emb_s * 0.5, emb_s, emb_s);
    canvas.rounded(emb_r, 7.0 * u, well_bg(&theme));
    canvas.outline(emb_r, 7.0 * u, 1.0, c.high);
    if let Some(mark) = &home.logos.icon {
        canvas.image_contain(emb_r.inset(4.0 * u), mark, 1.0);
    } else {
        canvas.circle((emb_r.x + emb_s * 0.5, emb_r.y + emb_s * 0.5), 6.0 * u, c.accent);
    }
    lx += emb_s + 9.0 * u;

    let brand_w =
        home.text.draw(canvas, (lx, cy + 5.0 * u), "EMUFORGE", 14.5 * u, Face::Bold, c.text);
    lx += brand_w + 7.0 * u;

    let cart_r = Rect::new(lx, cy - 11.0 * u, 21.0 * u, 22.0 * u);
    crate::style::draw_shell_logo(
        canvas,
        &mut home.text,
        cart_r,
        crate::theme::UiStyle::Kart,
        c.accent,
        well_bg(&theme),
        c.text,
        u,
    );
    lx += cart_r.w + 5.0 * u;

    let pill_w = home.text.width("KART", 9.5 * u, Face::MonoBold) + 12.0 * u;
    let pill_h = 18.0 * u;
    let pill_r = Rect::new(lx, cy - pill_h * 0.5, pill_w, pill_h);
    canvas.rounded(
        Rect::new(pill_r.x, pill_r.y + 1.5 * u, pill_r.w, pill_r.h),
        3.0 * u,
        c.accent.darken(0.32),
    );
    canvas.rounded(pill_r, 3.0 * u, c.accent);
    home.text.draw_centred(
        canvas,
        (pill_r.x + pill_r.w * 0.5, pill_r.y + pill_h * 0.5 + 3.4 * u),
        "KART",
        9.5 * u,
        Face::MonoBold,
        c.on_accent,
    );
    lx = pill_r.x + pill_r.w + 14.0 * u;

    // Right Utility Controls + CSD (measured right-to-left, drawn cleanly).
    let mut right = draw_csd_if_windowed(home, canvas, bar, u);
    let btn_h = 32.0 * u;
    let btn_y = cy - btn_h * 0.5;
    let gap = 7.0 * u;
    let compact_tools = bar.w < 960.0 * u;

    // The room's games menu only switches the game: no quick menu or settings there.
    let show_set = !home.picker_hides(Hit::Settings);
    let show_menu = !home.picker_hides(Hit::StartMenu);
    let set_w = if compact_tools { btn_h } else { 80.0 * u };
    let set_r = Rect::new(right - set_w, btn_y, set_w, btn_h);
    if show_set {
        right = set_r.x - gap;
    }

    let menu_w = if compact_tools { btn_h } else { 76.0 * u };
    let menu_r = Rect::new(right - menu_w, btn_y, menu_w, btn_h);
    if show_menu {
        right = menu_r.x - gap;
    }

    let srch_w = if compact_tools { btn_h } else { 86.0 * u };
    let srch_r = Rect::new(right - srch_w, btn_y, srch_w, btn_h);
    right = crate::live_rooms::draw_light(home, canvas, srch_r.x - gap, cy, btn_h, u) - 7.0 * u;

    // Center: Optional Collection Marquee Readout + 4-View Collector Switcher.
    let avail = (right - lx).max(60.0 * u);
    let seg_w = 72.0 * u;
    let seg_gap = crate::style::OPTION_GAP * u;
    let sw_w = seg_w * 4.0 + seg_gap * 3.0 + 6.0 * u;
    let use_view_tabs = avail >= sw_w + 12.0 * u;

    let col_pill_w = (224.0 * u).min((avail - sw_w - 20.0 * u).max(0.0));
    let show_col_pill = use_view_tabs && col_pill_w >= 165.0 * u;

    let center_total = if show_col_pill {
        col_pill_w + 12.0 * u + sw_w
    } else if use_view_tabs {
        sw_w
    } else {
        112.0 * u
    };
    let mut cx = lx + ((avail - center_total) * 0.5).max(0.0);

    if show_col_pill {
        let cp_h = 30.0 * u;
        let cp = Rect::new(cx, cy - cp_h * 0.5, col_pill_w, cp_h);
        canvas.rounded(cp, 6.0 * u, well_bg(&theme));
        canvas.outline(cp, 6.0 * u, 1.0, c.high);
        canvas.circle((cp.x + 12.0 * u, cy), 3.8 * u, c.accent);

        let col_name = match home.tabs().get(home.tab).copied() {
            Some(TabKind::Favorites) => "FAVORITES".to_owned(),
            Some(TabKind::All) => "ALL GAMES".to_owned(),
            Some(TabKind::System(s)) => SYSTEMS[s].label.to_ascii_uppercase(),
            None => "LIBRARY".to_owned(),
        };
        let n_vis = home.visible().len();
        let cnt_lbl = if n_vis == 1 { "1 TITLE".to_owned() } else { format!("{n_vis} TITLES") };
        let cw = home.text.width(&cnt_lbl, 9.5 * u, Face::MonoBold);
        let name_room = (cp.w - cw - 34.0 * u).max(36.0 * u);
        let nfit = home.text.fit(&col_name, 11.5 * u, Face::Bold, name_room);
        home.text.draw(
            canvas,
            (cp.x + 22.0 * u, cy + 4.0 * u),
            &nfit,
            11.5 * u,
            Face::Bold,
            c.text,
        );
        home.text.draw(
            canvas,
            (cp.x + cp.w - cw - 10.0 * u, cy + 3.8 * u),
            &cnt_lbl,
            9.5 * u,
            Face::MonoBold,
            gold_ink,
        );
        cx = cp.x + cp.w + 12.0 * u;
    }

    if use_view_tabs {
        let sw_h = 32.0 * u;
        let sw_r = Rect::new(cx, cy - sw_h * 0.5, sw_w, sw_h);
        canvas.rounded(sw_r, 7.0 * u, well_bg(&theme));
        canvas.outline(sw_r, 7.0 * u, 1.0, c.high);
        let views = [
            ("RACK", Layout::Tiles),
            ("MARQUEE", Layout::Showcase),
            ("SPINES", Layout::List),
            ("CATALOG", Layout::Compact),
        ];
        let inner_h = sw_h - 6.0 * u;
        for (i, (lbl, layout)) in views.into_iter().enumerate() {
            let sr = Rect::new(
                sw_r.x + 3.0 * u + i as f32 * (seg_w + seg_gap),
                sw_r.y + 3.0 * u,
                seg_w,
                inner_h,
            );
            let active = home.layout == layout;
            let foc = home.focus == FocusZone::TopBar(i);
            if active {
                canvas.rounded(
                    Rect::new(sr.x, sr.y + 1.5 * u, sr.w, sr.h - 0.5 * u),
                    4.0 * u,
                    c.accent.darken(0.32),
                );
                canvas.rounded(sr, 4.0 * u, c.accent);
            } else if foc {
                canvas.rounded(sr, 4.0 * u, c.raised);
            }
            if foc {
                crate::style::draw_focus_ring(
                    canvas,
                    sr,
                    4.0 * u,
                    if active { gold } else { c.accent },
                    &theme,
                    u,
                );
            }
            home.text.draw_centred(
                canvas,
                (sr.x + sr.w * 0.5, sr.y + sr.h * 0.5 + 3.6 * u),
                lbl,
                9.8 * u,
                Face::MonoBold,
                if active {
                    c.on_accent
                } else if foc {
                    c.text
                } else {
                    c.dim
                },
            );
            home.hits.push((sr, Hit::SetLayout(layout)));
        }
        home.kart_nav.has_view_tabs = true;
        home.kart_nav.topbar_count = 7;
    } else {
        let vc_r = Rect::new(cx, btn_y, 112.0 * u, btn_h);
        let lbl = kart_view_label(home.layout);
        draw_cab_btn(
            canvas,
            &mut home.text,
            vc_r,
            Some(home.layout.icon()),
            lbl,
            false,
            home.focus == FocusZone::TopBar(0),
            &theme,
            u,
        );
        home.hits.push((vc_r, Hit::ViewCycle));
        home.kart_nav.has_view_tabs = false;
        home.kart_nav.topbar_count = 4;
    }

    // Draw right utility buttons in left-to-right focus order (Search, Menu, Settings).
    let base = if use_view_tabs { 4 } else { 1 };
    let srch_foc = home.focus == FocusZone::TopBar(base);
    draw_cab_btn(
        canvas,
        &mut home.text,
        srch_r,
        Some(ui::SEARCH),
        if compact_tools { "" } else { "Search" },
        home.search.open,
        srch_foc,
        &theme,
        u,
    );
    home.hits.push((srch_r, Hit::Search));

    if show_menu {
        let menu_foc = home.focus == FocusZone::TopBar(base + 1);
        draw_cab_btn(
            canvas,
            &mut home.text,
            menu_r,
            Some(ui::LIST),
            if compact_tools { "" } else { "Menu" },
            home.start_menu.is_some(),
            menu_foc,
            &theme,
            u,
        );
        home.hits.push((menu_r, Hit::StartMenu));
    }

    if show_set {
        let set_foc = home.focus == FocusZone::TopBar(base + 2);
        draw_cab_btn(
            canvas,
            &mut home.text,
            set_r,
            Some(ui::GEAR),
            if compact_tools { "" } else { "Setup" },
            false,
            set_foc,
            &theme,
            u,
        );
        home.hits.push((set_r, Hit::Settings));
    }
}

/// VIEW 1 (DEFAULT): **RACK** - Illuminated physical cartridge shelves + Sony PVM CRT monitor bay.
fn draw_kart_rack(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = is_light(c.background);
    let gold = kart_gold(c.background);

    let show_bay = area.w >= 760.0 * u;
    let bay_w = if show_bay { (area.w * 0.37).clamp(320.0 * u, 430.0 * u) } else { 0.0 };
    let shelves_r = Rect::new(area.x, area.y, (area.w - bay_w).max(200.0 * u), area.h);
    canvas.push_region(UiRegionKind::Library, "kart_rack", "Cartridge Shelves", shelves_r);

    let shown = home.visible();
    let pad_x = 18.0 * u;
    let pad_y = 12.0 * u;
    let inner = Rect::new(
        shelves_r.x + pad_x,
        shelves_r.y + pad_y,
        (shelves_r.w - pad_x * 2.0).max(160.0 * u),
        (shelves_r.h - pad_y * 2.0).max(120.0 * u),
    );

    let cols: usize = if inner.w >= 580.0 * u {
        4
    } else if inner.w >= 390.0 * u {
        3
    } else {
        2
    };
    let col_gap = 14.0 * u;
    let shelf_pad_x = 12.0 * u;
    let row_inner_w = (inner.w - shelf_pad_x * 2.0).max(120.0 * u);
    let card_w = ((row_inner_w - col_gap * (cols - 1) as f32) / cols as f32).max(74.0 * u);
    let art_h = (card_w * 1.24).clamp(112.0 * u, 184.0 * u);
    let cap_h = 34.0 * u;
    let ledge_h = 12.0 * u;
    let tier_gap = 14.0 * u;
    let tier_h = 10.0 * u + art_h + 5.0 * u + cap_h + 6.0 * u + ledge_h + tier_gap;

    let rows_fit = ((inner.h + tier_gap) / tier_h).floor().max(1.0) as usize;
    let total_rows = shown.len().div_ceil(cols);
    home.seen = (rows_fit, cols);
    let max_top = total_rows.saturating_sub(rows_fit) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = tier_h;

    canvas.push_scroll_clip(shelves_r);
    let first_row = home.top.floor().max(0.0) as usize;
    let start_row = first_row.saturating_sub(2);
    let end_row = (first_row + rows_fit + 4).min(total_rows);

    for row_i in start_row..end_row {
        let ty = inner.y + (row_i as f32 - home.top) * tier_h - home.games_over.offset;
        let row_start = row_i * cols;
        let row_end = (row_start + cols).min(shown.len());
        let row_count = row_end - row_start;

        // Illuminated shelf backdrop glow behind the row of cartridges.
        let bay_top = ty;
        let bay_h = 10.0 * u + art_h + 5.0 * u + cap_h + 6.0 * u;
        let bay_rect = Rect::new(inner.x, bay_top, inner.w, bay_h);
        let glow_top = if light { Rgba(255, 255, 255, 95) } else { Rgba(244, 185, 56, 18) };
        canvas.rounded_grad_v(bay_rect, 7.0 * u, glow_top, glow_top.alpha(0));

        // Cartridges standing on the shelf.
        let card_top = bay_top + 10.0 * u;
        for col_i in 0..row_count {
            let pos = row_start + col_i;
            let cx = inner.x + shelf_pad_x + col_i as f32 * (card_w + col_gap);
            let active = pos == home.chosen;
            let focused = active && matches!(home.focus, FocusZone::Games);
            let lift = if active { 6.0 * u } else { 0.0 };
            let card_r = Rect::new(cx, card_top - lift, card_w, art_h + 5.0 * u + cap_h);
            draw_shelf_cartridge(
                home,
                canvas,
                card_r,
                art_h,
                cap_h,
                shown[pos],
                pos,
                active,
                focused,
                shelves_r,
                24.0 * u,
                u,
            );
        }

        // Physical beveled shelf ledge under every row!
        let ledge_r = Rect::new(inner.x, bay_top + bay_h, inner.w, ledge_h);
        draw_shelf_ledge(canvas, ledge_r, light, gold, &theme, u);
    }
    canvas.pop_clip();

    // Right Pane: Beveled Sony PVM CRT Monitor & Instruction Booklet Bay.
    if show_bay {
        let bay_r = Rect::new(shelves_r.x + shelves_r.w, area.y, bay_w, area.h);
        canvas.hairline_v(bay_r.x, bay_r.y, bay_r.h, c.high);
        draw_pvm_bay(home, canvas, bay_r, u);
    }
}

/// Draws a physical beveled shelf ledge underneath a row of cartridges.
fn draw_shelf_ledge(
    canvas: &mut Canvas<'_>,
    ledge: Rect,
    light: bool,
    gold: Rgba,
    theme: &crate::theme::Theme,
    u: f32,
) {
    let c = theme.colours;
    let top_col = if light { Rgba::hex(0xffffff) } else { Rgba::hex(0x342c3c) };
    let face_col = if light { Rgba::hex(0xd8d0bc) } else { Rgba::hex(0x231d2b) };
    let shadow_col = if light { Rgba(45, 38, 28, 52) } else { Rgba(4, 2, 8, 165) };
    // Soft cast shadow under the ledge.
    canvas.rounded(
        Rect::new(
            ledge.x + 3.0 * u,
            ledge.y + ledge.h - 2.0 * u,
            (ledge.w - 6.0 * u).max(8.0),
            6.0 * u,
        ),
        3.0 * u,
        shadow_col,
    );
    // Main beveled shelf bar.
    canvas.rounded_grad_v(ledge, 4.0 * u, top_col, face_col);
    canvas.hairline_h(
        ledge.x + 4.0 * u,
        ledge.y + 1.0,
        (ledge.w - 8.0 * u).max(0.0),
        if light { Rgba(255, 255, 255, 225) } else { Rgba(255, 250, 240, 38) },
    );
    // Subtle gold shelf trim along the front lip.
    canvas.fill(
        Rect::new(ledge.x + ledge.w * 0.14, ledge.y + 3.0 * u, ledge.w * 0.72, 1.5),
        gold.alpha(if light { 55 } else { 64 }),
    );
    canvas.hairline_h(
        ledge.x + 2.0 * u,
        ledge.y + ledge.h - 1.0,
        (ledge.w - 4.0 * u).max(0.0),
        c.high.alpha(110),
    );
}

/// Draws a single physical game cartridge standing on a KART shelf tier (used in desktop & mobile Rack).
#[allow(clippy::too_many_arguments)]
fn draw_shelf_cartridge(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    rect: Rect,
    art_h: f32,
    cap_h: f32,
    group_at: usize,
    pos: usize,
    active: bool,
    focused: bool,
    clip_bounds: Rect,
    min_hit: f32,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let gold = kart_gold(c.background);
    let group = home.groups[group_at].clone();
    let entry = home.entry(group.chosen()).clone();
    let display = home.display_name(&entry);
    let (facts, box_img) = home.facts_of(&entry);
    let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
    let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
    let sys = &SYSTEMS[entry.system];
    let sys_col = c.system(entry.system);
    let sub = entry.subsystem();
    let sys_code = sub.short;
    let is_fav = home.is_group_favorite(&group);

    let media = Rect::new(rect.x, rect.y, rect.w, art_h);
    let r = 6.0 * u;

    // Ground shadow under cart standing on ledge.
    canvas.rounded(
        Rect::new(media.x + 2.0 * u, media.y + 4.0 * u, media.w - 4.0 * u, media.h),
        r,
        Rgba(0, 0, 0, if active { 145 } else { 95 }),
    );
    draw_art_or_no_art(
        canvas,
        &mut home.text,
        &home.anim,
        media,
        r,
        box_img.as_deref(),
        &display,
        sys.label,
        sys_code,
        year,
        home.logos.systems[entry.system].as_ref(),
        sys_col,
        well_bg(&theme),
        2.0 * u,
        &theme,
        u,
        false,
    );

    // Corner system code plate (top-left of cart).
    let badge_h = 15.0 * u;
    let bw = (home.text.width(sys_code, 8.2 * u, Face::MonoBold) + 12.0 * u).min(media.w * 0.52);
    let br = Rect::new(media.x + 5.0 * u, media.y + 5.0 * u, bw, badge_h);
    canvas.rounded(br, 3.0 * u, Rgba(12, 10, 15, 218));
    canvas.fill(Rect::new(br.x, br.y, 2.5 * u, br.h), sys_col);
    let bfit = home.text.fit(sys_code, 8.2 * u, Face::MonoBold, (br.w - 7.0 * u).max(10.0));
    home.text.draw(
        canvas,
        (br.x + 5.5 * u, br.y + badge_h * 0.5 + 2.8 * u),
        &bfit,
        8.2 * u,
        Face::MonoBold,
        Rgba::hex(0xfffaf0),
    );

    // Favorite gold star chip (top-right).
    if is_fav {
        let sc = (media.x + media.w - 13.0 * u, media.y + 13.0 * u);
        canvas.circle(sc, 9.0 * u, Rgba(12, 10, 15, 205));
        home.text.draw_centred(
            canvas,
            (sc.0, sc.1 + 3.6 * u),
            ui::STAR,
            10.0 * u,
            Face::Icons,
            Rgba::hex(0xf4b938),
        );
    }

    // Compatibility seal indicator dot (bottom-right).
    if let Some(st) = stage {
        let dot_c = (media.x + media.w - 10.0 * u, media.y + media.h - 10.0 * u);
        canvas.circle(dot_c, 5.5 * u, Rgba::hex(0x0b090e));
        canvas.circle(dot_c, 4.0 * u, c.stages[st.at()]);
    }
    let ver_count = home.groups[group_at].versions.len();
    crate::shells::draw_versions_badge(canvas, &mut home.text, media, ver_count, false, &theme, u);

    // Selection / focus double trim on cartridge media.
    if focused {
        crate::style::draw_focus_ring(canvas, media, r, c.accent, &theme, u);
    } else if active {
        canvas.outline(media, r, 2.0 * u, gold);
    } else {
        canvas.outline(media, r, 1.0, c.high);
    }

    // Caption plate underneath cartridge (`title` + `year · region/core`).
    let cap = Rect::new(rect.x, media.y + media.h + 5.0 * u, rect.w, cap_h);
    let cap_bg = if active { c.accent } else { c.panel };
    let cap_fg = if active { c.on_accent } else { c.text };
    let cap_sub = if active { c.on_accent.alpha(225) } else { c.dim };
    canvas.rounded(cap, 4.0 * u, cap_bg);
    canvas.outline(cap, 4.0 * u, 1.0, if active { gold } else { c.high.alpha(140) });

    let t_y = cap.y + 14.0 * u;
    let tfit = home.text.fit(&display, 11.0 * u, Face::Bold, (cap.w - 10.0 * u).max(20.0));
    home.text.draw_centred(canvas, (cap.x + cap.w * 0.5, t_y), &tfit, 11.0 * u, Face::Bold, cap_fg);
    let s_y = cap.y + 27.5 * u;
    let tag = entry.tags();
    let sub = match (year, tag.is_empty()) {
        (Some(yr), false) => format!("{yr} · {tag}"),
        (Some(yr), true) => format!("{yr} · {sys_code}"),
        (None, false) => tag,
        (None, true) => sys.label.to_owned(),
    };
    let sfit = home.text.fit(&sub, 8.8 * u, Face::Mono, (cap.w - 10.0 * u).max(20.0));
    home.text.draw_centred(canvas, (cap.x + cap.w * 0.5, s_y), &sfit, 8.8 * u, Face::Mono, cap_sub);

    push_clipped_hit(&mut home.hits, rect, clip_bounds, min_hit, Hit::Game(pos));
}

/// Shared Right Pane: **Beveled Sony PVM CRT Monitor + Tactile Action Row + Instruction Booklet**.
fn draw_pvm_bay(home: &mut Home, canvas: &mut Canvas<'_>, bay: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = is_light(c.background);
    let gold_ink = kart_gold_ink(c.background);

    canvas.push_region(UiRegionKind::Details, "kart_pvm_bay", "CRT Monitor & Details", bay);
    canvas.fill_grad_v(bay, c.panel, c.background);

    let Some(group) = home.chosen_group().cloned() else { return };
    let game = home.entry(group.chosen()).clone();
    let display = home.display_name(&game);
    let (facts, _) = home.facts_of(&game);
    let (hero_img, logo_img, box_img, _) = home.artwork_of(&game);
    let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
    let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
    let sys = &SYSTEMS[game.system];
    let sys_col = c.system(game.system);
    let sub = game.subsystem();
    let fmt = game.file_format();
    let sys_code = sub.short;
    let core_name = crate::games::player_for(game.system, &game.path).name().to_owned();
    let is_fav = home.is_group_favorite(&group);

    let inner = bay.inset(14.0 * u);
    let mut y = inner.y;

    // 1. Beveled Sony PVM Monitor Shell (`pvm-monitor` -> dark recessed `pvm-screen-well` + chin).
    let pvm_bezel = if light { Rgba::hex(0xcfc7b4) } else { Rgba::hex(0x18151d) };
    let pvm_inner = Rgba::hex(0x0b090f);
    let well_h = (inner.h * 0.36).clamp(164.0 * u, 212.0 * u);
    let chin_h = 24.0 * u;
    let pvm_r = Rect::new(inner.x, y, inner.w, well_h + chin_h + 18.0 * u);
    canvas.rounded(pvm_r, 11.0 * u, pvm_bezel);
    canvas.outline(pvm_r, 11.0 * u, 1.0, c.high);
    canvas.hairline_h(
        pvm_r.x + 11.0 * u,
        pvm_r.y + 1.0,
        (pvm_r.w - 22.0 * u).max(0.0),
        if light { Rgba(255, 255, 255, 210) } else { Rgba(255, 250, 240, 28) },
    );

    let well = Rect::new(pvm_r.x + 9.0 * u, pvm_r.y + 9.0 * u, pvm_r.w - 18.0 * u, well_h);
    canvas.rounded(well, 8.0 * u, pvm_inner);
    if crate::style::draw_blended_hero(
        canvas,
        well.inset(crate::draw::UNDER_SHADES),
        8.0 * u - crate::draw::UNDER_SHADES,
        hero_img.as_deref(),
        home.anim.prev_hero.as_deref(),
        &home.anim,
        0.42,
        [0.0; 4],
    ) {
        canvas.rounded_grad_h(well, 8.0 * u, Rgba(11, 9, 15, 206), Rgba(11, 9, 15, 162));
    }
    canvas.outline(well, 8.0 * u, 2.0, Rgba(0, 0, 0, 195));
    // Subtle CRT phosphor scanlines inside screen well.
    canvas.push_scroll_clip(well);
    let mut scan_y = well.y + 2.0;
    while scan_y < well.y + well.h {
        canvas.fill(Rect::new(well.x, scan_y, well.w, 1.0), Rgba(255, 255, 255, 6));
        scan_y += 3.0 * u.max(1.0);
    }

    // Cover art on left of CRT screen well + crisp cream specs on right.
    let wi = well.inset(10.0 * u);
    let art_h = wi.h;
    let art_w = (art_h * 0.74).min(wi.w * 0.42);
    let art_r = Rect::new(wi.x, wi.y, art_w, art_h);
    draw_art_or_no_art(
        canvas,
        &mut home.text,
        &home.anim,
        art_r,
        5.0 * u,
        box_img.as_deref(),
        &display,
        sys.label,
        sys_code,
        year,
        home.logos.systems[game.system].as_ref(),
        sys_col,
        Rgba::hex(0x14111a),
        2.0 * u,
        &theme,
        u,
        false,
    );

    let sx = art_r.x + art_r.w + 12.0 * u;
    let sw = (wi.x + wi.w - sx).max(80.0 * u);
    let mut sy_top = wi.y;
    if sw >= 140.0 * u
        && wi.h >= 120.0 * u
        && let Some(wm) = crate::style::emulator_wordmark_by_folder(sys.folder)
    {
        let wm_h = 18.0 * u;
        let drawn = crate::style::draw_wordmark_badge(
            canvas,
            &wm,
            sx,
            sy_top,
            wm_h,
            (sw * 0.65).min(78.0 * u),
        );
        if drawn > 0.0 {
            let sys_line = year
                .map(|yr| format!("{} · {fmt} · {yr}", sub.label.to_ascii_uppercase()))
                .unwrap_or_else(|| format!("{} · {fmt}", sub.label.to_ascii_uppercase()));
            let rem_w = (sw - drawn - 7.0 * u).max(0.0);
            if rem_w >= 44.0 * u {
                let sys_fit = home.text.fit(&sys_line, 9.5 * u, Face::MonoBold, rem_w);
                home.text.draw(
                    canvas,
                    (sx + drawn + 7.0 * u, sy_top + 12.5 * u),
                    &sys_fit,
                    9.5 * u,
                    Face::MonoBold,
                    Rgba::hex(0xf4b938),
                );
            }
            sy_top += wm_h + 6.0 * u;
        }
    }
    if sy_top == wi.y {
        let sys_line = year
            .map(|yr| format!("{} · {fmt} · {yr}", sub.label.to_ascii_uppercase()))
            .unwrap_or_else(|| format!("{} · {fmt}", sub.label.to_ascii_uppercase()));
        let sys_fit = home.text.fit(&sys_line, 9.5 * u, Face::MonoBold, sw);
        home.text.draw(
            canvas,
            (sx, wi.y + 11.0 * u),
            &sys_fit,
            9.5 * u,
            Face::MonoBold,
            Rgba::hex(0xf4b938),
        );
        sy_top += 16.0 * u;
    }

    let mut ty = sy_top + 16.0 * u;
    if logo_img.is_some()
        || (canvas.is_gpu()
            && home.anim.prev_logo.is_some()
            && home.anim.hero_out_alpha(true) > 0.01)
    {
        let lh = 34.0 * u;
        let _ = crate::style::draw_fade_logo(
            canvas,
            Rect::new(sx, sy_top + 2.0 * u, sw, lh),
            logo_img.as_deref(),
            home.anim.prev_logo.as_deref(),
            &home.anim,
            1.0,
        );
        ty = sy_top + lh + 16.0 * u;
    } else {
        let title_lines = home.text.wrap(&display, 16.5 * u, Face::Bold, sw, 2);
        for line in title_lines {
            home.text.draw(canvas, (sx, ty), &line, 16.5 * u, Face::Bold, Rgba::hex(0xfffaf0));
            ty += 20.0 * u;
        }
    }

    let dev_pub = facts
        .as_ref()
        .and_then(|f| f.developer.as_ref().or(f.publisher.as_ref()))
        .map(|d| d.value.as_str())
        .or_else(|| game.title.filter(|t| !t.publisher.is_empty()).map(|t| t.publisher))
        .unwrap_or(sys.label);
    let dfit = home.text.fit(dev_pub, 10.8 * u, Face::Regular, sw);
    home.text.draw(canvas, (sx, ty + 2.0 * u), &dfit, 10.8 * u, Face::Regular, Rgba::hex(0xc8bfb0));
    ty += 18.0 * u;

    // Compatibility Seal pill inside dark CRT screen well (always crisp dark-mode contrast).
    if let Some(st) = stage
        && ty + 20.0 * u <= wi.y + wi.h - 24.0 * u
    {
        let scol = c.stages[st.at()];
        let slbl = st.words().to_ascii_uppercase();
        let pill_w = (home.text.width(&slbl, 9.2 * u, Face::MonoBold) + 22.0 * u).min(sw);
        let sr = Rect::new(sx, ty, pill_w, 19.0 * u);
        canvas.rounded(sr, 9.5 * u, scol.alpha(42));
        canvas.outline(sr, 9.5 * u, 1.2, scol);
        canvas.circle((sr.x + 8.5 * u, sr.y + sr.h * 0.5), 3.0 * u, scol.lighten(0.25));
        let sfit = home.text.fit(&slbl, 9.2 * u, Face::MonoBold, (sr.w - 18.0 * u).max(12.0));
        home.text.draw(
            canvas,
            (sr.x + 15.0 * u, sr.y + sr.h * 0.5 + 3.2 * u),
            &sfit,
            9.2 * u,
            Face::MonoBold,
            Rgba::hex(0xfffaf0),
        );
        ty += 25.0 * u;
    }

    // Crisp dark chips at bottom of CRT screen well (Region, Core, Size).
    let chip_y = (wi.y + wi.h - 19.0 * u).max(ty);
    if chip_y + 18.0 * u <= wi.y + wi.h + 2.0 {
        let mut cx = sx;
        let reg = game.tags();
        let chips = [
            if reg.is_empty() { sys_code.to_owned() } else { reg },
            core_name.to_ascii_uppercase(),
        ];
        for ch in chips {
            let cw = home.text.width(&ch, 8.8 * u, Face::MonoBold) + 12.0 * u;
            if cx + cw > sx + sw {
                break;
            }
            let cr = Rect::new(cx, chip_y, cw, 18.0 * u);
            canvas.rounded(cr, 3.0 * u, Rgba(255, 250, 240, 22));
            canvas.outline(cr, 3.0 * u, 1.0, Rgba(255, 250, 240, 48));
            home.text.draw_centred(
                canvas,
                (cr.x + cr.w * 0.5, cr.y + 12.2 * u),
                &ch,
                8.8 * u,
                Face::MonoBold,
                Rgba::hex(0xe8e0d0),
            );
            cx += cw + 5.0 * u;
        }
    }
    canvas.pop_clip();

    // PVM Chin: green power LED + real bus/core code + 3 tactile rotary knobs.
    let chin_cy = well.y + well.h + chin_h * 0.5 + 4.0 * u;
    canvas.circle((well.x + 6.0 * u, chin_cy), 3.4 * u, Rgba::hex(0x22b573));
    let chin_lbl =
        format!("{} // {}", console_bus_code(sys.folder), core_name.to_ascii_uppercase());
    let chin_fit = home.text.fit(&chin_lbl, 8.8 * u, Face::MonoBold, (well.w - 64.0 * u).max(40.0));
    home.text.draw(
        canvas,
        (well.x + 15.0 * u, chin_cy + 3.0 * u),
        &chin_fit,
        8.8 * u,
        Face::MonoBold,
        c.dim,
    );
    for k in 0..3 {
        let kx = well.x + well.w - 8.0 * u - k as f32 * 14.0 * u;
        canvas.circle((kx, chin_cy), 4.8 * u, well_bg(&theme));
        canvas.outline(
            Rect::new(kx - 4.8 * u, chin_cy - 4.8 * u, 9.6 * u, 9.6 * u),
            4.8 * u,
            1.0,
            c.high,
        );
    }

    y = pvm_r.y + pvm_r.h + 10.0 * u;

    // 2. Tactile Action Row: [Play] (Details 0), [Stream] [Co-op] (when streaming), [Versions] (Details 1), [★] (Details 2).
    let act_h = 38.0 * u;
    let gap = 7.0 * u;
    let show_fav = !home.picker_hides(Hit::DetailFavorite);
    let (fav_w, fav_gap) = if show_fav { (40.0 * u, gap) } else { (0.0, 0.0) };
    let ver_w = (108.0 * u).min((inner.w - fav_w - gap - fav_gap) * 0.42);
    let play_w = (inner.w - ver_w - fav_w - gap - fav_gap).max(80.0 * u);

    let (primary_hit, primary_lbl) = home.primary_launch();
    let extra_btns = home.extra_launch_buttons();
    if !extra_btns.is_empty() {
        let n = (1 + extra_btns.len()) as f32;
        let each_w = ((inner.w - gap * (n - 1.0)) / n).max(60.0 * u);
        let p_r = Rect::new(inner.x, y, each_w, act_h);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            p_r,
            Some(ui::PLAY),
            primary_lbl,
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((p_r, primary_hit));
        let mut bx = p_r.x + each_w + gap;
        for (i, (lbl, hit, slot)) in extra_btns.iter().enumerate() {
            let w = if i + 1 == extra_btns.len() {
                (inner.x + inner.w - bx).max(60.0 * u)
            } else {
                each_w
            };
            let br = Rect::new(bx, y, w, act_h);
            crate::style::draw_button(
                canvas,
                &mut home.text,
                br,
                None,
                lbl,
                false,
                home.focus == FocusZone::Launch(*slot),
                &crate::style::launch_theme(&theme),
                u,
            );
            home.hits.push((br, *hit));
            bx += w + gap;
        }
        y += act_h + gap;
        let ver_r = Rect::new(inner.x, y, (inner.w - fav_w - fav_gap).max(80.0 * u), act_h * 0.88);
        let (ver_lbl, _, _) = home.west_action_label();
        crate::style::draw_button(
            canvas,
            &mut home.text,
            ver_r,
            None,
            &ver_lbl,
            false,
            home.focus == FocusZone::Details(1),
            &theme,
            u,
        );
        home.hits.push((ver_r, Hit::Versions));
        if show_fav {
            let fav_r = Rect::new(ver_r.x + ver_r.w + gap, y, fav_w, act_h * 0.88);
            draw_cab_btn(
                canvas,
                &mut home.text,
                fav_r,
                Some(ui::STAR),
                "",
                is_fav,
                home.focus == FocusZone::Details(2),
                &theme,
                u,
            );
            home.hits.push((fav_r, Hit::DetailFavorite));
        }
    } else {
        let play_r = Rect::new(inner.x, y, play_w, act_h);
        let play_lbl = if home.picker_open() {
            crate::i18n::t("room.change_game")
        } else {
            crate::i18n::t("common.play")
        };
        crate::style::draw_button(
            canvas,
            &mut home.text,
            play_r,
            Some(ui::PLAY),
            play_lbl,
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((play_r, Hit::DetailPlay));

        let ver_r = Rect::new(play_r.x + play_r.w + gap, y, ver_w, act_h);
        let (_, ver_short, _) = home.west_action_label();
        let ver_lbl = if group.versions.len() > 1 {
            format!("Ver ({})", group.versions.len())
        } else {
            ver_short.to_owned()
        };
        crate::style::draw_button(
            canvas,
            &mut home.text,
            ver_r,
            None,
            &ver_lbl,
            false,
            home.focus == FocusZone::Details(1),
            &theme,
            u,
        );
        home.hits.push((ver_r, Hit::Versions));

        if show_fav {
            let fav_r = Rect::new(ver_r.x + ver_r.w + gap, y, fav_w, act_h);
            draw_cab_btn(
                canvas,
                &mut home.text,
                fav_r,
                Some(ui::STAR),
                "",
                is_fav,
                home.focus == FocusZone::Details(2),
                &theme,
                u,
            );
            home.hits.push((fav_r, Hit::DetailFavorite));
        }
    }

    home.kart_nav.has_details = true;
    home.kart_nav.details_right = true;
    home.kart_nav.details_max = 2;
    home.kart_nav.details_two_rows = false;

    y += act_h + 10.0 * u;

    // 3. Instruction Booklet / Details Card (fills remaining vertical bay cleanly).
    let rem_h = inner.y + inner.h - y;
    if rem_h >= 124.0 * u {
        let card = Rect::new(inner.x, y, inner.w, rem_h);
        crate::style::draw_surface(canvas, card, &theme, u, c.raised, false);
        let ci = card.inset(11.0 * u);
        let mut cy = ci.y;

        // Booklet Header: `DETAILS` + console bus code tag.
        let details_upper = crate::i18n::t("common.details").to_uppercase();
        home.text.draw(
            canvas,
            (ci.x, cy + 10.0 * u),
            &details_upper,
            9.5 * u,
            Face::MonoBold,
            gold_ink,
        );
        let bus = console_bus_code(sys.folder);
        let bw = home.text.width(bus, 8.8 * u, Face::MonoBold) + 12.0 * u;
        let br = Rect::new(ci.x + ci.w - bw, cy - 2.0 * u, bw, 17.0 * u);
        canvas.rounded(br, 4.0 * u, well_bg(&theme));
        canvas.outline(br, 4.0 * u, 1.0, c.high.alpha(160));
        home.text.draw_centred(
            canvas,
            (br.x + br.w * 0.5, cy + 10.0 * u),
            bus,
            8.8 * u,
            Face::MonoBold,
            c.dim,
        );
        cy += 19.0 * u;
        canvas.hairline_h(ci.x, cy, ci.w, c.high);
        cy += 9.0 * u;

        // Reserve bottom row for Scrape / Re-search / Edit tool buttons (Details 3..=5).
        let tool_h = 28.0 * u;
        let tool_y = ci.y + ci.h - tool_h;
        let tools: Vec<(usize, &str, Hit)> = [
            (crate::i18n::t("home.info.scrape"), Hit::DetailScrape),
            (crate::i18n::t("home.info.research"), Hit::DetailResearch),
            (crate::i18n::t("common.edit"), Hit::DetailEdit),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (lbl, hit))| (i, lbl, hit))
        .filter(|&(_, _, hit)| !home.picker_hides(hit))
        .collect();
        let show_tools = tool_y > cy + 44.0 * u && !tools.is_empty();
        let facts_h = 74.0 * u;
        let facts_top = (if show_tools { tool_y - 10.0 * u } else { ci.y + ci.h }) - facts_h;

        // Synopsis blurb above 2x2 facts grid when vertical space allows.
        let blurb_h = facts_top - cy - 6.0 * u;
        if blurb_h >= 28.0 * u {
            if let Some(f) = &facts {
                let _ = cards::description(
                    canvas,
                    &mut home.text,
                    (ci.x, cy + 10.0 * u),
                    (ci.w, cy + blurb_h),
                    f,
                    &theme,
                    u,
                );
            } else {
                let msg = home.text.fit(
                    crate::i18n::t("home.shell.no_metadata_hint"),
                    11.2 * u,
                    Face::Regular,
                    ci.w,
                );
                home.text.draw(canvas, (ci.x, cy + 12.0 * u), &msg, 11.2 * u, Face::Regular, c.dim);
            }
        }

        // 2x2 Fact Cells (Genre, Versions/Region, Core, ROM Size).
        if facts_top >= cy {
            let fgap = 6.0 * u;
            let fw = (ci.w - fgap) * 0.5;
            let fh = (facts_h - fgap) * 0.5;
            let genre = facts
                .as_ref()
                .and_then(|f| f.genres.as_ref())
                .map(|g| g.value.join(", "))
                .unwrap_or_else(|| "-".into());
            let ver_info = if group.versions.len() > 1 {
                format!(
                    "{} ROMs · {}",
                    group.versions.len(),
                    if game.tags().is_empty() { sys_code.to_owned() } else { game.tags() }
                )
            } else if !game.tags().is_empty() {
                game.tags()
            } else {
                sys_code.to_owned()
            };
            let cells = [
                ("GENRE", genre),
                ("DUMP / VER", ver_info),
                ("CORE", core_name),
                ("ROM SIZE", bytes(game.size)),
            ];
            for (idx, (k, v)) in cells.into_iter().enumerate() {
                let fx = ci.x + (idx % 2) as f32 * (fw + fgap);
                let fy = facts_top + (idx / 2) as f32 * (fh + fgap);
                let fr = Rect::new(fx, fy, fw, fh);
                canvas.rounded(fr, 5.0 * u, well_bg(&theme));
                canvas.outline(fr, 5.0 * u, 1.0, c.high.alpha(120));
                home.text.draw(
                    canvas,
                    (fr.x + 7.0 * u, fr.y + 12.0 * u),
                    k,
                    8.2 * u,
                    Face::MonoBold,
                    c.dim,
                );
                let vfit = home.text.fit(&v, 10.5 * u, Face::MonoBold, (fr.w - 14.0 * u).max(20.0));
                home.text.draw(
                    canvas,
                    (fr.x + 7.0 * u, fr.y + 26.5 * u),
                    &vfit,
                    10.5 * u,
                    Face::MonoBold,
                    c.text,
                );
            }
        }

        if show_tools {
            let tgap = 6.0 * u;
            let n = tools.len() as f32;
            let tw = (ci.w - tgap * (n - 1.0)) / n;
            for (k, (i, lbl, hit)) in tools.into_iter().enumerate() {
                let tr = Rect::new(ci.x + k as f32 * (tw + tgap), tool_y, tw, tool_h);
                draw_cab_btn(
                    canvas,
                    &mut home.text,
                    tr,
                    None,
                    lbl,
                    false,
                    home.focus == FocusZone::Details(3 + i),
                    &theme,
                    u,
                );
                home.hits.push((tr, hit));
            }
            home.kart_nav.details_max = 5;
            home.kart_nav.details_two_rows = true;
        }
    }
}

/// VIEW 2: **MARQUEE** - Backlit Candy-Cab Hero Lightbox + Horizontal Cartridge Caddy Strip.
fn draw_kart_marquee(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let gold = kart_gold(c.background);

    let pad_x = 18.0 * u;
    let pad_y = 12.0 * u;
    let caddy_h = (area.h * 0.36).clamp(166.0 * u, 212.0 * u);
    let lightbox = Rect::new(
        area.x + pad_x,
        area.y + pad_y,
        (area.w - pad_x * 2.0).max(200.0 * u),
        (area.h - caddy_h - pad_y * 2.0 - 10.0 * u).max(170.0 * u),
    );
    canvas.push_region(
        UiRegionKind::Details,
        "kart_marquee_lightbox",
        "Marquee Lightbox",
        lightbox,
    );

    if let Some(group) = home.chosen_group().cloned() {
        let game = home.entry(group.chosen()).clone();
        let display = home.display_name(&game);
        let (facts, _) = home.facts_of(&game);
        let (hero_img, logo_img, box_img, _) = home.artwork_of(&game);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[game.system];
        let sys_col = c.system(game.system);
        let sys_code = short_system_code(sys.folder);
        let core_name = crate::games::player_for(game.system, &game.path).name().to_owned();
        let is_fav = home.is_group_favorite(&group);

        let r = 11.0 * u;
        canvas.rounded(lightbox, r, Rgba::hex(0x0d0b12));
        let drew_marquee_hero = crate::style::draw_blended_hero(
            canvas,
            lightbox.inset(crate::draw::UNDER_SHADES),
            r - crate::draw::UNDER_SHADES,
            hero_img.as_deref(),
            home.anim.prev_hero.as_deref(),
            &home.anim,
            1.0,
            [0.0; 4],
        );
        if drew_marquee_hero {
            canvas.rounded_grad_h(lightbox, r, Rgba(13, 10, 17, 240), Rgba(13, 10, 17, 48));
            canvas.rounded_grad_v(lightbox, r, Rgba(13, 10, 17, 24), Rgba(13, 10, 17, 232));
        } else {
            canvas.rounded_grad_v(lightbox, r, Rgba::hex(0x1e1928), Rgba::hex(0x0e0c14));
            if canvas.is_gpu() {
                canvas.radial_glow(
                    (lightbox.x + lightbox.w * 0.78, lightbox.y + lightbox.h * 0.45),
                    lightbox.w * 0.36,
                    sys_col.alpha(48),
                );
            }
            canvas.fill(
                Rect::new(lightbox.x + 2.0, lightbox.y + 2.0, lightbox.w - 4.0, 4.0 * u),
                sys_col,
            );
        }
        canvas.outline(lightbox, r, 2.0 * u, c.high);

        let li = lightbox.inset(22.0 * u);
        let show_fallback_cart = hero_img.is_none() && li.w >= 460.0 * u;
        let cart_w =
            if show_fallback_cart { (li.h * 0.68).clamp(108.0 * u, 148.0 * u) } else { 0.0 };
        if show_fallback_cart {
            let cart_h = (cart_w * 1.32).min(li.h);
            let cart_r = Rect::new(li.x + li.w - cart_w, li.y + li.h - cart_h, cart_w, cart_h);
            draw_art_or_no_art(
                canvas,
                &mut home.text,
                &home.anim,
                cart_r,
                7.0 * u,
                box_img.as_deref(),
                &display,
                sys.label,
                sys_code,
                year,
                home.logos.systems[game.system].as_ref(),
                sys_col,
                Rgba::hex(0x14111a),
                2.0 * u,
                &theme,
                u,
                false,
            );
            canvas.outline(cart_r, 7.0 * u, 1.8 * u, gold);
        }

        let left_w =
            (li.w - if show_fallback_cart { cart_w + 24.0 * u } else { 0.0 }).min(640.0 * u);
        let act_h = 38.0 * u;
        let ver_lbl = format!("Versions ({})", group.versions.len());
        let show_fav = !home.picker_hides(Hit::DetailFavorite);
        let show_more = !home.picker_hides(Hit::DetailActions);
        // Every way to start the game has a place of its own beside Versions, in as many rows as
        // they need.
        let (primary_hit, primary_lbl) = home.primary_launch();
        let extra_btns = home.extra_launch_buttons();
        let bold = |label: &str| home.text.width(label, 15.0 * u, Face::Bold);
        let mut widths = vec![(bold(primary_lbl) + 52.0 * u).max(122.0 * u)];
        widths.extend(extra_btns.iter().map(|(lbl, ..)| bold(lbl) + 34.0 * u));
        widths.push((bold(&ver_lbl) + 24.0 * u).max(126.0 * u));
        if show_fav {
            widths.push(88.0 * u);
        }
        if show_more {
            widths.push(40.0 * u);
        }
        let (_, rows_h) = crate::style::flow(&widths, (li.x, 0.0), left_w, act_h, 8.0 * u);
        let act_y = li.y + li.h - rows_h;
        let (acts, _) = crate::style::flow(&widths, (li.x, act_y), left_w, act_h, 8.0 * u);

        // Top tags row inside backlit marquee (always high-contrast light text on dark glass).
        let mut tx = li.x;
        let tag_y = li.y + 2.0 * u;
        if left_w >= 260.0 * u
            && let Some(wm) = crate::style::emulator_wordmark_by_folder(sys.folder)
        {
            let drawn =
                crate::style::draw_wordmark_badge(canvas, &wm, tx, tag_y, 20.0 * u, 82.0 * u);
            if drawn > 0.0 {
                tx += drawn + 7.0 * u;
            }
        }
        let sys_tag = year
            .map(|yr| format!("{} · {yr}", sys.label.to_ascii_uppercase()))
            .unwrap_or_else(|| sys.label.to_ascii_uppercase());
        let stw = home.text.width(&sys_tag, 9.5 * u, Face::MonoBold) + 14.0 * u;
        let str_r = Rect::new(tx, tag_y, stw, 20.0 * u);
        canvas.rounded(str_r, 4.0 * u, Rgba(12, 10, 16, 200));
        canvas.outline(str_r, 4.0 * u, 1.2, sys_col);
        home.text.draw_centred(
            canvas,
            (str_r.x + str_r.w * 0.5, str_r.y + 13.2 * u),
            &sys_tag,
            9.5 * u,
            Face::MonoBold,
            Rgba::hex(0xfffaf0),
        );
        tx += stw + 7.0 * u;

        if let Some(st) = stage {
            let scol = c.stages[st.at()];
            let slbl = st.words().to_ascii_uppercase();
            let sw = home.text.width(&slbl, 9.5 * u, Face::MonoBold) + 22.0 * u;
            if tx + sw <= li.x + left_w {
                let sr = Rect::new(tx, tag_y, sw, 20.0 * u);
                canvas.rounded(sr, 10.0 * u, Rgba(12, 10, 16, 205));
                canvas.outline(sr, 10.0 * u, 1.2, scol);
                canvas.circle((sr.x + 8.5 * u, sr.y + 10.0 * u), 3.0 * u, scol.lighten(0.25));
                home.text.draw(
                    canvas,
                    (sr.x + 15.0 * u, sr.y + 13.2 * u),
                    &slbl,
                    9.5 * u,
                    Face::MonoBold,
                    Rgba::hex(0xfffaf0),
                );
                tx += sw + 7.0 * u;
            }
        }
        let core_up = core_name.to_ascii_uppercase();
        let cw = home.text.width(&core_up, 9.5 * u, Face::MonoBold) + 14.0 * u;
        if tx + cw <= li.x + left_w {
            let cr = Rect::new(tx, tag_y, cw, 20.0 * u);
            canvas.rounded(cr, 4.0 * u, Rgba(12, 10, 16, 200));
            canvas.outline(cr, 4.0 * u, 1.0, Rgba(255, 250, 240, 56));
            home.text.draw_centred(
                canvas,
                (cr.x + cr.w * 0.5, cr.y + 13.2 * u),
                &core_up,
                9.5 * u,
                Face::MonoBold,
                Rgba::hex(0xddd5c5),
            );
        }

        // Transparent Logo (when Hero + Logo exist) OR bold arcade display title.
        let mut cy = tag_y + 32.0 * u;
        if drew_marquee_hero
            && (logo_img.is_some()
                || (canvas.is_gpu()
                    && home.anim.prev_logo.is_some()
                    && home.anim.hero_out_alpha(true) > 0.01))
        {
            let lh = (act_y - cy - 42.0 * u).clamp(40.0 * u, 68.0 * u);
            let _ = crate::style::draw_fade_logo(
                canvas,
                Rect::new(li.x, cy, left_w.min(340.0 * u), lh),
                logo_img.as_deref(),
                home.anim.prev_logo.as_deref(),
                &home.anim,
                1.0,
            );
            cy += lh + 10.0 * u;
        } else {
            let tsz = (28.0 * u).min((act_y - cy - 36.0 * u).max(18.0 * u));
            let tfit = home.text.fit(&display, tsz, Face::Bold, left_w);
            home.text.draw(
                canvas,
                (li.x, cy + tsz * 0.9),
                &tfit,
                tsz,
                Face::Bold,
                Rgba::hex(0xfffaf0),
            );
            cy += tsz * 1.25;
        }

        // 2-line synopsis when space remains above buttons.
        if act_y - cy >= 28.0 * u {
            let desc = facts
                .as_ref()
                .and_then(|f| f.description.as_ref())
                .map(|d| d.value.as_str())
                .unwrap_or("Select Play to launch this title, or open Versions & Core options.");
            let max_lines = if act_y - cy >= 44.0 * u { 2 } else { 1 };
            let mut dy = cy + 12.0 * u;
            for line in home.text.wrap(desc, 12.5 * u, Face::Regular, left_w, max_lines) {
                home.text.draw(
                    canvas,
                    (li.x, dy),
                    &line,
                    12.5 * u,
                    Face::Regular,
                    Rgba::hex(0xddd5c5),
                );
                dy += 17.5 * u;
            }
        }

        // Action row: Play (0), Stream/Co-op (when streaming), Versions (1), Fav (2), More (3).
        crate::style::draw_button(
            canvas,
            &mut home.text,
            acts[0],
            Some(ui::PLAY),
            primary_lbl,
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((acts[0], primary_hit));
        let mut acts = acts[1..].iter().copied();
        for ((lbl, hit, slot), r) in extra_btns.into_iter().zip(acts.by_ref()) {
            crate::style::draw_button(
                canvas,
                &mut home.text,
                r,
                None,
                lbl,
                false,
                home.focus == FocusZone::Launch(slot),
                &crate::style::launch_theme(&theme),
                u,
            );
            home.hits.push((r, hit));
        }

        let ver_r = acts.next().unwrap_or_default();
        crate::style::draw_button(
            canvas,
            &mut home.text,
            ver_r,
            None,
            &ver_lbl,
            false,
            home.focus == FocusZone::Details(1),
            &theme,
            u,
        );
        home.hits.push((ver_r, Hit::Versions));

        if show_fav {
            let fav_r = acts.next().unwrap_or_default();
            draw_cab_btn(
                canvas,
                &mut home.text,
                fav_r,
                Some(ui::STAR),
                if is_fav { "Saved" } else { "Fav" },
                is_fav,
                home.focus == FocusZone::Details(2),
                &theme,
                u,
            );
            home.hits.push((fav_r, Hit::DetailFavorite));
        }

        if show_more {
            let more_r = acts.next().unwrap_or_default();
            draw_cab_btn(
                canvas,
                &mut home.text,
                more_r,
                Some(ui::DOTS),
                "",
                false,
                home.focus == FocusZone::Details(3),
                &theme,
                u,
            );
            home.hits.push((more_r, Hit::DetailActions));
        }

        home.kart_nav.has_details = true;
        home.kart_nav.details_above = true;
        home.kart_nav.details_max = 3;
    }

    // Bottom Horizontal Cartridge Caddy Strip.
    let caddy = Rect::new(area.x + pad_x, lightbox.y + lightbox.h + 10.0 * u, lightbox.w, caddy_h);
    draw_cartridge_caddy(home, canvas, caddy, (area.x, area.x + area.w), 24.0 * u, u);
}

/// Shared horizontal scrollable Cartridge Caddy strip (used in desktop & mobile Marquee view).
fn draw_cartridge_caddy(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    caddy: Rect,
    clip_x: (f32, f32),
    min_hit: f32,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let gold = kart_gold(c.background);
    let shown = home.visible();

    canvas.push_region(UiRegionKind::Library, "kart_caddy_strip", "Cartridge Caddy", caddy);
    let hdr_h = 18.0 * u;
    home.text.draw(
        canvas,
        (caddy.x + 2.0 * u, caddy.y + 12.0 * u),
        "CARTRIDGE CADDY",
        9.5 * u,
        Face::MonoBold,
        c.dim,
    );
    let idx_lbl = format!("{} OF {}", (home.chosen + 1).min(shown.len()), shown.len());
    let iw = home.text.width(&idx_lbl, 9.5 * u, Face::MonoBold);
    home.text.draw(
        canvas,
        (caddy.x + caddy.w - iw - 2.0 * u, caddy.y + 12.0 * u),
        &idx_lbl,
        9.5 * u,
        Face::MonoBold,
        c.dim,
    );

    let strip = Rect::new(
        caddy.x,
        caddy.y + hdr_h + 2.0 * u,
        caddy.w,
        (caddy.h - hdr_h - 2.0 * u).max(80.0 * u),
    );
    let lbl_h = 20.0 * u;
    let lift_pad = 7.0 * u;
    let art_h = (strip.h - lbl_h - lift_pad - 6.0 * u).max(60.0 * u);
    let card_w = (art_h * 0.76).clamp(78.0 * u, 118.0 * u);
    let gap = 12.0 * u;
    let step = card_w + gap;
    let vis_cols = ((strip.w + gap) / step).floor().max(1.0) as usize;

    home.seen = (1, vis_cols);
    home.kart_nav.horizontal_strip = true;
    home.mobile_carousel_rect = strip;
    let max_top = shown.len().saturating_sub(vis_cols) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = step;

    let clip_r = Rect::new(clip_x.0, strip.y, (clip_x.1 - clip_x.0).max(strip.w), strip.h);
    canvas.push_scroll_clip(clip_r);
    let first = home.top.floor().max(0.0) as usize;
    let start = first.saturating_sub(2);
    let end = (first + vis_cols + 4).min(shown.len());
    let cull_pad = card_w * 0.25 + 16.0 * u;
    for (pos, &group_at) in shown.iter().enumerate().take(end).skip(start) {
        let cx = strip.x + 4.0 * u + (pos as f32 - home.top) * step - home.games_over.offset;
        if cx + card_w <= clip_r.x - cull_pad || cx >= clip_r.x + clip_r.w + cull_pad {
            continue;
        }
        let active = pos == home.chosen;
        let focused = active && matches!(home.focus, FocusZone::Games);
        let lift = if active { 5.0 * u } else { 0.0 };
        let thumb = Rect::new(cx, strip.y + lift_pad - lift, card_w, art_h);
        let full = Rect::new(cx, strip.y + lift_pad - lift, card_w, art_h + lbl_h);

        let group = home.groups[group_at].clone();
        let entry = home.entry(group.chosen()).clone();
        let display = home.display_name(&entry);
        let (facts, box_img) = home.facts_of(&entry);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[entry.system];
        let sys_code = short_system_code(sys.folder);

        draw_art_or_no_art(
            canvas,
            &mut home.text,
            &home.anim,
            thumb,
            5.0 * u,
            box_img.as_deref(),
            &display,
            sys.label,
            sys_code,
            year,
            home.logos.systems[entry.system].as_ref(),
            c.system(entry.system),
            well_bg(&theme),
            2.0 * u,
            &theme,
            u,
            false,
        );
        if focused {
            crate::style::draw_focus_ring(canvas, thumb, 5.0 * u, c.accent, &theme, u);
        } else if active {
            canvas.outline(thumb, 5.0 * u, 2.0 * u, gold);
        } else {
            canvas.outline(thumb, 5.0 * u, 1.0, c.high);
        }

        // Caption below thumbnail, clipped smoothly by the outer scroll clip.
        let tfit = home.text.fit(&display, 10.5 * u, Face::Bold, card_w - 4.0 * u);
        home.text.draw_centred(
            canvas,
            (thumb.x + card_w * 0.5, thumb.y + art_h + 14.0 * u),
            &tfit,
            10.5 * u,
            Face::Bold,
            if active { c.text } else { c.dim },
        );

        push_clipped_hit(&mut home.hits, full, clip_r, min_hit, Hit::Game(pos));
    }
    canvas.pop_clip();
}

/// VIEW 3: **SPINES** - Collector's end-label spine wall + Sony PVM CRT monitor bay.
fn draw_kart_spines(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;

    let show_bay = area.w >= 760.0 * u;
    let bay_w = if show_bay { (area.w * 0.40).clamp(320.0 * u, 440.0 * u) } else { 0.0 };
    let wall = Rect::new(area.x, area.y, (area.w - bay_w).max(200.0 * u), area.h);
    draw_spines_list(home, canvas, wall, 24.0 * u, u);

    if show_bay {
        let bay_r = Rect::new(wall.x + wall.w, area.y, bay_w, area.h);
        canvas.hairline_v(bay_r.x, bay_r.y, bay_r.h, c.high);
        draw_pvm_bay(home, canvas, bay_r, u);
    }
}

/// Shared End-Label Cartridge Spine Wall renderer (desktop & mobile).
fn draw_spines_list(home: &mut Home, canvas: &mut Canvas<'_>, wall: Rect, min_hit: f32, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = is_light(c.background);
    let gold = kart_gold(c.background);
    let shown = home.visible();

    canvas.push_region(UiRegionKind::Library, "kart_spines", "End-Label Spine Wall", wall);
    let inner = wall.inset(14.0 * u);
    let row_h = (52.0 * u).max(min_hit + 6.0 * u);
    let gap = 7.0 * u;
    let step_y = row_h + gap;
    let rows_fit = ((inner.h + gap) / step_y).floor().max(1.0) as usize;
    home.seen = (rows_fit, 1);
    let max_top = shown.len().saturating_sub(rows_fit) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = step_y;

    canvas.push_scroll_clip(wall);
    let first = home.top.floor().max(0.0) as usize;
    let start = first.saturating_sub(2);
    let end = (first + rows_fit + 4).min(shown.len());

    for (pos, &group_at) in shown.iter().enumerate().take(end).skip(start) {
        let ry = inner.y + (pos as f32 - home.top) * step_y - home.games_over.offset;
        if ry + row_h <= wall.y - 16.0 * u || ry >= wall.y + wall.h + 16.0 * u {
            continue;
        }
        let active = pos == home.chosen;
        let focused = active && matches!(home.focus, FocusZone::Games);
        let shift = if active { 6.0 * u } else { 0.0 };
        let row = Rect::new(inner.x + shift, ry, (inner.w - shift).max(120.0 * u), row_h);

        let group = home.groups[group_at].clone();
        let entry = home.entry(group.chosen()).clone();
        let display = home.display_name(&entry);
        let facts = home.facts_only_of(&entry);
        let hero_img = home.hero_of(&entry);
        let has_hero = hero_img.is_some();
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[entry.system];
        let sys_col = c.system(entry.system);
        let sys_code = short_system_code(sys.folder);
        let is_fav = home.is_group_favorite(&group);

        // Tactile beveled horizontal spine cartridge body (backed by widescreen Hero art when cached).
        let r = 6.0 * u;
        canvas.rounded(
            Rect::new(row.x, row.y + 2.0 * u, row.w, row.h - 1.0 * u),
            r,
            if light { Rgba(45, 38, 28, 48) } else { Rgba(0, 0, 0, 140) },
        );
        if let Some(himg) = hero_img.as_deref() {
            let a = home.anim.art_alpha(himg.tex_id(), canvas.is_gpu());
            canvas.rounded(row, r, Rgba::hex(0x100d16));
            canvas.image_rounded(row, r, himg, a, true);
            let left_a = if active { 218 } else { 232 };
            let right_a = if active { 126 } else { 158 };
            canvas.rounded_grad_h(row, r, Rgba(14, 11, 20, left_a), Rgba(14, 11, 20, right_a));
            if active {
                canvas.rounded_grad_h(row, r, c.accent.alpha(56), c.accent.alpha(0));
            }
        } else if active {
            canvas.rounded_grad_h(row, r, c.accent.alpha(if light { 34 } else { 54 }), c.raised);
        } else {
            canvas.rounded_grad_v(row, r, c.raised, c.panel);
        }
        canvas.hairline_h(
            row.x + r,
            row.y + 1.0,
            (row.w - r * 2.0).max(0.0),
            if has_hero {
                Rgba(255, 250, 240, 38)
            } else if light {
                Rgba(255, 255, 255, 195)
            } else {
                Rgba(255, 250, 240, 24)
            },
        );
        if focused {
            crate::style::draw_focus_ring(canvas, row, r, c.accent, &theme, u);
        } else if active {
            canvas.outline(row, r, 1.5 * u, gold);
        } else {
            canvas.outline(row, r, 1.0, c.high);
        }

        // 3 molded grip notches on the left end of the spine.
        let nx = row.x + 8.0 * u;
        let ny0 = row.y + (row.h - 11.0 * u) * 0.5;
        let notch_col = if has_hero { Rgba(245, 239, 224, 90) } else { c.high };
        for i in 0..3 {
            canvas.rounded(
                Rect::new(nx, ny0 + i as f32 * 4.5 * u, 9.0 * u, 2.0 * u),
                1.0,
                notch_col,
            );
        }

        // Colored console spine bar.
        let bar_r = Rect::new(nx + 14.0 * u, row.y + 9.0 * u, 6.0 * u, row.h - 18.0 * u);
        canvas.rounded(bar_r, 2.0 * u, sys_col);

        // System code plate.
        let plate_w = 50.0 * u;
        let plate_h = 22.0 * u;
        let plate = Rect::new(
            bar_r.x + bar_r.w + 9.0 * u,
            row.y + (row.h - plate_h) * 0.5,
            plate_w,
            plate_h,
        );
        canvas.rounded(
            plate,
            3.0 * u,
            if has_hero { Rgba(12, 10, 16, 210) } else { well_bg(&theme) },
        );
        canvas.outline(
            plate,
            3.0 * u,
            1.0,
            if has_hero { Rgba(255, 250, 240, 62) } else { c.high.alpha(140) },
        );
        let plate_bl = plate.y + plate_h * 0.5 + 3.2 * u;
        let pfit = home.text.fit(sys_code, 9.0 * u, Face::MonoBold, plate.w - 6.0 * u);
        home.text.draw_centred(
            canvas,
            (plate.x + plate.w * 0.5, plate_bl),
            &pfit,
            9.0 * u,
            Face::MonoBold,
            if has_hero { Rgba::hex(0xe8e0d0) } else { c.dim },
        );

        // Right-side favorite star + compatibility seal.
        let mut rx = row.x + row.w - 12.0 * u;
        if is_fav {
            rx -= 16.0 * u;
            home.text.draw_centred(
                canvas,
                (rx + 8.0 * u, row.y + row.h * 0.5 + 4.5 * u),
                ui::STAR,
                13.0 * u,
                Face::Icons,
                if has_hero { Rgba::hex(0xf4b938) } else { kart_gold_ink(c.background) },
            );
            rx -= 8.0 * u;
        }
        if let Some(st) = stage
            && row.w >= 340.0 * u
        {
            let lbl = st.words().to_ascii_uppercase();
            let sw = home.text.width(&lbl, 9.5 * u, Face::MonoBold) + 22.0 * u;
            if rx - sw > plate.x + plate.w + 90.0 * u {
                if has_hero {
                    let scol = c.stages[st.at()];
                    let sr = Rect::new(rx - sw, row.y + (row.h - 20.0 * u) * 0.5, sw, 20.0 * u);
                    canvas.rounded(sr, 10.0 * u, Rgba(12, 10, 16, 215));
                    canvas.outline(sr, 10.0 * u, 1.2, scol);
                    canvas.circle((sr.x + 8.5 * u, sr.y + 10.0 * u), 3.0 * u, scol.lighten(0.25));
                    home.text.draw(
                        canvas,
                        (sr.x + 15.0 * u, sr.y + 13.4 * u),
                        &lbl,
                        9.5 * u,
                        Face::MonoBold,
                        Rgba::hex(0xfffaf0),
                    );
                    rx -= sw + 8.0 * u;
                } else {
                    let drawn_w = draw_compat_seal(
                        canvas,
                        &mut home.text,
                        rx - sw,
                        row.y + row.h * 0.5,
                        sw + 2.0,
                        st,
                        &theme,
                        u,
                    );
                    if drawn_w > 0.0 {
                        rx -= drawn_w + 8.0 * u;
                    }
                }
            }
        }

        // Title + publisher/year line.
        let tx = plate.x + plate.w + 11.0 * u;
        let tw = (rx - tx - 6.0 * u).max(40.0 * u);
        let t_y = row.y + row.h * 0.44;
        let s_y = row.y + row.h * 0.78;
        let title_col = if has_hero { Rgba::hex(0xfffaf0) } else { c.text };
        let sub_col = if has_hero { Rgba::hex(0xd4ccc0) } else { c.dim };
        let tfit = home.text.fit(&display, 13.5 * u, Face::Bold, tw);
        home.text.draw(canvas, (tx, t_y), &tfit, 13.5 * u, Face::Bold, title_col);
        let pub_s = facts
            .as_ref()
            .and_then(|f| f.publisher.as_ref())
            .map(|p| p.value.as_str())
            .or_else(|| entry.title.filter(|t| !t.publisher.is_empty()).map(|t| t.publisher))
            .unwrap_or(sys.label);
        let sub = year.map(|yr| format!("{pub_s} · {yr}")).unwrap_or_else(|| pub_s.to_owned());
        let sfit = home.text.fit(&sub, 9.5 * u, Face::Mono, tw);
        home.text.draw(canvas, (tx, s_y), &sfit, 9.5 * u, Face::Mono, sub_col);

        push_clipped_hit(&mut home.hits, row, wall, min_hit, Hit::Game(pos));
    }
    canvas.pop_clip();
}

/// VIEW 4: **CATALOG** - Selected-title dock above a full-width tabular inventory ledger.
fn draw_kart_catalog(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = is_light(c.background);
    let gold = kart_gold(c.background);
    let gold_ink = kart_gold_ink(c.background);

    // 1. Selected Game Dock at top.
    let dock_h = 62.0 * u;
    let dock = Rect::new(area.x, area.y, area.w, dock_h);
    canvas.push_region(UiRegionKind::Details, "kart_catalog_dock", "Selected Title Dock", dock);
    canvas.fill(dock, c.panel);
    canvas.hairline_h(dock.x, dock.y + dock.h - 1.0, dock.w, c.high);

    if let Some(group) = home.chosen_group().cloned() {
        let game = home.entry(group.chosen()).clone();
        let display = home.display_name(&game);
        let (facts, _) = home.facts_of(&game);
        let hero_img = home.hero_of(&game);
        if dock.w >= 480.0 * u {
            let hero_w = dock.w * 0.56;
            let _ = crate::style::draw_blended_hero(
                canvas,
                Rect::new(dock.x + dock.w - hero_w, dock.y, hero_w, dock.h - 1.0),
                0.0,
                hero_img.as_deref(),
                home.anim.prev_hero.as_deref(),
                &home.anim,
                if light { 0.22 } else { 0.38 },
                [0.68, 0.0, 0.0, 0.0],
            );
        }
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let sys = &SYSTEMS[game.system];
        let is_fav = home.is_group_favorite(&group);

        let thumb = Rect::new(dock.x + 16.0 * u, dock.y + 9.0 * u, 34.0 * u, 44.0 * u);
        draw_mini_thumb(home, canvas, thumb, &game, 4.0 * u, u);
        canvas.outline(thumb, 4.0 * u, 1.0, gold);

        // Right-aligned action controls ordered left-to-right: Play (0), Versions (1), Fav (2).
        let btn_h = 34.0 * u;
        let by = dock.y + (dock.h - btn_h) * 0.5;
        let bgap = 7.0 * u;
        let fav_w = 38.0 * u;
        let ver_w = 104.0 * u;
        let play_w = 102.0 * u;
        let right_end = dock.x + dock.w - 16.0 * u;

        let (primary_hit, primary_lbl) = home.primary_launch();
        let show_fav = !home.picker_hides(Hit::DetailFavorite);
        let fav_r = Rect::new(right_end - fav_w, by, fav_w, btn_h);
        let ver_right = if show_fav { fav_r.x - bgap } else { right_end };
        let ver_r = Rect::new(ver_right - ver_w, by, ver_w, btn_h);
        let mut left_x = ver_r.x;
        for (lbl, hit, slot) in home.extra_launch_buttons().into_iter().rev() {
            let bw = if lbl == "Stream" { 74.0 * u } else { 68.0 * u };
            let br = Rect::new(left_x - bgap - bw, by, bw, btn_h);
            crate::style::draw_button(
                canvas,
                &mut home.text,
                br,
                None,
                lbl,
                false,
                home.focus == FocusZone::Launch(slot),
                &crate::style::launch_theme(&theme),
                u,
            );
            home.hits.push((br, hit));
            left_x = br.x;
        }
        let play_r = Rect::new(left_x - bgap - play_w, by, play_w, btn_h);

        crate::style::draw_button(
            canvas,
            &mut home.text,
            play_r,
            Some(ui::PLAY),
            primary_lbl,
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((play_r, primary_hit));

        let (_, west_short, _) = home.west_action_label();
        crate::style::draw_button(
            canvas,
            &mut home.text,
            ver_r,
            None,
            west_short,
            false,
            home.focus == FocusZone::Details(1),
            &theme,
            u,
        );
        home.hits.push((ver_r, Hit::Versions));

        if show_fav {
            draw_cab_btn(
                canvas,
                &mut home.text,
                fav_r,
                Some(ui::STAR),
                "",
                is_fav,
                home.focus == FocusZone::Details(2),
                &theme,
                u,
            );
            home.hits.push((fav_r, Hit::DetailFavorite));
        }

        let mut text_right = play_r.x - 14.0 * u;
        if let Some(st) = stage
            && dock.w >= 760.0 * u
        {
            let lbl = st.words().to_ascii_uppercase();
            let sw = home.text.width(&lbl, 10.0 * u, Face::MonoBold) + 22.0 * u;
            if text_right - sw > thumb.x + thumb.w + 180.0 * u {
                let drawn = draw_compat_seal(
                    canvas,
                    &mut home.text,
                    text_right - sw,
                    dock.y + dock.h * 0.5,
                    sw + 2.0,
                    st,
                    &theme,
                    u,
                );
                if drawn > 0.0 {
                    text_right -= drawn + 12.0 * u;
                }
            }
        }
        if crate::remote::id_of(&game.path).is_none() && dock.w >= 760.0 * u {
            let id_lbl =
                if game.id_kind == crate::library::IdKind::None && home.library.is_working() {
                    "IDENTIFYING"
                } else {
                    game.id_kind.label()
                };
            let sw =
                home.text.width(&id_lbl.to_ascii_uppercase(), 10.0 * u, Face::MonoBold) + 22.0 * u;
            if text_right - sw > thumb.x + thumb.w + 180.0 * u {
                let drawn = crate::shells::draw_id_badge(
                    canvas,
                    &mut home.text,
                    text_right - sw,
                    dock.y + dock.h * 0.5,
                    sw + 2.0,
                    game.id_kind,
                    home.library.is_working(),
                    &theme,
                    u,
                );
                if drawn > 0.0 {
                    text_right -= drawn + 10.0 * u;
                }
            }
        }

        let tx = thumb.x + thumb.w + 12.0 * u;
        let tw = (text_right - tx).max(60.0 * u);
        let tfit = home.text.fit(&display, 15.0 * u, Face::Bold, tw);
        home.text.draw(canvas, (tx, dock.y + 27.0 * u), &tfit, 15.0 * u, Face::Bold, c.text);
        let fname = game.path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let sub = format!("{} · {}", sys.label, fname);
        let sfit = home.text.fit(&sub, 10.0 * u, Face::Mono, tw);
        home.text.draw(canvas, (tx, dock.y + 46.0 * u), &sfit, 10.0 * u, Face::Mono, c.dim);

        home.kart_nav.has_details = true;
        home.kart_nav.details_above = true;
        home.kart_nav.details_max = 2;
    }

    // 2. Full-Width Inventory Ledger Table.
    let tbl = Rect::new(area.x, dock.y + dock.h, area.w, (area.h - dock.h).max(100.0 * u));
    canvas.push_region(UiRegionKind::Library, "kart_catalog_table", "Inventory Ledger", tbl);

    let hdr_h = 30.0 * u;
    let hdr = Rect::new(tbl.x, tbl.y, tbl.w, hdr_h);
    canvas.fill(hdr, c.raised);
    canvas.hairline_h(hdr.x, hdr.y + hdr.h - 1.0, hdr.w, c.high);

    let wide = tbl.w >= 920.0 * u;
    let pad = 16.0 * u;
    let cw = tbl.w - pad * 2.0;
    let col_title = pad;
    let col_sys = pad + cw * if wide { 0.34 } else { 0.44 };
    let col_year = pad + cw * if wide { 0.48 } else { 0.62 };
    let col_pub = pad + cw * 0.56;
    let col_core = pad + cw * if wide { 0.72 } else { 0.73 };
    let col_seal = pad + cw * if wide { 0.83 } else { 0.85 };
    let col_size = pad + cw * 0.93;

    let hy = hdr.y + hdr.h * 0.5 + 3.6 * u;
    home.text.draw(
        canvas,
        (col_title, hy),
        crate::i18n::t("home.shell.table_title"),
        9.8 * u,
        Face::MonoBold,
        c.dim,
    );
    home.text.draw(
        canvas,
        (col_sys, hy),
        crate::i18n::t("home.shell.table_console"),
        9.8 * u,
        Face::MonoBold,
        c.dim,
    );
    let year_u = crate::i18n::t("home.year").to_uppercase();
    home.text.draw(canvas, (col_year, hy), &year_u, 9.8 * u, Face::MonoBold, c.dim);
    if wide {
        let pub_u = crate::i18n::t("home.publisher").to_uppercase();
        home.text.draw(canvas, (col_pub, hy), &pub_u, 9.8 * u, Face::MonoBold, c.dim);
    }
    let core_u = crate::i18n::t("home.core").to_uppercase();
    home.text.draw(canvas, (col_core, hy), &core_u, 9.8 * u, Face::MonoBold, c.dim);
    let status_u = crate::i18n::t("home.status").to_uppercase();
    home.text.draw(canvas, (col_seal, hy), &status_u, 9.8 * u, Face::MonoBold, c.dim);
    if wide {
        home.text.draw(
            canvas,
            (col_size, hy),
            crate::i18n::t("home.shell.table_size"),
            9.8 * u,
            Face::MonoBold,
            c.dim,
        );
    }

    let body = Rect::new(tbl.x, hdr.y + hdr.h, tbl.w, (tbl.h - hdr.h).max(60.0 * u));
    let shown = home.visible();
    let row_h = 38.0 * u;
    let rows_fit = (body.h / row_h).floor().max(1.0) as usize;
    home.seen = (rows_fit, 1);
    let max_top = shown.len().saturating_sub(rows_fit) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = row_h;

    canvas.push_scroll_clip(body);
    let first = home.top.floor() as usize;
    let off_y = (home.top - first as f32) * row_h + home.games_over.offset;
    let vis_top = body.y;
    let vis_bot = body.y + body.h;

    for (pos, &group_at) in shown.iter().enumerate().skip(first).take(rows_fit + 2) {
        let ry = body.y + (pos - first) as f32 * row_h - off_y;
        let row = Rect::new(body.x, ry, body.w, row_h);
        let active = pos == home.chosen;
        let focused = active && matches!(home.focus, FocusZone::Games);

        if active {
            canvas.fill(row, c.accent.alpha(if light { 30 } else { 44 }));
            canvas.fill(Rect::new(row.x, row.y, 3.5 * u, row.h), gold);
            if focused {
                canvas.outline(row.inset(1.0), 2.0 * u, 1.5, c.accent);
            }
        } else if pos % 2 == 1 {
            canvas.fill(row, c.panel.alpha(110));
        }
        canvas.hairline_h(row.x, row.y + row.h - 1.0, row.w, c.high.alpha(90));

        let group = home.groups[group_at].clone();
        let entry = home.entry(group.chosen()).clone();
        let display = home.display_name(&entry);
        let facts = home.facts_only_of(&entry);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let sys = &SYSTEMS[entry.system];
        let is_fav = home.is_group_favorite(&group);
        let core = crate::games::player_for(entry.system, &entry.path).name();

        let cy = row.y + row.h * 0.5;
        let bl = cy + 4.0 * u;
        if bl - 12.0 * u >= vis_top && bl + 4.0 * u <= vis_bot {
            let mut tx = col_title;
            if is_fav {
                home.text.draw(canvas, (tx, bl), ui::STAR, 11.5 * u, Face::Icons, gold_ink);
                tx += 15.0 * u;
            }
            let tfit =
                home.text.fit(&display, 12.5 * u, Face::Bold, (col_sys - tx - 10.0 * u).max(40.0));
            home.text.draw(canvas, (tx, bl), &tfit, 12.5 * u, Face::Bold, c.text);

            let sfit = home.text.fit(
                sys.label,
                11.0 * u,
                Face::MonoBold,
                (col_year - col_sys - 10.0 * u).max(32.0),
            );
            home.text.draw(canvas, (col_sys, bl), &sfit, 11.0 * u, Face::MonoBold, c.dim);

            let ystr = year.map(|y| y.to_string()).unwrap_or_else(|| "-".into());
            home.text.draw(canvas, (col_year, bl), &ystr, 11.0 * u, Face::Mono, c.dim);

            if wide {
                let pub_s = facts
                    .as_ref()
                    .and_then(|f| f.publisher.as_ref())
                    .map(|p| p.value.as_str())
                    .or_else(|| {
                        entry.title.filter(|t| !t.publisher.is_empty()).map(|t| t.publisher)
                    })
                    .unwrap_or("-");
                let pfit = home.text.fit(
                    pub_s,
                    11.5 * u,
                    Face::Regular,
                    (col_core - col_pub - 10.0 * u).max(36.0),
                );
                home.text.draw(canvas, (col_pub, bl), &pfit, 11.5 * u, Face::Regular, c.text);
            }

            let cfit = home.text.fit(
                &core,
                10.5 * u,
                Face::Mono,
                (col_seal - col_core - 8.0 * u).max(32.0),
            );
            home.text.draw(canvas, (col_core, bl), &cfit, 10.5 * u, Face::Mono, c.dim);

            if let Some(st) = stage {
                let avail_s =
                    (if wide { col_size } else { body.x + body.w - pad } - col_seal - 6.0 * u)
                        .max(40.0);
                let _ =
                    draw_compat_seal(canvas, &mut home.text, col_seal, cy, avail_s, st, &theme, u);
            }

            if wide {
                let sz = bytes(entry.size);
                let szfit = home.text.fit(
                    &sz,
                    10.0 * u,
                    Face::Mono,
                    (body.x + body.w - pad - col_size).max(28.0),
                );
                home.text.draw(canvas, (col_size, bl), &szfit, 10.0 * u, Face::Mono, c.dim);
            }
        }

        push_clipped_hit(&mut home.hits, row, body, 24.0 * u, Hit::Game(pos));
    }
    canvas.pop_clip();
}

/// Bottom Physical Console Hardware Deck (`[LB]` | scrollable Console Switches | `[RB]`).
fn draw_console_deck(home: &mut Home, canvas: &mut Canvas<'_>, deck: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let light = is_light(c.background);

    canvas.fill_grad_v(deck, c.panel, well_bg(&theme));
    canvas.fill(Rect::new(deck.x, deck.y, deck.w, 2.0), c.high);
    canvas.hairline_h(
        deck.x,
        deck.y + 2.0,
        deck.w,
        if light { Rgba(255, 255, 255, 210) } else { Rgba(255, 250, 240, 22) },
    );

    let cy = deck.y + deck.h * 0.5;
    let pad = 12.0 * u;

    // Left [LB] bumper
    let lb_w = draw_keycap(canvas, &mut home.text, deck.x + pad, cy, "LB", &theme, u);
    let lb_r =
        Rect::new(deck.x + pad - 2.0 * u, deck.y + 8.0 * u, lb_w + 4.0 * u, deck.h - 16.0 * u);
    home.hits.push((lb_r, Hit::TabStep(-1)));

    // Right [RB] bumper
    let rb_w = 28.0 * u;
    let rb_x = deck.x + deck.w - pad - rb_w;
    let _ = draw_keycap(canvas, &mut home.text, rb_x, cy, "RB", &theme, u);
    let rb_r = Rect::new(rb_x - 2.0 * u, deck.y + 8.0 * u, rb_w + 4.0 * u, deck.h - 16.0 * u);
    home.hits.push((rb_r, Hit::TabStep(1)));

    let slots = Rect::new(
        lb_r.x + lb_r.w + 8.0 * u,
        deck.y + 4.0 * u,
        (rb_r.x - (lb_r.x + lb_r.w + 16.0 * u)).max(80.0 * u),
        deck.h - 8.0 * u,
    );
    draw_console_switch_strip(home, canvas, slots, 38.0 * u, 24.0 * u, u);
}

/// Shared horizontal scrollable row of tactile Console Switches (used in Desktop & Portrait Mobile).
fn draw_console_switch_strip(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    slots: Rect,
    sw_h: f32,
    min_hit: f32,
    u: f32,
) {
    let theme = home.theme;
    let c = theme.colours;
    let light = is_light(c.background);
    let gold = kart_gold(c.background);
    let gold_ink = kart_gold_ink(c.background);

    let tabs = home.tabs();
    let gap = 7.0 * u;
    let icon_s = 16.0 * u;
    let mut widths = Vec::with_capacity(tabs.len());
    let mut total_w = 4.0 * u;
    for &kind in &tabs {
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        let tw = home.text.width(&lbl, 11.8 * u, Face::Bold);
        let cw = home.text.width(&cnt.to_string(), 9.2 * u, Face::MonoBold) + 12.0 * u;
        let iw = if img.is_some() || is_fav { icon_s + 6.0 * u } else { 0.0 };
        let w = (tw + cw + iw + 24.0 * u).max(min_hit);
        widths.push(w);
        total_w += w + gap;
    }

    home.kart_nav.has_deck = true;
    home.kart_nav.deck_vertical = false;
    home.kart_nav.deck_tabs = tabs.len();
    home.mobile_tab_strip = slots;
    home.tabs_max_scroll = (total_w - slots.w).max(0.0);

    // Follow active or gamepad-focused switch cleanly.
    let follow_idx = match home.focus {
        FocusZone::Sidebar(idx) if idx < tabs.len() => Some(idx),
        _ if home.tabs_follow => Some(home.tab.min(tabs.len().saturating_sub(1))),
        _ => None,
    };
    if let Some(target) = follow_idx {
        let mut ax = 2.0 * u;
        for (i, &w) in widths.iter().enumerate() {
            if i == target {
                if ax < home.tabs_moved {
                    home.tabs_moved = (ax - 4.0 * u).max(0.0);
                } else if ax + w > home.tabs_moved + slots.w - 4.0 * u {
                    home.tabs_moved = (ax + w - slots.w + 4.0 * u).clamp(0.0, home.tabs_max_scroll);
                }
                break;
            }
            ax += w + gap;
        }
    }
    home.tabs_moved = home.tabs_moved.clamp(0.0, home.tabs_max_scroll);

    canvas.push_scroll_clip(slots);
    let mut x = slots.x + 2.0 * u - home.tabs_moved - home.tabs_over.offset;
    let sw_y = slots.y + (slots.h - sw_h) * 0.5;

    for (at, &kind) in tabs.iter().enumerate() {
        let w = widths[at];
        let active = at == home.tab;
        let focused = home.focus == FocusZone::Sidebar(at);
        let lift = if active { 1.5 * u } else { 0.0 };
        let r = Rect::new(x, sw_y - lift, w, sw_h);

        if r.x + r.w > slots.x && r.x < slots.x + slots.w {
            let (lbl, cnt, img, is_fav) = tab_info(home, kind);
            let led_col = match kind {
                TabKind::Favorites => Rgba::hex(0xf4b938),
                TabKind::All => c.accent,
                TabKind::System(s) => c.system(s),
            };
            let cr = 6.0 * u;

            // Tactile switch shadow lip + face.
            canvas.rounded(
                Rect::new(r.x, r.y + 2.5 * u, r.w, r.h - 1.5 * u),
                cr,
                if light { Rgba(45, 38, 28, 55) } else { Rgba(0, 0, 0, 155) },
            );
            canvas.rounded(r, cr, if active { c.raised } else { c.panel });
            // Top console power LED bar!
            let led_r = Rect::new(r.x + 8.0 * u, r.y + 1.0, (r.w - 16.0 * u).max(8.0), 3.0 * u);
            canvas.rounded(
                led_r,
                1.5 * u,
                if active || focused { led_col } else { led_col.alpha(90) },
            );

            if focused {
                crate::style::draw_focus_ring(canvas, r, cr, c.accent, &theme, u);
            } else if active {
                canvas.outline(r, cr, 1.5 * u, gold);
            } else {
                canvas.outline(r, cr, 1.0, c.high.alpha(140));
            }

            // Draw switch contents cleanly clipped to visible strip bounds (never blank, never clipped).
            let vis_right = (r.x + r.w).min(slots.x + slots.w);
            if r.x >= slots.x - 1.0 && vis_right > r.x + 18.0 * u {
                let mut tx = r.x + 10.0 * u;
                let mid = r.y + r.h * 0.5 + 1.0 * u;
                if is_fav && tx + icon_s <= vis_right {
                    home.text.draw(
                        canvas,
                        (tx, mid + 4.5 * u),
                        ui::STAR,
                        13.0 * u,
                        Face::Icons,
                        if active { gold_ink } else { c.dim },
                    );
                    tx += icon_s + 4.0 * u;
                } else if let Some(im) = img
                    && tx + icon_s <= vis_right
                {
                    canvas.image(
                        Rect::new(tx, mid - icon_s * 0.5, icon_s, icon_s),
                        im,
                        if active { 1.0 } else { 0.78 },
                    );
                    tx += icon_s + 5.0 * u;
                }
                let cnt_s = cnt.to_string();
                let cw = home.text.width(&cnt_s, 9.2 * u, Face::MonoBold) + 10.0 * u;
                let show_cnt = r.x + r.w <= slots.x + slots.w + 1.0;
                let lbl_room = if show_cnt {
                    (r.x + r.w - cw - 12.0 * u - tx).max(0.0)
                } else {
                    (vis_right - tx - 6.0 * u).max(0.0)
                };
                if lbl_room >= 16.0 * u {
                    let lfit = home.text.fit(&lbl, 11.8 * u, Face::Bold, lbl_room);
                    tx += home.text.draw(
                        canvas,
                        (tx, mid + 4.0 * u),
                        &lfit,
                        11.8 * u,
                        Face::Bold,
                        if active || focused { c.text } else { c.dim },
                    ) + 6.0 * u;
                }
                if show_cnt && tx + cw <= vis_right {
                    let pill = Rect::new(tx, mid - 8.0 * u, cw, 16.0 * u);
                    canvas.rounded(pill, 3.0 * u, if active { c.accent } else { well_bg(&theme) });
                    home.text.draw_centred(
                        canvas,
                        (pill.x + pill.w * 0.5, pill.y + 11.2 * u),
                        &cnt_s,
                        9.2 * u,
                        Face::MonoBold,
                        if active { c.on_accent } else { c.dim },
                    );
                }
            }

            push_clipped_hit(&mut home.hits, r, slots, min_hit, Hit::Tab(at));
        }
        x += w + gap;
    }
    canvas.pop_clip();
}

// ============================================================================
// HANDHELD & MOBILE TOUCH ADAPTATION (PORTRAIT & LANDSCAPE)
// ============================================================================

/// Touch-first responsive KART shell for phones and compact handheld touch viewports.
pub fn draw_mobile(home: &mut Home, canvas: &mut Canvas<'_>, fm: FrameMetrics) {
    let theme = home.theme;
    let c = theme.colours;
    let size = fm.size;
    let safe = fm.safe;
    let u = fm.u;
    let min_touch = 44.0 * u;
    home.last_u = u;
    home.hits.clear();
    home.kart_nav = KartNav::default();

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
    let pad = 10.0 * u;

    // Fill top safe-area notch inset cleanly and draw a single racing stripe at safe.y.
    if safe.y > 0.0 {
        canvas.fill(Rect::new(0.0, 0.0, fm.size.0, safe.y), c.panel);
    }
    let stripe_h = 3.0 * u;
    draw_kart_stripe(canvas, Rect::new(0.0, safe.y, fm.size.0, stripe_h));

    // 1. Compact Marquee Header.
    let top_h = (min_touch + 10.0 * u).max(50.0 * u);
    let top_r = Rect::new(safe.x, safe.y + stripe_h, safe.w, top_h);
    canvas.fill(Rect::new(0.0, safe.y + stripe_h, fm.size.0, top_h), c.panel);
    canvas.hairline_h(0.0, top_r.y + top_r.h - 1.0, fm.size.0, c.high);
    canvas.push_region(UiRegionKind::TopBar, "kart_mobile_header", "KART Header", top_r);

    let cy = top_r.y + top_r.h * 0.5;
    let mut lx = top_r.x + pad;
    let cart_r = Rect::new(lx, cy - 10.5 * u, 20.0 * u, 21.0 * u);
    crate::style::draw_shell_logo(
        canvas,
        &mut home.text,
        cart_r,
        crate::theme::UiStyle::Kart,
        c.accent,
        well_bg(&theme),
        c.text,
        u,
    );
    lx += cart_r.w + 6.0 * u;
    lx += home.text.draw(canvas, (lx, cy + 5.0 * u), "EMUFORGE", 14.0 * u, Face::Bold, c.text)
        + 6.0 * u;
    let pw = home.text.width("KART", 9.0 * u, Face::MonoBold) + 10.0 * u;
    let pr = Rect::new(lx, cy - 8.5 * u, pw, 17.0 * u);
    canvas.rounded(pr, 3.0 * u, c.accent);
    home.text.draw_centred(
        canvas,
        (pr.x + pr.w * 0.5, pr.y + 12.0 * u),
        "KART",
        9.0 * u,
        Face::MonoBold,
        c.on_accent,
    );

    // Right touch buttons: ViewCycle (TopBar 0), Menu (TopBar 1), all >= min_touch.
    let btn_y = cy - min_touch * 0.5;
    let show_menu = !home.picker_hides(Hit::StartMenu);
    let menu_r = Rect::new(top_r.x + top_r.w - pad - min_touch, btn_y, min_touch, min_touch);
    let view_lbl = kart_view_label(home.layout);
    let view_w = (home.text.width(view_lbl, 11.5 * u, Face::Bold) + 34.0 * u).max(min_touch * 1.9);
    let view_right = if show_menu { menu_r.x - 6.0 * u } else { top_r.x + top_r.w - pad };
    let view_r = Rect::new(view_right - view_w, btn_y, view_w, min_touch);

    draw_cab_btn(
        canvas,
        &mut home.text,
        view_r,
        Some(home.layout.icon()),
        view_lbl,
        false,
        home.focus == FocusZone::TopBar(0),
        &theme,
        u,
    );
    home.hits.push((view_r, Hit::ViewCycle));

    if show_menu {
        draw_cab_btn(
            canvas,
            &mut home.text,
            menu_r,
            Some(ui::DOTS),
            "",
            home.start_menu.is_some(),
            home.focus == FocusZone::TopBar(1),
            &theme,
            u,
        );
        home.hits.push((menu_r, Hit::StartMenu));
    }
    home.kart_nav.has_view_tabs = false;
    home.kart_nav.topbar_count = 2;

    // 2. Horizontal Touch Console Switch Deck right below header.
    let deck_h = (min_touch + 10.0 * u).max(50.0 * u);
    let deck_r = Rect::new(safe.x, top_r.y + top_r.h, safe.w, deck_h);
    canvas.fill(Rect::new(0.0, deck_r.y, fm.size.0, deck_h), well_bg(&theme));
    canvas.hairline_h(0.0, deck_r.y + deck_r.h - 1.0, fm.size.0, c.high);
    canvas.push_region(UiRegionKind::Rail, "kart_mobile_deck", "Console Switches", deck_r);
    draw_console_switch_strip(home, canvas, deck_r.inset(4.0 * u), min_touch, min_touch, u);

    // 3. Bottom 4-Tab Thumb Nav Dock + Docked Mobile Launch Bar.
    let nav_h = (min_touch + 16.0 * u).max(56.0 * u);
    let nav_r = Rect::new(safe.x, safe.y + safe.h - nav_h, safe.w, nav_h);
    let show_launch_dock = home.chosen_group().is_some() && home.search.keys.is_none();
    let dock_h = if show_launch_dock { (min_touch + 14.0 * u).max(54.0 * u) } else { 0.0 };
    let dock_r = Rect::new(safe.x, nav_r.y - dock_h, safe.w, dock_h);

    // 4. Main Center Stage (with Search / OSK strips reserved cleanly).
    let mut content = Rect::new(
        safe.x,
        deck_r.y + deck_r.h,
        safe.w,
        (dock_r.y - (deck_r.y + deck_r.h)).max(110.0 * u),
    );
    let strips = reserve_top_strips(home, &mut content, u);

    if !draw_empty_or_no_match(home, canvas, content, u) {
        if home.search.keys.is_some() {
            draw_search_results(home, canvas, content, u);
        } else {
            draw_mobile_content(home, canvas, content, true, min_touch, u);
        }
    }
    draw_top_strips_after(home, canvas, strips, u);

    // 5. Docked Mobile Launch Bar (matches .mobile-launch-dock in kart-hardware-os.html).
    draw_launch_dock(home, canvas, dock_r, min_touch, pad, u);

    // 6. 4-Tab Thumb Dock (`Rack`, `Systems`, `Search`, `Settings`).
    canvas.fill(Rect::new(0.0, nav_r.y, fm.size.0, fm.size.1 - nav_r.y), well_bg(&theme));
    canvas.hairline_h(0.0, nav_r.y, fm.size.0, c.high);
    canvas.push_region(UiRegionKind::BottomBar, "kart_mobile_nav", "Bottom Navigation", nav_r);
    home.kart_nav.has_mobile_dock = true;

    let tabs_nav: Vec<(&str, &str, Hit, bool)> = [
        (
            crate::i18n::t("layouts.rack"),
            ui::GRID,
            Hit::MobileLibraryTab,
            !home.systems_sheet && !home.search.open,
        ),
        (
            crate::i18n::t("common.systems"),
            ui::CONTROLLER,
            Hit::MobileSystemsSheet,
            home.systems_sheet,
        ),
        (crate::i18n::t("common.search"), ui::SEARCH, Hit::Search, home.search.open),
        (crate::i18n::t("common.settings"), ui::GEAR, Hit::Settings, false),
    ]
    .into_iter()
    .filter(|&(_, _, hit, _)| !home.picker_hides(hit))
    .collect();
    let item_w = nav_r.w / tabs_nav.len() as f32;
    for (i, (lbl, ic, hit, active)) in tabs_nav.into_iter().enumerate() {
        let ir = Rect::new(nav_r.x + i as f32 * item_w, nav_r.y, item_w, nav_r.h);
        let fg = if active { kart_gold_ink(c.background) } else { c.dim };
        if active {
            canvas.fill(
                Rect::new(ir.x + 14.0 * u, ir.y, (ir.w - 28.0 * u).max(12.0), 2.5 * u),
                c.accent,
            );
        }
        home.text.draw_centred(
            canvas,
            (ir.x + ir.w * 0.5, ir.y + 24.0 * u),
            ic,
            17.0 * u,
            Face::Icons,
            fg,
        );
        home.text.draw_centred(
            canvas,
            (ir.x + ir.w * 0.5, ir.y + 43.0 * u),
            lbl,
            9.5 * u,
            Face::MonoBold,
            fg,
        );
        home.hits.push((ir, hit));
    }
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
    let gold = kart_gold(c.background);

    if safe.y > 0.0 {
        canvas.fill(Rect::new(0.0, 0.0, fm.size.0, safe.y), c.panel);
    }
    let stripe_h = 3.0 * u;
    draw_kart_stripe(canvas, Rect::new(0.0, safe.y, fm.size.0, stripe_h));

    // Left compact Console Switch Rail (respects left safe-area inset).
    let rail_w = 158.0 * u;
    let rail = Rect::new(safe.x, safe.y + stripe_h, rail_w, (safe.h - stripe_h).max(120.0 * u));
    canvas.fill(Rect::new(0.0, rail.y, safe.x + rail_w, fm.size.1 - rail.y), c.panel);
    canvas.hairline_v(rail.x + rail.w - 1.0, rail.y, rail.h, c.high);
    canvas.push_region(UiRegionKind::Rail, "kart_mobile_rail", "Console Rail", rail);

    // Brand header in left rail.
    let mh = 42.0 * u;
    let lx = rail.x + 10.0 * u;
    let mw =
        home.text.draw(canvas, (lx, rail.y + 26.0 * u), "KART", 14.5 * u, Face::MonoBold, c.accent);
    home.text.draw(
        canvas,
        (lx + mw + 6.0 * u, rail.y + 26.0 * u),
        "RACK",
        11.0 * u,
        Face::Mono,
        c.dim,
    );
    canvas.hairline_h(rail.x, rail.y + mh, rail.w, c.high);

    // Bottom Search & Settings buttons in left rail (both >= min_touch).
    let foot_h = min_touch + 12.0 * u;
    let foot_y = rail.y + rail.h - foot_h;
    canvas.hairline_h(rail.x, foot_y, rail.w, c.high);
    let show_set = !home.picker_hides(Hit::Settings);
    let bw = if show_set { (rail.w - 22.0 * u) * 0.5 } else { rail.w - 16.0 * u };
    let srch_r = Rect::new(rail.x + 8.0 * u, foot_y + 6.0 * u, bw, min_touch);
    let set_r = Rect::new(srch_r.x + bw + 6.0 * u, foot_y + 6.0 * u, bw, min_touch);
    draw_cab_btn(
        canvas,
        &mut home.text,
        srch_r,
        Some(ui::SEARCH),
        "",
        home.search.open,
        false,
        &theme,
        u,
    );
    home.hits.push((srch_r, Hit::Search));
    if show_set {
        draw_cab_btn(canvas, &mut home.text, set_r, Some(ui::GEAR), "", false, false, &theme, u);
        home.hits.push((set_r, Hit::Settings));
    }

    // Scrollable vertical console switches inside rail.
    let list_r = Rect::new(
        rail.x + 6.0 * u,
        rail.y + mh + 6.0 * u,
        rail.w - 12.0 * u,
        (foot_y - (rail.y + mh) - 12.0 * u).max(40.0 * u),
    );
    let tabs = home.tabs();
    let row_h = min_touch;
    let gap = 5.0 * u;
    let step = row_h + gap;
    let whole_h = tabs.len() as f32 * step;
    home.kart_nav.has_deck = true;
    home.kart_nav.deck_vertical = true;
    home.kart_nav.deck_tabs = tabs.len();
    home.mobile_tab_strip = list_r;
    home.tabs_max_scroll = (whole_h - list_r.h).max(0.0);
    home.tabs_moved = home.tabs_moved.clamp(0.0, home.tabs_max_scroll);

    canvas.push_scroll_clip(list_r);
    for (at, &kind) in tabs.iter().enumerate() {
        let ry = list_r.y + at as f32 * step - home.tabs_moved;
        let r = Rect::new(list_r.x, ry, list_r.w, row_h);
        if r.y >= list_r.y - 1.0 && r.y + r.h <= list_r.y + list_r.h + 1.0 {
            let active = at == home.tab;
            let focused = home.focus == FocusZone::Sidebar(at);
            let (lbl, cnt, _, _) = tab_info(home, kind);
            let led = match kind {
                TabKind::Favorites => Rgba::hex(0xf4b938),
                TabKind::All => c.accent,
                TabKind::System(s) => c.system(s),
            };
            canvas.rounded(r, 6.0 * u, if active { c.raised } else { well_bg(&theme) });
            canvas.fill(
                Rect::new(r.x + 2.0, r.y + 6.0 * u, 3.0 * u, r.h - 12.0 * u),
                if active { led } else { led.alpha(90) },
            );
            if focused {
                crate::style::draw_focus_ring(canvas, r, 6.0 * u, c.accent, &theme, u);
            } else if active {
                canvas.outline(r, 6.0 * u, 1.2, gold);
            }
            let cnt_s = cnt.to_string();
            let cw = home.text.width(&cnt_s, 9.5 * u, Face::MonoBold);
            let lfit = home.text.fit(&lbl, 11.5 * u, Face::Bold, (r.w - cw - 24.0 * u).max(24.0));
            let by = r.y + r.h * 0.5 + 4.0 * u;
            home.text.draw(
                canvas,
                (r.x + 11.0 * u, by),
                &lfit,
                11.5 * u,
                Face::Bold,
                if active { c.text } else { c.dim },
            );
            home.text.draw(
                canvas,
                (r.x + r.w - cw - 8.0 * u, by),
                &cnt_s,
                9.5 * u,
                Face::MonoBold,
                c.dim,
            );
            push_clipped_hit(&mut home.hits, r, list_r, min_touch, Hit::Tab(at));
        }
    }
    canvas.pop_clip();

    // Right Main Canvas: compact header + multi-column content.
    let main_x = rail.x + rail.w;
    let main_w = (safe.x + safe.w - main_x).max(200.0 * u);
    let top_h = (min_touch + 6.0 * u).max(46.0 * u);
    let top_r = Rect::new(main_x, safe.y + stripe_h, main_w, top_h);
    canvas.fill(top_r, c.panel);
    canvas.hairline_h(top_r.x, top_r.y + top_r.h - 1.0, top_r.w, c.high);
    canvas.push_region(UiRegionKind::TopBar, "kart_mobile_land_top", "Header", top_r);

    let cy = top_r.y + top_r.h * 0.5;
    let btn_y = cy - min_touch * 0.5;
    let show_menu = !home.picker_hides(Hit::StartMenu);
    let menu_r = Rect::new(top_r.x + top_r.w - 8.0 * u - min_touch, btn_y, min_touch, min_touch);
    let view_lbl = kart_view_label(home.layout);
    let view_w = (home.text.width(view_lbl, 11.5 * u, Face::Bold) + 34.0 * u).max(min_touch * 1.9);
    let view_right = if show_menu { menu_r.x - 6.0 * u } else { top_r.x + top_r.w - 8.0 * u };
    let view_r = Rect::new(view_right - view_w, btn_y, view_w, min_touch);

    let col_name = match home.tabs().get(home.tab).copied() {
        Some(TabKind::Favorites) => "Favorites".to_owned(),
        Some(TabKind::All) => "All Games".to_owned(),
        Some(TabKind::System(s)) => SYSTEMS[s].label.to_owned(),
        None => "Library".to_owned(),
    };
    let title_r = crate::live_rooms::draw_light(home, canvas, view_r.x - 6.0 * u, cy, min_touch, u);
    let title_fit =
        home.text.fit(&col_name, 14.5 * u, Face::Bold, (title_r - top_r.x - 18.0 * u).max(40.0));
    home.text.draw(
        canvas,
        (top_r.x + 12.0 * u, cy + 5.0 * u),
        &title_fit,
        14.5 * u,
        Face::Bold,
        c.text,
    );

    draw_cab_btn(
        canvas,
        &mut home.text,
        view_r,
        Some(home.layout.icon()),
        view_lbl,
        false,
        home.focus == FocusZone::TopBar(0),
        &theme,
        u,
    );
    home.hits.push((view_r, Hit::ViewCycle));
    if show_menu {
        draw_cab_btn(
            canvas,
            &mut home.text,
            menu_r,
            Some(ui::DOTS),
            "",
            home.start_menu.is_some(),
            home.focus == FocusZone::TopBar(1),
            &theme,
            u,
        );
        home.hits.push((menu_r, Hit::StartMenu));
    }
    home.kart_nav.has_view_tabs = false;
    home.kart_nav.topbar_count = 2;

    let show_launch_dock = home.chosen_group().is_some() && home.search.keys.is_none();
    let dock_h = if show_launch_dock { (min_touch + 14.0 * u).max(54.0 * u) } else { 0.0 };
    let dock_r = Rect::new(main_x, safe.y + safe.h - dock_h, main_w, dock_h);
    let mut content = Rect::new(
        main_x,
        top_r.y + top_r.h,
        main_w,
        (dock_r.y - (top_r.y + top_r.h)).max(110.0 * u),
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
    draw_launch_dock(home, canvas, dock_r, min_touch, 10.0 * u, u);
}

/// The launch bar on a phone, with Play, Versions, Favorite and the other actions of the chosen
/// game: the same either way up. A dock without a height is not there.
fn draw_launch_dock(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    dock: Rect,
    min_touch: f32,
    pad: f32,
    u: f32,
) {
    if dock.h <= 0.0 {
        return;
    }
    let Some(group) = home.chosen_group().cloned() else { return };
    let theme = home.theme;
    let c = theme.colours;
    let game = home.entry(group.chosen()).clone();
    let display = home.display_name(&game);
    let sys = &SYSTEMS[game.system];
    let core = crate::games::player_for(game.system, &game.path).name();
    let is_fav = home.is_group_favorite(&group);

    canvas.fill(dock, c.panel);
    canvas.fill(Rect::new(dock.x, dock.y, dock.w, 2.0), kart_gold(c.background));
    canvas.push_region(UiRegionKind::Details, "kart_mobile_launch_dock", "Launch Bar", dock);

    let gap = 6.0 * u;
    let (primary_hit, primary_lbl) = home.primary_launch();
    let mut items: Vec<(Option<&str>, &str, bool, Hit, bool)> =
        vec![(Some(ui::PLAY), primary_lbl, true, primary_hit, home.focus == FocusZone::Details(0))];
    for (lbl, hit, slot) in home.extra_launch_buttons() {
        items.push((None, lbl, false, hit, home.focus == FocusZone::Launch(slot)));
    }
    let (_, west_short, _) = home.west_action_label();
    let west_mob = if west_short == "Versions" { "Ver" } else { west_short };
    items.extend([
        (None, west_mob, false, Hit::Versions, home.focus == FocusZone::Details(1)),
        (Some(ui::STAR), "", is_fav, Hit::DetailFavorite, home.focus == FocusZone::Details(2)),
        (Some(ui::DOTS), "", false, Hit::DetailActions, home.focus == FocusZone::Details(3)),
    ]);
    items.retain(|&(_, _, _, hit, _)| !home.picker_hides(hit));
    let mut widths: Vec<f32> = items
        .iter()
        .map(|(_, lbl, _, hit, _)| match *hit {
            Hit::DetailPlay => (68.0 * u).max(min_touch * 1.4),
            Hit::DetailStream | Hit::DetailMultiStream => (62.0 * u).max(min_touch * 1.25),
            Hit::Versions => (44.0 * u).max(min_touch),
            _ if lbl.is_empty() => min_touch,
            _ => (48.0 * u).max(min_touch),
        })
        .collect();
    let gaps = gap * (widths.len().saturating_sub(1)) as f32;
    let least: Vec<f32> = items
        .iter()
        .zip(&widths)
        .map(|((icon, lbl, ..), w)| {
            let icon = if icon.is_some() { 22.0 * u } else { 0.0 };
            let words = home.text.width(lbl, 14.0 * u, Face::Bold) + icon + 8.0 * u;
            if lbl.is_empty() { 34.0 * u } else { words }.min(*w)
        })
        .collect();
    crate::style::squeeze(&mut widths, &least, dock.w - pad * 2.0 - gaps);
    let actions_w = widths.iter().sum::<f32>() + gaps;
    let right = dock.x + dock.w - pad;
    let at = ((right - actions_w).max(dock.x + pad), dock.y + (dock.h - min_touch) * 0.5);
    let (places, _) = crate::style::flow(&widths, at, actions_w + 1.0, min_touch, gap);
    for (i, (icon, label, lit, hit, focused)) in items.into_iter().enumerate() {
        let launches = !lit && matches!(hit, Hit::DetailStream | Hit::DetailMultiStream);
        let theme = if launches { crate::style::launch_theme(&theme) } else { theme };
        crate::style::draw_button(
            canvas,
            &mut home.text,
            places[i],
            icon,
            label,
            lit,
            focused,
            &theme,
            u,
        );
        home.hits.push((places[i], hit));
    }

    let tx = dock.x + pad;
    let tw = places[0].x - tx - 8.0 * u;
    if tw >= 40.0 * u {
        let tfit = home.text.fit(&display, 13.0 * u, Face::Bold, tw);
        home.text.draw(canvas, (tx, dock.y + 22.0 * u), &tfit, 13.0 * u, Face::Bold, c.text);
        let sub = format!("{} · {}", sys.label, core);
        let sfit = home.text.fit(&sub, 9.5 * u, Face::Mono, tw);
        home.text.draw(canvas, (tx, dock.y + 39.0 * u), &sfit, 9.5 * u, Face::Mono, c.dim);
    }

    home.kart_nav.has_details = true;
    home.kart_nav.details_below = true;
    home.kart_nav.details_max = 3;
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
    let light = is_light(c.background);
    let gold = kart_gold(c.background);
    let shown = home.visible();

    match home.layout {
        Layout::Tiles => {
            // Mobile Illuminated Physical Shelves (2-col portrait, 3-4 col landscape) with shelf ledges!
            canvas.push_region(
                UiRegionKind::Library,
                "kart_mobile_rack",
                "Cartridge Shelves",
                area,
            );
            let pad = 10.0 * u;
            let inner = Rect::new(
                area.x + pad,
                area.y + 8.0 * u,
                (area.w - pad * 2.0).max(160.0 * u),
                (area.h - 14.0 * u).max(100.0 * u),
            );
            let cols: usize = if portrait {
                2
            } else if inner.w >= 540.0 * u {
                4
            } else {
                3
            };
            let col_gap = 10.0 * u;
            let sp = 6.0 * u;
            let card_w =
                ((inner.w - sp * 2.0 - col_gap * (cols - 1) as f32) / cols as f32).max(min_touch);
            let art_h =
                (card_w * 1.18).clamp(96.0 * u, if portrait { 164.0 * u } else { 142.0 * u });
            let cap_h = 32.0 * u;
            let ledge_h = 10.0 * u;
            let tier_h = 8.0 * u + art_h + 5.0 * u + cap_h + 5.0 * u + ledge_h + 10.0 * u;

            let rows_fit = ((inner.h + 10.0 * u) / tier_h).floor().max(1.0) as usize;
            let total_rows = shown.len().div_ceil(cols);
            home.seen = (rows_fit, cols);
            let max_top = total_rows.saturating_sub(rows_fit) as f32;
            home.games_max_top = max_top;
            home.top = home.top.clamp(0.0, max_top);
            home.scroll_step_px = tier_h;

            canvas.push_scroll_clip(area);
            let first_row = home.top.floor().max(0.0) as usize;
            let start_row = first_row.saturating_sub(2);
            let end_row = (first_row + rows_fit + 4).min(total_rows);
            for row_i in start_row..end_row {
                let ty = inner.y + (row_i as f32 - home.top) * tier_h - home.games_over.offset;
                let r_start = row_i * cols;
                let r_end = (r_start + cols).min(shown.len());
                let bay_h = 8.0 * u + art_h + 5.0 * u + cap_h + 5.0 * u;
                let glow = if light { Rgba(255, 255, 255, 84) } else { Rgba(244, 185, 56, 16) };
                canvas.rounded_grad_v(
                    Rect::new(inner.x, ty, inner.w, bay_h),
                    6.0 * u,
                    glow,
                    glow.alpha(0),
                );
                for col_i in 0..(r_end - r_start) {
                    let pos = r_start + col_i;
                    let cx = inner.x + sp + col_i as f32 * (card_w + col_gap);
                    let active = pos == home.chosen;
                    let focused = active && matches!(home.focus, FocusZone::Games);
                    let lift = if active { 4.0 * u } else { 0.0 };
                    let cr = Rect::new(cx, ty + 8.0 * u - lift, card_w, art_h + 5.0 * u + cap_h);
                    draw_shelf_cartridge(
                        home, canvas, cr, art_h, cap_h, shown[pos], pos, active, focused, area,
                        min_touch, u,
                    );
                }
                draw_shelf_ledge(
                    canvas,
                    Rect::new(inner.x, ty + bay_h, inner.w, ledge_h),
                    light,
                    gold,
                    &theme,
                    u,
                );
            }
            canvas.pop_clip();
        }
        Layout::Showcase => {
            // Mobile Marquee: Compact Hero Lightbox above horizontal Cartridge Caddy strip.
            let pad = 10.0 * u;
            let caddy_h = if portrait {
                (area.h * 0.44).clamp(150.0 * u, 196.0 * u)
            } else {
                (area.h * 0.50).clamp(118.0 * u, 156.0 * u)
            };
            let lb = Rect::new(
                area.x + pad,
                area.y + 8.0 * u,
                (area.w - pad * 2.0).max(160.0 * u),
                (area.h - caddy_h - 20.0 * u).max(100.0 * u),
            );
            canvas.push_region(
                UiRegionKind::Details,
                "kart_mobile_marquee",
                "Marquee Lightbox",
                lb,
            );
            if let Some(group) = home.chosen_group().cloned() {
                let game = home.entry(group.chosen()).clone();
                let display = home.display_name(&game);
                let (facts, _) = home.facts_of(&game);
                let (hero_img, _, _, _) = home.artwork_of(&game);
                let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
                let sys = &SYSTEMS[game.system];
                let r = 9.0 * u;
                canvas.rounded(lb, r, Rgba::hex(0x0d0b12));
                if let Some(himg) = hero_img.as_deref() {
                    let (under, under_r) =
                        (lb.inset(crate::draw::UNDER_SHADES), r - crate::draw::UNDER_SHADES);
                    canvas.image_rounded(under, under_r, himg, 1.0, true);
                    canvas.rounded_grad_v(lb, r, Rgba(13, 10, 17, 36), Rgba(13, 10, 17, 232));
                } else {
                    canvas.rounded_grad_v(lb, r, Rgba::hex(0x1f1a29), Rgba::hex(0x0e0c14));
                    canvas.fill(
                        Rect::new(lb.x + 2.0, lb.y + 2.0, lb.w - 4.0, 3.0 * u),
                        c.system(game.system),
                    );
                }
                canvas.outline(lb, r, 1.5, c.high);
                let li = lb.inset(12.0 * u);
                let sub = year
                    .map(|yr| format!("{} · {yr}", sys.label.to_ascii_uppercase()))
                    .unwrap_or_else(|| sys.label.to_ascii_uppercase());
                home.text.draw(
                    canvas,
                    (li.x, li.y + 12.0 * u),
                    &sub,
                    9.5 * u,
                    Face::MonoBold,
                    Rgba::hex(0xf4b938),
                );
                let tfit = home.text.fit(&display, 18.0 * u, Face::Bold, li.w);
                home.text.draw(
                    canvas,
                    (li.x, li.y + li.h - 6.0 * u),
                    &tfit,
                    18.0 * u,
                    Face::Bold,
                    Rgba::hex(0xfffaf0),
                );
            }
            let caddy = Rect::new(lb.x, lb.y + lb.h + 8.0 * u, lb.w, caddy_h);
            draw_cartridge_caddy(home, canvas, caddy, (area.x, area.x + area.w), min_touch, u);
        }
        Layout::List => {
            draw_spines_list(home, canvas, area, min_touch, u);
        }
        Layout::Compact => {
            // Mobile touch-friendly Catalog rows (>= min_touch height).
            canvas.push_region(UiRegionKind::Library, "kart_mobile_catalog", "Catalog", area);
            let inner = area.inset(10.0 * u);
            let row_h = (min_touch + 10.0 * u).max(50.0 * u);
            let gap = 6.0 * u;
            let step = row_h + gap;
            let rows_fit = ((inner.h + gap) / step).floor().max(1.0) as usize;
            home.seen = (rows_fit, 1);
            let max_top = shown.len().saturating_sub(rows_fit) as f32;
            home.games_max_top = max_top;
            home.top = home.top.clamp(0.0, max_top);
            home.scroll_step_px = step;

            canvas.push_scroll_clip(area);
            let first = home.top.floor().max(0.0) as usize;
            let start = first.saturating_sub(2);
            let end = (first + rows_fit + 4).min(shown.len());
            for (pos, &group_at) in shown.iter().enumerate().take(end).skip(start) {
                let ry = inner.y + (pos as f32 - home.top) * step - home.games_over.offset;
                let row = Rect::new(inner.x, ry, inner.w, row_h);
                if row.y + row.h <= area.y - 16.0 * u || row.y >= area.y + area.h + 16.0 * u {
                    continue;
                }
                let active = pos == home.chosen;
                let group = home.groups[group_at].clone();
                let entry = home.entry(group.chosen()).clone();
                let display = home.display_name(&entry);
                let facts = home.facts_only_of(&entry);
                let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
                let sys = &SYSTEMS[entry.system];

                canvas.rounded(row, 6.0 * u, if active { c.raised } else { c.panel });
                canvas.outline(
                    row,
                    6.0 * u,
                    if active { 1.5 } else { 1.0 },
                    if active { gold } else { c.high },
                );
                let th = Rect::new(row.x + 8.0 * u, row.y + 6.0 * u, 30.0 * u, row.h - 12.0 * u);
                draw_mini_thumb(home, canvas, th, &entry, 4.0 * u, u);

                let mut rx = row.x + row.w - 10.0 * u;
                if let Some(st) = stage {
                    let lbl = st.words().to_ascii_uppercase();
                    let sw = home.text.width(&lbl, 9.0 * u, Face::MonoBold) + 20.0 * u;
                    let drawn = draw_compat_seal(
                        canvas,
                        &mut home.text,
                        rx - sw,
                        row.y + row.h * 0.5,
                        sw + 2.0,
                        st,
                        &theme,
                        u,
                    );
                    if drawn > 0.0 {
                        rx -= drawn + 8.0 * u;
                    }
                }
                let tx = th.x + th.w + 10.0 * u;
                let tw = (rx - tx).max(40.0 * u);
                let tfit = home.text.fit(&display, 13.0 * u, Face::Bold, tw);
                home.text.draw(canvas, (tx, row.y + 21.0 * u), &tfit, 13.0 * u, Face::Bold, c.text);
                let sub = format!("{} · {}", sys.label, bytes(entry.size));
                let sfit = home.text.fit(&sub, 9.5 * u, Face::Mono, tw);
                home.text.draw(canvas, (tx, row.y + 38.0 * u), &sfit, 9.5 * u, Face::Mono, c.dim);
                push_clipped_hit(&mut home.hits, row, area, min_touch, Hit::Game(pos));
            }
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
    let gold = kart_gold(c.background);
    let safe = fm.safe;
    let u = fm.u;

    canvas.fill(Rect::new(0.0, 0.0, fm.size.0, fm.size.1), c.shade);
    home.hits.push((Rect::new(0.0, 0.0, fm.size.0, fm.size.1), Hit::MobileSystemsClose));

    let mw = (safe.w - 24.0 * u).min(420.0 * u);
    let mh = (safe.h * 0.72).clamp(240.0 * u, 520.0 * u);
    let modal = Rect::new(safe.x + (safe.w - mw) * 0.5, safe.y + (safe.h - mh) * 0.5, mw, mh);
    crate::style::draw_surface(canvas, modal, &theme, u, c.panel, true);
    canvas.outline(modal, 9.0 * u, 1.5, gold);
    canvas.push_region(UiRegionKind::Modal, "kart_systems_sheet", "Systems", modal);

    let hdr_h = (min_touch + 8.0 * u).max(48.0 * u);
    home.text.draw(
        canvas,
        (modal.x + 14.0 * u, modal.y + hdr_h * 0.5 + 5.0 * u),
        "CONSOLES",
        13.5 * u,
        Face::MonoBold,
        kart_gold_ink(c.background),
    );
    let close_r = Rect::new(
        modal.x + modal.w - min_touch - 8.0 * u,
        modal.y + (hdr_h - min_touch) * 0.5,
        min_touch,
        min_touch,
    );
    draw_cab_btn(canvas, &mut home.text, close_r, Some(ui::CLOSE), "", false, false, &theme, u);
    home.hits.push((close_r, Hit::MobileSystemsClose));
    canvas.hairline_h(modal.x, modal.y + hdr_h, modal.w, c.high);

    let body = Rect::new(
        modal.x + 12.0 * u,
        modal.y + hdr_h + 10.0 * u,
        modal.w - 24.0 * u,
        (modal.h - hdr_h - 20.0 * u).max(80.0 * u),
    );
    let tabs = home.tabs();
    let row_h = (min_touch + 4.0 * u).max(44.0 * u);
    let gap = 6.0 * u;
    let step = row_h + gap;
    let total_h = tabs.len() as f32 * step;
    home.systems_sheet_max = (total_h - body.h).max(0.0);
    home.systems_sheet_scroll = home.systems_sheet_scroll.clamp(0.0, home.systems_sheet_max);

    canvas.push_scroll_clip(body);
    for (at, &kind) in tabs.iter().enumerate() {
        let ry = body.y + at as f32 * step
            - (home.systems_sheet_scroll + home.systems_sheet_over.offset);
        let r = Rect::new(body.x, ry, body.w, row_h);
        if r.y + r.h > body.y && r.y < body.y + body.h {
            let active = at == home.tab;
            let (lbl, cnt, _, _) = tab_info(home, kind);
            let led = match kind {
                TabKind::Favorites => Rgba::hex(0xf4b938),
                TabKind::All => c.accent,
                TabKind::System(s) => c.system(s),
            };
            canvas.rounded(r, 6.0 * u, if active { c.raised } else { well_bg(&theme) });
            canvas.fill(Rect::new(r.x + 2.0, r.y + 6.0 * u, 3.5 * u, r.h - 12.0 * u), led);
            if active {
                canvas.outline(r, 6.0 * u, 1.5, gold);
            }
            if r.y >= body.y - 1.0 && r.y + r.h <= body.y + body.h + 1.0 {
                let by = r.y + r.h * 0.5 + 4.5 * u;
                home.text.draw(canvas, (r.x + 14.0 * u, by), &lbl, 13.0 * u, Face::Bold, c.text);
                let cnt_s = format!("{cnt}");
                let cw = home.text.width(&cnt_s, 10.5 * u, Face::MonoBold);
                home.text.draw(
                    canvas,
                    (r.x + r.w - cw - 12.0 * u, by),
                    &cnt_s,
                    10.5 * u,
                    Face::MonoBold,
                    c.dim,
                );
            }
            push_clipped_hit(&mut home.hits, r, body, min_touch, Hit::MobileSystemPick(at));
        }
    }
    canvas.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ThemeSpec, UiStyle};

    /// A button with an icon and no words has the icon in its middle.
    #[test]
    fn an_icon_alone_is_in_the_middle_of_its_button() {
        for style in [UiStyle::Deck, UiStyle::Kart, UiStyle::Folio, UiStyle::Forge01] {
            let theme = ThemeSpec { style, ..ThemeSpec::default() }.resolve(Some(true), None);
            for icon in [ui::STAR, ui::DOTS, ui::LIST] {
                for (cab, r) in [
                    (false, Rect::new(20.0, 20.0, 80.0, 60.0)),
                    (true, Rect::new(20.0, 20.0, 60.0, 60.0)),
                ] {
                    let mut pixels = vec![0u8; 120 * 100 * 4];
                    let mut canvas = Canvas::new(&mut pixels, (120, 100));
                    let mut text = crate::draw::Text::new();
                    if cab {
                        let icon = Some(icon);
                        draw_cab_btn(
                            &mut canvas,
                            &mut text,
                            r,
                            icon,
                            "",
                            false,
                            false,
                            &theme,
                            2.0,
                        );
                    } else {
                        let (icon, u) = (Some(icon), 2.0);
                        let c = &mut canvas;
                        crate::style::draw_button(
                            c, &mut text, r, icon, "", false, false, &theme, u,
                        );
                    }
                    let ground = pixels[(30 * 120 + 35) * 4];
                    let ink =
                        (28..72usize).flat_map(|y| (28..r.w as usize + 12).map(move |x| (x, y)));
                    let ink: Vec<_> = ink
                        .filter(|(x, y)| pixels[(y * 120 + x) * 4].abs_diff(ground) > 60)
                        .collect();
                    let (x0, x1) = (
                        ink.iter().map(|p| p.0).min().unwrap(),
                        ink.iter().map(|p| p.0).max().unwrap(),
                    );
                    let (y0, y1) = (
                        ink.iter().map(|p| p.1).min().unwrap(),
                        ink.iter().map(|p| p.1).max().unwrap(),
                    );
                    let dx = (x0 + x1 + 1) as f32 / 2.0 - r.x - r.w / 2.0;
                    let dy = (y0 + y1 + 1) as f32 / 2.0 - r.y - r.h / 2.0;
                    // The lip under some buttons takes a little of their height.
                    assert!(
                        dx.abs() <= 1.0 && dy.abs() <= 2.5,
                        "{style:?} {icon:?} {cab}: {dx}, {dy}"
                    );
                }
            }
        }
    }
}
