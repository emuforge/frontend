//! **Renderer for Dual-Mode Controller Setup & Hotkeys UI**.
//!
//! Draws:
//! - [`ControlUiMode::Gui`]: Large interactive console controller rendering where players click
//!   directly on physical buttons/sticks/triggers to rebind them, plus accurate circular analog
//!   stick gauges (deadzone + outer range + live dot) and analog trigger pressure bars.
//! - [`ControlUiMode::Gamepad`]: Lichii-inspired 3-column spatial button blocks arranged beside
//!   the live-highlighting console controller diagram for smooth couch gamepad navigation.
//! - Guided "Map All Buttons" wizard banner + glowing target ring in both modes.
//! - RetroArch-parity Hotkeys & Combos editor (`hotkeys.txt`).

use std::collections::HashMap;
use std::time::Instant;

use forge_app::hotkeys::HotkeyAction;
use forge_app::shell::PadSnapshot;

use crate::SYSTEMS;
use crate::controllers::{
    Capture, ControlGroup, ControlScope, ControlUiMode, ControllerEditor, ControllerSpec,
    StickGate, StickSpec, TriggerSpec, pretty_key, pretty_pad,
};
use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::icons::ui;
use crate::settings::PortConfig;
use crate::setup::ControllerTab;
use crate::theme::Theme;

const LIVE_OK: Rgba = Rgba::hex(0x34c759);
const LIVE_WARN: Rgba = Rgba::hex(0xd99b26);
const NEON_PRESS: Rgba = Rgba::hex(0x00ff9c);
const NEON_TARGET: Rgba = Rgba::hex(0x00e5ff);
const NEON_FOCUS: Rgba = Rgba::hex(0x38bdf8);

/// Click targets emitted by the controller & hotkeys renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtrlHit {
    /// Switch between Player 1..4 and Hotkeys tab.
    Tab(ControllerTab),
    /// Switch between Desktop GUI Mode and Controller Navigation Mode.
    Mode(ControlUiMode),
    /// Launch Guided "Map All Buttons" wizard.
    StartWizard,
    /// Cancel active input capture / wizard.
    CancelCapture,
    /// Switch scope between Global Override and a specific console.
    Scope(ControlScope),
    /// Toggle showing all installed consoles vs only consoles with games in library.
    ToggleAllSystems,
    /// Click a hotspot directly on the controller (left click binds, right click resets).
    Hotspot(usize),
    /// Toggle port connected.
    PortConnected(usize),
    /// Cycle physical input device on port.
    PortDevice(usize, isize),
    /// Adjust deadzone (`which=0`), range (`which=1`), or trigger threshold (`which=2`).
    Tuning(u8, i8),
    /// Reset active console / port defaults.
    ResetDefaults,
    /// Restore all gamepad ports, hotkeys, and active console bindings to defaults (asks confirm).
    RestoreAllGamepadDefaults,
    /// Hotkey top setting rows (`0..=4`).
    HotkeyMeta(usize, isize),
    /// Capture Hotkey Enable button from gamepad.
    CaptureHotkeyEnable,
    /// Capture gamepad chord button for `HotkeyAction`.
    CaptureHotkeyPad(HotkeyAction),
    /// Capture keyboard key for `HotkeyAction`.
    CaptureHotkeyKey(HotkeyAction),
    /// Reset all hotkeys to defaults.
    ResetHotkeys,
}

/// Cached decoded PNG / rasterized SVG images for controller diagrams.
#[derive(Default)]
pub struct ControllerArt {
    cache: HashMap<&'static str, Image>,
}

/// Rasterizes a `forge-c` 400x260 controller SVG into an 800x520 straight-RGBA [`Image`].
pub fn rasterize_svg(svg: &[u8], width: u32, height: u32) -> Option<Image> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg, &opt).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    let size = tree.size();
    let sx = width as f32 / size.width().max(1.0);
    let sy = height as f32 / size.height().max(1.0);
    let transform = resvg::tiny_skia::Transform::from_scale(sx, sy);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    // Convert tiny-skia premultiplied RGBA8888 to straight RGBA for Canvas::image.
    let mut rgba = pixmap.take();
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = u16::from(px[3]);
        if a > 0 && a < 255 {
            px[0] = ((u16::from(px[0]) * 255 + a / 2) / a).min(255) as u8;
            px[1] = ((u16::from(px[1]) * 255 + a / 2) / a).min(255) as u8;
            px[2] = ((u16::from(px[2]) * 255 + a / 2) / a).min(255) as u8;
        }
    }
    Some(Image::new(rgba, (width, height)))
}

impl ControllerArt {
    /// Returns the decoded/rasterized [`Image`] for `spec`, caching it on first use.
    pub fn get(&mut self, spec: &ControllerSpec) -> Option<&Image> {
        if !self.cache.contains_key(spec.key) {
            let img = spec
                .svg
                .and_then(|svg| rasterize_svg(svg, 800, 520))
                .or_else(|| (!spec.png.is_empty()).then(|| Image::png(spec.png)).flatten());
            if let Some(img) = img {
                self.cache.insert(spec.key, img);
            }
        }
        self.cache.get(spec.key)
    }

    /// Clears cached controller renders (e.g. after hot-swapping a core).
    pub fn clear(&mut self) {
        self.cache.clear();
    }
}

/// Draws a scoped single-console Controller Setup directly inside the in-game pause menu.
#[allow(clippy::too_many_arguments)]
pub fn draw_scoped(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    live_pads: &[PadSnapshot],
    editor: &ControllerEditor,
    art: &mut ControllerArt,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    let mut y = area.y;
    let bar_h = 34.0 * u;

    // Header strip: Controller title + Mode toggle + Map All Buttons + Defaults
    let spec = editor.spec();
    text.draw(
        canvas,
        (area.x + 4.0 * u, y + bar_h * 0.65),
        spec.title,
        15.0 * u,
        Face::Bold,
        c.text,
    );

    let mut rx = area.x + area.w;

    // Restore Defaults button on right
    let rst_w = 128.0 * u;
    let rst_r = Rect::new(rx - rst_w, y, rst_w, bar_h);
    canvas.rounded(rst_r, 7.0 * u, c.raised);
    text.draw_centred(
        canvas,
        (rst_r.x + rst_r.w / 2.0, rst_r.y + rst_r.h * 0.65),
        "Restore Defaults",
        12.5 * u,
        Face::Bold,
        c.text,
    );
    hits.push((rst_r, CtrlHit::ResetDefaults));
    rx = rst_r.x - 8.0 * u;

    // Map All Buttons CTA
    let wiz_lbl = "Map All Buttons";
    let wiz_w = text.width(wiz_lbl, 13.0 * u, Face::Bold) + 34.0 * u;
    let wiz_r = Rect::new(rx - wiz_w, y, wiz_w, bar_h);
    let wiz_on = matches!(editor.capture, Some(Capture::Wizard(_)));
    canvas.rounded(wiz_r, 8.0 * u, if wiz_on { LIVE_OK } else { c.accent });
    let wiz_fg = if wiz_on { Rgba::hex(0x0b1017) } else { c.on_accent };
    let iw = text.draw(
        canvas,
        (wiz_r.x + 10.0 * u, wiz_r.y + wiz_r.h * 0.65),
        ui::SPARKLE,
        14.0 * u,
        Face::Icons,
        wiz_fg,
    );
    text.draw(
        canvas,
        (wiz_r.x + 10.0 * u + iw + 5.0 * u, wiz_r.y + wiz_r.h * 0.65),
        wiz_lbl,
        13.0 * u,
        Face::Bold,
        wiz_fg,
    );
    hits.push((wiz_r, CtrlHit::StartWizard));
    rx = wiz_r.x - 8.0 * u;

    // GUI / Pad Mode Toggle
    for (mode, label) in [(ControlUiMode::Gamepad, "Pad"), (ControlUiMode::Gui, "GUI")] {
        let mw = text.width(label, 12.5 * u, Face::Bold) + 20.0 * u;
        let mr = Rect::new(rx - mw, y, mw, bar_h);
        let on = editor.mode == mode;
        canvas.rounded(mr, 7.0 * u, if on { c.high } else { c.panel });
        if on {
            canvas.outline(mr, 7.0 * u, 1.5 * u, c.accent);
        }
        text.draw_centred(
            canvas,
            (mr.x + mr.w / 2.0, mr.y + mr.h * 0.65),
            label,
            12.5 * u,
            Face::Bold,
            if on { c.text } else { c.dim },
        );
        hits.push((mr, CtrlHit::Mode(mode)));
        rx = mr.x - 4.0 * u;
    }

    y += bar_h + 8.0 * u;

    // Capture / Status banner if present
    let now = Instant::now();
    let analog_prog = editor.analog.progress(now);
    let wait_center = editor.analog.waiting_for_center();
    if let Some(note) = &editor.note {
        let nh = 30.0 * u;
        let nr = Rect::new(area.x, y, area.w, nh);
        let capturing = editor.capture.is_some();
        let (bg, border, txt_col, banner_txt) = if capturing && let Some(prog) = analog_prog {
            let pct = (prog.progress * 100.0).round() as u8;
            let msg =
                format!("Holding {}... ({pct}%) - keep steady to lock", pretty_pad(prog.token));
            (c.accent.alpha(30), NEON_PRESS, c.text, msg)
        } else if capturing && let Some(stick_name) = wait_center {
            let msg = format!("Release {stick_name} to center...  |  {note}");
            (LIVE_WARN.alpha(40), LIVE_WARN, LIVE_WARN, msg)
        } else if capturing {
            (c.accent.alpha(42), c.accent, c.accent, note.clone())
        } else {
            (c.raised, c.raised, c.text, note.clone())
        };
        canvas.rounded(nr, 7.0 * u, bg);
        if capturing && let Some(prog) = analog_prog {
            let max_w = (nr.w - 84.0 * u).max(1.0);
            let fill_w = (max_w * prog.progress).max(6.0 * u);
            canvas.rounded(Rect::new(nr.x, nr.y, fill_w, nr.h), 7.0 * u, NEON_PRESS.alpha(95));
        }
        if capturing {
            canvas.outline(nr, 7.0 * u, 1.5 * u, border);
        }
        let fit = text.fit(
            &banner_txt,
            13.0 * u,
            Face::Bold,
            nr.w - (if capturing { 96.0 } else { 20.0 }) * u,
        );
        text.draw(
            canvas,
            (nr.x + 12.0 * u, nr.y + nr.h * 0.67),
            &fit,
            13.0 * u,
            Face::Bold,
            txt_col,
        );
        if capturing {
            let cancel = Rect::new(nr.x + nr.w - 76.0 * u, nr.y + 4.0 * u, 68.0 * u, nh - 8.0 * u);
            canvas.rounded(cancel, 5.0 * u, c.panel);
            text.draw_centred(
                canvas,
                (cancel.x + cancel.w / 2.0, cancel.y + cancel.h * 0.68),
                "Cancel",
                12.0 * u,
                Face::Bold,
                c.text,
            );
            hits.push((cancel, CtrlHit::CancelCapture));
        }
        y += nh + 8.0 * u;
    }

    let port = PortConfig::for_port(0);
    let live_pad = live_pads.first();
    let body = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(160.0 * u));
    match editor.mode {
        ControlUiMode::Gui => {
            draw_gui_mode(canvas, text, theme, u, body, &port, live_pad, editor, art, hits);
        }
        ControlUiMode::Gamepad => {
            draw_gamepad_mode(
                canvas, text, theme, u, body, &port, live_pad, editor, art, false, hits,
            );
        }
    }
}

/// Draws the entire Controllers & Hotkeys right-hand pane inside Settings.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    tab: ControllerTab,
    ports: &[PortConfig; 4],
    live_pads: &[PadSnapshot],
    editor: &ControllerEditor,
    art: &mut ControllerArt,
    sidebar_focus: bool,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    let mut y = area.y;

    // --- Row 1: Port Tabs + Mode Switcher + Map All Buttons CTA ---
    let tab_h = 34.0 * u;
    let mut tx = area.x;
    for t in ControllerTab::ALL {
        let lbl = match t {
            ControllerTab::Port(i) => format!("P{}", i + 1),
            ControllerTab::Hotkeys => "Hotkeys & Combos".into(),
        };
        let active = tab == t;
        let tw = text.width(&lbl, 13.5 * u, Face::Bold) + 22.0 * u;
        let r = Rect::new(tx, y, tw, tab_h);
        canvas.rounded(r, 8.0 * u, if active { c.accent } else { c.raised });
        let fg = if active { c.on_accent } else { c.text };
        text.draw_centred(
            canvas,
            (r.x + r.w / 2.0, r.y + r.h * 0.65),
            &lbl,
            13.5 * u,
            Face::Bold,
            fg,
        );
        hits.push((r, CtrlHit::Tab(t)));
        tx += tw + 6.0 * u;
    }

    if matches!(tab, ControllerTab::Port(_)) {
        // Right-aligned: Map All Buttons + Mode Toggle (GUI / Pad)
        let mut rx = area.x + area.w;
        let wiz_lbl = "Map All Buttons";
        let wiz_w = text.width(wiz_lbl, 13.0 * u, Face::Bold) + 34.0 * u;
        let wiz_r = Rect::new(rx - wiz_w, y, wiz_w, tab_h);
        let wiz_on = matches!(editor.capture, Some(Capture::Wizard(_)));
        canvas.rounded(wiz_r, 8.0 * u, if wiz_on { LIVE_OK } else { c.accent });
        let wiz_fg = if wiz_on { Rgba::hex(0x0b1017) } else { c.on_accent };
        let iw = text.draw(
            canvas,
            (wiz_r.x + 10.0 * u, wiz_r.y + wiz_r.h * 0.65),
            ui::SPARKLE,
            14.0 * u,
            Face::Icons,
            wiz_fg,
        );
        text.draw(
            canvas,
            (wiz_r.x + 10.0 * u + iw + 5.0 * u, wiz_r.y + wiz_r.h * 0.65),
            wiz_lbl,
            13.0 * u,
            Face::Bold,
            wiz_fg,
        );
        hits.push((wiz_r, CtrlHit::StartWizard));
        rx = wiz_r.x - 8.0 * u;

        for (mode, label) in [(ControlUiMode::Gamepad, "Pad"), (ControlUiMode::Gui, "GUI")] {
            let mw = text.width(label, 12.5 * u, Face::Bold) + 20.0 * u;
            let mr = Rect::new(rx - mw, y, mw, tab_h);
            let on = editor.mode == mode;
            canvas.rounded(mr, 7.0 * u, if on { c.high } else { c.panel });
            if on {
                canvas.outline(mr, 7.0 * u, 1.5 * u, c.accent);
            }
            text.draw_centred(
                canvas,
                (mr.x + mr.w / 2.0, mr.y + mr.h * 0.65),
                label,
                12.5 * u,
                Face::Bold,
                if on { c.text } else { c.dim },
            );
            hits.push((mr, CtrlHit::Mode(mode)));
            rx = mr.x - 4.0 * u;
        }
    }
    y += tab_h + 10.0 * u;

    // Hotkeys & Combos Tab
    if tab == ControllerTab::Hotkeys {
        let rest = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(120.0 * u));
        draw_hotkeys_tab(canvas, text, theme, u, rest, editor, sidebar_focus, hits);
        return;
    }

    let port_idx = match tab {
        ControllerTab::Port(i) => i.min(3),
        ControllerTab::Hotkeys => 0,
    };
    let port = &ports[port_idx];
    let live_pad = live_pads.get(port_idx).or_else(|| live_pads.first());

    // --- Row 2: Console Scope Strip (Global Override + Consoles With Games) ---
    let scope_h = 30.0 * u;
    let mut sx = area.x;
    let pad_mode = editor.mode == ControlUiMode::Gamepad;
    if pad_mode {
        let lb_w = 30.0 * u;
        let lb_r = Rect::new(sx, y + 3.0 * u, lb_w, scope_h - 6.0 * u);
        canvas.rounded(lb_r, 5.0 * u, c.panel);
        canvas.outline(lb_r, 5.0 * u, 1.0, c.high);
        text.draw_centred(
            canvas,
            (lb_r.x + lb_w / 2.0, lb_r.y + lb_r.h * 0.68),
            "LB",
            11.0 * u,
            Face::Bold,
            c.dim,
        );
        sx += lb_w + 6.0 * u;
    }
    let scope_limit = area.x + area.w - if pad_mode { 128.0 * u } else { 92.0 * u };
    for sc in editor.visible_scopes() {
        let lbl = match sc {
            ControlScope::Global => "Global Override".to_owned(),
            ControlScope::System(s) => SYSTEMS[s].label.to_owned(),
        };
        let sw = text.width(&lbl, 12.5 * u, Face::Bold) + 20.0 * u;
        if sx + sw > scope_limit {
            break;
        }
        let r = Rect::new(sx, y, sw, scope_h);
        let active = editor.scope == sc;
        let bg = if active {
            match sc {
                ControlScope::Global => c.accent,
                ControlScope::System(s) => c.system(s),
            }
        } else {
            c.raised
        };
        canvas.rounded(r, 7.0 * u, bg);
        let fg = if active { Rgba::hex(0xffffff) } else { c.text };
        text.draw_centred(
            canvas,
            (r.x + r.w / 2.0, r.y + r.h * 0.66),
            &lbl,
            12.5 * u,
            Face::Bold,
            fg,
        );
        hits.push((r, CtrlHit::Scope(sc)));
        sx += sw + 6.0 * u;
    }
    if pad_mode {
        let rb_w = 30.0 * u;
        let rb_r = Rect::new(sx, y + 3.0 * u, rb_w, scope_h - 6.0 * u);
        canvas.rounded(rb_r, 5.0 * u, c.panel);
        canvas.outline(rb_r, 5.0 * u, 1.0, c.high);
        text.draw_centred(
            canvas,
            (rb_r.x + rb_w / 2.0, rb_r.y + rb_r.h * 0.68),
            "RB",
            11.0 * u,
            Face::Bold,
            c.dim,
        );
    }
    if !editor.owned_systems.is_empty() && editor.owned_systems.len() < SYSTEMS.len() {
        let all_lbl = if editor.show_all_systems { "Owned" } else { "+ All" };
        let aw = text.width(all_lbl, 12.0 * u, Face::Bold) + 16.0 * u;
        let ar = Rect::new(area.x + area.w - aw, y, aw, scope_h);
        canvas.rounded(ar, 7.0 * u, c.panel);
        canvas.outline(ar, 7.0 * u, 1.0, c.high);
        text.draw_centred(
            canvas,
            (ar.x + ar.w / 2.0, ar.y + ar.h * 0.66),
            all_lbl,
            12.0 * u,
            Face::Bold,
            c.dim,
        );
        hits.push((ar, CtrlHit::ToggleAllSystems));
    }
    y += scope_h + 8.0 * u;

    // --- Row 3: Compact Port Control Bar (Connected, Input Device, Reset) ---
    let bar_h = 34.0 * u;
    let bar = Rect::new(area.x, y, area.w, bar_h);
    canvas.rounded(bar, 8.0 * u, c.panel);
    let mut bx = bar.x + 10.0 * u;
    let by = bar.y + bar.h * 0.65;

    // Connected pill
    let conn_lbl = if port.connected { "Connected" } else { "Disconnected" };
    let cw = text.width(conn_lbl, 12.5 * u, Face::Bold) + 22.0 * u;
    let cr = Rect::new(bx, bar.y + 4.0 * u, cw, bar.h - 8.0 * u);
    canvas.rounded(cr, 6.0 * u, if port.connected { LIVE_OK.alpha(55) } else { c.raised });
    text.draw_centred(
        canvas,
        (cr.x + cr.w / 2.0, by),
        conn_lbl,
        12.5 * u,
        Face::Bold,
        if port.connected { LIVE_OK } else { c.dim },
    );
    hits.push((cr, CtrlHit::PortConnected(port_idx)));
    bx += cw + 12.0 * u;

    // Device selector
    let dev_lbl = format!("Device: {}", port.device);
    let dev_fit = text.fit(&dev_lbl, 12.5 * u, Face::Regular, 210.0 * u);
    let dw = text.width(&dev_fit, 12.5 * u, Face::Regular) + 20.0 * u;
    let dr = Rect::new(bx, bar.y + 4.0 * u, dw, bar.h - 8.0 * u);
    canvas.rounded(dr, 6.0 * u, c.raised);
    text.draw_centred(canvas, (dr.x + dr.w / 2.0, by), &dev_fit, 12.5 * u, Face::Regular, c.text);
    hits.push((dr, CtrlHit::PortDevice(port_idx, 1)));
    bx += dw + 12.0 * u;

    // Live hardware status + gamepad nav lock badge
    let hw_txt = match (live_pad, editor.mode) {
        (Some(p), ControlUiMode::Gui) => format!("Live: {}  |  Gamepad locked for testing", p.name),
        (Some(p), ControlUiMode::Gamepad) => format!("Live: {}", p.name),
        (None, ControlUiMode::Gui) => "Gamepad nav locked here so buttons test live".into(),
        (None, ControlUiMode::Gamepad) => "No gamepad detected (keyboard active)".into(),
    };
    let hw_max = (bar.x + bar.w - 110.0 * u - bx).max(40.0 * u);
    let hw_fit = text.fit(&hw_txt, 12.0 * u, Face::Regular, hw_max);
    let hw_col = if live_pad.is_some() { LIVE_OK } else { c.dim };
    text.draw(canvas, (bx, by), &hw_fit, 12.0 * u, Face::Regular, hw_col);

    // Single Restore Controls to Defaults button on far right (opens confirmation dialog)
    let all_w = 136.0 * u;
    let all_r = Rect::new(bar.x + bar.w - all_w - 6.0 * u, bar.y + 4.0 * u, all_w, bar.h - 8.0 * u);
    canvas.rounded(all_r, 6.0 * u, c.danger.alpha(35));
    text.draw_centred(
        canvas,
        (all_r.x + all_r.w / 2.0, by),
        "Restore Defaults",
        12.0 * u,
        Face::Bold,
        c.danger,
    );
    hits.push((all_r, CtrlHit::RestoreAllGamepadDefaults));
    y += bar_h + 8.0 * u;

    // --- Capture / Status Banner ---
    let now = Instant::now();
    let analog_prog = editor.analog.progress(now);
    let wait_center = editor.analog.waiting_for_center();
    if let Some(note) = &editor.note {
        let nh = 30.0 * u;
        let nr = Rect::new(area.x, y, area.w, nh);
        let capturing = editor.capture.is_some();
        let (bg, border, txt_col, banner_txt) = if capturing && let Some(prog) = analog_prog {
            let pct = (prog.progress * 100.0).round() as u8;
            let msg =
                format!("Holding {}... ({pct}%) - keep steady to lock", pretty_pad(prog.token));
            (c.accent.alpha(30), NEON_PRESS, c.text, msg)
        } else if capturing && let Some(stick_name) = wait_center {
            let msg = format!("Release {stick_name} to center...  |  {note}");
            (LIVE_WARN.alpha(40), LIVE_WARN, LIVE_WARN, msg)
        } else if capturing {
            (c.accent.alpha(42), c.accent, c.accent, note.clone())
        } else {
            (c.raised, c.raised, c.text, note.clone())
        };
        canvas.rounded(nr, 7.0 * u, bg);
        if capturing && let Some(prog) = analog_prog {
            let max_w = (nr.w - 84.0 * u).max(1.0);
            let fill_w = (max_w * prog.progress).max(6.0 * u);
            canvas.rounded(Rect::new(nr.x, nr.y, fill_w, nr.h), 7.0 * u, NEON_PRESS.alpha(95));
        }
        if capturing {
            canvas.outline(nr, 7.0 * u, 1.5 * u, border);
        }
        let fit = text.fit(
            &banner_txt,
            13.0 * u,
            Face::Bold,
            nr.w - (if capturing { 96.0 } else { 20.0 }) * u,
        );
        text.draw(
            canvas,
            (nr.x + 12.0 * u, nr.y + nr.h * 0.67),
            &fit,
            13.0 * u,
            Face::Bold,
            txt_col,
        );
        if capturing {
            let cancel = Rect::new(nr.x + nr.w - 76.0 * u, nr.y + 4.0 * u, 68.0 * u, nh - 8.0 * u);
            canvas.rounded(cancel, 5.0 * u, c.panel);
            text.draw_centred(
                canvas,
                (cancel.x + cancel.w / 2.0, cancel.y + cancel.h * 0.68),
                "Cancel",
                12.0 * u,
                Face::Bold,
                c.text,
            );
            hits.push((cancel, CtrlHit::CancelCapture));
        }
        y += nh + 8.0 * u;
    }

    let body = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(160.0 * u));
    match editor.mode {
        ControlUiMode::Gui => {
            draw_gui_mode(canvas, text, theme, u, body, port, live_pad, editor, art, hits);
        }
        ControlUiMode::Gamepad => {
            draw_gamepad_mode(
                canvas,
                text,
                theme,
                u,
                body,
                port,
                live_pad,
                editor,
                art,
                sidebar_focus,
                hits,
            );
        }
    }
}

/// Desktop GUI Mode: huge clickable controller rendering + live stick/trigger gauges.
#[allow(clippy::too_many_arguments)]
fn draw_gui_mode(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    body: Rect,
    port: &PortConfig,
    live_pad: Option<&PadSnapshot>,
    editor: &ControllerEditor,
    art: &mut ControllerArt,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    let spec = editor.spec();
    let has_gauges = !spec.sticks.is_empty() || !spec.triggers.is_empty();
    let bottom_h = if has_gauges { 132.0 * u } else { 112.0 * u };
    let stage = Rect::new(body.x, body.y, body.w, (body.h - bottom_h - 10.0 * u).max(160.0 * u));

    // Main Interactive Controller Stage
    canvas.rounded(stage, 14.0 * u, c.panel);
    canvas.outline(stage, 14.0 * u, 1.2 * u, c.high);
    let sel_info = spec
        .hotspots
        .get(editor.focused)
        .map(|h| {
            let (p, k) = editor.binding_labels(editor.focused);
            format!("{}   -   {}  (Pad: {}  |  Key: {})", spec.title, h.label, p, k)
        })
        .unwrap_or_else(|| spec.title.to_owned());
    let title_fit = text.fit(&sel_info, 13.5 * u, Face::Bold, stage.w - 230.0 * u);
    text.draw(
        canvas,
        (stage.x + 14.0 * u, stage.y + 22.0 * u),
        &title_fit,
        13.5 * u,
        Face::Bold,
        c.text,
    );
    let hint = "Click any button to bind  |  Right-click resets";
    let hfit = text.fit(hint, 11.5 * u, Face::Regular, 210.0 * u);
    let hw = text.width(&hfit, 11.5 * u, Face::Regular);
    text.draw(
        canvas,
        (stage.x + stage.w - hw - 14.0 * u, stage.y + 22.0 * u),
        &hfit,
        11.5 * u,
        Face::Regular,
        c.dim,
    );

    let pad_area =
        Rect::new(stage.x + 14.0 * u, stage.y + 28.0 * u, stage.w - 28.0 * u, stage.h - 36.0 * u);
    let dz = editor.core_controls.as_ref().map_or(port.deadzone, |cc| cc.deadzone());
    draw_interactive_controller(canvas, theme, u, pad_area, spec, live_pad, dz, editor, art, hits);

    // Bottom Strip: Live Analog Stick / Trigger Gauges OR Compact Clickable Binding Summary
    let foot = Rect::new(body.x, stage.y + stage.h + 10.0 * u, body.w, bottom_h);
    if has_gauges {
        draw_analog_gauges_strip(
            canvas, text, theme, u, foot, port, live_pad, editor, spec, true, hits,
        );
    } else {
        draw_binding_legend_strip(canvas, text, theme, u, foot, live_pad, editor, spec, hits);
    }
}

/// Controller Navigation Mode: Lichii-inspired 3-column spatial cards flanking the live controller.
#[allow(clippy::too_many_arguments)]
fn draw_gamepad_mode(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    body: Rect,
    port: &PortConfig,
    live_pad: Option<&PadSnapshot>,
    editor: &ControllerEditor,
    art: &mut ControllerArt,
    sidebar_focus: bool,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    let spec = editor.spec();
    let legend_h = 26.0 * u;
    let cols_h = (body.h - legend_h - 6.0 * u).max(120.0 * u);
    let gap = 10.0 * u;
    let side_w = (body.w * 0.28).clamp(176.0 * u, 240.0 * u);
    let mid_w = (body.w - side_w * 2.0 - gap * 2.0).max(180.0 * u);
    let left_col = Rect::new(body.x, body.y, side_w, cols_h);
    let mid_col = Rect::new(left_col.x + side_w + gap, body.y, mid_w, cols_h);
    let right_col = Rect::new(mid_col.x + mid_w + gap, body.y, side_w, cols_h);

    // Left column: D-Pad + Left Stick blocks
    draw_group_column(
        canvas,
        text,
        theme,
        u,
        left_col,
        &[ControlGroup::Dpad, ControlGroup::LeftStick],
        spec,
        live_pad,
        editor,
        sidebar_focus,
        hits,
    );

    // Right column: Face Buttons + Right Stick blocks
    draw_group_column(
        canvas,
        text,
        theme,
        u,
        right_col,
        &[ControlGroup::Face, ControlGroup::RightStick],
        spec,
        live_pad,
        editor,
        sidebar_focus,
        hits,
    );

    // Center column: Shoulders/Center strip + Live Controller SVG + Stick Gauges
    let top_strip_h = 84.0 * u;
    let top_card = Rect::new(mid_col.x, mid_col.y, mid_col.w, top_strip_h);
    draw_compact_center_groups(
        canvas,
        text,
        theme,
        u,
        top_card,
        spec,
        live_pad,
        editor,
        sidebar_focus,
        hits,
    );

    let gauge_h =
        if !spec.sticks.is_empty() || !spec.triggers.is_empty() { 112.0 * u } else { 0.0 };
    let diagram_y = top_card.y + top_card.h + 8.0 * u;
    let diagram_h =
        (mid_col.y + mid_col.h - diagram_y - gauge_h - if gauge_h > 0.0 { 8.0 * u } else { 0.0 })
            .max(110.0 * u);
    let diagram_box = Rect::new(mid_col.x, diagram_y, mid_col.w, diagram_h);
    canvas.rounded(diagram_box, 12.0 * u, c.panel);
    let dz = editor.core_controls.as_ref().map_or(port.deadzone, |cc| cc.deadzone());
    draw_interactive_controller(
        canvas,
        theme,
        u,
        diagram_box.inset(8.0 * u),
        spec,
        live_pad,
        dz,
        editor,
        art,
        hits,
    );

    if gauge_h > 0.0 {
        let gbox =
            Rect::new(mid_col.x, diagram_box.y + diagram_box.h + 8.0 * u, mid_col.w, gauge_h);
        draw_analog_gauges_strip(
            canvas,
            text,
            theme,
            u,
            gbox,
            port,
            live_pad,
            editor,
            spec,
            sidebar_focus,
            hits,
        );
    }

    // Bottom Gamepad Controls Prompt Bar
    let leg = Rect::new(body.x, body.y + cols_h + 6.0 * u, body.w, legend_h);
    canvas.rounded(leg, 7.0 * u, c.panel);
    let legend = "D-Pad: Move   |   A: Bind   |   Y: Map All   |   X: Reset   |   LB/RB: Console   |   LT/RT: Port/Hotkeys   |   B: Sidebar";
    let fit = text.fit(legend, 11.5 * u, Face::Bold, leg.w - 16.0 * u);
    text.draw_centred(
        canvas,
        (leg.x + leg.w / 2.0, leg.y + leg.h * 0.67),
        &fit,
        11.5 * u,
        Face::Bold,
        c.dim,
    );
}

/// Draws a multi-layered neon bloom around a button or stick hotspot (zero overlaid text).
fn draw_neon_glow(
    canvas: &mut Canvas<'_>,
    center: (f32, f32),
    rad: f32,
    u: f32,
    color: Rgba,
    strong: bool,
) {
    if strong {
        canvas.circle(center, rad * 1.65, color.alpha(32));
        canvas.circle(center, rad * 1.35, color.alpha(65));
        canvas.circle(center, rad * 1.05, color.alpha(95));
        canvas.ring(center, rad * 1.28, 3.0 * u, color);
        canvas.ring(center, rad * 1.02, 1.5 * u, Rgba::hex(0xffffff).alpha(210));
    } else {
        canvas.circle(center, rad * 1.38, color.alpha(34));
        canvas.ring(center, rad * 1.18, 2.2 * u, color.alpha(230));
    }
}

/// Draws the scaled console controller PNG with pure neon glow highlights and clickable hitboxes.
#[allow(clippy::too_many_arguments)]
fn draw_interactive_controller(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    u: f32,
    area: Rect,
    spec: &ControllerSpec,
    live_pad: Option<&PadSnapshot>,
    deadzone_pct: u8,
    editor: &ControllerEditor,
    art: &mut ControllerArt,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    let aspect = 400.0_f32 / 260.0_f32;
    let (w, h) = if area.w / area.h.max(1.0) > aspect {
        (area.h * aspect, area.h)
    } else {
        (area.w, area.w / aspect)
    };
    let img_rect = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
    if let Some(img) = art.get(spec) {
        canvas.image(img_rect, img, 1.0);
    }

    // Live deflected stick dots directly on the controller art (respects deadzone with a
    // generous 22% floor so normal off-center resting stick drift never stays glowing green).
    let stick_glow_dz = (f32::from(deadzone_pct) / 100.0).max(0.22);
    if let Some(pad) = live_pad {
        for stick in spec.sticks {
            let (sx, sy) = if stick.stick_idx == 0 {
                (pad.sticks[0], pad.sticks[1])
            } else {
                (pad.sticks[2], pad.sticks[3])
            };
            let cx = img_rect.x + stick.x * img_rect.w;
            let cy = img_rect.y + stick.y * img_rect.h;
            let max_r = stick.r * img_rect.w * 0.72;
            let dx = (sx * max_r).clamp(-max_r, max_r);
            let dy = (-sy * max_r).clamp(-max_r, max_r);
            let moved = sx.hypot(sy) > stick_glow_dz;
            if moved {
                draw_neon_glow(canvas, (cx + dx, cy + dy), 7.0 * u, u, NEON_PRESS, true);
            } else {
                canvas.circle((cx + dx, cy + dy), 4.5 * u, c.accent.alpha(180));
            }
        }
    }

    // Pure neon glow overlays on pressed / targeted / focused controls (no text clutter!)
    let active_capture_idx = match editor.capture {
        Some(Capture::Single(i) | Capture::Wizard(i)) => Some(i),
        _ => None,
    };
    let hold_prog = editor.analog.progress(Instant::now());
    for (idx, hs) in spec.hotspots.iter().enumerate() {
        let cx = img_rect.x + hs.x * img_rect.w;
        let cy = img_rect.y + hs.y * img_rect.h;
        let rad = (hs.r * img_rect.w).max(11.0 * u);
        let pressed = live_pad.is_some_and(|p| editor.is_hotspot_pressed(idx, p));
        let targeted = active_capture_idx == Some(idx);
        let focused = idx == editor.focused;

        if targeted {
            if let Some(prog) = hold_prog {
                // Converging neon lock-in ring as the analog stick hold fills to 100%
                draw_neon_glow(canvas, (cx, cy), rad, u, NEON_PRESS, true);
                let lock_r = rad * (1.90 - 0.62 * prog.progress);
                let alpha = (130.0 + 125.0 * prog.progress) as u8;
                canvas.ring((cx, cy), lock_r, 3.2 * u, NEON_PRESS.alpha(alpha));
            } else {
                draw_neon_glow(canvas, (cx, cy), rad, u, NEON_TARGET, true);
            }
        } else if pressed {
            draw_neon_glow(canvas, (cx, cy), rad, u, NEON_PRESS, true);
        } else if focused && editor.mode == ControlUiMode::Gamepad {
            draw_neon_glow(canvas, (cx, cy), rad, u, NEON_FOCUS, false);
        }

        let hit_r = Rect::new(cx - rad, cy - rad, rad * 2.0, rad * 2.0);
        hits.push((hit_r, CtrlHit::Hotspot(idx)));
    }
}

/// Draws accurate Lichii-style circular/octagonal stick gauges + analog trigger pressure bars.
#[allow(clippy::too_many_arguments)]
fn draw_analog_gauges_strip(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    port: &PortConfig,
    live_pad: Option<&PadSnapshot>,
    editor: &ControllerEditor,
    spec: &ControllerSpec,
    sidebar_focus: bool,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    canvas.rounded(area, 12.0 * u, c.panel);
    let dz = editor.core_controls.as_ref().map_or(port.deadzone, |cc| cc.deadzone());
    let rng = editor.core_controls.as_ref().map_or(100, |cc| cc.range());
    let trig_th = editor.core_controls.as_ref().map_or(50, |cc| cc.trigger_threshold());

    let mut x = area.x + 10.0 * u;
    let stick_card_w = 152.0 * u;
    for stick in spec.sticks {
        if x + stick_card_w > area.x + area.w {
            break;
        }
        draw_stick_gauge(
            canvas,
            text,
            theme,
            u,
            Rect::new(x, area.y + 8.0 * u, stick_card_w, area.h - 16.0 * u),
            stick,
            live_pad,
            dz,
            rng,
        );
        x += stick_card_w + 8.0 * u;
    }

    // Trigger gauges
    if !spec.triggers.is_empty() && x + 126.0 * u <= area.x + area.w {
        let tw = 128.0 * u;
        draw_trigger_gauges(
            canvas,
            text,
            theme,
            u,
            Rect::new(x, area.y + 8.0 * u, tw, area.h - 16.0 * u),
            spec.triggers,
            live_pad,
            trig_th,
        );
        x += tw + 8.0 * u;
    }

    // Calibration steppers (Deadzone, Range, Trigger Threshold)
    let rem_w = (area.x + area.w - x - 10.0 * u).max(0.0);
    if rem_w >= 110.0 * u {
        let mut sy = area.y + 10.0 * u;
        let row_h = 28.0 * u;
        let compact = rem_w < 165.0 * u;
        let items: Vec<(&str, String, u8)> = {
            let mut v = vec![
                (if compact { "DZ" } else { "Deadzone" }, format!("{dz}%"), 0),
                (if compact { "Rng" } else { "Range" }, format!("{rng}%"), 1),
            ];
            if !spec.triggers.is_empty() {
                v.push((if compact { "Trig" } else { "Trigger" }, format!("{trig_th}%"), 2));
            }
            v
        };
        for (lbl, val, which) in items {
            if sy + row_h > area.y + area.h {
                break;
            }
            let row_r = Rect::new(x - 4.0 * u, sy, rem_w + 8.0 * u, 26.0 * u);
            let focused = !sidebar_focus && editor.tuning_focus == Some(which);
            if focused {
                canvas.rounded(row_r, 6.0 * u, c.high);
                canvas.outline(row_r, 6.0 * u, 1.5 * u, c.accent);
            }
            let by = sy + 18.0 * u;
            text.draw(
                canvas,
                (x, by),
                lbl,
                11.5 * u,
                Face::Bold,
                if focused { c.text } else { c.dim },
            );
            let btn_w = 22.0 * u;
            let plus = Rect::new(x + rem_w - btn_w, sy + 2.0 * u, btn_w, 22.0 * u);
            let minus = Rect::new(plus.x - btn_w - 38.0 * u, sy + 2.0 * u, btn_w, 22.0 * u);
            canvas.rounded(minus, 5.0 * u, if focused { c.accent } else { c.raised });
            canvas.rounded(plus, 5.0 * u, if focused { c.accent } else { c.raised });
            let bfg = if focused { c.on_accent } else { c.text };
            text.draw_centred(canvas, (minus.x + btn_w / 2.0, by), "-", 13.0 * u, Face::Bold, bfg);
            text.draw_centred(canvas, (plus.x + btn_w / 2.0, by), "+", 13.0 * u, Face::Bold, bfg);
            text.draw_centred(
                canvas,
                ((minus.x + btn_w + plus.x) / 2.0, by),
                &val,
                11.5 * u,
                Face::Bold,
                c.accent,
            );
            hits.push((minus, CtrlHit::Tuning(which, -5)));
            hits.push((plus, CtrlHit::Tuning(which, 5)));
            sy += row_h + 4.0 * u;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_stick_gauge(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    stick: &StickSpec,
    live_pad: Option<&PadSnapshot>,
    deadzone_pct: u8,
    range_pct: u8,
) {
    let c = &theme.colours;
    let (raw_x, raw_y) = live_pad.map_or((0.0, 0.0), |p| {
        if stick.stick_idx == 0 { (p.sticks[0], p.sticks[1]) } else { (p.sticks[2], p.sticks[3]) }
    });
    let r = (area.h * 0.40).min(36.0 * u);
    let cx = area.x + r + 4.0 * u;
    let cy = area.y + area.h / 2.0;

    // Outer circle / octagonal border + crosshair
    canvas.circle((cx, cy), r, c.background);
    canvas.ring((cx, cy), r, 1.5 * u, c.high);
    if stick.gate == StickGate::Octagon {
        canvas.ring((cx, cy), r * 0.92, 1.0 * u, c.dim.alpha(120));
    }
    canvas.fill(Rect::new(cx - r, cy - 0.5, r * 2.0, 1.0), c.high.alpha(140));
    canvas.fill(Rect::new(cx - 0.5, cy - r, 1.0, r * 2.0), c.high.alpha(140));

    // Outer Range ring
    let range_r = (r * (f32::from(range_pct) / 100.0)).min(r);
    canvas.ring((cx, cy), range_r, 1.2 * u, c.accent.alpha(110));

    // Inner Deadzone circle
    let dz_r = r * (f32::from(deadzone_pct) / 100.0);
    canvas.circle((cx, cy), dz_r, c.accent.alpha(35));
    canvas.ring((cx, cy), dz_r, 1.2 * u, c.accent.alpha(180));

    // Live position dot
    let dx = (raw_x * r).clamp(-r, r);
    let dy = (-raw_y * r).clamp(-r, r);
    let outside = raw_x.hypot(raw_y) > f32::from(deadzone_pct) / 100.0;
    canvas.circle((cx + dx, cy + dy), 5.0 * u, if outside { LIVE_OK } else { c.accent });

    // Readout next to gauge
    let tx = cx + r + 10.0 * u;
    text.draw(canvas, (tx, area.y + 24.0 * u), stick.label, 12.5 * u, Face::Bold, c.text);
    text.draw(
        canvas,
        (tx, area.y + 44.0 * u),
        &format!("X: {:+.2}", raw_x),
        11.5 * u,
        Face::Regular,
        c.dim,
    );
    text.draw(
        canvas,
        (tx, area.y + 62.0 * u),
        &format!("Y: {:+.2}", raw_y),
        11.5 * u,
        Face::Regular,
        c.dim,
    );
    let gate_lbl = if stick.gate == StickGate::Octagon { "Octagon" } else { "Circular" };
    text.draw(canvas, (tx, area.y + 80.0 * u), gate_lbl, 11.0 * u, Face::Regular, c.dim);
}

#[allow(clippy::too_many_arguments)]
fn draw_trigger_gauges(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    triggers: &[TriggerSpec],
    live_pad: Option<&PadSnapshot>,
    threshold_pct: u8,
) {
    let c = &theme.colours;
    let mut y = area.y + 12.0 * u;
    for trig in triggers {
        let val = live_pad.map_or(0.0, |p| p.triggers[trig.trigger_idx.min(1)]).clamp(0.0, 1.0);
        let pct = (val * 100.0).round() as u8;
        let active = pct >= threshold_pct;
        text.draw(canvas, (area.x, y + 10.0 * u), trig.label, 12.0 * u, Face::Bold, c.text);
        let ptxt = format!("{pct}%");
        let pw = text.width(&ptxt, 11.5 * u, Face::Bold);
        text.draw(
            canvas,
            (area.x + area.w - pw, y + 10.0 * u),
            &ptxt,
            11.5 * u,
            Face::Bold,
            if active { LIVE_OK } else { c.dim },
        );
        let bar = Rect::new(area.x, y + 16.0 * u, area.w, 12.0 * u);
        canvas.rounded(bar, 5.0 * u, c.background);
        if val > 0.01 {
            canvas.rounded(
                Rect::new(bar.x, bar.y, bar.w * val, bar.h),
                5.0 * u,
                if active { LIVE_OK } else { c.accent },
            );
        }
        // Threshold tick
        let tx = bar.x + bar.w * (f32::from(threshold_pct) / 100.0);
        canvas.fill(Rect::new(tx - 1.0, bar.y - 2.0 * u, 2.0, bar.h + 4.0 * u), LIVE_WARN);
        y += 42.0 * u;
    }
}

/// Compact multi-column binding legend under non-analog controllers (NES, SNES, MD, SMS, SG-1000).
#[allow(clippy::too_many_arguments)]
fn draw_binding_legend_strip(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    live_pad: Option<&PadSnapshot>,
    editor: &ControllerEditor,
    spec: &ControllerSpec,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    canvas.rounded(area, 12.0 * u, c.panel);
    let cols = 4usize;
    let pad = 10.0 * u;
    let gap = 8.0 * u;
    let cell_w = (area.w - pad * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32;
    let cell_h = 26.0 * u;
    let rows_fit = (((area.h - pad * 2.0) / (cell_h + 5.0 * u)).floor() as usize).max(1);
    for (idx, hs) in spec.hotspots.iter().enumerate().take(cols * rows_fit) {
        let col = idx % cols;
        let row = idx / cols;
        let r = Rect::new(
            area.x + pad + col as f32 * (cell_w + gap),
            area.y + pad + row as f32 * (cell_h + 5.0 * u),
            cell_w,
            cell_h,
        );
        let pressed = live_pad.is_some_and(|p| editor.is_hotspot_pressed(idx, p));
        let targeted =
            matches!(editor.capture, Some(Capture::Single(i) | Capture::Wizard(i)) if i == idx);
        canvas.rounded(
            r,
            6.0 * u,
            if pressed {
                LIVE_OK.alpha(55)
            } else if targeted {
                c.accent.alpha(55)
            } else {
                c.raised
            },
        );
        if targeted {
            canvas.outline(r, 6.0 * u, 1.5 * u, c.accent);
        }
        let (p_lbl, k_lbl) = editor.binding_labels(idx);
        let by = r.y + r.h * 0.68;
        text.draw(canvas, (r.x + 8.0 * u, by), hs.label, 12.0 * u, Face::Bold, c.text);
        let val = format!("{p_lbl} / {k_lbl}");
        let vfit = text.fit(&val, 11.0 * u, Face::Regular, r.w - 64.0 * u);
        let vw = text.width(&vfit, 11.0 * u, Face::Regular);
        text.draw(
            canvas,
            (r.x + r.w - vw - 7.0 * u, by),
            &vfit,
            11.0 * u,
            Face::Regular,
            if pressed { LIVE_OK } else { c.dim },
        );
        hits.push((r, CtrlHit::Hotspot(idx)));
    }
}

/// Draws stacked spatial group cards in Controller Navigation Mode.
#[allow(clippy::too_many_arguments)]
fn draw_group_column(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    groups: &[ControlGroup],
    spec: &ControllerSpec,
    live_pad: Option<&PadSnapshot>,
    editor: &ControllerEditor,
    sidebar_focus: bool,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    let mut y = area.y;
    for &grp in groups {
        let indices: Vec<usize> = spec
            .hotspots
            .iter()
            .enumerate()
            .filter(|(_, h)| h.group == grp)
            .map(|(i, _)| i)
            .collect();
        if indices.is_empty() {
            continue;
        }
        let row_h = 26.0 * u;
        let card_h = (28.0 * u + indices.len() as f32 * (row_h + 3.0 * u) + 8.0 * u)
            .min(area.y + area.h - y);
        if card_h < 40.0 * u {
            break;
        }
        let card = Rect::new(area.x, y, area.w, card_h);
        canvas.rounded(card, 11.0 * u, c.panel);
        text.draw(
            canvas,
            (card.x + 10.0 * u, card.y + 19.0 * u),
            grp.label(),
            12.0 * u,
            Face::Bold,
            c.dim,
        );
        let mut ry = card.y + 26.0 * u;
        for idx in indices {
            if ry + row_h > card.y + card.h - 4.0 * u {
                break;
            }
            let r = Rect::new(card.x + 7.0 * u, ry, card.w - 14.0 * u, row_h);
            let focused = !sidebar_focus && editor.tuning_focus.is_none() && idx == editor.focused;
            let pressed = live_pad.is_some_and(|p| editor.is_hotspot_pressed(idx, p));
            let listening =
                matches!(editor.capture, Some(Capture::Single(i) | Capture::Wizard(i)) if i == idx);
            canvas.rounded(
                r,
                6.0 * u,
                if listening {
                    c.accent
                } else if pressed {
                    LIVE_OK.alpha(65)
                } else if focused {
                    c.high
                } else {
                    c.raised
                },
            );
            if focused && !listening {
                canvas.outline(r, 6.0 * u, 1.5 * u, c.accent);
            }
            let by = r.y + r.h * 0.68;
            let fg = if listening { c.on_accent } else { c.text };
            text.draw(
                canvas,
                (r.x + 8.0 * u, by),
                spec.hotspots[idx].label,
                12.0 * u,
                Face::Bold,
                fg,
            );
            let (p_lbl, _) = editor.binding_labels(idx);
            let btxt = if listening { "Press...".into() } else { p_lbl };
            let bfit = text.fit(&btxt, 11.0 * u, Face::Regular, r.w * 0.52);
            let bw = text.width(&bfit, 11.0 * u, Face::Regular);
            text.draw(
                canvas,
                (r.x + r.w - bw - 7.0 * u, by),
                &bfit,
                11.0 * u,
                Face::Regular,
                if listening {
                    c.on_accent
                } else if pressed {
                    LIVE_OK
                } else {
                    c.dim
                },
            );
            hits.push((r, CtrlHit::Hotspot(idx)));
            ry += row_h + 3.0 * u;
        }
        y = card.y + card.h + 8.0 * u;
    }
}

/// Draws compact Shoulders + Center buttons above the controller in Gamepad Mode.
#[allow(clippy::too_many_arguments)]
fn draw_compact_center_groups(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    spec: &ControllerSpec,
    live_pad: Option<&PadSnapshot>,
    editor: &ControllerEditor,
    sidebar_focus: bool,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    canvas.rounded(area, 11.0 * u, c.panel);
    let indices: Vec<usize> = spec
        .hotspots
        .iter()
        .enumerate()
        .filter(|(_, h)| matches!(h.group, ControlGroup::Shoulders | ControlGroup::Center))
        .map(|(i, _)| i)
        .collect();
    if indices.is_empty() {
        text.draw_centred(
            canvas,
            (area.x + area.w / 2.0, area.y + area.h / 2.0 + 4.0 * u),
            spec.title,
            13.0 * u,
            Face::Bold,
            c.dim,
        );
        return;
    }
    let cols = indices.len().clamp(1, 3);
    let pad = 8.0 * u;
    let gap = 6.0 * u;
    let cw = (area.w - pad * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32;
    let ch = 30.0 * u;
    for (pos, idx) in indices.into_iter().enumerate().take(6) {
        let (col, row) = (pos % cols, pos / cols);
        let r = Rect::new(
            area.x + pad + col as f32 * (cw + gap),
            area.y + pad + row as f32 * (ch + 6.0 * u),
            cw,
            ch,
        );
        let focused = !sidebar_focus && editor.tuning_focus.is_none() && idx == editor.focused;
        let pressed = live_pad.is_some_and(|p| editor.is_hotspot_pressed(idx, p));
        let listening =
            matches!(editor.capture, Some(Capture::Single(i) | Capture::Wizard(i)) if i == idx);
        canvas.rounded(
            r,
            6.0 * u,
            if listening {
                c.accent
            } else if pressed {
                LIVE_OK.alpha(65)
            } else if focused {
                c.high
            } else {
                c.raised
            },
        );
        if focused && !listening {
            canvas.outline(r, 6.0 * u, 1.5 * u, c.accent);
        }
        let (p_lbl, _) = editor.binding_labels(idx);
        let line = if listening {
            format!("{}: Press...", spec.hotspots[idx].label)
        } else {
            format!("{}: {p_lbl}", spec.hotspots[idx].label)
        };
        let fit = text.fit(&line, 11.5 * u, Face::Bold, r.w - 10.0 * u);
        text.draw_centred(
            canvas,
            (r.x + r.w / 2.0, r.y + r.h * 0.65),
            &fit,
            11.5 * u,
            Face::Bold,
            if listening { c.on_accent } else { c.text },
        );
        hits.push((r, CtrlHit::Hotspot(idx)));
    }
}

/// Draws the RetroArch-parity Hotkeys & Combos configuration tab.
#[allow(clippy::too_many_arguments)]
fn draw_hotkeys_tab(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    editor: &ControllerEditor,
    sidebar_focus: bool,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    let hk = &editor.hotkeys;
    let mut y = area.y;

    // Optional capture / feedback banner
    if let Some(note) = &editor.note {
        let nr = Rect::new(area.x, y, area.w, 28.0 * u);
        let cap = editor.capture.is_some();
        canvas.rounded(nr, 7.0 * u, if cap { c.accent.alpha(42) } else { c.raised });
        if cap {
            canvas.outline(nr, 7.0 * u, 1.5 * u, c.accent);
        }
        let fit = text.fit(note, 12.5 * u, Face::Bold, nr.w - 90.0 * u);
        text.draw(
            canvas,
            (nr.x + 12.0 * u, nr.y + 19.0 * u),
            &fit,
            12.5 * u,
            Face::Bold,
            if cap { c.accent } else { c.text },
        );
        if cap {
            let cancel = Rect::new(nr.x + nr.w - 72.0 * u, nr.y + 3.0 * u, 64.0 * u, 22.0 * u);
            canvas.rounded(cancel, 5.0 * u, c.panel);
            text.draw_centred(
                canvas,
                (cancel.x + cancel.w / 2.0, cancel.y + 15.0 * u),
                "Cancel",
                11.5 * u,
                Face::Bold,
                c.text,
            );
            hits.push((cancel, CtrlHit::CancelCapture));
        }
        y += 34.0 * u;
    }

    // Top Card: Combo & Hotkey Enable Settings (5 rows)
    let meta_rows: [(&str, String, bool); 5] = [
        ("Hotkey Enable Button", hk.enable.label().to_owned(), true),
        ("Hotkey Block Delay", format!("{} frames", hk.block_delay), false),
        ("Open Menu Gamepad Combo", hk.menu_combo.label().to_owned(), false),
        ("Quit Game Gamepad Combo", hk.quit_combo.label().to_owned(), false),
        (
            "Guide / Home Opens Menu",
            if hk.guide_opens_menu { "On".into() } else { "Off".into() },
            false,
        ),
    ];
    let row_h = 30.0 * u;
    let top_h = 26.0 * u + meta_rows.len() as f32 * row_h + 8.0 * u;
    let top_card = Rect::new(area.x, y, area.w, top_h);
    canvas.rounded(top_card, 12.0 * u, c.panel);
    text.draw(
        canvas,
        (top_card.x + 14.0 * u, top_card.y + 20.0 * u),
        "GAMEPAD COMBOS & HOTKEY MODIFIER",
        11.5 * u,
        Face::Bold,
        c.dim,
    );
    let mut ry = top_card.y + 28.0 * u;
    for (i, (label, value, can_capture)) in meta_rows.iter().enumerate() {
        let r = Rect::new(top_card.x + 10.0 * u, ry, top_card.w - 20.0 * u, row_h - 3.0 * u);
        let sel = !sidebar_focus && editor.hotkey_row == i;
        if sel {
            canvas.rounded(r, 7.0 * u, c.raised);
            canvas.rounded(
                Rect::new(r.x, r.y + 5.0 * u, 3.5 * u, r.h - 10.0 * u),
                2.0 * u,
                c.accent,
            );
        }
        let by = r.y + r.h * 0.67;
        text.draw(canvas, (r.x + 12.0 * u, by), label, 13.0 * u, Face::Bold, c.text);

        let val_w = text.width(value, 12.5 * u, Face::Bold) + 24.0 * u;
        let val_r = Rect::new(r.x + r.w - val_w - 6.0 * u, r.y + 2.0 * u, val_w, r.h - 4.0 * u);
        canvas.rounded(val_r, 6.0 * u, c.high);
        text.draw_centred(
            canvas,
            (val_r.x + val_r.w / 2.0, by),
            value,
            12.5 * u,
            Face::Bold,
            c.accent,
        );
        hits.push((val_r, CtrlHit::HotkeyMeta(i, 1)));
        if *can_capture {
            let cap_w = 72.0 * u;
            let cap_r = Rect::new(val_r.x - cap_w - 6.0 * u, r.y + 2.0 * u, cap_w, r.h - 4.0 * u);
            let listening = editor.capture == Some(Capture::HotkeyEnable);
            canvas.rounded(cap_r, 6.0 * u, if listening { c.accent } else { c.raised });
            text.draw_centred(
                canvas,
                (cap_r.x + cap_r.w / 2.0, by),
                if listening { "Press..." } else { "Detect" },
                11.5 * u,
                Face::Bold,
                if listening { c.on_accent } else { c.text },
            );
            hits.push((cap_r, CtrlHit::CaptureHotkeyEnable));
        }
        hits.push((r, CtrlHit::HotkeyMeta(i, 1)));
        ry += row_h;
    }
    y = top_card.y + top_card.h + 10.0 * u;

    // Bottom Card: Per-Action Chord & Keyboard Table
    let bot_h = (area.y + area.h - y).max(120.0 * u);
    let bot_card = Rect::new(area.x, y, area.w, bot_h);
    canvas.rounded(bot_card, 12.0 * u, c.panel);
    text.draw(
        canvas,
        (bot_card.x + 14.0 * u, bot_card.y + 20.0 * u),
        "HOTKEY ACTIONS  (Click Gamepad Chord or Keyboard Key to rebind)",
        11.5 * u,
        Face::Bold,
        c.dim,
    );
    let rst_w = 124.0 * u;
    let rst_r = Rect::new(
        bot_card.x + bot_card.w - rst_w - 10.0 * u,
        bot_card.y + 5.0 * u,
        rst_w,
        22.0 * u,
    );
    canvas.rounded(rst_r, 6.0 * u, c.danger.alpha(30));
    text.draw_centred(
        canvas,
        (rst_r.x + rst_r.w / 2.0, rst_r.y + 15.0 * u),
        "Restore Defaults",
        11.5 * u,
        Face::Bold,
        c.danger,
    );
    hits.push((rst_r, CtrlHit::RestoreAllGamepadDefaults));

    let a_row_h =
        ((bot_card.h - 34.0 * u) / HotkeyAction::ALL.len() as f32).clamp(21.0 * u, 28.0 * u);
    let mut ay = bot_card.y + 28.0 * u;
    for (idx, act) in HotkeyAction::ALL.into_iter().enumerate() {
        if ay + a_row_h > bot_card.y + bot_card.h - 4.0 * u {
            break;
        }
        let r = Rect::new(bot_card.x + 10.0 * u, ay, bot_card.w - 20.0 * u, a_row_h - 2.0 * u);
        let sel = !sidebar_focus && editor.hotkey_row == 5 + idx;
        if sel {
            canvas.rounded(r, 6.0 * u, c.raised);
            canvas.rounded(
                Rect::new(r.x, r.y + 4.0 * u, 3.0 * u, r.h - 8.0 * u),
                1.5 * u,
                c.accent,
            );
        }
        let by = r.y + r.h * 0.68;
        text.draw(canvas, (r.x + 10.0 * u, by), act.label(), 12.5 * u, Face::Regular, c.text);

        // Keyboard binding pill (rightmost)
        let key_w = 100.0 * u;
        let key_r = Rect::new(r.x + r.w - key_w - 4.0 * u, r.y + 1.5 * u, key_w, r.h - 3.0 * u);
        let listen_k = editor.capture == Some(Capture::HotkeyKey(act));
        canvas.rounded(key_r, 5.0 * u, if listen_k { c.accent } else { c.background });
        let ktxt = if listen_k { "Press key...".into() } else { pretty_key(hk.key_for(act)) };
        text.draw_centred(
            canvas,
            (key_r.x + key_r.w / 2.0, by),
            &ktxt,
            11.5 * u,
            Face::Bold,
            if listen_k { c.on_accent } else { c.dim },
        );
        hits.push((key_r, CtrlHit::CaptureHotkeyKey(act)));

        // Gamepad chord pill (left of keyboard pill)
        let pad_w = 152.0 * u;
        let pad_r = Rect::new(key_r.x - pad_w - 8.0 * u, r.y + 1.5 * u, pad_w, r.h - 3.0 * u);
        let listen_p = editor.capture == Some(Capture::HotkeyPad(act));
        canvas.rounded(pad_r, 5.0 * u, if listen_p { c.accent } else { c.high });
        let pbtn = hk.pad_for(act);
        let ptxt = if listen_p {
            "Press button...".into()
        } else if pbtn == forge_app::hotkeys::PadInput::None {
            "Unbound".into()
        } else if hk.enable != forge_app::hotkeys::PadInput::None {
            format!("{} + {}", hk.enable.short(), pbtn.short())
        } else {
            pbtn.short().into()
        };
        let pfit = text.fit(&ptxt, 11.5 * u, Face::Bold, pad_r.w - 10.0 * u);
        text.draw_centred(
            canvas,
            (pad_r.x + pad_r.w / 2.0, by),
            &pfit,
            11.5 * u,
            Face::Bold,
            if listen_p { c.on_accent } else { c.text },
        );
        hits.push((pad_r, CtrlHit::CaptureHotkeyPad(act)));

        ay += a_row_h;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterizes_controller_svg_to_800x520_rgba() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 260"><rect x="20" y="20" width="360" height="220" rx="20" fill="#2b2f36"/><circle cx="300" cy="130" r="24" fill="#d93838"/></svg>"##;
        let img = rasterize_svg(svg, 800, 520).expect("rasterized svg");
        assert!((img.shape() - (800.0 / 520.0)).abs() < 0.01);
    }
}
