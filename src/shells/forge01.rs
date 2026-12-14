//! **FORGE-01: Neo-Retro Command Deck** (matches `forge01-neo-retro.html` / `forge01.png`).
//!
//! Architectural structure over the 16px technical dot-matrix canvas:
//! - **2-Tier Machined Command Header**:
//!   - Row 1 (`48px`): `EMUFORGE [FORGE-01]` amber badge + ROM/core telemetry | Center clickable
//!     **`SEARCH GAMES OR RUN COMMAND  [Y / CTRL+K]`** command bar | Right 4-segment inline view
//!     switcher `[ SPLIT | HERO | WALL | TABLE ]` (active amber block!) + `[START MENU]` + Gear.
//!   - Row 2 (`38px`): **Machined Console Cartridge Tabs** (`[★ FAVORITES N]`, `[ALL GAMES N]`,
//!     `[NES NES-6502 N]`, `[SNES SFC-816 N]`, ...) with crisp amber active frame!
//! - **Tactile Split Deck** (62% Left Game Matrix with miniature cover thumbs, `[USA +2]`, cyan
//!   core chip `[snesemu]`, and **5-SEGMENT DISCRETE LED COMPATIBILITY BAR `[■■■■■]`** / 38% Right
//!   **Telemetry & Art Bay** with bright amber L-shaped viewfinder corner brackets `┌ ┐ └ ┘`,
//!   chunky arcade buttons `[▶ PLAY] [VER] [SCRAPE] [EDIT] [★]`, 2-col Telemetry Grid, synopsis).
//! - **Hardware Telemetry Footer** (`[A] PLAY  [X] VERSIONS ...` + `● CPU 0.0% IDLE · DRAW.RS`).

use crate::SYSTEMS;
use crate::cards;
use crate::draw::{Canvas, Face, Rect, Rgba};
use crate::home::{FocusZone, Hit, Home, Layout, TabKind, bytes, short_system_code};
use crate::icons::ui;

use super::{
    console_bus_code, draw_csd_if_windowed, draw_empty_or_no_match, draw_keycap, draw_mini_thumb,
    draw_top_strips, tab_info,
};

/// Renders the complete FORGE-01 desktop shell and returns the overlay bounding rect.
pub fn draw(home: &mut Home, canvas: &mut Canvas<'_>, u: f32) -> Rect {
    let size = canvas.size();
    let row1_h = 48.0 * u;
    let row2_h = 38.0 * u;
    let top_h = row1_h + row2_h;
    let bot_h = 34.0 * u;

    draw_command_header(
        home,
        canvas,
        Rect::new(0.0, 0.0, size.0, row1_h),
        Rect::new(0.0, row1_h, size.0, row2_h),
        u,
    );

    let mut content = Rect::new(0.0, top_h, size.0, (size.1 - top_h - bot_h).max(120.0 * u));
    draw_top_strips(home, canvas, &mut content, u);

    if !draw_empty_or_no_match(home, canvas, content, u) {
        match home.layout {
            Layout::List => draw_forge_split_deck(home, canvas, content, u),
            Layout::Showcase => draw_forge_hero_stage(home, canvas, content, u),
            Layout::Tiles => home.draw_tiles(canvas, content, u),
            Layout::Compact => home.draw_compact(canvas, content, u),
        }
    }

    draw_telemetry_footer(home, canvas, Rect::new(0.0, size.1 - bot_h, size.0, bot_h), u);
    Rect::new(0.0, top_h, size.0, size.1 - top_h - bot_h)
}

fn draw_command_header(home: &mut Home, canvas: &mut Canvas<'_>, row1: Rect, row2: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let cyan = Rgba::hex(0x22d3ee);

    // Row 1: Telemetry & Command Strip
    canvas.fill(row1, c.panel);
    canvas.hairline_h(row1.x, row1.y + row1.h - 1.0, row1.w, c.high);
    home.hits.push((row1, Hit::TitleBarDrag));

    let cy1 = row1.y + row1.h * 0.5;
    let mut lx = 14.0 * u;
    let bw = home.text.draw(
        canvas,
        (lx, row1.y + 21.0 * u),
        "EMUFORGE",
        14.0 * u,
        Face::MonoBold,
        c.text,
    );
    // Amber [FORGE-01] badge
    let badge = Rect::new(lx + bw + 8.0 * u, row1.y + 8.0 * u, 60.0 * u, 16.0 * u);
    canvas.chamfered(badge, 3.0 * u, c.accent);
    home.text.draw_centred(
        canvas,
        (badge.x + badge.w * 0.5, badge.y + 11.5 * u),
        "FORGE-01",
        9.5 * u,
        Face::MonoBold,
        c.on_accent,
    );
    let telem =
        format!("{} ROMS  ·  {} SYSTEMS", home.groups.len(), home.tabs().len().saturating_sub(2));
    home.text.draw(canvas, (lx, row1.y + 39.0 * u), &telem, 9.5 * u, Face::Mono, c.dim);
    lx += 168.0 * u;

    // Right side controls: CSD + Gear + [START MENU] + [SPLIT | HERO | WALL | TABLE]
    let mut right = draw_csd_if_windowed(home, canvas, row1, u);
    let bh = 28.0 * u;
    let by = cy1 - bh * 0.5;
    let bl = by + bh * 0.5 + 4.0 * u;

    let gear_r = Rect::new(right - bh, by, bh, bh);
    let gear_foc = home.focus == FocusZone::TopBar(2);
    canvas.chamfered(gear_r, 4.0 * u, if gear_foc { c.accent } else { c.background });
    canvas.chamfered_outline(gear_r, 4.0 * u, 1.0, if gear_foc { c.accent } else { c.high });
    home.text.draw_centred(
        canvas,
        (gear_r.x + gear_r.w * 0.5, bl),
        ui::GEAR,
        14.0 * u,
        Face::Icons,
        if gear_foc { c.on_accent } else { c.text },
    );
    home.hits.push((gear_r, Hit::Settings));
    right = gear_r.x - 6.0 * u;

    let menu_w = 88.0 * u;
    let menu_r = Rect::new(right - menu_w, by, menu_w, bh);
    canvas.chamfered(menu_r, 4.0 * u, c.background);
    canvas.chamfered_outline(menu_r, 4.0 * u, 1.0, c.high);
    home.text.draw_centred(
        canvas,
        (menu_r.x + menu_r.w * 0.5, bl - 0.3 * u),
        "START MENU",
        10.5 * u,
        Face::MonoBold,
        c.text,
    );
    home.hits.push((menu_r, Hit::StartMenu));
    right = menu_r.x - 8.0 * u;

    // 4-segment inline View Switcher: [ SPLIT | HERO | WALL | TABLE ] with active Forge Amber block!
    let segs = [
        ("SPLIT", Layout::List),
        ("HERO", Layout::Showcase),
        ("WALL", Layout::Tiles),
        ("TABLE", Layout::Compact),
    ];
    let seg_w = 54.0 * u;
    let sw_w = seg_w * 4.0;
    let sw_r = Rect::new(right - sw_w, by, sw_w, bh);
    canvas.chamfered(sw_r, 4.0 * u, c.background);
    canvas.chamfered_outline(sw_r, 4.0 * u, 1.0, c.high);
    for (i, (lbl, layout)) in segs.into_iter().enumerate() {
        let sr = Rect::new(sw_r.x + i as f32 * seg_w, sw_r.y, seg_w, bh);
        let active = home.layout == layout;
        if active {
            canvas.chamfered(sr.inset(1.0), 3.0 * u, c.accent);
        }
        home.text.draw_centred(
            canvas,
            (sr.x + sr.w * 0.5, bl - 0.3 * u),
            lbl,
            10.5 * u,
            Face::MonoBold,
            if active { c.on_accent } else { c.dim },
        );
        home.hits.push((sr, Hit::SetLayout(layout)));
    }
    right = sw_r.x - 10.0 * u;

    // Center-left Command / Search Bar (`SEARCH GAMES OR RUN COMMAND  [Y / CTRL+K]`)
    let cmd_w = (right - lx).clamp(120.0 * u, 300.0 * u);
    if cmd_w >= 130.0 * u {
        let cmd_r = Rect::new(lx, by, cmd_w, bh);
        let lit = home.search.open || home.focus == FocusZone::TopBar(0);
        canvas.chamfered(cmd_r, 4.0 * u, c.background);
        canvas.chamfered_outline(cmd_r, 4.0 * u, 1.0, if lit { c.accent } else { c.high });
        let fit = home.text.fit(
            "SEARCH GAMES OR COMMAND",
            10.5 * u,
            Face::Mono,
            (cmd_w - 76.0 * u).max(40.0),
        );
        home.text.draw(
            canvas,
            (cmd_r.x + 10.0 * u, bl - 0.3 * u),
            &fit,
            10.5 * u,
            Face::Mono,
            c.dim,
        );
        let key_r =
            Rect::new(cmd_r.x + cmd_r.w - 64.0 * u, cmd_r.y + 4.0 * u, 58.0 * u, cmd_r.h - 8.0 * u);
        canvas.rounded(key_r, 2.0 * u, c.accent.alpha(34));
        canvas.outline(key_r, 2.0 * u, 1.0, c.accent.alpha(160));
        home.text.draw_centred(
            canvas,
            (key_r.x + key_r.w * 0.5, bl - 0.5 * u),
            "Y / /",
            9.5 * u,
            Face::MonoBold,
            c.accent,
        );
        home.hits.push((cmd_r, Hit::Search));
    }

    // Row 2: Machined Console Cartridge Tabs (`[★ FAVORITES 9]  [ALL GAMES 15]  [SNES SFC-816 3] ...`)
    canvas.fill(row2, c.background);
    canvas.hairline_h(row2.x, row2.y + row2.h - 1.0, row2.w, c.high);
    let cy2 = row2.y + row2.h * 0.5;
    let strip = Rect::new(row2.x + 12.0 * u, row2.y + 4.0 * u, row2.w - 24.0 * u, row2.h - 8.0 * u);
    let tabs = home.tabs();
    let gap = 6.0 * u;
    let mut widths = Vec::with_capacity(tabs.len());
    for &kind in &tabs {
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        let bus = match kind {
            TabKind::Favorites => "STAR",
            TabKind::All => "ALL-ROM",
            TabKind::System(s) => console_bus_code(SYSTEMS[s].folder),
        };
        let label_up = lbl.to_ascii_uppercase();
        let w = home.text.width(&label_up, 11.0 * u, Face::MonoBold)
            + home.text.width(bus, 9.5 * u, Face::Mono)
            + home.text.width(&cnt.to_string(), 10.0 * u, Face::MonoBold)
            + 38.0 * u
            + if img.is_some() || is_fav { 20.0 * u } else { 0.0 };
        widths.push(w);
    }
    let whole: f32 = widths.iter().map(|w| w + gap).sum();
    let starts: Vec<f32> =
        widths.iter().scan(0.0, |acc, &w| Some(std::mem::replace(acc, *acc + w + gap))).collect();
    if whole > strip.w && !tabs.is_empty() {
        let cur = home.tab.min(tabs.len() - 1);
        let (st, w) = (starts[cur], widths[cur]);
        if st < home.tabs_moved {
            home.tabs_moved = st;
        } else if st + w > home.tabs_moved + strip.w {
            home.tabs_moved = st + w - strip.w;
        }
        home.tabs_moved = home.tabs_moved.clamp(0.0, (whole - gap - strip.w).max(0.0));
    } else {
        home.tabs_moved = 0.0;
    }

    canvas.clip(strip);
    for (at, &kind) in tabs.iter().enumerate() {
        let x = strip.x + starts[at] - home.tabs_moved;
        let r = Rect::new(x, strip.y, widths[at], strip.h);
        if r.x + r.w < strip.x || r.x > strip.x + strip.w {
            continue;
        }
        let active = at == home.tab;
        let (lbl, cnt, img, is_fav) = tab_info(home, kind);
        let bus = match kind {
            TabKind::Favorites => "STAR",
            TabKind::All => "ALL-ROM",
            TabKind::System(s) => console_bus_code(SYSTEMS[s].folder),
        };
        canvas.chamfered(r, 4.0 * u, if active { c.raised } else { c.panel });
        canvas.chamfered_outline(
            r,
            4.0 * u,
            if active { 1.5 } else { 1.0 },
            if active { c.accent } else { c.high },
        );
        if active {
            canvas.fill(Rect::new(r.x + 4.0 * u, r.y, (r.w - 8.0 * u).max(8.0), 2.0 * u), c.accent);
        }
        let mut tx = r.x + 9.0 * u;
        let bl = cy2 + 3.8 * u;
        if is_fav {
            home.text.draw(canvas, (tx, bl), ui::STAR, 12.5 * u, Face::Icons, c.accent);
            tx += 18.0 * u;
        } else if let Some(im) = img {
            let isz = 15.0 * u;
            canvas.image(
                Rect::new(tx, cy2 - isz * 0.5, isz, isz),
                im,
                if active { 1.0 } else { 0.72 },
            );
            tx += isz + 6.0 * u;
        }
        let label_up = lbl.to_ascii_uppercase();
        tx += home.text.draw(
            canvas,
            (tx, bl),
            &label_up,
            11.0 * u,
            Face::MonoBold,
            if active { c.text } else { c.dim },
        ) + 6.0 * u;
        tx += home.text.draw(
            canvas,
            (tx, bl),
            bus,
            9.5 * u,
            Face::Mono,
            if active { c.accent } else { c.dim.alpha(160) },
        ) + 6.0 * u;
        let cnt_s = cnt.to_string();
        let cw = home.text.width(&cnt_s, 10.0 * u, Face::MonoBold) + 10.0 * u;
        let cr = Rect::new(tx, cy2 - 8.5 * u, cw, 17.0 * u);
        canvas.rounded(cr, 2.0 * u, if active { c.accent } else { c.background });
        home.text.draw_centred(
            canvas,
            (cr.x + cr.w * 0.5, bl - 0.3 * u),
            &cnt_s,
            10.0 * u,
            Face::MonoBold,
            if active { c.on_accent } else { cyan },
        );

        let x0 = r.x.max(strip.x);
        let x1 = (r.x + r.w).min(strip.x + strip.w);
        if x1 > x0 {
            home.hits.push((Rect::new(x0, r.y, x1 - x0, r.h), Hit::Tab(at)));
        }
    }
    canvas.unclip();
}

/// FORGE-01's signature **Tactile Split Deck** (62% Left Matrix with 5-LED bars / 38% Right Viewfinder Telemetry Bay).
fn draw_forge_split_deck(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let cyan = Rgba::hex(0x22d3ee);
    let split_x = area.x + (area.w * 0.62).round();
    canvas.hairline_v(split_x, area.y, area.h, c.high);

    // Left 62%: Game Matrix with Star + Mini Thumb + Title + Region + Core Chip + 5-LED Compatibility Bar!
    let list = Rect::new(
        area.x + 12.0 * u,
        area.y + 10.0 * u,
        split_x - area.x - 24.0 * u,
        area.h - 20.0 * u,
    );
    let shown = home.visible();
    let row_h = 58.0 * u;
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
        let sys = &SYSTEMS[entry.system];
        let sys_col = c.system(entry.system);
        let is_fav = home.is_group_favorite(&group);

        if active {
            canvas.chamfered(row, 4.0 * u, c.panel);
            canvas.chamfered_outline(row, 4.0 * u, 1.5, c.accent);
        } else {
            canvas.hairline_h(
                row.x + 4.0 * u,
                row.y + row.h + 1.0,
                row.w - 8.0 * u,
                c.high.alpha(85),
            );
        }

        // Left star + miniature 38x38 thumbnail
        let cy = row.y + row.h * 0.5;
        home.text.draw_centred(
            canvas,
            (row.x + 16.0 * u, cy + 4.5 * u),
            ui::STAR,
            13.0 * u,
            Face::Icons,
            if is_fav { c.accent } else { c.high },
        );
        let thumb = Rect::new(row.x + 30.0 * u, cy - 19.0 * u, 38.0 * u, 38.0 * u);
        draw_mini_thumb(home, canvas, thumb, &entry, 3.0 * u, u);

        let (facts, _) = home.facts_of(&entry);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);

        // Right telemetry columns: [USA]  [snesemu]  [■■■■■]  PLAYABLE
        let mut rx = row.x + row.w - 10.0 * u;
        if let Some(st) = stage {
            let col = c.stages[st.at()];
            let lbl = st.words().to_ascii_uppercase();
            let lw = 68.0 * u;
            let lf = home.text.fit(&lbl, 10.0 * u, Face::MonoBold, lw);
            home.text.draw(canvas, (rx - lw, cy + 3.8 * u), &lf, 10.0 * u, Face::MonoBold, col);
            rx -= lw + 8.0 * u;
            let bar_w = 46.0 * u;
            canvas.led_bar(
                Rect::new(rx - bar_w, cy - 5.0 * u, bar_w, 10.0 * u),
                (st.at() + 1).min(5),
                5,
                col,
                c.high.alpha(90),
                2.0 * u,
            );
            rx -= bar_w + 10.0 * u;
        }
        let core = crate::games::player_for(entry.system, &entry.path).name().to_owned();
        let cw = (home.text.width(&core, 10.0 * u, Face::MonoBold) + 14.0 * u).min(86.0 * u);
        let cr = Rect::new(rx - cw, cy - 10.0 * u, cw, 20.0 * u);
        canvas.rounded(cr, 2.0 * u, cyan.alpha(22));
        canvas.outline(cr, 2.0 * u, 1.0, cyan.alpha(120));
        let cf = home.text.fit(&core, 10.0 * u, Face::MonoBold, cw - 8.0 * u);
        home.text.draw_centred(
            canvas,
            (cr.x + cr.w * 0.5, cy + 3.5 * u),
            &cf,
            10.0 * u,
            Face::MonoBold,
            cyan,
        );
        rx = cr.x - 8.0 * u;

        let tags = entry.tags();
        let reg = if tags.is_empty() { short_system_code(sys.folder).to_owned() } else { tags };
        let rw = (home.text.width(&reg, 10.0 * u, Face::Mono) + 12.0 * u).min(64.0 * u);
        if rx - rw > thumb.x + thumb.w + 140.0 * u {
            let rr = Rect::new(rx - rw, cy - 10.0 * u, rw, 20.0 * u);
            canvas.rounded(rr, 2.0 * u, c.background);
            canvas.outline(rr, 2.0 * u, 1.0, c.high);
            let rf = home.text.fit(&reg, 10.0 * u, Face::Mono, rw - 6.0 * u);
            home.text.draw_centred(
                canvas,
                (rr.x + rr.w * 0.5, cy + 3.5 * u),
                &rf,
                10.0 * u,
                Face::Mono,
                c.dim,
            );
            rx = rr.x - 10.0 * u;
        }

        // Title + Console/Year/Dev subline
        let tx = thumb.x + thumb.w + 12.0 * u;
        let max_w = (rx - tx).max(70.0 * u);
        let title = home.display_name(&entry);
        let tfit = home.text.fit(&title, 15.0 * u, Face::Bold, max_w);
        home.text.draw(canvas, (tx, row.y + 23.0 * u), &tfit, 15.0 * u, Face::Bold, c.text);

        let dev = facts
            .as_ref()
            .and_then(|f| f.developer.as_ref().or(f.publisher.as_ref()))
            .map(|d| d.value.as_str())
            .unwrap_or("");
        let sub_code = short_system_code(sys.folder);
        let sw = home.text.draw(
            canvas,
            (tx, row.y + 42.0 * u),
            sub_code,
            10.5 * u,
            Face::MonoBold,
            sys_col,
        );
        let rest = format!(
            "{}{}",
            year.map(|v| format!("  ·  {v}")).unwrap_or_default(),
            if dev.is_empty() { String::new() } else { format!("  ·  {dev}") }
        );
        if !rest.is_empty() {
            let rfit = home.text.fit(&rest, 10.5 * u, Face::Mono, (max_w - sw - 4.0 * u).max(20.0));
            home.text.draw(canvas, (tx + sw, row.y + 42.0 * u), &rfit, 10.5 * u, Face::Mono, c.dim);
        }

        home.hits.push((row, Hit::Game(line)));
    }
    canvas.unclip();

    // Right 38%: Viewfinder Telemetry & Art Bay (matches forge01.png!)
    let bay = Rect::new(split_x + 1.0, area.y, area.x + area.w - split_x - 1.0, area.h);
    let inner = bay.inset(16.0 * u);
    let Some(group) = home.chosen_group().cloned() else { return };
    let game = home.entry(group.chosen()).clone();
    let display = home.display_name(&game);
    let (facts, _) = home.facts_of(&game);
    let (hero_img, logo_img, box_img, blur_img) = home.artwork_of(&game);
    let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
    let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
    let sys = &SYSTEMS[game.system];
    let sys_col = c.system(game.system);
    let is_fav = home.is_group_favorite(&group);

    // 1. Viewfinder Art Viewport with bright Forge Amber L-shaped corner brackets!
    let vf_h = (inner.h * 0.37).clamp(155.0 * u, 224.0 * u);
    let vf = Rect::new(inner.x, inner.y, inner.w, vf_h);
    canvas.fill(vf, c.background);
    canvas.outline(vf, 2.0 * u, 1.0, c.high);
    // Subtle schematic grid inside viewfinder
    canvas.dot_grid(vf, 12.0 * u, c.high.alpha(45));
    // Viewfinder header labels
    let vf_lbl = if hero_img.is_some() {
        "HERO // SGDB"
    } else if box_img.is_some() {
        "BOX ART // REG-VAULT"
    } else {
        "NO-ART // PCB BLUEPRINT"
    };
    home.text.draw(canvas, (vf.x + 14.0 * u, vf.y + 18.0 * u), vf_lbl, 9.5 * u, Face::Mono, c.dim);
    let bus_lbl = format!("{} · {}", console_bus_code(sys.folder), short_system_code(sys.folder));
    let bw = home.text.width(&bus_lbl, 9.5 * u, Face::Mono);
    home.text.draw(
        canvas,
        (vf.x + vf.w - bw - 14.0 * u, vf.y + 18.0 * u),
        &bus_lbl,
        9.5 * u,
        Face::Mono,
        c.dim,
    );

    let art_box = Rect::new(
        vf.x + 16.0 * u,
        vf.y + 24.0 * u,
        vf.w - 32.0 * u,
        (vf.h - 36.0 * u).max(60.0 * u),
    );
    crate::style::draw_hero_header(
        canvas,
        &mut home.text,
        art_box,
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
        None,
        &theme,
        u,
    );
    draw_viewfinder_brackets(canvas, vf, c.accent, u);

    // 2. Title + subtitle
    let mut y = vf.y + vf.h + 26.0 * u;
    let tfit = home.text.fit(&display, 21.0 * u, Face::Bold, inner.w);
    home.text.draw(canvas, (inner.x, y), &tfit, 21.0 * u, Face::Bold, c.text);
    y += 19.0 * u;
    let dev = facts
        .as_ref()
        .and_then(|f| f.developer.as_ref())
        .map(|d| d.value.as_str())
        .unwrap_or(sys.name);
    let sub = format!("{dev}{}", year.map(|v| format!("  ·  {v}")).unwrap_or_default());
    home.text.draw(
        canvas,
        (inner.x, y),
        &home.text.fit(&sub, 12.0 * u, Face::Mono, inner.w),
        12.0 * u,
        Face::Mono,
        c.dim,
    );
    y += 14.0 * u;

    // 3. Chunky Arcade Action Row: [ ▶ PLAY ]  [ VER ]  [ SCRAPE ]  [ EDIT ]  [ ★ ]
    let ah = 38.0 * u;
    let gap = 6.0 * u;
    let play_w = (inner.w * 0.30).max(88.0 * u);
    let fav_w = 40.0 * u;
    let mid_w = ((inner.w - play_w - fav_w - gap * 4.0) / 3.0).max(46.0 * u);
    let mut ax = inner.x;

    let pr = Rect::new(ax, y, play_w, ah);
    crate::style::draw_button(
        canvas,
        &mut home.text,
        pr,
        Some(ui::PLAY),
        "PLAY",
        true,
        home.focus == FocusZone::Details(0),
        &theme,
        u,
    );
    home.hits.push((pr, Hit::DetailPlay));
    ax += play_w + gap;

    let vsub = format!("{}x", group.versions.len());
    for (top_lbl, bot_lbl, hit) in [
        ("VER", vsub.as_str(), Hit::Versions),
        ("SCRAPE", "SYNC", Hit::DetailScrape),
        ("EDIT", "META", Hit::DetailEdit),
    ] {
        let br = Rect::new(ax, y, mid_w, ah);
        canvas.chamfered(br, 3.0 * u, c.panel);
        canvas.chamfered_outline(br, 3.0 * u, 1.0, c.high);
        home.text.draw_centred(
            canvas,
            (br.x + br.w * 0.5, br.y + 15.5 * u),
            top_lbl,
            9.5 * u,
            Face::MonoBold,
            c.text,
        );
        home.text.draw_centred(
            canvas,
            (br.x + br.w * 0.5, br.y + 29.0 * u),
            bot_lbl,
            9.0 * u,
            Face::Mono,
            c.dim,
        );
        home.hits.push((br, hit));
        ax += mid_w + gap;
    }
    let fr = Rect::new(ax, y, (inner.x + inner.w - ax).max(32.0 * u), ah);
    canvas.chamfered(fr, 3.0 * u, if is_fav { c.accent.alpha(34) } else { c.panel });
    canvas.chamfered_outline(fr, 3.0 * u, 1.0, if is_fav { c.accent } else { c.high });
    home.text.draw_centred(
        canvas,
        (fr.x + fr.w * 0.5, fr.y + ah * 0.5 + 5.0 * u),
        ui::STAR,
        15.0 * u,
        Face::Icons,
        if is_fav { c.accent } else { c.dim },
    );
    home.hits.push((fr, Hit::DetailFavorite));
    y += ah + 12.0 * u;

    // 4. 2-Row Hardware Telemetry Grid (`ACTIVE CORE` | `REGION / SIZE` + `COMPATIBILITY TELEMETRY` 5-LED bar!)
    let tg_h = 98.0 * u;
    let tg = Rect::new(inner.x, y, inner.w, tg_h);
    canvas.fill(tg, c.panel);
    canvas.outline(tg, 2.0 * u, 1.0, c.high);
    let half_h = tg.h * 0.5;
    let half_w = tg.w * 0.5;
    canvas.hairline_h(tg.x, tg.y + half_h, tg.w, c.high);
    canvas.hairline_v(tg.x + half_w, tg.y, half_h, c.high);

    let core_name = crate::games::player_for(game.system, &game.path).name().to_owned();
    home.text.draw(
        canvas,
        (tg.x + 10.0 * u, tg.y + 17.0 * u),
        "ACTIVE CORE",
        9.5 * u,
        Face::Mono,
        c.dim,
    );
    home.text.draw(
        canvas,
        (tg.x + 10.0 * u, tg.y + 36.0 * u),
        &home.text.fit(&core_name, 12.5 * u, Face::MonoBold, half_w - 18.0 * u),
        12.5 * u,
        Face::MonoBold,
        cyan,
    );

    home.text.draw(
        canvas,
        (tg.x + half_w + 10.0 * u, tg.y + 17.0 * u),
        "REGION / SIZE",
        9.5 * u,
        Face::Mono,
        c.dim,
    );
    let reg_sz = format!("{}  ·  {}", short_system_code(sys.folder), bytes(game.size));
    home.text.draw(
        canvas,
        (tg.x + half_w + 10.0 * u, tg.y + 36.0 * u),
        &home.text.fit(&reg_sz, 12.0 * u, Face::MonoBold, half_w - 18.0 * u),
        12.0 * u,
        Face::MonoBold,
        c.text,
    );

    // Bottom full-width Compatibility Telemetry 5-LED bar
    home.text.draw(
        canvas,
        (tg.x + 10.0 * u, tg.y + half_h + 17.0 * u),
        "COMPATIBILITY TELEMETRY",
        9.5 * u,
        Face::Mono,
        c.dim,
    );
    let (leds, st_col, st_lbl) = match stage {
        Some(st) => ((st.at() + 1).min(5), c.stages[st.at()], st.words().to_ascii_uppercase()),
        None => (0, c.dim, "UNMEASURED".to_owned()),
    };
    canvas.led_bar(
        Rect::new(tg.x + 10.0 * u, tg.y + half_h + 25.0 * u, 58.0 * u, 11.0 * u),
        leds,
        5,
        st_col,
        c.high.alpha(90),
        2.5 * u,
    );
    home.text.draw(
        canvas,
        (tg.x + 78.0 * u, tg.y + half_h + 35.0 * u),
        &st_lbl,
        11.5 * u,
        Face::MonoBold,
        st_col,
    );
    y += tg_h + 10.0 * u;

    // 5. Synopsis box with Re-search button
    let syn_h = (inner.y + inner.h - y).max(0.0);
    if syn_h >= 44.0 * u {
        let syn = Rect::new(inner.x, y, inner.w, syn_h);
        canvas.fill(syn, c.panel);
        canvas.outline(syn, 2.0 * u, 1.0, c.high);
        let si = syn.inset(10.0 * u);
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
                (si.x, si.y + 16.0 * u),
                "UNSCRAPED ROM // PRESS SCRAPE OR RE-SEARCH",
                11.0 * u,
                Face::Mono,
                c.dim,
            );
        }
    }
}

/// FORGE-01's Widescreen Hero Viewfinder Command Stage + horizontal cartridge shelf.
fn draw_forge_hero_stage(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    let pad = 16.0 * u;
    let shelf_h = (area.h * 0.34).clamp(140.0 * u, 200.0 * u);
    let vf = Rect::new(
        area.x + pad,
        area.y + 12.0 * u,
        area.w - pad * 2.0,
        (area.h - shelf_h - 28.0 * u).max(165.0 * u),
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
            vf,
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
        draw_viewfinder_brackets(canvas, vf, c.accent, u);
        let pr = Rect::new(vf.x + vf.w - 134.0 * u, vf.y + vf.h - 48.0 * u, 118.0 * u, 34.0 * u);
        crate::style::draw_button(
            canvas,
            &mut home.text,
            pr,
            Some(ui::PLAY),
            "PLAY",
            true,
            home.focus == FocusZone::Details(0),
            &theme,
            u,
        );
        home.hits.push((pr, Hit::DetailPlay));
    }

    let strip = Rect::new(pad, vf.y + vf.h + 12.0 * u, area.w - pad * 2.0, shelf_h);
    let shown = home.visible();
    let gap = 10.0 * u;
    let cw = (strip.h * 0.78).max(112.0 * u);
    let cols = (((strip.w + gap) / (cw + gap)).floor() as usize).max(1);
    home.seen = (1, cols);
    home.top = home.top.clamp(0.0, shown.len().saturating_sub(cols) as f32);
    canvas.clip(strip);
    let first = home.top.floor() as usize;
    let offset = (home.top - first as f32) * (cw + gap);
    for (at, &group_at) in shown.iter().enumerate().skip(first).take(cols + 2) {
        let x = strip.x + (at - first) as f32 * (cw + gap) - offset;
        let rect = Rect::new(x, strip.y, cw, strip.h);
        let group = home.groups[group_at].clone();
        let game = home.entry(group.chosen()).clone();
        home.draw_card(canvas, rect, &game, u, false);
        if at == home.chosen {
            draw_viewfinder_brackets(canvas, rect, c.accent, u);
        }
        home.hits.push((rect, Hit::Game(at)));
    }
    canvas.unclip();
}

/// Draws FORGE-01's iconic 4 bright L-shaped viewfinder corner brackets (`┌ ┐ └ ┘`).
fn draw_viewfinder_brackets(canvas: &mut Canvas<'_>, rect: Rect, color: Rgba, u: f32) {
    let arm = (14.0 * u).min(rect.w * 0.16).min(rect.h * 0.16);
    let t = (2.0 * u).max(1.5);
    let pad = 6.0 * u;
    let x0 = rect.x + pad;
    let y0 = rect.y + pad;
    let x1 = rect.x + rect.w - pad;
    let y1 = rect.y + rect.h - pad;
    // Top-left
    canvas.fill(Rect::new(x0, y0, arm, t), color);
    canvas.fill(Rect::new(x0, y0, t, arm), color);
    // Top-right
    canvas.fill(Rect::new(x1 - arm, y0, arm, t), color);
    canvas.fill(Rect::new(x1 - t, y0, t, arm), color);
    // Bottom-left
    canvas.fill(Rect::new(x0, y1 - t, arm, t), color);
    canvas.fill(Rect::new(x0, y1 - arm, t, arm), color);
    // Bottom-right
    canvas.fill(Rect::new(x1 - arm, y1 - t, arm, t), color);
    canvas.fill(Rect::new(x1 - t, y1 - arm, t, arm), color);
}

fn draw_telemetry_footer(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
    let theme = home.theme;
    let c = theme.colours;
    canvas.fill(bar, c.panel);
    canvas.hairline_h(bar.x, bar.y, bar.w, c.high);
    let cy = bar.y + bar.h * 0.5;
    let mut x = 14.0 * u;
    if let Some((said, _)) = &home.said {
        let fit = home.text.fit(said, 11.5 * u, Face::MonoBold, bar.w * 0.68);
        home.text.draw(canvas, (x, cy + 3.8 * u), &fit, 11.5 * u, Face::MonoBold, c.accent);
    } else {
        for (key, lbl) in [
            ("A", "PLAY"),
            ("X", "VERSIONS"),
            ("Y", "COMMANDS"),
            ("START", "MENU"),
            ("SEL", "VIEW"),
            ("LB/RB", "SYSTEM"),
        ] {
            if x + 100.0 * u > bar.w - 230.0 * u {
                break;
            }
            let kw = draw_keycap(canvas, &mut home.text, x, cy, key, &theme, u);
            x += kw + 5.0 * u;
            x += home.text.draw(canvas, (x, cy + 3.8 * u), lbl, 10.5 * u, Face::Mono, c.dim)
                + 14.0 * u;
        }
    }
    let status = "CPU 0.0% IDLE  ·  ZERO-POLL DRAW.RS";
    let sw = home.text.width(status, 10.0 * u, Face::Mono);
    canvas.circle((bar.w - sw - 26.0 * u, cy), 3.2 * u, Rgba::hex(0x22c55e));
    home.text.draw(
        canvas,
        (bar.w - sw - 16.0 * u, cy + 3.8 * u),
        status,
        10.0 * u,
        Face::Mono,
        c.dim,
    );
}
