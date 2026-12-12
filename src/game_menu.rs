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
use forge_app::shell::{Button, GameMenu, InputSource, MenuFlow, PadSnapshot, Point};
use forge_menu::{SLOTS, Values};

use crate::controllers::{ControlUiMode, ControllerEditor};
use crate::controllers_view::{self, ControllerArt, CtrlHit};
use crate::core_settings::{self, SettingCategory};
use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::icons::prompt;
use crate::report::{self, CompatStage, PendingReport, ReportKind};
use crate::saves::{self, SaveBackup};
use crate::theme::{THEME, Theme};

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
    /// Restore all core and app settings back to defaults.
    RestoreAllSettings,
    /// Restore controller bindings for this console back to defaults.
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
            Self::RestoreAllSettings => "Restore all settings to defaults?".into(),
            Self::RestoreControls => "Restore controller bindings to defaults?".into(),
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
}

/// The menu over a game.
pub struct InGame {
    ctx: MenuContext,
    page: Page,
    chosen: usize,
    asking: Option<(Ask, bool)>,
    said: String,
    changed: bool,
    /// The slots' pictures, read when a page of slots opens.
    pictures: Vec<Option<Image>>,
    /// Clickable targets from the last draw.
    hits: Vec<(Rect, MenuHit)>,
    /// How far a drag or the wheel has gone, in pixels, for the next row.
    scrolled: f64,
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
    /// Set when analog capture saves `controls.txt` during `pads()` so controls reload cleanly.
    needs_reload_controls: bool,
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
            page: Page::Main,
            chosen: 0,
            asking: None,
            said: String::new(),
            changed: true,
            pictures: Vec::new(),
            hits: Vec::new(),
            scrolled: 0.0,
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
            pending_reset: Vec::new(),
            shortcuts: Vec::new(),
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
        let mut ed = ControllerEditor::for_in_game(
            self.ctx.frontend_data.clone(),
            self.ctx.android,
            sys_idx,
            emu.name,
            emu.buttons,
            mode,
        );
        ed.note = Some(format!(
            "Click or press A on any {} button to remap. Changes apply immediately.",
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
                let mut rows = vec![
                    Row::new("Resume", Does::Resume).detail("Return to the game"),
                    Row::new("Save States", Does::Open(Page::SaveStates))
                        .value(slot_badge)
                        .detail("Save your place or load a saved slot"),
                    Row::new("Game Saves", Does::Open(Page::GameSaves))
                        .detail("Back up, restore, import, or export in-game save files"),
                    Row::new("Controls", Does::Open(Page::Controls))
                        .detail("Change controller and keyboard button bindings"),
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
                    Row::new("Restore Settings to Defaults", Does::Ask(Ask::RestoreAllSettings))
                        .detail("Reset all emulator and video settings back to defaults"),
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
                let dir = self.core_data_dir(game);
                let key = self.game_id_key(game);
                let overrides = core_settings::read_game_overrides(&dir, &key);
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
                        .map(|s| setting_row(s, overrides.contains_key(s.name))),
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
        self.said.clear();
        if page.has_slots() {
            self.read_pictures(game);
        } else if page == Page::GameSaves {
            self.refresh_saves(game);
        } else if page == Page::Controls {
            self.ensure_ctrl_editor(game);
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

    /// Changes a setting by one step, recording it if it requires a game restart.
    fn step(&mut self, game: &mut dyn Control, index: usize, up: bool, wrap: bool) {
        let settings = game.session().settings();
        let Some(setting) = settings.iter().find(|s| s.index == index) else { return };
        let value = setting.values.step(setting.value, up, wrap);
        if value != setting.value || matches!(setting.values, Values::Toggle) {
            let name = setting.name.to_owned();
            let at_reset = setting.at_reset;
            game.set(index, value);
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
                if let Some(ed) = &mut self.ctrl_editor {
                    ed.reset_console_defaults();
                }
                game.default_controls();
                game.reload_controls();
                self.said = "Restored controller bindings to defaults".into();
                MenuFlow::Stay
            }
            Ask::RestoreAllSettings => {
                if !yes {
                    return MenuFlow::Stay;
                }
                let settings = forge_app::control::settings_of(game);
                let to_reset: Vec<(usize, String, i32, bool)> = settings
                    .iter()
                    .filter(|s| s.value != s.default)
                    .map(|s| (s.index, s.name.to_owned(), s.default, s.at_reset))
                    .collect();
                for (idx, name, def, at_reset) in to_reset {
                    game.set(idx, def);
                    if at_reset && !self.pending_reset.contains(&name) {
                        self.pending_reset.push(name);
                    }
                }
                let dir = self.core_data_dir(game);
                let key = self.game_id_key(game);
                let _ = core_settings::clear_all_game_overrides(&dir, &key);
                self.said = "Restored all settings to defaults".into();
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
            game.reload_controls();
        }
    }
}

impl GameMenu for InGame {
    fn open(&mut self, game: &mut dyn Control) {
        self.page = Page::Main;
        self.chosen = 0;
        self.asking = None;
        self.said.clear();
        self.changed = true;
        self.ctrl_editor = None;
        let hk = forge_app::hotkeys::Hotkeys::read(&self.ctx.frontend_data);
        self.shortcuts = crate::controllers::live_shortcut_summary(&hk);
        self.start_compat_lookup(game);
    }

    fn changed(&self) -> bool {
        self.changed || self.compat_rx.is_some()
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32), game: &dyn Control) {
        self.poll_compat_lookup();
        self.changed = false;
        if self.page == Page::Controls {
            self.ensure_ctrl_editor(game);
        }
        let shown = self.shown(game);
        let mut canvas = Canvas::new(rgba, size);
        let mut hits = Vec::new();
        draw_full(
            &mut canvas,
            THEME,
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
        if self.needs_reload_controls {
            self.needs_reload_controls = false;
            game.reload_controls();
        }
        if self.page == Page::Controls {
            self.ensure_ctrl_editor(game);
            if button == Button::East {
                return self.back(game);
            }
            if button == Button::Start {
                return MenuFlow::Resume;
            }
            if let Some(ed) = &mut self.ctrl_editor {
                let prev_note = ed.note.clone();
                let _ = ed.press_in_content(button, false);
                if ed.note != prev_note {
                    game.reload_controls();
                }
            }
            return MenuFlow::Stay;
        }
        let columns = THEME.places.slots as isize;
        let grid = self.page.has_slots();
        match button {
            Button::Up => self.move_by(if grid { -columns } else { -1 }, game),
            Button::Down => self.move_by(if grid { columns } else { 1 }, game),
            Button::Left | Button::Right if grid => {
                self.move_by(if button == Button::Left { -1 } else { 1 }, game);
            }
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
                if let Some(Does::Setting(index)) =
                    self.rows(self.page, game).get(self.chosen).map(|r| r.does)
                {
                    self.step(game, index, button == Button::Right, false);
                }
            }
            Button::South => return self.choose(game),
            Button::East => return self.back(game),
            Button::Start => return MenuFlow::Resume,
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

    fn wants_pads(&self) -> bool {
        matches!(self.page, Page::Controls | Page::SaveStates)
    }

    fn pads(&mut self, pads: &[PadSnapshot]) {
        if self.live_pads != pads {
            self.live_pads = pads.to_vec();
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
        self.page == Page::Controls
            && self.ctrl_editor.as_ref().is_some_and(|e| e.mode == ControlUiMode::Gui)
    }

    fn capturing_input(&self) -> bool {
        self.page == Page::Controls
            && self.ctrl_editor.as_ref().is_some_and(|e| e.capture.is_some())
    }

    fn captured_key(&mut self, key_name: &str, game: &mut dyn Control) -> MenuFlow {
        if let Some(ed) = &mut self.ctrl_editor {
            ed.handle_captured_key(key_name);
            game.reload_controls();
            self.changed = true;
        }
        MenuFlow::Stay
    }

    fn captured_pad(&mut self, pad_name: &str, game: &mut dyn Control) -> MenuFlow {
        if let Some(ed) = &mut self.ctrl_editor {
            ed.handle_captured_pad(pad_name);
            game.reload_controls();
            self.changed = true;
        }
        MenuFlow::Stay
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
    let shade = if shown.see_through { c.shade.alpha(110) } else { c.shade };
    canvas.fill(Rect::new(0.0, 0.0, size.0, size.1), shade);

    let wide = if shown.page.has_slots() || shown.page == Page::Controls {
        theme.places.column.max(880.0)
    } else {
        theme.places.menu.max(580.0)
    };
    let width = (wide * u).min(size.0 - 2.0 * gap);
    let panel = Rect::new((size.0 - width) / 2.0, gap, width, size.1 - 2.0 * gap);
    let panel_bg = if shown.see_through { c.panel.alpha(228) } else { c.panel };
    canvas.rounded(panel, s.panel_radius * u, panel_bg);
    canvas.outline(panel, s.panel_radius * u, 1.0 * u, c.high);
    let inner = panel.inset(gap);

    // Header: optional Back pill + Page Title + Game Name
    let mut hx = inner.x;
    let y_title = inner.y + t.title.size * u;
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
    text.draw(canvas, (hx, y_title), shown.page.title(), t.title.size * u, t.title.face, c.text);

    let game = text.fit(&shown.game, t.heading.size * u, t.heading.face, inner.w * 0.45);
    let game_w = text.width(&game, t.heading.size * u, t.heading.face);
    let at = (inner.x + inner.w - game_w, y_title);
    text.draw(canvas, at, &game, t.heading.size * u, t.heading.face, c.dim);

    let mut y = y_title + t.detail.size * u + gap * 0.55;
    let about_colour = if shown.stopped { c.danger } else { c.dim };
    let about = text.fit(&shown.about, t.detail.size * u, t.detail.face, inner.w);
    text.draw(canvas, (inner.x, y), &about, t.detail.size * u, t.detail.face, about_colour);
    y += gap * 0.85;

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
    for (line, row) in shown.rows.iter().enumerate().skip(first).take(fits) {
        let place = Rect::new(area.x, area.y + (line - first) as f32 * row_h, area.w, row_h);
        let r = Rect::new(place.x, place.y, place.w, place.h - 4.0 * u);
        if line == shown.chosen {
            canvas.rounded(r, s.radius * u, c.raised);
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
        let label = text.fit(&row.label, t.row.size * u, t.row.face, label_w);
        text.draw(canvas, (left, label_y), &label, t.row.size * u, t.row.face, c.text);
        if !row.detail.is_empty() {
            let detail = text.fit(&row.detail, t.detail.size * u, t.detail.face, label_w);
            text.draw(canvas, (left, detail_y), &detail, t.detail.size * u, t.detail.face, c.dim);
        }
        if !row.value.is_empty() {
            let value = text.fit(&row.value, t.row.size * u, t.button.face, r.w * 0.42);
            let w = text.width(&value, t.row.size * u, t.button.face);
            let colour = if matches!(row.does, Does::Setting(_)) { c.accent } else { c.dim };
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
        // The corner is the game, seen through the shade; the panel is opaque.
        assert_eq!(pixels[3], THEME.colours.shade.3);
        let middle = (360 * 960 + 480) * 4;
        assert_eq!(pixels[middle + 3], 255);
        let asking = Shown { asking: Some((Ask::Quit, false)), ..shown };
        let mut canvas = Canvas::new(&mut pixels, size);
        let hits = draw(&mut canvas, THEME, &mut text, &asking, &[]);
        assert_eq!(hits.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [0, 1]);
    }
}
