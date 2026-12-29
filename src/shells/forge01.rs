//! **FORGE-01: Neo-Retro Command Deck** (matches `forge01-neo-retro.html` and its design notes).
//!
//! Three zones over the graphite 16px dot-matrix canvas:
//! - **Zone 1, Telemetry Header and Cartridge Tab Rail**: brand lockup with the amber `FORGE-01`
//!   badge and live library telemetry, the Command and Search trigger (`Y / CTRL+K / /`), the
//!   segmented REG-Vault quota meter, the `SPLIT | HERO | WALL | TABLE` view switch, `[START] MENU`
//!   and Settings; below it the machined system cartridge tabs (top-right chamfer, system colour
//!   strip, bus code and live ROM count).
//! - **Zone 2, Adaptive Matrix Workspace**: filter strip (stage chips and sort) over one of four
//!   views: the Tactile Split Deck (game rows with 5-LED compatibility meters beside the
//!   Telemetry and Art Bay), the Widescreen Hero Command Stage with its cartridge shelf, the
//!   Cartridge Wall, and the Dense Power Table (the last two with a compact action dock).
//! - **Zone 3, Hardware Prompt and Engine Bar**: controller glyph legend and engine status.
//!
//! The Raycast-style Command Palette (with the gamepad on-screen keyboard) replaces the shared
//! search strip, and phones get their own thumb-first layout ([`draw_mobile`]).
//!
//! Everything is static, event-driven drawing: no animation loops, so idle CPU stays at zero.

use crate::SYSTEMS;
use crate::draw::{Canvas, Face, Rect, Rgba, Text};
use crate::home::{
    FORGE_COMMANDS, FORGE_FILTERS, FORGE_HINTS, FORGE_SORTS, FocusZone, ForgeNav, Hit, Home,
    Layout, TabKind, bytes, short_system_code,
};
use crate::icons::ui;
use crate::library::Entry;
use crate::meta::{Facts, Stage};
use crate::meta_ui::ScanHit;
use crate::mobile::FrameMetrics;
use crate::theme::Theme;
use forge_app::ui_inspect::UiRegionKind;

use super::{console_bus_code, draw_csd_if_windowed, tab_info};

// ---------------------------------------------------------------------------------------------
// Palette and primitives
// ---------------------------------------------------------------------------------------------

/// FORGE-01 colour tokens (dark graphite or light drafting-paper), from the active theme.
#[derive(Clone, Copy)]
pub(crate) struct Pal {
    pub bg: Rgba,
    pub s1: Rgba,
    pub s2: Rgba,
    pub s3: Rgba,
    pub border: Rgba,
    pub border_hi: Rgba,
    pub ink: Rgba,
    pub dim: Rgba,
    pub muted: Rgba,
    pub accent: Rgba,
    pub accent2: Rgba,
    pub on_accent: Rgba,
    pub led_off: Rgba,
    pub light: bool,
}

impl Pal {
    /// The colours of the ways to play beside Play, as [`crate::style::launch_theme`] has them.
    fn launch(&self) -> Self {
        let s2 = self.s2.lerp(self.accent, if self.light { 0.20 } else { 0.26 });
        Self { s2, border: self.accent, border_hi: self.accent, ..*self }
    }

    pub(crate) fn of(theme: &Theme) -> Self {
        let c = theme.colours;
        let light = crate::style::is_light(c.background);
        Self {
            bg: c.background,
            s1: c.panel,
            s2: c.panel.lerp(c.raised, 0.45),
            s3: c.raised,
            border: c.panel.lerp(c.high, 0.62),
            border_hi: if light { c.high.darken(0.18) } else { c.high.lighten(0.06) },
            ink: c.text,
            dim: c.dim,
            muted: if light { c.dim.lerp(c.text, 0.1) } else { c.dim.lerp(c.background, 0.22) },
            accent: c.accent,
            accent2: if light { Rgba::hex(0x02779e) } else { Rgba::hex(0x22d3ee) },
            on_accent: c.on_accent,
            led_off: if light { Rgba::hex(0xcfcabc) } else { Rgba::hex(0x262c38) },
            light,
        }
    }

    /// The five compatibility stage colours (Nothing, Intro, Menu, In-Game, Playable).
    pub(crate) fn stage(&self, at: usize) -> Rgba {
        let dark = [0xf43f5e, 0xfb923c, 0xfacc15, 0x38bdf8, 0x22c55e];
        let light = [0xbe123c, 0xc2410c, 0xa16207, 0x0369a1, 0x15803d];
        Rgba::hex(if self.light { light[at.min(4)] } else { dark[at.min(4)] })
    }
}

/// Baseline that vertically centres text of `size` in `r`.
fn mid(r: Rect, size: f32) -> f32 {
    r.y + r.h * 0.5 + size * 0.36
}

/// A crisp rectangular border drawn as four fills (keeps inspector paint data honest).
pub(crate) fn stroke(canvas: &mut Canvas<'_>, r: Rect, w: f32, color: Rgba) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let w = w.max(1.0);
    canvas.fill(Rect::new(r.x, r.y, r.w, w), color);
    canvas.fill(Rect::new(r.x, r.y + r.h - w, r.w, w), color);
    canvas.fill(Rect::new(r.x, r.y + w, w, (r.h - 2.0 * w).max(0.0)), color);
    canvas.fill(Rect::new(r.x + r.w - w, r.y + w, w, (r.h - 2.0 * w).max(0.0)), color);
}

/// A filled box with a 1px border: the basic machined FORGE-01 surface.
pub(crate) fn boxed(canvas: &mut Canvas<'_>, r: Rect, fill: Rgba, border: Rgba) {
    canvas.fill(r, fill);
    stroke(canvas, r, 1.0, border);
}

/// Fills `r` with 45-degree cuts on its top-right (`tr`) and bottom-left (`bl`) corners.
pub(crate) fn notch_fill(canvas: &mut Canvas<'_>, r: Rect, tr: f32, bl: f32, color: Rgba) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    let tr = tr.min(r.h * 0.45).min(r.w * 0.45).max(0.0).round();
    let bl = bl.min(r.h * 0.45).min(r.w * 0.45).max(0.0).round();
    for i in 0..tr as i32 {
        let cut = tr - i as f32;
        canvas.fill(Rect::new(r.x, r.y + i as f32, r.w - cut, 1.0), color);
    }
    canvas.fill(Rect::new(r.x, r.y + tr, r.w, (r.h - tr - bl).max(0.0)), color);
    for i in 0..bl as i32 {
        let cut = i as f32 + 1.0;
        canvas.fill(Rect::new(r.x + cut, r.y + r.h - bl + i as f32, r.w - cut, 1.0), color);
    }
}

/// The 2px hard focus outline drawn 1px outside a control.
pub(crate) fn focus_ring(canvas: &mut Canvas<'_>, r: Rect, color: Rgba, u: f32) {
    let o = (1.0 * u).max(1.0);
    let w = (2.0 * u).max(2.0);
    stroke(
        canvas,
        Rect::new(r.x - o - w, r.y - o - w, r.w + 2.0 * (o + w), r.h + 2.0 * (o + w)),
        w,
        color,
    );
}

/// Viewfinder L-shaped corner brackets inset 6px inside `r`.
pub(crate) fn vf_corners(canvas: &mut Canvas<'_>, r: Rect, color: Rgba, u: f32) {
    let arm = (12.0 * u).min(r.w * 0.2).min(r.h * 0.2);
    let t = (2.0 * u).max(1.5);
    let pad = 6.0 * u;
    let (x0, y0, x1, y1) = (r.x + pad, r.y + pad, r.x + r.w - pad, r.y + r.h - pad);
    for (x, y, sx, sy) in
        [(x0, y0, 1.0, 1.0), (x1, y0, -1.0, 1.0), (x0, y1, 1.0, -1.0), (x1, y1, -1.0, -1.0)]
    {
        let hx = if sx > 0.0 { x } else { x - arm };
        let vy = if sy > 0.0 { y } else { y - arm };
        let hy = if sy > 0.0 { y } else { y - t };
        let vx = if sx > 0.0 { x } else { x - t };
        canvas.fill(Rect::new(hx, hy, arm, t), color);
        canvas.fill(Rect::new(vx, vy, t, arm), color);
    }
}

/// A keyboard-style key cap chip (`[A]`, `[START]`, `[Y / CTRL+K]`); returns its width.
#[allow(clippy::too_many_arguments)]
pub(crate) fn kbd_chip(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    x: f32,
    cy: f32,
    label: &str,
    accent: bool,
    p: &Pal,
    u: f32,
) -> f32 {
    let sz = 10.0 * u;
    let w = text.width(label, sz, Face::MonoBold) + 11.0 * u;
    let h = 17.0 * u;
    let r = Rect::new(x, cy - h * 0.5, w, h);
    let (bg, bd, fg) =
        if accent { (p.accent.alpha(40), p.accent, p.accent) } else { (p.s3, p.border_hi, p.ink) };
    canvas.fill(r, bg);
    stroke(canvas, r, 1.0, bd);
    canvas.fill(Rect::new(r.x, r.y + r.h - 2.0 * u, r.w, 2.0 * u), bd);
    text.draw_centred(
        canvas,
        (r.x + w * 0.5, cy + sz * 0.33 - 0.5 * u),
        label,
        sz,
        Face::MonoBold,
        fg,
    );
    w
}

/// Chip flavours: plain, core (cyan), version (bright border) or system-tinted.
#[derive(Clone, Copy)]
pub(crate) enum Chip {
    Plain,
    Core,
    Ver,
    Tint(Rgba),
    Active,
}

/// A small mono tag chip; returns its width.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tag_chip(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    x: f32,
    cy: f32,
    label: &str,
    kind: Chip,
    p: &Pal,
    u: f32,
) -> f32 {
    let sz = 10.0 * u;
    let w = text.width(label, sz, Face::MonoBold) + 12.0 * u;
    let h = 19.0 * u;
    let r = Rect::new(x, cy - h * 0.5, w, h);
    let (bg, bd, fg) = match kind {
        Chip::Plain => (p.bg, p.border, p.dim),
        Chip::Core => (p.bg, p.accent2.alpha(110), p.accent2),
        Chip::Ver => (p.bg, p.border_hi, p.ink),
        Chip::Tint(c) => (p.bg, c, c),
        Chip::Active => (p.accent.alpha(36), p.accent, p.accent),
    };
    boxed(canvas, r, bg, bd);
    text.draw_centred(canvas, (r.x + w * 0.5, mid(r, sz)), label, sz, Face::MonoBold, fg);
    w
}

/// Width of a [`tag_chip`] without drawing it.
fn chip_w(text: &Text, label: &str, u: f32) -> f32 {
    text.width(label, 10.0 * u, Face::MonoBold) + 12.0 * u
}

/// The iconic 5-segment LED compatibility meter, optionally with its stage label; returns width.
#[allow(clippy::too_many_arguments)]
pub(crate) fn led_meter(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    x: f32,
    cy: f32,
    stage: Option<Stage>,
    label: bool,
    p: &Pal,
    u: f32,
) -> f32 {
    let seg_w = 6.0 * u;
    let seg_h = 10.0 * u;
    let gap = 2.0 * u;
    let frame = Rect::new(
        x,
        cy - seg_h * 0.5 - 4.0 * u,
        5.0 * seg_w + 4.0 * gap + 10.0 * u,
        seg_h + 8.0 * u,
    );
    boxed(canvas, frame, p.bg, p.border);
    let (lit, col) = match stage {
        Some(st) => (st.at() + 1, p.stage(st.at())),
        None => (0, p.dim),
    };
    for i in 0..5 {
        let r =
            Rect::new(frame.x + 5.0 * u + i as f32 * (seg_w + gap), cy - seg_h * 0.5, seg_w, seg_h);
        canvas.fill(r, if i < lit { col } else { p.led_off });
    }
    let mut w = frame.w;
    if label {
        let words = stage.map_or("UNTESTED", stage_word);
        let lx = frame.x + frame.w + 6.0 * u;
        text.draw(
            canvas,
            (lx, cy + 3.4 * u),
            words,
            9.5 * u,
            Face::MonoBold,
            if stage.is_some() { col } else { p.dim },
        );
        w += 6.0 * u + (58.0 * u).max(text.width(words, 9.5 * u, Face::MonoBold));
    }
    w
}

/// Width of a [`led_meter`] without drawing it.
fn led_w(text: &Text, stage: Option<Stage>, label: bool, u: f32) -> f32 {
    let base = 30.0 * u + 8.0 * u + 10.0 * u;
    if label {
        let words = stage.map_or("UNTESTED", stage_word);
        base + 6.0 * u + (58.0 * u).max(text.width(words, 9.5 * u, Face::MonoBold))
    } else {
        base
    }
}

fn stage_word(st: Stage) -> &'static str {
    match st {
        Stage::Nothing => "NOTHING",
        Stage::Picture => "INTRO",
        Stage::Responds => "MENU",
        Stage::InGame => "IN-GAME",
        Stage::Playable => "PLAYABLE",
    }
}

/// A header-style machined button (`hdr-btn`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn hdr_btn(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    r: Rect,
    label: &str,
    primary: bool,
    focused: bool,
    p: &Pal,
    u: f32,
) {
    let (bg, bd, fg) =
        if primary { (p.accent, p.accent, p.on_accent) } else { (p.s2, p.border, p.ink) };
    canvas.fill(
        Rect::new(r.x, r.y + 2.0 * u, r.w, r.h),
        Rgba(0, 0, 0, if p.light { 30 } else { 120 }),
    );
    boxed(canvas, r, bg, bd);
    let sz = 10.5 * u;
    let fit = text.fit(label, sz, Face::MonoBold, r.w - 10.0 * u);
    text.draw_centred(canvas, (r.x + r.w * 0.5, mid(r, sz)), &fit, sz, Face::MonoBold, fg);
    if focused {
        focus_ring(canvas, r, if primary { p.ink } else { p.accent }, u);
    }
}

/// Width a [`hdr_btn`] needs for `label`.
fn hdr_w(text: &Text, label: &str, u: f32) -> f32 {
    text.width(label, 10.5 * u, Face::MonoBold) + 20.0 * u
}

/// The chamfered amber primary launch trigger (`PLAY` or `STREAM`).
pub(crate) fn btn_play_label(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    r: Rect,
    label: &str,
    focused: bool,
    p: &Pal,
    u: f32,
) {
    notch_fill(canvas, r, 8.0 * u, 8.0 * u, p.accent);
    canvas.fill(Rect::new(r.x + 1.0, r.y, r.w - 9.0 * u, 1.0), p.accent.lighten(0.35));
    let sz = 13.0 * u;
    let tw = text.width(label, sz, Face::Bold);
    let isz = 12.0 * u;
    let total = tw + isz + 6.0 * u;
    let x = r.x + (r.w - total) * 0.5;
    text.draw(canvas, (x, mid(r, isz) + 0.5 * u), ui::PLAY, isz, Face::Icons, p.on_accent);
    text.draw(canvas, (x + isz + 6.0 * u, mid(r, sz)), label, sz, Face::Bold, p.on_accent);
    if focused {
        focus_ring(canvas, r, p.ink, u);
    }
}

/// A tactile two-line action button (`VER 3x`, `SCRAPE SYNC`, ...) or icon + subline (`ui::STAR` + `FAV`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn btn_tac(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    r: Rect,
    top: &str,
    top_face: Face,
    sub: &str,
    lit: bool,
    focused: bool,
    p: &Pal,
    u: f32,
) {
    let (bg, bd, fg) =
        if lit { (p.accent.alpha(36), p.accent, p.accent) } else { (p.s2, p.border_hi, p.ink) };
    boxed(canvas, r, bg, bd);
    canvas.fill(Rect::new(r.x, r.y + r.h - 2.0 * u, r.w, 2.0 * u), bd);
    let s1 = if matches!(top_face, Face::Icons) { 13.0 * u } else { 9.5 * u };
    let s2 = 8.5 * u;
    let cy = r.y + r.h * 0.5;
    if sub.is_empty() {
        text.draw_centred(canvas, (r.x + r.w * 0.5, mid(r, s1)), top, s1, top_face, fg);
    } else {
        let t1 = if matches!(top_face, Face::Icons) {
            std::borrow::Cow::Borrowed(top)
        } else {
            text.fit(top, s1, top_face, r.w - 6.0 * u)
        };
        text.draw_centred(canvas, (r.x + r.w * 0.5, cy - 1.0 * u), &t1, s1, top_face, fg);
        let t2 = text.fit(sub, s2, Face::Mono, r.w - 6.0 * u);
        text.draw_centred(
            canvas,
            (r.x + r.w * 0.5, cy + 10.5 * u),
            &t2,
            s2,
            Face::Mono,
            if lit { p.accent } else { p.dim },
        );
    }
    if focused {
        focus_ring(canvas, r, p.accent, u);
    }
}

/// A filter chip button (`chip-btn`).
#[allow(clippy::too_many_arguments)]
fn chip_btn(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    r: Rect,
    label: &str,
    active: bool,
    focused: bool,
    p: &Pal,
    u: f32,
) {
    let (bg, bd, fg) =
        if active { (p.accent.alpha(36), p.accent, p.accent) } else { (p.s2, p.border, p.dim) };
    boxed(canvas, r, bg, bd);
    let sz = 10.5 * u;
    text.draw_centred(canvas, (r.x + r.w * 0.5, mid(r, sz)), label, sz, Face::MonoBold, fg);
    if focused {
        focus_ring(canvas, r, p.accent, u);
    }
}

/// Small view-mode glyphs drawn from rects (split, hero, wall, table).
fn view_glyph(canvas: &mut Canvas<'_>, x: f32, y: f32, s: f32, layout: Layout, col: Rgba) {
    let k = s / 16.0;
    let r = |a: f32, b: f32, w: f32, h: f32| Rect::new(x + a * k, y + b * k, w * k, h * k);
    let parts: &[(f32, f32, f32, f32)] = match layout {
        Layout::List => &[
            (1.0, 2.0, 8.0, 3.0),
            (1.0, 6.5, 8.0, 3.0),
            (1.0, 11.0, 8.0, 3.0),
            (10.5, 2.0, 4.5, 12.0),
        ],
        Layout::Showcase => &[
            (1.0, 2.0, 14.0, 7.5),
            (1.0, 11.0, 4.0, 3.0),
            (6.0, 11.0, 4.0, 3.0),
            (11.0, 11.0, 4.0, 3.0),
        ],
        Layout::Tiles => &[
            (1.0, 2.0, 6.0, 5.5),
            (9.0, 2.0, 6.0, 5.5),
            (1.0, 9.0, 6.0, 5.5),
            (9.0, 9.0, 6.0, 5.5),
        ],
        Layout::Compact => &[
            (1.0, 2.0, 14.0, 2.2),
            (1.0, 5.8, 14.0, 2.0),
            (1.0, 9.4, 14.0, 2.0),
            (1.0, 13.0, 14.0, 2.0),
        ],
    };
    for &(a, b, w, h) in parts {
        canvas.fill(r(a, b, w, h), col);
    }
}

fn view_name(layout: Layout) -> &'static str {
    match layout {
        Layout::List => "SPLIT",
        Layout::Showcase => "HERO",
        Layout::Tiles => "WALL",
        Layout::Compact => "TABLE",
    }
}

const VIEWS: [Layout; 4] = [Layout::List, Layout::Showcase, Layout::Tiles, Layout::Compact];

/// Short CPU bus spec printed on PCB blueprint cards.
fn bus_spec(folder: &str) -> &'static str {
    match folder {
        "nes" => "2A03 @ 1.79MHz",
        "snes" => "65816 @ 3.58MHz",
        "md" => "68000 @ 7.67MHz",
        "n64" => "VR4300 @ 93MHz",
        "psx" => "R3000A @ 33MHz",
        "ps2" => "EE @ 295MHz",
        "dc" => "SH-4 @ 200MHz",
        "gc" => "Gekko @ 486MHz",
        "gba" => "ARM7TDMI @ 16MHz",
        "gb" => "LR35902 @ 4.19MHz",
        "nds" => "ARM946E @ 67MHz",
        "xbox" => "PIII @ 733MHz",
        "sms" | "sg1000" | "colecovision" => "Z80 @ 3.58MHz",
        "pcengine" => "HuC6280 @ 7.16MHz",
        "neogeo" => "68000 @ 12MHz",
        "ngp" => "TLCS-900H @ 6.1MHz",
        "wonderswan" => "V30MZ @ 3.07MHz",
        "lynx" => "65SC02 @ 4MHz",
        "atari2600" => "6507 @ 1.19MHz",
        "intellivision" => "CP1610 @ 0.89MHz",
        "odyssey2" => "8048 @ 1.79MHz",
        "vectrex" => "6809 @ 1.5MHz",
        "arcade" => "JAMMA 2x28",
        "nx2" => "A78C @ 1.1GHz",
        _ => "FORGE-ABI CORE",
    }
}

// ---------------------------------------------------------------------------------------------
// Per-game facts gathered once per draw
// ---------------------------------------------------------------------------------------------

/// Everything the FORGE-01 views print about one game.
struct Dossier {
    entry: Entry,
    subsystem: crate::subsystems::Subsystem,
    format: std::borrow::Cow<'static, str>,
    title: String,
    facts: Option<std::sync::Arc<Facts>>,
    stage: Option<Stage>,
    year: Option<u16>,
    dev: String,
    publisher: String,
    genre: String,
    players: String,
    region: String,
    versions: usize,
    cores: usize,
    core: String,
    crc: String,
    scraped: bool,
    favorite: bool,
    sys_col: Rgba,
}

impl Dossier {
    fn of(home: &mut Home, group_at: usize) -> Self {
        let group = home.groups[group_at].clone();
        let entry = home.entry(group.chosen()).clone();
        let title = home.display_name(&entry);
        let facts = home.facts_only_of(&entry);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        let dev = facts
            .as_ref()
            .and_then(|f| f.developer.as_ref())
            .map(|d| d.value.clone())
            .unwrap_or_default();
        let publisher = facts
            .as_ref()
            .and_then(|f| f.publisher.as_ref())
            .map(|d| d.value.clone())
            .unwrap_or_default();
        let genre = facts
            .as_ref()
            .and_then(|f| f.genres.as_ref())
            .and_then(|g| g.value.first().cloned())
            .unwrap_or_default();
        let players = match facts.as_ref().and_then(|f| f.players.as_ref()).map(|p| p.value) {
            Some(1) => "1P".to_owned(),
            Some(n) => format!("1-{n}P"),
            None => "-".to_owned(),
        };
        let tags = entry.tags();
        let region = if tags.is_empty() { "-".to_owned() } else { tags.to_uppercase() };
        let sys = &SYSTEMS[entry.system];
        let core = crate::games::player_for(entry.system, &entry.path).name().to_owned();
        let crc = if entry.is_arcade() {
            entry.identity.as_ref().and_then(|i| i.serial.clone()).unwrap_or_default()
        } else {
            entry
                .identity
                .as_ref()
                .and_then(|i| i.file.as_ref().or(i.data.as_ref()))
                .map(|h| h.crc32.to_uppercase())
                .unwrap_or_else(|| match entry.id_kind {
                    crate::library::IdKind::Hash => "VERIFIED".to_owned(),
                    crate::library::IdKind::Name => "NAME MATCH".to_owned(),
                    crate::library::IdKind::Manual => "MANUAL".to_owned(),
                    crate::library::IdKind::None if home.library.is_working() => {
                        "IDENTIFYING".to_owned()
                    }
                    crate::library::IdKind::None => "UNIDENTIFIED".to_owned(),
                })
        };
        let scraped = home.group_scraped(group_at);
        let favorite = home.is_group_favorite(&group);
        let sys_col = home.theme.colours.system(entry.system);
        let subsystem = entry.subsystem();
        let format = entry.file_format();
        Self {
            subsystem,
            format,
            title,
            stage,
            year,
            dev,
            publisher,
            genre,
            players,
            region,
            versions: group.versions.len(),
            cores: sys.cores.len(),
            core,
            crc,
            scraped,
            favorite,
            sys_col,
            facts,
            entry,
        }
    }

    fn sys(&self) -> &'static crate::System {
        &SYSTEMS[self.entry.system]
    }

    fn subline(&self) -> String {
        let mut parts = Vec::new();
        parts.push(self.subsystem.label.to_owned());
        parts.push(self.format.as_ref().to_owned());
        if !self.dev.is_empty() {
            parts.push(self.dev.clone());
        }
        if let Some(y) = self.year {
            parts.push(y.to_string());
        }
        if !self.genre.is_empty() {
            parts.push(self.genre.clone());
        }
        if self.dev.is_empty() && self.year.is_none() && self.genre.is_empty() {
            parts.push(bytes(self.entry.size));
        }
        parts.join(" \u{b7} ")
    }

    /// What [`Self::crc`] is: an arcade set is known by its name.
    fn code(&self, crc: &'static str) -> &'static str {
        if self.entry.is_arcade() { "SET" } else { crc }
    }

    /// Whom the description is from, as its source asks for.
    fn credit(&self) -> String {
        match self.facts.as_ref().and_then(|f| f.description.as_ref()) {
            Some(from) if self.scraped => format!("{} // METADATA", from.credit.name),
            _ if self.scraped => "SCRAPED METADATA".into(),
            _ => "LOCAL HASH INDEX // UNSCRAPED".into(),
        }
    }

    fn description(&self) -> String {
        self.facts
            .as_ref()
            .and_then(|f| f.description.as_ref())
            .map(|d| d.value.clone())
            .unwrap_or_else(|| {
                "Metadata not yet scraped. Press SCRAPE to fetch box art and the dossier, or RE-SEARCH to pick a match by hand."
                    .to_owned()
            })
    }

    fn sessions(&self) -> String {
        match self.entry.plays {
            0 => "NEVER PLAYED".to_owned(),
            1 => "1 SESSION".to_owned(),
            n => format!("{n} SESSIONS"),
        }
    }
}

/// Draws the game's box art inside `r`, or the engineered PCB blueprint card when unscraped.
fn cover_art(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    r: Rect,
    d: &Dossier,
    p: &Pal,
    u: f32,
    compact: bool,
) {
    let (_, pic) = home.facts_of(&d.entry);
    if let Some(img) = pic {
        let a = home.anim.art_alpha(img.tex_id(), canvas.is_gpu());
        canvas.fill(r, p.bg);
        canvas.image_contain(r, &img, a);
        stroke(canvas, r, 1.0, p.border_hi);
        return;
    }
    pcb_card(&mut home.text, canvas, r, d, p, u, compact);
}

/// The ROM cartridge blueprint (PCB) no-art card: schematic grid, bus spec, CRC and edge pins.
fn pcb_card(
    text: &mut Text,
    canvas: &mut Canvas<'_>,
    r: Rect,
    d: &Dossier,
    p: &Pal,
    u: f32,
    compact: bool,
) {
    let base = if p.light { Rgba::hex(0xe2ebf0) } else { Rgba::hex(0x101822) };
    let ink = if p.light { Rgba::hex(0x0e1d2b) } else { Rgba::hex(0xe6f4ff) };
    canvas.fill(r, base);
    let grid = p.accent2.alpha(if p.light { 24 } else { 18 });
    let step = (14.0 * u).max(6.0);
    let mut gx = r.x + step;
    while gx < r.x + r.w {
        canvas.fill(Rect::new(gx.round(), r.y, 1.0, r.h), grid);
        gx += step;
    }
    let mut gy = r.y + step;
    while gy < r.y + r.h {
        canvas.fill(Rect::new(r.x, gy.round(), r.w, 1.0), grid);
        gy += step;
    }
    stroke(canvas, r, 1.0, p.border_hi);
    let code = console_bus_code(d.sys().folder);
    canvas.push_clip(r);
    if compact || r.w < 70.0 * u {
        let band = Rect::new(r.x, r.y, r.w, (r.h * 0.18).max(8.0 * u));
        canvas.fill(band, d.sys_col);
        let sz = (band.h * 0.62).min(8.0 * u);
        let label = text.fit(code, sz, Face::MonoBold, band.w - 4.0 * u);
        text.draw(
            canvas,
            (band.x + 3.0 * u, mid(band, sz)),
            &label,
            sz,
            Face::MonoBold,
            Rgba::hex(0x0b0d10),
        );
        let pins = 5;
        let pw = r.w / (pins as f32 * 1.6);
        for i in 0..pins {
            let x = r.x + pw * 0.4 + i as f32 * pw * 1.6;
            canvas.fill(Rect::new(x, r.y + r.h - 0.14 * r.h, pw, 0.14 * r.h), Rgba::hex(0xd49b2a));
        }
        canvas.pop_clip();
        return;
    }
    let pad = (10.0 * u).min(r.w * 0.07);
    let inner = Rect::new(r.x + pad, r.y + pad, r.w - 2.0 * pad, r.h - 2.0 * pad);
    let hs = 9.0 * u;
    let head_y = inner.y + hs;
    let region = if d.region == "-" { "ROM" } else { d.region.as_str() };
    let rw = text.width(region, hs, Face::MonoBold);
    let head_raw = if inner.w < 110.0 * u { code.to_owned() } else { format!("{code} // PCB-ROM") };
    let show_region =
        inner.w >= 92.0 * u && text.width(&head_raw, hs, Face::MonoBold) + rw + 6.0 * u <= inner.w;
    let head_room = if show_region { (inner.w - rw - 6.0 * u).max(14.0 * u) } else { inner.w };
    let head_fit = text.fit(&head_raw, hs, Face::MonoBold, head_room);
    text.draw(canvas, (inner.x, head_y), &head_fit, hs, Face::MonoBold, p.accent2);
    if show_region {
        text.draw(canvas, (inner.x + inner.w - rw, head_y), region, hs, Face::MonoBold, p.accent2);
    }
    canvas.fill(Rect::new(inner.x, head_y + 5.0 * u, inner.w, 1.0), p.accent2.alpha(110));
    let ts = (16.0 * u).min(inner.w / 8.0).max(9.0 * u);
    let lines = text.wrap(&d.title.to_uppercase(), ts, Face::Bold, inner.w, 3);
    let mut y = head_y + 10.0 * u + ts;
    for line in &lines {
        text.draw(canvas, (inner.x, y), line, ts, Face::Bold, ink);
        y += ts * 1.14;
    }
    y += 2.0 * u;
    let ss = 8.5 * u;
    for spec in [
        format!("BUS: {}", bus_spec(d.sys().folder)),
        format!("{}: {}", d.code("CRC32"), d.crc),
        format!("CORE: {}", d.core.to_uppercase()),
    ] {
        if y + ss > inner.y + inner.h - 26.0 * u {
            break;
        }
        let fit = text.fit(&spec, ss, Face::Mono, inner.w);
        text.draw(canvas, (inner.x, y + ss), &fit, ss, Face::Mono, ink.alpha(220));
        y += ss + 4.0 * u;
    }
    let stamp = if d.scraped { "BLUEPRINT PREVIEW" } else { "UNSCRAPED ROM" };
    let sw = text.width(stamp, 8.0 * u, Face::MonoBold) + 10.0 * u;
    let sr = Rect::new(inner.x, y + 2.0 * u, sw, 13.0 * u);
    if sr.y + sr.h < inner.y + inner.h - 16.0 * u {
        // Dashed stamp border.
        let dash = 3.0 * u;
        let mut x = sr.x;
        while x < sr.x + sr.w {
            let w = dash.min(sr.x + sr.w - x);
            canvas.fill(Rect::new(x, sr.y, w, 1.0), p.accent);
            canvas.fill(Rect::new(x, sr.y + sr.h - 1.0, w, 1.0), p.accent);
            x += dash * 2.0;
        }
        canvas.fill(Rect::new(sr.x, sr.y, 1.0, sr.h), p.accent);
        canvas.fill(Rect::new(sr.x + sr.w - 1.0, sr.y, 1.0, sr.h), p.accent);
        text.draw_centred(
            canvas,
            (sr.x + sr.w * 0.5, mid(sr, 8.0 * u)),
            stamp,
            8.0 * u,
            Face::MonoBold,
            p.accent,
        );
    }
    // 12 gold edge-connector pins.
    let pins_y = r.y + r.h - 14.0 * u;
    canvas.fill(Rect::new(r.x + pad, pins_y, r.w - 2.0 * pad, 1.0), p.accent.alpha(115));
    let n = 12.0;
    let gap = 3.0 * u;
    let pw = ((r.w - 2.0 * pad) - gap * (n - 1.0)) / n;
    for i in 0..12 {
        let x = r.x + pad + i as f32 * (pw + gap);
        canvas.fill(Rect::new(x, pins_y + 3.0 * u, pw, 10.0 * u), Rgba::hex(0xd49b2a));
        canvas.fill(Rect::new(x, pins_y + 3.0 * u, pw, 4.0 * u), Rgba::hex(0xf5b942));
    }
    canvas.pop_clip();
}

/// Miniature cover thumbnail for rows and palette results.
fn mini_thumb(home: &mut Home, canvas: &mut Canvas<'_>, r: Rect, d: &Dossier, p: &Pal, u: f32) {
    canvas.fill(r, p.bg);
    cover_art(home, canvas, r, d, p, u, true);
}

// ---------------------------------------------------------------------------------------------
// Desktop shell
// ---------------------------------------------------------------------------------------------

/// Renders the complete FORGE-01 desktop shell and returns the overlay bounding rect.
pub fn draw(home: &mut Home, canvas: &mut Canvas<'_>, u: f32) -> Rect {
    let size = canvas.size();
    let p = Pal::of(&home.theme);
    let head_h = 48.0 * u;
    let rail_h = 40.0 * u;
    let foot_h = 30.0 * u;
    home.forge_nav = ForgeNav { header_rows: 1, ..ForgeNav::default() };
    home.mobile_carousel_rect = Rect::new(0.0, 0.0, 0.0, 0.0);

    draw_header(home, canvas, Rect::new(0.0, 0.0, size.0, head_h), &p, u);
    let rail = Rect::new(0.0, head_h, size.0, rail_h);
    draw_sys_rail(home, canvas, rail, &p, u, false);
    let mut work =
        Rect::new(0.0, head_h + rail_h, size.0, (size.1 - head_h - rail_h - foot_h).max(80.0 * u));
    draw_scrape_banner(home, canvas, &mut work, &p, u);
    canvas.push_region(UiRegionKind::Library, "workspace", "Adaptive Matrix Workspace", work);

    if home.library.games.is_empty() {
        home.draw_empty(canvas, work, u);
    } else {
        match home.layout {
            Layout::List => draw_split(home, canvas, work, &p, u),
            Layout::Showcase => draw_hero(home, canvas, work, &p, u, false),
            Layout::Tiles => draw_wall(home, canvas, work, &p, u, false),
            Layout::Compact => draw_table(home, canvas, work, &p, u),
        }
    }
    draw_footer(home, canvas, Rect::new(0.0, size.1 - foot_h, size.0, foot_h), &p, u);
    if home.search.open || home.search.keys.is_some() {
        draw_palette(home, canvas, Rect::new(0.0, 0.0, size.0, size.1), &p, u, false);
    }
    draw_toast(home, canvas, Rect::new(0.0, 0.0, size.0, size.1 - foot_h), &p, u);
    Rect::new(0.0, head_h, size.0, size.1 - head_h - foot_h)
}

/// Library telemetry: ROM count, systems, scraped share and playable share (O(1) cached).
fn telemetry(home: &Home) -> (String, String) {
    let n = home.groups.len();
    let systems = home.tabs().iter().filter(|t| matches!(t, TabKind::System(_))).count();
    let (scraped, playable) = home.scraped_and_playable_counts();
    let pct = (playable * 100).checked_div(n).unwrap_or(0);
    (
        format!("{n} ROMS \u{b7} {systems} SYSTEMS \u{b7} "),
        format!("{scraped}/{n} SCRAPED \u{b7} {pct}% PLAYABLE"),
    )
}

fn brand_mark(home: &mut Home, canvas: &mut Canvas<'_>, r: Rect, p: &Pal, u: f32) {
    crate::style::draw_shell_logo(
        canvas,
        &mut home.text,
        r,
        crate::theme::UiStyle::Forge01,
        p.accent,
        p.s2,
        p.ink,
        u,
    );
}

fn draw_header(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, p: &Pal, u: f32) {
    canvas.fill(bar, p.s1);
    canvas.fill(Rect::new(bar.x, bar.y + bar.h - 1.0, bar.w, 1.0), p.border);
    canvas.push_region(UiRegionKind::TopBar, "header", "Telemetry Header", bar);
    home.hits.push((bar, Hit::TitleBarDrag));

    // Brand lockup.
    let mark = Rect::new(bar.x + 14.0 * u, bar.y + (bar.h - 28.0 * u) * 0.5, 28.0 * u, 28.0 * u);
    brand_mark(home, canvas, mark, p, u);
    let tx = mark.x + mark.w + 10.0 * u;
    let nw =
        home.text.draw(canvas, (tx, bar.y + 22.0 * u), "EMUFORGE", 14.0 * u, Face::Bold, p.ink);
    let badge = Rect::new(
        tx + nw + 6.0 * u,
        bar.y + 10.0 * u,
        home.text.width("FORGE-01", 9.5 * u, Face::MonoBold) + 10.0 * u,
        15.0 * u,
    );
    canvas.fill(badge, p.accent);
    home.text.draw_centred(
        canvas,
        (badge.x + badge.w * 0.5, mid(badge, 9.5 * u)),
        "FORGE-01",
        9.5 * u,
        Face::MonoBold,
        p.on_accent,
    );
    let (t1, t2) = telemetry(home);
    let w1 = home.text.draw(canvas, (tx, bar.y + 37.0 * u), &t1, 10.0 * u, Face::Mono, p.dim);
    let w2 = home.text.draw(
        canvas,
        (tx + w1, bar.y + 37.0 * u),
        &t2,
        10.0 * u,
        Face::MonoBold,
        p.accent2,
    );
    let brand_right = (badge.x + badge.w).max(tx + w1 + w2) + 16.0 * u;

    // Right-hand actions, laid out from the window controls inward.
    let mut right = draw_csd_if_windowed(home, canvas, bar, u) - 4.0 * u;
    let bh = 30.0 * u;
    let by = bar.y + (bar.h - bh) * 0.5;
    // The room's games menu only switches the game: no quick menu or settings there.
    if !home.picker_hides(Hit::Settings) {
        let gear = Rect::new(right - bh, by, bh, bh);
        let gear_foc = home.forge_focus_of(Hit::Settings) == Some(true);
        hdr_btn(canvas, &mut home.text, gear, "", false, gear_foc, p, u);
        home.text.draw_centred(
            canvas,
            (gear.x + gear.w * 0.5, mid(gear, 14.0 * u)),
            ui::GEAR,
            14.0 * u,
            Face::Icons,
            p.ink,
        );
        home.hits.push((gear, Hit::Settings));
        right = gear.x - 8.0 * u;
    }

    if !home.picker_hides(Hit::StartMenu) {
        let chip_lbl = "START";
        let menu_w = home.text.width(chip_lbl, 10.0 * u, Face::MonoBold)
            + 11.0 * u
            + home.text.width("MENU", 10.5 * u, Face::MonoBold)
            + 26.0 * u;
        let menu = Rect::new(right - menu_w, by, menu_w, bh);
        let menu_foc = home.forge_focus_of(Hit::StartMenu) == Some(true);
        hdr_btn(canvas, &mut home.text, menu, "", false, menu_foc, p, u);
        let cw = kbd_chip(
            canvas,
            &mut home.text,
            menu.x + 9.0 * u,
            menu.y + menu.h * 0.5,
            chip_lbl,
            false,
            p,
            u,
        );
        home.text.draw(
            canvas,
            (menu.x + 14.0 * u + cw, mid(menu, 10.5 * u)),
            "MENU",
            10.5 * u,
            Face::MonoBold,
            p.ink,
        );
        home.hits.push((menu, Hit::StartMenu));
        right = menu.x - 8.0 * u;
    }
    right = crate::live_rooms::draw_light(home, canvas, right, by + bh * 0.5, bh, u);

    // REG-Vault quota pill is only shown while an active metadata scrape/scan is running.
    let scraping = crate::shells::regvault_scan(home);
    let space = right - brand_right;
    let seg_full = 64.0 * u;
    let seg_icon = 30.0 * u;
    let quota_w = 190.0 * u;
    let min_cmd = 180.0 * u;
    let (seg_w, show_text, show_quota) =
        if scraping && space >= seg_full * 4.0 + 6.0 * u + quota_w + min_cmd + 24.0 * u {
            (seg_full, true, true)
        } else if space >= seg_full * 4.0 + 6.0 * u + min_cmd + 16.0 * u {
            (seg_full, true, false)
        } else {
            (seg_icon, false, false)
        };
    let sw = Rect::new(right - (seg_w * 4.0 + 6.0 * u), by, seg_w * 4.0 + 6.0 * u, bh);
    boxed(canvas, sw, p.bg, p.border);
    let view_foc = home.focus == FocusZone::TopBar(1);
    for (i, layout) in VIEWS.into_iter().enumerate() {
        let sr =
            Rect::new(sw.x + 3.0 * u + i as f32 * seg_w, sw.y + 3.0 * u, seg_w, sw.h - 6.0 * u);
        let active = home.layout == layout;
        if active {
            canvas.fill(sr, p.accent);
        }
        let col = if active { p.on_accent } else { p.dim };
        let gs = 12.0 * u;
        if show_text {
            let label = view_name(layout);
            let lw = home.text.width(label, 10.5 * u, Face::MonoBold);
            let x0 = sr.x + (sr.w - gs - 4.0 * u - lw) * 0.5;
            view_glyph(canvas, x0, sr.y + (sr.h - gs) * 0.5, gs, layout, col);
            home.text.draw(
                canvas,
                (x0 + gs + 4.0 * u, mid(sr, 10.5 * u)),
                label,
                10.5 * u,
                Face::MonoBold,
                col,
            );
        } else {
            view_glyph(canvas, sr.x + (sr.w - gs) * 0.5, sr.y + (sr.h - gs) * 0.5, gs, layout, col);
        }
        home.hits.push((sr, Hit::SetLayout(layout)));
    }
    if view_foc {
        focus_ring(canvas, sw, p.accent, u);
    }
    right = sw.x - 8.0 * u;

    if show_quota {
        let q = Rect::new(right - quota_w, by + 2.0 * u, quota_w, bh - 4.0 * u);
        draw_quota_pill(home, canvas, q, p, u);
        right = q.x - 12.0 * u;
    }

    // Command and search trigger fills the middle cleanly, rebalanced when quota is hidden.
    let avail = (right - brand_right - 12.0 * u).max(0.0);
    let cmd_w = avail.min(540.0 * u);
    if cmd_w >= 120.0 * u {
        let cmd_x = brand_right + ((avail - cmd_w) * 0.5).max(0.0);
        let cmd = Rect::new(cmd_x, by - 1.0 * u, cmd_w, bh + 2.0 * u);
        draw_cmd_trigger(home, canvas, cmd, p, u);
    }
}

fn draw_quota_pill(home: &mut Home, canvas: &mut Canvas<'_>, q: Rect, p: &Pal, u: f32) {
    boxed(canvas, q, p.s2, p.border);
    let used = home.meta.as_ref().map_or(0, crate::meta::Meta::regvault_today);
    let limit = home.meta.as_ref().map_or(1000, crate::meta::Meta::regvault_limit).max(1);
    let sz = 10.0 * u;
    let mut x = q.x + 8.0 * u;
    x += home.text.draw(canvas, (x, mid(q, sz)), "REG-VAULT", sz, Face::Mono, p.dim) + 7.0 * u;
    let lit = ((used as f32 / limit as f32) * 10.0).round() as usize;
    for i in 0..10 {
        let col = if i < lit { if i >= 8 { p.accent } else { p.accent2 } } else { p.led_off };
        canvas.fill(
            Rect::new(x + i as f32 * 7.0 * u, q.y + (q.h - 10.0 * u) * 0.5, 5.0 * u, 10.0 * u),
            col,
        );
    }
    x += 70.0 * u + 4.0 * u;
    let txt = format!("{used}/{limit}");
    let fit = home.text.fit(&txt, sz, Face::MonoBold, q.x + q.w - x - 6.0 * u);
    home.text.draw(canvas, (x, mid(q, sz)), &fit, sz, Face::MonoBold, p.ink);
}

fn draw_cmd_trigger(home: &mut Home, canvas: &mut Canvas<'_>, cmd: Rect, p: &Pal, u: f32) {
    let lit = home.search.open || home.focus == FocusZone::TopBar(0);
    boxed(canvas, cmd, p.bg, if lit { p.accent } else { p.border_hi });
    canvas.fill(
        Rect::new(cmd.x + 1.0, cmd.y + 1.0, cmd.w - 2.0, 2.0 * u),
        Rgba(0, 0, 0, if p.light { 14 } else { 70 }),
    );
    let sz = 11.0 * u;
    let chip = "Y / CTRL+K";
    let chip_w = home.text.width(chip, 10.0 * u, Face::MonoBold) + 11.0 * u;
    let show_chip = cmd.w > chip_w + 195.0 * u && !home.is_mobile_mode();
    let mut x = cmd.x + 10.0 * u;
    x += home.text.draw(canvas, (x, mid(cmd, 13.0 * u)), ui::SEARCH, 13.0 * u, Face::Icons, p.dim)
        + 7.0 * u;
    let label = if home.search.query.is_empty() {
        crate::i18n::t("home.forge.search_bar").to_owned()
    } else {
        format!("FILTER: \"{}\"", home.search.query.to_uppercase())
    };
    let room = cmd.x + cmd.w - x - if show_chip { chip_w + 16.0 * u } else { 8.0 * u };
    let fit = home.text.fit(&label, sz, Face::Mono, room.max(20.0 * u));
    home.text.draw(
        canvas,
        (x, mid(cmd, sz)),
        &fit,
        sz,
        Face::Mono,
        if home.search.query.is_empty() { p.dim } else { p.ink },
    );
    if show_chip {
        kbd_chip(
            canvas,
            &mut home.text,
            cmd.x + cmd.w - chip_w - 8.0 * u,
            cmd.y + cmd.h * 0.5,
            chip,
            true,
            p,
            u,
        );
    }
    if home.focus == FocusZone::TopBar(0) && !home.search.open {
        focus_ring(canvas, cmd, p.accent, u);
    }
    home.hits.push((cmd, Hit::Search));
}

/// The machined system cartridge tab rail.
fn draw_sys_rail(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    rail: Rect,
    p: &Pal,
    u: f32,
    compact: bool,
) {
    canvas.fill(rail, p.s1);
    let base_y = rail.y + rail.h - 2.0 * u;
    canvas.fill(Rect::new(rail.x, base_y, rail.w, 2.0 * u), p.border);
    let pad_x = if compact { 8.0 * u } else { 14.0 * u };
    let strip = Rect::new(rail.x + pad_x, rail.y + 6.0 * u, rail.w - 2.0 * pad_x, rail.h - 6.0 * u);
    canvas.push_region(UiRegionKind::TabStrip, "sys_rail", "System Cartridge Tabs", rail);
    let tabs = home.tabs();
    let gap = 5.0 * u;
    let ls = 11.5 * u;
    let cs = 9.0 * u;
    let ns = 10.0 * u;
    let info: Vec<_> = tabs
        .iter()
        .map(|&kind| {
            let (label, count, _, _) = tab_info(home, kind);
            let code = match kind {
                TabKind::Favorites => "STAR",
                TabKind::All => "ALL-ROM",
                TabKind::System(s) => console_bus_code(SYSTEMS[s].folder),
            };
            (label.to_uppercase(), code, count.to_string())
        })
        .collect();
    let widths: Vec<f32> = info
        .iter()
        .map(|(label, code, count)| {
            9.0 * u
                + 17.0 * u
                + 7.0 * u
                + home.text.width(label, ls, Face::Bold)
                + if compact { 0.0 } else { 7.0 * u + home.text.width(code, cs, Face::Mono) }
                + 7.0 * u
                + home.text.width(count, ns, Face::MonoBold)
                + 10.0 * u
                + 11.0 * u
        })
        .collect();
    let starts: Vec<f32> =
        widths.iter().scan(0.0, |acc, &w| Some(std::mem::replace(acc, *acc + w + gap))).collect();
    let whole: f32 = widths.iter().map(|w| w + gap).sum::<f32>() - gap;
    if whole > strip.w && !tabs.is_empty() {
        let cur = home.tab.min(tabs.len() - 1);
        let (st, w) = (starts[cur], widths[cur]);
        if home.tabs_follow {
            if st < home.tabs_moved {
                home.tabs_moved = st;
            } else if st + w > home.tabs_moved + strip.w {
                home.tabs_moved = st + w - strip.w;
            }
        }
        home.tabs_max_scroll = (whole - strip.w).max(0.0);
        home.tabs_moved = home.tabs_moved.clamp(0.0, home.tabs_max_scroll);
    } else {
        home.tabs_max_scroll = 0.0;
        home.tabs_moved = 0.0;
    }
    canvas.push_scroll_clip(Rect::new(strip.x, rail.y, strip.w, rail.h));
    for (at, &kind) in tabs.iter().enumerate() {
        let x = strip.x + starts[at] - home.tabs_moved - home.tabs_over.offset;
        let active = at == home.tab;
        let h = if active { strip.h } else { strip.h - 2.0 * u };
        let r = Rect::new(x, strip.y, widths[at], h);
        if r.x + r.w < strip.x - 16.0 * u || r.x > strip.x + strip.w + 16.0 * u {
            continue;
        }
        let tab_col = match kind {
            TabKind::Favorites | TabKind::All => p.accent,
            TabKind::System(s) => home.theme.colours.system(s),
        };
        let cut = 7.0 * u;
        let (fill, border) = if active { (p.bg, tab_col) } else { (p.s2, p.border) };
        notch_fill(canvas, r, cut, 0.0, border);
        notch_fill(
            canvas,
            Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, r.h - if active { 0.0 } else { 1.0 }),
            cut - 0.6,
            0.0,
            fill,
        );
        let strip_h = if active { 3.0 * u } else { 2.0 * u };
        notch_fill(
            canvas,
            Rect::new(r.x, r.y, r.w, strip_h),
            cut,
            0.0,
            if active { tab_col } else { tab_col.alpha(115) },
        );
        let cy = r.y + strip_h + (r.h - strip_h) * 0.5;
        let mut tx = r.x + 9.0 * u;
        let isz = 15.0 * u;
        match kind {
            TabKind::Favorites => {
                home.text.draw(canvas, (tx, cy + isz * 0.36), ui::STAR, isz, Face::Icons, tab_col);
            }
            TabKind::All => {
                stroke(
                    canvas,
                    Rect::new(tx + 1.0 * u, cy - 6.0 * u, 12.0 * u, 12.0 * u),
                    1.5 * u,
                    tab_col,
                );
                canvas.fill(Rect::new(tx + 4.0 * u, cy - 3.0 * u, 6.0 * u, 6.0 * u), tab_col);
            }
            TabKind::System(s) => {
                if let Some(img) = home.logos.systems[s].as_ref() {
                    canvas.image(
                        Rect::new(tx, cy - 8.5 * u, 17.0 * u, 17.0 * u),
                        img,
                        if active { 1.0 } else { 0.78 },
                    );
                } else {
                    canvas.fill(Rect::new(tx + 3.0 * u, cy - 5.0 * u, 10.0 * u, 10.0 * u), tab_col);
                }
            }
        }
        tx += 17.0 * u + 7.0 * u;
        let (label, code, count) = &info[at];
        let tab_right = r.x + r.w - 8.0 * u;
        let lbl_room = (tab_right - tx).max(0.0);
        if lbl_room > 10.0 * u {
            let lfit = home.text.fit(label, ls, Face::Bold, lbl_room);
            tx += home.text.draw(
                canvas,
                (tx, cy + ls * 0.36),
                &lfit,
                ls,
                Face::Bold,
                if active { p.ink } else { p.dim },
            ) + 7.0 * u;
        }
        if !compact && tx + 20.0 * u < tab_right {
            let cfit = home.text.fit(code, cs, Face::Mono, (tab_right - tx).max(0.0));
            tx += home.text.draw(
                canvas,
                (tx, cy + cs * 0.36),
                &cfit,
                cs,
                Face::Mono,
                if active { tab_col } else { p.muted },
            ) + 7.0 * u;
        }
        let cw = home.text.width(count, ns, Face::MonoBold) + 10.0 * u;
        let cr = Rect::new(tx, cy - 8.0 * u, cw, 16.0 * u);
        if cr.x + cr.w <= r.x + r.w - 4.0 * u {
            if active {
                canvas.fill(cr, tab_col);
            } else {
                boxed(canvas, cr, p.s1, p.border);
            }
            let ink = if active { readable_on(tab_col) } else { p.dim };
            home.text.draw_centred(
                canvas,
                (cr.x + cw * 0.5, mid(cr, ns)),
                count,
                ns,
                Face::MonoBold,
                ink,
            );
        }
        let x0 = r.x.max(strip.x);
        let x1 = (r.x + r.w).min(strip.x + strip.w);
        if x1 - x0 >= if compact { 36.0 * u } else { 1.0 } {
            home.hits.push((Rect::new(x0, r.y, x1 - x0, r.h), Hit::Tab(at)));
        }
    }
    canvas.pop_clip();
}

/// Dark or white ink, whichever reads on `bg`.
fn readable_on(bg: Rgba) -> Rgba {
    let lum = (0.299 * f32::from(bg.0) + 0.587 * f32::from(bg.1) + 0.114 * f32::from(bg.2)) / 255.0;
    if lum > 0.54 { Rgba::hex(0x0b0d10) } else { Rgba::hex(0xffffff) }
}

/// The strip of a scan or background library identification ([`crate::shells::scan_of`]); it
/// takes its height from the top of `work`.
fn draw_scrape_banner(home: &mut Home, canvas: &mut Canvas<'_>, work: &mut Rect, p: &Pal, u: f32) {
    let Some(banner) = crate::shells::scan_of(home) else { return };
    let h = 42.0 * u;
    let r = Rect::new(work.x, work.y, work.w, h);
    let (active, share, says_raw) = match &banner {
        crate::shells::ScanBanner::Scrape(progress) => {
            (progress.active, progress.share(), progress.says())
        }
        crate::shells::ScanBanner::Identify(progress) => (true, progress.share(), progress.says()),
    };
    let tint = if active { p.accent2 } else { p.accent };
    canvas.fill(r, p.s2);
    // It fills in blocks.
    let filled = r.w * share;
    let mut x = 0.0;
    while x < filled {
        let w = (8.0 * u).min(filled - x);
        canvas.fill(Rect::new(r.x + x, r.y + r.h - 5.0 * u, w, 4.0 * u), tint);
        x += 10.0 * u;
    }
    canvas.fill(Rect::new(r.x, r.y + r.h - 1.0, r.w, 1.0), tint);
    let mut right = r.x + r.w - 8.0 * u;
    match &banner {
        crate::shells::ScanBanner::Scrape(progress) => {
            let cancel_u = crate::i18n::t("common.cancel").to_uppercase();
            let close_u = crate::i18n::t("common.close").to_uppercase();
            let retry_u = crate::i18n::t("common.try_again").to_uppercase();
            let buttons: Vec<(&str, ScanHit)> = if progress.active {
                vec![(cancel_u.as_str(), ScanHit::Close)]
            } else {
                vec![(close_u.as_str(), ScanHit::Close), (retry_u.as_str(), ScanHit::Again)]
            };
            for (label, hit) in buttons {
                let w = hdr_w(&home.text, label, u);
                let place = Rect::new(right - w, r.y + 0.5 * u, w, 36.0 * u);
                hdr_btn(canvas, &mut home.text, place, label, hit == ScanHit::Again, false, p, u);
                home.hits.push((place, Hit::Scan(hit)));
                right = place.x - 6.0 * u;
            }
        }
        crate::shells::ScanBanner::Identify(_) => {
            let pct = format!("{}%", (share * 100.0).round() as u32);
            let pw = home.text.width(&pct, 11.0 * u, Face::MonoBold) + 14.0 * u;
            let place = Rect::new(right - pw, r.y + 7.0 * u, pw, 24.0 * u);
            canvas.fill(place, p.s3);
            canvas.outline(place, 0.0, 1.0, p.border);
            home.text.draw_centred(
                canvas,
                (place.x + place.w * 0.5, place.y + 16.0 * u),
                &pct,
                11.0 * u,
                Face::MonoBold,
                p.ink,
            );
            right = place.x - 8.0 * u;
        }
    }
    let sz = 11.0 * u;
    let room = (right - r.x - 22.0 * u).max(20.0 * u);
    let says = home.text.fit(&says_raw.to_uppercase(), sz, Face::Mono, room).into_owned();
    home.text.draw(canvas, (r.x + 14.0 * u, r.y + 22.0 * u), &says, sz, Face::Mono, p.ink);
    work.y += h;
    work.h = (work.h - h).max(60.0 * u);
}

/// The filter strip: stage chips, active query chip and the sort chip. Returns its height.
fn draw_filter_strip(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    area: Rect,
    p: &Pal,
    u: f32,
    touch: bool,
) -> f32 {
    let row_h = if touch { 44.0 * u } else { 32.0 * u };
    let ch = if touch { 40.0 * u } else { 22.0 * u };
    let count = home.visible().len();
    let sort_label = format!("{} \u{25be}", FORGE_SORTS[home.sort_mode.min(FORGE_SORTS.len() - 1)]);
    let sort_w = home.text.width(&sort_label, 10.5 * u, Face::MonoBold) + 16.0 * u;
    let sort_lbl_w = if area.w > 520.0 * u {
        home.text.width("SORT:", 10.5 * u, Face::Mono) + 8.0 * u
    } else {
        0.0
    };
    let cy = area.y + (row_h - ch) * 0.5;
    let room = area.w - sort_w - sort_lbl_w - 32.0 * u;
    let mut labels: Vec<String> = FORGE_FILTERS.iter().map(|name| (*name).to_owned()).collect();
    labels[0] = format!("{} ({count})", labels[0]);
    if !home.search.query.is_empty() {
        let label = format!("FILTER: \"{}\" \u{d7}", home.search.query.to_uppercase());
        let most = (room - 16.0 * u).max(44.0 * u);
        labels.push(home.text.fit(&label, 10.5 * u, Face::MonoBold, most).into_owned());
    }
    let widths: Vec<f32> =
        labels.iter().map(|l| home.text.width(l, 10.5 * u, Face::MonoBold) + 16.0 * u).collect();
    let (places, chips_h) = crate::style::flow(&widths, (area.x + 12.0 * u, cy), room, ch, 5.0 * u);
    let h = chips_h + row_h - ch;
    let r = Rect::new(area.x, area.y, area.w, h);
    canvas.fill(r, p.s1);
    canvas.fill(Rect::new(r.x, r.y + r.h - 1.0, r.w, 1.0), p.border);
    home.forge_nav.filters = true;
    for (i, (label, cr)) in labels.iter().zip(places).enumerate() {
        let filter = i < FORGE_FILTERS.len();
        let (hit, on) = if filter {
            (Hit::StageFilter(i), home.stage_filter == i)
        } else {
            (Hit::SearchClose, true)
        };
        let focused = filter && home.forge_focus_of(Hit::StageFilter(i)) == Some(true);
        chip_btn(canvas, &mut home.text, cr, label, on, focused, p, u);
        home.hits.push((cr, hit));
    }
    let sr = Rect::new(r.x + r.w - 12.0 * u - sort_w, cy, sort_w, ch);
    if sort_lbl_w > 0.0 {
        home.text.draw(
            canvas,
            (sr.x - sort_lbl_w, mid(sr, 10.5 * u)),
            "SORT:",
            10.5 * u,
            Face::Mono,
            p.dim,
        );
    }
    boxed(canvas, sr, p.bg, p.border);
    home.text.draw_centred(
        canvas,
        (sr.x + sr.w * 0.5, mid(sr, 10.5 * u)),
        &sort_label,
        10.5 * u,
        Face::MonoBold,
        p.ink,
    );
    if home.forge_focus_of(Hit::SortCycle) == Some(true) {
        focus_ring(canvas, sr, p.accent, u);
    }
    home.hits.push((sr, Hit::SortCycle));
    h
}

fn draw_no_match(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, p: &Pal, u: f32) {
    let msg = if home.search.query.is_empty() {
        "NO ROMS MATCH THE CURRENT FILTERS. PICK ALL OR ANOTHER SYSTEM.".to_owned()
    } else {
        format!(
            "NO ROMS MATCH \"{}\". CLEAR THE FILTER OR PRESS Y TO SEARCH.",
            home.search.query.to_uppercase()
        )
    };
    let r = Rect::new(
        area.x + 12.0 * u,
        area.y + 12.0 * u,
        (area.w - 24.0 * u).max(60.0 * u),
        40.0 * u,
    );
    boxed(canvas, r, p.bg, p.border);
    let fit = home.text.fit(&msg, 11.0 * u, Face::Mono, r.w - 20.0 * u);
    home.text.draw(canvas, (r.x + 10.0 * u, mid(r, 11.0 * u)), &fit, 11.0 * u, Face::Mono, p.dim);
}

// ---------------------------------------------------------------------------------------------
// View A: Tactile Split Deck
// ---------------------------------------------------------------------------------------------

fn draw_split(home: &mut Home, canvas: &mut Canvas<'_>, work: Rect, p: &Pal, u: f32) {
    let bay_w = (work.w * 0.36).clamp(300.0 * u, 420.0 * u).min(work.w * 0.48);
    let list_pane = Rect::new(work.x, work.y, work.w - bay_w, work.h);
    let bay = Rect::new(list_pane.x + list_pane.w, work.y, bay_w, work.h);
    canvas.fill(Rect::new(bay.x - 1.0, bay.y, 1.0, bay.h), p.border);
    let fh = draw_filter_strip(home, canvas, list_pane, p, u, false);
    let rows = Rect::new(list_pane.x, list_pane.y + fh, list_pane.w - 1.0, list_pane.h - fh);
    if home.visible().is_empty() {
        draw_no_match(home, canvas, rows, p, u);
        draw_bay_empty(home, canvas, bay, p, u);
        return;
    }
    draw_game_rows(home, canvas, rows, p, u, false);
    draw_bay(home, canvas, bay, p, u, false);
}

/// Thumb-scannable game rows (split deck on desktop, list on phones).
fn draw_game_rows(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    area: Rect,
    p: &Pal,
    u: f32,
    touch: bool,
) {
    let shown = home.visible();
    let list = Rect::new(area.x + 10.0 * u, area.y + 8.0 * u, area.w - 20.0 * u, area.h - 16.0 * u);
    let row_h = if touch { 56.0 * u } else { 60.0 * u };
    let step = row_h + 4.0 * u;
    let rows = (((list.h + 4.0 * u) / step).floor() as usize).max(1);
    home.seen = (rows, 1);
    let max_top = shown.len().saturating_sub(rows) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = step;
    home.forge_nav.row_actions = true;
    canvas.push_scroll_clip(list);
    let first = home.top.floor().max(0.0) as usize;
    let start = first.saturating_sub(2);
    let end = (first + rows + 4).min(shown.len());
    for (line, &group_at) in shown.iter().enumerate().take(end).skip(start) {
        let y = list.y + (line as f32 - home.top) * step - home.games_over.offset;
        let row = Rect::new(list.x, y, list.w, row_h);
        if row.y + row.h <= list.y - 16.0 * u {
            continue;
        }
        if row.y >= list.y + list.h + 16.0 * u {
            break;
        }
        let d = Dossier::of(home, group_at);
        let selected = line == home.chosen;
        let focused = selected && home.focus == FocusZone::Games && home.search.keys.is_none();
        let (bg, bd) = if selected { (p.s2, p.accent) } else { (p.s1, p.border) };
        boxed(canvas, row, bg, bd);
        canvas.fill(Rect::new(row.x, row.y, 3.0 * u, row.h), if selected { p.accent } else { bg });
        if focused {
            canvas.fill(
                Rect::new(row.x + 3.0 * u, row.y + 1.0, row.w - 4.0 * u, 1.0),
                p.accent.alpha(90),
            );
        }
        let cy = row.y + row.h * 0.5;
        // Favorite star (its own hit target; >= 38dp on touch).
        let show_fav = !home.picker_hides(Hit::RowFavorite(line));
        let show_more = !home.picker_hides(Hit::RowMore(line));
        let (fav_w, fav_h) = if touch { (38.0 * u, 38.0 * u) } else { (26.0 * u, 30.0 * u) };
        let fav_w = if show_fav { fav_w } else { 0.0 };
        let fav = Rect::new(row.x + 6.0 * u, cy - fav_h * 0.5, fav_w, fav_h);
        if show_fav {
            home.text.draw_centred(
                canvas,
                (fav.x + fav.w * 0.5, mid(fav, 14.0 * u)),
                ui::STAR,
                14.0 * u,
                Face::Icons,
                if d.favorite { p.accent } else { p.border_hi },
            );
            if home.forge_focus_of(Hit::RowFavorite(line)) == Some(true) {
                focus_ring(canvas, fav, p.accent, u);
            }
        }
        // Thumbnail.
        let th = if touch { 44.0 * u } else { 46.0 * u };
        let thumb = Rect::new(fav.x + fav.w + 6.0 * u, cy - th * 0.5, (th * 0.83).round(), th);
        mini_thumb(home, canvas, thumb, &d, p, u);
        // Right side: more button, LED, core chip, version chip.
        let (more_w, more_h) = if touch { (38.0 * u, 38.0 * u) } else { (28.0 * u, 30.0 * u) };
        let more_w = if show_more { more_w } else { 0.0 };
        let more = Rect::new(row.x + row.w - more_w - 6.0 * u, cy - more_h * 0.5, more_w, more_h);
        if show_more {
            let more_foc = home.forge_focus_of(Hit::RowMore(line)) == Some(true);
            if more_foc || selected {
                boxed(canvas, more, p.s3, p.border_hi);
            }
            home.text.draw_centred(
                canvas,
                (more.x + more.w * 0.5, mid(more, 14.0 * u)),
                ui::DOTS,
                14.0 * u,
                Face::Icons,
                p.dim,
            );
            if more_foc {
                focus_ring(canvas, more, p.accent, u);
            }
        }
        if selected {
            home.forge_nav.more_at =
                ((more.x - 150.0 * u) as i32, (more.y + more.h + 4.0 * u) as i32);
        }
        let text_x = thumb.x + thumb.w + 10.0 * u;
        let mut rx = more.x - 10.0 * u;
        let min_title = if touch { 90.0 * u } else { 150.0 * u };
        let lw = led_w(&home.text, d.stage, !touch, u);
        if rx - lw > text_x + min_title {
            led_meter(canvas, &mut home.text, rx - lw, cy, d.stage, !touch, p, u);
            rx -= lw + 10.0 * u;
        }
        if !touch {
            let cw = chip_w(&home.text, &d.core, u).min(110.0 * u);
            if rx - cw > text_x + min_title {
                let core = home.text.fit(&d.core, 10.0 * u, Face::MonoBold, cw - 12.0 * u);
                tag_chip(canvas, &mut home.text, rx - cw, cy, &core, Chip::Core, p, u);
                rx -= cw + 8.0 * u;
            }
            let ver = if d.versions > 1 {
                format!("{} +{}", d.region, d.versions - 1)
            } else {
                d.region.clone()
            };
            let vw = chip_w(&home.text, &ver, u).min(120.0 * u);
            if rx - vw > text_x + min_title {
                let vf = home.text.fit(&ver, 10.0 * u, Face::MonoBold, vw - 12.0 * u);
                tag_chip(canvas, &mut home.text, rx - vw, cy, &vf, Chip::Ver, p, u);
                rx -= vw + 10.0 * u;
            }
        }
        let max_w = (rx - text_x).max(40.0 * u);
        let ts = if touch { 13.0 * u } else { 13.5 * u };
        let title_y = cy - 3.0 * u;
        let title = home.text.fit(&d.title, ts, Face::Bold, max_w);
        home.text.draw(canvas, (text_x, title_y), &title, ts, Face::Bold, p.ink);
        let ss = 10.0 * u;
        let sub_y = cy + 13.0 * u;
        let sys_lbl = d.subsystem.label.to_uppercase();
        let sw = home.text.draw(
            canvas,
            (text_x, sub_y),
            &sys_lbl,
            ss,
            Face::MonoBold,
            d.sys_col.lerp(p.ink, if p.light { 0.25 } else { 0.0 }),
        );
        let mut rest = format!(" \u{b7} {}", d.format);
        if let Some(y) = d.year {
            rest.push_str(&format!(" \u{b7} {y}"));
        }
        if !d.dev.is_empty() {
            rest.push_str(&format!(" \u{b7} {}", d.dev));
        }
        if !d.scraped {
            rest.push_str(" \u{b7} ");
        }
        let rfit = home.text.fit(&rest, ss, Face::Mono, (max_w - sw).max(10.0 * u));
        let rw = home.text.draw(canvas, (text_x + sw, sub_y), &rfit, ss, Face::Mono, p.dim);
        if !d.scraped && sw + rw + 70.0 * u < max_w {
            home.text.draw(
                canvas,
                (text_x + sw + rw, sub_y),
                "UNSCRAPED",
                ss,
                Face::MonoBold,
                p.accent,
            );
        }

        let y0 = row.y.max(list.y);
        let y1 = (row.y + row.h).min(list.y + list.h);
        let min_h = if touch { 36.0 * u } else { 1.0 };
        if y1 - y0 >= min_h {
            let mid_x0 = fav.x + fav.w;
            let mid_x1 = more.x;
            let mid_w = (mid_x1 - mid_x0).max(1.0);
            home.hits.push((Rect::new(mid_x0, y0, mid_w, y1 - y0), Hit::Game(line)));
            let clipr =
                |r: Rect| Rect::new(r.x, r.y.max(y0), r.w, (r.y + r.h).min(y1) - r.y.max(y0));
            let fr = clipr(fav);
            if show_fav && fr.h >= min_h {
                home.hits.push((fr, Hit::RowFavorite(line)));
            }
            let mr = clipr(more);
            if show_more && mr.h >= min_h {
                home.hits.push((mr, Hit::RowMore(line)));
            }
        }
    }
    canvas.pop_clip();
}

fn draw_bay_empty(home: &mut Home, canvas: &mut Canvas<'_>, bay: Rect, p: &Pal, u: f32) {
    canvas.fill(bay, p.s1);
    let r = Rect::new(bay.x + 14.0 * u, bay.y + 12.0 * u, bay.w - 28.0 * u, 60.0 * u);
    boxed(canvas, r, p.bg, p.border);
    let lines = home.text.wrap(
        "No games match this filter. Clear filters or press Y / Ctrl+K to search.",
        12.0 * u,
        Face::Regular,
        r.w - 20.0 * u,
        3,
    );
    for (i, l) in lines.iter().enumerate() {
        home.text.draw(
            canvas,
            (r.x + 10.0 * u, r.y + 22.0 * u + i as f32 * 17.0 * u),
            l,
            12.0 * u,
            Face::Regular,
            p.dim,
        );
    }
}

/// The Telemetry and Art Bay (right of the split deck, or docked under the list on phones).
fn draw_bay(home: &mut Home, canvas: &mut Canvas<'_>, bay: Rect, p: &Pal, u: f32, docked: bool) {
    canvas.fill(bay, p.s1);
    if docked {
        canvas.fill(Rect::new(bay.x, bay.y, bay.w, 2.0 * u), p.accent);
    }
    canvas.push_region(UiRegionKind::Details, "telemetry_bay", "Telemetry & Art Bay", bay);
    let Some(&group_at) = home.visible().get(home.chosen) else { return };
    let d = Dossier::of(home, group_at);
    let pad_x = if docked { 10.0 * u } else { 14.0 * u };
    let inner = Rect::new(
        bay.x + pad_x,
        bay.y + if docked { 10.0 * u } else { 12.0 * u },
        bay.w - 2.0 * pad_x,
        bay.h - 24.0 * u,
    );
    let gap = if docked { 8.0 * u } else { 11.0 * u };
    canvas.push_clip(bay);
    let mut y = inner.y;

    let compact_head = docked || bay.h < 380.0 * u;
    if compact_head {
        // Row layout: small art frame beside title and subline (portrait docked bay & landscape phone).
        let vh = (84.0 * u + 16.0 * u).min(bay.h * 0.44);
        let vp = Rect::new(inner.x, y, inner.w, vh);
        boxed(canvas, vp, p.bg, p.border_hi);
        let bay_hero = home.hero_of(&d.entry);
        let _ = crate::style::draw_blended_hero(
            canvas,
            Rect::new(vp.x + vp.w * 0.36, vp.y + 1.0, vp.w * 0.64 - 1.0, vp.h - 2.0),
            0.0,
            bay_hero.as_deref(),
            home.anim.prev_hero.as_deref(),
            &home.anim,
            if p.light { 0.20 } else { 0.34 },
            [0.68, 0.0, 0.0, 0.0],
        );
        vf_corners(canvas, vp, p.accent, u);
        let ah = (vh - 16.0 * u).max(56.0 * u);
        let aw = (ah * 0.85).round();
        let art = Rect::new(vp.x + 8.0 * u, vp.y + 8.0 * u, aw, ah);
        cover_art(home, canvas, art, &d, p, u, false);
        let tx = art.x + art.w + 10.0 * u;
        let tw = (vp.x + vp.w - tx - 10.0 * u).max(40.0 * u);
        let lines = home.text.wrap(&d.title, 15.0 * u, Face::Bold, tw, 2);
        let mut ty = vp.y + 24.0 * u;
        for l in &lines {
            home.text.draw(canvas, (tx, ty), l, 15.0 * u, Face::Bold, p.ink);
            ty += 18.0 * u;
        }
        let sub_raw = d.subline();
        let sub = home.text.fit(&sub_raw, 10.0 * u, Face::Mono, tw);
        home.text.draw(canvas, (tx, ty), &sub, 10.0 * u, Face::Mono, p.dim);
        ty += 15.0 * u;
        if ty + 18.0 * u < vp.y + vp.h {
            led_meter(canvas, &mut home.text, tx, ty + 3.0 * u, d.stage, true, p, u);
        }
        y += vh + gap;
    } else {
        let vh = (inner.h * 0.36).clamp(170.0 * u, 260.0 * u);
        let vp = Rect::new(inner.x, y, inner.w, vh);
        boxed(canvas, vp, p.bg, p.border_hi);
        let bay_hero = home.hero_of(&d.entry);
        let _ = crate::style::draw_blended_hero(
            canvas,
            vp.inset(1.0),
            0.0,
            bay_hero.as_deref(),
            home.anim.prev_hero.as_deref(),
            &home.anim,
            if p.light { 0.20 } else { 0.32 },
            [0.0, 0.0, 0.0, 0.68],
        );
        vf_corners(canvas, vp, p.accent, u);
        let (_, pic) = home.facts_of(&d.entry);
        let src = if pic.is_some() { "BOX ART // REG-VAULT" } else { "PCB BLUEPRINT // ROM" };
        let status_y = vp.y + 18.0 * u;
        home.text.draw(canvas, (vp.x + 22.0 * u, status_y), src, 9.5 * u, Face::Mono, p.muted);
        let rr = format!(
            "{} \u{b7} {}",
            console_bus_code(d.sys().folder),
            if d.region == "-" { "ROM" } else { &d.region }
        );
        let rrf = home.text.fit(&rr, 9.5 * u, Face::Mono, vp.w * 0.45);
        let rw = home.text.width(&rrf, 9.5 * u, Face::Mono);
        home.text.draw(
            canvas,
            (vp.x + vp.w - 22.0 * u - rw, status_y),
            &rrf,
            9.5 * u,
            Face::Mono,
            p.muted,
        );
        let ah = (vh - 40.0 * u).max(60.0 * u);
        let aw = (ah * 0.884).min(vp.w - 40.0 * u);
        let art = Rect::new(vp.x + (vp.w - aw) * 0.5, vp.y + 28.0 * u, aw, ah);
        canvas.fill(
            Rect::new(art.x + 4.0 * u, art.y + 8.0 * u, art.w, art.h),
            Rgba(0, 0, 0, if p.light { 40 } else { 110 }),
        );
        cover_art(home, canvas, art, &d, p, u, false);
        y += vh + gap;

        let ts = 19.0 * u;
        let lines = home.text.wrap(&d.title, ts, Face::Bold, inner.w, 2);
        for l in &lines {
            y += ts;
            home.text.draw(canvas, (inner.x, y), l, ts, Face::Bold, p.ink);
            y += 3.0 * u;
        }
        y += 13.0 * u;
        let sub_raw = d.subline();
        let sub = home.text.fit(&sub_raw, 10.5 * u, Face::Mono, inner.w);
        home.text.draw(canvas, (inner.x, y), &sub, 10.5 * u, Face::Mono, p.dim);
        y += gap;
    }

    // Action deck.
    let ah = 40.0 * u;
    let g = 5.0 * u;
    let (primary_hit, primary_lbl) = home.primary_launch();
    let extra_btns = home.extra_launch_buttons();
    // Every way to start the game is in the first row, and what else there is in the second.
    let two_rows = !extra_btns.is_empty() || (docked && bay.w < 520.0 * u);
    let shown: Vec<usize> =
        (0..5).filter(|&s| !home.picker_hides(Home::forge_detail_hit(s))).collect();
    let mut slots: Vec<(Rect, usize)> = Vec::with_capacity(5);
    if two_rows {
        let unit = (inner.w - extra_btns.len() as f32 * g) / (extra_btns.len() as f32 + 1.5);
        let play_w = if extra_btns.is_empty() { inner.w } else { unit * 1.5 };
        slots.push((Rect::new(inner.x, y, play_w, ah), 0));
        let mut x = inner.x + play_w + g;
        for (label, hit, slot) in &extra_btns {
            let r = Rect::new(x, y, unit, ah);
            btn_tac(
                canvas,
                &mut home.text,
                r,
                &label.to_ascii_uppercase(),
                Face::MonoBold,
                "",
                false,
                home.focus == FocusZone::Launch(*slot) && home.search.keys.is_none(),
                &p.launch(),
                u,
            );
            home.hits.push((r, *hit));
            x += unit + g;
        }
        let rest = &shown[1..];
        if !rest.is_empty() {
            y += ah + g;
            let m = rest.len() as f32;
            let w = (inner.w - (m - 1.0) * g) / m;
            for (i, &slot) in rest.iter().enumerate() {
                slots.push((Rect::new(inner.x + i as f32 * (w + g), y, w, ah), slot));
            }
        }
    } else {
        let n = shown.len() as f32;
        let unit = (inner.w - (n - 1.0) * g) / (n + 0.5);
        let mut x = inner.x;
        for &slot in &shown {
            let w = if slot == 0 { unit * 1.5 } else { unit };
            slots.push((Rect::new(x, y, w, ah), slot));
            x += w + g;
        }
    }
    let bay_bottom = bay.y + bay.h;
    for (r, slot) in slots {
        if r.y + r.h > bay_bottom + 1.0 {
            continue;
        }
        let focused = home.focus == FocusZone::Details(slot) && home.search.keys.is_none();
        match slot {
            0 if home.picker_open() => {
                btn_play_label(canvas, &mut home.text, r, "SWITCH", focused, p, u)
            }
            0 => {
                let label = primary_lbl.to_ascii_uppercase();
                btn_play_label(canvas, &mut home.text, r, &label, focused, p, u)
            }
            1 => btn_tac(
                canvas,
                &mut home.text,
                r,
                "VER",
                Face::MonoBold,
                &format!("{}x", d.versions.max(1)),
                false,
                focused,
                p,
                u,
            ),
            2 => btn_tac(
                canvas,
                &mut home.text,
                r,
                "SCRAPE",
                Face::MonoBold,
                if d.scraped { "SYNC" } else { "NEW" },
                false,
                focused,
                p,
                u,
            ),
            3 => btn_tac(
                canvas,
                &mut home.text,
                r,
                "EDIT",
                Face::MonoBold,
                "META",
                false,
                focused,
                p,
                u,
            ),
            _ => btn_tac(
                canvas,
                &mut home.text,
                r,
                ui::STAR,
                Face::Icons,
                "FAV",
                d.favorite,
                focused,
                p,
                u,
            ),
        }
        let hit = if slot == 0 { primary_hit } else { Home::forge_detail_hit(slot) };
        home.hits.push((r, hit));
    }
    y += ah + gap;
    home.forge_nav.details_max = shown.last().copied().unwrap_or(0);
    home.forge_nav.details_two_rows = two_rows;

    // Telemetry spec grid.
    let cell_h = if docked { 34.0 * u } else { 38.0 * u };
    let rows_avail = ((bay.y + bay.h - 12.0 * u - y) / (cell_h + 1.0)).floor() as usize;
    let grid_rows = rows_avail.min(3);
    if grid_rows > 0 {
        let gr = Rect::new(inner.x, y, inner.w, grid_rows as f32 * (cell_h + 1.0) + 1.0);
        canvas.fill(gr, p.border);
        let half = (inner.w - 3.0) / 2.0;
        let cells: Vec<(Rect, &str, String, String, Rgba, bool)> = {
            let mut v = Vec::new();
            let r0 = gr.y + 1.0;
            v.push((
                Rect::new(gr.x + 1.0, r0, half, cell_h),
                "ACTIVE CORE",
                d.core.clone(),
                if d.cores > 1 { format!("+{}", d.cores - 1) } else { "ONLY".to_owned() },
                p.accent2,
                false,
            ));
            v.push((
                Rect::new(gr.x + 2.0 + half, r0, half, cell_h),
                if d.entry.is_arcade() { "SET / SIZE" } else { "REGION / SIZE" },
                d.region.clone(),
                bytes(d.entry.size),
                p.ink,
                false,
            ));
            if grid_rows > 1 {
                v.push((
                    Rect::new(gr.x + 1.0, r0 + cell_h + 1.0, gr.w - 2.0, cell_h),
                    "COMPATIBILITY TELEMETRY",
                    String::new(),
                    format!("{} {}", d.code("CRC"), d.crc),
                    p.ink,
                    true,
                ));
            }
            if grid_rows > 2 {
                let r2 = r0 + 2.0 * (cell_h + 1.0);
                let publ =
                    if d.publisher.is_empty() { "-".to_owned() } else { d.publisher.clone() };
                v.push((
                    Rect::new(gr.x + 1.0, r2, half, cell_h),
                    "PLAYERS / PUB",
                    d.players.clone(),
                    publ,
                    p.ink,
                    false,
                ));
                let last = match d.entry.played {
                    Some(t) => format_epoch_day(t),
                    None => "-".to_owned(),
                };
                v.push((
                    Rect::new(gr.x + 2.0 + half, r2, half, cell_h),
                    "SESSIONS / LAST",
                    d.sessions(),
                    last,
                    p.ink,
                    false,
                ));
            }
            v
        };
        for (r, k, v1, v2, c1, led) in cells {
            canvas.fill(r, p.bg);
            home.text.draw(
                canvas,
                (r.x + 8.0 * u, r.y + 13.0 * u),
                k,
                9.0 * u,
                Face::MonoBold,
                p.muted,
            );
            let vy = r.y + r.h - 8.0 * u;
            let w2 = home.text.width(&v2, 10.0 * u, Face::MonoBold);
            if led {
                led_meter(canvas, &mut home.text, r.x + 8.0 * u, vy - 3.5 * u, d.stage, true, p, u);
                home.text.draw(
                    canvas,
                    (r.x + r.w - 8.0 * u - w2, vy),
                    &v2,
                    10.0 * u,
                    Face::Mono,
                    p.muted,
                );
            } else {
                let v1f = home.text.fit(
                    &v1,
                    11.0 * u,
                    Face::MonoBold,
                    (r.w - 24.0 * u - w2).max(20.0 * u),
                );
                home.text.draw(canvas, (r.x + 8.0 * u, vy), &v1f, 11.0 * u, Face::MonoBold, c1);
                let v2f = home.text.fit(&v2, 10.0 * u, Face::MonoBold, r.w * 0.45);
                let w2 = home.text.width(&v2f, 10.0 * u, Face::MonoBold);
                home.text.draw(
                    canvas,
                    (r.x + r.w - 8.0 * u - w2, vy),
                    &v2f,
                    10.0 * u,
                    Face::MonoBold,
                    p.dim,
                );
            }
        }
        y += gr.h + gap;
    }

    // Description box with credit line and RE-SEARCH.
    let desc_h = bay.y + bay.h - 12.0 * u - y;
    if desc_h >= 56.0 * u {
        let r = Rect::new(inner.x, y, inner.w, desc_h);
        boxed(canvas, r, p.bg, p.border);
        let rb_h = if home.is_mobile_mode() { 36.0 * u } else { 22.0 * u };
        let credit_h = if home.is_mobile_mode() { 42.0 * u } else { 28.0 * u };
        let body_h = r.h - credit_h - 12.0 * u;
        let lines_fit = (body_h / (17.0 * u)).floor().max(0.0) as usize;
        if lines_fit > 0 {
            let lines = home.text.wrap(
                &d.description(),
                12.0 * u,
                Face::Regular,
                r.w - 20.0 * u,
                lines_fit,
            );
            for (i, l) in lines.iter().enumerate() {
                home.text.draw(
                    canvas,
                    (r.x + 10.0 * u, r.y + 20.0 * u + i as f32 * 17.0 * u),
                    l,
                    12.0 * u,
                    Face::Regular,
                    p.dim,
                );
            }
        }
        let cy = r.y + r.h - credit_h * 0.5 - 2.0 * u;
        let dash_y = r.y + r.h - credit_h - 2.0 * u;
        let mut x = r.x + 10.0 * u;
        while x < r.x + r.w - 10.0 * u {
            canvas
                .fill(Rect::new(x, dash_y, (4.0 * u).min(r.x + r.w - 10.0 * u - x), 1.0), p.border);
            x += 7.0 * u;
        }
        let rb_w = (home.text.width("RE-SEARCH", 9.5 * u, Face::MonoBold) + 14.0 * u).max(rb_h);
        let rb = Rect::new(r.x + r.w - 10.0 * u - rb_w, cy - rb_h * 0.5, rb_w, rb_h);
        let show_rb = !home.picker_hides(Hit::DetailResearch);
        let credit_right = if show_rb { rb.x } else { r.x + r.w };
        let from = d.credit();
        let credit = home.text.fit(&from, 9.5 * u, Face::Mono, credit_right - r.x - 20.0 * u);
        home.text.draw(
            canvas,
            (r.x + 10.0 * u, cy + 3.4 * u),
            &credit,
            9.5 * u,
            Face::Mono,
            p.muted,
        );
        if show_rb {
            boxed(canvas, rb, p.s2, p.border);
            home.text.draw_centred(
                canvas,
                (rb.x + rb.w * 0.5, mid(rb, 9.5 * u)),
                "RE-SEARCH",
                9.5 * u,
                Face::MonoBold,
                p.ink,
            );
            if home.focus == FocusZone::Details(5) && home.search.keys.is_none() {
                focus_ring(canvas, rb, p.accent, u);
            }
            home.hits.push((rb, Hit::DetailResearch));
            home.forge_nav.details_max = 5;
        }
    }
    canvas.pop_clip();
}

// ---------------------------------------------------------------------------------------------
// View B: Widescreen Hero Command Stage
// ---------------------------------------------------------------------------------------------

fn draw_hero(home: &mut Home, canvas: &mut Canvas<'_>, work: Rect, p: &Pal, u: f32, phone: bool) {
    let fh = draw_filter_strip(home, canvas, work, p, u, phone);
    let body = Rect::new(work.x, work.y + fh, work.w, work.h - fh);
    // Give the bottom cover/icon shelf enough vertical room to display full 2:3 / square covers
    // cleanly without cropping, while keeping the upper Hero stage sleek and widescreen.
    let shelf_h = if phone {
        if body.h < 280.0 * u {
            (body.h * 0.45).min(126.0 * u)
        } else {
            (body.h * 0.36).clamp(168.0 * u, 214.0 * u)
        }
    } else {
        (body.h * 0.42).clamp(216.0 * u, 260.0 * u).min(body.h * 0.46)
    };
    home.forge_nav.shelf = true;
    if home.visible().is_empty() {
        draw_no_match(home, canvas, body, p, u);
        return;
    }
    let m = if phone { 8.0 * u } else { 14.0 * u };
    let vpad = if phone { 6.0 * u } else { 10.0 * u };
    let stage = Rect::new(
        body.x + m,
        body.y + vpad,
        body.w - 2.0 * m,
        (body.h - shelf_h - vpad * 2.0).max(80.0 * u),
    );
    if let Some(&group_at) = home.visible().get(home.chosen) {
        draw_hero_stage(home, canvas, stage, group_at, p, u, phone);
    }
    let shelf = Rect::new(body.x, body.y + body.h - shelf_h, body.w, shelf_h);
    draw_hero_shelf(home, canvas, shelf, p, u, phone);
}

fn draw_hero_stage(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    card: Rect,
    group_at: usize,
    p: &Pal,
    u: f32,
    phone: bool,
) {
    let d = Dossier::of(home, group_at);
    let (hero, logo, box_art, _) = home.artwork_of(&d.entry);
    canvas.fill(
        Rect::new(card.x, card.y + 10.0 * u, card.w, card.h),
        Rgba(0, 0, 0, if p.light { 24 } else { 90 }),
    );
    boxed(canvas, card, p.bg, p.border_hi);
    canvas.fill(Rect::new(card.x, card.y, card.w, 3.0 * u), p.accent);
    canvas.push_region(UiRegionKind::Details, "hero_stage", "Hero Command Stage", card);
    let inner = Rect::new(card.x + 1.0, card.y + 3.0 * u, card.w - 2.0, card.h - 3.0 * u - 1.0);
    let inner = inner.snapped();
    canvas.push_clip(inner);
    // Background layer: SteamGridDB hero with GPU crossfade/fade-in, or the schematic fallback.
    let drew_hero = crate::style::draw_blended_hero(
        canvas,
        inner,
        0.0,
        hero.as_deref(),
        home.anim.prev_hero.as_deref(),
        &home.anim,
        1.0,
        [0.0; 4],
    );
    if !drew_hero {
        draw_schematic(&mut home.text, canvas, inner, &d, p, u);
    }
    // Legibility scrims.
    let scrim = if p.light { Rgba::hex(0xeceae2) } else { Rgba::hex(0x0a0c11) };
    let half = (inner.w * 0.5).round();
    canvas.fill_grad_h(
        Rect::new(inner.x, inner.y, half, inner.h),
        scrim.alpha(235),
        scrim.alpha(158),
    );
    canvas.fill_grad_h(
        Rect::new(inner.x + half, inner.y, inner.w - half, inner.h),
        scrim.alpha(158),
        scrim.alpha(56),
    );
    canvas.fill_grad_v(
        Rect::new(inner.x, inner.y + inner.h * 0.5, inner.w, inner.h * 0.5),
        scrim.alpha(0),
        scrim.alpha(220),
    );
    vf_corners(canvas, card, p.accent, u);

    // Top bar: emulator wordmark (when space allows) + hardware bus, region, and CRC identity readout.
    let ident = format!(
        "{} \u{b7} {} \u{b7} {} {}",
        console_bus_code(d.sys().folder),
        d.region,
        d.code("CRC"),
        d.crc
    );
    let ps = if phone { 9.0 * u } else { 10.0 * u };
    let mut px = inner.x + if phone { 10.0 } else { 24.0 } * u;
    if !phone
        && inner.w >= 480.0 * u
        && let Some(wm) = crate::style::emulator_wordmark_by_folder(d.sys().folder)
    {
        let drawn = crate::style::draw_wordmark_badge(
            canvas,
            &wm,
            px,
            inner.y + 9.0 * u,
            20.0 * u,
            84.0 * u,
        );
        if drawn > 0.0 {
            px += drawn + 8.0 * u;
        }
    }
    let pw = home.text.width(&ident, ps, Face::MonoBold) + 16.0 * u;
    let max_pw = (inner.x + inner.w - px - 10.0 * u).max(60.0 * u);
    let pill = Rect::new(px, inner.y + 9.0 * u, pw.min(max_pw), 20.0 * u);
    boxed(canvas, pill, scrim.alpha(200), p.accent2);
    let identf = home.text.fit(&ident, ps, Face::MonoBold, pill.w - 12.0 * u);
    home.text.draw(
        canvas,
        (pill.x + 8.0 * u, mid(pill, ps)),
        &identf,
        ps,
        Face::MonoBold,
        p.accent2,
    );

    // Content grid: left story column and right telemetry box (desktop only).
    let pad = if phone { 12.0 * u } else { 24.0 * u };
    let tel_w = if phone || inner.w < 720.0 * u {
        0.0
    } else {
        (inner.w * 0.34).clamp(260.0 * u, 380.0 * u)
    };
    let left = Rect::new(
        inner.x + pad,
        inner.y,
        inner.w - 2.0 * pad - if tel_w > 0.0 { tel_w + 18.0 * u } else { 0.0 },
        inner.h - 16.0 * u,
    );
    // Actions pinned to the bottom.
    let ah = if phone { 40.0 * u } else { 34.0 * u };
    let ay = left.y + left.h - ah;
    let (primary_hit, primary_lbl) = home.primary_launch();
    let extra_btns = home.extra_launch_buttons();
    let mut labels: Vec<(Hit, String, Option<usize>)> = Vec::with_capacity(6);
    for (lbl, hit, slot) in extra_btns {
        labels.push((hit, lbl.to_ascii_uppercase(), Some(slot)));
    }
    let (west_full, west_short, _) = home.west_action_label();
    labels.extend([
        (
            Hit::Versions,
            if phone { west_short.to_ascii_uppercase() } else { west_full.to_ascii_uppercase() },
            None,
        ),
        (Hit::DetailScrape, crate::i18n::t("home.info.scrape").to_uppercase(), None),
        (Hit::DetailEdit, crate::i18n::t("common.edit").to_uppercase(), None),
        (
            Hit::DetailFavorite,
            if d.favorite {
                crate::i18n::t("common.favorited").to_uppercase()
            } else {
                crate::i18n::t("common.favorite").to_uppercase()
            },
            None,
        ),
    ]);
    labels.retain(|(hit, ..)| !home.picker_hides(*hit));
    let play_w = if phone { 96.0 * u } else { 126.0 * u };
    let mut widths = vec![play_w];
    widths.extend(labels.iter().map(|(hit, label, launch_slot)| {
        let star = if *hit == Hit::DetailFavorite { 16.0 * u } else { 0.0 };
        let least = if launch_slot.is_some() { 66.0 } else { 52.0 };
        (hdr_w(&home.text, label, u) + star).max(if phone { least * u } else { 0.0 })
    }));
    // In more rows where one is too short for them, which end where the one does.
    let (_, rows_h) = crate::style::flow(&widths, (left.x, 0.0), left.w, ah, 6.0 * u);
    let ay = ay + ah - rows_h;
    let (places, _) = crate::style::flow(&widths, (left.x, ay), left.w, ah, 6.0 * u);
    let pr = places[0];
    btn_play_label(
        canvas,
        &mut home.text,
        pr,
        &primary_lbl.to_ascii_uppercase(),
        home.focus == FocusZone::Details(0),
        p,
        u,
    );
    home.hits.push((pr, primary_hit));
    let mut max_slot = 0;
    let mut detail_slot = 1usize;
    for (i, (hit, label, launch_slot)) in labels.iter().enumerate() {
        let is_fav = *hit == Hit::DetailFavorite;
        let r = places[i + 1];
        let focused = if let Some(slot) = launch_slot {
            home.focus == FocusZone::Launch(*slot)
        } else {
            let s = detail_slot;
            detail_slot += 1;
            max_slot = s;
            home.focus == FocusZone::Details(s)
        };
        let lit = is_fav && d.favorite;
        if is_fav {
            hdr_btn(canvas, &mut home.text, r, "", false, focused, p, u);
            if lit {
                stroke(canvas, r, 1.0, p.accent);
            }
            let sz = 10.5 * u;
            let lw = home.text.width(label, sz, Face::MonoBold);
            let isz = 11.5 * u;
            let sx = r.x + (r.w - isz - 5.0 * u - lw) * 0.5;
            home.text.draw(
                canvas,
                (sx, mid(r, isz)),
                ui::STAR,
                isz,
                Face::Icons,
                if lit { p.accent } else { p.dim },
            );
            home.text.draw(
                canvas,
                (sx + isz + 5.0 * u, mid(r, sz)),
                label,
                sz,
                Face::MonoBold,
                if lit { p.accent } else { p.ink },
            );
        } else {
            let p = if launch_slot.is_some() { &p.launch() } else { p };
            hdr_btn(canvas, &mut home.text, r, label, false, focused, p, u);
        }
        home.hits.push((r, *hit));
    }
    home.forge_nav.details_max = max_slot;
    let mut y = ay - 11.0 * u;
    // Description (desktop).
    if !phone {
        let lines =
            home.text.wrap(&d.description(), 12.0 * u, Face::Regular, left.w.min(560.0 * u), 2);
        for l in lines.iter().rev() {
            home.text.draw(canvas, (left.x, y), l, 12.0 * u, Face::Regular, p.dim);
            y -= 17.0 * u;
        }
        y -= 6.0 * u;
    }
    // Meta strip chips.
    let cy = y - 9.0 * u;
    let mut cx = left.x;
    let sys_lbl = d.subsystem.label.to_uppercase();
    cx += tag_chip(canvas, &mut home.text, cx, cy, &sys_lbl, Chip::Tint(d.sys_col), p, u) + 8.0 * u;
    if cx + chip_w(&home.text, &d.format, u) < left.x + left.w {
        cx += tag_chip(canvas, &mut home.text, cx, cy, &d.format, Chip::Plain, p, u) + 8.0 * u;
    }
    let ver = format!("{} ({} VER)", d.region, d.versions);
    if cx + chip_w(&home.text, &ver, u) < left.x + left.w {
        cx += tag_chip(canvas, &mut home.text, cx, cy, &ver, Chip::Ver, p, u) + 8.0 * u;
    }
    if cx + chip_w(&home.text, &d.core, u) < left.x + left.w {
        cx += tag_chip(canvas, &mut home.text, cx, cy, &d.core, Chip::Core, p, u) + 8.0 * u;
    }
    if cx + led_w(&home.text, d.stage, true, u) < left.x + left.w {
        led_meter(canvas, &mut home.text, cx, cy, d.stage, true, p, u);
    }
    y = cy - 22.0 * u;
    // Title block: logo over Hero, box art fallback when no Hero, or typographic title.
    let title_top = inner.y + 32.0 * u;
    let avail_h = (y - title_top).max(0.0);
    if (hero.is_some() || (canvas.is_gpu() && home.anim.hero_out_alpha(true) > 0.01))
        && (logo.is_some()
            || (canvas.is_gpu()
                && home.anim.prev_logo.is_some()
                && home.anim.hero_out_alpha(true) > 0.01))
        && avail_h >= 24.0 * u
    {
        let lh = (if phone { 52.0 * u } else { 82.0 * u }).min(avail_h);
        let lw = left.w.min(440.0 * u);
        let _ = crate::style::draw_fade_logo(
            canvas,
            Rect::new(left.x, y - lh, lw, lh),
            logo.as_deref(),
            home.anim.prev_logo.as_deref(),
            &home.anim,
            1.0,
        );
    } else if hero.is_none()
        && let Some(bx) = &box_art
        && avail_h >= 64.0 * u
    {
        let bh = (if phone { 74.0 * u } else { 110.0 * u }).min(avail_h);
        let bw = bh * 0.87;
        let br = Rect::new(left.x, y - bh, bw, bh);
        canvas.fill(Rect::new(br.x + 3.0 * u, br.y + 6.0 * u, br.w, br.h), Rgba(0, 0, 0, 120));
        canvas.fill(br, p.bg);
        canvas.image_contain(br, bx, 1.0);
        stroke(canvas, br, 1.0, p.border_hi);
        let tx = br.x + br.w + 14.0 * u;
        let ts = if phone { 18.0 * u } else { 24.0 * u };
        let t = home.text.fit(&d.title, ts, Face::Bold, left.x + left.w - tx);
        home.text.draw(canvas, (tx, br.y + br.h * 0.5), &t, ts, Face::Bold, p.ink);
        let sub_raw = format!("{} \u{b7} REG-VAULT BOX ART", d.subline());
        let sub = home.text.fit(&sub_raw, 10.5 * u, Face::Mono, left.x + left.w - tx);
        home.text.draw(
            canvas,
            (tx, br.y + br.h * 0.5 + 18.0 * u),
            &sub,
            10.5 * u,
            Face::Mono,
            p.dim,
        );
    } else if avail_h >= 16.0 * u {
        let ts = (if phone { 18.0 * u } else { 26.0 * u }).min(avail_h * 0.72).max(14.0 * u);
        if avail_h >= ts + 16.0 * u {
            let sub_raw = format!("{} \u{b7} {}", d.subline(), bus_spec(d.sys().folder));
            let sub = home.text.fit(&sub_raw, 10.5 * u, Face::Mono, left.w);
            home.text.draw(canvas, (left.x, y), &sub, 10.5 * u, Face::Mono, p.dim);
            let max_lines = if avail_h >= ts * 2.3 + 18.0 * u { 2 } else { 1 };
            let lines = home.text.wrap(&d.title.to_uppercase(), ts, Face::Bold, left.w, max_lines);
            let mut ty = y - 16.0 * u;
            for l in lines.iter().rev() {
                home.text.draw(canvas, (left.x, ty), l, ts, Face::Bold, p.ink);
                ty -= ts * 1.12;
            }
        } else {
            let t_up = d.title.to_uppercase();
            let t = home.text.fit(&t_up, ts, Face::Bold, left.w);
            home.text.draw(canvas, (left.x, y), &t, ts, Face::Bold, p.ink);
        }
    }

    // Translucent telemetry readout.
    if tel_w > 0.0 {
        let th = 4.0 * 0.0 + 2.0 * 40.0 * u + 30.0 * u;
        let tr = Rect::new(
            inner.x + inner.w - pad - tel_w,
            inner.y + inner.h - 16.0 * u - th,
            tel_w,
            th,
        );
        boxed(
            canvas,
            tr,
            if p.light { Rgba(245, 243, 236, 230) } else { Rgba(14, 16, 20, 214) },
            p.border_hi,
        );
        let cw = (tr.w - 22.0 * u - 10.0 * u) / 2.0;
        let cells = [
            ("DEVELOPER", if d.dev.is_empty() { "-".to_owned() } else { d.dev.clone() }),
            (
                "RELEASE / GENRE",
                format!(
                    "{} \u{b7} {}",
                    d.year.map_or("-".to_owned(), |y| y.to_string()),
                    if d.genre.is_empty() { "-" } else { &d.genre }
                ),
            ),
            ("PLAYERS / SIZE", format!("{} \u{b7} {}", d.players, bytes(d.entry.size))),
            ("SESSIONS", d.sessions()),
        ];
        for (i, (k, v)) in cells.iter().enumerate() {
            let cx = tr.x + 11.0 * u + (i % 2) as f32 * (cw + 10.0 * u);
            let cyy = tr.y + 9.0 * u + (i / 2) as f32 * 40.0 * u;
            home.text.draw(canvas, (cx, cyy + 10.0 * u), k, 9.0 * u, Face::MonoBold, p.muted);
            let vf = home.text.fit(v, 10.5 * u, Face::Mono, cw);
            home.text.draw(canvas, (cx, cyy + 27.0 * u), &vf, 10.5 * u, Face::Mono, p.ink);
        }
        let ly = tr.y + tr.h - 24.0 * u;
        let mut x = tr.x + 11.0 * u;
        while x < tr.x + tr.w - 11.0 * u {
            canvas.fill(Rect::new(x, ly, 4.0 * u, 1.0), p.border);
            x += 7.0 * u;
        }
        let sgdb_hero = d
            .facts
            .as_ref()
            .and_then(|f| f.hero.as_ref())
            .is_some_and(|p| p.url.contains("steamgriddb.com"));
        let credit =
            format!("{}{}", d.credit(), if sgdb_hero { " + SteamGridDB API v2" } else { "" });
        let cf = home.text.fit(&credit, 9.5 * u, Face::Mono, tr.w - 22.0 * u);
        home.text.draw(canvas, (tr.x + 11.0 * u, ly + 15.0 * u), &cf, 9.5 * u, Face::Mono, p.dim);
    }
    canvas.pop_clip();
}

/// Widescreen PCB schematic backdrop for the hero stage when there is no hero art.
fn draw_schematic(text: &mut Text, canvas: &mut Canvas<'_>, r: Rect, d: &Dossier, p: &Pal, u: f32) {
    canvas.fill(r, if p.light { Rgba::hex(0xe2ebf0) } else { Rgba::hex(0x0d1520) });
    let step = 40.0 * u;
    let grid = d.sys_col.alpha(26);
    let mut x = r.x + step;
    while x < r.x + r.w {
        canvas.fill(Rect::new(x.round(), r.y, 1.0, r.h), grid);
        x += step;
    }
    let mut y = r.y + step;
    while y < r.y + r.h {
        canvas.fill(Rect::new(r.x, y.round(), r.w, 1.0), grid);
        y += step;
    }
    if r.w >= 260.0 * u && r.h >= 110.0 * u {
        let bw = (r.w * 0.29).clamp(150.0 * u, 300.0 * u);
        let bx = Rect::new(
            r.x + r.w - bw - r.w * 0.04,
            r.y + r.h * 0.12,
            bw,
            (r.h * 0.5).min(200.0 * u),
        );
        let dash = 6.0 * u;
        let col = d.sys_col.alpha(120);
        let mut xx = bx.x;
        while xx < bx.x + bx.w {
            let w = dash.min(bx.x + bx.w - xx);
            canvas.fill(Rect::new(xx, bx.y, w, 2.0 * u), col);
            canvas.fill(Rect::new(xx, bx.y + bx.h - 2.0 * u, w, 2.0 * u), col);
            xx += dash + 4.0 * u;
        }
        let mut yy = bx.y;
        while yy < bx.y + bx.h {
            let h = dash.min(bx.y + bx.h - yy);
            canvas.fill(Rect::new(bx.x, yy, 2.0 * u, h), col);
            canvas.fill(Rect::new(bx.x + bx.w - 2.0 * u, yy, 2.0 * u, h), col);
            yy += dash + 4.0 * u;
        }
        let tx = bx.x + 18.0 * u;
        let mut ty = bx.y + 30.0 * u;
        let code = format!("{} // SCHEMATIC", console_bus_code(d.sys().folder));
        text.draw(canvas, (tx, ty), &code, 13.0 * u, Face::MonoBold, d.sys_col.alpha(200));
        for line in [
            format!("BUS: {}", bus_spec(d.sys().folder)),
            format!("{}: {} / {}", d.code("CRC32"), d.crc, d.region),
            format!("CORE: {}", d.core.to_uppercase()),
        ] {
            ty += 22.0 * u;
            if ty > bx.y + bx.h - 6.0 * u {
                break;
            }
            let f = text.fit(&line, 11.0 * u, Face::Mono, bx.w - 30.0 * u);
            text.draw(canvas, (tx, ty), &f, 11.0 * u, Face::Mono, p.dim);
        }
    }
    let pins_h = (26.0 * u).min(r.h * 0.35);
    let pins_y = r.y + r.h - pins_h;
    let mut px = r.x + 12.0 * u;
    let step_p = if r.w < 260.0 * u { 16.0 * u } else { 35.0 * u };
    let pin_w = if r.w < 260.0 * u { 9.0 * u } else { 20.0 * u };
    while px + pin_w < r.x + r.w {
        canvas.fill(Rect::new(px, pins_y, pin_w, pins_h), Rgba::hex(0xd49b2a).alpha(140));
        px += step_p;
    }
}

fn draw_hero_shelf(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    shelf: Rect,
    p: &Pal,
    u: f32,
    phone: bool,
) {
    canvas.fill(shelf, p.s1);
    canvas.fill(Rect::new(shelf.x, shelf.y, shelf.w, 1.0), p.border);
    let pad = if phone { 8.0 * u } else { 14.0 * u };
    let strip = Rect::new(
        shelf.x + pad,
        shelf.y + if phone { 6.0 } else { 8.0 } * u,
        shelf.w - 2.0 * pad,
        shelf.h - if phone { 12.0 } else { 16.0 } * u,
    );
    let footer_h = if phone { 36.0 * u } else { 42.0 * u };
    let art_h = (strip.h - footer_h - 3.0 * u).max(28.0 * u);
    // Proportion card width for 2:3 portrait grids and square covers (full icon visible, no crop).
    let tile_w = if phone {
        (art_h * 0.72).clamp(92.0 * u, 126.0 * u)
    } else {
        (art_h * 0.74).clamp(132.0 * u, 158.0 * u)
    };
    let gap = 10.0 * u;
    let shown = home.visible();
    let cols = (((strip.w + gap) / (tile_w + gap)).floor() as usize).max(1);
    home.seen = (1, cols);
    let max_top = shown.len().saturating_sub(cols) as f32;
    home.mobile_carousel_rect = strip;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = tile_w + gap;
    let first = home.top.floor().max(0.0) as usize;
    let start = first.saturating_sub(2);
    let end = (first + cols + 4).min(shown.len());
    let step = tile_w + gap;
    let cull_pad = tile_w * 0.25 + 16.0 * u;
    let clip_r = Rect::new(shelf.x, shelf.y + 1.0, shelf.w, (shelf.h - 1.0).max(1.0));
    canvas.push_scroll_clip(clip_r);
    for (at, &group_at) in shown.iter().enumerate().take(end).skip(start) {
        let x = strip.x + (at as f32 - home.top) * step - home.games_over.offset;
        let r = Rect::new(x, strip.y, tile_w, strip.h);
        if r.x + r.w <= clip_r.x - cull_pad {
            continue;
        }
        if r.x >= clip_r.x + clip_r.w + cull_pad {
            break;
        }
        let d = Dossier::of(home, group_at);
        let selected = at == home.chosen;
        boxed(canvas, r, p.bg, if selected { p.accent } else { p.border });
        if selected {
            stroke(canvas, Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), 1.0, p.accent);
        }
        canvas.fill(Rect::new(r.x, r.y, r.w, 2.0 * u), d.sys_col);
        let art = Rect::new(r.x + 1.0, r.y + 2.0 * u, r.w - 2.0, art_h);
        // Bottom shelf shows the full cover/icon artwork uncropped (contain), distinct from Hero.
        let box_art = home.cover_of(&d.entry);
        let hero = if box_art.is_none() { home.hero_of(&d.entry) } else { None };
        canvas.push_clip(art);
        if let Some(cover) = box_art.or(hero) {
            canvas.fill(art, p.s2);
            canvas.image_contain(art.inset(2.0 * u), &cover, 1.0);
        } else {
            pcb_card(&mut home.text, canvas, art, &d, p, u * 0.85, art.h < 100.0 * u);
        }
        canvas.pop_clip();
        canvas.fill(Rect::new(art.x, art.y + art.h, art.w, 1.0), p.border);
        let tx = r.x + 8.0 * u;
        let text_room = (r.w - 16.0 * u).max(16.0 * u);
        let ts = if phone { 10.5 * u } else { 11.0 * u };
        let t = home.text.fit(&d.title, ts, Face::Bold, text_room);
        home.text.draw(
            canvas,
            (tx, art.y + art.h + if phone { 15.0 * u } else { 17.0 * u }),
            &t,
            ts,
            Face::Bold,
            p.ink,
        );
        let sy = r.y + r.h - if phone { 10.0 * u } else { 12.0 * u };
        let sys_lbl = format!("{} \u{b7} {}", d.subsystem.short, d.format);
        let lw = led_w(&home.text, d.stage, false, u);
        let show_led = r.w >= lw + 36.0 * u;
        let sys_room = if show_led { (r.w - 22.0 * u - lw).max(12.0 * u) } else { text_room };
        let sf = home.text.fit(&sys_lbl, 9.0 * u, Face::MonoBold, sys_room);
        home.text.draw(
            canvas,
            (tx, sy + 3.2 * u),
            &sf,
            9.0 * u,
            Face::MonoBold,
            d.sys_col.lerp(p.ink, if p.light { 0.25 } else { 0.0 }),
        );
        if show_led {
            led_meter(canvas, &mut home.text, r.x + r.w - 8.0 * u - lw, sy, d.stage, false, p, u);
        }
        if selected && home.focus == FocusZone::Games && home.search.keys.is_none() {
            focus_ring(canvas, r, p.accent, u);
        }
        let x0 = r.x.max(clip_r.x);
        let x1 = (r.x + r.w).min(clip_r.x + clip_r.w);
        if x1 - x0 >= if phone { 36.0 * u } else { 1.0 } {
            home.hits.push((Rect::new(x0, r.y, x1 - x0, r.h), Hit::Game(at)));
        }
    }
    canvas.pop_clip();
}

// ---------------------------------------------------------------------------------------------
// View C: Cartridge Wall, View D: Dense Power Table, and the compact dock they share
// ---------------------------------------------------------------------------------------------

fn draw_wall(home: &mut Home, canvas: &mut Canvas<'_>, work: Rect, p: &Pal, u: f32, phone: bool) {
    let fh = draw_filter_strip(home, canvas, work, p, u, phone);
    let dock_h = 48.0 * u;
    let area = Rect::new(work.x, work.y + fh, work.w, work.h - fh - dock_h);
    let shown = home.visible();
    if shown.is_empty() {
        draw_no_match(home, canvas, area, p, u);
        return;
    }
    let pad = if phone { 6.0 * u } else { 12.0 * u };
    let gap = if phone { 6.0 * u } else { 12.0 * u };
    let grid = Rect::new(area.x + pad, area.y + pad, area.w - 2.0 * pad, area.h - 2.0 * pad);
    let cols = if phone {
        (((grid.w + gap) / (112.0 * u + gap)).floor() as usize).clamp(3, 6)
    } else {
        (((grid.w + gap) / (172.0 * u + gap)).floor() as usize).max(1)
    };
    let cw = (grid.w - gap * (cols - 1) as f32) / cols as f32;
    let art_h = if phone { (cw * 0.94).min(132.0 * u) } else { cw * 1.1 };
    let foot_h = if phone { 38.0 * u } else { 50.0 * u };
    let ch = art_h + foot_h;
    let step = ch + gap;
    let rows = (((grid.h + gap) / step).floor() as usize).max(1);
    home.seen = (rows, cols);
    let total_rows = shown.len().div_ceil(cols);
    let max_top = total_rows.saturating_sub(rows) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = step;
    let first_row = home.top.floor().max(0.0) as usize;
    let start_row = first_row.saturating_sub(2);
    let end_row = (first_row + rows + 4).min(total_rows);
    canvas.push_scroll_clip(area);
    for (pos, &group_at) in
        shown.iter().enumerate().take((end_row * cols).min(shown.len())).skip(start_row * cols)
    {
        let (abs_row, col) = (pos / cols, pos % cols);
        let x = grid.x + col as f32 * (cw + gap);
        let y = grid.y + (abs_row as f32 - home.top) * step - home.games_over.offset;
        let r = Rect::new(x, y, cw, ch);
        if r.y + r.h <= area.y - 16.0 * u {
            continue;
        }
        if r.y >= area.y + area.h + 16.0 * u {
            break;
        }
        let d = Dossier::of(home, group_at);
        let selected = pos == home.chosen;
        boxed(canvas, r, p.s1, if selected { p.accent } else { p.border });
        if selected {
            stroke(canvas, Rect::new(r.x - 1.0, r.y - 1.0, r.w + 2.0, r.h + 2.0), 1.0, p.accent);
        }
        canvas.fill(Rect::new(r.x, r.y, r.w, 3.0 * u), d.sys_col);
        let art = Rect::new(r.x + 1.0, r.y + 3.0 * u, r.w - 2.0, art_h - 3.0 * u);
        let has_pic = home.cover_of(&d.entry).is_some();
        cover_art(home, canvas, art, &d, p, if phone { u * 0.82 } else { u }, phone && !has_pic);
        canvas.fill(Rect::new(art.x, art.y + art.h, art.w, 1.0), p.border);
        if has_pic {
            let pill_txt = format!("{} \u{b7} {}", d.subsystem.short, d.format);
            let pf =
                home.text.fit(&pill_txt, 9.0 * u, Face::MonoBold, (art.w - 32.0 * u).max(16.0 * u));
            let pw = home.text.width(&pf, 9.0 * u, Face::MonoBold) + 10.0 * u;
            let pr = Rect::new(art.x + 6.0 * u, art.y + 6.0 * u, pw, 16.0 * u);
            boxed(canvas, pr, Rgba(10, 12, 16, 220), Rgba(255, 255, 255, 46));
            home.text.draw(
                canvas,
                (pr.x + 5.0 * u, mid(pr, 9.0 * u)),
                &pf,
                9.0 * u,
                Face::MonoBold,
                Rgba::hex(0xeef2fa),
            );
        }
        if d.favorite {
            let fr = Rect::new(art.x + art.w - 24.0 * u, art.y + 6.0 * u, 18.0 * u, 16.0 * u);
            boxed(canvas, fr, Rgba(10, 12, 16, 220), Rgba(255, 255, 255, 46));
            home.text.draw_centred(
                canvas,
                (fr.x + fr.w * 0.5, mid(fr, 10.0 * u)),
                ui::STAR,
                10.0 * u,
                Face::Icons,
                Rgba::hex(0xff9f1c),
            );
        }
        if d.versions > 1 {
            crate::shells::draw_versions_badge(
                canvas,
                &mut home.text,
                art,
                d.versions,
                false,
                &home.theme,
                u,
            );
        }
        let ts = if phone { 11.0 * u } else { 12.5 * u };
        let title_y = art.y + art.h + if phone { 15.0 * u } else { 19.0 * u };
        let t = home.text.fit(&d.title, ts, Face::Bold, r.w - if phone { 12.0 } else { 18.0 } * u);
        home.text.draw(
            canvas,
            (r.x + if phone { 6.0 } else { 9.0 } * u, title_y),
            &t,
            ts,
            Face::Bold,
            p.ink,
        );
        let fy = r.y + r.h - if phone { 10.0 * u } else { 13.0 * u };
        {
            let lw = led_w(&home.text, d.stage, false, u);
            let pad_in = if phone { 6.0 * u } else { 9.0 * u };
            let core_room = r.w - pad_in * 2.0 - if phone { 4.0 * u } else { 8.0 * u } - lw;
            if core_room > 16.0 * u {
                let core = home.text.fit(&d.core, 9.0 * u, Face::Mono, core_room);
                home.text.draw(
                    canvas,
                    (r.x + pad_in, fy + 3.2 * u),
                    &core,
                    9.0 * u,
                    Face::Mono,
                    p.dim,
                );
            }
            if r.w >= lw + pad_in * 2.0 {
                led_meter(
                    canvas,
                    &mut home.text,
                    r.x + r.w - pad_in - lw,
                    fy,
                    d.stage,
                    false,
                    p,
                    u,
                );
            }
        }
        if selected && home.focus == FocusZone::Games && home.search.keys.is_none() {
            focus_ring(canvas, r, p.accent, u);
        }
        let y0 = r.y.max(area.y);
        let y1 = (r.y + r.h).min(area.y + area.h);
        if y1 - y0 >= if phone { 36.0 * u } else { 1.0 } {
            home.hits.push((Rect::new(r.x, y0, r.w, y1 - y0), Hit::Game(pos)));
        }
    }
    canvas.pop_clip();
    draw_dock(
        home,
        canvas,
        Rect::new(work.x, work.y + work.h - dock_h, work.w, dock_h),
        p,
        u,
        phone,
    );
}

const TABLE_COLS: [(&str, f32, u8); 11] = [
    ("\u{2605}", 34.0, 0),
    ("TITLE", 0.0, 0),
    ("SYS", 96.0, 1),
    ("REG / VER", 96.0, 3),
    ("CORE", 104.0, 2),
    ("COMPATIBILITY", 140.0, 1),
    ("YEAR", 56.0, 4),
    ("DEVELOPER", 140.0, 5),
    ("SESSIONS", 82.0, 6),
    ("CRC32", 88.0, 6),
    ("ACT", 42.0, 0),
];

fn draw_table(home: &mut Home, canvas: &mut Canvas<'_>, work: Rect, p: &Pal, u: f32) {
    let fh = draw_filter_strip(home, canvas, work, p, u, false);
    let dock_h = 48.0 * u;
    let area = Rect::new(work.x, work.y + fh, work.w, work.h - fh - dock_h);
    let shown = home.visible();
    if shown.is_empty() {
        draw_no_match(home, canvas, area, p, u);
        return;
    }
    // Decide which columns fit (lower priority numbers stay longest).
    let min_title = 200.0 * u;
    let mut keep: Vec<bool> = vec![true; TABLE_COLS.len()];
    keep[0] = !home.picker_hides(Hit::RowFavorite(0));
    keep[TABLE_COLS.len() - 1] = !home.picker_hides(Hit::RowMore(0));
    for cut in (1..=6).rev() {
        let used: f32 =
            TABLE_COLS.iter().zip(&keep).filter(|(_, k)| **k).map(|(c, _)| c.1 * u).sum();
        if area.w - used >= min_title {
            break;
        }
        for (i, col) in TABLE_COLS.iter().enumerate() {
            if col.2 == cut {
                keep[i] = false;
            }
        }
    }
    let fixed: f32 = TABLE_COLS.iter().zip(&keep).filter(|(_, k)| **k).map(|(c, _)| c.1 * u).sum();
    let title_w = (area.w - fixed).max(min_title * 0.6);
    let mut xs = Vec::new();
    let mut x = area.x;
    for (i, col) in TABLE_COLS.iter().enumerate() {
        if !keep[i] {
            xs.push(None);
            continue;
        }
        let w = if col.1 == 0.0 { title_w } else { col.1 * u };
        xs.push(Some((x, w)));
        x += w;
    }
    let head = Rect::new(area.x, area.y, area.w, 30.0 * u);
    canvas.fill(head, p.s2);
    canvas.fill(Rect::new(head.x, head.y + head.h - 2.0 * u, head.w, 2.0 * u), p.border_hi);
    for (i, col) in TABLE_COLS.iter().enumerate() {
        let Some((cx, cw)) = xs[i] else { continue };
        let sort_key = match col.0 {
            "TITLE" => Some(0),
            "YEAR" => Some(1),
            "COMPATIBILITY" => Some(2),
            "SYSTEM" => Some(3),
            _ => None,
        };
        let active = sort_key == Some(home.sort_mode);
        let label = if active { format!("{} \u{25be}", col.0) } else { col.0.to_owned() };
        let face = if i == 0 { Face::Icons } else { Face::MonoBold };
        let label = if i == 0 { ui::STAR.to_owned() } else { label };
        home.text.draw(
            canvas,
            (cx + 10.0 * u, mid(head, 10.0 * u)),
            &label,
            10.0 * u,
            face,
            if active { p.accent } else { p.dim },
        );
        if let Some(k) = sort_key {
            home.hits.push((Rect::new(cx, head.y, cw, head.h), Hit::SortBy(k)));
        }
    }
    let body = Rect::new(area.x, head.y + head.h, area.w, area.h - head.h);
    let row_h = 32.0 * u;
    let rows = ((body.h / row_h).floor() as usize).max(1);
    home.seen = (rows, 1);
    let max_top = shown.len().saturating_sub(rows) as f32;
    home.games_max_top = max_top;
    home.top = home.top.clamp(0.0, max_top);
    home.scroll_step_px = row_h;
    home.forge_nav.row_actions = true;
    let first = home.top.floor() as usize;
    let offset = (home.top - first as f32) * row_h + home.games_over.offset;
    canvas.push_scroll_clip(body);
    for (line, &group_at) in shown.iter().enumerate().skip(first).take(rows + 2) {
        let y = body.y + (line - first) as f32 * row_h - offset;
        let r = Rect::new(body.x, y, body.w, row_h);
        if r.y + r.h <= body.y {
            continue;
        }
        if r.y >= body.y + body.h {
            break;
        }
        let d = Dossier::of(home, group_at);
        let selected = line == home.chosen;
        let bg = if selected {
            p.accent.alpha(36)
        } else if line % 2 == 1 {
            p.s1.lerp(p.ink, 0.015)
        } else {
            p.s1
        };
        canvas.fill(r, bg);
        canvas.fill(Rect::new(r.x, r.y + r.h - 1.0, r.w, 1.0), p.border);
        if selected {
            stroke(canvas, r, 1.0, p.accent);
        }
        let ty = mid(r, 11.0 * u);
        let cell = |i: usize| xs[i];
        let mut fav_r = None;
        let mut more_r = None;
        for i in 0..TABLE_COLS.len() {
            let Some((cx, cw)) = cell(i) else { continue };
            let tx = cx + 10.0 * u;
            let room = cw - 16.0 * u;
            match i {
                0 => {
                    let fr = Rect::new(cx + 4.0 * u, r.y + 1.0, cw - 8.0 * u, r.h - 2.0);
                    home.text.draw_centred(
                        canvas,
                        (fr.x + fr.w * 0.5, mid(fr, 12.0 * u)),
                        ui::STAR,
                        12.0 * u,
                        Face::Icons,
                        if d.favorite { p.accent } else { p.border_hi },
                    );
                    fav_r = Some(fr);
                }
                1 => {
                    let mut w = 0.0;
                    let badge = !d.scraped && room > 220.0 * u;
                    let t = home.text.fit(
                        &d.title,
                        12.5 * u,
                        Face::Bold,
                        room - if badge { 84.0 * u } else { 0.0 },
                    );
                    w += home.text.draw(
                        canvas,
                        (tx, mid(r, 12.5 * u)),
                        &t,
                        12.5 * u,
                        Face::Bold,
                        p.ink,
                    );
                    if badge {
                        tag_chip(
                            canvas,
                            &mut home.text,
                            tx + w + 8.0 * u,
                            r.y + r.h * 0.5,
                            "UNSCRAPED",
                            Chip::Active,
                            p,
                            u,
                        );
                    }
                }
                2 => {
                    let sys_up = format!("{} · {}", d.subsystem.label.to_uppercase(), d.format);
                    let s = home.text.fit(&sys_up, 11.0 * u, Face::MonoBold, room);
                    home.text.draw(
                        canvas,
                        (tx, ty),
                        &s,
                        11.0 * u,
                        Face::MonoBold,
                        d.sys_col.lerp(p.ink, if p.light { 0.25 } else { 0.0 }),
                    );
                }
                3 => {
                    let reg_raw = format!("{} ({})", d.region, d.versions);
                    let s = home.text.fit(&reg_raw, 11.0 * u, Face::Mono, room);
                    home.text.draw(canvas, (tx, ty), &s, 11.0 * u, Face::Mono, p.ink);
                }
                4 => {
                    let s = home.text.fit(&d.core, 11.0 * u, Face::Mono, room);
                    home.text.draw(canvas, (tx, ty), &s, 11.0 * u, Face::Mono, p.accent2);
                }
                5 => {
                    led_meter(
                        canvas,
                        &mut home.text,
                        tx,
                        r.y + r.h * 0.5,
                        d.stage,
                        room > 100.0 * u,
                        p,
                        u,
                    );
                }
                6 => {
                    let s = d.year.map_or("-".to_owned(), |y| y.to_string());
                    home.text.draw(canvas, (tx, ty), &s, 11.0 * u, Face::Mono, p.ink);
                }
                7 => {
                    let s = home.text.fit(
                        if d.dev.is_empty() { "-" } else { &d.dev },
                        11.0 * u,
                        Face::Mono,
                        room,
                    );
                    home.text.draw(canvas, (tx, ty), &s, 11.0 * u, Face::Mono, p.dim);
                }
                8 => {
                    let plays_raw = format!("{}x", d.entry.plays);
                    let s = home.text.fit(&plays_raw, 11.0 * u, Face::Mono, room);
                    home.text.draw(canvas, (tx, ty), &s, 11.0 * u, Face::Mono, p.ink);
                }
                9 => {
                    let s = home.text.fit(&d.crc, 11.0 * u, Face::Mono, room);
                    home.text.draw(canvas, (tx, ty), &s, 11.0 * u, Face::Mono, p.muted);
                }
                _ => {
                    let mr = Rect::new(
                        cx + (cw - 28.0 * u) * 0.5,
                        r.y + 2.0 * u,
                        28.0 * u,
                        r.h - 4.0 * u,
                    );
                    if selected {
                        boxed(canvas, mr, p.s3, p.border_hi);
                    }
                    home.text.draw_centred(
                        canvas,
                        (mr.x + mr.w * 0.5, mid(mr, 13.0 * u)),
                        ui::DOTS,
                        13.0 * u,
                        Face::Icons,
                        p.dim,
                    );
                    more_r = Some(mr);
                }
            }
        }
        if selected && home.focus == FocusZone::Games && home.search.keys.is_none() {
            stroke(canvas, r, 2.0 * u, p.accent);
        }
        let y0 = r.y.max(body.y);
        let y1 = (r.y + r.h).min(body.y + body.h);
        if y1 > y0 {
            let mid_x0 = fav_r.map_or(r.x, |f| f.x + f.w);
            let mid_x1 = more_r.map_or(r.x + r.w, |m| m.x);
            home.hits.push((
                Rect::new(mid_x0, y0, (mid_x1 - mid_x0).max(1.0), y1 - y0),
                Hit::Game(line),
            ));
            for (rr, hit) in [(fav_r, Hit::RowFavorite(line)), (more_r, Hit::RowMore(line))] {
                if let Some(rr) = rr {
                    if home.forge_focus_of(hit) == Some(true) {
                        focus_ring(canvas, rr, p.accent, u);
                    }
                    if hit == Hit::RowMore(line) && selected {
                        home.forge_nav.more_at =
                            ((rr.x - 190.0 * u) as i32, (rr.y + rr.h + 4.0 * u) as i32);
                    }
                    home.hits.push((
                        Rect::new(rr.x, rr.y.max(y0), rr.w, (rr.y + rr.h).min(y1) - rr.y.max(y0)),
                        hit,
                    ));
                }
            }
        }
    }
    canvas.pop_clip();
    draw_dock(
        home,
        canvas,
        Rect::new(work.x, work.y + work.h - dock_h, work.w, dock_h),
        p,
        u,
        false,
    );
}

/// Compact bottom inspector dock for the Wall and Table views.
fn draw_dock(home: &mut Home, canvas: &mut Canvas<'_>, r: Rect, p: &Pal, u: f32, phone: bool) {
    canvas.fill(r, p.s1);
    canvas.fill(Rect::new(r.x, r.y, r.w, 2.0 * u), p.border_hi);
    canvas.push_region(UiRegionKind::Details, "compact_dock", "Compact Inspector Dock", r);
    let Some(&group_at) = home.visible().get(home.chosen) else { return };
    let d = Dossier::of(home, group_at);
    if r.w >= 540.0 * u {
        let dock_hero = home.hero_of(&d.entry);
        let hero_w = r.w * 0.48;
        let _ = crate::style::draw_blended_hero(
            canvas,
            Rect::new(r.x + r.w - hero_w, r.y + 2.0 * u, hero_w, r.h - 2.0 * u),
            0.0,
            dock_hero.as_deref(),
            home.anim.prev_hero.as_deref(),
            &home.anim,
            if p.light { 0.18 } else { 0.30 },
            [0.68, 0.0, 0.0, 0.0],
        );
    }
    home.forge_nav.details_below = true;
    let cy = r.y + r.h * 0.5 + 1.0 * u;
    // Actions from the right, with a shorter label and no title beside them in a narrow dock.
    let narrow = r.w < 520.0 * u;
    let bh = if phone { 38.0 } else { 30.0 } * u;
    let (primary_hit, primary_lbl) = home.primary_launch();
    let mut labels: Vec<(Hit, String, Option<usize>, bool)> =
        vec![(primary_hit, format!("\u{25b6} {}", primary_lbl.to_ascii_uppercase()), None, true)];
    for (lbl, hit, slot) in home.extra_launch_buttons() {
        labels.push((hit, lbl.to_ascii_uppercase(), Some(slot), false));
    }
    let (west_full, west_short, _) = home.west_action_label();
    labels.extend([
        (
            Hit::Versions,
            if narrow { west_short.to_ascii_uppercase() } else { west_full.to_ascii_uppercase() },
            None,
            false,
        ),
        (Hit::DetailScrape, crate::i18n::t("home.info.scrape").to_uppercase(), None, false),
        (Hit::DetailEdit, crate::i18n::t("common.edit").to_uppercase(), None, false),
        (
            Hit::DetailFavorite,
            if d.favorite {
                crate::i18n::t("common.unfavorite").to_uppercase()
            } else {
                crate::i18n::t("common.favorite").to_uppercase()
            },
            None,
            false,
        ),
    ]);
    labels.retain(|(hit, ..)| !home.picker_hides(*hit));
    let least = if phone { 40.0 * u } else { 0.0 };
    let mut widths: Vec<f32> =
        labels.iter().map(|(_, l, _, _)| hdr_w(&home.text, l, u).max(least)).collect();
    let gaps = 6.0 * u * (labels.len().saturating_sub(1)) as f32;
    let words: Vec<f32> =
        labels.iter().map(|(_, l, _, _)| hdr_w(&home.text, l, u) - 12.0 * u).collect();
    crate::style::squeeze(&mut widths, &words, r.w - 16.0 * u - gaps);
    let total: f32 = widths.iter().sum::<f32>() + gaps;
    let mut x = (r.x + r.w - 14.0 * u - total).max(r.x + 8.0 * u);
    let actions_x = x;
    let mut detail_slot = 0usize;
    for ((hit, label, launch_slot, is_primary), w) in labels.iter().zip(&widths) {
        let br = Rect::new(x, cy - bh * 0.5, *w, bh);
        let focused = if let Some(slot) = launch_slot {
            home.focus == FocusZone::Launch(*slot)
        } else {
            let s = detail_slot;
            detail_slot += 1;
            home.focus == FocusZone::Details(s)
        };
        let p = if launch_slot.is_some() { &p.launch() } else { p };
        hdr_btn(
            canvas,
            &mut home.text,
            br,
            label,
            *is_primary,
            focused && home.search.keys.is_none(),
            p,
            u,
        );
        home.hits.push((br, *hit));
        x += w + 6.0 * u;
    }
    home.forge_nav.details_max = detail_slot.saturating_sub(1);
    if narrow {
        return;
    }
    // Info on the left.
    let mut ix = r.x + 14.0 * u;
    let limit = actions_x - 14.0 * u;
    let code = console_bus_code(d.sys().folder);
    ix += tag_chip(canvas, &mut home.text, ix, cy, code, Chip::Tint(d.sys_col), p, u) + 10.0 * u;
    let lw = led_w(&home.text, d.stage, true, u);
    let core_w = chip_w(&home.text, &d.core, u);
    let title_room = (limit - ix - lw - core_w - 30.0 * u).max(60.0 * u);
    let t = home.text.fit(&d.title, 14.0 * u, Face::Bold, title_room);
    ix += home.text.draw(
        canvas,
        (ix, mid(Rect::new(0.0, cy - 10.0 * u, 0.0, 20.0 * u), 14.0 * u)),
        &t,
        14.0 * u,
        Face::Bold,
        p.ink,
    ) + 10.0 * u;
    if ix + lw < limit {
        ix += led_meter(canvas, &mut home.text, ix, cy, d.stage, true, p, u) + 10.0 * u;
    }
    if ix + core_w < limit {
        tag_chip(canvas, &mut home.text, ix, cy, &d.core, Chip::Core, p, u);
    }
}

// ---------------------------------------------------------------------------------------------
// Zone 3: hardware prompt bar, toasts
// ---------------------------------------------------------------------------------------------

/// The footer of a phone: what the prompts do, as buttons for a thumb, without the gamepad's keys.
fn draw_touch_footer(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, p: &Pal, u: f32) {
    canvas.fill(Rect::new(bar.x, bar.y, bar.w, 1.0), p.border);
    canvas.push_region(UiRegionKind::BottomBar, "prompt_bar", "Actions", bar);
    let (_, west_short, _) = home.west_action_label();
    let west_up = west_short.to_ascii_uppercase();
    let w = bar.w / FORGE_HINTS.len() as f32;
    for (i, (_, label)) in FORGE_HINTS.iter().enumerate() {
        let cell = Rect::new(bar.x + i as f32 * w, bar.y, w, bar.h);
        if i > 0 {
            canvas.fill(Rect::new(cell.x, cell.y + 12.0 * u, 1.0, cell.h - 24.0 * u), p.border);
        }
        let label = if i == 1 {
            west_up.as_str()
        } else if i == 3 {
            "MENU"
        } else {
            label
        };
        let label = home.text.fit(label, 11.0 * u, Face::MonoBold, w - 6.0 * u);
        let at = (cell.x + w * 0.5, mid(cell, 11.0 * u));
        home.text.draw_centred(canvas, at, &label, 11.0 * u, Face::MonoBold, p.ink);
        home.hits.push((cell, Hit::Hint(i)));
    }
}

fn draw_footer(home: &mut Home, canvas: &mut Canvas<'_>, bar: Rect, p: &Pal, u: f32) {
    canvas.fill(bar, p.s1);
    canvas.fill(Rect::new(bar.x, bar.y, bar.w, 1.0), p.border);
    canvas.push_region(UiRegionKind::BottomBar, "prompt_bar", "Hardware Prompt Bar", bar);
    let cy = bar.y + bar.h * 0.5;
    let engine = "CPU 0.0% IDLE \u{b7} ZERO-POLL DRAW.RS";
    let ew = home.text.width(engine, 10.5 * u, Face::Mono) + 12.0 * u;
    let mut x = bar.x + 14.0 * u;
    let limit = bar.x + bar.w - ew - 20.0 * u;
    let gap = 14.0 * u;
    let (_, west_short, _) = home.west_action_label();
    let west_up = west_short.to_ascii_uppercase();
    for (i, (key, label)) in FORGE_HINTS.iter().enumerate() {
        let label = if i == 1 { west_up.as_str() } else { label };
        let kw = home.text.width(key, 10.0 * u, Face::MonoBold) + 11.0 * u;
        let lw = home.text.width(label, 10.5 * u, Face::Mono);
        let w = kw + 5.0 * u + lw;
        if x + w > limit {
            break;
        }
        let r = Rect::new(x - 3.0 * u, bar.y + 1.0, w + 6.0 * u, bar.h - 1.0);
        kbd_chip(canvas, &mut home.text, x, cy, key, i == 0, p, u);
        home.text.draw(
            canvas,
            (x + kw + 5.0 * u, cy + 3.6 * u),
            label,
            10.5 * u,
            Face::Mono,
            p.dim,
        );
        home.hits.push((r, Hit::Hint(i)));
        x += w + gap;
    }
    let ex = bar.x + bar.w - 14.0 * u - ew + 12.0 * u;
    canvas.circle((ex - 8.0 * u, cy), 3.5 * u, p.stage(4));
    home.text.draw(canvas, (ex, cy + 3.6 * u), engine, 10.5 * u, Face::Mono, p.muted);
}

fn draw_toast(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, p: &Pal, u: f32) {
    let Some((said, _)) = home.said.clone() else { return };
    let max_w = (area.w * 0.6).min(360.0 * u);
    let lines = home.text.wrap(&said, 11.0 * u, Face::Mono, max_w - 28.0 * u, 3);
    let w = lines.iter().map(|l| home.text.width(l, 11.0 * u, Face::Mono)).fold(0.0f32, f32::max)
        + 28.0 * u;
    let h = lines.len() as f32 * 16.0 * u + 16.0 * u;
    let r = Rect::new(area.x + area.w - 14.0 * u - w, area.y + area.h - 8.0 * u - h, w, h);
    canvas.fill(Rect::new(r.x, r.y + 6.0 * u, r.w, r.h), Rgba(0, 0, 0, 90));
    boxed(canvas, r, p.s2, p.accent);
    canvas.fill(Rect::new(r.x, r.y, 4.0 * u, r.h), p.accent);
    canvas.push_region(UiRegionKind::Toast, "toast", "Toast", r);
    for (i, l) in lines.iter().enumerate() {
        home.text.draw(
            canvas,
            (r.x + 14.0 * u, r.y + 20.0 * u + i as f32 * 16.0 * u),
            l,
            11.0 * u,
            Face::Mono,
            p.ink,
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Raycast-meets-BIOS command palette with the gamepad on-screen keyboard
// ---------------------------------------------------------------------------------------------

fn draw_palette(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    screen: Rect,
    p: &Pal,
    u: f32,
    phone: bool,
) {
    // The palette is modal: nothing underneath takes input, a click outside closes it.
    home.hits.clear();
    canvas.fill(screen, Rgba(5, 7, 11, if p.light { 150 } else { 194 }));
    home.hits.push((screen, Hit::Outside));
    let osk = home.search.keys.is_some();
    let margin = if phone { 8.0 * u } else { 16.0 * u };
    let w = (580.0 * u).min(screen.w - 2.0 * margin);
    let max_h = (screen.h * if phone { 0.96 } else { 0.92 }) - 2.0 * margin;
    let hdr_h = if phone { 48.0 * u } else { 40.0 * u };
    let input_h = if phone { 44.0 * u } else { 38.0 * u };
    let limit_h = if phone { 44.0 * u } else { 26.0 * u };
    let row_h = if phone { 44.0 * u } else { 32.0 * u };
    let osk_h = if osk { 4.0 * (if phone { 40.0 } else { 34.0 }) * u + 34.0 * u } else { 0.0 };
    let fixed = hdr_h
        + 12.0 * u
        + input_h
        + 10.0 * u
        + limit_h
        + 10.0 * u
        + if osk { osk_h + 10.0 * u } else { 0.0 }
        + 12.0 * u;
    let shown = home.visible();
    let q = home.search.query.to_lowercase();
    let cmds: Vec<usize> = (0..FORGE_COMMANDS.len())
        .filter(|&i| q.is_empty() || FORGE_COMMANDS[i].0.to_lowercase().contains(q.trim()))
        .collect();
    let want_rows = shown.len().min(6) + cmds.len();
    let fit_rows = (((max_h - fixed) / (row_h + 4.0 * u)).floor().max(1.0)) as usize;
    let rows = want_rows.min(fit_rows).max(1);
    let list_h = rows as f32 * (row_h + 4.0 * u) - 4.0 * u;
    let h = (fixed + list_h).min(max_h + 2.0 * margin);
    let bx = Rect::new(
        screen.x + (screen.w - w) * 0.5,
        screen.y + ((screen.h - h) * 0.5).max(margin),
        w,
        h,
    );
    canvas.fill(Rect::new(bx.x, bx.y + 18.0 * u, bx.w, bx.h), Rgba(0, 0, 0, 120));
    boxed(canvas, bx, p.s1, p.accent);
    canvas.fill(Rect::new(bx.x, bx.y, bx.w, 3.0 * u), p.accent);
    canvas.push_region(UiRegionKind::Modal, "command_palette", "Command & Search Palette", bx);
    home.hits.push((bx, Hit::InfoPanel));
    // Header.
    let hr = Rect::new(bx.x + 1.0, bx.y + 3.0 * u, bx.w - 2.0, hdr_h - 3.0 * u);
    canvas.fill(hr, p.s2);
    canvas.fill(Rect::new(hr.x, hr.y + hr.h - 1.0, hr.w, 1.0), p.border);
    let mut x = hr.x + 13.0 * u;
    if !phone {
        x += kbd_chip(canvas, &mut home.text, x, hr.y + hr.h * 0.5, "Y / CTRL+K", true, p, u)
            + 8.0 * u;
    }
    let esc_w = if phone { 60.0 * u } else { 46.0 * u };
    let title = home.text.fit(
        crate::i18n::t("home.forge.palette_title"),
        13.0 * u,
        Face::Bold,
        hr.x + hr.w - esc_w - 24.0 * u - x,
    );
    home.text.draw(canvas, (x, mid(hr, 13.0 * u)), &title, 13.0 * u, Face::Bold, p.ink);
    let esc =
        Rect::new(hr.x + hr.w - esc_w - 8.0 * u, hr.y + (hr.h - 26.0 * u) * 0.5, esc_w, 26.0 * u);
    let esc = if phone {
        Rect::new(esc.x - 4.0 * u, hr.y + 1.0 * u, esc_w + 4.0 * u, hr.h - 2.0 * u)
    } else {
        esc
    };
    let close_upper = crate::i18n::t("common.close").to_uppercase();
    hdr_btn(
        canvas,
        &mut home.text,
        esc,
        if phone { close_upper.as_str() } else { "ESC" },
        false,
        false,
        p,
        u,
    );
    home.hits.push((esc, Hit::SearchClose));
    // Input.
    let mut y = bx.y + hdr_h + 12.0 * u;
    let ir = Rect::new(bx.x + 14.0 * u, y, bx.w - 28.0 * u, input_h);
    boxed(canvas, ir, p.bg, p.accent);
    let mut ix = ir.x + 10.0 * u;
    ix += home.text.draw(canvas, (ix, mid(ir, 13.0 * u)), ">_", 13.0 * u, Face::MonoBold, p.accent)
        + 8.0 * u;
    let osk_w = 44.0 * u;
    let osk_r = Rect::new(ir.x + ir.w - osk_w - 6.0 * u, ir.y + 6.0 * u, osk_w, ir.h - 12.0 * u);
    let osk_r = if phone { Rect::new(osk_r.x, ir.y, osk_w + 6.0 * u, ir.h) } else { osk_r };
    let room = osk_r.x - ix - 8.0 * u;
    if home.search.query.is_empty() {
        let ph = home.text.fit(
            crate::i18n::t("home.forge.palette_placeholder"),
            12.5 * u,
            Face::Mono,
            room,
        );
        home.text.draw(canvas, (ix, mid(ir, 12.5 * u)), &ph, 12.5 * u, Face::Mono, p.muted);
        if crate::draw::caret_visible(forge_app::clock::Instant::now()) && !osk {
            canvas.fill(
                Rect::new(ix - 3.0 * u, ir.y + 9.0 * u, (2.0 * u).max(1.5), ir.h - 18.0 * u),
                p.accent,
            );
        }
    } else {
        let qf = home.text.fit_tail(&home.search.query, 13.0 * u, Face::Mono, room).to_owned();
        let qw = home.text.draw(canvas, (ix, mid(ir, 13.0 * u)), &qf, 13.0 * u, Face::Mono, p.ink);
        if crate::draw::caret_visible(forge_app::clock::Instant::now()) || osk {
            canvas.fill(
                Rect::new(ix + qw + 2.0 * u, ir.y + 9.0 * u, (2.0 * u).max(1.5), ir.h - 18.0 * u),
                p.accent,
            );
        }
    }
    chip_btn(canvas, &mut home.text, osk_r, "OSK", osk, false, p, u);
    home.hits.push((Rect::new(ir.x, ir.y, osk_r.x - ir.x, ir.h), Hit::Search));
    home.hits.push((osk_r, Hit::Key(3, 0).min_osk()));
    y += input_h + 10.0 * u;
    // Limit to current system + apply as library filter.
    let lr = Rect::new(ir.x, y, ir.w, limit_h);
    let box_s = 14.0 * u;
    let cb = Rect::new(lr.x, lr.y + (lr.h - box_s) * 0.5, box_s, box_s);
    let checked = home.search_limit_to_tab;
    boxed(
        canvas,
        cb,
        if checked { p.accent } else { p.bg },
        if checked { p.accent } else { p.border_hi },
    );
    if checked {
        home.text.draw_centred(
            canvas,
            (cb.x + cb.w * 0.5, mid(cb, 10.0 * u)),
            ui::CHECK,
            10.0 * u,
            Face::Icons,
            p.on_accent,
        );
    }
    let apply_lbl = crate::i18n::t("home.forge.apply_filter");
    let aw = home.text.width(apply_lbl, 10.5 * u, Face::MonoBold) + 16.0 * u;
    let ar = Rect::new(
        lr.x + lr.w - aw,
        lr.y + (lr.h - if phone { 36.0 } else { 22.0 } * u) * 0.5,
        aw,
        if phone { 36.0 } else { 22.0 } * u,
    );
    let sys_name = home.active_tab_label();
    let lim = crate::i18n::tf("home.search.limit_tab_named", &[("name", sys_name)]);
    let lf = home.text.fit(&lim, 10.5 * u, Face::Mono, ar.x - cb.x - cb.w - 16.0 * u);
    home.text.draw(
        canvas,
        (cb.x + cb.w + 7.0 * u, mid(lr, 10.5 * u)),
        &lf,
        10.5 * u,
        Face::Mono,
        p.dim,
    );
    home.hits.push((
        Rect::new(lr.x, lr.y, (ar.x - lr.x - 8.0 * u).max(box_s), lr.h),
        Hit::SearchLimitToggle,
    ));
    chip_btn(canvas, &mut home.text, ar, apply_lbl, false, false, p, u);
    home.hits.push((ar, Hit::PaletteCmd(FORGE_COMMANDS.len())));
    y += limit_h + 10.0 * u;
    // Results: games first, then commands.
    let list = Rect::new(ir.x, y, ir.w, list_h);
    canvas.push_scroll_clip(list);
    let mut drawn = 0;
    for (pos, &group_at) in shown.iter().enumerate().take(6) {
        if drawn >= rows {
            break;
        }
        let r = Rect::new(list.x, list.y + drawn as f32 * (row_h + 4.0 * u), list.w, row_h);
        let d = Dossier::of(home, group_at);
        let hl = pos == home.chosen;
        boxed(
            canvas,
            r,
            if hl { p.accent.alpha(36) } else { p.bg },
            if hl { p.accent } else { p.border },
        );
        let mut tx = r.x + 10.0 * u;
        let code = short_system_code(d.sys().folder);
        tx += tag_chip(canvas, &mut home.text, tx, r.y + r.h * 0.5, code, Chip::Plain, p, u)
            + 8.0 * u;
        let jw = home.text.width("JUMP", 10.0 * u, Face::MonoBold) + 11.0 * u;
        let lw = led_w(&home.text, d.stage, false, u);
        let rx = r.x + r.w - 10.0 * u - jw;
        kbd_chip(canvas, &mut home.text, rx, r.y + r.h * 0.5, "JUMP", true, p, u);
        led_meter(canvas, &mut home.text, rx - 8.0 * u - lw, r.y + r.h * 0.5, d.stage, false, p, u);
        let t = home.text.fit(&d.title, 12.5 * u, Face::Bold, rx - 16.0 * u - lw - tx);
        home.text.draw(canvas, (tx, mid(r, 12.5 * u)), &t, 12.5 * u, Face::Bold, p.ink);
        home.hits.push((r, Hit::PaletteJump(pos)));
        drawn += 1;
    }
    for &ci in &cmds {
        if drawn >= rows {
            break;
        }
        let r = Rect::new(list.x, list.y + drawn as f32 * (row_h + 4.0 * u), list.w, row_h);
        boxed(canvas, r, p.bg, p.border);
        let (label, tag) = FORGE_COMMANDS[ci];
        let tw = chip_w(&home.text, tag, u);
        tag_chip(
            canvas,
            &mut home.text,
            r.x + r.w - 10.0 * u - tw,
            r.y + r.h * 0.5,
            tag,
            Chip::Core,
            p,
            u,
        );
        let lf_raw = format!("> {label}");
        let lf = home.text.fit(&lf_raw, 11.0 * u, Face::Mono, r.w - tw - 30.0 * u);
        home.text.draw(
            canvas,
            (r.x + 10.0 * u, mid(r, 11.0 * u)),
            &lf,
            11.0 * u,
            Face::Mono,
            p.ink,
        );
        home.hits.push((r, Hit::PaletteCmd(ci)));
        drawn += 1;
    }
    canvas.pop_clip();
    y += list_h + 10.0 * u;
    if osk {
        draw_osk(home, canvas, Rect::new(ir.x, y, ir.w, osk_h), p, u, phone);
    }
}

/// FORGE-01 styled gamepad / touch on-screen keyboard (shared key layout and key hits).
fn draw_osk(home: &mut Home, canvas: &mut Canvas<'_>, area: Rect, p: &Pal, u: f32, phone: bool) {
    boxed(canvas, area, p.bg, p.border);
    canvas.push_region(UiRegionKind::Osk, "osk", "On-Screen Keyboard", area);
    let hs = 9.5 * u;
    home.text.draw(
        canvas,
        (area.x + 8.0 * u, area.y + 16.0 * u),
        "GAMEPAD / TOUCH ON-SCREEN KEYBOARD",
        hs,
        Face::Mono,
        p.muted,
    );
    let hint = "A TYPE \u{b7} X DEL \u{b7} START APPLY";
    if !phone {
        let hw = home.text.width(hint, hs, Face::Mono);
        home.text.draw(
            canvas,
            (area.x + area.w - 8.0 * u - hw, area.y + 16.0 * u),
            hint,
            hs,
            Face::Mono,
            p.muted,
        );
    }
    let keys = crate::home::keyboard();
    let top = area.y + 26.0 * u;
    let step = (area.h - 30.0 * u) / 4.0;
    let key_h = step - 4.0 * u;
    let unit = (area.w - 16.0 * u) / 13.0;
    let (chosen_row, chosen_unit) = home.search.keys.unwrap_or((usize::MAX, 0));
    let chosen_at =
        if chosen_row < keys.len() { Home::key_at(chosen_row, chosen_unit).0 } else { usize::MAX };
    for (row, line) in keys.iter().enumerate() {
        let y = top + row as f32 * step;
        let mut start = 0;
        for (at, &(key, span)) in line.iter().enumerate() {
            let r = Rect::new(
                area.x + 8.0 * u + start as f32 * unit + 2.0 * u,
                y,
                span as f32 * unit - 4.0 * u,
                key_h,
            );
            let chosen = row == chosen_row && at == chosen_at;
            let done = matches!(key, crate::home::Key::Done);
            let (bg, bd, fg) = if chosen {
                (p.accent, p.accent, p.on_accent)
            } else if done {
                (p.s2, p.accent, p.accent)
            } else {
                (p.s2, p.border_hi, p.ink)
            };
            boxed(canvas, r, bg, bd);
            canvas.fill(Rect::new(r.x, r.y + r.h - 2.0 * u, r.w, 2.0 * u), bd);
            let label = match key {
                crate::home::Key::Char(c) => c.to_string(),
                crate::home::Key::Space => "SPACE".into(),
                crate::home::Key::Delete => "BKSP".into(),
                crate::home::Key::Done => "APPLY".into(),
            };
            let sz = 11.0 * u;
            home.text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, mid(r, sz)),
                &label,
                sz,
                Face::MonoBold,
                fg,
            );
            home.hits.push((r, Hit::Key(row, start)));
            start += span;
        }
    }
}

trait OskToggle {
    fn min_osk(self) -> Hit;
}

impl OskToggle for Hit {
    /// The palette's `OSK` chip opens the on-screen keyboard (same as pressing the search box
    /// with touch), expressed as the shared [`Hit::Hint`] for the `Y` button.
    fn min_osk(self) -> Hit {
        Hit::Hint(2)
    }
}

// ---------------------------------------------------------------------------------------------
// Phones and small touch screens
// ---------------------------------------------------------------------------------------------

/// FORGE-01 handheld layout: compact header with the command bar on its own row, the cartridge
/// tab rail, a thumb-scannable list docked over the Telemetry and Art Bay, and the prompt bar.
pub fn draw_mobile(home: &mut Home, canvas: &mut Canvas<'_>, fm: FrameMetrics) {
    let u = fm.u;
    home.last_u = u;
    let size = fm.size;
    let safe = fm.safe;
    let theme = home.theme;
    let p = Pal::of(&theme);
    crate::style::draw_backdrop(
        canvas,
        Rect::new(0.0, 0.0, size.0, size.1),
        &theme,
        u,
        None,
        p.accent,
    );
    home.hits.clear();
    home.forge_nav =
        ForgeNav { header_rows: if fm.portrait { 2 } else { 1 }, ..ForgeNav::default() };
    home.mobile_carousel_rect = Rect::new(0.0, 0.0, 0.0, 0.0);

    // Status band above the safe area keeps the header surface continuous under the notch.
    canvas.fill(Rect::new(0.0, 0.0, size.0, safe.y), p.s1);
    let head_h = if fm.portrait { 44.0 * u + 46.0 * u } else { 48.0 * u };
    let head = Rect::new(0.0, safe.y, size.0, head_h);
    draw_mobile_header(home, canvas, head, safe, &p, u, fm.portrait);
    let rail_h = 44.0 * u;
    let rail = Rect::new(safe.x, head.y + head.h, safe.w, rail_h);
    canvas.fill(Rect::new(0.0, rail.y, size.0, rail.h), p.s1);
    draw_sys_rail(home, canvas, rail, &p, u, true);
    home.mobile_tab_strip = rail;
    let foot_h = 44.0 * u;
    let foot = Rect::new(0.0, safe.y + safe.h - foot_h, size.0, foot_h);
    let work = Rect::new(safe.x, rail.y + rail.h, safe.w, (foot.y - rail.y - rail.h).max(80.0 * u));
    canvas.push_region(UiRegionKind::Library, "workspace", "Adaptive Matrix Workspace", work);
    let mut work_area = work;
    draw_scrape_banner(home, canvas, &mut work_area, &p, u);
    if home.library.games.is_empty() {
        home.draw_empty(canvas, work_area, u);
    } else {
        match home.layout {
            Layout::Showcase => draw_hero(home, canvas, work_area, &p, u, true),
            Layout::Tiles => draw_wall(home, canvas, work_area, &p, u, true),
            _ if fm.portrait => draw_mobile_split(home, canvas, work_area, &p, u),
            _ => draw_mobile_landscape_split(home, canvas, work_area, &p, u),
        }
    }
    // The bar's surface continues under the gesture pill and masks any bottom-clipped scroll row.
    canvas.fill(Rect::new(0.0, foot.y, size.0, size.1 - foot.y), p.s1);
    draw_touch_footer(home, canvas, Rect::new(safe.x, foot.y, safe.w, foot_h), &p, u);
    if home.search.open || home.search.keys.is_some() {
        draw_palette(home, canvas, safe, &p, u, true);
    }
    draw_toast(home, canvas, Rect::new(safe.x, safe.y, safe.w, foot.y - safe.y), &p, u);
    crate::live_rooms::draw_strip(home, canvas, u);
    // Shared modals (Start menu, versions, context menu, edit, quit) on top.
    super::draw_overlays(home, canvas, safe, u);
}

fn format_epoch_day(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    // Howard Hinnant's civil_from_days algorithm (UTC YYYY-MM-DD).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn draw_mobile_header(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    head: Rect,
    safe: Rect,
    p: &Pal,
    u: f32,
    portrait: bool,
) {
    canvas.fill(head, p.s1);
    canvas.fill(Rect::new(head.x, head.y + head.h - 1.0, head.w, 1.0), p.border);
    canvas.push_region(UiRegionKind::TopBar, "header", "Telemetry Header", head);
    let row1 = Rect::new(safe.x, head.y, safe.w, if portrait { 44.0 * u } else { head.h });
    let mark = Rect::new(row1.x + 10.0 * u, row1.y + (row1.h - 28.0 * u) * 0.5, 28.0 * u, 28.0 * u);
    brand_mark(home, canvas, mark, p, u);
    let tx = mark.x + mark.w + 8.0 * u;
    let nw =
        home.text.draw(canvas, (tx, mid(row1, 14.0 * u)), "EMUFORGE", 14.0 * u, Face::Bold, p.ink);
    let badge = Rect::new(
        tx + nw + 6.0 * u,
        row1.y + (row1.h - 15.0 * u) * 0.5,
        home.text.width("FORGE-01", 9.5 * u, Face::MonoBold) + 10.0 * u,
        15.0 * u,
    );
    canvas.fill(badge, p.accent);
    home.text.draw_centred(
        canvas,
        (badge.x + badge.w * 0.5, mid(badge, 9.5 * u)),
        "FORGE-01",
        9.5 * u,
        Face::MonoBold,
        p.on_accent,
    );
    // Right side of row 1: START MENU and Settings (44dp targets).
    let bs = 40.0 * u;
    let by = row1.y + (row1.h - bs) * 0.5;
    let mut right = row1.x + row1.w - 8.0 * u;
    if !home.picker_hides(Hit::Settings) {
        let gear = Rect::new(right - bs, by, bs, bs);
        hdr_btn(canvas, &mut home.text, gear, "", false, home.focus == FocusZone::TopBar(2), p, u);
        home.text.draw_centred(
            canvas,
            (gear.x + gear.w * 0.5, mid(gear, 16.0 * u)),
            ui::GEAR,
            16.0 * u,
            Face::Icons,
            p.ink,
        );
        home.hits.push((gear, Hit::Settings));
        right = gear.x - 6.0 * u;
    }
    if !home.picker_hides(Hit::StartMenu) {
        let mw = home.text.width("MENU", 11.0 * u, Face::MonoBold) + 24.0 * u;
        let menu = Rect::new(right - mw, by, mw, bs);
        hdr_btn(canvas, &mut home.text, menu, "", false, home.focus == FocusZone::TopBar(3), p, u);
        let at = (menu.x + mw * 0.5, mid(menu, 11.0 * u));
        home.text.draw_centred(canvas, at, "MENU", 11.0 * u, Face::MonoBold, p.ink);
        home.hits.push((menu, Hit::StartMenu));
        right = menu.x - 6.0 * u;
    }
    right = crate::live_rooms::draw_light(home, canvas, right, by + bs * 0.5, bs, u);
    // View switch: icons only (>= 38dp touch targets).
    let seg = 38.0 * u;
    let (sw, cmd) = if portrait {
        let row2 = Rect::new(safe.x, head.y + 44.0 * u, safe.w, 46.0 * u);
        let sw = Rect::new(
            row2.x + row2.w - 8.0 * u - seg * 4.0 - 4.0 * u,
            row2.y + 2.0 * u,
            seg * 4.0 + 4.0 * u,
            42.0 * u,
        );
        let cmd = Rect::new(row2.x + 8.0 * u, row2.y + 2.0 * u, sw.x - row2.x - 16.0 * u, 42.0 * u);
        (sw, cmd)
    } else {
        let sw =
            Rect::new(right - seg * 4.0 - 4.0 * u, by - 1.0 * u, seg * 4.0 + 4.0 * u, 42.0 * u);
        let left = badge.x + badge.w + 14.0 * u;
        let cmd = Rect::new(left, by, (sw.x - 10.0 * u - left).clamp(0.0, 440.0 * u), bs);
        (sw, cmd)
    };
    boxed(canvas, sw, p.bg, p.border);
    for (i, layout) in VIEWS.into_iter().enumerate() {
        let sr = Rect::new(sw.x + 2.0 * u + i as f32 * seg, sw.y + 2.0 * u, seg, sw.h - 4.0 * u);
        let active =
            home.layout == layout || (layout == Layout::List && home.layout == Layout::Compact);
        if active {
            canvas.fill(sr, p.accent);
        }
        let gs = 14.0 * u;
        view_glyph(
            canvas,
            sr.x + (sr.w - gs) * 0.5,
            sr.y + (sr.h - gs) * 0.5,
            gs,
            layout,
            if active { p.on_accent } else { p.dim },
        );
        home.hits.push((sr, Hit::SetLayout(layout)));
    }
    if home.focus == FocusZone::TopBar(1) {
        focus_ring(canvas, sw, p.accent, u);
    }
    if cmd.w >= 120.0 * u {
        draw_cmd_trigger(home, canvas, cmd, p, u);
    }
}

/// Portrait phone: list on top, Telemetry and Art Bay docked underneath.
fn draw_mobile_split(home: &mut Home, canvas: &mut Canvas<'_>, work: Rect, p: &Pal, u: f32) {
    let fh = draw_filter_strip(home, canvas, work, p, u, true);
    let body = Rect::new(work.x, work.y + fh, work.w, work.h - fh);
    if home.visible().is_empty() {
        draw_no_match(home, canvas, body, p, u);
        return;
    }
    let bay_h = (body.h * 0.5).clamp(200.0 * u, 330.0 * u);
    let list = Rect::new(body.x, body.y, body.w, body.h - bay_h);
    draw_game_rows(home, canvas, list, p, u, true);
    let bay = Rect::new(body.x, body.y + body.h - bay_h, body.w, bay_h);
    draw_bay(home, canvas, bay, p, u, true);
    home.forge_nav.details_below = true;
}

/// Landscape phone: list beside a narrow bay, like the desktop deck.
fn draw_mobile_landscape_split(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    work: Rect,
    p: &Pal,
    u: f32,
) {
    let bay_w = (work.w * 0.42).clamp(300.0 * u, 420.0 * u);
    let pane = Rect::new(work.x, work.y, work.w - bay_w, work.h);
    let fh = draw_filter_strip(home, canvas, pane, p, u, true);
    let rows = Rect::new(pane.x, pane.y + fh, pane.w, pane.h - fh);
    let bay = Rect::new(pane.x + pane.w, work.y, bay_w, work.h);
    canvas.fill(Rect::new(bay.x - 1.0, bay.y, 1.0, bay.h), p.border);
    if home.visible().is_empty() {
        draw_no_match(home, canvas, rows, p, u);
        draw_bay_empty(home, canvas, bay, p, u);
        return;
    }
    draw_game_rows(home, canvas, rows, p, u, true);
    draw_bay(home, canvas, bay, p, u, false);
}
