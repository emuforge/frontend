//! **How the settings screen is drawn**: a categorized two-pane desktop/gamepad Settings UI with
//! Phosphor UI icons, PromptFont controller glyphs, a persistent REG-Vault 1,000/day meter, an
//! IGDB Twitch OAuth2 linking card, a Lichii-style 4-port visual Controller Setup GUI, and visual
//! Appearance preset cards.

use crate::SYSTEMS;
use crate::controllers_view::{self, ControllerArt, CtrlHit};
use crate::draw::{Canvas, Face, Rect, Rgba, Text};
use crate::home::Layout;
use crate::icons::{prompt, ui};
use crate::meta::creds;
use crate::settings::Settings;
use crate::setup::{Category, IgdbField, Kind, Page, Part, Row, Setup};
use crate::theme::{ColorScheme, Theme, Type};

/// What can be clicked or tapped on the settings screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Sidebar category button.
    Category(Category),
    /// A list row, or a sub-part of it.
    Row(usize, Part),
    /// Top-right Back button.
    Back,
    /// Folder browser "Use this folder".
    Use,
    /// Folder browser "Places".
    Places,
    /// Removal confirmation dialog Yes/No.
    Answer(bool),
    /// Clicked outside confirmation dialog.
    Outside,
    /// Clicked inside confirmation panel (no-op).
    Panel,
    /// Metadata -> focus IGDB Client ID / Client Secret input.
    IgdbField(IgdbField),
    /// Metadata -> paste OS clipboard into an IGDB field.
    IgdbPaste(IgdbField),
    /// Metadata -> toggle secret reveal.
    IgdbReveal,
    /// Metadata -> live Test & Save IGDB connection.
    IgdbTest,
    /// Dual-mode Controllers & Hotkeys UI interaction.
    Ctrl(CtrlHit),
    /// Appearance -> pick layout preset directly.
    PickLayout(Layout),
    /// Appearance -> pick color scheme directly.
    PickScheme(ColorScheme),
    /// Cores -> switch an already-installed system's core between Stable and Nightly.
    SwitchCoreChannel(usize),
    /// Cores -> check for updates now.
    CheckCoreUpdates,
    /// About -> file a saved compatibility/bug report on GitHub.
    FilePendingReport(usize),
    /// About -> open a GitHub / help URL in the player's browser.
    OpenUrl(&'static str),
    /// Restart the app now to apply settings that require a restart.
    RestartApp,
    /// Restore general settings to defaults (opens confirm dialog).
    RestoreGeneralDefaults,
    /// Restore all gamepad settings to defaults (opens confirm dialog).
    RestoreGamepadDefaults,
    /// Empty titlebar background (drag window / double-click to maximize).
    TitleBarDrag,
    /// Minimize window button (client-side decorations).
    WinMinimize,
    /// Maximize / restore window button (client-side decorations).
    WinMaximize,
    /// Close window button (client-side decorations).
    WinClose,
}

/// Draw state and click hit-map of the Settings screen.
#[derive(Default)]
pub struct SetupView {
    /// Clickable areas in draw order (last wins).
    pub hits: Vec<(Rect, Hit)>,
    scrolled: f32,
    follow: bool,
    page: String,
    art: ControllerArt,
}

impl SetupView {
    /// Keep the focused row visible after keyboard/gamepad movement.
    pub fn follow(&mut self) {
        self.follow = true;
    }

    /// Scroll vertically by wheel or touch drag.
    pub fn scroll(&mut self, by: f32) {
        self.scrolled = (self.scrolled + by).max(0.0);
        self.follow = false;
    }

    /// Clears cached controller diagrams (e.g. after hot-swapping a core).
    pub fn clear_art(&mut self) {
        self.art.clear();
    }

    /// Returns the topmost hit target at `at`.
    pub fn hit(&self, at: (f32, f32)) -> Option<Hit> {
        self.hits.iter().rev().find(|(rect, _)| rect.contains(at)).map(|&(_, hit)| hit)
    }

    /// Draws the entire Settings screen.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        setup: &Setup,
        settings: &Settings,
    ) {
        let (c, s) = (&theme.colours, &theme.sizes);
        let size = canvas.size();
        let u = theme.unit(size);
        self.hits.clear();
        canvas.clear(c.background);

        let page_key = format!("{}:{:?}", setup.title(), setup.category);
        if page_key != self.page {
            self.page = page_key;
            self.scrolled = 0.0;
            self.follow = true;
        }

        // Top bar
        let bar = Rect::new(0.0, 0.0, size.0, 62.0 * u);
        canvas.fill(bar, c.panel);
        canvas.fill(Rect::new(0.0, bar.h - 1.0, bar.w, 1.0), c.high);
        self.hits.push((bar, Hit::TitleBarDrag));
        let gap = s.gap * u;
        let by = bar.y + bar.h / 2.0 + 7.0 * u;
        let head_icon = match setup.page {
            Page::Main => ui::GEAR,
            _ => ui::FOLDER_OPEN,
        };
        text.draw(canvas, (gap * 1.3, by), head_icon, 22.0 * u, Face::Icons, c.accent);
        text.draw(canvas, (gap * 1.3 + 30.0 * u, by), &setup.title(), 22.0 * u, Face::Bold, c.text);

        // Client-side window buttons (hidden in fullscreen and on Android).
        let right_edge = if !setup.facts.is_fullscreen && !setup.facts.android {
            let ([min_r, max_r, close_r], next_right) = crate::draw::draw_window_controls(
                canvas,
                text,
                bar,
                u,
                setup.facts.is_maximized,
                c,
            );
            self.hits.push((min_r, Hit::WinMinimize));
            self.hits.push((max_r, Hit::WinMaximize));
            self.hits.push((close_r, Hit::WinClose));
            next_right
        } else {
            bar.w - gap * 1.2
        };

        let back_label = if matches!(setup.page, Page::Main) { "Back to Library" } else { "Back" };
        let bw = text.width(back_label, 14.5 * u, Face::Bold) + 46.0 * u;
        let back_r = Rect::new(right_edge - bw, bar.y + 13.0 * u, bw, 36.0 * u);
        canvas.rounded(back_r, 9.0 * u, c.raised);
        text.draw(
            canvas,
            (back_r.x + 12.0 * u, back_r.y + 24.0 * u),
            ui::ARROW_LEFT,
            15.0 * u,
            Face::Icons,
            c.text,
        );
        text.draw(
            canvas,
            (back_r.x + 32.0 * u, back_r.y + 24.0 * u),
            back_label,
            14.5 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((back_r, Hit::Back));

        let bottom_h = 44.0 * u;
        let body = Rect::new(0.0, bar.h, size.0, size.1 - bar.h - bottom_h);

        if matches!(setup.page, Page::Main) {
            let side_w = (206.0 * u).min(body.w * 0.27);
            let side = Rect::new(gap, body.y + gap, side_w, body.h - gap * 2.0);
            let mut main_top = body.y + gap;
            let main_x = side.x + side.w + gap;
            let main_w = (body.w - side.w - gap * 3.0).max(200.0 * u);

            // Prominent "Restart Required to Apply" section whenever any restart-only setting flipped.
            if !setup.facts.restart_required.is_empty() {
                let warn = Rgba::hex(0xd99b26);
                let bh = 44.0 * u;
                let banner = Rect::new(main_x, main_top, main_w, bh);
                canvas.rounded(banner, 10.0 * u, warn.alpha(38));
                canvas.outline(banner, 10.0 * u, 1.5 * u, warn);
                let btn_w = 148.0 * u;
                let msg = format!(
                    "Restart required to apply: {}",
                    setup.facts.restart_required.join(", ")
                );
                let fit = text.fit(
                    &msg,
                    13.5 * u,
                    Face::Bold,
                    (banner.w - btn_w - 44.0 * u).max(80.0 * u),
                );
                text.draw(
                    canvas,
                    (banner.x + 12.0 * u, banner.y + banner.h * 0.64),
                    ui::WARNING,
                    16.0 * u,
                    Face::Icons,
                    warn,
                );
                text.draw(
                    canvas,
                    (banner.x + 34.0 * u, banner.y + banner.h * 0.64),
                    &fit,
                    13.5 * u,
                    Face::Bold,
                    warn,
                );
                let btn = Rect::new(
                    banner.x + banner.w - btn_w - 6.0 * u,
                    banner.y + 6.0 * u,
                    btn_w,
                    banner.h - 12.0 * u,
                );
                canvas.rounded(btn, 7.0 * u, warn);
                text.draw_centred(
                    canvas,
                    (btn.x + btn.w / 2.0, btn.y + btn.h * 0.66),
                    if setup.facts.android { "Close to Restart" } else { "Restart App Now" },
                    12.5 * u,
                    Face::Bold,
                    Rgba::hex(0x0b1017),
                );
                self.hits.push((btn, Hit::RestartApp));
                main_top += bh + 10.0 * u;
            }

            let main = Rect::new(
                main_x,
                main_top,
                main_w,
                (body.y + body.h - gap - main_top).max(160.0 * u),
            );
            self.draw_sidebar(canvas, text, theme, u, side, setup.category, setup.sidebar_focus);
            match setup.category {
                Category::Library => {
                    let rows = setup.rows(settings);
                    let sel = if setup.sidebar_focus { usize::MAX } else { setup.shown_chosen() };
                    self.draw_rows(canvas, text, theme, u, main, &rows, sel);
                }
                Category::Metadata => {
                    self.draw_metadata(canvas, text, theme, u, main, setup, settings)
                }
                Category::Controllers => {
                    self.draw_controllers(canvas, text, theme, u, main, setup, settings);
                }
                Category::Appearance => {
                    self.draw_appearance(canvas, text, theme, u, main, setup, settings);
                }
                Category::Cores => self.draw_cores(canvas, text, theme, u, main, setup, settings),
                Category::About => self.draw_about(canvas, text, theme, u, main, setup),
            }
        } else {
            // Focused sub-page (Folders, Browser, Regions)
            let width = (body.w - 2.0 * gap).min(860.0 * u);
            let left = (body.w - width) / 2.0;
            let mut top = body.y + gap;
            let about = setup.about();
            if !about.is_empty() {
                for line in text.wrap(&about, 14.5 * u, Face::Regular, width, 2) {
                    top += 20.0 * u;
                    text.draw(canvas, (left, top), &line, 14.5 * u, Face::Regular, c.dim);
                }
                top += 10.0 * u;
            }
            if let Some(browser) = setup.browser() {
                top = self.draw_location(canvas, text, theme, u, (left, top, width), browser);
            }
            let area = Rect::new(left, top, width, (body.y + body.h - top - gap).max(120.0 * u));
            let rows = setup.rows(settings);
            self.draw_rows(canvas, text, theme, u, area, &rows, setup.shown_chosen());
        }

        // Bottom bar with PromptFont glyphs
        let bbar = Rect::new(0.0, size.1 - bottom_h, size.0, bottom_h);
        canvas.fill(bbar, c.panel);
        canvas.fill(Rect::new(0.0, bbar.y, bbar.w, 1.0), c.high);
        let bby = bbar.y + bbar.h / 2.0 + 5.5 * u;
        if let Some(said) = &setup.said {
            let fitted = text.fit(said, 14.0 * u, Face::Bold, bbar.w - 40.0 * u);
            text.draw(canvas, (22.0 * u, bby), &fitted, 14.0 * u, Face::Bold, c.accent);
        } else {
            let mut hx = 22.0 * u;
            let hints: Vec<(&str, &str)> = match setup.page {
                Page::Main => vec![
                    (prompt::DPAD, "Left/Right Sidebar"),
                    (prompt::A, "Select / Change"),
                    (prompt::B, "Back"),
                ],
                Page::Browse(..) | Page::BrowseRoot(..) => vec![
                    (prompt::A, "Open"),
                    (prompt::X, "Use Folder"),
                    (prompt::Y, "Places"),
                    (prompt::B, "Back"),
                ],
                Page::Folders(_) => {
                    vec![(prompt::A, "Choose"), (prompt::X, "Remove"), (prompt::B, "Back")]
                }
                Page::Regions => vec![(prompt::A, "Move / Place"), (prompt::B, "Back")],
            };
            for (glyph, label) in hints {
                let gw = text.width(glyph, 16.0 * u, Face::Prompts);
                let lw = text.width(label, 14.0 * u, Face::Regular);
                text.draw(canvas, (hx, bby + 1.0 * u), glyph, 16.0 * u, Face::Prompts, c.accent);
                hx += gw + 6.0 * u;
                text.draw(canvas, (hx, bby), label, 14.0 * u, Face::Regular, c.dim);
                hx += lw + 20.0 * u;
            }
        }

        if let Some(confirm) = &setup.confirm {
            self.draw_confirm(canvas, text, theme, u, size, confirm);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_sidebar(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        active: Category,
        sidebar_focus: bool,
    ) {
        let c = &theme.colours;
        canvas.rounded(area, 14.0 * u, c.panel);
        if sidebar_focus {
            canvas.outline(area, 14.0 * u, 1.5 * u, c.accent.alpha(140));
        }
        let pad = 10.0 * u;
        let row_h = 46.0 * u;
        for (i, &cat) in Category::ALL.iter().enumerate() {
            let r = Rect::new(
                area.x + pad,
                area.y + pad + i as f32 * (row_h + 4.0 * u),
                area.w - pad * 2.0,
                row_h,
            );
            let is_active = cat == active;
            if is_active {
                canvas.rounded(r, 10.0 * u, if sidebar_focus { c.high } else { c.raised });
                canvas.rounded(
                    Rect::new(r.x, r.y + 8.0 * u, 4.0 * u, r.h - 16.0 * u),
                    2.0 * u,
                    c.accent,
                );
                if sidebar_focus {
                    canvas.outline(r, 10.0 * u, 1.5 * u, c.accent);
                }
            }
            let by = r.y + r.h * 0.65;
            let icon_col = if is_active { c.accent } else { c.dim };
            let txt_col = if is_active { c.text } else { c.dim };
            text.draw(canvas, (r.x + 14.0 * u, by), cat.icon(), 18.0 * u, Face::Icons, icon_col);
            text.draw(
                canvas,
                (r.x + 42.0 * u, by),
                cat.label(),
                15.5 * u,
                if is_active { Face::Bold } else { Face::Regular },
                txt_col,
            );
            self.hits.push((r, Hit::Category(cat)));
        }

        // Single main-menu "Restore Settings" button at the bottom of the sidebar (with confirm nag).
        let rst_h = 36.0 * u;
        let last_cat_y = area.y + pad + Category::ALL.len() as f32 * (row_h + 4.0 * u);
        if area.y + area.h - pad - rst_h > last_cat_y + 8.0 * u {
            let rr =
                Rect::new(area.x + pad, area.y + area.h - pad - rst_h, area.w - pad * 2.0, rst_h);
            canvas.rounded(rr, 8.0 * u, c.danger.alpha(28));
            canvas.outline(rr, 8.0 * u, 1.0 * u, c.danger.alpha(95));
            text.draw_centred(
                canvas,
                (rr.x + rr.w / 2.0, rr.y + rr.h * 0.65),
                "Restore Defaults",
                13.0 * u,
                Face::Bold,
                c.danger,
            );
            self.hits.push((rr, Hit::RestoreGeneralDefaults));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_metadata(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let c = &theme.colours;
        let mut y = area.y;

        // 1. REG-Vault 1,000 calls/day meter card
        let qh = 66.0 * u;
        let qcard = Rect::new(area.x, y, area.w, qh);
        canvas.rounded(qcard, 12.0 * u, c.panel);
        canvas.outline(qcard, 12.0 * u, 1.0 * u, c.high);
        let used = setup.facts.regvault_today;
        let limit = setup.facts.regvault_limit.max(1);
        let frac = (used as f32 / limit as f32).clamp(0.0, 1.0);
        let meter_col = if frac >= 0.95 {
            c.danger
        } else if frac >= 0.75 {
            Rgba::hex(0xd99b26)
        } else {
            c.accent
        };
        text.draw(
            canvas,
            (qcard.x + 14.0 * u, qcard.y + 26.0 * u),
            ui::INFO,
            18.0 * u,
            Face::Icons,
            meter_col,
        );
        text.draw(
            canvas,
            (qcard.x + 38.0 * u, qcard.y + 26.0 * u),
            "Default provider (REG-Vault) is limited to 1,000 API calls per day",
            14.5 * u,
            Face::Bold,
            c.text,
        );
        let count_lbl = format!("{used} / {limit} calls today");
        let cw = text.width(&count_lbl, 13.5 * u, Face::Bold);
        text.draw(
            canvas,
            (qcard.x + qcard.w - cw - 14.0 * u, qcard.y + 26.0 * u),
            &count_lbl,
            13.5 * u,
            Face::Bold,
            c.dim,
        );
        let track = Rect::new(qcard.x + 14.0 * u, qcard.y + 42.0 * u, qcard.w - 28.0 * u, 10.0 * u);
        canvas.rounded(track, 5.0 * u, c.raised);
        if frac > 0.0 {
            canvas.rounded(
                Rect::new(track.x, track.y, (track.w * frac).max(8.0 * u), track.h),
                5.0 * u,
                meter_col,
            );
        }
        y += qh + 12.0 * u;

        // 2. IGDB (Twitch OAuth2) User-Owned Account Card
        let igdb_h = 186.0 * u;
        let icard = Rect::new(area.x, y, area.w, igdb_h);
        canvas.rounded(icard, 12.0 * u, c.panel);
        canvas.outline(icard, 12.0 * u, 1.0 * u, c.high);
        let pad = 14.0 * u;
        text.draw(
            canvas,
            (icard.x + pad, icard.y + 26.0 * u),
            ui::KEY,
            18.0 * u,
            Face::Icons,
            c.accent,
        );
        text.draw(
            canvas,
            (icard.x + pad + 26.0 * u, icard.y + 26.0 * u),
            "IGDB Account (Your Own Twitch App Credentials)",
            15.5 * u,
            Face::Bold,
            c.text,
        );
        let tip = text.fit(
            "Register a Confidential app at dev.twitch.tv/console/apps (Redirect: http://localhost) and enter ID + Secret below.",
            12.5 * u,
            Face::Regular,
            icard.w - pad * 2.0,
        );
        text.draw(
            canvas,
            (icard.x + pad, icard.y + 46.0 * u),
            &tip,
            12.5 * u,
            Face::Regular,
            c.dim,
        );

        let label_w = 110.0 * u;
        let paste_w = 72.0 * u;
        let input_w = (icard.w - pad * 2.0 - label_w - paste_w - 48.0 * u).max(120.0 * u);

        // Client ID input + Paste button
        let iy1 = icard.y + 60.0 * u;
        let f_id = setup.igdb_focus == Some(IgdbField::ClientId);
        text.draw(
            canvas,
            (icard.x + pad, iy1 + 22.0 * u),
            "Client ID",
            13.5 * u,
            Face::Bold,
            if f_id { c.accent } else { c.dim },
        );
        let id_box = Rect::new(icard.x + pad + label_w, iy1, input_w, 32.0 * u);
        canvas.rounded(id_box, 7.0 * u, c.raised);
        canvas.outline(
            id_box,
            7.0 * u,
            if f_id { 2.0 * u } else { 1.0 * u },
            if f_id { c.accent } else { c.high },
        );
        let id_txt = if setup.igdb_client_id.is_empty() {
            "Click & Ctrl+V or press Paste...".to_owned()
        } else {
            text.fit(&setup.igdb_client_id, 14.0 * u, Face::Regular, id_box.w - 20.0 * u)
        };
        let tw1 = text.draw(
            canvas,
            (id_box.x + 10.0 * u, id_box.y + 21.0 * u),
            &id_txt,
            14.0 * u,
            Face::Regular,
            if setup.igdb_client_id.is_empty() { c.dim } else { c.text },
        );
        if f_id {
            let cx = if setup.igdb_client_id.is_empty() {
                id_box.x + 10.0 * u
            } else {
                id_box.x + 12.0 * u + tw1
            };
            canvas.fill(Rect::new(cx, id_box.y + 7.0 * u, 2.0 * u, 18.0 * u), c.accent);
        }
        self.hits.push((id_box, Hit::IgdbField(IgdbField::ClientId)));

        let paste1 = Rect::new(id_box.x + id_box.w + 8.0 * u, iy1, paste_w, 32.0 * u);
        canvas.rounded(paste1, 7.0 * u, c.raised);
        text.draw(
            canvas,
            (paste1.x + 8.0 * u, paste1.y + 21.0 * u),
            ui::PASTE,
            14.0 * u,
            Face::Icons,
            c.accent,
        );
        text.draw(
            canvas,
            (paste1.x + 26.0 * u, paste1.y + 21.0 * u),
            "Paste",
            12.5 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((paste1, Hit::IgdbPaste(IgdbField::ClientId)));

        // Client Secret input + Paste + Eye toggle
        let iy2 = iy1 + 40.0 * u;
        let f_sec = setup.igdb_focus == Some(IgdbField::ClientSecret);
        text.draw(
            canvas,
            (icard.x + pad, iy2 + 22.0 * u),
            "Client Secret",
            13.5 * u,
            Face::Bold,
            if f_sec { c.accent } else { c.dim },
        );
        let sec_box = Rect::new(icard.x + pad + label_w, iy2, input_w, 32.0 * u);
        canvas.rounded(sec_box, 7.0 * u, c.raised);
        canvas.outline(
            sec_box,
            7.0 * u,
            if f_sec { 2.0 * u } else { 1.0 * u },
            if f_sec { c.accent } else { c.high },
        );
        let sec_shown = if setup.igdb_client_secret.is_empty() {
            "Click & Ctrl+V or press Paste...".to_owned()
        } else if setup.show_secret {
            text.fit(&setup.igdb_client_secret, 14.0 * u, Face::Regular, sec_box.w - 20.0 * u)
        } else {
            creds::mask(&setup.igdb_client_secret)
        };
        let tw2 = text.draw(
            canvas,
            (sec_box.x + 10.0 * u, sec_box.y + 21.0 * u),
            &sec_shown,
            14.0 * u,
            Face::Regular,
            if setup.igdb_client_secret.is_empty() { c.dim } else { c.text },
        );
        if f_sec {
            let cx = if setup.igdb_client_secret.is_empty() {
                sec_box.x + 10.0 * u
            } else {
                sec_box.x + 12.0 * u + tw2
            };
            canvas.fill(Rect::new(cx, sec_box.y + 7.0 * u, 2.0 * u, 18.0 * u), c.accent);
        }
        self.hits.push((sec_box, Hit::IgdbField(IgdbField::ClientSecret)));

        let paste2 = Rect::new(sec_box.x + sec_box.w + 8.0 * u, iy2, paste_w, 32.0 * u);
        canvas.rounded(paste2, 7.0 * u, c.raised);
        text.draw(
            canvas,
            (paste2.x + 8.0 * u, paste2.y + 21.0 * u),
            ui::PASTE,
            14.0 * u,
            Face::Icons,
            c.accent,
        );
        text.draw(
            canvas,
            (paste2.x + 26.0 * u, paste2.y + 21.0 * u),
            "Paste",
            12.5 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((paste2, Hit::IgdbPaste(IgdbField::ClientSecret)));

        let eye_r = Rect::new(paste2.x + paste2.w + 8.0 * u, iy2, 32.0 * u, 32.0 * u);
        canvas.rounded(eye_r, 7.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (eye_r.x + eye_r.w / 2.0, eye_r.y + 22.0 * u),
            if setup.show_secret { ui::EYE_SLASH } else { ui::EYE },
            16.0 * u,
            Face::Icons,
            c.text,
        );
        self.hits.push((eye_r, Hit::IgdbReveal));

        // Test & Save button + live status
        let iy3 = iy2 + 42.0 * u;
        let test_w = 188.0 * u;
        let test_r = Rect::new(icard.x + pad, iy3, test_w, 32.0 * u);
        canvas.rounded(test_r, 8.0 * u, c.accent);
        let tlabel = if setup.igdb_testing { "Testing..." } else { "Test & Save Connection" };
        text.draw_centred(
            canvas,
            (test_r.x + test_r.w / 2.0, test_r.y + 21.0 * u),
            tlabel,
            13.5 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((test_r, Hit::IgdbTest));

        if let Some((ok, msg)) = &setup.igdb_status {
            let sx = test_r.x + test_r.w + 14.0 * u;
            let st_col = if *ok { Rgba::hex(0x2f8f50) } else { c.danger };
            let icon = if *ok { ui::CHECK_CIRCLE } else { ui::WARNING };
            text.draw(canvas, (sx, iy3 + 21.0 * u), icon, 16.0 * u, Face::Icons, st_col);
            let fitted = text.fit(
                msg,
                13.0 * u,
                Face::Regular,
                (icard.x + icard.w - pad - sx - 24.0 * u).max(60.0 * u),
            );
            text.draw(
                canvas,
                (sx + 22.0 * u, iy3 + 21.0 * u),
                &fitted,
                13.0 * u,
                Face::Regular,
                st_col,
            );
        }

        y += igdb_h + 12.0 * u;

        // 3. Scrollable provider & manual scrape rows
        let rows_area = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(100.0 * u));
        let rows = setup.rows(settings);
        let sel = if setup.sidebar_focus { usize::MAX } else { setup.shown_chosen() };
        self.draw_rows(canvas, text, theme, u, rows_area, &rows, sel);
    }

    /// Dual-mode Controller Setup GUI + RetroArch-parity Hotkeys & Combos tab.
    #[allow(clippy::too_many_arguments)]
    fn draw_controllers(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let mut chits = Vec::new();
        controllers_view::draw(
            canvas,
            text,
            theme,
            u,
            area,
            setup.controller_tab,
            &settings.ports,
            &setup.live_pads,
            &setup.controller_editor,
            &mut self.art,
            setup.sidebar_focus,
            &mut chits,
        );
        for (r, h) in chits {
            self.hits.push((r, Hit::Ctrl(h)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_appearance(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let c = &theme.colours;
        let mut y = area.y;

        // Collection Layout visual cards
        text.draw(
            canvas,
            (area.x + 4.0 * u, y + 16.0 * u),
            "COLLECTION VIEW PRESET",
            12.5 * u,
            Face::Bold,
            c.dim,
        );
        y += 26.0 * u;
        let gap = 10.0 * u;
        let card_w = (area.w - gap * 3.0) / 4.0;
        let card_h = 84.0 * u;
        for (i, &layout) in Layout::ALL.iter().enumerate() {
            let r = Rect::new(area.x + i as f32 * (card_w + gap), y, card_w, card_h);
            let active = settings.view == layout;
            canvas.rounded(r, 12.0 * u, if active { c.raised } else { c.panel });
            canvas.outline(
                r,
                12.0 * u,
                if active { 2.0 * u } else { 1.0 * u },
                if active { c.accent } else { c.high },
            );
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, r.y + 40.0 * u),
                layout.icon(),
                26.0 * u,
                Face::Icons,
                if active { c.accent } else { c.dim },
            );
            let lbl = text.fit(layout.label(), 13.0 * u, Face::Bold, r.w - 12.0 * u);
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, r.y + 68.0 * u),
                &lbl,
                13.0 * u,
                Face::Bold,
                if active { c.text } else { c.dim },
            );
            self.hits.push((r, Hit::PickLayout(layout)));
        }
        y += card_h + 22.0 * u;

        // Color Scheme swatch cards
        text.draw(
            canvas,
            (area.x + 4.0 * u, y + 16.0 * u),
            "COLOR SCHEME",
            12.5 * u,
            Face::Bold,
            c.dim,
        );
        y += 26.0 * u;
        let sw_h = 74.0 * u;
        for (i, &scheme) in ColorScheme::ALL.iter().enumerate() {
            let r = Rect::new(area.x + i as f32 * (card_w + gap), y, card_w, sw_h);
            let st = scheme.theme();
            let active = settings.scheme == scheme;
            canvas.rounded(r, 12.0 * u, c.panel);
            canvas.outline(
                r,
                12.0 * u,
                if active { 2.0 * u } else { 1.0 * u },
                if active { c.accent } else { c.high },
            );
            // Three swatch circles: background, panel, accent
            let sy = r.y + 26.0 * u;
            canvas.circle((r.x + r.w * 0.30, sy), 11.0 * u, st.colours.background);
            canvas.ring((r.x + r.w * 0.30, sy), 11.0 * u, 1.0 * u, c.high);
            canvas.circle((r.x + r.w * 0.50, sy), 11.0 * u, st.colours.panel);
            canvas.ring((r.x + r.w * 0.50, sy), 11.0 * u, 1.0 * u, c.high);
            canvas.circle((r.x + r.w * 0.70, sy), 11.0 * u, st.colours.accent);
            let lbl = text.fit(scheme.label(), 13.0 * u, Face::Bold, r.w - 12.0 * u);
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, r.y + 58.0 * u),
                &lbl,
                13.0 * u,
                Face::Bold,
                if active { c.text } else { c.dim },
            );
            self.hits.push((r, Hit::PickScheme(scheme)));
        }
        y += sw_h + 18.0 * u;

        let rows_area = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(80.0 * u));
        let rows = setup.rows(settings);
        self.draw_rows(canvas, text, theme, u, rows_area, &rows, setup.shown_chosen());
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_cores(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let c = &theme.colours;
        let ok_col = Rgba::hex(0x34c759);
        canvas.rounded(area, 12.0 * u, c.panel);
        canvas.outline(area, 12.0 * u, 1.0 * u, c.high);
        let pad = 18.0 * u;
        let mut y = area.y + 16.0 * u;

        // Top Chromium-style auto-update status bar
        let banner = Rect::new(area.x + pad, y, area.w - pad * 2.0, 44.0 * u);
        canvas.rounded(banner, 9.0 * u, c.raised);
        let warn_col = Rgba::hex(0xd99b26);
        let (icon, status_text, status_col) = match &setup.facts.core_snapshot.phase {
            crate::cores::UpdatePhase::Checking => {
                (ui::REFRESH, "Checking emuforge.org for core updates...".into(), c.accent)
            }
            crate::cores::UpdatePhase::Updating { current, done, total } => (
                ui::CLOUD_DOWN,
                format!("Updating {current} ({} of {total})...", done + 1),
                c.accent,
            ),
            crate::cores::UpdatePhase::UpToDate { count } if *count > 0 => {
                (ui::CHECK_CIRCLE, format!("All {count} installed cores are up to date"), ok_col)
            }
            crate::cores::UpdatePhase::NeedsAttention { installed, issues } => (
                ui::WARNING,
                if *issues == 1 {
                    format!("{installed} installed, 1 core unavailable or failed")
                } else {
                    format!("{installed} installed, {issues} cores unavailable or failed")
                },
                warn_col,
            ),
            crate::cores::UpdatePhase::Offline(why) => {
                (ui::WARNING, format!("Offline ({why}) - installed cores still run"), c.dim)
            }
            _ => (
                ui::CPU,
                "Cores download automatically for your detected game folders".into(),
                c.text,
            ),
        };
        let bby = banner.y + banner.h * 0.64;
        text.draw(canvas, (banner.x + 12.0 * u, bby), icon, 17.0 * u, Face::Icons, status_col);
        let btn_w = 108.0 * u;
        let fit = text.fit(
            &status_text,
            13.5 * u,
            Face::Bold,
            (banner.w - btn_w - 48.0 * u).max(80.0 * u),
        );
        text.draw(canvas, (banner.x + 36.0 * u, bby), &fit, 13.5 * u, Face::Bold, status_col);

        if !setup.facts.android {
            let chk_r = Rect::new(
                banner.x + banner.w - btn_w - 6.0 * u,
                banner.y + 6.0 * u,
                btn_w,
                banner.h - 12.0 * u,
            );
            canvas.rounded(chk_r, 7.0 * u, c.accent);
            text.draw_centred(
                canvas,
                (chk_r.x + chk_r.w / 2.0, chk_r.y + chk_r.h * 0.66),
                "Check Now",
                12.5 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((chk_r, Hit::CheckCoreUpdates));
        }

        y += banner.h + 14.0 * u;
        text.draw(
            canvas,
            (area.x + pad, y + 12.0 * u),
            "EMULATOR CORES",
            12.0 * u,
            Face::Bold,
            c.dim,
        );
        y += 22.0 * u;

        let list_bottom = area.y + area.h - 42.0 * u;
        let row_h = 38.0 * u;
        // Prioritize installed or owned systems first so the player's systems are always visible.
        let mut order: Vec<usize> = (0..SYSTEMS.len()).collect();
        order.sort_by_key(|&i| {
            let installed = SYSTEMS[i].cores.first().is_some_and(|p| p.is_installed());
            let owned = setup.facts.owned_systems.contains(&i);
            (!installed, !owned, i)
        });

        for (shown_idx, i) in order.into_iter().enumerate() {
            let row = Rect::new(area.x + pad, y, area.w - pad * 2.0, row_h);
            if row.y + row.h > list_bottom {
                break;
            }
            let sys = &SYSTEMS[i];
            if shown_idx.is_multiple_of(2) {
                canvas.rounded(row, 8.0 * u, c.raised.alpha(120));
            }
            let by = row.y + 24.0 * u;
            canvas.circle((row.x + 14.0 * u, row.y + row.h / 2.0), 5.0 * u, c.system(i));
            let name_fit = text.fit(sys.name, 14.0 * u, Face::Bold, row.w * 0.38);
            text.draw(canvas, (row.x + 28.0 * u, by), &name_fit, 14.0 * u, Face::Bold, c.text);

            let emu_id = sys.emulator_id();
            let loaded = emu_id.and_then(crate::cores::loaded);
            let core_state = emu_id.and_then(|id| setup.facts.core_snapshot.cores.get(id));
            let mut rx = row.x + row.w - 10.0 * u;

            // Post-download Stable / Nightly channel toggle button (desktop only, once installed)
            if let (Some(id), Some(_found)) = (emu_id, loaded)
                && !setup.facts.android
            {
                let ch = settings.channel_for(id);
                let ch_lbl = format!("{}  <>", ch.label());
                let cw = 96.0 * u;
                let cr = Rect::new(rx - cw, row.y + 5.0 * u, cw, row.h - 10.0 * u);
                let bg = if ch == crate::cores::Channel::Nightly {
                    Rgba::hex(0xd99b26).alpha(55)
                } else {
                    c.panel
                };
                canvas.rounded(cr, 6.0 * u, bg);
                canvas.outline(cr, 6.0 * u, 1.0 * u, c.high);
                text.draw_centred(
                    canvas,
                    (cr.x + cr.w / 2.0, by - 1.0 * u),
                    &ch_lbl,
                    12.0 * u,
                    Face::Bold,
                    c.text,
                );
                self.hits.push((cr, Hit::SwitchCoreChannel(i)));
                rx = cr.x - 10.0 * u;
            }

            let (badge_icon, badge_txt, badge_col) = if let Some(found) = loaded {
                let tag = core_state
                    .and_then(|s| s.installed.as_ref())
                    .map(|m| m.tag.clone())
                    .unwrap_or_else(|| found.version.clone());
                (Some(ui::CHECK_CIRCLE), format!("{} {tag}", found.name), ok_col)
            } else if core_state.is_some_and(|s| s.updating) {
                (Some(ui::CLOUD_DOWN), "Downloading...".into(), c.accent)
            } else if let Some(err) = core_state.and_then(|s| s.error.as_deref()) {
                (Some(ui::WARNING), err.to_owned(), warn_col)
            } else if let Some(id) = emu_id {
                let owned = setup.facts.owned_systems.contains(&i);
                let txt = if owned {
                    format!("{id} (waiting to download)")
                } else {
                    format!("{id} (downloads when games are found)")
                };
                (None, txt, c.dim)
            } else {
                let names: Vec<String> = sys.cores.iter().map(|p| p.name()).collect();
                (None, names.join(" / "), c.dim)
            };

            let bw = text.width(&badge_txt, 13.0 * u, Face::Regular);
            let iw = badge_icon.map_or(0.0, |ic| text.width(ic, 14.0 * u, Face::Icons) + 5.0 * u);
            let bx = (rx - bw - iw).max(row.x + row.w * 0.42);
            if let Some(ic) = badge_icon {
                text.draw(canvas, (bx, by), ic, 14.0 * u, Face::Icons, badge_col);
            }
            let bfit = text.fit(&badge_txt, 13.0 * u, Face::Regular, (rx - bx - iw).max(40.0 * u));
            text.draw(canvas, (bx + iw, by), &bfit, 13.0 * u, Face::Regular, badge_col);
            y += row_h + 4.0 * u;
        }

        let lr = settings
            .libretro
            .as_ref()
            .map(|p| format!("Libretro cores folder: {}", p.display()))
            .unwrap_or_else(|| {
                "Libretro cores folder: not set (pass --libretro DIR or add libretro = DIR in settings.txt)"
                    .into()
            });
        let fitted = text.fit(&lr, 12.5 * u, Face::Regular, area.w - pad * 2.0);
        text.draw(
            canvas,
            (area.x + pad, area.y + area.h - 18.0 * u),
            &fitted,
            12.5 * u,
            Face::Regular,
            c.dim,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_about(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
    ) {
        let c = &theme.colours;
        canvas.rounded(area, 12.0 * u, c.panel);
        canvas.outline(area, 12.0 * u, 1.0 * u, c.high);
        let pad = 22.0 * u;
        let mut y = area.y + 36.0 * u;
        text.draw(canvas, (area.x + pad, y), "emuforge Frontend", 22.0 * u, Face::Bold, c.text);
        y += 26.0 * u;
        let lines = [
            format!(
                "Version {}  -  {} emulator cores loaded",
                env!("CARGO_PKG_VERSION"),
                crate::cores::all_loaded().len()
            ),
            "Need help or found a bug? Report it on GitHub or contribute fixes using emuforge/harness.".into(),
            "All game files stay on your machine and are never modified or uploaded.".into(),
        ];
        for line in lines {
            for wrapped in text.wrap(&line, 14.0 * u, Face::Regular, area.w - pad * 2.0, 2) {
                text.draw(canvas, (area.x + pad, y), &wrapped, 14.0 * u, Face::Regular, c.dim);
                y += 20.0 * u;
            }
            y += 6.0 * u;
        }

        // Action links: GitHub Bug / Help / Contribute
        y += 4.0 * u;
        let mut bx = area.x + pad;
        for (label, url, accent) in [
            ("Report Bug on GitHub", "https://github.com/emuforge/frontend/issues/new", true),
            (
                "Get Help & Contribute (emuforge/harness)",
                "https://github.com/emuforge/harness",
                false,
            ),
            ("emuforge.org", "https://emuforge.org", false),
        ] {
            let bw = text.width(label, 13.0 * u, Face::Bold) + 24.0 * u;
            if bx + bw > area.x + area.w - pad {
                break;
            }
            let r = Rect::new(bx, y, bw, 34.0 * u);
            canvas.rounded(r, 8.0 * u, if accent { c.accent } else { c.raised });
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, r.y + r.h * 0.65),
                label,
                13.0 * u,
                Face::Bold,
                if accent { c.on_accent } else { c.text },
            );
            self.hits.push((r, Hit::OpenUrl(url)));
            bx += bw + 10.0 * u;
        }
        y += 46.0 * u;

        // Pending compatibility & bug reports saved during gameplay
        if !setup.facts.pending_reports.is_empty() {
            text.draw(
                canvas,
                (area.x + pad, y),
                &format!("SAVED REPORTS TO FILE ON GITHUB ({})", setup.facts.pending_reports.len()),
                12.5 * u,
                Face::Bold,
                c.accent,
            );
            y += 14.0 * u;
            for (idx, rep) in setup.facts.pending_reports.iter().enumerate() {
                let row = Rect::new(area.x + pad, y, area.w - pad * 2.0, 38.0 * u);
                if row.y + row.h > area.y + area.h - 48.0 * u {
                    break;
                }
                canvas.rounded(row, 8.0 * u, c.raised);
                let title =
                    format!("{} ({}) -> {}", rep.game_title, rep.emulator, rep.reported.label());
                let fit = text.fit(&title, 13.5 * u, Face::Bold, row.w - 150.0 * u);
                text.draw(
                    canvas,
                    (row.x + 12.0 * u, row.y + 24.0 * u),
                    &fit,
                    13.5 * u,
                    Face::Bold,
                    c.text,
                );
                let fw = 122.0 * u;
                let fr =
                    Rect::new(row.x + row.w - fw - 6.0 * u, row.y + 5.0 * u, fw, row.h - 10.0 * u);
                canvas.rounded(fr, 6.0 * u, c.accent);
                text.draw_centred(
                    canvas,
                    (fr.x + fr.w / 2.0, fr.y + fr.h * 0.66),
                    "File on GitHub",
                    12.5 * u,
                    Face::Bold,
                    c.on_accent,
                );
                self.hits.push((fr, Hit::FilePendingReport(idx)));
                y += 42.0 * u;
            }
        }

        let credits = "Fonts & Icons: Noto Sans (SIL OFL 1.1), PromptFont (SIL OFL 1.1), Phosphor Icons (MIT). SQLite (public domain).";
        let fit = text.fit(credits, 12.5 * u, Face::Regular, area.w - pad * 2.0);
        text.draw(
            canvas,
            (area.x + pad, area.y + area.h - 18.0 * u),
            &fit,
            12.5 * u,
            Face::Regular,
            c.dim,
        );
    }

    fn draw_location(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        (left, top, width): (f32, f32, f32),
        browser: &crate::browse::Browser,
    ) -> f32 {
        let c = &theme.colours;
        let h = 44.0 * u;
        let bar = Rect::new(left, top, width, h);
        canvas.rounded(bar, 10.0 * u, c.panel);
        let by = bar.y + bar.h * 0.66;
        let mut right = bar.x + bar.w - 8.0 * u;
        for (label, hit, accent) in
            [("Use This Folder", Hit::Use, true), ("Places", Hit::Places, false)]
        {
            let bw = text.width(label, 13.5 * u, Face::Bold) + 24.0 * u;
            let r = Rect::new(right - bw, bar.y + 6.0 * u, bw, bar.h - 12.0 * u);
            canvas.rounded(r, 7.0 * u, if accent { c.accent } else { c.raised });
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, by - 1.0 * u),
                label,
                13.5 * u,
                Face::Bold,
                if accent { c.on_accent } else { c.text },
            );
            self.hits.push((r, hit));
            right = r.x - 8.0 * u;
        }
        let loc = if !browser.typed.is_empty() {
            browser.typed.clone()
        } else {
            browser.at.as_ref().map_or_else(|| "Places".into(), |p| p.display().to_string())
        };
        let fitted =
            text.fit(&loc, 14.5 * u, Face::Regular, (right - bar.x - 24.0 * u).max(60.0 * u));
        text.draw(canvas, (bar.x + 14.0 * u, by), &fitted, 14.5 * u, Face::Regular, c.text);
        top + h + 10.0 * u
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_rows(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        rows: &[Row],
        chosen: usize,
    ) {
        let c = &theme.colours;
        let row_h = 48.0 * u;
        let head_h = 30.0 * u;
        let height = |r: &Row| if r.kind == Kind::Heading { head_h } else { row_h };
        let starts: Vec<f32> = rows
            .iter()
            .scan(0.0, |y, r| Some(std::mem::replace(y, *y + height(r) + 4.0 * u)))
            .collect();
        let whole: f32 = rows.iter().map(|r| height(r) + 4.0 * u).sum();
        if self.follow
            && let Some(&start) = starts.get(chosen)
        {
            let h = height(&rows[chosen]);
            if start < self.scrolled {
                self.scrolled = start;
            } else if start + h > self.scrolled + area.h {
                self.scrolled = start + h - area.h;
            }
        }
        self.scrolled = self.scrolled.clamp(0.0, (whole - area.h).max(0.0));
        canvas.clip(area);
        for (at, row) in rows.iter().enumerate() {
            let y = area.y + starts[at] - self.scrolled;
            let h = height(row);
            if y + h < area.y || y > area.y + area.h {
                continue;
            }
            let rect = Rect::new(area.x, y, area.w, h);
            if row.kind == Kind::Heading {
                text.draw(
                    canvas,
                    (rect.x + 6.0 * u, rect.y + 22.0 * u),
                    &row.label,
                    12.5 * u,
                    Face::Bold,
                    c.dim,
                );
                continue;
            }
            let sel = at == chosen;
            canvas.rounded(rect, 10.0 * u, if sel { c.raised } else { c.panel });
            if sel {
                canvas.outline(rect, 10.0 * u, 1.5 * u, c.accent);
            }
            let by = rect.y + rect.h * 0.64;
            let mut lx = rect.x + 14.0 * u;
            if let Some(ic) = row.icon {
                text.draw(
                    canvas,
                    (lx, by),
                    ic,
                    17.0 * u,
                    Face::Icons,
                    if sel { c.accent } else { c.dim },
                );
                lx += 28.0 * u;
            }
            let mut rx = rect.x + rect.w - 14.0 * u;
            match row.kind {
                Kind::Switch(on) => {
                    let sw_w = 42.0 * u;
                    let sw_h = 22.0 * u;
                    let sw = Rect::new(rx - sw_w, rect.y + (rect.h - sw_h) / 2.0, sw_w, sw_h);
                    canvas.rounded(sw, sw_h / 2.0, if on { c.accent } else { c.high });
                    let kx = if on { sw.x + sw.w - sw_h / 2.0 } else { sw.x + sw_h / 2.0 };
                    canvas.circle((kx, sw.y + sw_h / 2.0), sw_h * 0.36, Rgba::hex(0xffffff));
                    rx = sw.x - 10.0 * u;
                }
                Kind::Opens => {
                    text.draw(
                        canvas,
                        (rx - 14.0 * u, by),
                        ui::CARET_RIGHT,
                        15.0 * u,
                        Face::Icons,
                        c.dim,
                    );
                    rx -= 22.0 * u;
                }
                Kind::Folder => {
                    let rw = 82.0 * u;
                    let rr = Rect::new(rx - rw, rect.y + 8.0 * u, rw, rect.h - 16.0 * u);
                    canvas.rounded(rr, 7.0 * u, c.danger.alpha(35));
                    text.draw_centred(
                        canvas,
                        (rr.x + rr.w / 2.0, by - 1.0 * u),
                        "Remove",
                        13.0 * u,
                        Face::Bold,
                        c.danger,
                    );
                    self.hits.push((rr, Hit::Row(at, Part::Remove)));
                    rx = rr.x - 10.0 * u;
                }
                Kind::Region(rank, held) => {
                    let bw = 28.0 * u;
                    let dn = Rect::new(rx - bw, rect.y + 9.0 * u, bw, rect.h - 18.0 * u);
                    let up =
                        Rect::new(dn.x - bw - 6.0 * u, rect.y + 9.0 * u, bw, rect.h - 18.0 * u);
                    canvas.rounded(up, 6.0 * u, c.raised);
                    canvas.rounded(dn, 6.0 * u, c.raised);
                    text.draw_centred(
                        canvas,
                        (up.x + bw / 2.0, by - 1.0 * u),
                        "▲",
                        11.0 * u,
                        Face::Bold,
                        c.text,
                    );
                    text.draw_centred(
                        canvas,
                        (dn.x + bw / 2.0, by - 1.0 * u),
                        "▼",
                        11.0 * u,
                        Face::Bold,
                        c.text,
                    );
                    self.hits.push((up, Hit::Row(at, Part::Up)));
                    self.hits.push((dn, Hit::Row(at, Part::Down)));
                    rx = up.x - 12.0 * u;
                    let badge = if held { format!("#{rank} (moving)") } else { format!("#{rank}") };
                    let bw2 = text.width(&badge, 13.0 * u, Face::Bold);
                    text.draw(
                        canvas,
                        (rx - bw2, by),
                        &badge,
                        13.0 * u,
                        Face::Bold,
                        if held { c.accent } else { c.dim },
                    );
                    rx -= bw2 + 12.0 * u;
                }
                _ => {}
            }
            if !row.value.is_empty() {
                let vw = text.width(&row.value, 14.0 * u, Face::Regular);
                let val_fit =
                    text.fit(&row.value, 14.0 * u, Face::Regular, (rect.w * 0.42).max(80.0 * u));
                let fw = vw.min(rect.w * 0.42);
                text.draw(canvas, (rx - fw, by), &val_fit, 14.0 * u, Face::Regular, c.dim);
                rx -= fw + 14.0 * u;
            }
            let lbl = text.fit(&row.label, 15.5 * u, Face::Regular, (rx - lx).max(60.0 * u));
            text.draw(canvas, (lx, by), &lbl, 15.5 * u, Face::Regular, c.text);
            self.hits.push((rect, Hit::Row(at, Part::Row)));
        }
        canvas.unclip();
    }

    fn draw_confirm(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        size: (f32, f32),
        confirm: &crate::setup::Confirm,
    ) {
        let c = &theme.colours;
        let full = Rect::new(0.0, 0.0, size.0, size.1);
        canvas.fill(full, c.shade);
        self.hits.push((full, Hit::Outside));
        let w = (460.0 * u).min(size.0 - 32.0 * u);
        let h = 186.0 * u;
        let panel = Rect::new((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h);
        canvas.rounded(panel, 16.0 * u, c.panel);
        canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);
        self.hits.push((panel, Hit::Panel));

        let pad = 22.0 * u;
        let q = text.fit(&confirm.question, 19.0 * u, Face::Bold, w - pad * 2.0);
        text.draw(canvas, (panel.x + pad, panel.y + 42.0 * u), &q, 19.0 * u, Face::Bold, c.text);
        let d = text.fit(&confirm.detail, 14.5 * u, Face::Regular, w - pad * 2.0);
        text.draw(canvas, (panel.x + pad, panel.y + 74.0 * u), &d, 14.5 * u, Face::Regular, c.dim);

        let bw = (w - pad * 2.0 - 12.0 * u) / 2.0;
        let by = panel.y + h - 54.0 * u;
        for (i, (label, yes, bg)) in [
            (confirm.no_label, false, if !confirm.yes { c.accent } else { c.raised }),
            (confirm.yes_label, true, if confirm.yes { c.danger } else { c.raised }),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::new(panel.x + pad + i as f32 * (bw + 12.0 * u), by, bw, 36.0 * u);
            canvas.rounded(r, 9.0 * u, bg);
            let fg = if (yes && confirm.yes) || (!yes && !confirm.yes) {
                Rgba::hex(0xffffff)
            } else {
                c.text
            };
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, r.y + 23.0 * u),
                label,
                15.0 * u,
                Face::Bold,
                fg,
            );
            self.hits.push((r, Hit::Answer(yes)));
        }
    }
}

#[allow(dead_code)]
fn _unused_type_check(_: Type) {}
