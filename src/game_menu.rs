//! **The menu over a game**: the front end's own, in its look, made from what the game's session
//! gives (forge-app's `control::Control`):
//! - **Save States** right at the top: a visual 2x5 thumbnail grid with Save/Load mode toggle,
//!   timestamps, and slot deletion (`Control::delete_slot`).
//! - **Game Saves (SRM / Memory)**: multi-save backup profiles, restore, export, and import
//!   (including RetroArch RTC trailer normalization).
//! - **Scoped Controls**: interactive console controller SVG diagram with live gamepad highlights,
//!   Guided "Map All Buttons" wizard, and instant live reload (`Control::reload_controls`).
//! - **Categorized Settings**: frontend-grouped `Video`, `Audio`, `System`, `Enhancements`, and
//!   `Input` pages (cores still expose one flat list per Commandment 5) with descriptions and
//!   3-tier Core Default vs Per-Game overrides.
//! - **Report Compatibility / Bug**: checks the game's current hub status, lets the player pick a
//!   new stage or report a bug, and either saves the report to file later or opens a pre-filled
//!   GitHub issue URL immediately.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Instant;

use forge_app::control::{Control, Target};
use forge_app::session::SettingNow;
use forge_app::shell::{
    Button, DisplayMetrics, DragPhase, GameMenu, InputSource, MenuFlow, PadSnapshot, Point,
};
use forge_app::touch_controls::{
    ScreenPlacement, TouchLayout, TouchMode, TouchOrientation, ViewportLayout, canonical_system,
    compute_viewport_for, console_theme, render_rgba, render_rgba_over,
};
use forge_menu::{SLOTS, Values};

use crate::controllers::{Capture, ControlUiMode, ControllerEditor};
use crate::controllers_view::{self, ControllerArt, CtrlHit};
use crate::core_settings::{self, SettingCategory};
use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::icons::{prompt, ui};
use crate::mobile::{FrameMetrics, Overscroll};
use crate::report::{self, CompatStage, PendingReport, ReportKind};
use crate::saves::{self, SaveBackup};
use crate::setup::MobileCtrlTab;
use crate::theme::{DARK, THEME, Theme};

/// A page of the in-game pause menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Resume, Save States, Game Saves, Controls, settings categories, Report, Reset, Quit.
    Main,
    /// Save and load save states across all 10 slots.
    SaveStates,
    /// Battery / memory card save backup, restore, export, and import.
    GameSaves,
    /// Controller and keyboard button mapping for this console.
    Controls,
    /// Settings for one category (Video, Audio, System, Enhancements, Input).
    Settings(SettingCategory),
    /// Compatibility and bug reporting.
    Report,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Main => "Paused",
            Self::SaveStates => "Save States",
            Self::GameSaves => "Game Saves",
            Self::Controls => "Controls",
            Self::Settings(cat) => cat.label(),
            Self::Report => "Report Compatibility / Bug",
        }
    }

    fn has_slots(self) -> bool {
        self == Self::SaveStates
    }
}

/// What is asked before it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Soft reset the game.
    SoftReset,
    /// Hard power cycle the console.
    HardReset,
    /// Quit the game, back to the library.
    Quit,
    /// Delete a save state slot.
    DeleteSlot(usize),
    /// Restore all game overrides back to the core's Default profile.
    RestoreAllSettings,
    /// Restore this game's controller bindings back to the active profile/Default.
    RestoreControls,
    /// Save compatibility/bug report for later vs file now on GitHub.
    ReportAction(ReportKind, CompatStage),
}

impl Ask {
    fn question(self) -> String {
        match self {
            Self::SoftReset => "Soft reset the game?".into(),
            Self::HardReset => "Power cycle the console?".into(),
            Self::Quit => "Quit the game?".into(),
            Self::DeleteSlot(slot) => format!("Delete save state in Slot {slot}?"),
            Self::RestoreAllSettings => "Reset this game to the core's Default profile?".into(),
            Self::RestoreControls => {
                "Reset this game's controller bindings to profile defaults?".into()
            }
            Self::ReportAction(ReportKind::Compatibility, stage) => {
                format!("Update compatibility to {}?", stage.label())
            }
            Self::ReportAction(ReportKind::Bug, _) => "File a bug report for this game?".into(),
        }
    }

    fn buttons(self) -> (&'static str, &'static str) {
        match self {
            Self::ReportAction(_, _) => ("Save & Keep Playing", "File Now on GitHub"),
            Self::RestoreAllSettings | Self::RestoreControls => ("Cancel", "Restore Defaults"),
            _ => ("No", "Yes"),
        }
    }
}

/// What a row does when it is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// The game goes on.
    Resume,
    /// Restart the game immediately to apply pending at-reset settings.
    ApplyRestart,
    /// Another page opens.
    Open(Page),
    /// It asks first.
    Ask(Ask),
    /// A setting, by its place in the session's list: choosing it goes to its next value.
    Setting(usize),
    /// Cycle the active core profile for this game (`Default` or any named profile).
    CycleProfile(isize),
    /// Take a screenshot right now.
    Screenshot,
    /// Create a named SRM backup snapshot.
    CreateSaveBackup,
    /// Restore SRM backup `idx`.
    RestoreSaveBackup(usize),
    /// Export current live SRM to `exports/`.
    ExportSave,
    /// Import an external save file `idx` from `exports/` or `imports/`.
    ImportSave(usize),
    /// Select a compatibility stage to report.
    ReportStage(CompatStage),
    /// File a general bug report for this game.
    ReportBug,
    /// Open the emuforge GitHub help guide in the browser.
    OpenHelp,
    /// Nothing: informational row.
    Nothing,
}

/// A row, as it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What it is.
    pub label: String,
    /// Its value, on the right.
    pub value: String,
    /// A line under it, or nothing.
    pub detail: String,
    /// What choosing it does.
    pub does: Does,
}

impl Row {
    fn new(label: impl Into<String>, does: Does) -> Self {
        Self { label: label.into(), value: String::new(), detail: String::new(), does }
    }

    fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }
}

/// A savestate slot, as it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotShown {
    /// Its number.
    pub slot: usize,
    /// When it was saved, or "Empty".
    pub when: String,
    /// Whether it has a state.
    pub used: bool,
}

/// **Everything that the menu shows now,** as data, for [`draw`] or another layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The page.
    pub page: Page,
    /// The game's name.
    pub game: String,
    /// What is under it: the emulator, and why the game stopped if it did.
    pub about: String,
    /// Whether the game stopped with an error.
    pub stopped: bool,
    /// The rows of a page that has rows.
    pub rows: Vec<Row>,
    /// The slots of a page that has slots.
    pub slots: Vec<SlotShown>,
    /// The chosen row or slot.
    pub chosen: usize,
    /// What is asked, and whether the right button ("Yes" / "File Now") is chosen.
    pub asking: Option<(Ask, bool)>,
    /// What was just done, or went wrong.
    pub said: String,
    /// The buttons that can be pressed.
    pub hint: String,
    /// Whether to use a lighter translucent backdrop so live video changes are visible.
    pub see_through: bool,
    /// Names of changed settings that require a game restart to take effect.
    pub pending_reset: Vec<String>,
    /// Live active hotkey combos (`("Menu", "L3 + R3 / F1")`, ...) shown at bottom of Main page.
    pub shortcuts: Vec<(&'static str, String)>,
}

/// Context passed from [`crate::home::Home`] when a game launches so the pause menu knows the
/// system index, frontend data dir, canonical game identity, and session start time.
#[derive(Clone, Debug, Default)]
pub struct MenuContext {
    /// System index in [`crate::SYSTEMS`], if known.
    pub system_idx: Option<usize>,
    /// Frontend data directory (for `pending_reports.json`, `hotkeys.txt`, Android core dirs).
    pub frontend_data: PathBuf,
    /// Running on Android.
    pub android: bool,
    /// User-enabled Mobile Mode override (from Settings -> Appearance).
    pub mobile_mode: bool,
    /// Canonical emuforge title id (`golden-axe`, etc.), if available.
    pub title_id: Option<String>,
    /// Clean display title without region tags (e.g. `"Golden Axe"`).
    pub game_name: Option<String>,
    /// Canonical release tag (`world-564e51f6`, etc.), if available.
    pub release: Option<String>,
    /// Timestamp when the running game session started.
    pub started_at: Option<Instant>,
}

/// Hit targets inside the in-game pause menu.
#[derive(Clone, Copy, Debug)]
enum MenuHit {
    Item(usize),
    SlotSave(usize),
    SlotLoad(usize),
    SlotDelete(usize),
    Ctrl(CtrlHit),
    ApplyRestart,
    Back,
    Resume,
    OpenPage(Page),
    Screenshot,
    Ask(Ask),
    MobileCtrlTab(MobileCtrlTab),
    TouchEnabled,
    TouchMode(TouchMode),
    TouchOpacity(i32),
    TouchScale(i32),
    TouchFullscreen(bool),
    TouchReset,
    MobileGamepadBind(usize),
    MobileGamepadWizard,
    MobileGamepadCancelCapture,
    MobileGamepadResetAll,
    ModalBackdrop,
}

#[derive(Clone, Copy, Debug)]
enum InGameBezelEdge {
    PortraitDeck,
    LandscapeLeft,
    LandscapeRight,
}

#[derive(Clone, Copy, Debug)]
enum InGameTouchDrag {
    Control { idx: usize, ox: f32, oy: f32 },
    Screen { ox: f32, oy: f32 },
    ScreenResize { corner: crate::mobile::ScreenCorner, anchor: (f32, f32) },
    Bezel { edge: InGameBezelEdge, grab_offset: f32 },
}

/// The menu over a game.
pub struct InGame {
    ctx: MenuContext,
    theme: Theme,
    display: DisplayMetrics,
    last_fm: Option<FrameMetrics>,
    page: Page,
    chosen: usize,
    sidebar_focus: bool,
    asking: Option<(Ask, bool)>,
    said: String,
    changed: bool,
    /// The slots' pictures, read when a page of slots opens.
    pictures: Vec<Option<Image>>,
    /// Clickable targets from the last draw.
    hits: Vec<(Rect, MenuHit)>,
    /// How far a drag or the wheel has gone, in pixels, for desktop row stepping.
    scrolled: f64,
    /// Smooth pixel scroll position for mobile pause menu views.
    mobile_scroll: f32,
    mobile_max_scroll: f32,
    mobile_follow: bool,
    scroll_over: Overscroll,
    /// Active sub-tab on mobile in-game Controls page (Touch Controls vs Gamepad).
    mobile_ctrl_tab: MobileCtrlTab,
    /// Whether the player explicitly picked `mobile_ctrl_tab` during this menu visit.
    mobile_ctrl_tab_pinned: bool,
    /// Loaded touch layout for the running console (edited in-place on mobile).
    touch_layout: Option<TouchLayout>,
    touch_rgba: Vec<u8>,
    touch_preview_rect: Rect,
    touch_preview_vp: Option<ViewportLayout>,
    touch_dragging: Option<InGameTouchDrag>,
    touch_selected: Option<String>,
    touch_fullscreen: bool,
    text: Text,
    /// Scoped interactive controller editor (created lazily when Controls opens).
    ctrl_editor: Option<ControllerEditor>,
    ctrl_art: ControllerArt,
    live_pads: Vec<PadSnapshot>,
    last_input: InputSource,
    /// Cached SRM backups and importable files when GameSaves opens.
    backups: Vec<SaveBackup>,
    imports: Vec<SaveBackup>,
    /// Current compatibility status fetched asynchronously from the hub API.
    current_compat: Option<CompatStage>,
    compat_rx: Option<mpsc::Receiver<CompatStage>>,
    /// Set when analog capture completes during `pads()` so controls sync cleanly.
    needs_reload_controls: bool,
    /// Set when touch drag finishes so the next turn pushes the updated layout live to `game`.
    needs_sync_touch: bool,
    /// Cached active emulator id for drag-end touch persistence when `&mut dyn Control` is absent.
    active_emulator: String,
    /// Cached canonical game id for drag-end touch persistence.
    active_game_id: String,
    /// Cached display game title for drag-end touch persistence.
    active_game_title: String,
    /// Setting names changed during this session that require a restart to apply.
    pending_reset: Vec<String>,
    /// Cached live shortcut combos read from `hotkeys.txt` when the pause menu opens.
    shortcuts: Vec<(&'static str, String)>,
}

impl Default for InGame {
    fn default() -> Self {
        Self::new()
    }
}

/// When a state was saved, in few words.
fn ago(saved: std::time::SystemTime) -> String {
    let secs = saved.elapsed().map_or(0, |d| d.as_secs());
    match secs {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86_400),
    }
}

/// A setting's row, enriched with description and per-game override status.
fn setting_row(setting: &SettingNow, overridden: bool) -> Row {
    let mut row = Row::new(setting.name, Does::Setting(setting.index));
    row.value = if overridden {
        format!("* {}", setting.values.show(setting.value))
    } else {
        setting.values.show(setting.value)
    };
    let desc = core_settings::description(setting.name);
    row.detail = match (desc.is_empty(), setting.at_reset, overridden) {
        (false, true, true) => format!("{desc} (per-game, applies after reset)"),
        (false, true, false) => format!("{desc} (applies after reset)"),
        (false, false, true) => format!("{desc} (per-game override)"),
        (false, false, false) => desc.to_owned(),
        (true, true, true) => "Per-game override, used after a reset".into(),
        (true, true, false) => "Used after a reset".into(),
        (true, false, true) => "Per-game override".into(),
        (true, false, false) => String::new(),
    };
    row
}

impl InGame {
    /// The menu, closed.
    pub fn new() -> Self {
        Self {
            ctx: MenuContext::default(),
            theme: DARK,
            display: DisplayMetrics::default(),
            last_fm: None,
            page: Page::Main,
            chosen: 0,
            sidebar_focus: false,
            asking: None,
            said: String::new(),
            changed: true,
            pictures: Vec::new(),
            hits: Vec::new(),
            scrolled: 0.0,
            mobile_scroll: 0.0,
            mobile_max_scroll: 0.0,
            mobile_follow: true,
            scroll_over: Overscroll::default(),
            mobile_ctrl_tab: MobileCtrlTab::Touch,
            mobile_ctrl_tab_pinned: false,
            touch_layout: None,
            touch_rgba: Vec::new(),
            touch_preview_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            touch_preview_vp: None,
            touch_dragging: None,
            touch_selected: None,
            touch_fullscreen: false,
            text: Text::new(),
            ctrl_editor: None,
            ctrl_art: ControllerArt::default(),
            live_pads: Vec::new(),
            last_input: InputSource::MouseKeyboard,
            backups: Vec::new(),
            imports: Vec::new(),
            current_compat: None,
            compat_rx: None,
            needs_reload_controls: false,
            needs_sync_touch: false,
            active_emulator: String::new(),
            active_game_id: String::new(),
            active_game_title: String::new(),
            pending_reset: Vec::new(),
            shortcuts: Vec::new(),
        }
    }

    /// Applies the active frontend theme to the in-game pause menu.
    pub fn set_theme(&mut self, theme: Theme) {
        if self.theme != theme {
            self.theme = theme;
            self.changed = true;
        }
    }

    fn is_mobile(&self) -> bool {
        self.last_fm
            .map_or(self.display.touch || self.ctx.android || self.ctx.mobile_mode, |fm| fm.mobile)
    }

    fn is_mobile_landscape(&self) -> bool {
        self.last_fm.is_some_and(|fm| fm.mobile && !fm.portrait)
    }

    fn sidebar_pages(&self, game: &dyn Control) -> Vec<Page> {
        let settings = forge_app::control::settings_of(game);
        let emu_name = game.session().emulator().name;
        let mut pages = vec![Page::Main, Page::SaveStates, Page::GameSaves, Page::Controls];
        for cat in core_settings::present_categories(emu_name, &settings) {
            pages.push(Page::Settings(cat));
        }
        pages.push(Page::Report);
        pages
    }

    fn load_store(&self, game: &dyn Control) -> core_settings::CoreProfileStore {
        core_settings::CoreProfileStore::load(
            &self.ctx.frontend_data,
            game.session().emulator().name,
        )
    }

    fn ensure_touch_layout(&mut self, game: &dyn Control) {
        let emu = game.session().emulator().name;
        let sys = canonical_system(emu);
        self.active_emulator = emu.to_owned();
        self.active_game_id = self.game_id_key(game);
        self.active_game_title = self.clean_game_title(game);
        if self.touch_layout.as_ref().is_none_or(|l| l.system != sys) {
            let store = self.load_store(game);
            let resolved = store.resolve_for_game(&self.active_game_id);
            self.touch_layout =
                Some(core_settings::resolve_launch_touch(&resolved, &self.ctx.frontend_data, sys));
        }
    }

    fn save_touch_layout(&mut self) {
        if let Some(layout) = &self.touch_layout
            && !self.ctx.frontend_data.as_os_str().is_empty()
            && !self.active_emulator.is_empty()
            && !self.active_game_id.is_empty()
        {
            let mut store = core_settings::CoreProfileStore::load(
                &self.ctx.frontend_data,
                &self.active_emulator,
            );
            store.set_game_touch_override(
                &self.active_game_id,
                &self.active_game_title,
                Some(layout.to_text()),
            );
            if let Err(e) = store.save(&self.ctx.frontend_data, &self.active_emulator) {
                self.said = format!("Could not save touch layout: {e}");
            }
            self.needs_sync_touch = true;
        }
    }

    fn save_touch_layout_live(&mut self, game: &mut dyn Control) {
        self.active_emulator = game.session().emulator().name.to_owned();
        self.active_game_id = self.game_id_key(game);
        self.active_game_title = self.clean_game_title(game);
        self.save_touch_layout();
        if let Some(layout) = self.touch_layout.clone() {
            game.set_touch_layout(Some(layout));
            self.needs_sync_touch = false;
        }
    }

    fn flush_pending_sync(&mut self, game: &mut dyn Control) {
        if self.needs_reload_controls {
            self.needs_reload_controls = false;
            self.sync_in_game_controls(game);
        }
        if self.needs_sync_touch {
            self.needs_sync_touch = false;
            if let Some(layout) = self.touch_layout.clone() {
                game.set_touch_layout(Some(layout));
            }
        }
    }

    fn sync_in_game_controls(&mut self, game: &mut dyn Control) {
        let Some(text) = self.ctrl_editor.as_ref().and_then(ControllerEditor::controls_text) else {
            return;
        };
        if let Some(ed) = &mut self.ctrl_editor {
            let _ = ed.take_controls_dirty();
        }
        let emu = game.session().emulator().name;
        let key = self.game_id_key(game);
        let title = self.clean_game_title(game);
        let mut store = self.load_store(game);
        store.set_game_controls_override(&key, &title, Some(text.clone()));
        let _ = store.save(&self.ctx.frontend_data, emu);
        game.set_controls_text(&text);
    }

    fn apply_resolved_profile(
        &mut self,
        game: &mut dyn Control,
        resolved: &core_settings::ProfileData,
    ) {
        let live_settings = game.session().settings();
        let mut needs_restart = false;
        for s in &live_settings {
            let target_val = resolved
                .settings
                .get(s.name)
                .and_then(|raw| core_settings::parse_setting_now_value(s.values, raw))
                .unwrap_or(s.default);
            if target_val != s.value {
                game.set(s.index, target_val);
                if s.at_reset {
                    needs_restart = true;
                    if !self.pending_reset.iter().any(|n| n == s.name) {
                        self.pending_reset.push(s.name.to_owned());
                    }
                }
            }
        }
        let core_dir = self.core_data_dir(game);
        let ctrl_text = core_settings::resolve_launch_controls(resolved, Some(&core_dir));
        game.set_controls_text(ctrl_text.as_deref().unwrap_or(""));
        if let Some(ed) = &mut self.ctrl_editor {
            ed.apply_controls_text(ctrl_text.as_deref());
        }
        let sys = canonical_system(game.session().emulator().name);
        let layout = core_settings::resolve_launch_touch(resolved, &self.ctx.frontend_data, sys);
        game.set_touch_layout(Some(layout.clone()));
        self.touch_layout = Some(layout);
        if needs_restart {
            self.said = "Profile applied (restart game for at-reset settings)".into();
        }
    }

    fn cycle_game_profile(&mut self, game: &mut dyn Control, by: isize) {
        let emu = game.session().emulator().name;
        let key = self.game_id_key(game);
        let title = self.clean_game_title(game);
        let mut store = self.load_store(game);
        let mut choices: Vec<Option<String>> = vec![None];
        for name in store.profile_names() {
            choices.push(Some(name));
        }
        let was_custom = store.is_game_custom(&key);
        let cur_named = store.games.get(&key).and_then(|e| e.profile.clone());
        let next: Option<String> = if choices.len() == 1 {
            if !was_custom {
                self.said =
                    "Only Default profile exists; create named profiles in Main Settings -> Core Settings"
                        .into();
                return;
            }
            None
        } else if was_custom {
            if by > 0 { choices[1].clone() } else { None }
        } else {
            let idx = choices.iter().position(|c| *c == cur_named).unwrap_or(0) as isize;
            choices[(idx + by).rem_euclid(choices.len() as isize) as usize].clone()
        };
        store.assign_game_profile(&key, &title, next.as_deref());
        let _ = store.save(&self.ctx.frontend_data, emu);
        let resolved = store.resolve_for_game(&key);
        self.apply_resolved_profile(game, &resolved);
        let label = next.as_deref().unwrap_or(core_settings::DEFAULT_PROFILE);
        if self.said.is_empty() || !self.said.contains("restart") {
            self.said = format!("Switched this game to profile: {label}");
        }
    }

    fn take_screenshot(&mut self, game: &mut dyn Control) {
        let path = game.screenshot_file();
        let (size, rgba) = game.picture();
        if size.0 == 0 || size.1 == 0 {
            self.said = "No picture frame available yet".into();
        } else {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            match forge_app::files::write_png(&path, size, &rgba) {
                Ok(()) => {
                    game.say("Screenshot saved");
                    self.said = "Screenshot saved".into();
                }
                Err(e) => self.said = format!("Screenshot failed: {e}"),
            }
        }
    }

    /// Updates the active game context (called right before launching a game).
    pub fn set_context(&mut self, ctx: MenuContext) {
        self.ctx = ctx;
        self.ctrl_editor = None;
        self.current_compat = None;
        self.compat_rx = None;
        self.pending_reset.clear();
    }

    fn core_data_dir(&self, game: &dyn Control) -> PathBuf {
        let name = game.session().emulator().name;
        if self.ctx.android && !self.ctx.frontend_data.as_os_str().is_empty() {
            self.ctx.frontend_data.join(name)
        } else {
            forge_app::files::default_data_dir(name)
                .unwrap_or_else(|| self.ctx.frontend_data.join(name))
        }
    }

    fn game_id_key(&self, game: &dyn Control) -> String {
        if let Some(id) = &self.ctx.title_id
            && !id.is_empty()
        {
            return id.clone();
        }
        let raw = self.ctx.game_name.as_deref().unwrap_or_else(|| game.session().title());
        report::slugify_title(raw)
    }

    fn clean_game_title(&self, game: &dyn Control) -> String {
        if let Some(name) = &self.ctx.game_name
            && !name.is_empty()
        {
            return name.clone();
        }
        game.session().title().to_owned()
    }

    fn refresh_saves(&mut self, game: &dyn Control) {
        let dir = self.core_data_dir(game);
        let key = self.game_id_key(game);
        self.backups = saves::list_backups(&dir, &key);
        self.imports = saves::list_importable(&dir);
    }

    fn ensure_ctrl_editor(&mut self, game: &dyn Control) {
        if self.ctrl_editor.is_some() {
            return;
        }
        let emu = game.session().emulator();
        let sys_idx = self
            .ctx
            .system_idx
            .or_else(|| crate::SYSTEMS.iter().position(|s| s.emulator_id() == Some(emu.name)));
        let Some(sys_idx) = sys_idx else { return };
        let mode = match self.last_input {
            InputSource::Gamepad => ControlUiMode::Gamepad,
            InputSource::MouseKeyboard => ControlUiMode::Gui,
        };
        let store = self.load_store(game);
        let key = self.game_id_key(game);
        let resolved = store.resolve_for_game(&key);
        let core_dir = self.core_data_dir(game);
        let ctrl_text = core_settings::resolve_launch_controls(&resolved, Some(&core_dir));
        let mut ed = ControllerEditor::for_in_game(
            self.ctx.frontend_data.clone(),
            self.ctx.android,
            sys_idx,
            emu.name,
            emu.buttons,
            ctrl_text.as_deref(),
            mode,
        );
        ed.note = Some(format!(
            "Game-only {} bindings (switches this game to Custom). Edit core defaults in Main Settings -> Core Settings.",
            crate::SYSTEMS[sys_idx].label
        ));
        self.ctrl_editor = Some(ed);
    }

    fn start_compat_lookup(&mut self, game: &dyn Control) {
        if self.current_compat.is_some() || self.compat_rx.is_some() {
            return;
        }
        let emu = game.session().emulator().name.to_owned();
        let game_id = self.game_id_key(game);
        let (tx, rx) = mpsc::channel();
        self.compat_rx = Some(rx);
        std::thread::spawn(move || {
            let status = report::fetch_current_status(&emu, &game_id);
            let _ = tx.send(status);
        });
    }

    fn poll_compat_lookup(&mut self) {
        if let Some(rx) = &self.compat_rx
            && let Ok(status) = rx.try_recv()
        {
            self.current_compat = Some(status);
            self.compat_rx = None;
            self.changed = true;
        }
    }

    /// **The rows of a page,** from the game's data.
    pub fn rows(&self, page: Page, game: &dyn Control) -> Vec<Row> {
        let settings = forge_app::control::settings_of(game);
        let emu_name = game.session().emulator().name;
        match page {
            Page::Main => {
                let used_slots =
                    game.session().slots().iter().filter(|s| s.saved.is_some()).count();
                let slot_badge = format!("{used_slots} / {SLOTS} used");
                let store = self.load_store(game);
                let key = self.game_id_key(game);
                let prof_label = store.game_profile_label(&key);
                let prof_detail = if store.is_game_custom(&key) {
                    "Isolated custom settings for this game. Click to switch profile; manage all profiles in Main Settings -> Core Settings."
                } else {
                    "Any setting or control change here applies only to this game (switching it to Custom). Edit core-wide profiles in Main Settings -> Core Settings."
                };
                if self.is_mobile_landscape() {
                    // Landscape Quick Menu: settings categories & Report are in the left sidebar,
                    // so keep the right pane strictly focused on quick actions in exact visual order.
                    return vec![
                        Row::new("Resume", Does::Resume).detail("Return to the game"),
                        Row::new("Game Profile", Does::CycleProfile(1))
                            .value(prof_label)
                            .detail(prof_detail),
                        Row::new("Save States", Does::Open(Page::SaveStates))
                            .value(slot_badge)
                            .detail("Save your place or load a saved slot"),
                        Row::new("Take Screenshot", Does::Screenshot)
                            .detail("Save a PNG image of the current screen"),
                        Row::new("Controls", Does::Open(Page::Controls))
                            .detail("Touch controls and gamepad bindings (game-only)"),
                        Row::new("Reset Game to Core Default", Does::Ask(Ask::RestoreAllSettings))
                            .detail("Clear this game's custom overrides back to core Default"),
                        Row::new("Soft Reset", Does::Ask(Ask::SoftReset))
                            .detail("Restart the game as if pressing Reset on the console"),
                        Row::new("Power Cycle", Does::Ask(Ask::HardReset))
                            .detail("Turn the console off and back on"),
                        Row::new("Quit Game", Does::Ask(Ask::Quit))
                            .detail("Close the game and return to your library"),
                    ];
                }
                if self.is_mobile() {
                    // Portrait Main page: exact top-to-bottom visual order matching Header (Resume)
                    // -> 2x2 Quick Action grid (Save States, Controls, Game Saves, Screenshot)
                    // -> scrollable settings & system actions list below (zero gamepad jumps!).
                    let mut rows = vec![
                        Row::new("Resume", Does::Resume).detail("Return to the game"),
                        Row::new("Save States", Does::Open(Page::SaveStates))
                            .value(slot_badge)
                            .detail("Save your place or load a saved slot"),
                        Row::new("Controls", Does::Open(Page::Controls))
                            .detail("Touch controls and gamepad bindings (game-only)"),
                        Row::new("Game Saves", Does::Open(Page::GameSaves))
                            .detail("Back up, restore, import, or export in-game save files"),
                        Row::new("Take Screenshot", Does::Screenshot)
                            .detail("Save a PNG image of the current screen"),
                        Row::new("Game Profile", Does::CycleProfile(1))
                            .value(prof_label)
                            .detail(prof_detail),
                    ];
                    let cats = core_settings::present_categories(emu_name, &settings);
                    for cat in cats {
                        let count = core_settings::in_category(emu_name, &settings, cat).len();
                        rows.push(
                            Row::new(cat.label(), Does::Open(Page::Settings(cat)))
                                .value(format!("{count}"))
                                .detail(cat.summary()),
                        );
                    }
                    rows.push(
                        Row::new("Report Compatibility / Bug", Does::Open(Page::Report))
                            .detail("Report how this game runs or file a bug on GitHub"),
                    );
                    rows.push(
                        Row::new("Reset Game to Core Default", Does::Ask(Ask::RestoreAllSettings))
                            .detail("Clear this game's custom overrides back to core Default"),
                    );
                    rows.push(
                        Row::new("Soft Reset", Does::Ask(Ask::SoftReset))
                            .detail("Restart the game as if pressing Reset on the console"),
                    );
                    rows.push(
                        Row::new("Power Cycle", Does::Ask(Ask::HardReset))
                            .detail("Turn the console off and back on"),
                    );
                    rows.push(
                        Row::new("Quit Game", Does::Ask(Ask::Quit))
                            .detail("Close the game and return to your library"),
                    );
                    return rows;
                }
                let mut rows = vec![
                    Row::new("Resume", Does::Resume).detail("Return to the game"),
                    Row::new("Game Profile", Does::CycleProfile(1))
                        .value(prof_label)
                        .detail(prof_detail),
                    Row::new("Save States", Does::Open(Page::SaveStates))
                        .value(slot_badge)
                        .detail("Save your place or load a saved slot"),
                    Row::new("Game Saves", Does::Open(Page::GameSaves))
                        .detail("Back up, restore, import, or export in-game save files"),
                    Row::new("Controls", Does::Open(Page::Controls))
                        .detail("Game-only controller and keyboard button bindings"),
                ];
                let cats = core_settings::present_categories(emu_name, &settings);
                for cat in cats {
                    let count = core_settings::in_category(emu_name, &settings, cat).len();
                    rows.push(
                        Row::new(cat.label(), Does::Open(Page::Settings(cat)))
                            .value(format!("{count}"))
                            .detail(cat.summary()),
                    );
                }
                rows.push(
                    Row::new("Take Screenshot", Does::Screenshot)
                        .detail("Save a PNG image of the current screen"),
                );
                rows.push(
                    Row::new("Report Compatibility / Bug", Does::Open(Page::Report))
                        .detail("Report how this game runs or file a bug on GitHub"),
                );
                rows.push(
                    Row::new("Reset Game to Core Default", Does::Ask(Ask::RestoreAllSettings))
                        .detail("Clear this game's custom overrides back to core Default"),
                );
                rows.push(
                    Row::new("Soft Reset", Does::Ask(Ask::SoftReset))
                        .detail("Restart the game as if pressing Reset on the console"),
                );
                rows.push(
                    Row::new("Power Cycle", Does::Ask(Ask::HardReset))
                        .detail("Turn the console off and back on"),
                );
                rows.push(
                    Row::new("Quit Game", Does::Ask(Ask::Quit))
                        .detail("Close the game and return to your library"),
                );
                rows
            }
            Page::Settings(cat) => {
                let store = self.load_store(game);
                let key = self.game_id_key(game);
                let mut rows: Vec<Row> = Vec::new();
                if !self.pending_reset.is_empty() {
                    rows.push(
                        Row::new("Restart Game to Apply Settings", Does::ApplyRestart)
                            .value("Restart now")
                            .detail(format!(
                                "Pending restart for: {}",
                                self.pending_reset.join(", ")
                            )),
                    );
                }
                rows.extend(
                    core_settings::in_category(emu_name, &settings, cat)
                        .into_iter()
                        .map(|s| setting_row(s, store.is_game_setting_overridden(&key, s.name))),
                );
                rows
            }
            Page::GameSaves => {
                let live_size = game.save_data().map(|b| b.len());
                let mut rows = vec![
                    Row::new("Create Backup", Does::CreateSaveBackup)
                        .value(
                            live_size
                                .map(|n| format!("{} KB", n.div_ceil(1024)))
                                .unwrap_or_else(|| "No save".into()),
                        )
                        .detail("Keep a copy of this game's current save data"),
                    Row::new("Export Save (.srm)", Does::ExportSave)
                        .detail("Write a standalone .srm save file to the exports folder"),
                ];
                for (idx, b) in self.backups.iter().enumerate() {
                    rows.push(
                        Row::new(format!("Restore: {}", b.name), Does::RestoreSaveBackup(idx))
                            .value(format!("{} KB", b.bytes.div_ceil(1024)))
                            .detail("Load this backup into the running game"),
                    );
                }
                for (idx, item) in self.imports.iter().enumerate() {
                    rows.push(
                        Row::new(format!("Import: {}", item.name), Does::ImportSave(idx))
                            .value(format!("{} KB", item.bytes.div_ceil(1024)))
                            .detail("Load an external save file into the running game"),
                    );
                }
                rows
            }
            Page::Report => {
                let current =
                    self.current_compat.map_or("Checking emuforge.org...", CompatStage::label);
                let mut rows = vec![
                    Row::new(format!("Current Status: {current}"), Does::Nothing)
                        .detail("Pick how far this game ran to submit a compatibility update"),
                ];
                for stage in CompatStage::SELECTABLE {
                    rows.push(
                        Row::new(format!("Set to: {}", stage.label()), Does::ReportStage(stage))
                            .detail(stage.detail()),
                    );
                }
                rows.push(
                    Row::new("File a Bug Report", Does::ReportBug)
                        .detail("Open a pre-filled bug report for this game on GitHub"),
                );
                rows.push(
                    Row::new("Get Help on GitHub", Does::OpenHelp)
                        .detail("Open emuforge documentation and contribution guide"),
                );
                rows
            }
            Page::SaveStates | Page::Controls => Vec::new(),
        }
    }

    /// **What the menu shows now.**
    pub fn shown(&self, game: &dyn Control) -> Shown {
        let session = game.session();
        let emulator = session.emulator();
        let mut about = format!("{} {}", emulator.name, emulator.version);
        if let Some(why) = session.stopped() {
            about = format!("Stopped: {why}");
        }
        let slots = if self.page.has_slots() {
            (session.slots().iter())
                .map(|s| SlotShown {
                    slot: s.slot,
                    when: s.saved.map_or_else(|| "Empty".into(), ago),
                    used: s.saved.is_some(),
                })
                .collect()
        } else {
            Vec::new()
        };
        let (south_lbl, north_lbl, west_lbl, east_lbl) = pad_button_labels(&self.live_pads);
        let hint = match (self.asking, self.page) {
            (Some(_), _) => {
                format!("Left/Right  Pick      {south_lbl}  Confirm      {east_lbl}  Cancel")
            }
            (None, Page::Main) => format!("{south_lbl}  Choose      {east_lbl} / Start  Resume"),
            (None, Page::SaveStates) => {
                format!(
                    "{south_lbl}  Save      {north_lbl}  Load      {west_lbl}  Delete      {east_lbl}  Back"
                )
            }
            (None, Page::GameSaves) => {
                format!("{south_lbl}  Run Action      {east_lbl}  Back      Start  Resume")
            }
            (None, Page::Controls) => {
                format!(
                    "Click or {south_lbl}  Remap      {north_lbl}  Map All      {west_lbl}  Reset      {east_lbl}  Back"
                )
            }
            (None, Page::Settings(_)) => {
                format!("Left/Right  Change      {south_lbl}  Next      {east_lbl}  Back")
            }
            (None, Page::Report) => {
                format!("{south_lbl}  Select      {east_lbl}  Back      Start  Resume")
            }
        };
        Shown {
            page: self.page,
            game: session.title().to_owned(),
            about,
            stopped: session.stopped().is_some(),
            rows: self.rows(self.page, game),
            slots,
            chosen: self.chosen,
            asking: self.asking,
            said: self.said.clone(),
            hint,
            see_through: self.page == Page::Settings(SettingCategory::Video),
            pending_reset: self.pending_reset.clone(),
            shortcuts: if matches!(self.page, Page::Main | Page::Settings(_)) {
                self.shortcuts.clone()
            } else {
                Vec::new()
            },
        }
    }

    /// How many rows or slots the page has.
    fn count(&self, game: &dyn Control) -> usize {
        if self.page.has_slots() { SLOTS } else { self.rows(self.page, game).len() }
    }

    fn open_page(&mut self, page: Page, game: &dyn Control) {
        self.page = page;
        self.chosen = if page.has_slots() { game.slot() } else { 0 };
        self.mobile_scroll = 0.0;
        self.mobile_follow = true;
        self.scroll_over.reset();
        self.said.clear();
        if page.has_slots() {
            self.read_pictures(game);
        } else if page == Page::GameSaves {
            self.refresh_saves(game);
        } else if page == Page::Controls {
            self.ensure_ctrl_editor(game);
            self.ensure_touch_layout(game);
            self.mobile_ctrl_tab_pinned = false;
            if !self.live_pads.is_empty() {
                self.mobile_ctrl_tab = MobileCtrlTab::Gamepad;
            }
        } else if page == Page::Report {
            self.start_compat_lookup(game);
        }
    }

    /// Reads the slots' pictures, which are on the disk.
    fn read_pictures(&mut self, game: &dyn Control) {
        self.pictures = (0..SLOTS)
            .map(|slot| {
                let ((w, h), rgba) = game.session().slot_picture(slot)?;
                (w > 0 && h > 0).then(|| Image::new(rgba, (w, h)))
            })
            .collect();
    }

    /// Back: from a page to the first, and from the first to the game.
    fn back(&mut self, game: &dyn Control) -> MenuFlow {
        if self.page == Page::Main {
            return MenuFlow::Resume;
        }
        let from = self.page;
        self.open_page(Page::Main, game);
        let rows = self.rows(Page::Main, game);
        self.chosen = rows.iter().position(|r| r.does == Does::Open(from)).unwrap_or(0);
        MenuFlow::Stay
    }

    /// Changes a setting by one step strictly for this game (switching its profile to `"Custom"`
    /// without altering the core's Default or named profiles), recording it if it requires restart.
    fn step(&mut self, game: &mut dyn Control, index: usize, up: bool, wrap: bool) {
        let settings = game.session().settings();
        let Some(setting) = settings.iter().find(|s| s.index == index) else { return };
        let value = setting.values.step(setting.value, up, wrap);
        if value != setting.value || matches!(setting.values, Values::Toggle) {
            let name = setting.name.to_owned();
            let at_reset = setting.at_reset;
            let persisted = core_settings::format_setting_now_value(setting.values, value);
            game.set(index, value);
            let emu = game.session().emulator().name;
            let key = self.game_id_key(game);
            let title = self.clean_game_title(game);
            let mut store = self.load_store(game);
            store.set_game_setting_override(&key, &title, &name, &persisted);
            let _ = store.save(&self.ctx.frontend_data, emu);
            if at_reset && !self.pending_reset.contains(&name) {
                self.pending_reset.push(name);
            }
        }
    }

    fn apply_restart(&mut self, game: &mut dyn Control) -> MenuFlow {
        match game.reset(true) {
            Ok(_) => {
                self.pending_reset.clear();
                game.say("Restarted game to apply settings");
                MenuFlow::Resume
            }
            Err(why) => {
                self.said = format!("Could not restart: {why}");
                MenuFlow::Stay
            }
        }
    }

    fn save_slot(&mut self, slot: usize, game: &mut dyn Control) -> MenuFlow {
        self.chosen = slot;
        self.said = match game.save_state(&Target::Slot(slot)) {
            Ok(()) => {
                game.say(&format!("Saved state to slot {slot}"));
                format!("Saved to Slot {slot}")
            }
            Err(why) => format!("Slot {slot} not saved: {why}"),
        };
        self.read_pictures(game);
        MenuFlow::Stay
    }

    fn load_slot(&mut self, slot: usize, game: &mut dyn Control) -> MenuFlow {
        self.chosen = slot;
        if !game.session().is_used(slot) {
            self.said = format!("Slot {slot} is empty");
            return MenuFlow::Stay;
        }
        match game.load_state(&Target::Slot(slot)) {
            Ok(_) => {
                game.say(&format!("Loaded state from slot {slot}"));
                MenuFlow::Resume
            }
            Err(why) => {
                self.said = format!("Slot {slot}: {why}");
                MenuFlow::Stay
            }
        }
    }

    /// Does what the chosen row or slot does.
    fn choose(&mut self, game: &mut dyn Control) -> MenuFlow {
        if self.page.has_slots() {
            return self.save_slot(self.chosen, game);
        }
        let rows = self.rows(self.page, game);
        let Some(row) = rows.get(self.chosen) else { return MenuFlow::Stay };
        match row.does {
            Does::Resume => MenuFlow::Resume,
            Does::ApplyRestart => self.apply_restart(game),
            Does::Open(page) => {
                self.open_page(page, game);
                MenuFlow::Stay
            }
            Does::Ask(ask) => {
                self.asking = Some((ask, false));
                MenuFlow::Stay
            }
            Does::Setting(index) => {
                self.step(game, index, true, true);
                MenuFlow::Stay
            }
            Does::CycleProfile(by) => {
                self.cycle_game_profile(game, by);
                MenuFlow::Stay
            }
            Does::Screenshot => {
                let path = game.screenshot_file();
                let (size, rgba) = game.picture();
                if size.0 == 0 || size.1 == 0 {
                    self.said = "No picture frame available yet".into();
                } else {
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match forge_app::files::write_png(&path, size, &rgba) {
                        Ok(()) => {
                            game.say("Screenshot saved");
                            self.said = format!("Saved screenshot: {}", path.display());
                        }
                        Err(e) => self.said = format!("Screenshot failed: {e}"),
                    }
                }
                MenuFlow::Stay
            }
            Does::CreateSaveBackup => {
                let Some(data) = game.save_data() else {
                    self.said = "This game has no battery / SRAM save data".into();
                    return MenuFlow::Stay;
                };
                let dir = self.core_data_dir(game);
                let key = self.game_id_key(game);
                match saves::create_backup(&dir, &key, data) {
                    Ok(path) => {
                        let name = path
                            .file_stem()
                            .map_or_else(|| "backup".into(), |s| s.to_string_lossy().into_owned());
                        self.said = format!("Created backup: {name}");
                        self.refresh_saves(game);
                    }
                    Err(e) => self.said = format!("Backup failed: {e}"),
                }
                MenuFlow::Stay
            }
            Does::RestoreSaveBackup(idx) => {
                let Some(b) = self.backups.get(idx).cloned() else { return MenuFlow::Stay };
                match std::fs::read(&b.path) {
                    Ok(bytes) => match game.load_save_data(&bytes) {
                        Ok(()) => {
                            game.say(&format!("Restored save {}", b.name));
                            self.said = format!("Restored backup: {}", b.name);
                        }
                        Err(e) => self.said = format!("Restore failed: {e}"),
                    },
                    Err(e) => self.said = format!("Could not read backup: {e}"),
                }
                MenuFlow::Stay
            }
            Does::ExportSave => {
                let Some(data) = game.save_data() else {
                    self.said = "This game has no battery / SRAM save data to export".into();
                    return MenuFlow::Stay;
                };
                let dir = self.core_data_dir(game);
                let key = self.game_id_key(game);
                match saves::export_save(&dir, &key, "srm", data) {
                    Ok(path) => self.said = format!("Exported save to {}", path.display()),
                    Err(e) => self.said = format!("Export failed: {e}"),
                }
                MenuFlow::Stay
            }
            Does::ImportSave(idx) => {
                let Some(item) = self.imports.get(idx).cloned() else { return MenuFlow::Stay };
                let expected = game.save_data().map(|b| b.len());
                match std::fs::read(&item.path) {
                    Ok(raw) => {
                        let norm = saves::normalize_import(&raw, expected);
                        match game.load_save_data(&norm) {
                            Ok(()) => {
                                game.say("Imported save file");
                                self.said =
                                    format!("Imported {} ({} bytes)", item.name, norm.len());
                            }
                            Err(e) => self.said = format!("Import rejected by core: {e}"),
                        }
                    }
                    Err(e) => self.said = format!("Could not read file: {e}"),
                }
                MenuFlow::Stay
            }
            Does::ReportStage(stage) => {
                self.asking = Some((Ask::ReportAction(ReportKind::Compatibility, stage), true));
                MenuFlow::Stay
            }
            Does::ReportBug => {
                self.asking = Some((Ask::ReportAction(ReportKind::Bug, CompatStage::InGame), true));
                MenuFlow::Stay
            }
            Does::OpenHelp => {
                let url = "https://github.com/emuforge/harness";
                match report::open_browser(url) {
                    Ok(()) => self.said = "Opened emuforge/harness on GitHub".into(),
                    Err(e) => self.said = format!("Visit {url} ({e})"),
                }
                MenuFlow::Stay
            }
            Does::Nothing => MenuFlow::Stay,
        }
    }

    fn build_report(
        &self,
        game: &dyn Control,
        kind: ReportKind,
        stage: CompatStage,
    ) -> PendingReport {
        let session = game.session();
        let emu = session.emulator();
        let commit = emu.commit.unwrap_or("").to_owned();
        let seconds = self.ctx.started_at.map_or(10.0, |t| t.elapsed().as_secs_f64());
        PendingReport {
            kind,
            emulator: emu.name.to_owned(),
            version: emu.version.to_owned(),
            commit,
            game_title: self.clean_game_title(game),
            game_id: self.game_id_key(game),
            release: self.ctx.release.clone().unwrap_or_default(),
            seconds,
            previous: self.current_compat.unwrap_or(CompatStage::Untested),
            reported: stage,
            note: String::new(),
        }
    }

    /// What was asked was answered.
    fn answer(&mut self, ask: Ask, yes: bool, game: &mut dyn Control) -> MenuFlow {
        self.asking = None;
        match ask {
            Ask::ReportAction(kind, stage) => {
                let rep = self.build_report(game, kind, stage);
                if yes {
                    let url = report::github_issue_url(&rep);
                    match report::open_browser(&url) {
                        Ok(()) => {
                            self.said = match kind {
                                ReportKind::Compatibility => {
                                    "Opened pre-filled compatibility report on GitHub".into()
                                }
                                ReportKind::Bug => "Opened pre-filled bug report on GitHub".into(),
                            };
                        }
                        Err(e) => {
                            let _ = report::save_pending(&self.ctx.frontend_data, rep);
                            self.said = format!("Saved report locally (browser unavailable: {e})");
                        }
                    }
                    MenuFlow::Stay
                } else {
                    match report::save_pending(&self.ctx.frontend_data, rep) {
                        Ok(_count) => {
                            game.say("Report saved - file anytime from Home Settings");
                            MenuFlow::Resume
                        }
                        Err(e) => {
                            self.said = format!("Could not save report: {e}");
                            MenuFlow::Stay
                        }
                    }
                }
            }
            Ask::SoftReset => {
                if !yes {
                    return MenuFlow::Stay;
                }
                match game.reset(false) {
                    Ok(_) => {
                        self.pending_reset.clear();
                        MenuFlow::Resume
                    }
                    Err(why) => {
                        self.said = format!("Not reset: {why}");
                        MenuFlow::Stay
                    }
                }
            }
            Ask::HardReset => {
                if !yes {
                    return MenuFlow::Stay;
                }
                match game.reset(true) {
                    Ok(_) => {
                        self.pending_reset.clear();
                        MenuFlow::Resume
                    }
                    Err(why) => {
                        self.said = format!("Not reset: {why}");
                        MenuFlow::Stay
                    }
                }
            }
            Ask::RestoreControls => {
                if !yes {
                    return MenuFlow::Stay;
                }
                let emu = game.session().emulator().name;
                let key = self.game_id_key(game);
                let title = self.clean_game_title(game);
                let mut store = self.load_store(game);
                store.set_game_controls_override(&key, &title, None);
                let _ = store.save(&self.ctx.frontend_data, emu);
                let resolved = store.resolve_for_game(&key);
                let core_dir = self.core_data_dir(game);
                let ctrl_text = core_settings::resolve_launch_controls(&resolved, Some(&core_dir));
                game.set_controls_text(ctrl_text.as_deref().unwrap_or(""));
                if let Some(ed) = &mut self.ctrl_editor {
                    ed.apply_controls_text(ctrl_text.as_deref());
                }
                self.said = "Reset this game's controller bindings to profile defaults".into();
                MenuFlow::Stay
            }
            Ask::RestoreAllSettings => {
                if !yes {
                    return MenuFlow::Stay;
                }
                let emu = game.session().emulator().name;
                let key = self.game_id_key(game);
                let mut store = self.load_store(game);
                store.clear_game(&key);
                let _ = store.save(&self.ctx.frontend_data, emu);
                let resolved = store.resolve_for_game(&key);
                self.apply_resolved_profile(game, &resolved);
                if self.said.is_empty() || !self.said.contains("restart") {
                    self.said = "Reset this game to the core's Default profile".into();
                }
                MenuFlow::Stay
            }
            Ask::Quit => {
                if !yes {
                    return MenuFlow::Stay;
                }
                game.quit();
                MenuFlow::Resume
            }
            Ask::DeleteSlot(slot) => {
                if !yes {
                    return MenuFlow::Stay;
                }
                match game.delete_slot(slot) {
                    Ok(()) => {
                        self.said = format!("Deleted Slot {slot}");
                        self.read_pictures(game);
                    }
                    Err(e) => self.said = format!("Could not delete Slot {slot}: {e}"),
                }
                MenuFlow::Stay
            }
        }
    }

    fn move_by(&mut self, by: isize, game: &dyn Control) {
        let count = self.count(game);
        if count == 0 {
            return;
        }
        self.chosen = (self.chosen as isize + by).rem_euclid(count as isize) as usize;
    }

    fn apply_ctrl_hit(&mut self, hit: CtrlHit, right_click: bool, game: &mut dyn Control) {
        let Some(ed) = &mut self.ctrl_editor else { return };
        let mut changed_bindings = false;
        match hit {
            CtrlHit::Mode(mode) => ed.mode = mode,
            CtrlHit::StartWizard => ed.start_wizard(),
            CtrlHit::CancelCapture => ed.cancel_capture(Some("Binding cancelled")),
            CtrlHit::Hotspot(idx) => {
                if right_click {
                    ed.reset_single(idx);
                    changed_bindings = true;
                } else {
                    ed.start_bind(idx);
                }
            }
            CtrlHit::ResetDefaults => {
                self.asking = Some((Ask::RestoreControls, false));
                return;
            }
            CtrlHit::Tuning(which, delta) if ed.step_tuning(which, delta) => {
                changed_bindings = true;
            }
            _ => {}
        }
        if changed_bindings {
            self.sync_in_game_controls(game);
        }
    }

    /// Icon glyph for an in-game pause menu page.
    fn page_icon(page: Page) -> &'static str {
        match page {
            Page::Main => ui::PLAY,
            Page::SaveStates => ui::DATABASE,
            Page::GameSaves => ui::FOLDER,
            Page::Controls => ui::CONTROLLER,
            Page::Settings(SettingCategory::Video) => ui::MONITOR,
            Page::Settings(SettingCategory::Audio) => ui::SLIDERS,
            Page::Settings(SettingCategory::System) => ui::CPU,
            Page::Settings(SettingCategory::Enhancements) => ui::SPARKLE,
            Page::Settings(SettingCategory::Input) => ui::CONTROLLER,
            Page::Report => ui::INFO,
        }
    }

    fn sidebar_label(page: Page) -> &'static str {
        match page {
            Page::Main => "Quick Menu",
            Page::Report => "Report",
            other => other.title(),
        }
    }

    fn does_icon(does: Does) -> &'static str {
        match does {
            Does::Resume => ui::PLAY,
            Does::ApplyRestart => ui::REFRESH,
            Does::Open(p) => Self::page_icon(p),
            Does::Screenshot => ui::IMAGE,
            Does::CreateSaveBackup
            | Does::RestoreSaveBackup(_)
            | Does::ExportSave
            | Does::ImportSave(_) => ui::FOLDER,
            Does::Setting(_) | Does::CycleProfile(_) => ui::SLIDERS,
            Does::ReportStage(_) | Does::ReportBug => ui::INFO,
            Does::OpenHelp => ui::LINK,
            Does::Ask(Ask::Quit) => ui::CLOSE,
            Does::Ask(_) => ui::REFRESH,
            Does::Nothing => ui::INFO,
        }
    }

    /// Touch- and gamepad-friendly mobile in-game pause menu (Portrait & Landscape).
    fn draw_mobile(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        shown: &Shown,
        game: &dyn Control,
    ) {
        let c = &theme.colours;
        let safe = fm.safe;
        let u = fm.u;
        self.hits.clear();
        self.touch_preview_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.touch_preview_vp = None;

        // Fullscreen 1:1 touch layout editor directly over the live paused game frame!
        if self.page == Page::Controls && self.touch_fullscreen {
            self.draw_mobile_touch_fullscreen(canvas, theme, fm);
            return;
        }

        // Lighter scrim on Video settings so scaling/shader tweaks are visible live behind the sheet.
        let shade = if shown.see_through { c.shade.alpha(105) } else { c.shade.alpha(192) };
        canvas.clear_rgba(shade);

        if fm.portrait {
            self.draw_mobile_portrait(canvas, theme, fm, shown);
        } else {
            self.draw_mobile_landscape(canvas, theme, fm, shown, game);
        }

        // Floating feedback toast (above bottom safe edge).
        if !shown.said.is_empty() && shown.asking.is_none() {
            let toast_h = 36.0 * u;
            let max_w = (safe.w - 24.0 * u).min(420.0 * u);
            let fit = self.text.fit(&shown.said, 13.0 * u, Face::Bold, max_w - 24.0 * u);
            let tw = (self.text.width(&fit, 13.0 * u, Face::Bold) + 24.0 * u).min(max_w);
            let tr = Rect::new(
                safe.x + (safe.w - tw) * 0.5,
                safe.y + safe.h - toast_h - 10.0 * u,
                tw,
                toast_h,
            );
            canvas.rounded(tr, 18.0 * u, c.accent);
            self.text.draw_centred(
                canvas,
                (tr.x + tr.w * 0.5, tr.y + tr.h * 0.5 + 4.5 * u),
                &fit,
                13.0 * u,
                Face::Bold,
                c.on_accent,
            );
        }

        if let Some((ask, yes)) = shown.asking {
            self.hits.clear();
            self.draw_mobile_confirm(canvas, theme, fm, ask, yes);
        }
    }

    fn draw_mobile_portrait(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        shown: &Shown,
    ) {
        let c = &theme.colours;
        let safe = fm.safe;
        let u = fm.u;
        let pad = 12.0 * u;

        let is_deck = theme.style == crate::theme::UiStyle::Deck;
        let top_hud_h = if is_deck { 56.0 * u } else { 0.0 };
        if is_deck {
            // Floating frosted top HUD pill matching deck-mobile-ingame.png!
            let hud_r = Rect::new(
                safe.x + 10.0 * u,
                safe.y + 8.0 * u,
                (safe.w - 20.0 * u).max(180.0 * u),
                top_hud_h - 6.0 * u,
            );
            canvas.rounded(hud_r, 15.0 * u, Rgba(10, 14, 26, 218));
            canvas.outline(hud_r, 15.0 * u, 1.0, Rgba(255, 255, 255, 36));
            canvas.circle(
                (hud_r.x + 18.0 * u, hud_r.y + hud_r.h * 0.5),
                5.0 * u,
                Rgba::hex(0xf59e0b),
            );
            let htx = hud_r.x + 32.0 * u;
            let htw = (hud_r.w - 44.0 * u).max(80.0 * u);
            let tfit = self.text.fit(&shown.game, 14.0 * u, Face::Bold, htw);
            self.text.draw(
                canvas,
                (htx, hud_r.y + 21.0 * u),
                &tfit,
                14.0 * u,
                Face::Bold,
                Rgba::hex(0xf8fafc),
            );
            let sub = format!("PAUSED  ·  {}", shown.about);
            let sfit = self.text.fit(&sub, 11.0 * u, Face::Regular, htw);
            self.text.draw(
                canvas,
                (htx, hud_r.y + 39.0 * u),
                &sfit,
                11.0 * u,
                Face::Regular,
                Rgba::hex(0x94a3b8),
            );
        }

        // DECK docks the mobile pause menu as a comfortable bottom sheet leaving ~28% of the
        // paused gameplay frame vividly visible at the top!
        let panel = if is_deck {
            let sheet_h =
                (safe.h * 0.72).clamp(320.0 * u, (safe.h - top_hud_h - 24.0 * u).max(200.0 * u));
            Rect::new(
                safe.x + 10.0 * u,
                (safe.y + safe.h - sheet_h - 10.0 * u).max(safe.y + top_hud_h + 12.0 * u),
                (safe.w - 20.0 * u).max(200.0 * u),
                sheet_h,
            )
        } else {
            Rect::new(
                safe.x + 8.0 * u,
                safe.y + 8.0 * u,
                (safe.w - 16.0 * u).max(200.0 * u),
                (safe.h - 16.0 * u).max(200.0 * u),
            )
        };
        let panel_r = if is_deck { 22.0 * u } else { 18.0 * u };
        let panel_bg =
            if shown.see_through { c.background.alpha(228) } else { c.background.alpha(244) };
        canvas.rounded(panel, panel_r, panel_bg);
        canvas.outline(
            panel,
            panel_r,
            1.0 * u,
            if is_deck { Rgba(255, 255, 255, 38) } else { c.high },
        );

        // Header bar inside sheet.
        let hdr_h = if is_deck { 62.0 * u } else { 58.0 * u };
        let hdr = Rect::new(panel.x, panel.y, panel.w, hdr_h);
        canvas.rounded(Rect::new(hdr.x, hdr.y, hdr.w, hdr.h), panel_r, c.panel);
        canvas.fill(Rect::new(hdr.x, hdr.y + hdr.h - panel_r, hdr.w, panel_r), c.panel);
        canvas.fill(Rect::new(hdr.x, hdr.y + hdr.h - 1.0, hdr.w, 1.0), c.high);

        let resume_w = if shown.page == Page::Main { 104.0 * u } else { 42.0 * u };
        let resume_h = 40.0 * u;
        let resume_r = Rect::new(
            hdr.x + hdr.w - pad - resume_w,
            hdr.y + (hdr.h - resume_h) * 0.5,
            resume_w,
            resume_h,
        );
        // Highlight header Resume button when gamepad focus is on the Resume row (Main portrait).
        let resume_focused = shown.page == Page::Main
            && shown.rows.get(shown.chosen).is_some_and(|r| r.does == Does::Resume);
        canvas.rounded(resume_r, 12.0 * u, c.accent);
        if resume_focused {
            canvas.outline(resume_r, 12.0 * u, 2.2 * u, Rgba::hex(0xffffff));
        }
        if shown.page == Page::Main {
            let tx = resume_r.x + 14.0 * u;
            let by = resume_r.y + resume_r.h * 0.5 + 5.0 * u;
            self.text.draw(canvas, (tx, by), ui::PLAY, 14.5 * u, Face::Icons, c.on_accent);
            self.text.draw(
                canvas,
                (tx + 20.0 * u, by),
                "Resume",
                14.0 * u,
                Face::Bold,
                c.on_accent,
            );
        } else {
            self.text.draw_centred(
                canvas,
                (resume_r.x + resume_r.w * 0.5 + 1.0 * u, resume_r.y + resume_r.h * 0.5 + 5.5 * u),
                ui::PLAY,
                16.0 * u,
                Face::Icons,
                c.on_accent,
            );
        }
        self.hits.push((resume_r, MenuHit::Resume));

        let mut hx = hdr.x + pad;
        if shown.page != Page::Main {
            let back_s = 40.0 * u;
            let back_r = Rect::new(hx, hdr.y + (hdr.h - back_s) * 0.5, back_s, back_s);
            canvas.rounded(back_r, 11.0 * u, c.raised);
            self.text.draw_centred(
                canvas,
                (back_r.x + back_r.w * 0.5, back_r.y + back_r.h * 0.5 + 5.5 * u),
                ui::ARROW_LEFT,
                17.0 * u,
                Face::Icons,
                c.text,
            );
            self.hits.push((back_r, MenuHit::Back));
            hx += back_s + 10.0 * u;
        }

        let title_w = (resume_r.x - hx - 10.0 * u).max(60.0 * u);
        if shown.page == Page::Main && is_deck {
            self.text.draw(
                canvas,
                (hx, hdr.y + 21.0 * u),
                "QUICK ACCESS BLADE",
                10.5 * u,
                Face::Bold,
                c.accent,
            );
            let tfit = self.text.fit(&shown.game, 17.0 * u, Face::Bold, title_w);
            self.text.draw(canvas, (hx, hdr.y + 44.0 * u), &tfit, 17.0 * u, Face::Bold, c.text);
        } else if shown.page == Page::Main {
            let tfit = self.text.fit(&shown.game, 16.5 * u, Face::Bold, title_w);
            self.text.draw(canvas, (hx, hdr.y + 25.0 * u), &tfit, 16.5 * u, Face::Bold, c.text);
            let sub_col = if shown.stopped { c.danger } else { c.dim };
            let sfit = self.text.fit(&shown.about, 11.5 * u, Face::Regular, title_w);
            self.text.draw(canvas, (hx, hdr.y + 44.0 * u), &sfit, 11.5 * u, Face::Regular, sub_col);
        } else {
            let tfit = self.text.fit(shown.page.title(), 17.5 * u, Face::Bold, title_w);
            self.text.draw(
                canvas,
                (hx, hdr.y + hdr.h * 0.5 + 6.0 * u),
                &tfit,
                17.5 * u,
                Face::Bold,
                c.text,
            );
        }

        let mut cur_y = hdr.y + hdr.h + 10.0 * u;
        let inner_x = panel.x + pad;
        let inner_w = panel.w - pad * 2.0;

        // Pending restart banner when an at-reset core setting changed.
        if !shown.pending_reset.is_empty()
            && !shown.page.has_slots()
            && shown.page != Page::Controls
        {
            cur_y = self.draw_mobile_restart_banner(
                canvas,
                u,
                inner_x,
                cur_y,
                inner_w,
                &shown.pending_reset,
            );
        }

        let body =
            Rect::new(inner_x, cur_y, inner_w, (panel.y + panel.h - pad - cur_y).max(80.0 * u));
        match shown.page {
            Page::Main => self.draw_mobile_main_portrait(canvas, theme, u, body, shown),
            Page::SaveStates => self.draw_mobile_slots(canvas, theme, u, body, shown, 2),
            Page::Controls => self.draw_mobile_controls(canvas, theme, fm, body),
            _ => self.draw_mobile_rows(canvas, theme, u, body, shown, true),
        }
    }

    fn draw_mobile_landscape(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        shown: &Shown,
        game: &dyn Control,
    ) {
        let c = &theme.colours;
        let safe = fm.safe;
        let u = fm.u;
        let pad = 10.0 * u;
        let gap = 10.0 * u;

        let side_w = (safe.w * 0.28).clamp(186.0 * u, 224.0 * u);
        let side = Rect::new(
            safe.x + 6.0 * u,
            safe.y + 6.0 * u,
            side_w,
            (safe.h - 12.0 * u).max(160.0 * u),
        );
        let pane_x = side.x + side.w + gap;
        let pane_w = (safe.x + safe.w - 6.0 * u - pane_x).max(200.0 * u);
        let pane = Rect::new(pane_x, side.y, pane_w, side.h);

        let panel_bg = if shown.see_through { c.panel.alpha(228) } else { c.panel.alpha(248) };
        canvas.rounded(side, 16.0 * u, panel_bg);
        canvas.outline(side, 16.0 * u, 1.0 * u, c.high);

        // Sidebar header: Game Title + Emulator + Full-width Resume button.
        let mut sy = side.y + pad;
        let sx = side.x + pad;
        let sw = side.w - pad * 2.0;

        if theme.style == crate::theme::UiStyle::Deck {
            self.text.draw(
                canvas,
                (sx, sy + 10.0 * u),
                "QUICK ACCESS BLADE",
                9.5 * u,
                Face::Bold,
                c.accent,
            );
            sy += 14.0 * u;
        }
        let gfit = self.text.fit(&shown.game, 14.5 * u, Face::Bold, sw);
        self.text.draw(canvas, (sx, sy + 15.0 * u), &gfit, 14.5 * u, Face::Bold, c.text);
        let sub_col = if shown.stopped { c.danger } else { c.dim };
        let afit = self.text.fit(&shown.about, 11.0 * u, Face::Regular, sw);
        self.text.draw(canvas, (sx, sy + 30.0 * u), &afit, 11.0 * u, Face::Regular, sub_col);
        sy += 38.0 * u;

        let res_h = 38.0 * u;
        let res_r = Rect::new(sx, sy, sw, res_h);
        canvas.rounded(res_r, 11.0 * u, c.accent);
        let r_mid = res_r.y + res_r.h * 0.5 + 4.5 * u;
        let r_txt_w = self.text.width("Resume", 13.5 * u, Face::Bold) + 20.0 * u;
        let rx0 = res_r.x + (res_r.w - r_txt_w) * 0.5;
        self.text.draw(canvas, (rx0, r_mid), ui::PLAY, 14.0 * u, Face::Icons, c.on_accent);
        self.text.draw(
            canvas,
            (rx0 + 20.0 * u, r_mid),
            "Resume",
            13.5 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((res_r, MenuHit::Resume));
        sy += res_h + 10.0 * u;

        // Bottom pinned quick utility bar (Screenshot | Reset | Quit).
        let util_h = 36.0 * u;
        let util_y = side.y + side.h - pad - util_h;
        let ugap = 6.0 * u;
        let uw = (sw - ugap * 2.0) / 3.0;
        let utils = [
            (ui::IMAGE, c.raised, c.text, MenuHit::Screenshot),
            (ui::REFRESH, c.raised, c.text, MenuHit::Ask(Ask::SoftReset)),
            (ui::CLOSE, c.danger.alpha(38), c.danger, MenuHit::Ask(Ask::Quit)),
        ];
        for (i, &(icon, bg, fg, hit)) in utils.iter().enumerate() {
            let ur = Rect::new(sx + i as f32 * (uw + ugap), util_y, uw, util_h);
            canvas.rounded(ur, 10.0 * u, bg);
            self.text.draw_centred(
                canvas,
                (ur.x + ur.w * 0.5, ur.y + ur.h * 0.5 + 5.5 * u),
                icon,
                16.0 * u,
                Face::Icons,
                fg,
            );
            self.hits.push((ur, hit));
        }

        // Vertical page list between Resume and Utility bar.
        let pages = self.sidebar_pages(game);
        let list_h = (util_y - 8.0 * u - sy).max(40.0 * u);
        let item_gap = 4.0 * u;
        let item_h = ((list_h - item_gap * (pages.len().saturating_sub(1) as f32))
            / pages.len().max(1) as f32)
            .clamp(30.0 * u, 40.0 * u);
        let used_slots = game.session().slots().iter().filter(|s| s.saved.is_some()).count();

        let nav_clip = Rect::new(sx, sy, sw, list_h);
        canvas.clip(nav_clip);
        for (idx, &pg) in pages.iter().enumerate() {
            let r = Rect::new(sx, sy + idx as f32 * (item_h + item_gap), sw, item_h);
            if r.y + r.h > nav_clip.y + nav_clip.h + 2.0 {
                break;
            }
            let active = pg == shown.page;
            canvas.rounded(r, 10.0 * u, if active { c.accent } else { c.raised.alpha(160) });
            if active && self.sidebar_focus {
                canvas.outline(r, 10.0 * u, 2.2 * u, Rgba::hex(0xffffff));
            }
            let fg = if active { c.on_accent } else { c.text };
            let by = r.y + r.h * 0.5 + 4.5 * u;
            self.text.draw(
                canvas,
                (r.x + 10.0 * u, by),
                Self::page_icon(pg),
                14.5 * u,
                Face::Icons,
                fg,
            );
            let badge =
                if pg == Page::SaveStates { Some(format!("{used_slots}/{SLOTS}")) } else { None };
            let badge_w =
                badge.as_ref().map_or(0.0, |b| self.text.width(b, 11.0 * u, Face::Bold) + 8.0 * u);
            let lfit = self.text.fit(
                Self::sidebar_label(pg),
                12.5 * u,
                Face::Bold,
                (r.w - 34.0 * u - badge_w).max(40.0 * u),
            );
            self.text.draw(canvas, (r.x + 30.0 * u, by), &lfit, 12.5 * u, Face::Bold, fg);
            if let Some(b) = badge {
                let bw = self.text.width(&b, 11.0 * u, Face::Bold);
                self.text.draw(
                    canvas,
                    (r.x + r.w - bw - 8.0 * u, by),
                    &b,
                    11.0 * u,
                    Face::Bold,
                    if active { c.on_accent } else { c.dim },
                );
            }
            self.hits.push((r, MenuHit::OpenPage(pg)));
        }
        canvas.unclip();

        // Right Content Pane.
        let content_bg =
            if shown.see_through { c.background.alpha(224) } else { c.background.alpha(246) };
        canvas.rounded(pane, 16.0 * u, content_bg);
        canvas.outline(pane, 16.0 * u, 1.0 * u, c.high);

        let mut cy = pane.y + pad;
        let cx = pane.x + pad;
        let cw = pane.w - pad * 2.0;

        // Compact pane title row (only when not on Controls so Controls gets maximum height).
        if shown.page != Page::Controls {
            let hdr_txt = match shown.page {
                Page::Main => "Quick Actions",
                other => other.title(),
            };
            self.text.draw(
                canvas,
                (cx + 2.0 * u, cy + 17.0 * u),
                hdr_txt,
                16.0 * u,
                Face::Bold,
                c.text,
            );
            if shown.page == Page::SaveStates {
                let sum = format!("{used_slots} of {SLOTS} slots used");
                let sw_txt = self.text.width(&sum, 12.0 * u, Face::Regular);
                self.text.draw(
                    canvas,
                    (cx + cw - sw_txt - 2.0 * u, cy + 16.0 * u),
                    &sum,
                    12.0 * u,
                    Face::Regular,
                    c.dim,
                );
            }
            cy += 26.0 * u;
        }

        if !shown.pending_reset.is_empty()
            && !shown.page.has_slots()
            && shown.page != Page::Controls
        {
            cy = self.draw_mobile_restart_banner(canvas, u, cx, cy, cw, &shown.pending_reset);
        }

        let body = Rect::new(cx, cy, cw, (pane.y + pane.h - pad - cy).max(80.0 * u));
        match shown.page {
            Page::SaveStates => self.draw_mobile_slots(canvas, theme, u, body, shown, 3),
            Page::Controls => self.draw_mobile_controls(canvas, theme, fm, body),
            _ => self.draw_mobile_rows(canvas, theme, u, body, shown, !self.sidebar_focus),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_restart_banner(
        &mut self,
        canvas: &mut Canvas<'_>,
        u: f32,
        x: f32,
        y: f32,
        w: f32,
        pending: &[String],
    ) -> f32 {
        let warn = Rgba::hex(0xd99b26);
        let bh = 42.0 * u;
        let banner = Rect::new(x, y, w, bh);
        canvas.rounded(banner, 10.0 * u, warn.alpha(36));
        canvas.outline(banner, 10.0 * u, 1.5 * u, warn);
        let btn_w = 114.0 * u;
        let msg = format!("Restart to apply: {}", pending.join(", "));
        let fit =
            self.text.fit(&msg, 12.0 * u, Face::Bold, (banner.w - btn_w - 20.0 * u).max(60.0 * u));
        self.text.draw(
            canvas,
            (banner.x + 10.0 * u, banner.y + banner.h * 0.5 + 4.5 * u),
            &fit,
            12.0 * u,
            Face::Bold,
            warn,
        );
        let btn = Rect::new(
            banner.x + banner.w - btn_w - 5.0 * u,
            banner.y + 5.0 * u,
            btn_w,
            bh - 10.0 * u,
        );
        canvas.rounded(btn, 8.0 * u, warn);
        self.text.draw_centred(
            canvas,
            (btn.x + btn.w * 0.5, btn.y + btn.h * 0.5 + 4.5 * u),
            "Restart Now",
            12.0 * u,
            Face::Bold,
            Rgba::hex(0x0b1017),
        );
        self.hits.push((btn, MenuHit::ApplyRestart));
        y + bh + 8.0 * u
    }

    fn draw_mobile_main_portrait(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        u: f32,
        area: Rect,
        shown: &Shown,
    ) {
        let c = &theme.colours;
        let slot_sub = shown
            .rows
            .iter()
            .find(|r| r.does == Does::Open(Page::SaveStates))
            .map(|r| r.value.trim_end_matches(" used").to_owned())
            .unwrap_or_else(|| format!("0 / {SLOTS}"));

        // Top 2x2 Quick Action hero grid (always 1 tap away in Portrait).
        let qgap = 8.0 * u;
        let qh = 62.0 * u;
        let qw = (area.w - qgap) * 0.5;
        let quick = [
            (
                ui::DATABASE,
                "Save States",
                slot_sub,
                MenuHit::OpenPage(Page::SaveStates),
                Does::Open(Page::SaveStates),
            ),
            (
                ui::CONTROLLER,
                "Controls",
                "Touch & Pad".into(),
                MenuHit::OpenPage(Page::Controls),
                Does::Open(Page::Controls),
            ),
            (
                ui::FOLDER,
                "Game Saves",
                "SRAM / Backup".into(),
                MenuHit::OpenPage(Page::GameSaves),
                Does::Open(Page::GameSaves),
            ),
            (ui::IMAGE, "Screenshot", "Save PNG".into(), MenuHit::Screenshot, Does::Screenshot),
        ];
        for (i, (icon, title, sub, hit, does)) in quick.iter().enumerate() {
            let col = i % 2;
            let row = i / 2;
            let r = Rect::new(
                area.x + col as f32 * (qw + qgap),
                area.y + row as f32 * (qh + qgap),
                qw,
                qh,
            );
            let focused = shown.rows.get(shown.chosen).is_some_and(|rw| rw.does == *does);
            canvas.rounded(r, 13.0 * u, if focused { c.raised } else { c.panel });
            canvas.outline(
                r,
                13.0 * u,
                if focused { 2.0 * u } else { 1.0 * u },
                if focused { c.accent } else { c.high },
            );
            self.text.draw(
                canvas,
                (r.x + 12.0 * u, r.y + r.h * 0.5 + 6.0 * u),
                icon,
                20.0 * u,
                Face::Icons,
                c.accent,
            );
            let tx = r.x + 40.0 * u;
            let tw = (r.w - 48.0 * u).max(40.0 * u);
            let tfit = self.text.fit(title, 13.5 * u, Face::Bold, tw);
            self.text.draw(canvas, (tx, r.y + 26.0 * u), &tfit, 13.5 * u, Face::Bold, c.text);
            let sfit = self.text.fit(sub, 11.5 * u, Face::Regular, tw);
            self.text.draw(canvas, (tx, r.y + 46.0 * u), &sfit, 11.5 * u, Face::Regular, c.dim);
            self.hits.push((r, *hit));
        }

        let list_y = area.y + qh * 2.0 + qgap + 12.0 * u;
        let list_area = Rect::new(area.x, list_y, area.w, (area.y + area.h - list_y).max(60.0 * u));
        // Skip rows already represented by the header Resume pill and 2x2 Quick Action hero tiles.
        let keep = |d: Does| {
            !matches!(
                d,
                Does::Resume
                    | Does::Open(Page::SaveStates | Page::Controls | Page::GameSaves)
                    | Does::Screenshot
            )
        };
        self.draw_mobile_rows_filtered(canvas, theme, u, list_area, shown, true, keep);
    }

    fn draw_mobile_rows(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        u: f32,
        area: Rect,
        shown: &Shown,
        show_focus: bool,
    ) {
        self.draw_mobile_rows_filtered(canvas, theme, u, area, shown, show_focus, |_| true);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_rows_filtered(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        u: f32,
        area: Rect,
        shown: &Shown,
        show_focus: bool,
        keep: impl Fn(Does) -> bool,
    ) {
        let c = &theme.colours;
        let row_h = 56.0 * u;
        let gap = 7.0 * u;
        let step = row_h + gap;
        let visible_rows: Vec<(usize, &Row)> =
            shown.rows.iter().enumerate().filter(|(_, r)| keep(r.does)).collect();
        let whole = visible_rows.len() as f32 * step;
        self.mobile_max_scroll = (whole - area.h).max(0.0);
        if self.mobile_follow
            && let Some(vis_pos) = visible_rows.iter().position(|(idx, _)| *idx == shown.chosen)
        {
            let target = vis_pos as f32 * step;
            if target < self.mobile_scroll {
                self.mobile_scroll = target;
            } else if target + row_h > self.mobile_scroll + area.h {
                self.mobile_scroll = target + row_h - area.h;
            }
            self.mobile_follow = false;
        }
        self.mobile_scroll = self.mobile_scroll.clamp(0.0, self.mobile_max_scroll);

        canvas.clip(area);
        let mut y = area.y - (self.mobile_scroll + self.scroll_over.offset);
        for (idx, row) in visible_rows {
            let r = Rect::new(area.x, y, area.w, row_h);
            if r.y + r.h >= area.y && r.y <= area.y + area.h {
                let focused = show_focus && idx == shown.chosen;
                let danger = matches!(row.does, Does::Ask(Ask::Quit));
                let bg = if danger {
                    if focused { c.danger.alpha(62) } else { c.danger.alpha(30) }
                } else if focused {
                    c.raised
                } else {
                    c.panel
                };
                canvas.rounded(r, 12.0 * u, bg);
                if focused {
                    canvas.outline(r, 12.0 * u, 2.0 * u, if danger { c.danger } else { c.accent });
                } else if danger {
                    canvas.outline(r, 12.0 * u, 1.0 * u, c.danger.alpha(120));
                }

                let icon_col = if danger { c.danger } else { c.accent };
                let icon = Self::does_icon(row.does);
                self.text.draw(
                    canvas,
                    (r.x + 14.0 * u, r.y + r.h * 0.5 + 6.0 * u),
                    icon,
                    17.0 * u,
                    Face::Icons,
                    icon_col,
                );

                let tx = r.x + 42.0 * u;
                let has_chevron = matches!(row.does, Does::Open(_));
                let val_w = if row.value.is_empty() {
                    0.0
                } else {
                    (self.text.width(&row.value, 12.5 * u, Face::Bold) + 18.0 * u).min(r.w * 0.42)
                };
                let right_reserve = val_w + if has_chevron { 24.0 * u } else { 12.0 * u };
                let max_tw = (r.x + r.w - right_reserve - tx - 8.0 * u).max(60.0 * u);

                let lbl_col = if danger { c.danger } else { c.text };
                let lfit = self.text.fit(&row.label, 14.5 * u, Face::Bold, max_tw);
                if row.detail.is_empty() {
                    self.text.draw(
                        canvas,
                        (tx, r.y + r.h * 0.5 + 5.0 * u),
                        &lfit,
                        14.5 * u,
                        Face::Bold,
                        lbl_col,
                    );
                } else {
                    self.text.draw(
                        canvas,
                        (tx, r.y + 24.0 * u),
                        &lfit,
                        14.5 * u,
                        Face::Bold,
                        lbl_col,
                    );
                    let dfit = self.text.fit(&row.detail, 11.5 * u, Face::Regular, max_tw);
                    self.text.draw(
                        canvas,
                        (tx, r.y + 43.0 * u),
                        &dfit,
                        11.5 * u,
                        Face::Regular,
                        c.dim,
                    );
                }

                let mut rx = r.x + r.w - 12.0 * u;
                if has_chevron {
                    self.text.draw(
                        canvas,
                        (rx - 14.0 * u, r.y + r.h * 0.5 + 5.5 * u),
                        ui::CARET_RIGHT,
                        15.0 * u,
                        Face::Icons,
                        c.dim,
                    );
                    rx -= 20.0 * u;
                }
                if !row.value.is_empty() {
                    let pill = Rect::new(rx - val_w, r.y + 11.0 * u, val_w, r.h - 22.0 * u);
                    canvas.rounded(pill, 8.0 * u, c.background);
                    let vfit = self.text.fit(&row.value, 12.0 * u, Face::Bold, pill.w - 10.0 * u);
                    self.text.draw_centred(
                        canvas,
                        (pill.x + pill.w * 0.5, pill.y + pill.h * 0.5 + 4.0 * u),
                        &vfit,
                        12.0 * u,
                        Face::Bold,
                        c.accent,
                    );
                }

                let y0 = r.y.max(area.y);
                let y1 = (r.y + r.h).min(area.y + area.h);
                if y1 > y0 {
                    self.hits.push((Rect::new(r.x, y0, r.w, y1 - y0), MenuHit::Item(idx)));
                }
            }
            y += step;
        }
        canvas.unclip();
    }

    fn draw_mobile_slots(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        u: f32,
        area: Rect,
        shown: &Shown,
        cols: usize,
    ) {
        let c = &theme.colours;
        let gap = 10.0 * u;
        let cell_w = ((area.w - gap * (cols as f32 - 1.0)) / cols as f32).max(110.0 * u);
        let shot_h = (cell_w * 0.58).clamp(68.0 * u, 116.0 * u);
        let cell_h = shot_h + 72.0 * u;
        let step_y = cell_h + gap;
        let total_rows = shown.slots.len().div_ceil(cols);
        let whole_h = total_rows as f32 * step_y;
        self.mobile_max_scroll = (whole_h - area.h).max(0.0);

        if self.mobile_follow && !shown.slots.is_empty() {
            let row = shown.chosen / cols;
            let target = row as f32 * step_y;
            if target < self.mobile_scroll {
                self.mobile_scroll = target;
            } else if target + cell_h > self.mobile_scroll + area.h {
                self.mobile_scroll = target + cell_h - area.h;
            }
            self.mobile_follow = false;
        }
        self.mobile_scroll = self.mobile_scroll.clamp(0.0, self.mobile_max_scroll);

        canvas.clip(area);
        let scroll_vis = self.mobile_scroll + self.scroll_over.offset;
        for (i, slot) in shown.slots.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let cell = Rect::new(
                area.x + col as f32 * (cell_w + gap),
                area.y + row as f32 * step_y - scroll_vis,
                cell_w,
                cell_h,
            );
            if cell.y + cell.h < area.y || cell.y > area.y + area.h {
                continue;
            }
            let chosen = !self.sidebar_focus && i == shown.chosen;
            canvas.rounded(cell, 12.0 * u, if chosen { c.raised } else { c.panel });
            canvas.outline(
                cell,
                12.0 * u,
                if chosen { 2.2 * u } else { 1.0 * u },
                if chosen { c.accent } else { c.high },
            );

            // Screenshot preview box.
            let pad = 7.0 * u;
            let shot = Rect::new(cell.x + pad, cell.y + pad, cell.w - pad * 2.0, shot_h);
            canvas.rounded(shot, 8.0 * u, c.background);
            if let Some(Some(pic)) = self.pictures.get(slot.slot) {
                let shape = pic.shape().max(0.1);
                let (w, h) = if shot.w / shot.h > shape {
                    (shot.h * shape, shot.h)
                } else {
                    (shot.w, shot.w / shape)
                };
                let fitted =
                    Rect::new(shot.x + (shot.w - w) * 0.5, shot.y + (shot.h - h) * 0.5, w, h);
                canvas.image(fitted, pic, 1.0);
            } else {
                self.text.draw_centred(
                    canvas,
                    (shot.x + shot.w * 0.5, shot.y + shot.h * 0.5 + 4.5 * u),
                    "Empty",
                    12.5 * u,
                    Face::Regular,
                    c.dim,
                );
            }

            // Corner slot pill badge.
            let badge_txt = format!("Slot {}", slot.slot);
            let bw = self.text.width(&badge_txt, 10.5 * u, Face::Bold) + 12.0 * u;
            let badge = Rect::new(shot.x + 5.0 * u, shot.y + 5.0 * u, bw, 19.0 * u);
            canvas.rounded(badge, 6.0 * u, Rgba(12, 16, 24, 215));
            self.text.draw_centred(
                canvas,
                (badge.x + badge.w * 0.5, badge.y + badge.h * 0.5 + 3.5 * u),
                &badge_txt,
                10.5 * u,
                Face::Bold,
                c.text,
            );

            // Corner delete button when slot is used.
            if slot.used {
                let del_s = 24.0 * u;
                let del_r =
                    Rect::new(shot.x + shot.w - del_s - 4.0 * u, shot.y + 4.0 * u, del_s, del_s);
                canvas.rounded(del_r, 7.0 * u, c.danger.alpha(190));
                self.text.draw_centred(
                    canvas,
                    (del_r.x + del_r.w * 0.5, del_r.y + del_r.h * 0.5 + 4.5 * u),
                    ui::TRASH,
                    12.5 * u,
                    Face::Icons,
                    Rgba::hex(0xffffff),
                );
                let y0 = del_r.y.max(area.y);
                let y1 = (del_r.y + del_r.h).min(area.y + area.h);
                if y1 > y0 {
                    self.hits.push((
                        Rect::new(del_r.x, y0, del_r.w, y1 - y0),
                        MenuHit::SlotDelete(slot.slot),
                    ));
                }
            }

            // Timestamp line.
            let meta_y = shot.y + shot.h + 17.0 * u;
            let wfit = self.text.fit(&slot.when, 11.5 * u, Face::Regular, shot.w);
            self.text.draw(
                canvas,
                (shot.x + 2.0 * u, meta_y),
                &wfit,
                11.5 * u,
                Face::Regular,
                c.dim,
            );

            // Action row: Save + Load buttons.
            let btn_y = cell.y + cell.h - 36.0 * u - pad;
            let btn_h = 34.0 * u;
            let bgap = 6.0 * u;
            let half_w = (shot.w - bgap) * 0.5;
            let save_r = Rect::new(shot.x, btn_y, half_w, btn_h);
            let load_r = Rect::new(shot.x + half_w + bgap, btn_y, half_w, btn_h);

            canvas.rounded(save_r, 8.0 * u, c.accent);
            self.text.draw_centred(
                canvas,
                (save_r.x + save_r.w * 0.5, save_r.y + save_r.h * 0.5 + 4.5 * u),
                "Save",
                12.5 * u,
                Face::Bold,
                c.on_accent,
            );
            let sy0 = save_r.y.max(area.y);
            let sy1 = (save_r.y + save_r.h).min(area.y + area.h);
            if sy1 > sy0 {
                self.hits.push((
                    Rect::new(save_r.x, sy0, save_r.w, sy1 - sy0),
                    MenuHit::SlotSave(slot.slot),
                ));
            }

            canvas.rounded(
                load_r,
                8.0 * u,
                if slot.used { c.raised } else { c.background.alpha(120) },
            );
            if slot.used {
                canvas.outline(load_r, 8.0 * u, 1.0 * u, c.accent.alpha(150));
            }
            self.text.draw_centred(
                canvas,
                (load_r.x + load_r.w * 0.5, load_r.y + load_r.h * 0.5 + 4.5 * u),
                "Load",
                12.5 * u,
                Face::Bold,
                if slot.used { c.text } else { c.dim.alpha(110) },
            );
            if slot.used && sy1 > sy0 {
                self.hits.push((
                    Rect::new(load_r.x, sy0, load_r.w, sy1 - sy0),
                    MenuHit::SlotLoad(slot.slot),
                ));
            }
        }
        canvas.unclip();
    }

    fn draw_mobile_controls(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        area: Rect,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let has_pad = !self.live_pads.is_empty();
        let active_tab = if has_pad { self.mobile_ctrl_tab } else { MobileCtrlTab::Touch };

        // 50/50 split bar: Touch Controls | Gamepad (grayed out if no physical gamepad detected).
        let seg_h = if fm.portrait { 42.0 * u } else { 34.0 * u };
        let gap = 8.0 * u;
        let half_w = (area.w - gap) * 0.5;
        let left_r = Rect::new(area.x, area.y, half_w, seg_h);
        let right_r = Rect::new(area.x + half_w + gap, area.y, half_w, seg_h);

        let touch_on = active_tab == MobileCtrlTab::Touch;
        canvas.rounded(left_r, 11.0 * u, if touch_on { c.accent } else { c.raised });
        self.text.draw_centred(
            canvas,
            (left_r.x + left_r.w * 0.5, left_r.y + left_r.h * 0.5 + 4.5 * u),
            "Touch Controls",
            13.5 * u,
            Face::Bold,
            if touch_on { c.on_accent } else { c.text },
        );
        self.hits.push((left_r, MenuHit::MobileCtrlTab(MobileCtrlTab::Touch)));

        let pad_on = active_tab == MobileCtrlTab::Gamepad;
        let rbg = if !has_pad {
            c.panel.alpha(140)
        } else if pad_on {
            c.accent
        } else {
            c.raised
        };
        let rfg = if !has_pad {
            c.dim.alpha(140)
        } else if pad_on {
            c.on_accent
        } else {
            c.text
        };
        canvas.rounded(right_r, 11.0 * u, rbg);
        let pad_lbl = if has_pad { "Gamepad" } else { "Gamepad (None)" };
        let pfit = self.text.fit(pad_lbl, 13.5 * u, Face::Bold, right_r.w - 14.0 * u);
        self.text.draw_centred(
            canvas,
            (right_r.x + right_r.w * 0.5, right_r.y + right_r.h * 0.5 + 4.5 * u),
            &pfit,
            13.5 * u,
            Face::Bold,
            rfg,
        );
        self.hits.push((right_r, MenuHit::MobileCtrlTab(MobileCtrlTab::Gamepad)));

        let body = Rect::new(
            area.x,
            area.y + seg_h + 10.0 * u,
            area.w,
            (area.h - seg_h - 10.0 * u).max(80.0 * u),
        );
        match active_tab {
            MobileCtrlTab::Touch => self.draw_mobile_controls_touch(canvas, theme, fm, body),
            MobileCtrlTab::Gamepad => self.draw_mobile_controls_gamepad(canvas, theme, fm, body),
        }
    }

    fn draw_mobile_controls_touch(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        area: Rect,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let Some(layout) = self.touch_layout.clone() else { return };
        let orient =
            if fm.portrait { TouchOrientation::Portrait } else { TouchOrientation::Landscape };

        // Split into preview + controls stack (top/bottom in Portrait, left/right in Landscape).
        let (prev_space, ctrl_space) = if fm.portrait {
            let ctrl_h = 204.0 * u;
            let ph = (area.h - ctrl_h - 10.0 * u).max(110.0 * u);
            (
                Rect::new(area.x, area.y, area.w, ph),
                Rect::new(area.x, area.y + ph + 10.0 * u, area.w, area.h - ph - 10.0 * u),
            )
        } else {
            let cw = (area.w * 0.44).clamp(180.0 * u, 250.0 * u);
            let pw = (area.w - cw - 10.0 * u).max(120.0 * u);
            (
                Rect::new(area.x, area.y, pw, area.h),
                Rect::new(area.x + pw + 10.0 * u, area.y, cw, area.h),
            )
        };

        // Live WYSIWYG touch layout mini preview.
        let phone_aspect = match orient {
            TouchOrientation::Portrait => 9.0 / 17.5,
            TouchOrientation::Landscape => 17.5 / 9.0,
        };
        let (pw, ph) = if prev_space.w / prev_space.h > phone_aspect {
            (prev_space.h * phone_aspect, prev_space.h)
        } else {
            (prev_space.w, prev_space.w / phone_aspect)
        };
        let pw_u = pw.round().max(64.0) as u32;
        let ph_u = ph.round().max(64.0) as u32;
        let prect = Rect::new(
            (prev_space.x + (prev_space.w - pw_u as f32) * 0.5).round(),
            (prev_space.y + (prev_space.h - ph_u as f32) * 0.5).round(),
            pw_u as f32,
            ph_u as f32,
        );
        let frame =
            Rect::new(prect.x - 3.0 * u, prect.y - 3.0 * u, prect.w + 6.0 * u, prect.h + 6.0 * u);
        canvas.rounded(frame, 12.0 * u, Rgba::hex(0x0b0e14));
        canvas.outline(frame, 12.0 * u, 1.2 * u, c.high);
        let ct = console_theme(&layout.system);
        let vp = compute_viewport_for((pw_u, ph_u), [0.0; 4], ct.aspect, &layout);
        let gr = Rect::new(
            prect.x + vp.game_rect[0],
            prect.y + vp.game_rect[1],
            vp.game_rect[2],
            vp.game_rect[3],
        );
        canvas.fill(prect, Rgba::hex(0x07090d));
        canvas.fill(gr, Rgba(22, 30, 44, 255));
        canvas.outline(gr, 2.0, 1.0, Rgba(ct.accent[0], ct.accent[1], ct.accent[2], 140));
        let needed = pw_u as usize * ph_u as usize * 4;
        if self.touch_rgba.len() != needed {
            self.touch_rgba.resize(needed, 0);
        }
        render_rgba(&mut self.touch_rgba, &layout, &vp, None, self.touch_selected.as_deref());
        canvas.blit_rgba((prect.x as i32, prect.y as i32), &self.touch_rgba, (pw_u, ph_u));
        crate::mobile::draw_screen_handles(
            canvas,
            gr,
            vp.unit,
            self.touch_selected.as_deref() == Some("screen"),
        );
        self.touch_preview_rect = prect;
        self.touch_preview_vp = Some(vp);

        // Controls stack: Enabled On/Off + Overlay/Bezel + Size -/+ + Opacity -/+ + 1:1 + Reset.
        let mut cy = ctrl_space.y;
        let bh = if fm.portrait { 34.0 * u } else { 32.0 * u };
        let gap = 6.0 * u;
        let en_w = (ctrl_space.w * 0.34).clamp(76.0 * u, 96.0 * u);
        let mode_w = ((ctrl_space.w - en_w - gap * 2.0) * 0.5).max(52.0 * u);

        // Hard On/Off toggle (useful for Nintendo DS touch play or controller-only setups).
        let en_r = Rect::new(ctrl_space.x, cy, en_w, bh);
        let en_bg = if layout.enabled { Rgba::hex(0x2f8f50) } else { c.danger.alpha(65) };
        canvas.rounded(en_r, 9.0 * u, en_bg);
        let en_lbl = if layout.enabled { "Touch: On" } else { "Touch: Off" };
        let en_fit = self.text.fit(en_lbl, 11.5 * u, Face::Bold, en_r.w - 8.0 * u);
        self.text.draw_centred(
            canvas,
            (en_r.x + en_r.w * 0.5, en_r.y + en_r.h * 0.5 + 4.0 * u),
            &en_fit,
            11.5 * u,
            Face::Bold,
            Rgba::hex(0xffffff),
        );
        self.hits.push((en_r, MenuHit::TouchEnabled));

        let mx0 = en_r.x + en_r.w + gap;
        for (i, (mode, lbl)) in
            [(TouchMode::Overlay, "Overlay"), (TouchMode::Bezel, "Bezel")].iter().enumerate()
        {
            let r = Rect::new(mx0 + i as f32 * (mode_w + gap), cy, mode_w, bh);
            let on = layout.enabled && layout.mode == *mode;
            canvas.rounded(r, 9.0 * u, if on { c.accent } else { c.raised });
            let mfit = self.text.fit(lbl, 12.0 * u, Face::Bold, r.w - 8.0 * u);
            self.text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.0 * u),
                &mfit,
                12.0 * u,
                Face::Bold,
                if on { c.on_accent } else { c.text },
            );
            self.hits.push((r, MenuHit::TouchMode(*mode)));
        }
        cy += bh + 7.0 * u;

        let stepper = |this: &mut Self,
                       canvas: &mut Canvas<'_>,
                       y: f32,
                       lbl: &str,
                       minus_hit: MenuHit,
                       plus_hit: MenuHit| {
            let bs = 38.0 * u;
            let mr = Rect::new(ctrl_space.x, y, bs, bh);
            let pr = Rect::new(ctrl_space.x + ctrl_space.w - bs, y, bs, bh);
            let mid = Rect::new(
                ctrl_space.x + bs + 6.0 * u,
                y,
                (ctrl_space.w - bs * 2.0 - 12.0 * u).max(40.0),
                bh,
            );
            canvas.rounded(mr, 9.0 * u, c.raised);
            canvas.rounded(pr, 9.0 * u, c.raised);
            canvas.rounded(mid, 9.0 * u, c.panel);
            this.text.draw_centred(
                canvas,
                (mr.x + mr.w * 0.5, mr.y + mr.h * 0.5 + 5.0 * u),
                "-",
                16.0 * u,
                Face::Bold,
                c.text,
            );
            this.text.draw_centred(
                canvas,
                (pr.x + pr.w * 0.5, pr.y + pr.h * 0.5 + 5.0 * u),
                "+",
                16.0 * u,
                Face::Bold,
                c.text,
            );
            let lfit = this.text.fit(lbl, 12.0 * u, Face::Bold, (mid.w - 8.0 * u).max(30.0));
            this.text.draw_centred(
                canvas,
                (mid.x + mid.w * 0.5, mid.y + mid.h * 0.5 + 4.5 * u),
                &lfit,
                12.0 * u,
                Face::Bold,
                c.text,
            );
            this.hits.push((mr, minus_hit));
            this.hits.push((pr, plus_hit));
        };

        let size_lbl = match self.touch_selected.as_deref() {
            Some("screen") => {
                let pct = (layout.screen(orient).map_or(1.0, |s| s.scale) * 100.0).round() as i32;
                format!("Screen Size ({pct}%)")
            }
            Some("bezel") => "Bezel (Drag Edge)".to_owned(),
            Some(id) => format!("Size: {id}"),
            None => "Button Size".to_owned(),
        };
        stepper(self, canvas, cy, &size_lbl, MenuHit::TouchScale(-1), MenuHit::TouchScale(1));
        cy += bh + 7.0 * u;

        if layout.mode == TouchMode::Overlay {
            let op_lbl = format!("Opacity {}%", (layout.opacity * 100.0).round() as i32);
            stepper(self, canvas, cy, &op_lbl, MenuHit::TouchOpacity(-1), MenuHit::TouchOpacity(1));
            cy += bh + 7.0 * u;
        }

        // Fullscreen 1:1 editor + Reset row
        let rst_w = 80.0 * u;
        let fs_r = Rect::new(ctrl_space.x, cy, (ctrl_space.w - rst_w - 6.0 * u).max(90.0 * u), bh);
        canvas.rounded(fs_r, 10.0 * u, c.accent);
        let ffit = self.text.fit("Edit 1:1 Over Game", 12.5 * u, Face::Bold, fs_r.w - 10.0 * u);
        self.text.draw_centred(
            canvas,
            (fs_r.x + fs_r.w * 0.5, fs_r.y + fs_r.h * 0.5 + 4.5 * u),
            &ffit,
            12.5 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((fs_r, MenuHit::TouchFullscreen(true)));

        let rst = Rect::new(fs_r.x + fs_r.w + 6.0 * u, cy, rst_w, bh);
        canvas.rounded(rst, 10.0 * u, c.danger.alpha(34));
        canvas.outline(rst, 10.0 * u, 1.0 * u, c.danger.alpha(120));
        self.text.draw_centred(
            canvas,
            (rst.x + rst.w * 0.5, rst.y + rst.h * 0.5 + 4.5 * u),
            "Reset",
            12.5 * u,
            Face::Bold,
            c.danger,
        );
        self.hits.push((rst, MenuHit::TouchReset));
        cy += bh + 10.0 * u;

        let tip =
            "Drag screen, bezel edge, or buttons directly above. Changes apply live on Resume.";
        for line in self.text.wrap(tip, 11.5 * u, Face::Regular, ctrl_space.w, 2) {
            if cy + 14.0 * u <= ctrl_space.y + ctrl_space.h {
                self.text.draw(
                    canvas,
                    (ctrl_space.x + 2.0 * u, cy + 8.0 * u),
                    &line,
                    11.5 * u,
                    Face::Regular,
                    c.dim,
                );
                cy += 15.0 * u;
            }
        }
    }

    /// 1:1 fullscreen touch control editor drawn right over the live paused game frame.
    fn draw_mobile_touch_fullscreen(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let safe = fm.safe;
        let Some(layout) = self.touch_layout.clone() else { return };
        let size = (fm.size.0.round().max(1.0) as u32, fm.size.1.round().max(1.0) as u32);
        let ct = console_theme(&layout.system);
        let vp = compute_viewport_for(size, self.display.insets, ct.aspect, &layout);

        // Render live 1:1 touch layout directly into the already-zeroed canvas buffer (no second
        // buffer copy, no double 10MB zero-fill, so dragging runs at crisp 60 fps!).
        if !canvas.is_inspecting() {
            render_rgba_over(
                canvas.pixels_mut(),
                &layout,
                &vp,
                None,
                self.touch_selected.as_deref(),
            );
        }

        // Highlight game screen bounds & corner resize handles so the player sees it can be moved and resized.
        let gr = Rect::new(vp.game_rect[0], vp.game_rect[1], vp.game_rect[2], vp.game_rect[3]);
        let screen_sel = self.touch_selected.as_deref() == Some("screen");
        canvas.outline(
            gr,
            4.0 * u,
            if screen_sel { 2.5 * u } else { 1.5 * u },
            if screen_sel { Rgba::hex(0xffffff) } else { c.accent.alpha(180) },
        );
        crate::mobile::draw_screen_handles(canvas, gr, u, screen_sel);

        self.touch_preview_rect = Rect::new(0.0, 0.0, fm.size.0, fm.size.1);
        self.touch_preview_vp = Some(vp);

        // Compact floating toolbar at top safe edge: Mode | Size -/+ | Reset | Done.
        let bar_h = 44.0 * u;
        let bar_w = (safe.w - 16.0 * u).min(460.0 * u);
        let bar = Rect::new(safe.x + (safe.w - bar_w) * 0.5, safe.y + 6.0 * u, bar_w, bar_h);
        canvas.rounded(bar, 14.0 * u, Rgba(15, 19, 27, 232));
        canvas.outline(bar, 14.0 * u, 1.2 * u, c.high);

        let pad = 6.0 * u;
        let bh = bar.h - pad * 2.0;
        let by = bar.y + pad;
        let mut bx = bar.x + pad;

        let mode_lbl = if layout.mode == TouchMode::Overlay { "Overlay" } else { "Bezel" };
        let next_mode =
            if layout.mode == TouchMode::Overlay { TouchMode::Bezel } else { TouchMode::Overlay };
        let mode_w = 72.0 * u;
        let mode_r = Rect::new(bx, by, mode_w, bh);
        canvas.rounded(mode_r, 9.0 * u, c.raised);
        self.text.draw_centred(
            canvas,
            (mode_r.x + mode_r.w * 0.5, mode_r.y + mode_r.h * 0.5 + 4.5 * u),
            mode_lbl,
            12.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((mode_r, MenuHit::TouchMode(next_mode)));
        bx += mode_w + 5.0 * u;

        let sq = 32.0 * u;
        let sm = Rect::new(bx, by, sq, bh);
        canvas.rounded(sm, 8.0 * u, c.raised);
        self.text.draw_centred(
            canvas,
            (sm.x + sm.w * 0.5, sm.y + sm.h * 0.5 + 5.0 * u),
            "-",
            16.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((sm, MenuHit::TouchScale(-1)));
        bx += sq + 4.0 * u;

        let sp = Rect::new(bx, by, sq, bh);
        canvas.rounded(sp, 8.0 * u, c.raised);
        self.text.draw_centred(
            canvas,
            (sp.x + sp.w * 0.5, sp.y + sp.h * 0.5 + 5.0 * u),
            "+",
            16.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((sp, MenuHit::TouchScale(1)));
        bx += sq + 6.0 * u;

        let done_w = 66.0 * u;
        let rst_w = 60.0 * u;
        let done_r = Rect::new(bar.x + bar.w - pad - done_w, by, done_w, bh);
        let rst_r = Rect::new(done_r.x - 5.0 * u - rst_w, by, rst_w, bh);

        let sel_space = (rst_r.x - bx - 6.0 * u).max(0.0);
        if sel_space >= 44.0 * u {
            let lbl = match self.touch_selected.as_deref() {
                Some("screen") => "Screen",
                Some("bezel") => "Bezel",
                Some(id) => id,
                None => "Drag any item",
            };
            let lfit = self.text.fit(lbl, 11.5 * u, Face::Regular, sel_space);
            self.text.draw_centred(
                canvas,
                (bx + sel_space * 0.5, by + bh * 0.5 + 4.0 * u),
                &lfit,
                11.5 * u,
                Face::Regular,
                c.dim,
            );
        }

        canvas.rounded(rst_r, 9.0 * u, c.danger.alpha(42));
        self.text.draw_centred(
            canvas,
            (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.5 + 4.5 * u),
            "Reset",
            11.5 * u,
            Face::Bold,
            c.danger,
        );
        self.hits.push((rst_r, MenuHit::TouchReset));

        canvas.rounded(done_r, 9.0 * u, c.accent);
        self.text.draw_centred(
            canvas,
            (done_r.x + done_r.w * 0.5, done_r.y + done_r.h * 0.5 + 4.5 * u),
            "Done",
            12.5 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((done_r, MenuHit::TouchFullscreen(false)));
    }

    fn draw_mobile_controls_gamepad(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        area: Rect,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let Some(ed) = self.ctrl_editor.as_ref() else { return };
        let spec = ed.spec();
        let live_pad = self.live_pads.first();
        let cap_idx = match ed.capture {
            Some(Capture::Single(i) | Capture::Wizard(i)) => Some(i),
            _ => None,
        };
        let active_idx = cap_idx.unwrap_or(ed.focused);

        let (left_col, list_area) = if fm.portrait {
            let top_h = 186.0 * u;
            (
                Rect::new(area.x, area.y, area.w, top_h),
                Rect::new(
                    area.x,
                    area.y + top_h + 10.0 * u,
                    area.w,
                    (area.h - top_h - 10.0 * u).max(60.0 * u),
                ),
            )
        } else {
            let lw = (area.w * 0.44).clamp(170.0 * u, 250.0 * u);
            let rw = (area.w - lw - 10.0 * u).max(150.0 * u);
            (
                Rect::new(area.x, area.y, lw, area.h),
                Rect::new(area.x + lw + 10.0 * u, area.y, rw, area.h),
            )
        };

        // Action row (Wizard + Reset or active Capture banner) at bottom of `left_col`.
        let act_h = 36.0 * u;
        let act_y = left_col.y + left_col.h - act_h;
        if let Some(ci) = cap_idx {
            let banner = Rect::new(left_col.x, act_y, left_col.w, act_h);
            canvas.rounded(banner, 10.0 * u, c.accent.alpha(36));
            canvas.outline(banner, 10.0 * u, 1.5 * u, c.accent);
            let cancel_w = 72.0 * u;
            let cancel_r = Rect::new(
                banner.x + banner.w - cancel_w - 4.0 * u,
                banner.y + 4.0 * u,
                cancel_w,
                act_h - 8.0 * u,
            );
            let label = spec.hotspots.get(ci).map_or("control", |h| h.label);
            let pfit = self.text.fit(
                &format!("Press {label}..."),
                12.0 * u,
                Face::Bold,
                (cancel_r.x - banner.x - 14.0 * u).max(40.0),
            );
            self.text.draw(
                canvas,
                (banner.x + 10.0 * u, banner.y + banner.h * 0.5 + 4.5 * u),
                &pfit,
                12.0 * u,
                Face::Bold,
                c.text,
            );
            canvas.rounded(cancel_r, 8.0 * u, c.raised);
            self.text.draw_centred(
                canvas,
                (cancel_r.x + cancel_r.w * 0.5, cancel_r.y + cancel_r.h * 0.5 + 4.0 * u),
                "Cancel",
                11.5 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((cancel_r, MenuHit::MobileGamepadCancelCapture));
        } else {
            let rst_w = 76.0 * u;
            let wiz_r =
                Rect::new(left_col.x, act_y, (left_col.w - rst_w - 6.0 * u).max(80.0 * u), act_h);
            canvas.rounded(wiz_r, 10.0 * u, c.accent);
            self.text.draw_centred(
                canvas,
                (wiz_r.x + wiz_r.w * 0.5, wiz_r.y + wiz_r.h * 0.5 + 4.5 * u),
                "Map All (Wizard)",
                12.5 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((wiz_r, MenuHit::MobileGamepadWizard));

            let rst_r = Rect::new(wiz_r.x + wiz_r.w + 6.0 * u, act_y, rst_w, act_h);
            canvas.rounded(rst_r, 10.0 * u, c.raised);
            self.text.draw_centred(
                canvas,
                (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.5 + 4.5 * u),
                "Reset",
                12.5 * u,
                Face::Bold,
                c.danger,
            );
            self.hits.push((rst_r, MenuHit::MobileGamepadResetAll));
        }

        // Controller illustration PNG preview card with live hotspots.
        let pcard = Rect::new(
            left_col.x,
            left_col.y,
            left_col.w,
            (act_y - left_col.y - 8.0 * u).max(60.0 * u),
        );
        canvas.rounded(pcard, 12.0 * u, c.panel);
        canvas.outline(pcard, 12.0 * u, 1.0 * u, c.high);
        let pad_art = 8.0 * u;
        let max_aw = (pcard.w - pad_art * 2.0).max(50.0);
        let max_ah = (pcard.h - pad_art * 2.0).max(40.0);
        let art_aspect = 400.0 / 260.0;
        let (aw, ah) = if max_aw / max_ah > art_aspect {
            (max_ah * art_aspect, max_ah)
        } else {
            (max_aw, max_aw / art_aspect)
        };
        let art_r =
            Rect::new(pcard.x + (pcard.w - aw) * 0.5, pcard.y + (pcard.h - ah) * 0.5, aw, ah);
        if let Some(img) = self.ctrl_art.get(spec) {
            canvas.image(art_r, img, 1.0);
        }
        for (idx, hs) in spec.hotspots.iter().enumerate() {
            let hx = art_r.x + hs.x * art_r.w;
            let hy = art_r.y + hs.y * art_r.h;
            let hr = (hs.r * art_r.w).max(8.0 * u);
            let focused = idx == active_idx && !self.sidebar_focus;
            let pressed = live_pad.is_some_and(|p| ed.is_hotspot_pressed(idx, p));
            if cap_idx == Some(idx) {
                canvas.circle((hx, hy), hr * 1.35, c.accent.alpha(160));
                canvas.ring((hx, hy), hr * 1.35, 2.0 * u, Rgba::hex(0xffffff));
            } else if pressed {
                canvas.circle((hx, hy), hr * 1.18, Rgba::hex(0x34c759).alpha(190));
            } else if focused {
                canvas.circle((hx, hy), hr * 1.15, c.accent.alpha(130));
            }
            self.hits.push((
                Rect::new(hx - hr, hy - hr, hr * 2.0, hr * 2.0),
                MenuHit::MobileGamepadBind(idx),
            ));
        }

        // Scrollable single-column binding list with rubber-band overscroll.
        let row_h = if fm.portrait { 50.0 * u } else { 44.0 * u };
        let row_gap = 6.0 * u;
        let whole_h = spec.hotspots.len() as f32 * (row_h + row_gap);
        self.mobile_max_scroll = (whole_h - list_area.h).max(0.0);
        if self.mobile_follow {
            let target_y = active_idx as f32 * (row_h + row_gap);
            if target_y < self.mobile_scroll {
                self.mobile_scroll = target_y;
            } else if target_y + row_h > self.mobile_scroll + list_area.h {
                self.mobile_scroll = target_y + row_h - list_area.h;
            }
            self.mobile_follow = false;
        }
        self.mobile_scroll = self.mobile_scroll.clamp(0.0, self.mobile_max_scroll);

        canvas.clip(list_area);
        let mut ry = list_area.y - (self.mobile_scroll + self.scroll_over.offset);
        for (idx, hs) in spec.hotspots.iter().enumerate() {
            let r = Rect::new(list_area.x, ry, list_area.w, row_h);
            if r.y + r.h >= list_area.y && r.y <= list_area.y + list_area.h {
                let focused = idx == active_idx && !self.sidebar_focus;
                let pressed = live_pad.is_some_and(|p| ed.is_hotspot_pressed(idx, p));
                canvas.rounded(r, 10.0 * u, if focused { c.raised } else { c.panel });
                if focused {
                    canvas.outline(r, 10.0 * u, 2.0 * u, c.accent);
                }
                if pressed {
                    canvas.circle((r.x + 12.0 * u, r.y + r.h * 0.5), 4.0 * u, Rgba::hex(0x34c759));
                }
                let tx = r.x + if pressed { 24.0 * u } else { 12.0 * u };
                let (pad_lbl, _) = ed.binding_labels(idx);
                let val_txt = if pad_lbl.is_empty() { "Unbound".to_owned() } else { pad_lbl };
                let vw =
                    (self.text.width(&val_txt, 12.0 * u, Face::Bold) + 14.0 * u).min(r.w * 0.48);
                let lfit =
                    self.text.fit(hs.label, 13.5 * u, Face::Bold, (r.w - vw - 28.0 * u).max(50.0));
                self.text.draw(
                    canvas,
                    (tx, r.y + r.h * 0.5 + 4.5 * u),
                    &lfit,
                    13.5 * u,
                    Face::Bold,
                    c.text,
                );

                let vr = Rect::new(r.x + r.w - vw - 8.0 * u, r.y + 8.0 * u, vw, r.h - 16.0 * u);
                canvas.rounded(vr, 7.0 * u, c.background);
                let vfit = self.text.fit(&val_txt, 11.5 * u, Face::Bold, vr.w - 8.0 * u);
                self.text.draw_centred(
                    canvas,
                    (vr.x + vr.w * 0.5, vr.y + vr.h * 0.5 + 4.0 * u),
                    &vfit,
                    11.5 * u,
                    Face::Bold,
                    c.accent,
                );
                let y0 = r.y.max(list_area.y);
                let y1 = (r.y + r.h).min(list_area.y + list_area.h);
                if y1 > y0 {
                    self.hits
                        .push((Rect::new(r.x, y0, r.w, y1 - y0), MenuHit::MobileGamepadBind(idx)));
                }
            }
            ry += row_h + row_gap;
        }
        canvas.unclip();
    }

    fn draw_mobile_confirm(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        ask: Ask,
        yes: bool,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let safe = fm.safe;
        let full = Rect::new(0.0, 0.0, fm.size.0, fm.size.1);
        canvas.fill(full, c.shade.alpha(200));
        self.hits.push((full, MenuHit::ModalBackdrop));

        let w = (safe.w - 32.0 * u).min(380.0 * u);
        let h = 166.0 * u;
        let card = Rect::new(safe.x + (safe.w - w) * 0.5, safe.y + (safe.h - h) * 0.5, w, h);
        canvas.rounded(card, 18.0 * u, c.panel);
        canvas.outline(card, 18.0 * u, 1.5 * u, c.high);

        let q = ask.question();
        let mut ty = card.y + 42.0 * u;
        for line in self.text.wrap(&q, 16.0 * u, Face::Bold, card.w - 32.0 * u, 2) {
            self.text.draw_centred(
                canvas,
                (card.x + card.w * 0.5, ty),
                &line,
                16.0 * u,
                Face::Bold,
                c.text,
            );
            ty += 22.0 * u;
        }

        let (left_lbl, right_lbl) = ask.buttons();
        let destructive = matches!(
            ask,
            Ask::Quit
                | Ask::DeleteSlot(_)
                | Ask::SoftReset
                | Ask::HardReset
                | Ask::RestoreAllSettings
                | Ask::RestoreControls
        );
        let pad = 16.0 * u;
        let gap = 10.0 * u;
        let bw = (card.w - pad * 2.0 - gap) * 0.5;
        let bh = 46.0 * u;
        let by = card.y + card.h - pad - bh;

        for (idx, lbl) in [left_lbl, right_lbl].into_iter().enumerate() {
            let r = Rect::new(card.x + pad + idx as f32 * (bw + gap), by, bw, bh);
            let chosen = (idx == 1) == yes;
            let (bg, fg) = if idx == 1 && destructive {
                (
                    if chosen { c.danger } else { c.danger.alpha(42) },
                    if chosen { Rgba::hex(0xffffff) } else { c.danger },
                )
            } else if chosen {
                (c.accent, c.on_accent)
            } else {
                (c.raised, c.text)
            };
            canvas.rounded(r, 12.0 * u, bg);
            if chosen {
                canvas.outline(r, 12.0 * u, 2.0 * u, Rgba::hex(0xffffff));
            }
            let fit = self.text.fit(lbl, 14.0 * u, Face::Bold, r.w - 14.0 * u);
            self.text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 5.0 * u),
                &fit,
                14.0 * u,
                Face::Bold,
                fg,
            );
            self.hits.push((r, MenuHit::Item(idx)));
        }
    }
}

impl GameMenu for InGame {
    fn open(&mut self, game: &mut dyn Control) {
        self.page = Page::Main;
        self.chosen = 0;
        self.sidebar_focus = false;
        self.asking = None;
        self.said.clear();
        self.changed = true;
        self.mobile_scroll = 0.0;
        self.mobile_follow = true;
        self.scroll_over.reset();
        self.ctrl_editor = None;
        self.touch_layout = None;
        self.touch_dragging = None;
        self.touch_selected = None;
        self.touch_fullscreen = false;
        self.mobile_ctrl_tab_pinned = false;
        if !self.live_pads.is_empty() {
            self.mobile_ctrl_tab = MobileCtrlTab::Gamepad;
        }
        self.ensure_touch_layout(game);
        let hk = forge_app::hotkeys::Hotkeys::read(&self.ctx.frontend_data);
        self.shortcuts = crate::controllers::live_shortcut_summary(&hk);
        self.start_compat_lookup(game);
    }

    fn changed(&self) -> bool {
        self.changed || self.compat_rx.is_some() || self.scroll_over.is_animating()
    }

    fn display_metrics(&mut self, metrics: DisplayMetrics) {
        if self.display != metrics {
            self.display = metrics;
            self.changed = true;
        }
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32), game: &dyn Control) {
        self.poll_compat_lookup();
        self.changed = false;
        if self.page == Page::Controls {
            self.ensure_ctrl_editor(game);
            self.ensure_touch_layout(game);
        }
        let fm = FrameMetrics::compute(
            (size.0 as f32, size.1 as f32),
            self.display,
            self.ctx.android || self.ctx.mobile_mode,
        );
        self.last_fm = Some(fm);
        let theme = self.theme;
        let mut canvas = Canvas::new(rgba, size);
        // Fast-path fullscreen 1:1 touch layout editing: skip building `shown()` / core settings
        // on every drag move so button repositioning runs at locked 60 fps.
        if fm.mobile && self.page == Page::Controls && self.touch_fullscreen {
            self.hits.clear();
            self.touch_preview_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
            self.touch_preview_vp = None;
            self.draw_mobile_touch_fullscreen(&mut canvas, &theme, fm);
            return;
        }
        let shown = self.shown(game);
        if fm.mobile {
            self.draw_mobile(&mut canvas, &theme, fm, &shown, game);
            return;
        }
        let mut hits = Vec::new();
        draw_full(
            &mut canvas,
            &theme,
            &mut self.text,
            &shown,
            &self.pictures,
            self.ctrl_editor.as_ref(),
            &mut self.ctrl_art,
            &self.live_pads,
            &mut hits,
        );
        self.hits = hits;
    }

    fn press(&mut self, button: Button, game: &mut dyn Control) -> MenuFlow {
        self.changed = true;
        self.mobile_follow = true;
        if let Some((ask, yes)) = self.asking {
            return match button {
                Button::Left | Button::Right | Button::Up | Button::Down => {
                    self.asking = Some((ask, !yes));
                    MenuFlow::Stay
                }
                Button::South => self.answer(ask, yes, game),
                Button::East | Button::Start => {
                    self.asking = None;
                    MenuFlow::Stay
                }
                _ => MenuFlow::Stay,
            };
        }
        self.flush_pending_sync(game);
        if button == Button::Start {
            if self.touch_fullscreen {
                self.touch_fullscreen = false;
                return MenuFlow::Stay;
            }
            return MenuFlow::Resume;
        }
        if self.touch_fullscreen {
            if button == Button::East {
                self.touch_fullscreen = false;
            }
            return MenuFlow::Stay;
        }

        let mobile = self.is_mobile();
        let mobile_land = self.is_mobile_landscape();

        // Landscape mobile sidebar navigation (mirrors Landscape Settings).
        if mobile_land {
            let pages = self.sidebar_pages(game);
            if matches!(button, Button::L1 | Button::R1) && !pages.is_empty() {
                let cur = pages.iter().position(|&p| p == self.page).unwrap_or(0);
                let next = if button == Button::L1 {
                    (cur + pages.len() - 1) % pages.len()
                } else {
                    (cur + 1) % pages.len()
                };
                self.open_page(pages[next], game);
                return MenuFlow::Stay;
            }
            if self.sidebar_focus {
                match button {
                    Button::Up if !pages.is_empty() => {
                        let cur = pages.iter().position(|&p| p == self.page).unwrap_or(0);
                        self.open_page(pages[(cur + pages.len() - 1) % pages.len()], game);
                    }
                    Button::Down if !pages.is_empty() => {
                        let cur = pages.iter().position(|&p| p == self.page).unwrap_or(0);
                        self.open_page(pages[(cur + 1) % pages.len()], game);
                    }
                    Button::Right | Button::South => {
                        self.sidebar_focus = false;
                    }
                    Button::East => return MenuFlow::Resume,
                    _ => {}
                }
                return MenuFlow::Stay;
            }
        }

        if self.page == Page::Controls {
            self.ensure_ctrl_editor(game);
            self.ensure_touch_layout(game);
            if mobile {
                if button == Button::East {
                    if mobile_land {
                        self.sidebar_focus = true;
                        return MenuFlow::Stay;
                    }
                    return self.back(game);
                }
                if matches!(button, Button::L2 | Button::R2) && !self.live_pads.is_empty() {
                    self.mobile_ctrl_tab = match self.mobile_ctrl_tab {
                        MobileCtrlTab::Touch => MobileCtrlTab::Gamepad,
                        MobileCtrlTab::Gamepad => MobileCtrlTab::Touch,
                    };
                    self.mobile_ctrl_tab_pinned = true;
                    self.mobile_scroll = 0.0;
                    self.scroll_over.reset();
                    return MenuFlow::Stay;
                }
                if self.mobile_ctrl_tab == MobileCtrlTab::Gamepad && !self.live_pads.is_empty() {
                    if let Some(ed) = &mut self.ctrl_editor {
                        let n = ed.spec().hotspots.len().max(1);
                        match button {
                            Button::Up => ed.focused = (ed.focused + n - 1) % n,
                            Button::Down => ed.focused = (ed.focused + 1) % n,
                            Button::South => {
                                let idx = ed.focused.min(n - 1);
                                ed.start_bind(idx);
                            }
                            Button::West => {
                                let idx = ed.focused.min(n - 1);
                                ed.reset_single(idx);
                                self.sync_in_game_controls(game);
                            }
                            Button::North => ed.start_wizard(),
                            Button::Left if mobile_land => self.sidebar_focus = true,
                            _ => {}
                        }
                    }
                    return MenuFlow::Stay;
                }
                match button {
                    Button::South => {
                        if let Some(layout) = &mut self.touch_layout {
                            layout.mode = match layout.mode {
                                TouchMode::Overlay => TouchMode::Bezel,
                                TouchMode::Bezel => TouchMode::Overlay,
                            };
                        }
                        self.save_touch_layout_live(game);
                    }
                    Button::Left if mobile_land => self.sidebar_focus = true,
                    _ => {}
                }
                return MenuFlow::Stay;
            }
            if button == Button::East {
                return self.back(game);
            }
            let mut dirty = false;
            if let Some(ed) = &mut self.ctrl_editor {
                let _ = ed.press_in_content(button, false);
                dirty = ed.take_controls_dirty();
            }
            if dirty {
                self.sync_in_game_controls(game);
            }
            return MenuFlow::Stay;
        }

        let columns =
            if mobile { if mobile_land { 3 } else { 2 } } else { THEME.places.slots as isize };
        let grid = self.page.has_slots();
        match button {
            Button::Up => self.move_by(if grid { -columns } else { -1 }, game),
            Button::Down => self.move_by(if grid { columns } else { 1 }, game),
            Button::Left if grid => {
                if mobile_land && (self.chosen as isize) % columns == 0 {
                    self.sidebar_focus = true;
                } else {
                    self.move_by(-1, game);
                }
            }
            Button::Right if grid => self.move_by(1, game),
            Button::North if grid => {
                return self.load_slot(self.chosen, game);
            }
            Button::West if grid => {
                let slot = self.chosen;
                if game.session().is_used(slot) {
                    self.asking = Some((Ask::DeleteSlot(slot), false));
                } else {
                    self.said = format!("Slot {slot} is already empty");
                }
            }
            Button::Left | Button::Right => {
                match self.rows(self.page, game).get(self.chosen).map(|r| r.does) {
                    Some(Does::Setting(index)) => {
                        self.step(game, index, button == Button::Right, false);
                    }
                    Some(Does::CycleProfile(_)) => {
                        self.cycle_game_profile(game, if button == Button::Right { 1 } else { -1 });
                    }
                    _ if mobile_land && button == Button::Left => {
                        self.sidebar_focus = true;
                    }
                    _ => {}
                }
            }
            Button::South => return self.choose(game),
            Button::East => {
                if mobile_land {
                    self.sidebar_focus = true;
                    return MenuFlow::Stay;
                }
                return self.back(game);
            }
            _ => {}
        }
        MenuFlow::Stay
    }

    fn point(&mut self, at: (f64, f64), how: Point, game: &mut dyn Control) -> MenuFlow {
        let at = (at.0 as f32, at.1 as f32);
        let Some(&(_, hit)) = self.hits.iter().rev().find(|(rect, _)| rect.contains(at)) else {
            return MenuFlow::Stay;
        };
        self.changed = true;
        if let Some((ask, _)) = self.asking {
            if let MenuHit::Item(index) = hit {
                return self.answer(ask, index == 1, game);
            }
            return MenuFlow::Stay;
        }
        match hit {
            MenuHit::Back => self.back(game),
            MenuHit::Resume => MenuFlow::Resume,
            MenuHit::OpenPage(page) => {
                self.sidebar_focus = false;
                self.open_page(page, game);
                MenuFlow::Stay
            }
            MenuHit::Screenshot => {
                self.take_screenshot(game);
                MenuFlow::Stay
            }
            MenuHit::Ask(ask) => {
                self.asking = Some((ask, false));
                MenuFlow::Stay
            }
            MenuHit::ApplyRestart => self.apply_restart(game),
            MenuHit::SlotSave(slot) => self.save_slot(slot, game),
            MenuHit::SlotLoad(slot) => self.load_slot(slot, game),
            MenuHit::SlotDelete(slot) => {
                if game.session().is_used(slot) {
                    self.asking = Some((Ask::DeleteSlot(slot), false));
                }
                MenuFlow::Stay
            }
            MenuHit::Ctrl(ch) => {
                self.apply_ctrl_hit(ch, how == Point::RightClick, game);
                MenuFlow::Stay
            }
            MenuHit::MobileCtrlTab(tab) => {
                if tab == MobileCtrlTab::Touch || !self.live_pads.is_empty() {
                    self.mobile_ctrl_tab = tab;
                    self.mobile_ctrl_tab_pinned = true;
                    self.mobile_scroll = 0.0;
                    self.scroll_over.reset();
                } else {
                    self.said = "Connect a Bluetooth or USB gamepad to configure bindings".into();
                }
                MenuFlow::Stay
            }
            MenuHit::TouchEnabled => {
                self.ensure_touch_layout(game);
                if let Some(layout) = &mut self.touch_layout {
                    layout.enabled = !layout.enabled;
                    self.said = if layout.enabled {
                        "Touch controls enabled for this game (Custom)".into()
                    } else {
                        "Touch controls disabled for this game (Custom)".into()
                    };
                }
                self.save_touch_layout_live(game);
                MenuFlow::Stay
            }
            MenuHit::TouchMode(mode) => {
                self.ensure_touch_layout(game);
                if let Some(layout) = &mut self.touch_layout {
                    layout.enabled = true;
                    layout.mode = mode;
                }
                self.save_touch_layout_live(game);
                self.said = format!(
                    "Touch controls for this game: {} (Custom)",
                    if mode == TouchMode::Overlay { "Overlay" } else { "Bezel" }
                );
                MenuFlow::Stay
            }
            MenuHit::TouchOpacity(delta) => {
                self.ensure_touch_layout(game);
                if let Some(layout) = &mut self.touch_layout {
                    layout.opacity = (layout.opacity + delta as f32 * 0.1).clamp(0.15, 1.0);
                    self.said =
                        format!("Overlay opacity: {}%", (layout.opacity * 100.0).round() as i32);
                }
                self.save_touch_layout_live(game);
                MenuFlow::Stay
            }
            MenuHit::TouchScale(delta) => {
                self.ensure_touch_layout(game);
                let orient = if self.is_mobile_landscape() {
                    TouchOrientation::Landscape
                } else {
                    TouchOrientation::Portrait
                };
                if let Some(layout) = &mut self.touch_layout {
                    let step = delta as f32 * 0.08;
                    match self.touch_selected.as_deref() {
                        Some("screen") => {
                            let cur = layout.screen(orient).unwrap_or(ScreenPlacement {
                                x: 0.5,
                                y: match orient {
                                    TouchOrientation::Portrait => 0.22,
                                    TouchOrientation::Landscape => 0.5,
                                },
                                scale: 1.0,
                            });
                            layout.set_screen(
                                orient,
                                Some(ScreenPlacement {
                                    x: cur.x,
                                    y: cur.y,
                                    scale: (cur.scale + step).clamp(0.25, 1.0),
                                }),
                            );
                            self.said = "Adjusted game screen size".into();
                        }
                        Some(id) if id != "bezel" => {
                            if let Some(ctrl) =
                                layout.controls_mut(orient).iter_mut().find(|c| c.id == id)
                            {
                                ctrl.scale = (ctrl.scale + step).clamp(0.60, 1.75);
                                self.said = format!("Adjusted {id} size");
                            }
                        }
                        _ => {
                            for ctrl in layout.controls_mut(orient) {
                                ctrl.scale = (ctrl.scale + step).clamp(0.65, 1.65);
                            }
                            self.said = "Adjusted touch button size".into();
                        }
                    }
                }
                self.save_touch_layout_live(game);
                MenuFlow::Stay
            }
            MenuHit::TouchFullscreen(on) => {
                self.flush_pending_sync(game);
                self.touch_fullscreen = on;
                self.touch_dragging = None;
                MenuFlow::Stay
            }
            MenuHit::TouchReset => {
                let emu = game.session().emulator().name;
                let sys = canonical_system(emu);
                let key = self.game_id_key(game);
                let title = self.clean_game_title(game);
                let mut store = self.load_store(game);
                store.set_game_touch_override(&key, &title, None);
                let _ = store.save(&self.ctx.frontend_data, emu);
                let resolved = store.resolve_for_game(&key);
                let layout =
                    core_settings::resolve_launch_touch(&resolved, &self.ctx.frontend_data, sys);
                game.set_touch_layout(Some(layout.clone()));
                self.touch_layout = Some(layout);
                self.touch_selected = None;
                self.said = "Reset this game's touch layout to profile default".into();
                MenuFlow::Stay
            }
            MenuHit::MobileGamepadBind(idx) => {
                self.ensure_ctrl_editor(game);
                if let Some(ed) = &mut self.ctrl_editor {
                    ed.focused = idx;
                    ed.start_bind(idx);
                }
                MenuFlow::Stay
            }
            MenuHit::MobileGamepadWizard => {
                self.ensure_ctrl_editor(game);
                if let Some(ed) = &mut self.ctrl_editor {
                    ed.start_wizard();
                }
                MenuFlow::Stay
            }
            MenuHit::MobileGamepadCancelCapture => {
                if let Some(ed) = &mut self.ctrl_editor {
                    ed.cancel_capture(Some("Binding cancelled"));
                }
                MenuFlow::Stay
            }
            MenuHit::MobileGamepadResetAll => {
                self.asking = Some((Ask::RestoreControls, false));
                MenuFlow::Stay
            }
            MenuHit::ModalBackdrop => MenuFlow::Stay,
            MenuHit::Item(index) => {
                if self.page.has_slots() {
                    self.chosen = index;
                    if how == Point::RightClick && game.session().is_used(index) {
                        self.asking = Some((Ask::DeleteSlot(index), false));
                    }
                    return MenuFlow::Stay;
                }
                self.chosen = index;
                self.choose(game)
            }
        }
    }

    fn scroll(&mut self, by: f64, game: &mut dyn Control) -> MenuFlow {
        if self.is_mobile() {
            if self.asking.is_some() {
                return MenuFlow::Stay;
            }
            let u = self.last_fm.map_or(1.0, |fm| fm.u);
            self.mobile_follow = false;
            self.scroll_over.apply(
                &mut self.mobile_scroll,
                self.mobile_max_scroll,
                by as f32,
                72.0 * u,
            );
            self.changed = true;
            return MenuFlow::Stay;
        }
        self.scrolled += by;
        let row = f64::from(THEME.sizes.row);
        while self.scrolled.abs() >= row {
            let down = self.scrolled > 0.0;
            self.move_by(if down { 1 } else { -1 }, game);
            self.scrolled -= if down { row } else { -row };
            self.changed = true;
        }
        MenuFlow::Stay
    }

    fn scroll_end(&mut self) {
        self.scroll_over.release();
        if self.scroll_over.is_animating() {
            self.changed = true;
        }
    }

    fn drag(&mut self, phase: DragPhase, at: (f64, f64), _game: &mut dyn Control) -> bool {
        if self.asking.is_some()
            || self.page != Page::Controls
            || (!self.touch_fullscreen && self.mobile_ctrl_tab != MobileCtrlTab::Touch)
        {
            self.touch_dragging = None;
            return false;
        }
        let Some(vp) = self.touch_preview_vp else {
            self.touch_dragging = None;
            return false;
        };
        let Some(layout) = &mut self.touch_layout else {
            self.touch_dragging = None;
            return false;
        };
        let rect = self.touch_preview_rect;
        let pt = (at.0 as f32, at.1 as f32);
        match phase {
            DragPhase::Start => {
                if !rect.contains(pt) {
                    return false;
                }
                if self.touch_fullscreen && self.hits.iter().rev().any(|(r, _)| r.contains(pt)) {
                    return false;
                }
                let local = (pt.0 - rect.x, pt.1 - rect.y);
                let u_px = self.last_fm.map_or(1.0, |fm| fm.u);
                let slop = (20.0 * u_px).max(24.0);
                // 1. Controls take top priority.
                if let Some(idx) = layout.hit_test(local, &vp, slop) {
                    let ctrl = &layout.controls(vp.orientation)[idx];
                    let (cx, cy, _, _) = TouchLayout::control_bounds(ctrl, &vp);
                    self.touch_selected = Some(ctrl.id.clone());
                    self.touch_dragging =
                        Some(InGameTouchDrag::Control { idx, ox: local.0 - cx, oy: local.1 - cy });
                    self.changed = true;
                    return true;
                }
                // 2. Corner resize handles on the game screen box let the player drag-resize it directly.
                let corner_slop = (22.0 * u_px).max(24.0);
                if let Some((corner, anchor)) =
                    crate::mobile::hit_screen_corner(local, vp.game_rect, corner_slop)
                {
                    self.touch_selected = Some("screen".into());
                    self.touch_dragging = Some(InGameTouchDrag::ScreenResize { corner, anchor });
                    self.changed = true;
                    return true;
                }
                // 3. Bezel surface / trim edge resize in Bezel mode.
                if layout.mode == TouchMode::Bezel {
                    let edge_slop = (24.0 * u_px).max(26.0);
                    match vp.orientation {
                        TouchOrientation::Portrait => {
                            let deck_y = vp.bezel_split[1];
                            if local.1 >= deck_y - edge_slop {
                                self.touch_selected = Some("bezel".into());
                                self.touch_dragging = Some(InGameTouchDrag::Bezel {
                                    edge: InGameBezelEdge::PortraitDeck,
                                    grab_offset: local.1 - deck_y,
                                });
                                self.changed = true;
                                return true;
                            }
                        }
                        TouchOrientation::Landscape => {
                            let left_x = vp.bezel_split[0];
                            let right_x = vp.bezel_split[2];
                            if local.0 <= left_x + edge_slop {
                                self.touch_selected = Some("bezel".into());
                                self.touch_dragging = Some(InGameTouchDrag::Bezel {
                                    edge: InGameBezelEdge::LandscapeLeft,
                                    grab_offset: local.0 - left_x,
                                });
                                self.changed = true;
                                return true;
                            }
                            if local.0 >= right_x - edge_slop {
                                self.touch_selected = Some("bezel".into());
                                self.touch_dragging = Some(InGameTouchDrag::Bezel {
                                    edge: InGameBezelEdge::LandscapeRight,
                                    grab_offset: local.0 - right_x,
                                });
                                self.changed = true;
                                return true;
                            }
                        }
                    }
                }
                // 3. Game screen relocation.
                let gr =
                    Rect::new(vp.game_rect[0], vp.game_rect[1], vp.game_rect[2], vp.game_rect[3]);
                if gr.contains(local) {
                    self.touch_selected = Some("screen".into());
                    self.touch_dragging = Some(InGameTouchDrag::Screen {
                        ox: local.0 - (gr.x + gr.w * 0.5),
                        oy: local.1 - (gr.y + gr.h * 0.5),
                    });
                    self.changed = true;
                    return true;
                }
                false
            }
            DragPhase::Move => {
                let Some(drag) = self.touch_dragging else { return false };
                let local = (pt.0 - rect.x, pt.1 - rect.y);
                match drag {
                    InGameTouchDrag::Control { idx, ox, oy } => {
                        let cx = local.0 - ox;
                        let cy = local.1 - oy;
                        let nx = ((cx - vp.safe[0]) / vp.safe[2].max(1.0)).clamp(0.02, 0.98);
                        let ny = ((cy - vp.safe[1]) / vp.safe[3].max(1.0)).clamp(0.02, 0.98);
                        if let Some(ctrl) = layout.controls_mut(vp.orientation).get_mut(idx) {
                            ctrl.x = nx;
                            ctrl.y = ny;
                        }
                    }
                    InGameTouchDrag::Screen { ox, oy } => {
                        let cx = local.0 - ox;
                        let cy = local.1 - oy;
                        let nx = ((cx - vp.safe[0]) / vp.safe[2].max(1.0)).clamp(0.0, 1.0);
                        let ny = ((cy - vp.safe[1]) / vp.safe[3].max(1.0)).clamp(0.0, 1.0);
                        let scale = layout.screen(vp.orientation).map_or(1.0, |s| s.scale);
                        layout.set_screen(
                            vp.orientation,
                            Some(ScreenPlacement { x: nx, y: ny, scale }),
                        );
                    }
                    InGameTouchDrag::ScreenResize { corner, anchor } => {
                        let placed =
                            crate::mobile::resize_screen_from_corner(&vp, corner, anchor, local);
                        layout.set_screen(vp.orientation, Some(placed));
                    }
                    InGameTouchDrag::Bezel { edge, grab_offset } => {
                        let ratio = match edge {
                            InGameBezelEdge::PortraitDeck => {
                                let target_y = local.1 - grab_offset;
                                (vp.safe[1] + vp.safe[3] - target_y) / vp.safe[3].max(1.0)
                            }
                            InGameBezelEdge::LandscapeLeft => {
                                let target_x = local.0 - grab_offset;
                                (target_x - vp.safe[0]) / vp.safe[2].max(1.0)
                            }
                            InGameBezelEdge::LandscapeRight => {
                                let target_x = local.0 - grab_offset;
                                (vp.safe[0] + vp.safe[2] - target_x) / vp.safe[2].max(1.0)
                            }
                        };
                        layout.set_bezel_ratio(vp.orientation, Some(ratio));
                    }
                }
                self.changed = true;
                true
            }
            DragPhase::End => {
                if self.touch_dragging.take().is_some() {
                    self.save_touch_layout();
                    self.changed = true;
                    return true;
                }
                false
            }
        }
    }

    fn next(&self) -> Option<Instant> {
        self.scroll_over.next_frame()
    }

    fn tick(&mut self) -> bool {
        if self.scroll_over.tick(Instant::now()) {
            self.changed = true;
            return true;
        }
        false
    }

    fn wants_pads(&self) -> bool {
        self.is_mobile() || matches!(self.page, Page::Controls | Page::SaveStates)
    }

    fn pads(&mut self, pads: &[PadSnapshot]) {
        if self.live_pads != pads {
            self.live_pads = pads.to_vec();
            if pads.is_empty() {
                self.mobile_ctrl_tab_pinned = false;
            } else if !self.mobile_ctrl_tab_pinned
                && !self.touch_fullscreen
                && self.mobile_ctrl_tab != MobileCtrlTab::Gamepad
            {
                self.mobile_ctrl_tab = MobileCtrlTab::Gamepad;
            }
            self.changed = true;
        }
        if let Some(ed) = &mut self.ctrl_editor
            && ed.poll_analog_capture(pads, 0, Instant::now())
        {
            self.needs_reload_controls = true;
            self.changed = true;
        }
    }

    fn lock_gamepad_nav(&self) -> bool {
        !self.is_mobile()
            && self.page == Page::Controls
            && self.ctrl_editor.as_ref().is_some_and(|e| e.mode == ControlUiMode::Gui)
    }

    fn capturing_input(&self) -> bool {
        self.page == Page::Controls
            && self.ctrl_editor.as_ref().is_some_and(|e| e.capture.is_some())
    }

    fn captured_key(&mut self, key_name: &str, game: &mut dyn Control) -> MenuFlow {
        let mut dirty = false;
        if let Some(ed) = &mut self.ctrl_editor {
            ed.handle_captured_key(key_name);
            dirty = ed.take_controls_dirty();
            self.changed = true;
        }
        if dirty {
            self.sync_in_game_controls(game);
        }
        MenuFlow::Stay
    }

    fn captured_pad(&mut self, pad_name: &str, game: &mut dyn Control) -> MenuFlow {
        let mut dirty = false;
        if let Some(ed) = &mut self.ctrl_editor {
            ed.handle_captured_pad(pad_name);
            dirty = ed.take_controls_dirty();
            self.changed = true;
        }
        if dirty {
            self.sync_in_game_controls(game);
        }
        MenuFlow::Stay
    }

    fn inspect(
        &mut self,
        size: (u32, u32),
        game: &dyn Control,
        out: &mut forge_app::ui_inspect::UiRecorder,
    ) {
        use forge_app::ui_inspect::{
            InspectRect, UiElementMeta, UiRegionKind, UiRole, UiStateSummary,
        };
        if self.page == Page::Controls {
            self.ensure_ctrl_editor(game);
            self.ensure_touch_layout(game);
        }
        let fm = FrameMetrics::compute(
            (size.0 as f32, size.1 as f32),
            self.display,
            self.ctx.android || self.ctx.mobile_mode,
        );
        self.last_fm = Some(fm);
        let theme = self.theme;
        let shown = self.shown(game);
        {
            let mut canvas = Canvas::inspecting(out, size);
            if fm.mobile && self.page == Page::Controls && self.touch_fullscreen {
                self.hits.clear();
                self.draw_mobile_touch_fullscreen(&mut canvas, &theme, fm);
            } else if fm.mobile {
                self.draw_mobile(&mut canvas, &theme, fm, &shown, game);
            } else {
                let mut hits = Vec::new();
                draw_full(
                    &mut canvas,
                    &theme,
                    &mut self.text,
                    &shown,
                    &self.pictures,
                    self.ctrl_editor.as_ref(),
                    &mut self.ctrl_art,
                    &self.live_pads,
                    &mut hits,
                );
                self.hits = hits;
            }
        }
        let vp = InspectRect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
        let mut stack = vec!["in_game".into(), format!("menu:{}", self.page.title())];
        if let Some((ask, _)) = self.asking {
            stack.push(format!("confirm:{ask:?}"));
        }
        out.set_state(UiStateSummary {
            mode: "in_game_menu".into(),
            shell: Some(self.theme.style.key().into()),
            layout: None,
            mobile_mode: fm.mobile,
            screen_stack: stack,
            focus_zone: Some("in_game_menu".into()),
            toast: (!self.said.is_empty()).then(|| self.said.clone()),
            typing: false,
            osk_open: false,
            capturing_input: self.capturing_input(),
            extra: serde_json::json!({
                "page": self.page.title(),
                "chosen": self.chosen,
                "game": game.session().title(),
                "emulator": game.session().emulator().name,
            }),
        });
        out.push_region(UiRegionKind::GameMenu, "in_game_menu", self.page.title(), vp);
        for &(rect, hit) in &self.hits {
            let ir = crate::draw::to_inspect_rect(rect);
            let mut m = UiElementMeta { pad_focusable: true, ..UiElementMeta::default() };
            match hit {
                MenuHit::Item(i) => {
                    m.role = UiRole::MenuItem;
                    m.label = shown
                        .rows
                        .get(i)
                        .map_or_else(|| format!("Item {}", i + 1), |r| r.label.clone());
                    m.value = shown
                        .rows
                        .get(i)
                        .and_then(|r| (!r.value.is_empty()).then(|| r.value.clone()));
                    m.focused = self.asking.is_none() && self.chosen == i;
                }
                MenuHit::Resume => {
                    m.role = UiRole::Button;
                    m.label = "Resume".into();
                }
                MenuHit::Back => {
                    m.role = UiRole::Button;
                    m.label = "Back".into();
                }
                MenuHit::OpenPage(p) => {
                    m.role = UiRole::Tab;
                    m.label = p.title().into();
                    m.selected = self.page == p;
                }
                MenuHit::SlotSave(s) => {
                    m.role = UiRole::Button;
                    m.label = format!("Save Slot {s}");
                }
                MenuHit::SlotLoad(s) => {
                    m.role = UiRole::Button;
                    m.label = format!("Load Slot {s}");
                }
                MenuHit::SlotDelete(s) => {
                    m.role = UiRole::Button;
                    m.label = format!("Delete Slot {s}");
                }
                MenuHit::Screenshot => {
                    m.role = UiRole::Button;
                    m.label = "Screenshot".into();
                }
                MenuHit::Ask(ask) => {
                    m.role = UiRole::Button;
                    m.label = format!("{ask:?}");
                }
                MenuHit::ModalBackdrop => {
                    m.role = UiRole::Backdrop;
                    m.label = "Backdrop".into();
                    m.pad_focusable = false;
                }
                other => {
                    m.role = UiRole::Button;
                    m.label = format!("{other:?}");
                }
            }
            out.push_element(ir, vp, m);
        }
    }

    fn input_source(&mut self, source: InputSource) {
        self.last_input = source;
    }
}

/// **Draws what the menu shows** over a game, with a theme, returning row/slot/answer hits
/// (kept for direct rendering and tests).
pub fn draw(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    pictures: &[Option<Image>],
) -> Vec<(Rect, usize)> {
    let mut hits = Vec::new();
    let mut art = ControllerArt::default();
    draw_full(canvas, theme, text, shown, pictures, None, &mut art, &[], &mut hits);
    hits.into_iter()
        .filter_map(|(r, h)| match h {
            MenuHit::Item(i) => Some((r, i)),
            _ => None,
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn draw_full(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    pictures: &[Option<Image>],
    ctrl_editor: Option<&ControllerEditor>,
    ctrl_art: &mut ControllerArt,
    live_pads: &[PadSnapshot],
    hits: &mut Vec<(Rect, MenuHit)>,
) {
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let size = canvas.size();
    let u = theme.unit(size);
    let gap = s.gap * u;

    // Lighter backdrop on Video settings so the player can preview scaling/shader changes live.
    let shade = if shown.see_through { c.shade.alpha(90) } else { c.shade };
    canvas.clear_rgba(shade);

    let is_wide_page = shown.page.has_slots() || shown.page == Page::Controls;
    let is_deck_blade = theme.style == crate::theme::UiStyle::Deck && !is_wide_page;
    let wide = if is_wide_page {
        theme.places.column.max(880.0)
    } else {
        match theme.style {
            crate::theme::UiStyle::Deck => 436.0,
            crate::theme::UiStyle::Kart => 520.0,
            crate::theme::UiStyle::Folio => 600.0,
            crate::theme::UiStyle::Forge01 => 620.0,
        }
    };
    let width = (wide * u).min(size.0 - 2.0 * gap);
    let panel = match theme.style {
        // DECK & KART dock the main pause menu as a sleek right-hand Quick Access Blade so
        // the paused game stays vividly visible on the left!
        crate::theme::UiStyle::Deck | crate::theme::UiStyle::Kart if !is_wide_page => {
            Rect::new((size.0 - width - gap).max(gap), gap, width, size.1 - 2.0 * gap)
        }
        _ => Rect::new((size.0 - width) / 2.0, gap, width, size.1 - 2.0 * gap),
    };

    // DECK floating top-left frosted HUD pill showing paused game & status over gameplay!
    if is_deck_blade && panel.x > 260.0 * u {
        let hud_w = (panel.x - gap * 2.5).min(360.0 * u);
        let hud_r = Rect::new(gap * 1.2, gap * 1.1, hud_w, 52.0 * u);
        canvas.rounded(hud_r, 15.0 * u, Rgba(10, 14, 26, 212));
        canvas.outline(hud_r, 15.0 * u, 1.0, Rgba(255, 255, 255, 36));
        canvas.circle((hud_r.x + 18.0 * u, hud_r.y + hud_r.h * 0.5), 5.0 * u, Rgba::hex(0xf59e0b));
        let htx = hud_r.x + 32.0 * u;
        let htw = (hud_r.w - 42.0 * u).max(80.0 * u);
        let tfit = text.fit(&shown.game, 14.0 * u, Face::Bold, htw);
        text.draw(
            canvas,
            (htx, hud_r.y + 22.0 * u),
            &tfit,
            14.0 * u,
            Face::Bold,
            Rgba::hex(0xf8fafc),
        );
        let sub = format!("PAUSED  ·  {}", shown.about);
        let sfit = text.fit(&sub, 11.0 * u, Face::Regular, htw);
        text.draw(
            canvas,
            (htx, hud_r.y + 40.0 * u),
            &sfit,
            11.0 * u,
            Face::Regular,
            Rgba::hex(0x94a3b8),
        );
    }

    let panel_bg = if shown.see_through {
        c.panel.alpha(224)
    } else if is_deck_blade {
        c.panel.alpha(242)
    } else {
        c.panel
    };
    crate::style::draw_surface(canvas, panel, theme, u, panel_bg, true);
    if theme.style == crate::theme::UiStyle::Forge01 {
        canvas.clip(panel);
        canvas.dot_grid(panel, (16.0 * u).max(12.0), Rgba(255, 255, 255, 14));
        canvas.unclip();
        canvas.fill(
            Rect::new(panel.x + 6.0 * u, panel.y, (panel.w - 12.0 * u).max(0.0), 2.5 * u),
            c.accent,
        );
    } else if theme.style == crate::theme::UiStyle::Kart {
        canvas.fill(
            Rect::new(panel.x + 8.0 * u, panel.y, (panel.w - 16.0 * u).max(0.0), 2.5 * u),
            c.accent,
        );
    }
    let inner = panel.inset(gap);

    // Header: optional Back pill + Page Title + Game Name
    let mut hx = inner.x;
    let y_title = inner.y + t.title.size * u;
    let mut y;
    if is_deck_blade && shown.page == Page::Main {
        text.draw(
            canvas,
            (inner.x, inner.y + 13.0 * u),
            "QUICK ACCESS BLADE",
            10.5 * u,
            Face::Bold,
            c.accent,
        );
        let gfit = text.fit(&shown.game, 20.0 * u, Face::Bold, inner.w);
        text.draw(canvas, (inner.x, inner.y + 38.0 * u), &gfit, 20.0 * u, Face::Bold, c.text);
        canvas.hairline_h(inner.x, inner.y + 50.0 * u, inner.w, c.high);
        y = inner.y + 62.0 * u;
    } else {
        if shown.page != Page::Main {
            let back_w = 72.0 * u;
            let back_r = Rect::new(hx, inner.y + 2.0 * u, back_w, 32.0 * u);
            canvas.rounded(back_r, 8.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (back_r.x + back_r.w / 2.0, back_r.y + 21.0 * u),
                "< Back",
                13.5 * u,
                Face::Bold,
                c.text,
            );
            hits.push((back_r, MenuHit::Back));
            hx += back_w + 12.0 * u;
        }
        text.draw(
            canvas,
            (hx, y_title),
            shown.page.title(),
            t.title.size * u,
            t.title.face,
            c.text,
        );

        let game = text.fit(&shown.game, t.heading.size * u, t.heading.face, inner.w * 0.45);
        let game_w = text.width(&game, t.heading.size * u, t.heading.face);
        let at = (inner.x + inner.w - game_w, y_title);
        text.draw(canvas, at, &game, t.heading.size * u, t.heading.face, c.dim);

        y = y_title + t.detail.size * u + gap * 0.55;
        let about_colour = if shown.stopped { c.danger } else { c.dim };
        let about = text.fit(&shown.about, t.detail.size * u, t.detail.face, inner.w);
        text.draw(canvas, (inner.x, y), &about, t.detail.size * u, t.detail.face, about_colour);
        y += gap * 0.85;
    }

    // Prominent "Restart to Apply Settings" banner when any at-reset setting has been changed.
    if !shown.pending_reset.is_empty() && !shown.page.has_slots() && shown.page != Page::Controls {
        let warn = Rgba::hex(0xd99b26);
        let bh = 42.0 * u;
        let banner = Rect::new(inner.x, y, inner.w, bh);
        canvas.rounded(banner, 9.0 * u, warn.alpha(38));
        canvas.outline(banner, 9.0 * u, 1.5 * u, warn);
        let btn_w = 148.0 * u;
        let msg = format!("Restart required to apply: {}", shown.pending_reset.join(", "));
        let fit = text.fit(&msg, 13.0 * u, Face::Bold, (banner.w - btn_w - 28.0 * u).max(80.0 * u));
        text.draw(
            canvas,
            (banner.x + 12.0 * u, banner.y + banner.h * 0.64),
            &fit,
            13.0 * u,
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
            "Restart Game Now",
            12.5 * u,
            Face::Bold,
            Rgba::hex(0x0b1017),
        );
        hits.push((btn, MenuHit::ApplyRestart));
        y += bh + gap * 0.6;
    }

    // Slot usage summary + controller action hints on Save States page
    if shown.page.has_slots() {
        let used = shown.slots.iter().filter(|s| s.used).count();
        let summary = format!("{used} of {} slots used", shown.slots.len());
        text.draw(canvas, (inner.x, y + 14.0 * u), &summary, 13.5 * u, Face::Regular, c.dim);
        let (south_lbl, north_lbl, west_lbl, _) = pad_button_labels(live_pads);
        let legend_items = [
            (prompt::A, format!("{south_lbl} Save")),
            (prompt::Y, format!("{north_lbl} Load")),
            (prompt::X, format!("{west_lbl} Delete")),
        ];
        let mut rx = inner.x + inner.w;
        for (glyph, lbl) in legend_items.iter().rev() {
            let lw = text.width(lbl, 12.5 * u, Face::Bold);
            let gw = text.width(glyph, 14.5 * u, Face::Prompts);
            rx -= lw;
            text.draw(canvas, (rx, y + 14.0 * u), lbl, 12.5 * u, Face::Bold, c.text);
            rx -= gw + 4.0 * u;
            text.draw(canvas, (rx, y + 15.0 * u), glyph, 14.5 * u, Face::Prompts, c.accent);
            rx -= 16.0 * u;
        }
        y += 24.0 * u;
    }

    let bottom = s.bottom_bar * u;
    let avail_h = (inner.y + inner.h - bottom - y).max(80.0 * u);
    let show_shortcuts = matches!(shown.page, Page::Main | Page::Settings(_))
        && !shown.shortcuts.is_empty()
        && avail_h >= 280.0 * u;
    let shortcut_h = if show_shortcuts { 32.0 * u } else { 0.0 };
    let body = Rect::new(inner.x, y, inner.w, (avail_h - shortcut_h).max(80.0 * u));

    if shown.page.has_slots() {
        draw_slots(canvas, theme, text, shown, pictures, live_pads, body, hits);
    } else if shown.page == Page::Controls
        && let Some(ed) = ctrl_editor
    {
        let mut chits = Vec::new();
        controllers_view::draw_scoped(
            canvas, text, theme, u, body, live_pads, ed, ctrl_art, &mut chits,
        );
        for (r, h) in chits {
            hits.push((r, MenuHit::Ctrl(h)));
        }
    } else {
        draw_rows(canvas, theme, text, shown, body, hits);
    }

    if show_shortcuts {
        let sbar = Rect::new(inner.x, body.y + body.h + 4.0 * u, inner.w, 24.0 * u);
        canvas.rounded(sbar, 6.0 * u, c.raised.alpha(160));
        let line_txt: String = shown
            .shortcuts
            .iter()
            .take(4)
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("    |    ");
        let fit = text.fit(&line_txt, 11.5 * u, Face::Regular, sbar.w - 16.0 * u);
        text.draw_centred(
            canvas,
            (sbar.x + sbar.w / 2.0, sbar.y + sbar.h * 0.68),
            &fit,
            11.5 * u,
            Face::Regular,
            c.dim,
        );
    }

    // Bottom status / hint line
    let line = inner.y + inner.h - bottom / 2.0 + t.hint.size * u / 3.0;
    let (words, colour) =
        if shown.said.is_empty() { (&shown.hint, c.dim) } else { (&shown.said, c.accent) };
    let words = text.fit(words, t.hint.size * u, t.hint.face, inner.w);
    text.draw(canvas, (inner.x, line), &words, t.hint.size * u, t.hint.face, colour);

    if let Some((ask, yes)) = shown.asking {
        hits.clear();
        for (r, idx) in draw_question(canvas, theme, text, ask, yes) {
            hits.push((r, MenuHit::Item(idx)));
        }
    }
}

/// The rows of a page, as many as fit around the chosen one.
fn draw_rows(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    area: Rect,
    hits: &mut Vec<(Rect, MenuHit)>,
) {
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let u = theme.unit(canvas.size());
    let row_h = s.row * u;
    let fits = ((area.h / row_h).floor() as usize).max(1);
    let first = shown.chosen.saturating_sub(fits - 1).min(shown.rows.len().saturating_sub(fits));
    canvas.clip(area);
    let is_deck = theme.style == crate::theme::UiStyle::Deck;
    for (line, row) in shown.rows.iter().enumerate().skip(first).take(fits) {
        let place = Rect::new(area.x, area.y + (line - first) as f32 * row_h, area.w, row_h);
        let r = Rect::new(place.x, place.y, place.w, place.h - 4.0 * u);
        let chosen = line == shown.chosen;
        let is_resume = is_deck && row.does == Does::Resume;
        let is_danger = is_deck && matches!(row.does, Does::Ask(Ask::Quit));
        if is_resume {
            canvas.rounded(r, 12.0 * u, c.accent);
            if chosen {
                canvas.outline(r, 12.0 * u, 2.0 * u, c.text);
            }
        } else if is_danger {
            canvas.rounded(
                r,
                12.0 * u,
                if chosen { c.danger.alpha(64) } else { c.danger.alpha(28) },
            );
            canvas.outline(
                r,
                12.0 * u,
                if chosen { 2.0 * u } else { 1.0 * u },
                if chosen { c.danger } else { c.danger.alpha(110) },
            );
        } else if chosen {
            canvas.rounded(r, s.radius * u, c.raised);
            if is_deck {
                canvas.outline(r, s.radius * u, 1.5 * u, c.accent);
            }
            let bar = Rect::new(r.x, r.y + 10.0 * u, 4.0 * u, r.h - 20.0 * u);
            canvas.rounded(bar, 2.0 * u, c.accent);
        }
        let left = r.x + 18.0 * u;
        let value_w = if row.value.is_empty() {
            0.0
        } else {
            text.width(&row.value, t.row.size * u, t.button.face).min(r.w * 0.42)
        };
        let label_w = (r.w - 36.0 * u - value_w - 12.0 * u).max(60.0 * u);
        let (label_y, detail_y) = if row.detail.is_empty() {
            (r.y + r.h / 2.0 + t.row.size * u / 3.0, 0.0)
        } else {
            (r.y + r.h * 0.44, r.y + r.h * 0.44 + t.detail.size * u * 1.2)
        };
        let label_col = if is_resume {
            c.on_accent
        } else if is_danger {
            c.danger
        } else {
            c.text
        };
        let detail_col = if is_resume { c.on_accent.alpha(210) } else { c.dim };
        let label = text.fit(&row.label, t.row.size * u, t.row.face, label_w);
        text.draw(canvas, (left, label_y), &label, t.row.size * u, t.row.face, label_col);
        if !row.detail.is_empty() {
            let detail = text.fit(&row.detail, t.detail.size * u, t.detail.face, label_w);
            text.draw(
                canvas,
                (left, detail_y),
                &detail,
                t.detail.size * u,
                t.detail.face,
                detail_col,
            );
        }
        if !row.value.is_empty() {
            let value = text.fit(&row.value, t.row.size * u, t.button.face, r.w * 0.42);
            let w = text.width(&value, t.row.size * u, t.button.face);
            let colour = if matches!(row.does, Does::Setting(_) | Does::CycleProfile(_)) {
                c.accent
            } else {
                c.dim
            };
            let at = (r.x + r.w - 18.0 * u - w, label_y);
            text.draw(canvas, at, &value, t.row.size * u, t.button.face, colour);
        }
        hits.push((r, MenuHit::Item(line)));
    }
    canvas.unclip();
}

/// Returns face button names (`south`, `north`, `west`, `east`) tailored to the plugged-in gamepad.
fn pad_button_labels(
    pads: &[PadSnapshot],
) -> (&'static str, &'static str, &'static str, &'static str) {
    let Some(name) = pads.first().map(|p| p.name.to_ascii_lowercase()) else {
        return ("A", "Y", "X", "B");
    };
    if name.contains("dualshock")
        || name.contains("dualsense")
        || name.contains("playstation")
        || name.contains("sony")
        || name.contains("ps4")
        || name.contains("ps5")
    {
        ("Cross", "Triangle", "Square", "Circle")
    } else if name.contains("nintendo") || name.contains("switch") || name.contains("joy-con") {
        ("B", "X", "Y", "A")
    } else {
        ("A", "Y", "X", "B")
    }
}

/// The ten slots, each with its thumbnail, timestamp, and direct Save / Load / Delete buttons
/// showing PromptFont controller button indicators on the active slot.
#[allow(clippy::too_many_arguments)]
fn draw_slots(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    pictures: &[Option<Image>],
    live_pads: &[PadSnapshot],
    area: Rect,
    hits: &mut Vec<(Rect, MenuHit)>,
) {
    let _ = live_pads;
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let u = theme.unit(canvas.size());
    let columns = theme.places.slots.max(1);
    let rows = shown.slots.len().div_ceil(columns).max(1);
    let gap = s.gap * u * 0.75;
    let cell_w = (area.w - gap * (columns - 1) as f32) / columns as f32;
    let footer_h = 54.0 * u;
    let cell_h = ((area.h - gap * (rows - 1) as f32) / rows as f32).min(cell_w * 0.72 + footer_h);
    let picture_h = (cell_h - footer_h).max(28.0 * u);
    for (n, slot) in shown.slots.iter().enumerate() {
        let (col, row) = (n % columns, n / columns);
        let cell = Rect::new(
            area.x + col as f32 * (cell_w + gap),
            area.y + row as f32 * (cell_h + gap),
            cell_w,
            cell_h,
        );
        let chosen = n == shown.chosen;
        canvas.rounded(cell, s.radius * u, if chosen { c.high } else { c.raised });
        let frame =
            Rect::new(cell.x + 6.0 * u, cell.y + 6.0 * u, cell.w - 12.0 * u, picture_h - 6.0 * u);
        match pictures.get(slot.slot).and_then(Option::as_ref) {
            Some(image) => {
                let shape = image.shape().max(0.1);
                let (w, h) = if frame.w / frame.h > shape {
                    (frame.h * shape, frame.h)
                } else {
                    (frame.w, frame.w / shape)
                };
                let at =
                    Rect::new(frame.x + (frame.w - w) / 2.0, frame.y + (frame.h - h) / 2.0, w, h);
                canvas.image(at, image, 1.0);
            }
            None => {
                canvas.rounded(frame, s.radius * u * 0.6, c.panel);
                let middle =
                    (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0 + t.detail.size * u / 3.0);
                text.draw_centred(canvas, middle, "Empty", t.detail.size * u, t.detail.face, c.dim);
            }
        }
        let name = format!("Slot {}", slot.slot);
        let line = cell.y + picture_h + 15.0 * u;
        let x = cell.x + 8.0 * u;
        text.draw(canvas, (x, line), &name, 12.5 * u, Face::Bold, c.text);
        let status = if slot.used { slot.when.as_str() } else { "Empty" };
        let sw = text.width(status, 11.0 * u, Face::Regular);
        let sfit = text.fit(status, 11.0 * u, Face::Regular, (cell.w - 64.0 * u).max(20.0 * u));
        text.draw(
            canvas,
            (cell.x + cell.w - 8.0 * u - sw.min((cell.w - 64.0 * u).max(20.0 * u)), line),
            &sfit,
            11.0 * u,
            Face::Regular,
            c.dim,
        );

        // Cell background selects the slot without accidentally overwriting or loading.
        hits.push((cell, MenuHit::Item(n)));

        // Direct Save, Load, and Delete action buttons inside the slot card.
        let btn_h = 24.0 * u;
        let btn_y = cell.y + cell.h - btn_h - 6.0 * u;
        let btn_gap = 5.0 * u;
        let del_w = if slot.used { 24.0 * u } else { 0.0 };
        let avail_w = cell.w - 16.0 * u - if slot.used { del_w + btn_gap } else { 0.0 };
        let save_w = ((avail_w - btn_gap) / 2.0).max(28.0 * u);
        let load_w = save_w;

        let draw_btn_with_glyph = |canvas: &mut Canvas<'_>,
                                   text: &mut Text,
                                   r: Rect,
                                   glyph: Option<&str>,
                                   label: &str,
                                   fg: Rgba| {
            let ty = r.y + r.h * 0.68;
            if let Some(g) = glyph {
                let gw = text.width(g, 12.5 * u, Face::Prompts);
                let lw = text.width(label, 11.0 * u, Face::Bold);
                let total = gw + 3.0 * u + lw;
                if total <= r.w - 4.0 * u {
                    let sx = r.x + (r.w - total) / 2.0;
                    text.draw(canvas, (sx, ty + 0.5 * u), g, 12.5 * u, Face::Prompts, fg);
                    text.draw(canvas, (sx + gw + 3.0 * u, ty), label, 11.0 * u, Face::Bold, fg);
                    return;
                }
            }
            text.draw_centred(canvas, (r.x + r.w / 2.0, ty), label, 11.5 * u, Face::Bold, fg);
        };

        let save_r = Rect::new(x, btn_y, save_w, btn_h);
        canvas.rounded(save_r, 6.0 * u, c.accent);
        draw_btn_with_glyph(canvas, text, save_r, chosen.then_some(prompt::A), "Save", c.on_accent);
        hits.push((save_r, MenuHit::SlotSave(slot.slot)));

        let load_r = Rect::new(save_r.x + save_w + btn_gap, btn_y, load_w, btn_h);
        let load_bg = if slot.used { c.panel } else { c.panel.alpha(110) };
        let load_fg = if slot.used { c.text } else { c.dim.alpha(120) };
        canvas.rounded(load_r, 6.0 * u, load_bg);
        if slot.used {
            canvas.outline(load_r, 6.0 * u, 1.0 * u, c.accent.alpha(140));
            hits.push((load_r, MenuHit::SlotLoad(slot.slot)));
        }
        draw_btn_with_glyph(
            canvas,
            text,
            load_r,
            (chosen && slot.used).then_some(prompt::Y),
            "Load",
            load_fg,
        );

        if slot.used {
            let del_r = Rect::new(load_r.x + load_w + btn_gap, btn_y, del_w, btn_h);
            canvas.rounded(del_r, 6.0 * u, c.danger.alpha(45));
            let (dg, df) = if chosen { (prompt::X, Face::Prompts) } else { ("x", Face::Bold) };
            text.draw_centred(
                canvas,
                (del_r.x + del_r.w / 2.0, del_r.y + del_r.h * 0.70),
                dg,
                12.5 * u,
                df,
                c.danger,
            );
            hits.push((del_r, MenuHit::SlotDelete(slot.slot)));
        }

        if chosen {
            canvas.outline(cell, s.radius * u, s.line * u * 1.5, c.accent);
        }
    }
}

/// A confirmation / choice dialog over everything.
fn draw_question(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    ask: Ask,
    yes: bool,
) -> Vec<(Rect, usize)> {
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let size = canvas.size();
    let u = theme.unit(size);
    canvas.fill(Rect::new(0.0, 0.0, size.0, size.1), c.shade);
    let w = (theme.places.dialog.0 * size.0).max(460.0 * u).min(size.0 - 32.0 * u);
    let h = 180.0 * u;
    let dialog = Rect::new((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h);
    canvas.rounded(dialog, s.panel_radius * u, c.panel);
    canvas.outline(dialog, s.panel_radius * u, s.line * u, c.high);
    let middle = dialog.x + w / 2.0;
    let at = (middle, dialog.y + 56.0 * u);
    let q = ask.question();
    let q_fit = text.fit(&q, t.heading.size * u, t.heading.face, w - 36.0 * u);
    text.draw_centred(canvas, at, &q_fit, t.heading.size * u, t.heading.face, c.text);
    let (left_lbl, right_lbl) = ask.buttons();
    let bw = ((w - 60.0 * u) / 2.0).clamp(120.0 * u, 210.0 * u);
    let bh = 44.0 * u;
    let mut hits = Vec::new();
    for (n, label) in [left_lbl, right_lbl].into_iter().enumerate() {
        let x = middle + if n == 0 { -bw - 10.0 * u } else { 10.0 * u };
        let r = Rect::new(x, dialog.y + h - bh - 26.0 * u, bw, bh);
        let chosen = (n == 1) == yes;
        let (back, front): (Rgba, Rgba) =
            if chosen { (c.accent, c.on_accent) } else { (c.raised, c.text) };
        canvas.rounded(r, s.radius * u, back);
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0 + t.button.size * u / 3.0);
        let fitted = text.fit(label, t.button.size * u, t.button.face, r.w - 14.0 * u);
        text.draw_centred(canvas, at, &fitted, t.button.size * u, t.button.face, front);
        hits.push((r, n));
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_is_drawn_points_at_its_rows_and_a_question_at_its_answers() {
        let shown = Shown {
            page: Page::Main,
            game: "A game".into(),
            about: "testemu 1".into(),
            stopped: false,
            rows: vec![Row::new("Resume", Does::Resume), Row::new("Quit", Does::Ask(Ask::Quit))],
            slots: Vec::new(),
            chosen: 1,
            asking: None,
            said: String::new(),
            hint: "A  Choose".into(),
            see_through: false,
            pending_reset: Vec::new(),
            shortcuts: Vec::new(),
        };
        let size = (960, 720);
        let mut pixels = vec![0u8; 960 * 720 * 4];
        let mut text = Text::new();
        let mut canvas = Canvas::new(&mut pixels, size);
        let hits = draw(&mut canvas, THEME, &mut text, &shown, &[]);
        assert_eq!(hits.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [0, 1]);
        // The corner is the game, seen through the shade; the panel is docked right for DECK
        // (and centered for other styles) and sits nearly opaque above the shade.
        assert_eq!(pixels[3], THEME.colours.shade.3);
        let first_hit = hits[0].0;
        let px = ((first_hit.x + first_hit.w * 0.5) as usize).min(959);
        let py = ((first_hit.y + first_hit.h * 0.5) as usize).min(719);
        let sample = (py * 960 + px) * 4;
        assert!(
            pixels[sample + 3] >= 240,
            "panel pixel should be opaque/frosted, got {}",
            pixels[sample + 3]
        );
        let asking = Shown { asking: Some((Ask::Quit, false)), ..shown };
        let mut canvas = Canvas::new(&mut pixels, size);
        let hits = draw(&mut canvas, THEME, &mut text, &asking, &[]);
        assert_eq!(hits.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [0, 1]);
    }
}
