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

use forge_app::clock::Instant;
use std::collections::HashMap;

use forge_app::hotkeys::HotkeyAction;
use forge_app::shell::PadSnapshot;

use crate::controllers::{
    Capture, ControlGroup, ControlScope, ControlUiMode, ControllerEditor, ControllerSpec,
    StickGate, StickSpec, TriggerSpec, pretty_key, pretty_pad,
};
use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::icons::{prompt, ui};
use crate::settings::{NavAction, NavConfig, PortConfig, pretty_nav_button};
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
    /// Toggle rumble on physical port `port_idx`.
    PortRumble(usize),
    /// Adjust rumble strength on physical port `port_idx`.
    PortRumbleStrength(usize, i8),
    /// Adjust physical port stick deadzone.
    PortDeadzone(usize, i8),
    /// Jump to Global Settings -> Core Settings for per-console controls and profiles.
    OpenCoreSettings,
    /// Toggle a frontend navigation behavior option (`0` = swap A/B, `1` = L2/R2 letter jump,
    /// `2` = wrap tabs/lists).
    NavToggle(usize),
    /// Start capturing a gamepad button to bind to frontend `NavAction`.
    NavBind(NavAction),
    /// Unbind a frontend `NavAction`.
    NavUnbind(NavAction),
    /// Reset all frontend navigation settings and bindings to defaults.
    NavReset,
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

/// Draws the Global Controllers & Hotkeys right-hand pane inside Settings (physical port
/// assignment, deadzone/rumble calibration, and app-wide Hotkeys & Combos; per-console button
/// bindings and mobile touch layouts live inside `Core Settings` profiles).
#[allow(clippy::too_many_arguments)]
pub fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    tab: ControllerTab,
    ports: &[PortConfig; 4],
    nav: &NavConfig,
    ask_version_on_launch: bool,
    nav_row: usize,
    nav_capture: Option<NavAction>,
    live_pads: &[PadSnapshot],
    editor: &ControllerEditor,
    _art: &mut ControllerArt,
    sidebar_focus: bool,
    port_row: usize,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    let mut y = area.y;

    // --- Row 1: Physical Port Tabs + Hotkeys + Frontend Navigation ---
    let tab_h = 34.0 * u;
    let compact_tabs = area.w < 780.0 * u;
    let mut tx = area.x;
    let l1_w = text.width(prompt::LB, 16.0 * u, Face::Prompts);
    text.draw(canvas, (tx, y + tab_h * 0.68), prompt::LB, 16.0 * u, Face::Prompts, c.dim);
    tx += l1_w + 5.0 * u;
    let tab_fs = if compact_tabs { 12.0 * u } else { 13.0 * u };
    let tab_pad = if compact_tabs { 14.0 * u } else { 18.0 * u };
    for t in ControllerTab::ALL {
        let lbl = match t {
            ControllerTab::Port(i) if compact_tabs => format!("P{}", i + 1),
            ControllerTab::Port(_) | ControllerTab::Hotkeys | ControllerTab::Navigation => {
                t.label().to_owned()
            }
        };
        let active = tab == t;
        let tw = text.width(&lbl, tab_fs, Face::Bold) + tab_pad;
        let r = Rect::new(tx, y, tw, tab_h);
        canvas.rounded(r, 8.0 * u, if active { c.accent } else { c.raised });
        let fg = if active { c.on_accent } else { c.text };
        text.draw_centred(
            canvas,
            (r.x + r.w / 2.0, r.y + r.h * 0.65),
            &lbl,
            tab_fs,
            Face::Bold,
            fg,
        );
        hits.push((r, CtrlHit::Tab(t)));
        tx += tw + 5.0 * u;
    }
    text.draw(canvas, (tx, y + tab_h * 0.68), prompt::RB, 16.0 * u, Face::Prompts, c.dim);

    if matches!(tab, ControllerTab::Port(_)) {
        let rst_lbl = if compact_tabs {
            crate::i18n::t("settings.controllers.reset_all")
        } else {
            crate::i18n::t("game_menu.restore_defaults")
        };
        let rst_w = (text.width(rst_lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(if compact_tabs {
            112.0 * u
        } else {
            136.0 * u
        });
        let rst_r = Rect::new(area.x + area.w - rst_w, y, rst_w, tab_h);
        let rst_foc = !sidebar_focus && port_row == 6;
        canvas.rounded(
            rst_r,
            8.0 * u,
            if rst_foc { c.danger.alpha(60) } else { c.danger.alpha(35) },
        );
        if rst_foc {
            canvas.outline(rst_r, 8.0 * u, 2.0 * u, c.accent);
        }
        text.draw_centred(
            canvas,
            (rst_r.x + rst_r.w / 2.0, rst_r.y + rst_r.h * 0.65),
            rst_lbl,
            12.0 * u,
            Face::Bold,
            c.danger,
        );
        hits.push((rst_r, CtrlHit::RestoreAllGamepadDefaults));
    }
    y += tab_h + 12.0 * u;

    // Hotkeys & Combos Tab
    if tab == ControllerTab::Hotkeys {
        let rest = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(120.0 * u));
        draw_hotkeys_tab(canvas, text, theme, u, rest, editor, sidebar_focus, hits);
        return;
    }

    // Frontend Navigation & Input Tab
    if tab == ControllerTab::Navigation {
        let rest = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(120.0 * u));
        draw_navigation_tab(
            canvas,
            text,
            theme,
            u,
            rest,
            nav,
            ask_version_on_launch,
            nav_row,
            nav_capture,
            sidebar_focus,
            hits,
        );
        return;
    }

    let port_idx = match tab {
        ControllerTab::Port(i) => i.min(3),
        ControllerTab::Hotkeys | ControllerTab::Navigation => 0,
    };
    let port = &ports[port_idx];
    let live_pad = live_pads.get(port_idx).or_else(|| live_pads.first());

    // Live hardware status banner
    let status_h = 46.0 * u;
    let status_r = Rect::new(area.x, y, area.w, status_h);
    canvas.rounded(status_r, 10.0 * u, c.panel);
    let port_num = (port_idx + 1).to_string();
    let hw_txt = match live_pad {
        Some(p) => crate::i18n::tf(
            "settings.controllers.detected_gamepad",
            &[("n", &port_num), ("name", &p.name)],
        ),
        None => crate::i18n::tf("settings.controllers.no_gamepad", &[("n", &port_num)]),
    };
    let hw_col = if live_pad.is_some() { LIVE_OK } else { c.dim };
    text.draw(
        canvas,
        (status_r.x + 14.0 * u, status_r.y + status_r.h * 0.62),
        &text.fit(&hw_txt, 13.5 * u, Face::Bold, status_r.w - 28.0 * u),
        13.5 * u,
        Face::Bold,
        hw_col,
    );
    y += status_h + 12.0 * u;

    // Physical port settings rows
    let row_h = 46.0 * u;
    let row_gap = 8.0 * u;

    // 1. Port Connected
    let r1 = Rect::new(area.x, y, area.w, row_h);
    let f1 = !sidebar_focus && port_row == 0;
    canvas.rounded(r1, 10.0 * u, if f1 { c.high } else { c.panel });
    if f1 {
        canvas.outline(r1, 10.0 * u, 1.8 * u, c.accent);
    }
    text.draw(
        canvas,
        (r1.x + 14.0 * u, r1.y + r1.h * 0.62),
        crate::i18n::t("settings.controllers.port_enabled"),
        14.0 * u,
        Face::Bold,
        c.text,
    );
    let conn_lbl = if port.connected {
        crate::i18n::t("common.connected")
    } else {
        crate::i18n::t("common.disconnected")
    };
    let conn_w = (text.width(conn_lbl, 13.0 * u, Face::Bold) + 26.0 * u).max(128.0 * u);
    let conn_r =
        Rect::new(r1.x + r1.w - conn_w - 10.0 * u, r1.y + 7.0 * u, conn_w, row_h - 14.0 * u);
    let ok_ink = crate::style::ok_ink(c.background);
    canvas.rounded(conn_r, 7.0 * u, if port.connected { ok_ink.alpha(36) } else { c.raised });
    text.draw_centred(
        canvas,
        (conn_r.x + conn_r.w * 0.5, conn_r.y + conn_r.h * 0.67),
        conn_lbl,
        13.0 * u,
        Face::Bold,
        if port.connected { ok_ink } else { c.dim },
    );
    hits.push((r1, CtrlHit::PortConnected(port_idx)));
    y += row_h + row_gap;

    // 2. Physical Device
    let r2 = Rect::new(area.x, y, area.w, row_h);
    let f2 = !sidebar_focus && port_row == 1;
    canvas.rounded(r2, 10.0 * u, if f2 { c.high } else { c.panel });
    if f2 {
        canvas.outline(r2, 10.0 * u, 1.8 * u, c.accent);
    }
    text.draw(
        canvas,
        (r2.x + 14.0 * u, r2.y + r2.h * 0.62),
        crate::i18n::t("settings.controllers.input_device"),
        14.0 * u,
        Face::Bold,
        c.text,
    );
    let dev_disp = match port.device.as_str() {
        "Auto" => crate::i18n::t("common.auto"),
        "Keyboard" => crate::i18n::t("settings.controllers.keyboard"),
        other => other,
    };
    let dev_fit = text.fit(dev_disp, 13.0 * u, Face::Bold, (area.w * 0.45).max(120.0 * u));
    let dev_w = (text.width(&dev_fit, 13.0 * u, Face::Bold) + 28.0 * u).max(120.0 * u);
    let dev_r = Rect::new(r2.x + r2.w - dev_w - 10.0 * u, r2.y + 7.0 * u, dev_w, row_h - 14.0 * u);
    canvas.rounded(dev_r, 7.0 * u, c.raised);
    text.draw_centred(
        canvas,
        (dev_r.x + dev_r.w * 0.5, dev_r.y + dev_r.h * 0.67),
        &dev_fit,
        13.0 * u,
        Face::Bold,
        c.text,
    );
    hits.push((r2, CtrlHit::PortDevice(port_idx, 1)));
    y += row_h + row_gap;

    // 3. Stick Deadzone
    let r3 = Rect::new(area.x, y, area.w, row_h);
    let f3 = !sidebar_focus && port_row == 2;
    canvas.rounded(r3, 10.0 * u, if f3 { c.high } else { c.panel });
    if f3 {
        canvas.outline(r3, 10.0 * u, 1.8 * u, c.accent);
    }
    text.draw(
        canvas,
        (r3.x + 14.0 * u, r3.y + r3.h * 0.62),
        crate::i18n::t("settings.controllers.stick_deadzone"),
        14.0 * u,
        Face::Bold,
        c.text,
    );
    let btn_s = 32.0 * u;
    let plus_r = Rect::new(r3.x + r3.w - btn_s - 10.0 * u, r3.y + 7.0 * u, btn_s, btn_s);
    let val_w = 56.0 * u;
    let minus_r = Rect::new(plus_r.x - val_w - btn_s, r3.y + 7.0 * u, btn_s, btn_s);
    canvas.rounded(minus_r, 7.0 * u, c.raised);
    text.draw_centred(
        canvas,
        (minus_r.x + btn_s * 0.5, minus_r.y + btn_s * 0.68),
        "-",
        15.0 * u,
        Face::Bold,
        c.text,
    );
    hits.push((minus_r, CtrlHit::PortDeadzone(port_idx, -5)));
    text.draw_centred(
        canvas,
        (minus_r.x + btn_s + val_w * 0.5, r3.y + r3.h * 0.62),
        &format!("{}%", port.deadzone),
        13.5 * u,
        Face::Bold,
        c.accent,
    );
    canvas.rounded(plus_r, 7.0 * u, c.raised);
    text.draw_centred(
        canvas,
        (plus_r.x + btn_s * 0.5, plus_r.y + btn_s * 0.68),
        "+",
        15.0 * u,
        Face::Bold,
        c.text,
    );
    hits.push((plus_r, CtrlHit::PortDeadzone(port_idx, 5)));
    y += row_h + row_gap;

    // 4. Rumble Toggle
    let r4 = Rect::new(area.x, y, area.w, row_h);
    let f4 = !sidebar_focus && port_row == 3;
    canvas.rounded(r4, 10.0 * u, if f4 { c.high } else { c.panel });
    if f4 {
        canvas.outline(r4, 10.0 * u, 1.8 * u, c.accent);
    }
    text.draw(
        canvas,
        (r4.x + 14.0 * u, r4.y + r4.h * 0.62),
        crate::i18n::t("settings.controllers.controller_rumble"),
        14.0 * u,
        Face::Bold,
        c.text,
    );
    let rum_w = 96.0 * u;
    let rum_r = Rect::new(r4.x + r4.w - rum_w - 10.0 * u, r4.y + 7.0 * u, rum_w, row_h - 14.0 * u);
    canvas.rounded(rum_r, 7.0 * u, if port.rumble { c.accent } else { c.raised });
    text.draw_centred(
        canvas,
        (rum_r.x + rum_r.w * 0.5, rum_r.y + rum_r.h * 0.67),
        if port.rumble { crate::i18n::t("common.on") } else { crate::i18n::t("common.off") },
        13.0 * u,
        Face::Bold,
        if port.rumble { c.on_accent } else { c.dim },
    );
    hits.push((r4, CtrlHit::PortRumble(port_idx)));
    y += row_h + row_gap;

    // 5. Rumble Strength
    let r5 = Rect::new(area.x, y, area.w, row_h);
    let f5 = !sidebar_focus && port_row == 4;
    canvas.rounded(r5, 10.0 * u, if f5 { c.high } else { c.panel });
    if f5 {
        canvas.outline(r5, 10.0 * u, 1.8 * u, c.accent);
    }
    text.draw(
        canvas,
        (r5.x + 14.0 * u, r5.y + r5.h * 0.62),
        crate::i18n::t("settings.controllers.rumble_intensity"),
        14.0 * u,
        Face::Bold,
        c.text,
    );
    let rp = Rect::new(r5.x + r5.w - btn_s - 10.0 * u, r5.y + 7.0 * u, btn_s, btn_s);
    let rm = Rect::new(rp.x - val_w - btn_s, r5.y + 7.0 * u, btn_s, btn_s);
    canvas.rounded(rm, 7.0 * u, c.raised);
    text.draw_centred(
        canvas,
        (rm.x + btn_s * 0.5, rm.y + btn_s * 0.68),
        "-",
        15.0 * u,
        Face::Bold,
        c.text,
    );
    hits.push((rm, CtrlHit::PortRumbleStrength(port_idx, -10)));
    text.draw_centred(
        canvas,
        (rm.x + btn_s + val_w * 0.5, r5.y + r5.h * 0.62),
        &format!("{}%", port.rumble_strength),
        13.5 * u,
        Face::Bold,
        c.accent,
    );
    canvas.rounded(rp, 7.0 * u, c.raised);
    text.draw_centred(
        canvas,
        (rp.x + btn_s * 0.5, rp.y + btn_s * 0.68),
        "+",
        15.0 * u,
        Face::Bold,
        c.text,
    );
    hits.push((rp, CtrlHit::PortRumbleStrength(port_idx, 10)));
    y += row_h + 18.0 * u;

    // Callout card directing per-console button mappings & touch layouts to Core Settings
    let card_h = 84.0 * u;
    let card = Rect::new(area.x, y, area.w, card_h);
    let f6 = !sidebar_focus && port_row == 5;
    canvas.rounded(card, 12.0 * u, if f6 { c.high } else { c.panel });
    canvas.outline(
        card,
        12.0 * u,
        if f6 { 2.0 * u } else { 1.0 * u },
        if f6 { c.accent } else { c.accent.alpha(100) },
    );
    let open_cs_lbl = crate::i18n::t("settings.controllers.open_core_settings");
    let btn_w = (text.width(open_cs_lbl, 13.0 * u, Face::Bold) + 28.0 * u).max(172.0 * u);
    let btn_h = 36.0 * u;
    let btn_r = Rect::new(
        card.x + card.w - btn_w - 14.0 * u,
        card.y + (card.h - btn_h) * 0.5,
        btn_w,
        btn_h,
    );
    let text_w = (btn_r.x - card.x - 24.0 * u).max(120.0 * u);
    text.draw(
        canvas,
        (card.x + 14.0 * u, card.y + 30.0 * u),
        &text.fit(
            crate::i18n::t("settings.controllers.mappings_card"),
            14.5 * u,
            Face::Bold,
            text_w,
        ),
        14.5 * u,
        Face::Bold,
        c.text,
    );
    let sub = text.fit(
        crate::i18n::t("settings.controllers.mappings_desc"),
        12.5 * u,
        Face::Regular,
        text_w,
    );
    text.draw(canvas, (card.x + 14.0 * u, card.y + 54.0 * u), &sub, 12.5 * u, Face::Regular, c.dim);
    canvas.rounded(btn_r, 8.0 * u, c.accent);
    text.draw_centred(
        canvas,
        (btn_r.x + btn_r.w * 0.5, btn_r.y + btn_r.h * 0.65),
        open_cs_lbl,
        13.0 * u,
        Face::Bold,
        c.on_accent,
    );
    hits.push((btn_r, CtrlHit::OpenCoreSettings));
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
    // Under the controller: its live sticks and triggers, and every control with what it is bound to.
    let gap = 8.0 * u;
    let gauge_h = if has_gauges { 98.0 * u + gap } else { 0.0 };
    let cols = legend_columns(spec.hotspots.len(), body.w / u);
    let rows = spec.hotspots.len().div_ceil(cols).max(1) as f32;
    let least = (body.h * 0.34).max(120.0 * u);
    let row_h =
        ((body.h - least - gap - gauge_h - LEGEND_PAD * 2.0 * u) / rows).clamp(19.0 * u, 30.0 * u);
    let legend_h = row_h * rows + LEGEND_PAD * 2.0 * u;
    let stage = Rect::new(body.x, body.y, body.w, (body.h - legend_h - gap - gauge_h).max(least));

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
    let dz = editor.deadzone_or(port.deadzone);
    draw_interactive_controller(canvas, theme, u, pad_area, spec, live_pad, dz, editor, art, hits);

    let mut y = stage.y + stage.h + gap;
    if has_gauges {
        let foot = Rect::new(body.x, y, body.w, gauge_h - gap);
        draw_analog_gauges_strip(
            canvas, text, theme, u, foot, port, live_pad, editor, spec, true, hits,
        );
        y += gauge_h;
    }
    let foot = Rect::new(body.x, y, body.w, legend_h);
    draw_binding_legend_strip(canvas, text, theme, u, foot, live_pad, editor, spec, hits);
}

/// The space around the list of controls, in the design's pixels.
const LEGEND_PAD: f32 = 8.0;

/// How many controls are side by side in their list, which is `width` of the design's pixels wide.
fn legend_columns(controls: usize, width: f32) -> usize {
    let fit = (width / 155.0) as usize;
    (if controls > 15 { 5 } else { 4 }).min(fit.max(2))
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
    let dz = editor.deadzone_or(port.deadzone);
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
    let dz = editor.deadzone_or(port.deadzone);
    let rng = editor.range_or(100);
    let trig_th = editor.trigger_threshold_or(50);

    let mut x = area.x + 10.0 * u;
    let stick_card_w = 190.0 * u;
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
    let name = text.fit(stick.label, 12.5 * u, Face::Bold, area.x + area.w - tx);
    text.draw(canvas, (tx, cy - 24.0 * u), &name, 12.5 * u, Face::Bold, c.text);
    text.draw(
        canvas,
        (tx, cy - 6.0 * u),
        &format!("X: {:+.2}", raw_x),
        11.5 * u,
        Face::Regular,
        c.dim,
    );
    text.draw(
        canvas,
        (tx, cy + 11.0 * u),
        &format!("Y: {:+.2}", raw_y),
        11.5 * u,
        Face::Regular,
        c.dim,
    );
    let gate_lbl = if stick.gate == StickGate::Octagon { "Octagon" } else { "Circular" };
    text.draw(canvas, (tx, cy + 28.0 * u), gate_lbl, 11.0 * u, Face::Regular, c.dim);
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

/// Every control of the console with the gamepad's button and the key that it is bound to.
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
    let cols = legend_columns(spec.hotspots.len(), area.w / u);
    let pad = LEGEND_PAD * u;
    let gap = 6.0 * u;
    let cell_w = (area.w - pad * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32;
    let rows = spec.hotspots.len().div_ceil(cols).max(1) as f32;
    let row_h = (area.h - pad * 2.0) / rows;
    let between = (row_h * 0.15).min(5.0 * u);
    let cell_h = row_h - between;
    for (idx, hs) in spec.hotspots.iter().enumerate() {
        let col = idx % cols;
        let row = idx / cols;
        let r = Rect::new(
            area.x + pad + col as f32 * (cell_w + gap),
            area.y + pad + row as f32 * row_h,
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
        let by = r.y + r.h * 0.5 + 4.2 * u;
        let name = text.fit(hs.label, 11.5 * u, Face::Bold, r.w * 0.55);
        let name_w = text.width(&name, 11.5 * u, Face::Bold);
        text.draw(canvas, (r.x + 8.0 * u, by), &name, 11.5 * u, Face::Bold, c.text);
        let val = format!("{p_lbl} / {k_lbl}");
        let vfit = text.fit(&val, 11.0 * u, Face::Regular, r.w - name_w - 22.0 * u);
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
            crate::setup_view::section_face(theme),
            crate::setup_view::section_col(theme, c.dim),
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

    // Always reserve the status/capture banner height so the table never shifts on click.
    let nr = Rect::new(area.x, y, area.w, 28.0 * u);
    let cap = editor.capture.is_some();
    if let Some(note) = &editor.note {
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
                crate::i18n::t("common.cancel"),
                11.5 * u,
                Face::Bold,
                c.text,
            );
            hits.push((cancel, CtrlHit::CancelCapture));
        }
    } else {
        canvas.rounded(nr, 7.0 * u, c.panel);
        let hint = text.fit(
            crate::i18n::t("settings.controllers.hotkey_hint"),
            11.5 * u,
            Face::Regular,
            nr.w - 24.0 * u,
        );
        text.draw(
            canvas,
            (nr.x + 12.0 * u, nr.y + 18.5 * u),
            &hint,
            11.5 * u,
            Face::Regular,
            c.dim,
        );
    }
    y += 34.0 * u;

    let combo_lbl = |combo: forge_app::hotkeys::Combo| -> String {
        if combo == forge_app::hotkeys::Combo::None {
            crate::i18n::t("common.none").to_owned()
        } else {
            combo.label().to_owned()
        }
    };
    let enable_lbl = if hk.enable == forge_app::hotkeys::PadInput::None {
        crate::i18n::t("common.none").to_owned()
    } else {
        hk.enable.label().to_owned()
    };
    // Top Card: Combo & Hotkey Enable Settings (5 rows)
    let meta_rows: [(&str, String, bool); 5] = [
        (crate::i18n::t("settings.controllers.hotkey_enable"), enable_lbl, true),
        (
            crate::i18n::t("settings.controllers.hotkey_delay"),
            crate::i18n::tf("settings.controllers.frames_n", &[("n", &hk.block_delay.to_string())]),
            false,
        ),
        (crate::i18n::t("settings.controllers.menu_combo"), combo_lbl(hk.menu_combo), false),
        (crate::i18n::t("settings.controllers.quit_combo"), combo_lbl(hk.quit_combo), false),
        (
            crate::i18n::t("settings.controllers.guide_opens_menu"),
            if hk.guide_opens_menu {
                crate::i18n::t("common.on").into()
            } else {
                crate::i18n::t("common.off").into()
            },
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
        crate::i18n::t("settings.controllers.combos_section"),
        11.5 * u,
        crate::setup_view::section_face(theme),
        crate::setup_view::section_col(theme, c.dim),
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
                if listening {
                    crate::i18n::t("settings.controllers.press")
                } else {
                    crate::i18n::t("settings.controllers.detect")
                },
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
    let rst_lbl = crate::i18n::t("game_menu.restore_defaults");
    let rst_w = (text.width(rst_lbl, 11.5 * u, Face::Bold) + 20.0 * u).max(124.0 * u);
    text.draw(
        canvas,
        (bot_card.x + 14.0 * u, bot_card.y + 20.0 * u),
        &text.fit(
            crate::i18n::t("settings.controllers.hotkey_actions_section"),
            11.5 * u,
            crate::setup_view::section_face(theme),
            (bot_card.w - rst_w - 34.0 * u).max(80.0 * u),
        ),
        11.5 * u,
        crate::setup_view::section_face(theme),
        crate::setup_view::section_col(theme, c.dim),
    );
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
        rst_lbl,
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
        text.draw(
            canvas,
            (r.x + 10.0 * u, by),
            hotkey_action_label(act),
            12.5 * u,
            Face::Regular,
            c.text,
        );

        // Keyboard binding pill (rightmost)
        let key_w = 100.0 * u;
        let key_r = Rect::new(r.x + r.w - key_w - 4.0 * u, r.y + 1.5 * u, key_w, r.h - 3.0 * u);
        let listen_k = editor.capture == Some(Capture::HotkeyKey(act));
        canvas.rounded(key_r, 5.0 * u, if listen_k { c.accent } else { c.background });
        let ktxt = if listen_k {
            crate::i18n::t("settings.controllers.press_key").into()
        } else {
            pretty_key(hk.key_for(act))
        };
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
            crate::i18n::t("settings.controllers.press_button").into()
        } else if pbtn == forge_app::hotkeys::PadInput::None {
            crate::i18n::t("settings.controllers.unbound").into()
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

fn hotkey_action_label(act: HotkeyAction) -> &'static str {
    use crate::i18n::t;
    match act {
        HotkeyAction::Menu => t("settings.controllers.hk_menu"),
        HotkeyAction::Quit => t("settings.controllers.hk_quit"),
        HotkeyAction::SaveState => t("settings.controllers.hk_save_state"),
        HotkeyAction::LoadState => t("settings.controllers.hk_load_state"),
        HotkeyAction::SlotPrev => t("settings.controllers.hk_slot_prev"),
        HotkeyAction::SlotNext => t("settings.controllers.hk_slot_next"),
        HotkeyAction::Reset => t("settings.controllers.hk_reset"),
        HotkeyAction::Screenshot => t("settings.controllers.hk_screenshot"),
        HotkeyAction::FastForwardHold => t("settings.controllers.hk_ff_hold"),
        HotkeyAction::FastForwardToggle => t("settings.controllers.hk_ff_toggle"),
        HotkeyAction::Fullscreen => t("settings.controllers.hk_fullscreen"),
        HotkeyAction::StatsOverlay => t("settings.controllers.hk_stats"),
        HotkeyAction::CoopBar => t("settings.controllers.hk_coop_bar"),
    }
}

/// Draws the general Frontend Navigation & Input configuration tab (behavior toggles + bind/unbind
/// table for all frontend navigation actions).
#[allow(clippy::too_many_arguments)]
fn draw_navigation_tab(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    nav: &NavConfig,
    ask_version_on_launch: bool,
    nav_row: usize,
    nav_capture: Option<NavAction>,
    sidebar_focus: bool,
    hits: &mut Vec<(Rect, CtrlHit)>,
) {
    let c = &theme.colours;
    let ok_col = crate::style::ok_ink(c.background);
    let mut y = area.y;

    // Status / capture strip
    let nr = Rect::new(area.x, y, area.w, 28.0 * u);
    if let Some(act) = nav_capture {
        canvas.rounded(nr, 7.0 * u, c.accent.alpha(42));
        canvas.outline(nr, 7.0 * u, 1.5 * u, c.accent);
        let msg = format!("Press a gamepad button to bind {} (Esc cancels)...", act.label());
        let fit = text.fit(&msg, 12.5 * u, Face::Bold, nr.w - 90.0 * u);
        text.draw(canvas, (nr.x + 12.0 * u, nr.y + 19.0 * u), &fit, 12.5 * u, Face::Bold, c.accent);
        let cancel = Rect::new(nr.x + nr.w - 72.0 * u, nr.y + 3.0 * u, 64.0 * u, 22.0 * u);
        canvas.rounded(cancel, 5.0 * u, c.panel);
        text.draw_centred(
            canvas,
            (cancel.x + cancel.w * 0.5, cancel.y + 15.0 * u),
            crate::i18n::t("common.cancel"),
            11.5 * u,
            Face::Bold,
            c.text,
        );
        hits.push((cancel, CtrlHit::CancelCapture));
    } else {
        canvas.rounded(nr, 7.0 * u, c.panel);
        let hint = text.fit(
            crate::i18n::t("settings.controllers.nav_hint"),
            11.5 * u,
            Face::Regular,
            nr.w - 24.0 * u,
        );
        text.draw(
            canvas,
            (nr.x + 12.0 * u, nr.y + 18.5 * u),
            &hint,
            11.5 * u,
            Face::Regular,
            c.dim,
        );
    }
    y += 34.0 * u;

    // Top Card: Frontend Behavior Toggles (rows 0..=3)
    let toggles: [(&str, &str, bool); 4] = [
        (
            crate::i18n::t("settings.controllers.swap_ab_label"),
            crate::i18n::t("settings.controllers.swap_ab_desc"),
            nav.swap_confirm_cancel,
        ),
        (
            crate::i18n::t("settings.controllers.letter_jump_label"),
            crate::i18n::t("settings.controllers.letter_jump_desc"),
            nav.skip_letter_triggers,
        ),
        (
            crate::i18n::t("settings.controllers.wrap_tabs_label"),
            crate::i18n::t("settings.controllers.wrap_tabs_desc"),
            nav.wrap_navigation,
        ),
        (
            crate::i18n::t("settings.library.ask_version_on_launch"),
            crate::i18n::t("settings.controllers.choose_version_desc"),
            ask_version_on_launch,
        ),
    ];
    let row_h = 28.0 * u;
    let top_h = 26.0 * u + toggles.len() as f32 * row_h + 8.0 * u;
    let top_card = Rect::new(area.x, y, area.w, top_h);
    canvas.rounded(top_card, 12.0 * u, c.panel);
    text.draw(
        canvas,
        (top_card.x + 14.0 * u, top_card.y + 20.0 * u),
        crate::i18n::t("settings.controllers.nav_section"),
        11.5 * u,
        crate::setup_view::section_face(theme),
        crate::setup_view::section_col(theme, c.dim),
    );
    let mut ry = top_card.y + 28.0 * u;
    for (i, (label, detail, on)) in toggles.iter().enumerate() {
        let r = Rect::new(top_card.x + 10.0 * u, ry, top_card.w - 20.0 * u, row_h - 3.0 * u);
        let sel = !sidebar_focus && nav_row == i;
        if sel {
            canvas.rounded(r, 7.0 * u, c.raised);
            canvas.rounded(
                Rect::new(r.x, r.y + 5.0 * u, 3.5 * u, r.h - 10.0 * u),
                2.0 * u,
                c.accent,
            );
        }
        let by = r.y + r.h * 0.67;
        let lbl_w = text.draw(canvas, (r.x + 12.0 * u, by), label, 12.5 * u, Face::Bold, c.text);
        let val_w = 56.0 * u;
        let val_r = Rect::new(r.x + r.w - val_w - 6.0 * u, r.y + 2.0 * u, val_w, r.h - 4.0 * u);
        let detail_room = val_r.x - (r.x + 12.0 * u + lbl_w + 14.0 * u);
        if detail_room > 90.0 * u {
            let dfit = text.fit(detail, 11.0 * u, Face::Regular, detail_room);
            text.draw(
                canvas,
                (r.x + 12.0 * u + lbl_w + 12.0 * u, by),
                &dfit,
                11.0 * u,
                Face::Regular,
                c.dim,
            );
        }
        canvas.rounded(val_r, 6.0 * u, if *on { ok_col.alpha(40) } else { c.high });
        text.draw_centred(
            canvas,
            (val_r.x + val_r.w * 0.5, by),
            if *on { crate::i18n::t("common.on") } else { crate::i18n::t("common.off") },
            12.0 * u,
            Face::Bold,
            if *on { ok_col } else { c.dim },
        );
        hits.push((r, CtrlHit::NavToggle(i)));
        ry += row_h;
    }
    y = top_card.y + top_card.h + 10.0 * u;

    // Bottom Card: Frontend Navigation Bindings (rows 3..13)
    let bot_h = (area.y + area.h - y).max(120.0 * u);
    let bot_card = Rect::new(area.x, y, area.w, bot_h);
    canvas.rounded(bot_card, 12.0 * u, c.panel);
    let rst_lbl = crate::i18n::t("settings.controllers.reset_defaults");
    let rst_w = (text.width(rst_lbl, 11.5 * u, Face::Bold) + 20.0 * u).max(124.0 * u);
    text.draw(
        canvas,
        (bot_card.x + 14.0 * u, bot_card.y + 20.0 * u),
        &text.fit(
            crate::i18n::t("settings.controllers.nav_bindings_section"),
            11.5 * u,
            crate::setup_view::section_face(theme),
            (bot_card.w - rst_w - 34.0 * u).max(80.0 * u),
        ),
        11.5 * u,
        crate::setup_view::section_face(theme),
        crate::setup_view::section_col(theme, c.dim),
    );
    let rst_r = Rect::new(
        bot_card.x + bot_card.w - rst_w - 10.0 * u,
        bot_card.y + 5.0 * u,
        rst_w,
        22.0 * u,
    );
    canvas.rounded(rst_r, 6.0 * u, c.danger.alpha(30));
    text.draw_centred(
        canvas,
        (rst_r.x + rst_r.w * 0.5, rst_r.y + 15.0 * u),
        rst_lbl,
        11.5 * u,
        Face::Bold,
        c.danger,
    );
    hits.push((rst_r, CtrlHit::NavReset));

    let a_row_h = ((bot_card.h - 34.0 * u) / NavAction::ALL.len() as f32).clamp(21.0 * u, 29.0 * u);
    let mut ay = bot_card.y + 28.0 * u;
    for (idx, act) in NavAction::ALL.into_iter().enumerate() {
        if ay + a_row_h > bot_card.y + bot_card.h - 4.0 * u {
            break;
        }
        let r = Rect::new(bot_card.x + 10.0 * u, ay, bot_card.w - 20.0 * u, a_row_h - 2.0 * u);
        let sel = !sidebar_focus && nav_row == 4 + idx;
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

        let unbind_lbl = crate::i18n::t("settings.chrome.unbind");
        let unbind_w = (text.width(unbind_lbl, 11.0 * u, Face::Bold) + 18.0 * u).max(68.0 * u);
        let unbind_r =
            Rect::new(r.x + r.w - unbind_w - 4.0 * u, r.y + 1.5 * u, unbind_w, r.h - 3.0 * u);
        let bound = nav.binding(act);
        canvas.rounded(unbind_r, 5.0 * u, c.background);
        text.draw_centred(
            canvas,
            (unbind_r.x + unbind_r.w * 0.5, by),
            unbind_lbl,
            11.0 * u,
            Face::Bold,
            if bound.is_some() { c.dim } else { c.high },
        );
        hits.push((unbind_r, CtrlHit::NavUnbind(act)));

        let bind_w = 118.0 * u;
        let bind_r = Rect::new(unbind_r.x - bind_w - 8.0 * u, r.y + 1.5 * u, bind_w, r.h - 3.0 * u);
        let listening = nav_capture == Some(act);
        canvas.rounded(bind_r, 5.0 * u, if listening { c.accent } else { c.high });
        let btxt = if listening {
            crate::i18n::t("settings.controllers.press_button")
        } else {
            pretty_nav_button(bound)
        };
        text.draw_centred(
            canvas,
            (bind_r.x + bind_r.w * 0.5, by),
            btxt,
            11.5 * u,
            Face::Bold,
            if listening {
                c.on_accent
            } else if bound.is_some() {
                c.text
            } else {
                c.dim
            },
        );
        hits.push((bind_r, CtrlHit::NavBind(act)));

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
