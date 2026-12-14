//! **The settings screen**: categorized two-pane settings (`Library`, `Metadata`, `Controllers`,
//! `Appearance`, `Cores`, `About`), plus focused sub-pages for system folders, the folder browser,
//! and region ordering. Drives mouse, touch, keyboard, and gamepad navigation identically, while
//! [`crate::setup_view`] renders it with Phosphor UI icons and PromptFont glyphs.

use std::path::{Path, PathBuf};

use forge_app::shell::{Button, PadSnapshot};
use forge_app::touch_controls::{
    ScreenPlacement, TouchLayout, TouchMode, TouchOrientation, default_bezel_ratio,
};

use crate::SYSTEMS;
use crate::browse::{self, Browser, Chosen};
use crate::controllers::{Capture, ControlUiMode, ControllerEditor};
use crate::controllers_view::CtrlHit;
use crate::core_settings::{
    self, CoreProfileStore, MAX_PROFILE_NAME_LEN, ProfileTarget, SettingCategory,
};
use crate::icons::ui;
use crate::meta::ProviderChoice;
use crate::meta::creds::Credentials;
use crate::settings::{Place, PortConfig, Settings, region_name};
use crate::theme::{CustomSlot, CustomTheme, ThemeMode, rgb_to_hsv};

/// Left-sidebar categories of the Settings screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Category {
    /// Game folders per system, rescan, and region priority.
    #[default]
    Library,
    /// Active provider, REG-Vault 1,000/day bar, IGDB Twitch credentials & live test, manual scrapes.
    Metadata,
    /// Lichii-style 4-port controller setup + Hotkeys reference.
    Controllers,
    /// Collection view presets, color schemes, fullscreen.
    Appearance,
    /// Installed emuforge cores and desktop libretro cores.
    Cores,
    /// Per-core profiles (Default, named profiles, and per-game custom settings/controls/touch).
    CoreSettings,
    /// Version and open-source attributions.
    About,
}

impl Category {
    /// All categories in sidebar order.
    pub const ALL: [Self; 7] = [
        Self::Library,
        Self::Cores,
        Self::CoreSettings,
        Self::Metadata,
        Self::Controllers,
        Self::Appearance,
        Self::About,
    ];

    /// Sidebar label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::Metadata => "Metadata",
            Self::Controllers => "Controllers",
            Self::Appearance => "Appearance",
            Self::Cores => "Cores",
            Self::CoreSettings => "Core Settings",
            Self::About => "About",
        }
    }

    /// Phosphor icon codepoint for this category.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Library => ui::FOLDER,
            Self::Metadata => ui::CLOUD_DOWN,
            Self::Controllers => ui::CONTROLLER,
            Self::Appearance => ui::PALETTE,
            Self::Cores => ui::CPU,
            Self::CoreSettings => ui::SLIDERS,
            Self::About => ui::INFO,
        }
    }

    /// Cycles categories with L1/R1.
    pub fn step(self, by: isize) -> Self {
        let at = Self::ALL.iter().position(|&c| c == self).unwrap_or(0) as isize;
        Self::ALL[(at + by).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// Active sub-tab in the mobile 50/50 Controllers settings view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MobileCtrlTab {
    /// Left 50% tab: per-system touch controls (Overlay / Bezel, drag-to-reposition).
    #[default]
    Touch,
    /// Right 50% tab: physical gamepad button mapping (active only when a gamepad is detected).
    Gamepad,
}

/// Which tab is active inside the Lichii-style Controllers category.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControllerTab {
    /// Player 1..4 (0..=3).
    Port(usize),
    /// Global app hotkeys tab.
    Hotkeys,
}

impl ControllerTab {
    /// All tabs in order.
    pub const ALL: [Self; 5] =
        [Self::Port(0), Self::Port(1), Self::Port(2), Self::Port(3), Self::Hotkeys];

    /// Display label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Port(0) => "Player 1",
            Self::Port(1) => "Player 2",
            Self::Port(2) => "Player 3",
            Self::Port(3) => "Player 4",
            Self::Port(_) => "Player",
            Self::Hotkeys => "Hotkeys",
        }
    }
}

/// Sub-tab inside the Core Settings profile / game editor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProfileEditorTab {
    /// Video settings.
    #[default]
    Video,
    /// Audio settings.
    Audio,
    /// System / hardware settings.
    System,
    /// Enhancements / extras settings.
    Enhancements,
    /// Input & accessories settings.
    Input,
    /// Console controller button bindings (`controls.txt` inside the profile).
    Controls,
    /// Mobile touch layout (`TouchLayout` inside the profile).
    Touch,
}

impl ProfileEditorTab {
    /// All sub-tabs in display order.
    pub const ALL: [Self; 7] = [
        Self::Video,
        Self::Audio,
        Self::System,
        Self::Enhancements,
        Self::Input,
        Self::Controls,
        Self::Touch,
    ];

    /// Display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::System => "System",
            Self::Enhancements => "Enhancements",
            Self::Input => "Input",
            Self::Controls => "Controls",
            Self::Touch => "Touch",
        }
    }

    /// Matching [`SettingCategory`] for the 5 setting tabs, or `None` for Controls/Touch.
    #[must_use]
    pub const fn setting_category(self) -> Option<SettingCategory> {
        match self {
            Self::Video => Some(SettingCategory::Video),
            Self::Audio => Some(SettingCategory::Audio),
            Self::System => Some(SettingCategory::System),
            Self::Enhancements => Some(SettingCategory::Enhancements),
            Self::Input => Some(SettingCategory::Input),
            Self::Controls | Self::Touch => None,
        }
    }

    /// Cycles sub-tabs left or right.
    #[must_use]
    pub fn step(self, by: isize) -> Self {
        let idx = Self::ALL.iter().position(|&t| t == self).unwrap_or(0) as isize;
        Self::ALL[(idx + by).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// Action performed when submitting the inline profile-name prompt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileNamePromptKind {
    /// Create a brand-new named profile for the open core.
    Create,
    /// Rename an existing named profile.
    Rename(String),
    /// Duplicate `None` (`Default`) or `Some(name)` into a new named profile.
    Duplicate(Option<String>),
    /// Promote a game's isolated `"Custom"` overrides into a reusable named profile.
    PromoteGame {
        /// Canonical `game_id`.
        game_id: String,
        /// Game display title.
        title: String,
    },
}

/// Inline text-input modal for naming/renaming/promoting a core profile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileNamePrompt {
    /// What submitting this prompt does.
    pub kind: ProfileNamePromptKind,
    /// Editable profile name buffer.
    pub text: String,
    /// Validation error message if the last submission failed.
    pub error: Option<String>,
}

impl ProfileNamePrompt {
    /// Heading shown above the text input.
    #[must_use]
    pub fn title(&self) -> String {
        match &self.kind {
            ProfileNamePromptKind::Create => "New Core Profile".into(),
            ProfileNamePromptKind::Rename(old) => format!("Rename Profile \"{old}\""),
            ProfileNamePromptKind::Duplicate(None) => "Duplicate Default Profile".into(),
            ProfileNamePromptKind::Duplicate(Some(src)) => format!("Duplicate \"{src}\""),
            ProfileNamePromptKind::PromoteGame { title, .. } => {
                format!("Save \"{title}\" Settings as Profile")
            }
        }
    }
}

/// Current drill-down level inside `Category::CoreSettings`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CoreSettingsPage {
    /// Level 1: list of installed emuforge cores.
    #[default]
    CoreList,
    /// Level 2: one core's Profiles + Customized Games hub.
    CoreHub {
        /// Emulator id (`"nesemu"`, `"n64emu"`, ...).
        emulator: String,
        /// Human-readable console/core name.
        display_name: String,
        /// Matching index in [`SYSTEMS`].
        system_idx: usize,
    },
    /// Level 3: editing one profile (`Default`, named profile, or a game's `Custom` overrides).
    Edit {
        /// Emulator id.
        emulator: String,
        /// Human-readable console/core name.
        display_name: String,
        /// Matching index in [`SYSTEMS`].
        system_idx: usize,
        /// Which profile or game entry is being edited.
        target: ProfileTarget,
        /// Active sub-tab (`Video`..`Touch`).
        tab: ProfileEditorTab,
    },
}

/// State for the Global `Core Settings` category.
#[derive(Clone, Debug, Default)]
pub struct CoreSettingsUi {
    /// Active drill-down page.
    pub page: CoreSettingsPage,
    /// Loaded profile store for the active core (when on `CoreHub` or `Edit`).
    pub store: CoreProfileStore,
    /// Active inline profile-name prompt, if open.
    pub prompt: Option<ProfileNamePrompt>,
    /// Selected row index for keyboard/gamepad navigation inside Core Settings.
    pub selected: usize,
}

/// Click / tap actions emitted by the Global `Core Settings` view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreSettingsHit {
    /// Open the Core Hub for available core `idx`.
    OpenCore(usize),
    /// Navigate back one level inside Core Settings.
    Back,
    /// Edit the open core's `Default` profile.
    EditDefault,
    /// Reset the open core's `Default` profile (opens confirm).
    ResetDefault,
    /// Open the `+ New Profile` name prompt.
    NewProfile,
    /// Edit named profile at sorted index `idx`.
    EditProfile(usize),
    /// Rename named profile at sorted index `idx`.
    RenameProfile(usize),
    /// Duplicate `None` (`Default`) or `Some(idx)` named profile.
    DuplicateProfile(Option<usize>),
    /// Delete named profile at sorted index `idx` (opens confirm).
    DeleteProfile(usize),
    /// Cycle assigned profile for customized game at sorted index `idx`.
    CycleGameProfile(usize, isize),
    /// Edit customized game at sorted index `idx`.
    EditGame(usize),
    /// Promote customized game at sorted index `idx` to a named profile.
    PromoteGame(usize),
    /// Clear customized game at sorted index `idx` back to Default (opens confirm).
    ClearGame(usize),
    /// Switch sub-tab (`Video`..`Touch`) inside the Profile / Game Editor.
    EditorTab(ProfileEditorTab),
    /// Step setting at visible index `idx` (`true` = next, `false` = prev).
    StepSetting(usize, bool),
    /// Reset setting at visible index `idx` back to inherited default.
    ResetSetting(usize),
    /// Inline profile-name prompt submit (`true`) or cancel (`false`).
    PromptSubmit(bool),
    /// Inline profile-name prompt on-screen keyboard key (`\x08` del, `\x15` clear, `\r` submit).
    PromptKey(char),
}

/// Which text field is focused for typing in the Metadata -> IGDB panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IgdbField {
    /// Twitch Client ID.
    ClientId,
    /// Twitch Client Secret.
    ClientSecret,
}

/// A page of the screen.
#[derive(Clone, Debug)]
pub enum Page {
    /// Main categorized two-pane Settings screen.
    Main,
    /// Choosing a root ROM folder for automatic ES-DE/No-Intro console discovery.
    BrowseRoot(Box<Browser>),
    /// A system's explicit override folders, by its place in [`SYSTEMS`].
    Folders(usize),
    /// Choosing a folder for a single system override.
    Browse(usize, Box<Browser>),
    /// The order of regions for a game's usual version.
    Regions,
}

/// What a row is, which says how it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Section heading (not selectable).
    Heading,
    /// Opens a sub-page or folder.
    Opens,
    /// Boolean toggle switch.
    Switch(bool),
    /// Multi-value selector (`Left` / `Right` or click cycles).
    Choice,
    /// Action button row.
    Action,
    /// A removable game folder.
    Folder,
    /// The app's built-in system folder (cannot be removed).
    Fixed,
    /// A region with 1-based rank and held state.
    Region(usize, bool),
}

/// What choosing a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Act {
    None,
    AddRomRoot,
    RomRoot(Place),
    System(usize),
    LookAgain,
    Regions,
    SearchLimit,
    Folder(Place),
    AddFolder,
    Region(String),
    Browse(usize),
    // Metadata
    Provider,
    Online,
    ScrapeSystem(Option<usize>),
    // Appearance
    View,
    Scheme,
    DynamicTheme,
    Fullscreen,
}

/// A row of a list-based page or category.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Label.
    pub label: String,
    /// Current value or right-side badge.
    pub value: String,
    /// Visual row kind.
    pub kind: Kind,
    /// Help text shown below or in the detail strip.
    pub detail: String,
    /// Optional Phosphor icon for this row.
    pub icon: Option<&'static str>,
    act: Act,
}

impl Row {
    fn new(label: impl Into<String>, kind: Kind, act: Act) -> Self {
        Self {
            label: label.into(),
            value: String::new(),
            kind,
            detail: String::new(),
            icon: None,
            act,
        }
    }

    fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    fn heading(label: &str) -> Self {
        Self::new(label, Kind::Heading, Act::None)
    }

    /// Whether it can be selected.
    pub fn choosable(&self) -> bool {
        self.kind != Kind::Heading
    }
}

/// What a confirmation dialog performs if accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmAction {
    /// Remove a root ROM folder (`None`) or per-system override folder (`Some(sys)`).
    RemoveFolder(Option<usize>, Place),
    /// Restore general frontend settings (view, scheme, regions, fullscreen, online, provider,
    /// core channels) back to defaults while preserving ROM folders.
    RestoreGeneralDefaults,
    /// Restore all 4 controller ports, hotkeys, and active console controls back to defaults.
    RestoreGamepadDefaults,
    /// Delete a custom named profile from `emulator` (linked games fall back to Default).
    DeleteCoreProfile {
        /// Emulator id.
        emulator: String,
        /// Profile name.
        name: String,
    },
    /// Reset `emulator`'s core-wide Default profile back to factory defaults.
    ResetCoreDefault {
        /// Emulator id.
        emulator: String,
    },
    /// Clear a game's assigned profile and isolated `"Custom"` overrides back to Default.
    ClearGameProfile {
        /// Emulator id.
        emulator: String,
        /// Canonical `game_id`.
        game_id: String,
        /// Game display title.
        title: String,
    },
}

/// Confirmation dialog before destructive or reset actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    /// Question text.
    pub question: String,
    /// Explanation.
    pub detail: String,
    /// Label for the left (cancel) button.
    pub no_label: &'static str,
    /// Label for the right (confirm) button.
    pub yes_label: &'static str,
    /// Whether the confirm button is highlighted instead of cancel.
    pub yes: bool,
    /// Action executed when confirmed.
    action: ConfirmAction,
}

/// Side effect returned to [`crate::front::Front`] after a user action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Nothing else to do.
    None,
    /// Close settings back to the library.
    Close,
    /// Rescan library folders and persist settings.
    Folders,
    /// Persist and apply layout change.
    View,
    /// Persist and apply color scheme change.
    Scheme,
    /// Persist and apply region priority change.
    Regions,
    /// Persist and apply search scope preference.
    SearchLimit,
    /// Persist and apply fullscreen change.
    Fullscreen,
    /// Persist and apply online lookups toggle.
    Online,
    /// Persist and apply active metadata provider change.
    Provider,
    /// Persist 4-port controller settings.
    Ports,
    /// Save IGDB credentials and run live Twitch OAuth2 + IGDB v4 test.
    TestIgdb {
        /// Twitch Client ID.
        client_id: String,
        /// Twitch Client Secret.
        client_secret: String,
    },
    /// Save IGDB credentials without testing (or clear them).
    SaveCredentials,
    /// Trigger manual batch scrape of `Option<usize>` system (`None` = all systems).
    ScrapeSystem(Option<usize>),
    /// Launch Android's folder picker for a root ROMs folder.
    PickRomRoot,
    /// Launch Android's folder picker for this system.
    PickFolder(usize),
    /// Toggle an already-installed core between Stable and Nightly channels.
    SwitchCoreChannel(String),
    /// Manually trigger a Chromium-style core update check.
    CheckCoreUpdates,
    /// File saved compatibility/bug report `idx` on GitHub and clear it from pending.
    FilePendingReport(usize),
    /// Open an external URL (GitHub issue, emuforge/harness docs) in the player's browser.
    OpenUrl(String),
    /// Restore general frontend settings to defaults and apply live.
    RestoreGeneralDefaults,
    /// Restore all gamepad ports and hotkeys to defaults and apply live.
    RestoreGamepadDefaults,
    /// Restart the frontend application to apply settings that require a restart.
    RestartApp,
}

/// Clickable sub-part of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Main row body.
    Row,
    /// Remove button on a folder row.
    Remove,
    /// Move region up.
    Up,
    /// Move region down.
    Down,
}

/// Live app context passed into Settings.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// App data folder.
    pub data: PathBuf,
    /// Android mode flag.
    pub android: bool,
    /// Whether the window is currently fullscreen (hides CSD window buttons).
    pub is_fullscreen: bool,
    /// Whether the window is currently maximized (for the CSD maximize/restore icon).
    pub is_maximized: bool,
    /// Game count per configured folder path.
    pub counts: Vec<(PathBuf, usize)>,
    /// Precomputed `(place, display_name, summary)` for each configured root ROM folder.
    pub rom_root_summaries: Vec<(Place, String, String)>,
    /// Precomputed `(place, display_name)` for explicit per-system folders (avoids per-frame JNI).
    pub place_names: Vec<(Place, String)>,
    /// Precomputed total game count per system index in [`SYSTEMS`].
    pub system_counts: Vec<usize>,
    /// Systems that currently have at least one game in the library.
    pub owned_systems: Vec<usize>,
    /// REG-Vault requests made today (UTC).
    pub regvault_today: u32,
    /// REG-Vault daily ceiling (1,000).
    pub regvault_limit: u32,
    /// Snapshot of automatic dynamic core downloads & installed versions.
    pub core_snapshot: crate::cores::UpdateSnapshot,
    /// Saved compatibility/bug reports waiting to be filed on GitHub.
    pub pending_reports: Vec<crate::report::PendingReport>,
    /// Names of changed frontend settings that require restarting the app to take full effect.
    pub restart_required: Vec<String>,
}

/// **The settings screen state.**
#[derive(Clone, Debug)]
pub struct Setup {
    /// Active page (`Main` two-pane, or sub-page).
    pub page: Page,
    /// Active sidebar category when on `Page::Main`.
    pub category: Category,
    /// Whether keyboard/gamepad focus is currently inside the left sidebar (`Left` enters sidebar,
    /// `Right` enters content; settings always change on `A`/Enter/Click).
    pub sidebar_focus: bool,
    /// Selected row index on row-based pages.
    pub chosen: usize,
    /// Active confirmation dialog, if any.
    pub confirm: Option<Confirm>,
    /// Status message displayed at the bottom.
    pub said: Option<String>,
    /// App facts (folder counts, REG-Vault daily quota).
    pub facts: Facts,
    /// Editable IGDB Client ID buffer.
    pub igdb_client_id: String,
    /// Editable IGDB Client Secret buffer.
    pub igdb_client_secret: String,
    /// Whether the IGDB secret field is currently revealed in plaintext.
    pub show_secret: bool,
    /// Currently focused IGDB input box, if typing.
    pub igdb_focus: Option<IgdbField>,
    /// Status of the latest live IGDB connection test: `Some((ok, message))`.
    pub igdb_status: Option<(bool, String)>,
    /// Whether an IGDB test is currently in flight.
    pub igdb_testing: bool,
    /// Active tab in the Controllers view.
    pub controller_tab: ControllerTab,
    /// Dual-mode Controller & Hotkeys editor.
    pub controller_editor: ControllerEditor,
    /// Live connected physical gamepads from `forge-app::shell`.
    pub live_pads: Vec<PadSnapshot>,
    /// Active 50/50 sub-tab in mobile Settings -> Controllers (`Touch` vs `Gamepad`).
    pub mobile_ctrl_tab: MobileCtrlTab,
    /// Whether the player explicitly chose `mobile_ctrl_tab` in the current Controllers visit.
    pub mobile_ctrl_tab_pinned: bool,
    /// System index currently being edited in mobile Touch Controls setup.
    pub touch_system: usize,
    /// Loaded per-system touch layout (coordinate maps for portrait & landscape).
    pub touch_layout: TouchLayout,
    /// Orientation currently shown/edited in mobile Touch Controls setup.
    pub touch_orient: TouchOrientation,
    /// Selected touch control ID (for resize/drag feedback).
    pub touch_selected: Option<String>,
    /// Whether the user opened 1:1 fullscreen touch layout editing mode.
    pub touch_fullscreen: bool,
    /// Whether the Custom Theme color wheel editor is open inside Appearance.
    pub custom_theme_open: bool,
    /// Active UI color slot currently edited by the color wheel.
    pub custom_theme_slot: CustomSlot,
    /// Active HSV (`hue` in 0..360, `sat` in 0..=1, `val` in 0..=1) for the selected custom slot.
    pub custom_hsv: (f32, f32, f32),
    /// Per-core profiles & per-game custom settings UI state (`Category::CoreSettings`).
    pub core_settings: CoreSettingsUi,
    main_chosen: usize,
    holding: Option<String>,
}

fn count_text(count: usize) -> String {
    match count {
        0 => "no games".into(),
        1 => "1 game".into(),
        n => format!("{n} games"),
    }
}

/// Named presets available in the 4-port Controller GUI.
pub const PORT_PROFILES: [&str; 4] =
    ["Default", "4-Player Couch", "Arcade Stick", "Modern Dual-Stick"];

impl Setup {
    /// Opens Settings on the default category (`Library`), loading saved IGDB credentials.
    pub fn new(facts: Facts) -> Self {
        Self::with_mode(facts, ControlUiMode::Gui)
    }

    /// Opens Settings specifying initial controller UI mode (GUI for mouse, Gamepad for pad).
    pub fn with_mode(facts: Facts, mode: ControlUiMode) -> Self {
        let creds = Credentials::read(&facts.data);
        let igdb_status = if creds.has_igdb() {
            Some((true, "IGDB credentials saved (click Test Connection to verify)".into()))
        } else {
            None
        };
        let controller_editor = ControllerEditor::new(
            facts.data.clone(),
            facts.android,
            facts.owned_systems.clone(),
            mode,
        );
        let touch_system = facts.owned_systems.first().copied().unwrap_or(0);
        let touch_folder = SYSTEMS.get(touch_system).map_or("nes", |s| s.folder);
        let touch_layout = TouchLayout::read(&facts.data, touch_folder);
        Self {
            page: Page::Main,
            category: Category::Library,
            sidebar_focus: true,
            chosen: 1,
            confirm: None,
            said: None,
            facts,
            igdb_client_id: creds.igdb_client_id,
            igdb_client_secret: creds.igdb_client_secret,
            show_secret: false,
            igdb_focus: None,
            igdb_status,
            igdb_testing: false,
            controller_tab: ControllerTab::Port(0),
            controller_editor,
            live_pads: Vec::new(),
            mobile_ctrl_tab: MobileCtrlTab::Touch,
            mobile_ctrl_tab_pinned: false,
            touch_system,
            touch_layout,
            touch_orient: TouchOrientation::Portrait,
            touch_selected: None,
            touch_fullscreen: false,
            custom_theme_open: false,
            custom_theme_slot: CustomSlot::Accent,
            custom_hsv: rgb_to_hsv(CustomTheme::default().get(CustomSlot::Accent)),
            core_settings: CoreSettingsUi::default(),
            main_chosen: 1,
            holding: None,
        }
    }

    /// Opens the root ROM folder browser immediately (e.g. from the blank landing page CTA).
    pub fn open_browse_root(&mut self) {
        let browser = Browser::new(None, &[]);
        self.chosen = browser.chosen;
        self.sidebar_focus = false;
        self.page = Page::BrowseRoot(Box::new(browser));
    }

    /// Synchronizes [`Self::custom_hsv`] from the selected slot of `custom`.
    pub fn sync_custom_hsv(&mut self, custom: &CustomTheme) {
        self.custom_hsv = rgb_to_hsv(custom.get(self.custom_theme_slot));
    }

    /// Switches sidebar category cleanly.
    pub fn set_category(&mut self, cat: Category, settings: &Settings) {
        self.page = Page::Main;
        self.category = cat;
        self.igdb_focus = None;
        self.touch_fullscreen = false;
        self.custom_theme_open = false;
        self.confirm = None;
        self.said = None;
        self.controller_editor.capture = None;
        self.core_settings.prompt = None;
        if cat == Category::Controllers {
            self.mobile_ctrl_tab_pinned = false;
            if !self.live_pads.is_empty() {
                self.mobile_ctrl_tab = MobileCtrlTab::Gamepad;
            }
        }
        if cat == Category::CoreSettings {
            self.core_settings.page = CoreSettingsPage::CoreList;
            self.core_settings.selected = 0;
        }
        self.chosen = first_choosable(&self.rows(settings));
    }

    /// Switches which console's touch layout is being edited.
    pub fn set_touch_system(&mut self, sys_idx: usize) {
        let Some(sys) = SYSTEMS.get(sys_idx) else { return };
        self.touch_system = sys_idx;
        self.touch_layout = TouchLayout::read(&self.facts.data, sys.folder);
        self.touch_selected = None;
        self.said = None;
    }

    /// Switches between `Overlay` and `Bezel` touch modes and saves the coordinate map.
    pub fn set_touch_mode(&mut self, mode: TouchMode) {
        if self.touch_layout.mode != mode {
            self.touch_layout.mode = mode;
            self.save_touch_layout();
            self.said = None;
        }
    }

    /// Steps the Overlay opacity multiplier and saves the coordinate map.
    pub fn step_touch_opacity(&mut self, delta: f32) {
        let next = (self.touch_layout.opacity + delta).clamp(0.25, 0.95);
        self.touch_layout.opacity = (next * 20.0).round() / 20.0;
        self.save_touch_layout();
    }

    /// Steps the size scale of the currently selected touch control, screen, or bezel and saves.
    pub fn step_touch_selected_scale(&mut self, delta: f32) {
        let Some(sel) = self.touch_selected.clone() else {
            self.said = Some("Tap a button, screen, or bezel first to resize it".into());
            return;
        };
        if sel == "screen" {
            let mut sc = self.touch_layout.screen(self.touch_orient).unwrap_or(ScreenPlacement {
                x: 0.5,
                y: match self.touch_orient {
                    TouchOrientation::Portrait => 0.22,
                    TouchOrientation::Landscape => 0.5,
                },
                scale: 1.0,
            });
            let next = (sc.scale + delta * 0.5).clamp(0.25, 1.0);
            sc.scale = (next * 20.0).round() / 20.0;
            self.touch_layout.set_screen(self.touch_orient, Some(sc));
            self.save_touch_layout();
            return;
        }
        if sel == "bezel" {
            let default_r = default_bezel_ratio(&self.touch_layout.system, self.touch_orient);
            let cur = self.touch_layout.bezel_ratio(self.touch_orient).unwrap_or(default_r);
            let next = cur + delta * 0.25;
            self.touch_layout.set_bezel_ratio(self.touch_orient, Some(next));
            self.save_touch_layout();
            return;
        }
        if let Some(ctrl) =
            self.touch_layout.controls_mut(self.touch_orient).iter_mut().find(|c| c.id == sel)
        {
            let next = (ctrl.scale + delta).clamp(0.55, 1.75);
            ctrl.scale = (next * 20.0).round() / 20.0;
            self.save_touch_layout();
        }
    }

    /// Resets the current orientation's touch layout back to the real-controller default.
    pub fn reset_touch_orientation(&mut self) {
        self.touch_layout.reset_orientation(self.touch_orient);
        self.touch_selected = None;
        self.save_touch_layout();
        self.said = Some(format!(
            "Reset {} {} layout to default",
            SYSTEMS[self.touch_system].label,
            self.touch_orient.label()
        ));
    }

    /// Persists the active touch coordinate map: into the open Core Settings profile/game when
    /// editing a profile's Touch tab, or `<data_dir>/touch/<system>.txt` otherwise.
    pub fn save_touch_layout(&mut self) {
        if self.category == Category::CoreSettings
            && let CoreSettingsPage::Edit { emulator, target, .. } = &self.core_settings.page
        {
            let emulator = emulator.clone();
            let target = target.clone();
            let text = self.touch_layout.to_text();
            if let Some(data) = self.core_settings.store.target_data_mut(&target) {
                data.touch_layout = Some(text);
                let _ = self.core_settings.store.save(&self.facts.data, &emulator);
            }
            return;
        }
        let _ = self.touch_layout.write(&self.facts.data);
    }

    /// Resets the touch layout for the active Core Settings profile/game target back to inherited
    /// defaults.
    pub fn reset_profile_touch_layout(&mut self) {
        let CoreSettingsPage::Edit { emulator, system_idx, target, .. } = &self.core_settings.page
        else {
            self.reset_touch_orientation();
            return;
        };
        let emulator = emulator.clone();
        let sys_idx = *system_idx;
        let target = target.clone();
        if let Some(data) = self.core_settings.store.target_data_mut(&target) {
            data.touch_layout = None;
        }
        if let ProfileTarget::Game { game_id, .. } = &target {
            self.core_settings.store.prune_game_if_default(game_id);
        }
        let _ = self.core_settings.store.save(&self.facts.data, &emulator);
        let resolved = self.core_settings.store.resolve_for_target(&target);
        let folder = SYSTEMS.get(sys_idx).map_or("nes", |s| s.folder);
        self.touch_layout =
            core_settings::resolve_launch_touch(&resolved, &self.facts.data, folder);
        self.touch_selected = None;
        self.said = Some("Reset touch layout to profile/console default".into());
    }

    /// Opens the Core Hub (Profiles + Customized Games) for `emulator`.
    pub fn open_core_hub(&mut self, emulator: &str, display_name: &str, system_idx: usize) {
        self.core_settings.store = CoreProfileStore::load(&self.facts.data, emulator);
        self.core_settings.page = CoreSettingsPage::CoreHub {
            emulator: emulator.to_owned(),
            display_name: display_name.to_owned(),
            system_idx,
        };
        self.core_settings.prompt = None;
        self.core_settings.selected = 0;
        self.controller_editor.cancel_capture(None);
        self.touch_fullscreen = false;
        self.sidebar_focus = false;
        self.said = None;
    }

    /// Opens the 7-tab Profile / Game Editor (`Video`..`Touch`) for `target`.
    pub fn open_profile_editor(
        &mut self,
        emulator: &str,
        display_name: &str,
        system_idx: usize,
        target: ProfileTarget,
        tab: ProfileEditorTab,
    ) {
        self.core_settings.store = CoreProfileStore::load(&self.facts.data, emulator);
        let resolved = self.core_settings.store.resolve_for_target(&target);
        let core_dir = core_settings::core_data_dir(&self.facts.data, self.facts.android, emulator);
        let ctrl_text = core_settings::resolve_launch_controls(&resolved, Some(&core_dir));
        if let Some(found) = crate::cores::loaded(emulator)
            && let Ok(core) = found.core()
        {
            self.controller_editor = ControllerEditor::for_profile(
                self.facts.data.clone(),
                self.facts.android,
                system_idx,
                core.emulator.name,
                core.emulator.buttons,
                ctrl_text.as_deref(),
                self.controller_editor.mode,
            );
        }
        let folder = SYSTEMS.get(system_idx).map_or("nes", |s| s.folder);
        self.touch_system = system_idx;
        self.touch_layout =
            core_settings::resolve_launch_touch(&resolved, &self.facts.data, folder);
        self.touch_selected = None;
        self.touch_fullscreen = false;
        self.core_settings.page = CoreSettingsPage::Edit {
            emulator: emulator.to_owned(),
            display_name: display_name.to_owned(),
            system_idx,
            target,
            tab,
        };
        self.core_settings.prompt = None;
        self.core_settings.selected = 0;
        self.sidebar_focus = false;
        self.said = None;
    }

    /// Switches the active sub-tab inside the Core Settings Profile / Game Editor.
    pub fn set_profile_editor_tab(&mut self, tab: ProfileEditorTab) {
        if let CoreSettingsPage::Edit { tab: cur, .. } = &mut self.core_settings.page {
            *cur = tab;
            self.core_settings.selected = 0;
            self.controller_editor.cancel_capture(None);
            self.touch_fullscreen = false;
        }
    }

    /// Navigates one level up inside `Category::CoreSettings`. Returns `true` if handled.
    pub fn back_core_settings(&mut self) -> bool {
        if self.touch_fullscreen {
            self.touch_fullscreen = false;
            return true;
        }
        if self.core_settings.prompt.is_some() {
            self.core_settings.prompt = None;
            return true;
        }
        match self.core_settings.page.clone() {
            CoreSettingsPage::Edit { emulator, display_name, system_idx, .. } => {
                self.open_core_hub(&emulator, &display_name, system_idx);
                true
            }
            CoreSettingsPage::CoreHub { .. } => {
                self.core_settings.page = CoreSettingsPage::CoreList;
                self.core_settings.selected = 0;
                true
            }
            CoreSettingsPage::CoreList => false,
        }
    }

    /// Steps one setting inside the active Core Settings Profile / Game Editor and persists it.
    pub fn step_profile_setting(&mut self, setting_name: &str, up: bool) {
        let CoreSettingsPage::Edit { emulator, target, .. } = self.core_settings.page.clone()
        else {
            return;
        };
        let Some(found) = crate::cores::loaded(&emulator) else { return };
        let Ok(core) = found.core() else { return };
        let core_dir =
            core_settings::core_data_dir(&self.facts.data, self.facts.android, &emulator);
        let defs = core_settings::settings_for_emulator(core.emulator, Some(&core_dir));
        let Some(item) = defs.iter().find(|d| d.name == setting_name) else { return };
        let resolved = self.core_settings.store.resolve_for_target(&target);
        let cur = resolved
            .settings
            .get(setting_name)
            .and_then(|raw| item.values.parse(raw))
            .unwrap_or(item.default);
        let next = item.values.step(cur, up, true);
        let persisted = item.values.format_persisted(next);
        if let Some(data) = self.core_settings.store.target_data_mut(&target) {
            data.settings.insert(setting_name.to_owned(), persisted);
            let _ = self.core_settings.store.save(&self.facts.data, &emulator);
        }
    }

    /// Clears a single setting override from the active Core Settings profile/game target so it
    /// inherits from its base (`Default` or factory default).
    pub fn reset_profile_setting(&mut self, setting_name: &str) {
        let CoreSettingsPage::Edit { emulator, target, .. } = self.core_settings.page.clone()
        else {
            return;
        };
        if let Some(data) = self.core_settings.store.target_data_mut(&target) {
            data.settings.remove(setting_name);
        }
        if let ProfileTarget::Game { game_id, .. } = &target {
            self.core_settings.store.prune_game_if_default(game_id);
        }
        let _ = self.core_settings.store.save(&self.facts.data, &emulator);
    }

    /// Flushes any dirty controller bindings from `controller_editor` into the open Core Settings
    /// profile/game target.
    pub fn sync_profile_controls_if_dirty(&mut self) {
        if self.category != Category::CoreSettings || !self.controller_editor.take_controls_dirty()
        {
            return;
        }
        let CoreSettingsPage::Edit { emulator, target, .. } = self.core_settings.page.clone()
        else {
            return;
        };
        if let Some(text) = self.controller_editor.controls_text()
            && let Some(data) = self.core_settings.store.target_data_mut(&target)
        {
            data.controls = Some(text);
            let _ = self.core_settings.store.save(&self.facts.data, &emulator);
        }
    }

    /// Resets the open profile/game target's controller bindings back to inherited defaults.
    pub fn reset_profile_controls(&mut self) {
        let CoreSettingsPage::Edit { emulator, target, .. } = self.core_settings.page.clone()
        else {
            self.controller_editor.reset_console_defaults();
            return;
        };
        if let Some(data) = self.core_settings.store.target_data_mut(&target) {
            data.controls = None;
        }
        if let ProfileTarget::Game { game_id, .. } = &target {
            self.core_settings.store.prune_game_if_default(game_id);
        }
        let _ = self.core_settings.store.save(&self.facts.data, &emulator);
        let resolved = self.core_settings.store.resolve_for_target(&target);
        let core_dir =
            core_settings::core_data_dir(&self.facts.data, self.facts.android, &emulator);
        let ctrl_text = core_settings::resolve_launch_controls(&resolved, Some(&core_dir));
        self.controller_editor.apply_controls_text(ctrl_text.as_deref());
        self.controller_editor.note = Some("Controls reset to inherited defaults".into());
    }

    /// Cycles a game's assigned profile in `CoreHub` across `Default` and named profiles.
    pub fn cycle_game_profile(&mut self, game_id: &str, title: &str, by: isize) {
        let CoreSettingsPage::CoreHub { emulator, .. } = self.core_settings.page.clone() else {
            return;
        };
        let mut choices: Vec<Option<String>> = vec![None];
        for name in self.core_settings.store.profile_names() {
            choices.push(Some(name));
        }
        if choices.len() <= 1 {
            self.said = Some("Create a named profile first to switch games onto it".into());
            return;
        }
        let current = self
            .core_settings
            .store
            .games
            .get(game_id)
            .and_then(|e| if e.custom.is_empty() { e.profile.clone() } else { None });
        let idx = choices.iter().position(|c| *c == current).unwrap_or(0) as isize;
        let next = &choices[(idx + by).rem_euclid(choices.len() as isize) as usize];
        self.core_settings.store.assign_game_profile(game_id, title, next.as_deref());
        let _ = self.core_settings.store.save(&self.facts.data, &emulator);
        let label = next.as_deref().unwrap_or(core_settings::DEFAULT_PROFILE);
        self.said = Some(format!("Assigned \"{title}\" to profile {label}"));
    }

    /// Opens the inline custom profile name prompt.
    pub fn start_profile_name_prompt(&mut self, kind: ProfileNamePromptKind, initial: &str) {
        self.core_settings.prompt =
            Some(ProfileNamePrompt { kind, text: initial.to_owned(), error: None });
        self.sidebar_focus = false;
    }

    /// Commits the open inline profile name prompt.
    pub fn commit_profile_name_prompt(&mut self) {
        let Some(prompt) = self.core_settings.prompt.clone() else { return };
        let (emulator, display_name, system_idx) = match &self.core_settings.page {
            CoreSettingsPage::CoreHub { emulator, display_name, system_idx }
            | CoreSettingsPage::Edit { emulator, display_name, system_idx, .. } => {
                (emulator.clone(), display_name.clone(), *system_idx)
            }
            CoreSettingsPage::CoreList => return,
        };
        let res = match &prompt.kind {
            ProfileNamePromptKind::Create => {
                self.core_settings.store.create_profile(&prompt.text, None)
            }
            ProfileNamePromptKind::Rename(old) => {
                self.core_settings.store.rename_profile(old, &prompt.text)
            }
            ProfileNamePromptKind::Duplicate(src) => {
                self.core_settings.store.duplicate_profile(src.as_deref(), &prompt.text)
            }
            ProfileNamePromptKind::PromoteGame { game_id, title } => {
                self.core_settings.store.promote_game_to_profile(game_id, title, &prompt.text)
            }
        };
        match res {
            Ok(name) => {
                let _ = self.core_settings.store.save(&self.facts.data, &emulator);
                self.core_settings.prompt = None;
                match prompt.kind {
                    ProfileNamePromptKind::Create | ProfileNamePromptKind::Duplicate(_) => {
                        self.open_profile_editor(
                            &emulator,
                            &display_name,
                            system_idx,
                            ProfileTarget::Named(name.clone()),
                            ProfileEditorTab::Video,
                        );
                        self.said = Some(format!("Created profile \"{name}\""));
                    }
                    ProfileNamePromptKind::Rename(_) => {
                        self.said = Some(format!("Renamed profile to \"{name}\""));
                    }
                    ProfileNamePromptKind::PromoteGame { title, .. } => {
                        self.said = Some(format!("Saved \"{title}\" as profile \"{name}\""));
                    }
                }
            }
            Err(err) => {
                if let Some(p) = &mut self.core_settings.prompt {
                    p.error = Some(err);
                }
            }
        }
    }

    /// Prompts to delete a custom named profile.
    pub fn ask_delete_core_profile(&mut self, emulator: String, name: String) {
        self.confirm = Some(Confirm {
            question: format!("Delete profile \"{name}\"?"),
            detail: "Games linked to this profile will fall back to the core's Default profile."
                .into(),
            no_label: "Keep",
            yes_label: "Delete",
            yes: false,
            action: ConfirmAction::DeleteCoreProfile { emulator, name },
        });
    }

    /// Prompts to reset a core's Default profile back to factory defaults.
    pub fn ask_reset_core_default(&mut self, emulator: String) {
        self.confirm = Some(Confirm {
            question: format!("Reset {emulator} Default profile?"),
            detail:
                "Clears core-wide settings, controller bindings, and touch overrides back to factory defaults."
                    .into(),
            no_label: "Cancel",
            yes_label: "Reset Default",
            yes: false,
            action: ConfirmAction::ResetCoreDefault { emulator },
        });
    }

    /// Prompts to clear a game's assigned profile / custom overrides back to Default.
    pub fn ask_clear_game_profile(&mut self, emulator: String, game_id: String, title: String) {
        self.confirm = Some(Confirm {
            question: format!("Clear custom settings for \"{title}\"?"),
            detail: "This game will revert to the core's Default profile.".into(),
            no_label: "Keep",
            yes_label: "Clear",
            yes: false,
            action: ConfirmAction::ClearGameProfile { emulator, game_id, title },
        });
    }

    /// Handles a click/tap action inside the Global `Core Settings` view.
    pub fn apply_core_settings_hit(&mut self, hit: CoreSettingsHit) -> Effect {
        self.sidebar_focus = false;
        self.said = None;
        match hit {
            CoreSettingsHit::OpenCore(idx) => {
                let cores = core_settings::available_cores();
                if let Some((emu, name, sys_idx, _)) = cores.get(idx) {
                    self.open_core_hub(emu, name, *sys_idx);
                }
            }
            CoreSettingsHit::Back => {
                self.back_core_settings();
            }
            CoreSettingsHit::EditDefault => {
                if let CoreSettingsPage::CoreHub { emulator, display_name, system_idx } =
                    self.core_settings.page.clone()
                {
                    self.open_profile_editor(
                        &emulator,
                        &display_name,
                        system_idx,
                        ProfileTarget::Default,
                        ProfileEditorTab::Video,
                    );
                }
            }
            CoreSettingsHit::ResetDefault => {
                if let CoreSettingsPage::CoreHub { emulator, .. } = self.core_settings.page.clone()
                {
                    self.ask_reset_core_default(emulator);
                }
            }
            CoreSettingsHit::NewProfile => {
                self.start_profile_name_prompt(ProfileNamePromptKind::Create, "");
            }
            CoreSettingsHit::EditProfile(idx) => {
                if let CoreSettingsPage::CoreHub { emulator, display_name, system_idx } =
                    self.core_settings.page.clone()
                    && let Some(name) = self.core_settings.store.profile_names().get(idx).cloned()
                {
                    self.open_profile_editor(
                        &emulator,
                        &display_name,
                        system_idx,
                        ProfileTarget::Named(name),
                        ProfileEditorTab::Video,
                    );
                }
            }
            CoreSettingsHit::RenameProfile(idx) => {
                if let Some(name) = self.core_settings.store.profile_names().get(idx).cloned() {
                    self.start_profile_name_prompt(
                        ProfileNamePromptKind::Rename(name.clone()),
                        &name,
                    );
                }
            }
            CoreSettingsHit::DuplicateProfile(opt_idx) => {
                let src =
                    opt_idx.and_then(|i| self.core_settings.store.profile_names().get(i).cloned());
                let seed = match &src {
                    Some(name) => format!("{name} Copy"),
                    None => "Custom Copy".into(),
                };
                self.start_profile_name_prompt(ProfileNamePromptKind::Duplicate(src), &seed);
            }
            CoreSettingsHit::DeleteProfile(idx) => {
                if let CoreSettingsPage::CoreHub { emulator, .. } = self.core_settings.page.clone()
                    && let Some(name) = self.core_settings.store.profile_names().get(idx).cloned()
                {
                    self.ask_delete_core_profile(emulator, name);
                }
            }
            CoreSettingsHit::CycleGameProfile(idx, by) => {
                let games: Vec<(String, String)> = self
                    .core_settings
                    .store
                    .games
                    .iter()
                    .map(|(k, v)| (k.clone(), v.title.clone()))
                    .collect();
                if let Some((gid, title)) = games.get(idx) {
                    let display = if title.is_empty() { gid.as_str() } else { title.as_str() };
                    self.cycle_game_profile(gid, display, by);
                }
            }
            CoreSettingsHit::EditGame(idx) => {
                if let CoreSettingsPage::CoreHub { emulator, display_name, system_idx } =
                    self.core_settings.page.clone()
                {
                    let games: Vec<(String, String)> = self
                        .core_settings
                        .store
                        .games
                        .iter()
                        .map(|(k, v)| (k.clone(), v.title.clone()))
                        .collect();
                    if let Some((gid, title)) = games.get(idx) {
                        self.open_profile_editor(
                            &emulator,
                            &display_name,
                            system_idx,
                            ProfileTarget::Game { game_id: gid.clone(), title: title.clone() },
                            ProfileEditorTab::Video,
                        );
                    }
                }
            }
            CoreSettingsHit::PromoteGame(idx) => {
                let games: Vec<(String, String)> = self
                    .core_settings
                    .store
                    .games
                    .iter()
                    .map(|(k, v)| (k.clone(), v.title.clone()))
                    .collect();
                if let Some((gid, title)) = games.get(idx) {
                    let display = if title.is_empty() { gid.clone() } else { title.clone() };
                    self.start_profile_name_prompt(
                        ProfileNamePromptKind::PromoteGame {
                            game_id: gid.clone(),
                            title: display.clone(),
                        },
                        &display,
                    );
                }
            }
            CoreSettingsHit::ClearGame(idx) => {
                if let CoreSettingsPage::CoreHub { emulator, .. } = self.core_settings.page.clone()
                {
                    let games: Vec<(String, String)> = self
                        .core_settings
                        .store
                        .games
                        .iter()
                        .map(|(k, v)| (k.clone(), v.title.clone()))
                        .collect();
                    if let Some((gid, title)) = games.get(idx) {
                        let display = if title.is_empty() { gid.clone() } else { title.clone() };
                        self.ask_clear_game_profile(emulator, gid.clone(), display);
                    }
                }
            }
            CoreSettingsHit::EditorTab(tab) => self.set_profile_editor_tab(tab),
            CoreSettingsHit::StepSetting(idx, up) => {
                if let CoreSettingsPage::Edit { emulator, tab, .. } =
                    self.core_settings.page.clone()
                    && let Some(cat) = tab.setting_category()
                    && let Some(found) = crate::cores::loaded(&emulator)
                    && let Ok(core) = found.core()
                {
                    let core_dir = core_settings::core_data_dir(
                        &self.facts.data,
                        self.facts.android,
                        &emulator,
                    );
                    let items: Vec<String> =
                        core_settings::settings_for_emulator(core.emulator, Some(&core_dir))
                            .into_iter()
                            .filter(|s| s.category == cat)
                            .map(|s| s.name)
                            .collect();
                    if let Some(name) = items.get(idx) {
                        self.core_settings.selected = idx;
                        self.step_profile_setting(name, up);
                    }
                }
            }
            CoreSettingsHit::ResetSetting(idx) => {
                if let CoreSettingsPage::Edit { emulator, tab, .. } =
                    self.core_settings.page.clone()
                    && let Some(cat) = tab.setting_category()
                    && let Some(found) = crate::cores::loaded(&emulator)
                    && let Ok(core) = found.core()
                {
                    let core_dir = core_settings::core_data_dir(
                        &self.facts.data,
                        self.facts.android,
                        &emulator,
                    );
                    let items: Vec<String> =
                        core_settings::settings_for_emulator(core.emulator, Some(&core_dir))
                            .into_iter()
                            .filter(|s| s.category == cat)
                            .map(|s| s.name)
                            .collect();
                    if let Some(name) = items.get(idx) {
                        self.core_settings.selected = idx;
                        self.reset_profile_setting(name);
                    }
                }
            }
            CoreSettingsHit::PromptSubmit(yes) => {
                if yes {
                    self.commit_profile_name_prompt();
                } else {
                    self.core_settings.prompt = None;
                }
            }
            CoreSettingsHit::PromptKey(ch) => {
                if ch == '\r' {
                    self.commit_profile_name_prompt();
                } else {
                    let mut buf = [0u8; 4];
                    self.text(ch.encode_utf8(&mut buf));
                }
            }
        }
        Effect::None
    }

    /// Steps rumble strength on physical port `idx` (0 to 100%).
    pub fn step_port_rumble_strength(
        &mut self,
        idx: usize,
        delta: i8,
        settings: &mut Settings,
    ) -> Effect {
        if let Some(port) = settings.ports.get_mut(idx) {
            let next = (i16::from(port.rumble_strength) + i16::from(delta)).clamp(0, 100) as u8;
            if next != port.rumble_strength {
                port.rumble_strength = next;
                return Effect::Ports;
            }
        }
        Effect::None
    }

    fn count(&self, root: Option<&Path>) -> usize {
        let Some(root) = root else { return 0 };
        self.facts.counts.iter().find(|(r, _)| r == root).map_or(0, |(_, c)| *c)
    }

    /// Page title shown in the top bar.
    pub fn title(&self) -> String {
        match &self.page {
            Page::Main if self.category == Category::Appearance && self.custom_theme_open => {
                "Custom Theme".into()
            }
            Page::Main => "Settings".into(),
            Page::BrowseRoot(_) => "Choose ROMs Root Folder".into(),
            Page::Folders(system) => format!("{}  -  Override Folders", SYSTEMS[*system].label),
            Page::Browse(system, _) => format!("Choose {} Folder", SYSTEMS[*system].label),
            Page::Regions => "Region Priority".into(),
        }
    }

    /// Subtitle shown below the header on sub-pages.
    pub fn about(&self) -> String {
        match &self.page {
            Page::Main => String::new(),
            Page::BrowseRoot(_) => {
                "Pick the folder containing your game subfolders. Each console is matched automatically."
                    .into()
            }
            Page::Folders(system) => format!("Extra game folders scanned for {}.", SYSTEMS[*system].name),
            Page::Browse(..) => String::new(),
            Page::Regions => {
                "Choose which region launches first when you have multiple copies of a game."
                    .into()
            }
        }
    }

    /// The folder browser, when active.
    pub fn browser(&self) -> Option<&Browser> {
        match &self.page {
            Page::BrowseRoot(browser) | Page::Browse(_, browser) => Some(browser),
            _ => None,
        }
    }

    /// Rows for the current page / row-based category.
    pub fn rows(&self, settings: &Settings) -> Vec<Row> {
        match &self.page {
            Page::Main => match self.category {
                Category::Library => self.library_rows(settings),
                Category::Metadata => self.metadata_rows(settings),
                Category::Appearance => self.appearance_rows(settings),
                Category::Controllers
                | Category::Cores
                | Category::CoreSettings
                | Category::About => Vec::new(),
            },
            Page::BrowseRoot(browser) => browser_rows_root(browser),
            Page::Folders(system) => self.folder_rows(*system, settings),
            Page::Browse(_, browser) => browser_rows(browser),
            Page::Regions => self.region_rows(settings),
        }
    }

    fn library_rows(&self, settings: &Settings) -> Vec<Row> {
        let mut rows = vec![Row::heading("GAME FOLDERS")];
        for place in &settings.rom_roots {
            let (label, summary) = self
                .facts
                .rom_root_summaries
                .iter()
                .find(|(p, _, _)| p == place)
                .map(|(_, l, s)| (l.clone(), s.clone()))
                .unwrap_or_else(|| (crate::places::name(place), "Game folder".into()));
            rows.push(
                Row::new(label, Kind::Folder, Act::RomRoot(place.clone()))
                    .icon(ui::FOLDER_OPEN)
                    .value(summary)
                    .detail("Console subfolders inside this folder are scanned automatically"),
            );
        }
        rows.push(
            Row::new("Add ROM Folder", Kind::Action, Act::AddRomRoot)
                .icon(ui::PLUS)
                .detail("Choose a folder containing your games"),
        );
        rows.push(
            Row::new("Rescan All Folders", Kind::Action, Act::LookAgain)
                .icon(ui::REFRESH)
                .detail("Check your game folders for added or removed files"),
        );
        rows.push(Row::heading("VERSION SELECTION"));
        let regions: Vec<String> =
            settings.regions.iter().take(4).map(|r| region_name(r)).collect();
        rows.push(
            Row::new("Region Priority", Kind::Opens, Act::Regions)
                .icon(ui::GLOBE)
                .value(regions.join(", "))
                .detail("Pick which region launches first when you have multiple copies"),
        );
        rows.push(
            Row::new(
                "Limit Search to Active Tab",
                Kind::Switch(settings.search_limit_to_tab),
                Act::SearchLimit,
            )
            .icon(ui::SEARCH)
            .detail("Off searches every system at once; on limits search to the selected tab"),
        );
        rows.push(Row::heading("PER-SYSTEM FOLDERS"));
        for (at, system) in SYSTEMS.iter().enumerate() {
            let added = settings.folders_of(system.folder);
            let games = self.facts.system_counts.get(at).copied().unwrap_or(0);
            let summary = match added.len() {
                0 => count_text(games),
                1 => format!("1 folder  -  {}", count_text(games)),
                n => format!("{n} folders  -  {}", count_text(games)),
            };
            rows.push(
                Row::new(system.name, Kind::Opens, Act::System(at))
                    .icon(ui::FOLDER)
                    .value(summary)
                    .detail("Add or remove extra folders for this console"),
            );
        }
        rows
    }

    fn metadata_rows(&self, settings: &Settings) -> Vec<Row> {
        let mut rows = vec![
            Row::heading("METADATA SOURCE"),
            Row::new("Active Provider", Kind::Choice, Act::Provider)
                .icon(ui::DATABASE)
                .value(settings.provider.label())
                .detail(match settings.provider {
                    ProviderChoice::RegVault => {
                        "Free artwork and description lookup (up to 1,000 games per day)"
                    }
                    ProviderChoice::Igdb => {
                        "Uses your own Twitch Developer credentials for game artwork and info"
                    }
                }),
            Row::new("Allow Online Metadata", Kind::Switch(settings.online), Act::Online)
                .icon(ui::CLOUD_DOWN)
                .detail("Turn off to disable connecting to online artwork servers"),
            Row::heading("DOWNLOAD ARTWORK & DESCRIPTIONS"),
            Row::new("Scrape All Missing Metadata", Kind::Action, Act::ScrapeSystem(None))
                .icon(ui::CLOUD_DOWN)
                .value(settings.provider.label())
                .detail("Download missing box art and descriptions across your library"),
        ];
        for (at, system) in SYSTEMS.iter().enumerate() {
            rows.push(
                Row::new(
                    format!("Scrape {} (Missing Only)", system.label),
                    Kind::Action,
                    Act::ScrapeSystem(Some(at)),
                )
                .icon(ui::SPARKLE)
                .detail(format!("Download missing artwork and info for {}", system.name)),
            );
        }
        rows
    }

    fn appearance_rows(&self, settings: &Settings) -> Vec<Row> {
        let mode_label = match settings.theme.mode {
            Some(m) => m.label().to_owned(),
            None => "Auto (OS)".to_owned(),
        };
        let mut rows = vec![
            Row::heading("LAYOUT & THEME"),
            Row::new("Collection View", Kind::Choice, Act::View)
                .icon(settings.view.icon())
                .value(settings.view.label())
                .detail("Choose how your games are arranged on the home screen"),
            Row::new("Theme Mode", Kind::Choice, Act::Scheme)
                .icon(ui::PALETTE)
                .value(mode_label)
                .detail("Choose Dark, Light, or Custom (hard override)"),
            Row::new(
                "Use Emulator Theme When Selected",
                Kind::Switch(settings.theme.dynamic_emulator),
                Act::DynamicTheme,
            )
            .icon(ui::SPARKLE)
            .detail("Change the theme live when selecting different systems on Home"),
        ];
        if !self.facts.android {
            rows.push(Row::heading("WINDOW"));
            rows.push(
                Row::new("Fullscreen", Kind::Switch(settings.fullscreen), Act::Fullscreen)
                    .icon(ui::MONITOR)
                    .detail("Fill your entire screen (F11 or Alt+Enter also toggles)"),
            );
        }
        rows
    }

    fn folder_rows(&self, system: usize, settings: &Settings) -> Vec<Row> {
        let mut rows = Vec::new();
        for place in settings.folders_of(SYSTEMS[system].folder) {
            let root = crate::places::root(place);
            let label = self
                .facts
                .place_names
                .iter()
                .find(|(p, _)| p == place)
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| crate::places::name(place));
            rows.push(
                Row::new(label, Kind::Folder, Act::Folder(place.clone()))
                    .icon(ui::FOLDER_OPEN)
                    .value(count_text(self.count(root.as_deref())))
                    .detail("Press X or click Remove to unlink this folder (files stay on disk)"),
            );
        }
        let own = self.facts.data.join("games").join(SYSTEMS[system].folder);
        rows.push(
            Row::new(own.display().to_string(), Kind::Fixed, Act::None)
                .icon(ui::FOLDER)
                .value(format!("{}  (built-in)", count_text(self.count(Some(&own)))))
                .detail("Built-in system folder (always scanned)"),
        );
        rows.push(
            Row::new("Add Folder", Kind::Action, Act::AddFolder)
                .icon(ui::PLUS)
                .detail("Pick another folder containing ROMs for this console"),
        );
        rows.push(
            Row::new("Rescan Folders", Kind::Action, Act::LookAgain)
                .icon(ui::REFRESH)
                .detail("Scan these folders now"),
        );
        rows
    }

    fn region_rows(&self, settings: &Settings) -> Vec<Row> {
        settings
            .all_regions()
            .into_iter()
            .enumerate()
            .map(|(at, region)| {
                let held = self.holding.as_deref() == Some(region.as_str());
                Row::new(region_name(&region), Kind::Region(at + 1, held), Act::Region(region))
                    .icon(ui::GLOBE)
                    .detail(if held {
                        "Use Up/Down to move, Enter or A to place"
                    } else {
                        "Press Enter or A to pick up and reorder"
                    })
            })
            .collect()
    }

    /// Currently highlighted row clamped to valid bounds.
    pub fn shown_chosen(&self) -> usize {
        self.chosen
    }

    /// Available device labels for the 4-port Controller GUI dropdown.
    pub fn available_devices(&self) -> Vec<String> {
        let mut list = vec!["Auto".to_owned(), "Keyboard".to_owned()];
        for (i, pad) in self.live_pads.iter().enumerate() {
            let label = format!("{} #{}", pad.name, i + 1);
            if !list.contains(&label) {
                list.push(label);
            }
        }
        list
    }

    /// Updates port `idx` connected state.
    pub fn toggle_port_connected(&mut self, idx: usize, settings: &mut Settings) -> Effect {
        if let Some(p) = settings.ports.get_mut(idx) {
            p.connected = !p.connected;
            return Effect::Ports;
        }
        Effect::None
    }

    /// Cycles physical device on port `idx`.
    pub fn cycle_port_device(&mut self, idx: usize, by: isize, settings: &mut Settings) -> Effect {
        let devices = self.available_devices();
        let Some(p) = settings.ports.get_mut(idx) else { return Effect::None };
        let cur = devices.iter().position(|d| d == &p.device).unwrap_or(0) as isize;
        p.device = devices[(cur + by).rem_euclid(devices.len() as isize) as usize].clone();
        Effect::Ports
    }

    /// Cycles profile label on port `idx`.
    pub fn cycle_port_profile(&mut self, idx: usize, by: isize, settings: &mut Settings) -> Effect {
        let Some(p) = settings.ports.get_mut(idx) else { return Effect::None };
        let cur = PORT_PROFILES.iter().position(|&n| n == p.profile).unwrap_or(0) as isize;
        p.profile =
            PORT_PROFILES[(cur + by).rem_euclid(PORT_PROFILES.len() as isize) as usize].into();
        Effect::Ports
    }

    /// Adjusts stick deadzone percentage on port `idx`.
    pub fn step_port_deadzone(&mut self, idx: usize, by: i8, settings: &mut Settings) -> Effect {
        let Some(p) = settings.ports.get_mut(idx) else { return Effect::None };
        let next = (p.deadzone as i16 + i16::from(by)).clamp(5, 45) as u8;
        if next != p.deadzone {
            p.deadzone = next;
            return Effect::Ports;
        }
        Effect::None
    }

    /// Toggles rumble on port `idx`.
    pub fn toggle_port_rumble(&mut self, idx: usize, settings: &mut Settings) -> Effect {
        let Some(p) = settings.ports.get_mut(idx) else { return Effect::None };
        p.rumble = !p.rumble;
        Effect::Ports
    }

    /// Adjusts rumble strength percentage on port `idx`.
    pub fn step_port_rumble(&mut self, idx: usize, by: i8, settings: &mut Settings) -> Effect {
        let Some(p) = settings.ports.get_mut(idx) else { return Effect::None };
        let next = (p.rumble_strength as i16 + i16::from(by)).clamp(0, 100) as u8;
        if next != p.rumble_strength {
            p.rumble_strength = next;
            return Effect::Ports;
        }
        Effect::None
    }

    /// Resets port `idx` back to defaults.
    pub fn reset_port(&mut self, idx: usize, settings: &mut Settings) -> Effect {
        if idx < settings.ports.len() {
            settings.ports[idx] = PortConfig::for_port(idx);
            self.said = Some(format!("Player {} reset to defaults", idx + 1));
            return Effect::Ports;
        }
        Effect::None
    }

    /// Replaces an IGDB field cleanly with clipboard text.
    pub fn paste_igdb(&mut self, field: IgdbField, clip: &str) {
        let clean: String = clip.chars().filter(|c| !c.is_whitespace()).take(80).collect();
        match field {
            IgdbField::ClientId => self.igdb_client_id = clean,
            IgdbField::ClientSecret => self.igdb_client_secret = clean,
        }
        self.igdb_focus = Some(field);
    }

    /// Triggers live IGDB credential test using the typed Client ID and Client Secret.
    pub fn trigger_igdb_test(&mut self) -> Effect {
        self.igdb_focus = None;
        self.igdb_testing = true;
        self.igdb_status = Some((true, "Contacting Twitch OAuth2 and IGDB v4...".into()));
        Effect::TestIgdb {
            client_id: self.igdb_client_id.trim().to_owned(),
            client_secret: self.igdb_client_secret.trim().to_owned(),
        }
    }

    /// Applies the outcome of a live IGDB test.
    pub fn apply_igdb_test(&mut self, res: Result<String, String>) {
        self.igdb_testing = false;
        match res {
            Ok(msg) => {
                self.igdb_status = Some((true, msg.clone()));
                self.said = Some(msg);
            }
            Err(err) => {
                self.igdb_status = Some((false, err.clone()));
                self.said = Some(err);
            }
        }
    }

    /// Whether raw keyboard/gamepad capture is active (rebinding a button or hotkey).
    pub fn capturing_input(&self) -> bool {
        let in_controls = self.category == Category::Controllers
            || (self.category == Category::CoreSettings
                && matches!(
                    self.core_settings.page,
                    CoreSettingsPage::Edit { tab: ProfileEditorTab::Controls, .. }
                ));
        in_controls && self.controller_editor.capture.is_some()
    }

    /// Delivers a captured raw keyboard key name.
    pub fn captured_key(&mut self, key_name: &str) {
        self.controller_editor.handle_captured_key(key_name);
        self.sync_profile_controls_if_dirty();
    }

    /// Delivers a captured raw gamepad input name.
    pub fn captured_pad(&mut self, pad_name: &str) {
        self.controller_editor.handle_captured_pad(pad_name);
        self.sync_profile_controls_if_dirty();
    }

    /// Ticks deliberate analog stick / trigger capture against the live gamepad snapshots.
    /// Returns `true` when the UI needs to repaint (binding committed or hold bar animating).
    pub fn tick_pad_capture(&mut self, now: std::time::Instant) -> bool {
        if !self.capturing_input() {
            return false;
        }
        let port_idx = match self.controller_tab {
            ControllerTab::Port(p) => p,
            ControllerTab::Hotkeys => 0,
        };
        let changed = self.controller_editor.poll_analog_capture(&self.live_pads, port_idx, now);
        self.sync_profile_controls_if_dirty();
        changed
    }

    /// Handles a click inside the dual-mode Controllers & Hotkeys screen.
    pub fn apply_ctrl_hit(
        &mut self,
        hit: CtrlHit,
        right_click: bool,
        settings: &mut Settings,
    ) -> Effect {
        self.sidebar_focus = false;
        match hit {
            CtrlHit::Tab(tab) => {
                self.controller_tab = tab;
                self.controller_editor.cancel_capture(None);
                Effect::None
            }
            CtrlHit::Mode(mode) => {
                self.controller_editor.mode = mode;
                Effect::None
            }
            CtrlHit::StartWizard => {
                self.controller_editor.start_wizard();
                Effect::None
            }
            CtrlHit::CancelCapture => {
                self.controller_editor.cancel_capture(Some("Cancelled"));
                Effect::None
            }
            CtrlHit::Scope(sc) => {
                self.controller_editor.set_scope(sc);
                Effect::None
            }
            CtrlHit::ToggleAllSystems => {
                self.controller_editor.show_all_systems = !self.controller_editor.show_all_systems;
                Effect::None
            }
            CtrlHit::Hotspot(idx) => {
                if right_click {
                    self.controller_editor.reset_single(idx);
                    self.sync_profile_controls_if_dirty();
                } else {
                    self.controller_editor.start_bind(idx);
                }
                Effect::None
            }
            CtrlHit::PortConnected(idx) => self.toggle_port_connected(idx, settings),
            CtrlHit::PortDevice(idx, by) => self.cycle_port_device(idx, by, settings),
            CtrlHit::PortDeadzone(idx, delta) => self.step_port_deadzone(idx, delta, settings),
            CtrlHit::PortRumble(idx) => self.toggle_port_rumble(idx, settings),
            CtrlHit::PortRumbleStrength(idx, delta) => {
                self.step_port_rumble_strength(idx, delta, settings)
            }
            CtrlHit::OpenCoreSettings => {
                self.set_category(Category::CoreSettings, settings);
                self.sidebar_focus = false;
                Effect::None
            }
            CtrlHit::Tuning(which, delta) => {
                if self.controller_editor.step_tuning(which, delta) {
                    self.sync_profile_controls_if_dirty();
                    return Effect::None;
                }
                if which == 0 {
                    let port_idx = match self.controller_tab {
                        ControllerTab::Port(p) => p,
                        ControllerTab::Hotkeys => 0,
                    };
                    return self.step_port_deadzone(port_idx, delta, settings);
                }
                Effect::None
            }
            CtrlHit::ResetDefaults => {
                if self.category == Category::CoreSettings {
                    self.reset_profile_controls();
                    return Effect::None;
                }
                let port_idx = match self.controller_tab {
                    ControllerTab::Port(p) => p,
                    ControllerTab::Hotkeys => 0,
                };
                self.reset_port(port_idx, settings)
            }
            CtrlHit::RestoreAllGamepadDefaults => {
                self.ask_restore_gamepad_defaults();
                Effect::None
            }
            CtrlHit::HotkeyMeta(row, _dir) => {
                self.controller_editor.activate_hotkey_row(row);
                Effect::None
            }
            CtrlHit::CaptureHotkeyEnable => {
                self.controller_editor.capture = Some(Capture::HotkeyEnable);
                self.controller_editor.analog.arm_next();
                self.controller_editor.note =
                    Some("Press a gamepad button to set as Hotkey Enable (Esc cancels)".into());
                Effect::None
            }
            CtrlHit::CaptureHotkeyPad(act) => {
                if right_click {
                    self.controller_editor.hotkeys.set_pad(act, forge_app::hotkeys::PadInput::None);
                    self.controller_editor.save_hotkeys();
                    self.controller_editor.note =
                        Some(format!("Cleared gamepad hotkey for {}", act.label()));
                } else {
                    self.controller_editor.capture = Some(Capture::HotkeyPad(act));
                    self.controller_editor.analog.arm_next();
                    self.controller_editor.note = Some(format!(
                        "Press a gamepad button for {} (paired with Hotkey Enable; Esc cancels)",
                        act.label()
                    ));
                }
                Effect::None
            }
            CtrlHit::CaptureHotkeyKey(act) => {
                if right_click {
                    self.controller_editor.hotkeys.set_key(act, "");
                    self.controller_editor.save_hotkeys();
                    self.controller_editor.note =
                        Some(format!("Cleared keyboard hotkey for {}", act.label()));
                } else {
                    self.controller_editor.capture = Some(Capture::HotkeyKey(act));
                    self.controller_editor.note =
                        Some(format!("Press a keyboard key for {} (Esc cancels)", act.label()));
                }
                Effect::None
            }
            CtrlHit::ResetHotkeys => {
                self.controller_editor.hotkeys = forge_app::hotkeys::Hotkeys::default();
                self.controller_editor.save_hotkeys();
                self.controller_editor.note = Some("Hotkeys & combos reset to defaults".into());
                Effect::None
            }
        }
    }

    /// Whether keyboard text input should be routed to `text()`.
    pub fn typing(&self) -> bool {
        if self.confirm.is_some() || self.capturing_input() {
            return false;
        }
        self.core_settings.prompt.is_some()
            || self.igdb_focus.is_some()
            || matches!(self.page, Page::Browse(..) | Page::BrowseRoot(..))
    }

    /// Handles typed or pasted text in profile name prompts, IGDB fields, or the folder browser.
    pub fn text(&mut self, typed: &str) {
        if let Some(prompt) = &mut self.core_settings.prompt {
            prompt.error = None;
            if typed == "\x15" {
                prompt.text.clear();
                return;
            }
            if typed == "\x08" {
                prompt.text.pop();
                return;
            }
            for ch in typed.chars() {
                if !ch.is_control() && prompt.text.chars().count() < MAX_PROFILE_NAME_LEN {
                    prompt.text.push(ch);
                }
            }
            return;
        }
        if typed == "\x15" {
            if let Some(field) = self.igdb_focus {
                match field {
                    IgdbField::ClientId => self.igdb_client_id.clear(),
                    IgdbField::ClientSecret => self.igdb_client_secret.clear(),
                }
                return;
            }
            return;
        }
        if typed == "\x08" {
            if let Some(field) = self.igdb_focus {
                match field {
                    IgdbField::ClientId => drop(self.igdb_client_id.pop()),
                    IgdbField::ClientSecret => drop(self.igdb_client_secret.pop()),
                }
                return;
            }
            if let Page::Browse(_, browser) | Page::BrowseRoot(browser) = &mut self.page {
                browser.delete();
                self.chosen = browser.chosen;
            }
            return;
        }
        if let Some(field) = self.igdb_focus {
            let buf = match field {
                IgdbField::ClientId => &mut self.igdb_client_id,
                IgdbField::ClientSecret => &mut self.igdb_client_secret,
            };
            for ch in typed.chars() {
                if !ch.is_whitespace() && buf.chars().count() < 80 {
                    buf.push(ch);
                }
            }
            return;
        }
        if let Page::Browse(_, browser) | Page::BrowseRoot(browser) = &mut self.page {
            browser.type_text(typed);
            self.chosen = browser.chosen;
        }
    }

    /// Handles a button press.
    pub fn press(&mut self, button: Button, settings: &mut Settings) -> Effect {
        self.said = None;
        if let Some(confirm) = &mut self.confirm {
            return match button {
                Button::Left | Button::Right => {
                    confirm.yes = !confirm.yes;
                    Effect::None
                }
                Button::South => {
                    let yes = confirm.yes;
                    self.answer(yes, settings)
                }
                Button::East | Button::Start => self.answer(false, settings),
                _ => Effect::None,
            };
        }

        // Typing inside inline Core Profile name prompt
        if self.core_settings.prompt.is_some() {
            match button {
                Button::East => {
                    self.core_settings.prompt = None;
                }
                Button::South | Button::Start => {
                    self.commit_profile_name_prompt();
                }
                _ => {}
            }
            return Effect::None;
        }

        // Typing inside IGDB credential inputs
        if let Some(field) = self.igdb_focus {
            match button {
                Button::East => {
                    self.igdb_focus = None;
                }
                Button::Select | Button::Down => {
                    self.igdb_focus = Some(match field {
                        IgdbField::ClientId => IgdbField::ClientSecret,
                        IgdbField::ClientSecret => IgdbField::ClientId,
                    });
                }
                Button::South => return self.trigger_igdb_test(),
                _ => {}
            }
            return Effect::None;
        }

        match &mut self.page {
            Page::BrowseRoot(_) => self.press_browser_root(button, settings),
            Page::Browse(_, _) => self.press_browser(button, settings),
            Page::Regions => self.press_regions(button, settings),
            Page::Folders(sys) => {
                let sys = *sys;
                self.press_folders(sys, button, settings)
            }
            Page::Main => {
                match button {
                    Button::Start => return Effect::Close,
                    Button::East => {
                        if self.category == Category::Appearance && self.custom_theme_open {
                            self.custom_theme_open = false;
                            return Effect::None;
                        }
                        if self.category == Category::CoreSettings && self.back_core_settings() {
                            return Effect::None;
                        }
                        if !self.sidebar_focus {
                            self.sidebar_focus = true;
                            return Effect::None;
                        }
                        return Effect::Close;
                    }
                    Button::L1 if self.sidebar_focus || self.category != Category::Controllers => {
                        let next = self.category.step(-1);
                        self.set_category(next, settings);
                        return Effect::None;
                    }
                    Button::R1 if self.sidebar_focus || self.category != Category::Controllers => {
                        let next = self.category.step(1);
                        self.set_category(next, settings);
                        return Effect::None;
                    }
                    _ => {}
                }
                // Strict Left/Right sidebar focus model:
                // - In sidebar: Up/Down wraps categories (Pac-Man), Right/South enters right pane.
                // - In content: Left ALWAYS returns to sidebar; South (A/Enter) changes settings.
                if self.sidebar_focus {
                    match button {
                        Button::Up => {
                            let next = self.category.step(-1);
                            self.set_category(next, settings);
                        }
                        Button::Down => {
                            let next = self.category.step(1);
                            self.set_category(next, settings);
                        }
                        Button::Right | Button::South => {
                            self.sidebar_focus = false;
                        }
                        _ => {}
                    }
                    return Effect::None;
                }
                if self.category == Category::Controllers {
                    return self.press_controllers(button, settings);
                }
                if self.category == Category::CoreSettings {
                    return self.press_core_settings(button);
                }
                let rows = self.rows(settings);
                if rows.is_empty() {
                    if button == Button::Left {
                        self.sidebar_focus = true;
                    }
                    return Effect::None;
                }
                self.chosen = self.chosen.min(rows.len() - 1);
                match button {
                    Button::Up => {
                        self.move_chosen(&rows, -1);
                        Effect::None
                    }
                    Button::Down => {
                        self.move_chosen(&rows, 1);
                        Effect::None
                    }
                    Button::Left => {
                        self.sidebar_focus = true;
                        Effect::None
                    }
                    Button::South => self.activate(&rows[self.chosen].act.clone(), 0, settings),
                    Button::West => {
                        if let Row { act: Act::RomRoot(place), .. } = &rows[self.chosen] {
                            self.ask_remove_root(place.clone());
                        }
                        Effect::None
                    }
                    _ => Effect::None,
                }
            }
        }
    }

    fn press_controllers(&mut self, button: Button, settings: &mut Settings) -> Effect {
        if self.facts.android {
            if self.touch_fullscreen {
                if matches!(button, Button::East | Button::Start) {
                    self.touch_fullscreen = false;
                }
                return Effect::None;
            }
            if matches!(button, Button::L2 | Button::R2) && !self.live_pads.is_empty() {
                self.mobile_ctrl_tab = match self.mobile_ctrl_tab {
                    MobileCtrlTab::Touch => MobileCtrlTab::Gamepad,
                    MobileCtrlTab::Gamepad => MobileCtrlTab::Touch,
                };
                self.mobile_ctrl_tab_pinned = true;
                return Effect::None;
            }
            if self.mobile_ctrl_tab == MobileCtrlTab::Gamepad && !self.live_pads.is_empty() {
                let n = self.controller_editor.spec().hotspots.len().max(1);
                match button {
                    Button::Up => {
                        self.controller_editor.focused =
                            (self.controller_editor.focused + n - 1) % n;
                    }
                    Button::Down => {
                        self.controller_editor.focused = (self.controller_editor.focused + 1) % n;
                    }
                    Button::South => {
                        let idx = self.controller_editor.focused.min(n - 1);
                        self.controller_editor.start_bind(idx);
                    }
                    Button::West => {
                        let idx = self.controller_editor.focused.min(n - 1);
                        self.controller_editor.reset_single(idx);
                    }
                    Button::North => self.controller_editor.start_wizard(),
                    Button::L1 => self.controller_editor.step_scope(-1),
                    Button::R1 => self.controller_editor.step_scope(1),
                    Button::Left => self.sidebar_focus = true,
                    _ => {}
                }
                return Effect::None;
            }
            match button {
                Button::L1 => {
                    let prev = (self.touch_system + SYSTEMS.len() - 1) % SYSTEMS.len();
                    self.set_touch_system(prev);
                }
                Button::R1 => {
                    let next = (self.touch_system + 1) % SYSTEMS.len();
                    self.set_touch_system(next);
                }
                Button::South => {
                    let next = match self.touch_layout.mode {
                        TouchMode::Overlay => TouchMode::Bezel,
                        TouchMode::Bezel => TouchMode::Overlay,
                    };
                    self.set_touch_mode(next);
                }
                Button::Left => self.sidebar_focus = true,
                _ => {}
            }
            return Effect::None;
        }
        match button {
            Button::L2 => {
                let cur =
                    ControllerTab::ALL.iter().position(|&t| t == self.controller_tab).unwrap_or(0)
                        as isize;
                self.controller_tab = ControllerTab::ALL[(cur - 1).rem_euclid(5) as usize];
                self.controller_editor.cancel_capture(None);
                return Effect::None;
            }
            Button::R2 => {
                let cur =
                    ControllerTab::ALL.iter().position(|&t| t == self.controller_tab).unwrap_or(0)
                        as isize;
                self.controller_tab = ControllerTab::ALL[(cur + 1).rem_euclid(5) as usize];
                self.controller_editor.cancel_capture(None);
                return Effect::None;
            }
            _ => {}
        }
        let is_hotkeys = self.controller_tab == ControllerTab::Hotkeys;
        if !is_hotkeys
            && let Some(which) = self.controller_editor.tuning_focus
            && matches!(button, Button::Left | Button::Right | Button::South)
        {
            let delta = if button == Button::Left { -5 } else { 5 };
            if self.controller_editor.step_tuning(which, delta) {
                return Effect::None;
            }
            if which == 0 {
                let port_idx = match self.controller_tab {
                    ControllerTab::Port(p) => p,
                    ControllerTab::Hotkeys => 0,
                };
                return self.step_port_deadzone(port_idx, delta, settings);
            }
            return Effect::None;
        }
        self.controller_editor.press_in_content(button, is_hotkeys);
        if button == Button::Left && !is_hotkeys {
            self.sidebar_focus = true;
        }
        Effect::None
    }

    fn press_core_settings(&mut self, button: Button) -> Effect {
        if self.touch_fullscreen {
            if matches!(button, Button::East | Button::Start) {
                self.touch_fullscreen = false;
            }
            return Effect::None;
        }
        match self.core_settings.page.clone() {
            CoreSettingsPage::CoreList => {
                let cores = core_settings::available_cores();
                if cores.is_empty() {
                    if button == Button::Left {
                        self.sidebar_focus = true;
                    }
                    return Effect::None;
                }
                let len = cores.len();
                self.core_settings.selected = self.core_settings.selected.min(len - 1);
                match button {
                    Button::Up => {
                        self.core_settings.selected = (self.core_settings.selected + len - 1) % len;
                    }
                    Button::Down => {
                        self.core_settings.selected = (self.core_settings.selected + 1) % len;
                    }
                    Button::Left => self.sidebar_focus = true,
                    Button::South | Button::Right => {
                        let (emu, name, sys_idx, _) = &cores[self.core_settings.selected];
                        self.open_core_hub(emu, name, *sys_idx);
                    }
                    _ => {}
                }
                Effect::None
            }
            CoreSettingsPage::CoreHub { emulator, display_name, system_idx } => {
                let profiles = self.core_settings.store.profile_names();
                let games: Vec<(String, String)> = self
                    .core_settings
                    .store
                    .games
                    .iter()
                    .map(|(k, v)| (k.clone(), v.title.clone()))
                    .collect();
                // Rows: 0 = Default, 1..=profiles.len() = named profiles, next = + New Profile,
                // then games
                let total = 2 + profiles.len() + games.len();
                self.core_settings.selected = self.core_settings.selected.min(total - 1);
                match button {
                    Button::Up => {
                        self.core_settings.selected =
                            (self.core_settings.selected + total - 1) % total;
                    }
                    Button::Down => {
                        self.core_settings.selected = (self.core_settings.selected + 1) % total;
                    }
                    Button::Left => {
                        self.back_core_settings();
                    }
                    Button::South => {
                        let sel = self.core_settings.selected;
                        if sel == 0 {
                            self.open_profile_editor(
                                &emulator,
                                &display_name,
                                system_idx,
                                ProfileTarget::Default,
                                ProfileEditorTab::Video,
                            );
                        } else if sel <= profiles.len() {
                            let name = profiles[sel - 1].clone();
                            self.open_profile_editor(
                                &emulator,
                                &display_name,
                                system_idx,
                                ProfileTarget::Named(name),
                                ProfileEditorTab::Video,
                            );
                        } else if sel == 1 + profiles.len() {
                            self.start_profile_name_prompt(ProfileNamePromptKind::Create, "");
                        } else {
                            let gi = sel - (2 + profiles.len());
                            if let Some((gid, title)) = games.get(gi) {
                                self.open_profile_editor(
                                    &emulator,
                                    &display_name,
                                    system_idx,
                                    ProfileTarget::Game {
                                        game_id: gid.clone(),
                                        title: title.clone(),
                                    },
                                    ProfileEditorTab::Video,
                                );
                            }
                        }
                    }
                    _ => {}
                }
                Effect::None
            }
            CoreSettingsPage::Edit { emulator, target, tab, .. } => {
                match button {
                    Button::L2 => {
                        self.set_profile_editor_tab(tab.step(-1));
                        return Effect::None;
                    }
                    Button::R2 => {
                        self.set_profile_editor_tab(tab.step(1));
                        return Effect::None;
                    }
                    _ => {}
                }
                if tab == ProfileEditorTab::Controls {
                    let exited = self.controller_editor.press_in_content(button, false);
                    self.sync_profile_controls_if_dirty();
                    if exited {
                        self.back_core_settings();
                    }
                    return Effect::None;
                }
                if tab == ProfileEditorTab::Touch {
                    match button {
                        Button::South => {
                            let next = match self.touch_layout.mode {
                                TouchMode::Overlay => TouchMode::Bezel,
                                TouchMode::Bezel => TouchMode::Overlay,
                            };
                            self.set_touch_mode(next);
                        }
                        Button::Left => {
                            self.back_core_settings();
                        }
                        _ => {}
                    }
                    return Effect::None;
                }
                let Some(cat) = tab.setting_category() else { return Effect::None };
                let Some(found) = crate::cores::loaded(&emulator) else { return Effect::None };
                let Ok(core) = found.core() else { return Effect::None };
                let core_dir =
                    core_settings::core_data_dir(&self.facts.data, self.facts.android, &emulator);
                let items: Vec<String> =
                    core_settings::settings_for_emulator(core.emulator, Some(&core_dir))
                        .into_iter()
                        .filter(|s| s.category == cat)
                        .map(|s| s.name)
                        .collect();
                if items.is_empty() {
                    if button == Button::Left {
                        self.back_core_settings();
                    }
                    return Effect::None;
                }
                let len = items.len();
                self.core_settings.selected = self.core_settings.selected.min(len - 1);
                let active_name = items[self.core_settings.selected].clone();
                match button {
                    Button::Up => {
                        self.core_settings.selected = (self.core_settings.selected + len - 1) % len;
                    }
                    Button::Down => {
                        self.core_settings.selected = (self.core_settings.selected + 1) % len;
                    }
                    Button::Left => self.step_profile_setting(&active_name, false),
                    Button::Right | Button::South => self.step_profile_setting(&active_name, true),
                    Button::West
                        if self
                            .core_settings
                            .store
                            .is_target_setting_explicit(&target, &active_name) =>
                    {
                        self.reset_profile_setting(&active_name);
                    }
                    _ => {}
                }
                Effect::None
            }
        }
    }

    fn press_browser_root(&mut self, button: Button, settings: &mut Settings) -> Effect {
        let Page::BrowseRoot(browser) = &mut self.page else { return Effect::None };
        match button {
            Button::East => {
                if browser.delete() {
                    self.chosen = browser.chosen;
                } else {
                    self.page = Page::Main;
                    self.chosen = first_choosable(&self.rows(settings));
                }
                Effect::None
            }
            Button::Up => {
                browser.move_by(-1);
                self.chosen = browser.chosen;
                Effect::None
            }
            Button::Down => {
                browser.move_by(1);
                self.chosen = browser.chosen;
                Effect::None
            }
            Button::Left => {
                browser.up();
                self.chosen = browser.chosen;
                Effect::None
            }
            Button::Right | Button::South => {
                let chosen = browser.choose();
                self.chosen = browser.chosen;
                match chosen {
                    Chosen::Use(path) => self.add_rom_root(Place::Path(path), settings),
                    Chosen::Moved => Effect::None,
                }
            }
            Button::West | Button::Start => {
                if let Some(path) = browser.at.clone() {
                    self.add_rom_root(Place::Path(path), settings)
                } else {
                    Effect::None
                }
            }
            Button::North => {
                browser.go(None);
                self.chosen = browser.chosen;
                Effect::None
            }
            _ => Effect::None,
        }
    }

    fn press_folders(&mut self, system: usize, button: Button, settings: &mut Settings) -> Effect {
        let rows = self.rows(settings);
        match button {
            Button::East => {
                self.page = Page::Main;
                self.chosen = self.main_chosen;
                Effect::None
            }
            Button::Start => Effect::Close,
            Button::L1 => {
                let prev = (system + SYSTEMS.len() - 1) % SYSTEMS.len();
                self.go(Page::Folders(prev), settings);
                Effect::None
            }
            Button::R1 => {
                let next = (system + 1) % SYSTEMS.len();
                self.go(Page::Folders(next), settings);
                Effect::None
            }
            Button::Up => {
                self.move_chosen(&rows, -1);
                Effect::None
            }
            Button::Down => {
                self.move_chosen(&rows, 1);
                Effect::None
            }
            Button::South => {
                if let Some(row) = rows.get(self.chosen) {
                    self.activate(&row.act.clone(), 0, settings)
                } else {
                    Effect::None
                }
            }
            Button::West => {
                if let Some(Row { act: Act::Folder(place), .. }) = rows.get(self.chosen) {
                    self.ask_remove(system, place.clone());
                }
                Effect::None
            }
            _ => Effect::None,
        }
    }

    fn press_regions(&mut self, button: Button, settings: &mut Settings) -> Effect {
        let rows = self.rows(settings);
        match button {
            Button::East => {
                if self.holding.take().is_some() {
                    Effect::None
                } else {
                    self.page = Page::Main;
                    self.chosen = self.main_chosen;
                    Effect::None
                }
            }
            Button::Start => Effect::Close,
            Button::Up => {
                if let Some(region) = self.holding.clone() {
                    settings.move_region(&region, -1);
                    self.chosen = self.chosen.saturating_sub(1);
                    Effect::Regions
                } else {
                    self.move_chosen(&rows, -1);
                    Effect::None
                }
            }
            Button::Down => {
                if let Some(region) = self.holding.clone() {
                    settings.move_region(&region, 1);
                    self.chosen = (self.chosen + 1).min(rows.len().saturating_sub(1));
                    Effect::Regions
                } else {
                    self.move_chosen(&rows, 1);
                    Effect::None
                }
            }
            Button::South => {
                if self.holding.take().is_some() {
                    Effect::None
                } else if let Some(Row { act: Act::Region(r), .. }) = rows.get(self.chosen) {
                    self.holding = Some(r.clone());
                    Effect::Regions
                } else {
                    Effect::None
                }
            }
            _ => Effect::None,
        }
    }

    fn press_browser(&mut self, button: Button, settings: &mut Settings) -> Effect {
        let Page::Browse(system, browser) = &mut self.page else { return Effect::None };
        let system = *system;
        match button {
            Button::East => {
                if browser.delete() {
                    self.chosen = browser.chosen;
                } else {
                    self.go(Page::Folders(system), settings);
                }
                Effect::None
            }
            Button::Up => {
                browser.move_by(-1);
                self.chosen = browser.chosen;
                Effect::None
            }
            Button::Down => {
                browser.move_by(1);
                self.chosen = browser.chosen;
                Effect::None
            }
            Button::Left => {
                browser.up();
                self.chosen = browser.chosen;
                Effect::None
            }
            Button::Right | Button::South => {
                let chosen = browser.choose();
                self.chosen = browser.chosen;
                self.handle_chosen(system, chosen, settings)
            }
            Button::West | Button::Start => {
                let path = browser.at.clone();
                if let Some(path) = path {
                    self.add(system, Place::Path(path), settings)
                } else {
                    Effect::None
                }
            }
            Button::North => {
                browser.go(None);
                self.chosen = browser.chosen;
                Effect::None
            }
            _ => Effect::None,
        }
    }

    fn handle_chosen(&mut self, system: usize, chosen: Chosen, settings: &mut Settings) -> Effect {
        match chosen {
            Chosen::Use(path) => self.add(system, Place::Path(path), settings),
            Chosen::Moved => Effect::None,
        }
    }

    /// Clicks a row or row sub-part.
    pub fn point(&mut self, row: usize, part: Part, settings: &mut Settings) -> Effect {
        self.said = None;
        self.igdb_focus = None;
        let rows = self.rows(settings);
        let Some(item) = rows.get(row) else { return Effect::None };
        if !item.choosable() {
            return Effect::None;
        }
        self.chosen = row;
        self.sidebar_focus = false;
        match (&item.act.clone(), part) {
            (Act::RomRoot(place), Part::Remove) => {
                self.ask_remove_root(place.clone());
                Effect::None
            }
            (Act::Folder(place), Part::Remove) => {
                if let Page::Folders(system) = self.page {
                    self.ask_remove(system, place.clone());
                }
                Effect::None
            }
            (Act::Region(r), Part::Up) => {
                settings.move_region(r, -1);
                self.chosen = self.chosen.saturating_sub(1);
                Effect::Regions
            }
            (Act::Region(r), Part::Down) => {
                settings.move_region(r, 1);
                self.chosen = (self.chosen + 1).min(rows.len().saturating_sub(1));
                Effect::Regions
            }
            (Act::Browse(at), _) => {
                if let Page::BrowseRoot(browser) = &mut self.page {
                    browser.chosen = *at;
                    let chosen = browser.choose();
                    self.chosen = browser.chosen;
                    return match chosen {
                        Chosen::Use(path) => self.add_rom_root(Place::Path(path), settings),
                        Chosen::Moved => Effect::None,
                    };
                }
                if let Page::Browse(system, browser) = &mut self.page {
                    let system = *system;
                    browser.chosen = *at;
                    let chosen = browser.choose();
                    self.chosen = browser.chosen;
                    return self.handle_chosen(system, chosen, settings);
                }
                Effect::None
            }
            (act, _) => self.activate(act, 0, settings),
        }
    }

    /// Clicks the top-right Back button.
    pub fn back_button(&mut self, settings: &mut Settings) -> Effect {
        if self.confirm.take().is_some() {
            return Effect::None;
        }
        if self.touch_fullscreen {
            self.touch_fullscreen = false;
            return Effect::None;
        }
        if self.custom_theme_open {
            self.custom_theme_open = false;
            return Effect::None;
        }
        if self.igdb_focus.take().is_some() {
            return Effect::None;
        }
        if self.controller_editor.capture.is_some() {
            self.controller_editor.cancel_capture(Some("Binding cancelled"));
            return Effect::None;
        }
        self.controller_editor.capture = None;
        match self.page {
            Page::Main => Effect::Close,
            Page::BrowseRoot(_) | Page::Folders(_) | Page::Regions => {
                self.page = Page::Main;
                self.chosen = self.main_chosen.min(self.rows(settings).len().saturating_sub(1));
                Effect::None
            }
            Page::Browse(system, _) => {
                self.go(Page::Folders(system), settings);
                Effect::None
            }
        }
    }

    /// Clicks "Use this folder" (`places = false`) or "Places" (`places = true`) in the browser.
    pub fn browser_button(&mut self, places: bool, settings: &mut Settings) -> Effect {
        if let Page::BrowseRoot(browser) = &mut self.page {
            if places {
                browser.go(None);
                self.chosen = browser.chosen;
                return Effect::None;
            }
            if let Some(path) = browser.at.clone() {
                return self.add_rom_root(Place::Path(path), settings);
            }
            return Effect::None;
        }
        let Page::Browse(system, browser) = &mut self.page else { return Effect::None };
        let system = *system;
        if places {
            browser.go(None);
            self.chosen = browser.chosen;
            Effect::None
        } else if let Some(path) = browser.at.clone() {
            self.add(system, Place::Path(path), settings)
        } else {
            Effect::None
        }
    }

    /// Answers a confirmation dialog.
    pub fn answer(&mut self, yes: bool, settings: &mut Settings) -> Effect {
        let Some(confirm) = self.confirm.take() else { return Effect::None };
        if !yes {
            return Effect::None;
        }
        match confirm.action {
            ConfirmAction::RemoveFolder(system, place) => {
                let removed = match system {
                    Some(sys) => settings.remove_folder(SYSTEMS[sys].folder, &place),
                    None => settings.remove_rom_root(&place),
                };
                if removed {
                    crate::places::forget(&place, settings);
                    Effect::Folders
                } else {
                    Effect::None
                }
            }
            ConfirmAction::RestoreGeneralDefaults => {
                let def = Settings::default();
                settings.view = def.view;
                settings.theme = def.theme;
                settings.regions = def.regions;
                settings.fullscreen = def.fullscreen;
                settings.online = def.online;
                settings.provider = def.provider;
                settings.core_channels.clear();
                self.custom_theme_open = false;
                self.said = Some("Restored general settings to defaults".into());
                Effect::RestoreGeneralDefaults
            }
            ConfirmAction::RestoreGamepadDefaults => {
                for i in 0..settings.ports.len() {
                    settings.ports[i] = PortConfig::for_port(i);
                }
                self.controller_editor.hotkeys = forge_app::hotkeys::Hotkeys::default();
                self.controller_editor.save_hotkeys();
                self.controller_editor.note =
                    Some("All gamepad ports and hotkeys restored to defaults".into());
                self.said = Some("Restored all gamepad ports and hotkeys to defaults".into());
                Effect::RestoreGamepadDefaults
            }
            ConfirmAction::DeleteCoreProfile { emulator, name } => {
                self.core_settings.store = CoreProfileStore::load(&self.facts.data, &emulator);
                self.core_settings.store.delete_profile(&name);
                let _ = self.core_settings.store.save(&self.facts.data, &emulator);
                self.said = Some(format!("Deleted profile \"{name}\""));
                Effect::None
            }
            ConfirmAction::ResetCoreDefault { emulator } => {
                self.core_settings.store = CoreProfileStore::load(&self.facts.data, &emulator);
                self.core_settings.store.reset_default();
                let _ = self.core_settings.store.save(&self.facts.data, &emulator);
                self.said = Some(format!("Reset {emulator} Default profile to factory defaults"));
                Effect::None
            }
            ConfirmAction::ClearGameProfile { emulator, game_id, title } => {
                self.core_settings.store = CoreProfileStore::load(&self.facts.data, &emulator);
                self.core_settings.store.clear_game(&game_id);
                let _ = self.core_settings.store.save(&self.facts.data, &emulator);
                self.said = Some(format!("Cleared custom settings for \"{title}\""));
                Effect::None
            }
        }
    }

    /// Adds a root ROM folder, returning to Library settings.
    pub fn add_rom_root(&mut self, place: Place, settings: &mut Settings) -> Effect {
        let added = settings.add_rom_root(place);
        self.page = Page::Main;
        self.category = Category::Library;
        self.chosen = first_choosable(&self.rows(settings));
        if added {
            self.said = Some("Added ROM folder and scanned matching console subfolders".into());
            Effect::Folders
        } else {
            self.said = Some("That ROM folder is already added".into());
            Effect::None
        }
    }

    /// Adds a folder for `system`, returning back to its Folders page.
    pub fn add(&mut self, system: usize, place: Place, settings: &mut Settings) -> Effect {
        let added = settings.add_folder(SYSTEMS[system].folder, place);
        self.go(Page::Folders(system), settings);
        if added {
            Effect::Folders
        } else {
            self.said = Some("That folder is already added".into());
            Effect::None
        }
    }

    /// Navigates to a sub-page.
    pub fn go(&mut self, page: Page, settings: &Settings) {
        if matches!(self.page, Page::Main) {
            self.main_chosen = self.chosen;
        }
        self.page = page;
        self.holding = None;
        self.igdb_focus = None;
        self.chosen = first_choosable(&self.rows(settings));
    }

    fn ask_remove(&mut self, system: usize, place: Place) {
        self.confirm = Some(Confirm {
            question: format!("Remove \"{}\"?", crate::places::name(&place)),
            detail: "Your game files will not be deleted from disk.".into(),
            no_label: "Keep",
            yes_label: "Remove",
            yes: false,
            action: ConfirmAction::RemoveFolder(Some(system), place),
        });
    }

    fn ask_remove_root(&mut self, place: Place) {
        self.confirm = Some(Confirm {
            question: format!("Remove ROM folder \"{}\"?", crate::places::name(&place)),
            detail: "Your game files will not be deleted from disk.".into(),
            no_label: "Keep",
            yes_label: "Remove",
            yes: false,
            action: ConfirmAction::RemoveFolder(None, place),
        });
    }

    /// Prompts to restore general frontend settings back to defaults (ROM folders are kept).
    pub fn ask_restore_general_defaults(&mut self) {
        self.confirm = Some(Confirm {
            question: "Restore general settings to defaults?".into(),
            detail: "Resets layout, theme, region priority, provider, and core channels. Your ROM folders are kept.".into(),
            no_label: "Cancel",
            yes_label: "Restore Defaults",
            yes: false,
            action: ConfirmAction::RestoreGeneralDefaults,
        });
    }

    /// Prompts to restore all 4 gamepad ports, hotkeys, and active console bindings to defaults.
    pub fn ask_restore_gamepad_defaults(&mut self) {
        self.confirm = Some(Confirm {
            question: "Restore all gamepad settings to defaults?".into(),
            detail: "Resets all 4 controller ports, hotkeys, and active console mappings.".into(),
            no_label: "Cancel",
            yes_label: "Restore Defaults",
            yes: false,
            action: ConfirmAction::RestoreGamepadDefaults,
        });
    }

    fn move_chosen(&mut self, rows: &[Row], by: isize) {
        let len = rows.len() as isize;
        if len == 0 {
            return;
        }
        // Pac-Man wrap-around skipping non-choosable headings.
        let mut at = self.chosen as isize;
        for _ in 0..len {
            at = (at + by).rem_euclid(len);
            if rows[at as usize].choosable() {
                self.chosen = at as usize;
                return;
            }
        }
    }

    fn activate(&mut self, act: &Act, dir: isize, settings: &mut Settings) -> Effect {
        match act {
            Act::None => Effect::None,
            Act::AddRomRoot if dir == 0 => {
                if self.facts.android {
                    return Effect::PickRomRoot;
                }
                self.open_browse_root();
                Effect::None
            }
            Act::RomRoot(_) => Effect::None,
            Act::System(system) => {
                if dir != 0 {
                    return Effect::None;
                }
                self.go(Page::Folders(*system), settings);
                Effect::None
            }
            Act::LookAgain if dir == 0 => {
                self.said = Some("Rescanned game folders".into());
                Effect::Folders
            }
            Act::Regions if dir == 0 => {
                self.go(Page::Regions, settings);
                Effect::None
            }
            Act::SearchLimit => {
                let next = match dir {
                    -1 => false,
                    1 => true,
                    _ => !settings.search_limit_to_tab,
                };
                if next == settings.search_limit_to_tab {
                    return Effect::None;
                }
                settings.search_limit_to_tab = next;
                Effect::SearchLimit
            }
            Act::AddFolder if dir == 0 => {
                let Page::Folders(system) = self.page else { return Effect::None };
                if self.facts.android {
                    return Effect::PickFolder(system);
                }
                let kinds: Vec<&str> =
                    SYSTEMS[system].cores.iter().flat_map(|c| c.kinds()).collect();
                let browser = Browser::new(None, &kinds);
                self.chosen = browser.chosen;
                self.page = Page::Browse(system, Box::new(browser));
                Effect::None
            }
            Act::View => {
                let step = if dir == 0 { 1 } else { dir };
                settings.view = settings.view.step(step);
                Effect::View
            }
            Act::Scheme => {
                let step = if dir == 0 { 1 } else { dir };
                let cur = settings.theme.mode.unwrap_or(ThemeMode::Dark);
                let next = cur.step(step);
                settings.theme.mode = Some(next);
                if next == ThemeMode::Custom {
                    self.custom_theme_open = true;
                    self.sync_custom_hsv(&settings.theme.custom);
                }
                Effect::Scheme
            }
            Act::DynamicTheme => {
                let next = match dir {
                    -1 => false,
                    1 => true,
                    _ => !settings.theme.dynamic_emulator,
                };
                if next == settings.theme.dynamic_emulator {
                    return Effect::None;
                }
                settings.theme.dynamic_emulator = next;
                Effect::Scheme
            }
            Act::Fullscreen => {
                let next = match dir {
                    -1 => false,
                    1 => true,
                    _ => !settings.fullscreen,
                };
                if next == settings.fullscreen {
                    return Effect::None;
                }
                settings.fullscreen = next;
                Effect::Fullscreen
            }
            Act::Online => {
                let next = match dir {
                    -1 => false,
                    1 => true,
                    _ => !settings.online,
                };
                if next == settings.online {
                    return Effect::None;
                }
                settings.online = next;
                Effect::Online
            }
            Act::Provider => {
                let next = match (settings.provider, dir) {
                    (ProviderChoice::RegVault, 1 | 0) => ProviderChoice::Igdb,
                    (ProviderChoice::Igdb, -1 | 0) => ProviderChoice::RegVault,
                    (cur, _) => cur,
                };
                if next == settings.provider {
                    return Effect::None;
                }
                settings.provider = next;
                Effect::Provider
            }
            Act::ScrapeSystem(sys) if dir == 0 => Effect::ScrapeSystem(*sys),
            Act::Region(r) if dir == 0 => {
                self.holding = Some(r.clone());
                Effect::Regions
            }
            _ => Effect::None,
        }
    }

    /// Bottom-bar button hints.
    pub fn hints(&self, _settings: &Settings) -> Vec<(&'static str, &'static str)> {
        if self.confirm.is_some() {
            return vec![("Left/Right", "Choose"), ("A", "Confirm"), ("B", "Cancel")];
        }
        match &self.page {
            Page::BrowseRoot(_) | Page::Browse(_, _) => {
                vec![("A", "Open"), ("X", "Use Folder"), ("Y", "Places"), ("B", "Back")]
            }
            Page::Regions if self.holding.is_some() => {
                vec![("Up/Down", "Move"), ("A", "Place")]
            }
            Page::Regions => vec![("A", "Pick Up"), ("B", "Back")],
            Page::Folders(_) => vec![("A", "Choose"), ("X", "Remove"), ("B", "Back")],
            Page::Main => {
                vec![("Left/Right", "Sidebar / Pane"), ("A", "Select / Change"), ("B", "Back")]
            }
        }
    }
}

fn first_choosable(rows: &[Row]) -> usize {
    rows.iter().position(Row::choosable).unwrap_or(0)
}

fn browser_rows_root(browser: &Browser) -> Vec<Row> {
    let discovered = browser
        .rows
        .iter()
        .filter(|row| {
            matches!(
                row,
                browse::Row::Folder { name, .. }
                    if crate::places::match_system_folder(name)
                        .and_then(crate::system)
                        .is_some()
            )
        })
        .count();
    browser
        .rows
        .iter()
        .enumerate()
        .map(|(at, row)| match row {
            browse::Row::Use => Row::new("Use this ROMs folder", Kind::Action, Act::Browse(at))
                .icon(ui::CHECK)
                .value(if discovered == 1 {
                    "1 console subfolder matched".into()
                } else {
                    format!("{discovered} console subfolders matched")
                }),
            browse::Row::Up => {
                let label = if browser.at.as_ref().is_some_and(|a| a.parent().is_some()) {
                    "Up a folder"
                } else {
                    "Places"
                };
                Row::new(label, Kind::Opens, Act::Browse(at)).icon(ui::ARROW_LEFT)
            }
            browse::Row::Folder { name, .. } => {
                let matched = crate::places::match_system_folder(name);
                let mut r = Row::new(name.clone(), Kind::Opens, Act::Browse(at)).icon(ui::FOLDER);
                if let Some(sys_id) = matched
                    && let Some(idx) = crate::system(sys_id)
                {
                    r = r.value(SYSTEMS[idx].label);
                }
                r
            }
        })
        .collect()
}

fn browser_rows(browser: &Browser) -> Vec<Row> {
    browser
        .rows
        .iter()
        .enumerate()
        .map(|(at, row)| match row {
            browse::Row::Use => Row::new("Use this folder", Kind::Action, Act::Browse(at))
                .icon(ui::CHECK)
                .value(count_text(browser.games_here) + " right here"),
            browse::Row::Up => {
                let label = if browser.at.as_ref().is_some_and(|a| a.parent().is_some()) {
                    "Up a folder"
                } else {
                    "Places"
                };
                Row::new(label, Kind::Opens, Act::Browse(at)).icon(ui::ARROW_LEFT)
            }
            browse::Row::Folder { name, .. } => {
                Row::new(name.clone(), Kind::Opens, Act::Browse(at)).icon(ui::FOLDER)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::Layout;
    use crate::theme::ThemeMode;

    fn facts() -> Facts {
        Facts {
            data: PathBuf::from("/tmp/emuforge-test-setup"),
            android: false,
            counts: Vec::new(),
            owned_systems: vec![0, 3],
            regvault_today: 0,
            regvault_limit: 1000,
            ..Facts::default()
        }
    }

    #[test]
    fn settings_use_left_right_for_sidebar_and_south_to_change_values() {
        let mut settings = Settings::default();
        let mut setup = Setup::new(facts());
        setup.set_category(Category::Appearance, &settings);
        assert!(setup.sidebar_focus, "starts in sidebar");
        // Right enters content without changing any setting
        assert_eq!(setup.press(Button::Right, &mut settings), Effect::None);
        assert!(!setup.sidebar_focus);
        assert_eq!(settings.view, Layout::List);
        // South (A/Enter) changes the focused setting
        assert_eq!(setup.press(Button::South, &mut settings), Effect::View);
        assert_eq!(settings.view, Layout::Tiles);
        setup.press(Button::Down, &mut settings);
        assert_eq!(setup.press(Button::South, &mut settings), Effect::Scheme);
        assert_eq!(settings.theme.mode, Some(ThemeMode::Light));
        // Left returns cleanly to sidebar without mutating settings
        assert_eq!(setup.press(Button::Left, &mut settings), Effect::None);
        assert!(setup.sidebar_focus);
        assert_eq!(settings.theme.mode, Some(ThemeMode::Light));
    }

    #[test]
    fn controllers_ports_toggle_and_cycle_devices() {
        let mut settings = Settings::default();
        let mut setup = Setup::new(facts());
        setup.set_category(Category::Controllers, &settings);
        assert!(settings.ports[0].connected);
        assert_eq!(setup.toggle_port_connected(1, &mut settings), Effect::Ports);
        assert!(settings.ports[1].connected);
        assert_eq!(setup.step_port_deadzone(0, 5, &mut settings), Effect::Ports);
        assert_eq!(settings.ports[0].deadzone, 20);
        assert_eq!(setup.cycle_port_device(0, 1, &mut settings), Effect::Ports);
        assert_eq!(settings.ports[0].device, "Keyboard");
    }

    #[test]
    fn a_folder_is_added_with_the_browser_and_removed_after_a_question() {
        let home = tempfile::tempdir().expect("a folder");
        std::fs::create_dir_all(home.path().join("snes")).expect("a folder");
        let mut settings = Settings::default();
        settings.add_folder("nes", Place::Path(home.path().join("old")));
        let mut setup = Setup::new(facts());
        let snes = crate::system("snes").expect("snes");
        setup.go(Page::Folders(snes), &settings);
        let add = setup.rows(&settings).iter().position(|r| r.act == Act::AddFolder).expect("add");
        setup.chosen = add;
        setup.press(Button::South, &mut settings);
        let Page::Browse(_, browser) = &mut setup.page else { panic!("the browser") };
        browser.go(Some(home.path().join("snes")));
        assert_eq!(setup.press(Button::West, &mut settings), Effect::Folders);
        assert_eq!(settings.folders_of("snes"), [&Place::Path(home.path().join("snes"))]);
        setup.chosen = 0;
        setup.press(Button::West, &mut settings);
        assert!(setup.confirm.is_some());
        assert_eq!(setup.press(Button::South, &mut settings), Effect::None);
        assert_eq!(settings.folders_of("snes").len(), 1);
        setup.press(Button::West, &mut settings);
        setup.press(Button::Right, &mut settings);
        assert_eq!(setup.press(Button::South, &mut settings), Effect::Folders);
        assert!(settings.folders_of("snes").is_empty());
    }

    #[test]
    fn restore_general_and_gamepad_defaults_require_confirm_and_preserve_roms() {
        let mut settings = Settings::default();
        settings.add_rom_root(Place::Path(PathBuf::from("/roms")));
        settings.view = Layout::Showcase;
        settings.theme.mode = Some(ThemeMode::Light);
        settings.theme.emulator = Some("nesemu".into());
        settings.theme.dynamic_emulator = true;
        settings.online = false;
        settings.core_channels.insert("nesemu".into(), crate::cores::Channel::Nightly);
        settings.ports[0].deadzone = 35;
        settings.ports[1].connected = true;

        let mut setup = Setup::new(facts());
        setup.ask_restore_general_defaults();
        assert!(setup.confirm.is_some());
        assert_eq!(setup.answer(true, &mut settings), Effect::RestoreGeneralDefaults);
        assert_eq!(settings.view, Layout::List);
        assert_eq!(settings.theme.mode, None);
        assert_eq!(settings.theme.emulator, None);
        assert!(!settings.theme.dynamic_emulator);
        assert!(settings.online);
        assert!(settings.core_channels.is_empty());
        assert_eq!(settings.rom_roots.len(), 1, "ROM folders must be preserved");

        setup.ask_restore_gamepad_defaults();
        assert!(setup.confirm.is_some());
        assert_eq!(setup.answer(true, &mut settings), Effect::RestoreGamepadDefaults);
        assert_eq!(settings.ports[0].deadzone, 15);
        assert!(!settings.ports[1].connected);
    }
}
