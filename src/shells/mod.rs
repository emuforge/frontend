//! **Four distinct desktop UI shells** (`DECK`, `KART`, `FOLIO`, `FORGE-01`), each implementing
//! its own spatial architecture, navigation chrome, typography, and view compositions on top of
//! [`crate::home::Home`]'s shared library, metadata, controller, and saves state.

pub(crate) mod deck;
pub(crate) mod folio;
pub(crate) mod forge01;
pub(crate) mod kart;

use crate::SYSTEMS;
use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::home::{Hit, Home, Layout, TabKind, short_system_code};
use crate::library::Entry;
use crate::meta::Meta;
use crate::meta_ui;
use crate::theme::{Theme, UiStyle};

/// Technical hardware bus identifier displayed in KART and FORGE-01 spec plates.
#[must_use]
pub fn console_bus_code(folder: &str) -> &'static str {
    match folder {
        "nes" => "NES-6502",
        "snes" => "SFC-816",
        "md" => "MD-68K",
        "n64" => "N64-RCP",
        "psx" => "PSX-R3K",
        "ps2" => "PS2-EE",
        "dc" => "DC-SH4",
        "gc" => "GC-GEKKO",
        "gba" => "GBA-ARM",
        "gb" => "DMG-LR35",
        "nds" => "NDS-ARM9",
        "xbox" => "XBX-NV2A",
        "sms" => "SMS-Z80",
        "sg1000" => "SG-Z80",
        "pcengine" => "PCE-6280",
        "neogeo" => "MVS-68K",
        "ngp" => "NGP-TLCS",
        "wonderswan" => "WS-V30MZ",
        "lynx" => "LNX-SUZY",
        "atari2600" => "VCS-6507",
        "colecovision" => "CV-Z80",
        "intellivision" => "INT-1610",
        "odyssey2" => "O2-8048",
        "vectrex" => "VEX-6809",
        "arcade" => "JAMMA",
        "nx2" => "NX2-T239",
        _ => "EMU-CORE",
    }
}

/// Returns the user-facing view label for `layout` inside the active [`UiStyle`] shell.
#[must_use]
pub(crate) fn shell_layout_label(style: UiStyle, layout: Layout) -> &'static str {
    match style {
        UiStyle::Deck => deck::deck_view_label(layout),
        UiStyle::Folio => folio::folio_view_label(layout),
        UiStyle::Kart => kart::kart_view_label(layout),
        UiStyle::Forge01 => layout.label(),
    }
}

/// Top-level desktop renderer dispatching to the active [`UiStyle`] shell.
pub fn draw_desktop(home: &mut Home, canvas: &mut Canvas<'_>) {
    let size = canvas.size();
    let u = Home::unit(size);
    home.hits.clear();
    home.systems_sheet = false;
    home.scroll_step_px = match home.layout {
        Layout::List => 64.0 * u,
        Layout::Tiles => 250.0 * u,
        Layout::Showcase => 160.0 * u,
        Layout::Compact => 38.0 * u,
    };

    let theme = home.theme;
    let active_sys_col = home
        .chosen_group()
        .map(|g| theme.colours.system(g.system))
        .or_else(|| home.active_tab_system().map(|s| theme.colours.system(s)))
        .unwrap_or(theme.colours.accent);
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

    let overlay_area = match theme.style {
        UiStyle::Deck => deck::draw(home, canvas, u),
        UiStyle::Kart => kart::draw(home, canvas, u),
        UiStyle::Folio => folio::draw(home, canvas, u),
        UiStyle::Forge01 => forge01::draw(home, canvas, u),
    };

    draw_overlays(home, canvas, overlay_area, u);
}

pub(crate) use crate::meta_ui::ScanBanner;

/// Reserved rects for top/bottom search and scrape chrome drawn on top of the active view.
pub(crate) struct TopStrips {
    scan: Option<(Rect, ScanBanner)>,
    search: Option<Rect>,
    keys: Option<Rect>,
}

/// Reserves layout rects for the active scrape banner, search bar, and gamepad on-screen keyboard,
/// shrinking `content` cleanly before the shell draws its main view. Call [`draw_top_strips_after`]
/// after drawing the main view so search chrome and the OSK are never covered by backdrops or cards.
pub(crate) fn reserve_top_strips(home: &Home, content: &mut Rect, u: f32) -> TopStrips {
    let mut strips = TopStrips { scan: None, search: None, keys: None };
    if let Some(progress) = scan_of(home) {
        let h = meta_ui::SCAN_STRIP_H * u;
        let bar = Rect::new(content.x + 16.0 * u, content.y + 4.0 * u, content.w - 32.0 * u, h);
        strips.scan = Some((bar, progress));
        content.y += h + 8.0 * u;
        content.h = (content.h - h - 8.0 * u).max(60.0 * u);
    }

    if home.search.open || !home.search.query.is_empty() {
        let bar =
            Rect::new(content.x + 16.0 * u, content.y + 4.0 * u, content.w - 32.0 * u, 46.0 * u);
        strips.search = Some(bar);
        content.y += 54.0 * u;
        content.h = (content.h - 54.0 * u).max(60.0 * u);
    }

    if home.search.keys.is_some() {
        let height = (4.0 * 50.0 * u + 44.0 * u).min(content.h * 0.62);
        content.h = (content.h - height - 6.0 * u).max(60.0 * u);
        let keys = Rect::new(content.x, content.y + content.h + 6.0 * u, content.w, height);
        strips.keys = Some(keys);
    }
    strips
}

/// Draws the previously reserved scrape banner, search bar, and gamepad on-screen keyboard cleanly
/// on top of the view so backdrops and cards never obscure them.
pub(crate) fn draw_top_strips_after(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    strips: TopStrips,
    u: f32,
) {
    if let Some((bar, progress)) = strips.scan {
        draw_scan(home, canvas, bar, &progress, u);
    }

    if let Some(bar) = strips.search {
        home.draw_search_bar(canvas, bar, u);
    }

    if let Some(keys) = strips.keys {
        home.draw_keyboard(canvas, keys, u);
    }
}

/// Compact live search results view shown between the search bar and gamepad OSK across all four
/// desktop shells so controller search never collides with full-height Hero or Split layouts.
pub(crate) fn draw_search_results(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let shown = home.visible();
    let pad_x = 24.0 * u;
    let hdr_h = 26.0 * u;
    let c = home.theme.colours;
    let light = crate::style::is_light(c.background);
    let glass = if light { Rgba(255, 255, 255, 212) } else { Rgba(15, 22, 38, 198) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 28) };

    // Compact header line: `SEARCH RESULTS  [N MATCHES]`
    let hx = area.x + pad_x;
    let hy = area.y + hdr_h * 0.5 + 4.0 * u;
    let tw = home.text.draw(
        canvas,
        (hx, hy),
        crate::i18n::t("home.search.results_heading"),
        12.0 * u,
        Face::Bold,
        c.dim,
    );
    let cnt_lbl = if shown.len() == 1 {
        crate::i18n::t("home.search.one_match").to_owned()
    } else {
        crate::i18n::tf("home.search.n_matches", &[("count", &shown.len().to_string())])
    };
    let cw = home.text.width(&cnt_lbl, 10.5 * u, Face::MonoBold) + 14.0 * u;
    let cr = Rect::new(hx + tw + 10.0 * u, area.y + (hdr_h - 19.0 * u) * 0.5, cw, 19.0 * u);
    canvas.rounded(cr, 9.5 * u, c.raised.alpha(200));
    home.text.draw_centred(
        canvas,
        (cr.x + cr.w * 0.5, cr.y + 13.0 * u),
        &cnt_lbl,
        10.5 * u,
        Face::MonoBold,
        c.dim,
    );

    let list_area = Rect::new(
        area.x + pad_x,
        area.y + hdr_h + 6.0 * u,
        (area.w - pad_x * 2.0).max(120.0 * u),
        (area.h - hdr_h - 10.0 * u).max(52.0 * u),
    );
    canvas.clip(list_area);

    let cols = if list_area.w >= 760.0 * u { 2 } else { 1 };
    let gap = 10.0 * u;
    let row_h = 58.0 * u;
    let col_w = (list_area.w - gap * (cols - 1) as f32) / cols as f32;
    let step_y = row_h + gap;
    let rows_fit = ((list_area.h + gap) / step_y).floor().max(1.0) as usize;
    home.seen = (rows_fit, cols);
    let max_top = shown.len().div_ceil(cols).saturating_sub(rows_fit) as f32;
    home.top = home.top.clamp(0.0, max_top);
    let first_row = home.top.floor() as usize;
    let start_idx = first_row * cols;

    for (pos, &group_at) in shown.iter().enumerate().skip(start_idx).take((rows_fit + 1) * cols) {
        let vis = pos - start_idx;
        let r_idx = vis / cols;
        let c_idx = vis % cols;
        let x = list_area.x + c_idx as f32 * (col_w + gap);
        let y = list_area.y + r_idx as f32 * step_y;
        let row = Rect::new(x, y, col_w, row_h);
        if row.y + row.h > list_area.y + list_area.h + 1.0 {
            break;
        }
        let active = pos == home.chosen;
        let group = home.groups[group_at].clone();
        let entry = home.entry(group.chosen()).clone();
        let sys = &SYSTEMS[entry.system];

        canvas.rounded(row, 12.0 * u, if active { c.raised } else { glass });
        canvas.outline(
            row,
            12.0 * u,
            if active { 2.0 * u } else { 1.0 },
            if active { c.accent } else { border },
        );

        let th = row.h - 12.0 * u;
        let tw_thumb = (th * 0.78).max(34.0 * u);
        let thumb = Rect::new(row.x + 8.0 * u, row.y + 6.0 * u, tw_thumb, th);
        draw_mini_thumb(home, canvas, thumb, &entry, 7.0 * u, u);

        let play_w = 72.0 * u;
        let play_h = 30.0 * u;
        let play_r = Rect::new(
            row.x + row.w - play_w - 10.0 * u,
            row.y + (row.h - play_h) * 0.5,
            play_w,
            play_h,
        );
        canvas.rounded(play_r, 9.0 * u, c.accent);
        home.text.draw_centred(
            canvas,
            (play_r.x + play_r.w * 0.5, play_r.y + play_h * 0.5 + 4.2 * u),
            crate::i18n::t("common.play"),
            12.0 * u,
            Face::Bold,
            c.on_accent,
        );

        let tx = thumb.x + thumb.w + 10.0 * u;
        let max_tw = (play_r.x - tx - 10.0 * u).max(40.0 * u);
        let name = home.display_name(&entry);
        let tfit = home.text.fit(&name, 14.0 * u, Face::Bold, max_tw);
        home.text.draw(canvas, (tx, row.y + 24.0 * u), &tfit, 14.0 * u, Face::Bold, c.text);
        let sub = format!("{}  ·  {}", sys.label, short_system_code(sys.folder));
        let sfit = home.text.fit(&sub, 11.5 * u, Face::Regular, max_tw);
        home.text.draw(canvas, (tx, row.y + 43.0 * u), &sfit, 11.5 * u, Face::Regular, c.dim);

        let y0 = row.y.max(list_area.y);
        let y1 = (row.y + row.h).min(list_area.y + list_area.h);
        if y1 > y0 {
            home.hits.push((Rect::new(row.x, y0, play_r.x - row.x, y1 - y0), Hit::Game(pos)));
            home.hits.push((
                Rect::new(play_r.x, y0, row.x + row.w - play_r.x, y1 - y0),
                Hit::GamePlay(pos),
            ));
        }
    }
    canvas.unclip();
}

/// Draws shared modal overlays (Info, Start Menu, Versions, Context Menu, Edit, Re-search, Quit).
pub(crate) fn draw_overlays(home: &mut Home, canvas: &mut Canvas<'_>, overlay: Rect, u: f32) {
    let size = canvas.size();
    let theme = home.theme;
    if theme.style == UiStyle::Forge01 {
        canvas.set_radius_cap(Some(3.0 * u));
    }
    if home.info_overlay.is_some() {
        home.draw_info_overlay(canvas, overlay, u);
    }
    if !home.has_modal()
        && let Some(badge) = home.mode_badge_label()
    {
        let c = home.theme.colours;
        let pad_x = 12.0 * u;
        let bh = 24.0 * u;
        let bw = home.text.width(&badge, 11.0 * u, Face::Bold) + pad_x * 2.0;
        let br = Rect::new(
            overlay.x + overlay.w - bw - 18.0 * u,
            overlay.y + overlay.h - bh - 14.0 * u,
            bw,
            bh,
        );
        canvas.rounded(br, bh * 0.5, c.accent);
        home.text.draw_centred(
            canvas,
            (br.x + br.w * 0.5, br.y + br.h * 0.5 + 3.5 * u),
            &badge,
            11.0 * u,
            Face::Bold,
            c.on_accent,
        );
    }
    if home.start_menu.is_some() {
        home.draw_start_menu(canvas, overlay, u);
    }
    if home.versions.is_some() {
        home.draw_versions(canvas, overlay, u);
    }
    if let Some(menu) = home.context.clone() {
        let touch = home.is_mobile_mode().then_some(overlay);
        let mut chits = Vec::new();
        meta_ui::draw_context_menu(
            canvas,
            &mut home.text,
            &theme,
            u,
            Rect::new(0.0, 0.0, size.0, size.1),
            &menu,
            touch,
            &mut chits,
        );
        for (r, h) in chits {
            home.hits.push((r, Hit::Context(h)));
        }
    }
    if let Some(modal) = home.edit_modal.clone() {
        let mut ehits = Vec::new();
        meta_ui::draw_edit_modal(canvas, &mut home.text, &theme, u, overlay, &modal, &mut ehits);
        for (r, h) in ehits {
            home.hits.push((r, Hit::Edit(h)));
        }
    }
    if let Some(modal) = home.research_modal.clone() {
        let mut rhits = Vec::new();
        meta_ui::draw_research_modal(
            canvas,
            &mut home.text,
            &theme,
            u,
            overlay,
            &modal,
            &mut rhits,
        );
        for (r, h) in rhits {
            home.hits.push((r, Hit::Research(h)));
        }
    }
    if let Some(modal) = home.identify_modal.clone() {
        let mut ihits = Vec::new();
        meta_ui::draw_identify_modal(
            canvas,
            &mut home.text,
            &theme,
            u,
            overlay,
            &modal,
            home.library.is_working(),
            &mut ihits,
        );
        for (r, h) in ihits {
            home.hits.push((r, Hit::Identify(h)));
        }
    }
    if let Some(mut modal) = home.art_modal.take() {
        let mut ahits = Vec::new();
        meta_ui::draw_art_modal(canvas, &mut home.text, &theme, u, overlay, &mut modal, &mut ahits);
        for (r, h) in ahits {
            home.hits.push((r, Hit::Art(h)));
        }
        home.art_modal = Some(modal);
    }
    home.draw_transfer(canvas, overlay, u);
    home.draw_letter(canvas, overlay, u);
    let full = Rect::new(0.0, 0.0, size.0, size.1);
    home.draw_save_picker(canvas, full, overlay, u);
    crate::live_rooms::draw(home, canvas, full, overlay, u);
    if let Some((said, _)) = &home.said
        && !matches!(theme.style, UiStyle::Deck | UiStyle::Forge01)
        && !(matches!(theme.style, UiStyle::Folio | UiStyle::Kart) && !home.is_mobile_mode())
    {
        let c = home.theme.colours;
        let max_w = (size.0 * 0.62).clamp(240.0 * u, 620.0 * u);
        let fit = home.text.fit(said, 13.5 * u, Face::Bold, max_w - 32.0 * u);
        let tw = home.text.width(&fit, 13.5 * u, Face::Bold);
        let pw = (tw + 34.0 * u).min(max_w);
        let ph = 34.0 * u;
        // Over the bottom bar, and KART's buttons to play.
        let bars = if theme.style == UiStyle::Kart { 136.0 } else { 80.0 };
        let y = size.1 - home.display.insets[3] - (bars + 10.0) * u - ph;
        let pill = Rect::new((size.0 - pw) * 0.5, y, pw, ph);
        canvas.rounded(pill, ph * 0.5, c.panel.alpha(242));
        canvas.outline(pill, ph * 0.5, 1.2, c.accent);
        home.text.draw_centred(
            canvas,
            (pill.x + pill.w * 0.5, pill.y + ph * 0.5 + 4.8 * u),
            &fit,
            13.5 * u,
            Face::Bold,
            c.text,
        );
    }
    if let Some(yes) = home.quit_confirm {
        home.draw_quit_confirm(canvas, Rect::new(0.0, 0.0, size.0, size.1), u, yes);
    }
    if theme.style == UiStyle::Forge01 {
        canvas.set_radius_cap(None);
    }
}

/// Draws client-side window controls (when desktop windowed) and returns the remaining right edge.
pub(crate) fn draw_csd_if_windowed(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    bar: Rect,
    u: f32,
) -> f32 {
    if !home.is_fullscreen && crate::OWN_WINDOW && !home.picker_hides(Hit::WinClose) {
        let c = home.theme.colours;
        let ([min_r, max_r, close_r], next_right) = crate::draw::draw_window_controls(
            canvas,
            &mut home.text,
            bar,
            u,
            home.is_maximized,
            &c,
        );
        home.hits.push((min_r, Hit::WinMinimize));
        home.hits.push((max_r, Hit::WinMaximize));
        home.hits.push((close_r, Hit::WinClose));
        next_right
    } else {
        bar.x + bar.w - 18.0 * u
    }
}

/// The scan or background library identification banner to show, if there is one.
pub(crate) fn scan_of(home: &Home) -> Option<ScanBanner> {
    if let Some(scrape) = home.meta.as_ref().and_then(Meta::progress).filter(|p| p.shown()).cloned()
    {
        return Some(ScanBanner::Scrape(scrape));
    }
    home.library.progress().map(ScanBanner::Identify)
}

/// Draws a scan or library identification strip in `bar`, with what can be clicked in it.
pub(crate) fn draw_scan(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    bar: Rect,
    banner: &ScanBanner,
    u: f32,
) {
    let theme = home.theme;
    match banner {
        ScanBanner::Scrape(progress) => {
            let mut hits = Vec::new();
            meta_ui::draw_scan_strip(canvas, &mut home.text, &theme, u, bar, progress, &mut hits);
            home.hits.extend(hits.into_iter().map(|(r, hit)| (r, Hit::Scan(hit))));
        }
        ScanBanner::Identify(progress) => {
            meta_ui::draw_identify_strip(canvas, &mut home.text, &theme, u, bar, progress);
        }
    }
}

/// Returns `true` only while an active metadata scrape/scan is running.
///
/// Shells must gate REG-Vault quota/limit meters on this helper so no quota meter ever renders
/// when the library is idle.
#[must_use]
pub(crate) fn regvault_scan(home: &Home) -> bool {
    home.meta
        .as_ref()
        .and_then(Meta::progress)
        .is_some_and(|p| p.active && p.provider == crate::meta::ProviderChoice::RegVault)
}

/// Draws a cover frame using full uncropped aspect-fitted [`ArtSlot::Cover`] artwork when
/// available, or the active style's signature no-art card ([`crate::style::draw_no_art_card`])
/// when unscraped.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_art_or_no_art(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    anim: &crate::anim::HomeAnim,
    frame: Rect,
    radius: f32,
    cover: Option<&Image>,
    title: &str,
    sys_label: &str,
    sys_code: &str,
    year: Option<u16>,
    sys_logo: Option<&Image>,
    sys_col: Rgba,
    backdrop: Rgba,
    pad: f32,
    theme: &Theme,
    u: f32,
    big: bool,
) {
    if let Some(img) = cover {
        let a = anim.art_alpha(img.tex_id(), canvas.is_gpu());
        draw_contained_cover_alpha(canvas, frame, radius, img, backdrop, pad, a);
    } else {
        crate::style::draw_no_art_card(
            canvas, text, frame, title, sys_label, sys_code, year, sys_logo, sys_col, theme, u, big,
        );
    }
}

/// Draws an inline museum/archival compatibility seal pill at `(x, cy)` (vertically centered)
/// with WCAG-AA contrast in both dark and light modes, returning its painted width (`0.0` if
/// `max_w` is too narrow).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_compat_seal(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    x: f32,
    cy: f32,
    max_w: f32,
    stage: crate::meta::Stage,
    theme: &Theme,
    u: f32,
) -> f32 {
    let c = &theme.colours;
    let light = crate::style::is_light(c.background);
    let col = c.stages[stage.at()];
    let lbl = stage.words().to_ascii_uppercase();
    let sz = 10.0 * u;
    let sw = text.width(&lbl, sz, Face::MonoBold) + 22.0 * u;
    if sw > max_w {
        return 0.0;
    }
    let sh = 20.0 * u;
    let sr = Rect::new(x, cy - sh * 0.5, sw, sh);
    let fg = if light { col.darken(0.34) } else { col.lighten(0.28) };
    canvas.rounded(sr, 4.0 * u, col.alpha(if light { 24 } else { 30 }));
    canvas.outline(sr, 4.0 * u, 1.0, col.alpha(if light { 185 } else { 165 }));
    canvas.circle((sr.x + 8.0 * u, sr.y + sh * 0.5), 2.8 * u, fg);
    text.draw(canvas, (sr.x + 15.0 * u, sr.y + sh * 0.5 + sz * 0.36), &lbl, sz, Face::MonoBold, fg);
    sw
}

/// Draws a compact per-game identification status badge (`VERIFIED`, `NAME MATCH`, `MANUAL`,
/// `IDENTIFYING`, or `UNIDENTIFIED`) at `(x, cy)` with WCAG-AA contrast in both dark and light
/// modes, returning its painted width (`0.0` if `max_w` is too narrow).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_id_badge(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    x: f32,
    cy: f32,
    max_w: f32,
    kind: crate::library::IdKind,
    identifying: bool,
    theme: &Theme,
    u: f32,
) -> f32 {
    use crate::library::IdKind;
    let c = &theme.colours;
    let light = crate::style::is_light(c.background);
    let (lbl, col) = match kind {
        IdKind::Hash => (kind.label().to_uppercase(), Rgba::hex(0x22c55e)),
        IdKind::Manual => (kind.label().to_uppercase(), c.accent),
        IdKind::Name => (kind.label().to_uppercase(), Rgba::hex(0x38bdf8)),
        IdKind::None if identifying => {
            (crate::i18n::t("meta.scan.scanning").to_uppercase(), Rgba::hex(0xf59e0b))
        }
        IdKind::None => (kind.label().to_uppercase(), Rgba::hex(0xf59e0b)),
    };
    let sz = 10.0 * u;
    let sw = text.width(&lbl, sz, Face::MonoBold) + 22.0 * u;
    if sw > max_w {
        return 0.0;
    }
    let sh = 20.0 * u;
    let sr = Rect::new(x, cy - sh * 0.5, sw, sh);
    let fg = if light { col.darken(0.36) } else { col.lighten(0.28) };
    canvas.rounded(sr, 4.0 * u, col.alpha(if light { 24 } else { 30 }));
    canvas.outline(sr, 4.0 * u, 1.0, col.alpha(if light { 185 } else { 165 }));
    canvas.circle((sr.x + 8.0 * u, sr.y + sh * 0.5), 2.8 * u, fg);
    text.draw(canvas, (sr.x + 15.0 * u, sr.y + sh * 0.5 + sz * 0.36), &lbl, sz, Face::MonoBold, fg);
    sw
}

/// Draws a compact high-contrast corner pill (`"2 VER"` / `"3v"`) on a game cover card when the
/// title has multiple versions (`count > 1`). Placed at the bottom-left (or bottom-right when
/// `bottom_right` is `true`, e.g. DECK where bottom-left holds the system chip).
pub(crate) fn draw_versions_badge(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    frame: Rect,
    count: usize,
    bottom_right: bool,
    theme: &Theme,
    u: f32,
) {
    if count <= 1 || frame.w < 54.0 * u || frame.h < 54.0 * u {
        return;
    }
    let c = &theme.colours;
    let lbl = if frame.w >= 110.0 * u { format!("{count} VER") } else { format!("{count}v") };
    let fs = 9.0 * u;
    let bh = 17.0 * u;
    let bw = (text.width(&lbl, fs, Face::MonoBold) + 11.0 * u).min(frame.w * 0.48);
    let bx = if bottom_right { frame.x + frame.w - bw - 6.0 * u } else { frame.x + 6.0 * u };
    let by = frame.y + frame.h - bh - 6.0 * u;
    let br = Rect::new(bx, by, bw, bh);
    canvas.rounded(br, 4.0 * u, Rgba(10, 14, 24, 224));
    canvas.outline(br, 4.0 * u, 1.0, c.accent.alpha(200));
    text.draw_centred(
        canvas,
        (br.x + br.w * 0.5, br.y + br.h * 0.5 + fs * 0.34),
        &lbl,
        fs,
        Face::MonoBold,
        Rgba::hex(0xf8fafc),
    );
}

/// Draws a quiet keycap prompt footer bar (or displays an active inline toast message) with an
/// optional right-aligned hint when width permits.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_prompt_footer(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    bar: Rect,
    theme: &Theme,
    items: &[(&str, &str)],
    right_hint: Option<&str>,
    toast: Option<&str>,
    u: f32,
) {
    let c = &theme.colours;
    let light = crate::style::is_light(c.background);
    canvas.fill(bar, if light { c.panel.darken(0.03) } else { c.panel.darken(0.14) });
    canvas.hairline_h(bar.x, bar.y, bar.w, c.high.alpha(140));
    let cy = bar.y + bar.h * 0.5;
    let mut x = bar.x + 20.0 * u;
    let hint_w = right_hint.map_or(0.0, |h| text.width(h, 10.5 * u, Face::Mono));
    let show_hint = right_hint.is_some() && bar.w > 760.0 * u;
    let max_x = bar.x + bar.w - if show_hint { hint_w + 36.0 * u } else { 20.0 * u };

    if let Some(said) = toast {
        let fit = text.fit(said, 12.0 * u, Face::Bold, (max_x - x).max(80.0 * u));
        text.draw(canvas, (x, cy + 4.0 * u), &fit, 12.0 * u, Face::Bold, c.accent);
    } else {
        for &(key, lbl) in items {
            let need = text.width(key, 10.5 * u, Face::MonoBold)
                + text.width(lbl, 11.5 * u, Face::Regular)
                + 28.0 * u;
            if x + need > max_x {
                break;
            }
            let kw = draw_keycap(canvas, text, x, cy, key, theme, u);
            x += kw + 6.0 * u;
            x += text.draw(canvas, (x, cy + 4.0 * u), lbl, 11.5 * u, Face::Regular, c.dim)
                + 15.0 * u;
        }
    }
    if show_hint && let Some(hint) = right_hint {
        text.draw(
            canvas,
            (bar.x + bar.w - hint_w - 18.0 * u, cy + 4.0 * u),
            hint,
            10.5 * u,
            Face::Mono,
            c.dim,
        );
    }
}

/// Draws `image` (`ArtSlot::Cover`) aspect-fitted and uncropped inside a rounded card frame
/// with an explicit GPU fade-in `alpha` (`0.0..=1.0`), keeping both 2:3 portrait box art and
/// 1:1 square icons completely visible without cropping.
pub(crate) fn draw_contained_cover_alpha(
    canvas: &mut Canvas<'_>,
    frame: Rect,
    radius: f32,
    image: &Image,
    backdrop: Rgba,
    pad: f32,
    alpha: f32,
) {
    canvas.rounded(frame, radius, backdrop);
    let inner = frame.inset(pad);
    let inner_r = (radius - pad).max(4.0).min(radius);
    canvas.image_contain_rounded(inner, inner_r, image, alpha);
}

/// Clips `rect` to `bounds` and pushes `(clipped, hit)` only when both dimensions meet `min_dim`
/// (use `36.0 * u` on touch layouts so scrolled slivers never emit tiny touch-target lints).
pub(crate) fn push_clipped_hit(
    hits: &mut Vec<(Rect, Hit)>,
    rect: Rect,
    bounds: Rect,
    min_dim: f32,
    hit: Hit,
) {
    let x0 = rect.x.max(bounds.x);
    let y0 = rect.y.max(bounds.y);
    let x1 = (rect.x + rect.w).min(bounds.x + bounds.w);
    let y1 = (rect.y + rect.h).min(bounds.y + bounds.h);
    let w = x1 - x0;
    let h = y1 - y0;
    if w >= min_dim && h >= min_dim {
        hits.push((Rect::new(x0, y0, w, h), hit));
    }
}

/// Draws a crisp miniature square/portrait cover thumbnail (used in DECK, KART & FORGE-01 rows).
pub(crate) fn draw_mini_thumb(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    rect: Rect,
    game: &Entry,
    radius: f32,
    u: f32,
) {
    let c = home.theme.colours;
    let sys_col = c.system(game.system);
    let (_, pic) = home.facts_of(game);
    if let Some(img) = pic {
        let a = home.anim.art_alpha(img.tex_id(), canvas.is_gpu());
        draw_contained_cover_alpha(canvas, rect, radius, &img, c.panel, 1.5 * u, a);
        canvas.outline(rect, radius, 1.0, Rgba(255, 255, 255, 28));
        return;
    }
    // Mini styled cartridge/sleeve icon when unscraped.
    canvas.rounded(rect, radius, c.background.lerp(sys_col, 0.22));
    canvas.fill(Rect::new(rect.x, rect.y, rect.w, (3.0 * u).max(2.0)), sys_col);
    if let Some(logo) = &home.logos.systems[game.system] {
        let isz = (rect.w.min(rect.h) * 0.58).max(14.0 * u);
        canvas.image(
            Rect::new(
                rect.x + (rect.w - isz) * 0.5,
                rect.y + (rect.h - isz) * 0.5 + 1.0 * u,
                isz,
                isz,
            ),
            logo,
            0.95,
        );
    } else {
        let code = short_system_code(SYSTEMS[game.system].folder);
        home.text.draw_centred(
            canvas,
            (rect.x + rect.w * 0.5, rect.y + rect.h * 0.64),
            code,
            9.5 * u,
            Face::MonoBold,
            c.text,
        );
    }
    canvas.outline(rect, radius, 1.0, sys_col.alpha(120));
}

/// Draws a sleek monospace keycap badge (`[A]`, `[LB]`, `[START]`) and returns its width.
pub(crate) fn draw_keycap(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    x: f32,
    cy: f32,
    label: &str,
    theme: &Theme,
    u: f32,
) -> f32 {
    let c = &theme.colours;
    let sz = 10.5 * u;
    let w = (text.width(label, sz, Face::MonoBold) + 12.0 * u).max(20.0 * u);
    let h = 20.0 * u;
    let r = Rect::new(x, cy - h * 0.5, w, h);
    canvas.rounded(r, 4.0 * u, c.raised);
    canvas.outline(r, 4.0 * u, 1.0, c.high);
    text.draw_centred(
        canvas,
        (r.x + r.w * 0.5, r.y + r.h * 0.5 + sz * 0.36),
        label,
        sz,
        Face::MonoBold,
        c.text,
    );
    w
}

/// Formats a tab's label and game count cleanly.
pub(crate) fn tab_info(home: &Home, kind: TabKind) -> (String, usize, Option<&Image>, bool) {
    match kind {
        TabKind::Favorites => {
            (crate::i18n::t("tabs.favorites").to_owned(), home.favorite_count(), None, true)
        }
        TabKind::All => (crate::i18n::t("tabs.all").to_owned(), home.all_count(), None, false),
        TabKind::System(s) => {
            let cnt = home.system_count(s);
            (SYSTEMS[s].label.to_owned(), cnt, home.logos.systems[s].as_ref(), false)
        }
    }
}

/// Draws the standard empty-library or empty-search state inside `content`.
pub(crate) fn draw_empty_or_no_match(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    content: Rect,
    u: f32,
) -> bool {
    if home.library.games.is_empty() {
        home.draw_empty(canvas, content, u);
        return true;
    }
    if home.visible().is_empty() {
        let c = home.theme.colours;
        let x = content.x + content.w * 0.5;
        let words = if home.search.query.is_empty() {
            crate::i18n::t("home.search.empty_collection").to_owned()
        } else {
            crate::i18n::tf("home.search.no_match_query", &[("query", &home.search.query)])
        };
        home.text.draw_centred(
            canvas,
            (x, content.y + 84.0 * u),
            &words,
            20.0 * u,
            Face::Regular,
            c.dim,
        );
        return true;
    }
    false
}
