//! **The settings screen**: categorized two-pane settings (`Library`, `Metadata`, `Controllers`,
//! `Appearance`, `Cores`, `About`), plus focused sub-pages for system folders, the folder browser,
//! and region ordering. Drives mouse, touch, keyboard, and gamepad navigation identically, while
//! [`crate::setup_view`] renders it with Phosphor UI icons and PromptFont glyphs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use forge_app::shell::{Button, PadSnapshot};
use forge_app::touch_controls::{ScreenPlacement, TouchLayout, TouchMode, TouchOrientation};

use crate::SYSTEMS;
use crate::browse::{self, Browser, Chosen};
use crate::controllers::{Capture, ControlUiMode, ControllerEditor};
use crate::controllers_view::CtrlHit;
use crate::core_settings::{
    self, CoreProfileStore, MAX_PROFILE_NAME_LEN, ProfileTarget, SettingCategory,
};
use crate::docs_viewer::{DocsHit, DocsPage, DocsRequest, DocsScroll, DocsState, LoadState};
use crate::icons::ui;
use crate::meta::ProviderChoice;
use crate::meta::creds::Credentials;
use crate::remote::SavedGame;
use crate::save_picker::{SaveAsk, SaveFlow, SaveHit, SavePicker};
use crate::settings::{Place, PortConfig, Settings, region_name};
use crate::theme::{CustomSlot, CustomTheme, EMULATOR_THEMES, ThemeMode, hsv_to_rgb, rgb_to_hsv};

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
    /// Battery saves, multi-save backups, import/export, and savestates across all cores.
    Saves,
    /// Self-hosted emuserver administration (ROM folders, keys, scraper, sign out).
    Server,
    /// Remote system and emulator markdown documentation fetched from GitHub.
    Docs,
    /// Version and open-source attributions.
    About,
}

impl Category {
    /// All categories in sidebar order on desktop.
    pub const ALL: [Self; 10] = [
        Self::Library,
        Self::Cores,
        Self::CoreSettings,
        Self::Saves,
        Self::Metadata,
        Self::Controllers,
        Self::Appearance,
        Self::Server,
        Self::Docs,
        Self::About,
    ];

    /// All categories in sidebar order when connected to `emuserver`.
    pub const SERVER_ALL: [Self; 10] = Self::ALL;

    /// Categories shown on mobile platforms (Android and iOS), where cores are bundled in the app
    /// package and cannot be downloaded or switched separately.
    pub const MOBILE_ALL: [Self; 9] = [
        Self::Library,
        Self::CoreSettings,
        Self::Saves,
        Self::Metadata,
        Self::Controllers,
        Self::Appearance,
        Self::Server,
        Self::Docs,
        Self::About,
    ];

    /// Visible categories for the current platform (`mobile_bundled = true` on Android/iOS).
    #[must_use]
    pub const fn visible(mobile_bundled: bool) -> &'static [Self] {
        if mobile_bundled { &Self::MOBILE_ALL } else { &Self::ALL }
    }

    /// Visible categories including `Server` when connected to `emuserver`.
    #[must_use]
    pub const fn visible_for(mobile_bundled: bool, server_mode: bool) -> &'static [Self] {
        if server_mode { &Self::SERVER_ALL } else { Self::visible(mobile_bundled) }
    }

    /// Sidebar label.
    pub fn label(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Library => t("settings.categories.library"),
            Self::Metadata => t("settings.categories.metadata"),
            Self::Controllers => t("settings.categories.controllers"),
            Self::Appearance => t("settings.categories.appearance"),
            Self::Cores => t("settings.categories.cores"),
            Self::CoreSettings => t("settings.categories.core_settings"),
            Self::Saves => t("settings.categories.saves"),
            Self::Server => t("settings.categories.server"),
            Self::Docs => t("settings.categories.docs"),
            Self::About => t("settings.categories.about"),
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
            Self::Saves => ui::DATABASE,
            Self::Server => ui::GEAR,
            Self::Docs => ui::LIST,
            Self::About => ui::INFO,
        }
    }

    /// Cycles categories within `list` with L1/R1 or Up/Down.
    #[must_use]
    pub fn step_in(self, list: &[Self], by: isize) -> Self {
        if list.is_empty() {
            return self;
        }
        let at = list.iter().position(|&c| c == self).unwrap_or(0) as isize;
        list[(at + by).rem_euclid(list.len() as isize) as usize]
    }

    /// Cycles categories with L1/R1.
    pub fn step(self, by: isize) -> Self {
        self.step_in(&Self::ALL, by)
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
    /// General frontend navigation & input bindings / behavior tab.
    Navigation,
}

impl ControllerTab {
    /// All tabs in order.
    pub const ALL: [Self; 6] = [
        Self::Port(0),
        Self::Port(1),
        Self::Port(2),
        Self::Port(3),
        Self::Hotkeys,
        Self::Navigation,
    ];

    /// Display label.
    pub fn label(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Port(0) => t("settings.controllers.player_1"),
            Self::Port(1) => t("settings.controllers.player_2"),
            Self::Port(2) => t("settings.controllers.player_3"),
            Self::Port(3) => t("settings.controllers.player_4"),
            Self::Port(_) => t("settings.controllers.player"),
            Self::Hotkeys => t("settings.controllers.hotkeys"),
            Self::Navigation => t("settings.controllers.navigation"),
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
    /// Server-side streaming codec, bitrate/CRF, audio bitrate, and stats HUD.
    Streaming,
    /// Console controller button bindings (`controls.txt` inside the profile).
    Controls,
    /// Mobile touch layout (`TouchLayout` inside the profile).
    Touch,
}

impl ProfileEditorTab {
    /// All sub-tabs in display order.
    pub const ALL: [Self; 8] = [
        Self::Video,
        Self::Audio,
        Self::System,
        Self::Enhancements,
        Self::Input,
        Self::Streaming,
        Self::Controls,
        Self::Touch,
    ];

    /// Those that there are here: a page has no controls on the screen.
    pub fn here() -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(|tab| *tab != Self::Touch || !cfg!(target_family = "wasm"))
    }

    /// Display label.
    #[must_use]
    pub fn label(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Video => t("settings.core_settings.video"),
            Self::Audio => t("settings.core_settings.audio"),
            Self::System => t("settings.core_settings.system"),
            Self::Enhancements => t("settings.core_settings.enhancements"),
            Self::Input => t("settings.core_settings.input"),
            Self::Streaming => t("settings.core_settings.streaming"),
            Self::Controls => t("settings.core_settings.controls"),
            Self::Touch => t("settings.core_settings.touch"),
        }
    }

    /// Matching [`SettingCategory`] for the setting tabs, or `None` for Controls/Touch.
    #[must_use]
    pub const fn setting_category(self) -> Option<SettingCategory> {
        match self {
            Self::Video => Some(SettingCategory::Video),
            Self::Audio => Some(SettingCategory::Audio),
            Self::System => Some(SettingCategory::System),
            Self::Enhancements => Some(SettingCategory::Enhancements),
            Self::Input => Some(SettingCategory::Input),
            Self::Streaming => Some(SettingCategory::Streaming),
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
    /// Active on-screen keyboard cursor `(row, col)` when navigating by controller.
    pub osk_cursor: Option<(usize, usize)>,
}

/// On-screen keyboard rows for `ProfileNamePrompt` (row 3 includes Backspace at col 9,
/// row 4 has `[Clear, Cancel, Save]`).
pub const PROMPT_OSK_ROWS: [&str; 4] = ["1234567890", "QWERTYUIOP", "ASDFGHJKL", "ZXCVBNM -"];

impl ProfileNamePrompt {
    /// Number of columns on OSK row `row` (`0..=4`).
    #[must_use]
    pub fn osk_row_len(row: usize) -> usize {
        match row {
            0 | 1 | 3 => 10, // row 3: 9 chars + DEL
            2 => 9,
            _ => 3, // row 4: Clear | Cancel | Save
        }
    }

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
    /// Active action-button column on the focused `CoreHub` row (navigated with Left/Right).
    pub action_col: usize,
    /// Active control row on the `Touch` sub-tab inside `Edit` (`0..=4`).
    pub touch_row: usize,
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
    /// The slider of the setting at visible index `idx`.
    SlideSetting(usize),
    /// Reset setting at visible index `idx` back to inherited default.
    ResetSetting(usize),
    /// Restore all settings, controls, and touch overrides on the open profile/game target.
    RestoreTargetDefaults,
    /// Inline profile-name prompt submit (`true`) or cancel (`false`).
    PromptSubmit(bool),
    /// Inline profile-name prompt on-screen keyboard key (`\x08` del, `\x15` clear, `\r` submit).
    PromptKey(char),
}

/// Active sub-tab inside `SavesPage::GameDetail`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SavesTab {
    /// Active SRAM/memory-card save, backups, and import/export.
    #[default]
    BatterySaves,
    /// Occupied savestate slots (`0..10`) with thumbnails, export, and delete.
    SaveStates,
}

impl SavesTab {
    /// Tab label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::BatterySaves => crate::i18n::t("settings.saves.battery_saves_tab"),
            Self::SaveStates => crate::i18n::t("settings.saves.save_states"),
        }
    }

    /// Toggles between `BatterySaves` and `SaveStates`.
    #[must_use]
    pub const fn toggle(self) -> Self {
        match self {
            Self::BatterySaves => Self::SaveStates,
            Self::SaveStates => Self::BatterySaves,
        }
    }
}

/// Current drill-down page inside `Category::Saves`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SavesPage {
    /// Level 1: storage summary and cores with saves/savestates.
    #[default]
    CoreList,
    /// Level 2: all games with saves/savestates under one core.
    CoreGames {
        /// Emulator id (`"snesemu"`, ...).
        emulator: &'static str,
        /// Human-readable system name.
        display_name: &'static str,
        /// Core data directory on disk.
        core_dir: PathBuf,
    },
    /// Level 3: one game's Battery Saves & Save States manager.
    GameDetail {
        /// Emulator id.
        emulator: &'static str,
        /// Human-readable system name.
        display_name: &'static str,
        /// Core data directory on disk.
        core_dir: PathBuf,
        /// Canonical game id.
        game_id: String,
        /// Resolved human-readable title.
        title: String,
        /// Active sub-tab.
        tab: SavesTab,
    },
}

/// State for the Global `Saves` category.
#[derive(Clone, Debug, Default)]
pub struct SavesUi {
    /// Active drill-down page.
    pub page: SavesPage,
    /// Selected row index for controller/keyboard navigation.
    pub selected: usize,
    /// Horizontal action button column on the focused row.
    pub action_col: usize,
    /// The saves on the server whose library is shown, once they came.
    pub server: Option<Result<Vec<SavedGame>, String>>,
    /// The list of one game's, if it is open.
    pub picker: Option<SavePicker>,
    /// What is asked of the server, for the host.
    pub asks: Vec<SaveAsk>,
}

/// Click/tap actions emitted by the Global `Saves` view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavesHit {
    /// Open the list of a game's saves on the server, by its place.
    OpenServerGame(usize),
    /// In that list.
    Picker(SaveHit),
    /// Open the global data folder in the OS file manager (desktop).
    OpenDataFolder,
    /// Open the active core's data folder in the OS file manager (desktop).
    OpenCoreFolder,
    /// Open games list for core at sorted index `idx`.
    OpenCore(usize),
    /// Open game save detail for game at sorted index `idx`.
    OpenGame(usize),
    /// Step back one level inside `Saves`.
    Back,
    /// Switch between `Battery Saves` and `Save States` tabs.
    Tab(SavesTab),
    /// Snapshot the active battery save into `save_backups/<game_id>/`.
    CreateBackup,
    /// Export the active battery save into `save_exports/`.
    ExportActiveSave,
    /// Delete the active battery save (opens confirm).
    DeleteActiveSave,
    /// Restore backup at index `idx` into the active save (opens confirm).
    RestoreBackup(usize),
    /// Delete backup at index `idx` (opens confirm).
    DeleteBackup(usize),
    /// Import external save file at index `idx` from `save_exports/` (opens confirm).
    ImportSave(usize),
    /// Export savestate slot `slot` to `save_exports/`.
    ExportState(usize),
    /// Delete savestate slot `slot` (opens confirm).
    DeleteState(usize),
    /// Clear all savestate slots for the open game (opens confirm).
    ClearAllStates,
}

/// How many places the gamepad stops at in the account cards of the Metadata page: IGDB's id,
/// secret and test, and SteamGridDB's key, check and three kinds of art.
pub const CARD_STOPS: usize = 8;

/// Which text field is focused for typing in the Metadata credentials cards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IgdbField {
    /// Twitch Client ID.
    ClientId,
    /// Twitch Client Secret.
    ClientSecret,
    /// Personal SteamGridDB API v2 Bearer key.
    SgdbApiKey,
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
    #[cfg(not(target_family = "wasm"))]
    DeepScanLibrary,
    #[cfg(not(target_family = "wasm"))]
    ClearServerCache,
    Regions,
    SearchLimit,
    HideUnidentified,
    SortMode,
    AskVersionOnLaunch,
    ClearPinnedVersions,
    Folder(Place),
    AddFolder,
    Region(String),
    Browse(usize),
    // Metadata
    Provider,
    /// Which provider arcade games are asked of.
    ArcadeProvider,
    /// Which picture is an arcade game's banner.
    ArcadeBanner,
    /// Which picture is an arcade game's cover.
    ArcadeCover,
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

    /// Contextual gamepad action hint for this row: `Some((is_west_x, label))` where
    /// `is_west_x = true` means the West (`X`) button and `false` means South (`A`).
    #[must_use]
    pub fn gamepad_hint(&self) -> Option<(bool, &'static str)> {
        use crate::i18n::t;
        match (&self.kind, &self.act) {
            (Kind::Folder, Act::RomRoot(_) | Act::Folder(_)) => {
                Some((true, t("settings.chrome.remove_folder")))
            }
            (Kind::Switch(_), _) => Some((false, t("settings.chrome.toggle"))),
            (Kind::Opens, _) => Some((false, t("common.open"))),
            (Kind::Choice, _) => Some((false, t("settings.chrome.change"))),
            (Kind::Action, Act::AddRomRoot | Act::AddFolder) => {
                Some((false, t("settings.library.add_folder")))
            }
            (Kind::Action, Act::LookAgain) => Some((false, t("settings.chrome.rescan"))),
            #[cfg(not(target_family = "wasm"))]
            (Kind::Action, Act::DeepScanLibrary) => Some((false, t("settings.chrome.deep_scan"))),
            (Kind::Action, Act::ScrapeSystem(_)) => Some((false, t("settings.chrome.scan"))),
            #[cfg(not(target_family = "wasm"))]
            (Kind::Action, Act::ClearServerCache) => {
                Some((false, t("settings.server.clear_cache")))
            }
            (Kind::Action, _) => Some((false, t("common.select"))),
            _ => None,
        }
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
    /// Reset the currently edited profile/default/game target back to inherited defaults.
    ResetProfileTarget {
        /// Emulator id.
        emulator: String,
        /// Target being edited.
        target: ProfileTarget,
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
    /// Delete a game's active battery save file from disk.
    DeleteActiveSave {
        /// Path to the `.sav` file.
        path: PathBuf,
        /// Game title for toast feedback.
        title: String,
    },
    /// Restore a backup snapshot into a game's active battery save.
    RestoreSaveBackup {
        /// Core data dir.
        core_dir: PathBuf,
        /// Game id.
        game_id: String,
        /// Existing active save path, if any.
        active_path: Option<PathBuf>,
        /// Backup file to restore.
        backup_path: PathBuf,
        /// Game title.
        title: String,
    },
    /// Delete a saved backup snapshot file.
    DeleteSaveBackup {
        /// Backup file path.
        path: PathBuf,
        /// Backup display name.
        name: String,
    },
    /// Import an external save file into a game's active battery save.
    ImportSaveFile {
        /// Core data dir.
        core_dir: PathBuf,
        /// Game id.
        game_id: String,
        /// Existing active save path, if any.
        active_path: Option<PathBuf>,
        /// File to import.
        import_path: PathBuf,
        /// Game title.
        title: String,
    },
    /// Delete one savestate slot (`.state`, `.bmp`, `.needs`, orphaned `files/`).
    DeleteSaveState {
        /// Core data dir.
        core_dir: PathBuf,
        /// Static emulator id.
        emulator: &'static str,
        /// Game id.
        game_id: String,
        /// Slot index `0..10`.
        slot: usize,
    },
    /// Accept a server's certificate, and pair with this text.
    AcceptCertificate(String),
    /// Delete a server profile and revoke every key under its chain.
    DeleteServerProfile {
        /// Server profile ID.
        id: String,
        /// Profile display name.
        name: String,
    },
    /// Revoke every active key under a server profile.
    RevokeServerProfileKeys {
        /// Server profile ID.
        id: String,
    },
    /// Revoke a profile's current primary Profile Key and generate a new one.
    RegenerateServerProfileKey {
        /// Server profile ID.
        id: String,
    },
    /// Clear every savestate slot for a game.
    ClearAllSaveStates {
        /// Core data dir.
        core_dir: PathBuf,
        /// Static emulator id.
        emulator: &'static str,
        /// Game id.
        game_id: String,
        /// Game title.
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
    /// User-triggered local library rescan with live scanning feedback and completion summary.
    RescanLocal,
    /// Persist and apply layout change.
    View,
    /// Persist and apply color scheme change.
    Scheme,
    /// Persist and apply UI language preference change.
    Language,
    /// Persist and apply region priority change.
    Regions,
    /// Persist and apply search scope preference.
    SearchLimit,
    /// Persist and apply hiding unidentified and unsupported ROMs from the library.
    HideUnidentified,
    /// Persist and apply library sort order change.
    SortMode,
    /// Persist and apply the "Choose Version Before Launch" setting.
    AskVersionOnLaunch,
    /// Persist and apply per-title pinned version choices.
    PinnedVersions,
    /// Persist and apply fullscreen change.
    Fullscreen,
    /// Persist and apply mobile/touch UI mode override.
    MobileMode,
    /// Persist and apply online lookups toggle.
    Online,
    /// Persist and apply active metadata provider change.
    Provider,
    /// Persist 4-port controller settings.
    Ports,
    /// Persist and apply frontend navigation bindings and behavior.
    Nav,
    /// Save IGDB credentials and run live Twitch OAuth2 + IGDB v4 test.
    TestIgdb {
        /// Twitch Client ID.
        client_id: String,
        /// Twitch Client Secret.
        client_secret: String,
    },
    /// Save SteamGridDB API v2 key and run a live verification test.
    TestSteamGridDb {
        /// Personal SteamGridDB Bearer API key.
        api_key: String,
    },
    /// Sync updated SteamGridDB artwork toggles (`Heroes`, `Logos`, `Grids`) to the meta worker.
    SgdbOptions,
    /// Which provider arcade games are asked of changed.
    ArcadeProvider,
    /// Which pictures stand for an arcade game changed.
    ArcadeArt,
    /// Save IGDB credentials without testing (or clear them).
    SaveCredentials,
    /// Trigger manual batch scrape of `Option<usize>` system (`None` = all systems).
    ScrapeSystem(Option<usize>),
    /// Run a deep content-hash scan across all unverified/name-matched local games.
    DeepScanLibrary,
    /// Launch Android's folder picker for a root ROMs folder.
    PickRomRoot,
    /// Launch Android's folder picker for this system.
    PickFolder(usize),
    /// Toggle an already-installed core between Stable and Nightly channels.
    SwitchCoreChannel(String),
    /// Re-read what cores are present on disk (or on the server) without checking the hub.
    RefreshCores {
        /// `true` when explicitly triggered by the Refresh button; `false` on automatic page entry.
        manual: bool,
    },
    /// Manually trigger a Chromium-style core update check.
    CheckCoreUpdates,
    /// File saved compatibility/bug report `idx` on GitHub and clear it from pending.
    FilePendingReport(usize),
    /// Open an external URL (GitHub issue, emuforge/harness docs) in the player's browser.
    OpenUrl(String),
    /// Fetch a remote or cached markdown TOC or document in the background.
    FetchDoc(DocsRequest),
    /// Scroll the Settings -> Docs reader view.
    DocsScroll(DocsScroll),
    /// Open a local folder in the desktop file manager.
    OpenFolder(PathBuf),
    /// Restore general frontend settings to defaults and apply live.
    RestoreGeneralDefaults,
    /// Restore all gamepad ports and hotkeys to defaults and apply live.
    RestoreGamepadDefaults,
    /// Restart the frontend application to apply settings that require a restart.
    RestartApp,
    /// Server admin: trigger read-only ROM folder rescan.
    ServerRescan,
    /// Server admin: request adding a read-only ROM folder path.
    ServerAddFolder(String),
    /// Server admin: remove a configured ROM folder path.
    ServerRemoveFolder(String),
    /// Server admin: mint a new pairing/application key with the given name.
    ServerCreateKey(String),
    /// Server admin: mint a new scoped pairing/application key with full permissions.
    ServerCreateKeyWith(crate::access::CreateKeyRequest),
    /// Server admin: revoke an application key by ID.
    ServerRevokeKey(String),
    /// Server admin: scrape missing metadata & artwork on the server.
    ServerScrapeMissing,
    /// Server admin: open the Metadata category.
    ServerOpenMetadata,
    /// Server / client: refresh local cache statistics (browser Cache API or native cache dir).
    ServerRefreshCache,
    /// Server / client: clear local downloaded cores, ROMs, and artwork cache.
    ServerClearCache,
    /// Server admin: sign out of the current session.
    ServerSignOut,
    /// Server / profile: open manual server key / pairing entry dialog.
    ServerPairServer,
    /// Server / profile: trigger Android camera QR scanner from the server key modal.
    ServerPairScanQr,
    /// Pair with the server that this pairing text is of.
    ServerPairWith(String),
    /// Server / profile: switch active source (`None` = Local Library, `Some(id)` = saved server).
    ServerSelectSource(Option<String>),
    /// Server / profile: remove a saved `emuserver` connection by ID.
    ServerRemoveSaved(String),
    /// Server / profile: create a household/player profile.
    ServerCreateProfile,
    /// Server admin: create a virtual-user profile with full policy & kids settings.
    ServerCreateProfileWith(crate::access::CreateProfileRequest),
    /// Server admin: update an existing virtual-user profile's policy & capabilities.
    ServerUpdateProfile {
        /// Target profile ID.
        id: String,
        /// Updated policy payload.
        req: crate::access::UpdateProfileRequest,
    },
    /// Server admin or owning profile: revoke every active key under a profile.
    ServerRevokeProfileKeys(String),
    /// Server admin: revoke a profile's current primary login key and mint a new one.
    ServerRegenerateProfileKey(String),
    /// Server / profile: delete a non-admin profile on the current server.
    ServerDeleteProfile(String),
    /// Server admin: copy pairing string or key to clipboard.
    ServerCopy(String),
    /// Server admin: dismiss the one-time newly created key/QR banner.
    ServerDismissKey,
    /// Server admin: fetch `GET /api/server/signin`.
    ServerRefreshSignIn,
    /// Opens the screen of the live rooms ([`crate::live_rooms`]).
    LiveRooms,
    /// Server admin: prompt to edit one writable sign-in setting by key.
    ServerEditSignIn(String),
    /// Server admin: toggle one boolean sign-in setting by key.
    ServerToggleSignIn(String),
    /// Server admin: write a sign-in setting directly (`PUT /api/server/signin`).
    ServerSaveSignIn {
        /// Setting key (e.g. `"new_user_policy"`).
        key: String,
        /// JSON value (`null` resets back to the environment default).
        value: serde_json::Value,
    },
    /// Server admin: run `POST /api/server/signin/test` (`"oidc"` or `"proxy"`).
    ServerTestSignIn(String),
    /// Server admin: update a profile/login (`PATCH /api/server/profiles/{id}`).
    ServerPatchProfile {
        /// Target profile ID.
        id: String,
        /// Action name (`"approve"`, `"admin"`, `"disable"`, `"unbind"`).
        action: String,
    },
}

/// Official GitHub latest stable release page for the native desktop & mobile frontend client.
pub const FRONTEND_RELEASES_URL: &str = "https://github.com/emuforge/frontend/releases/latest";

/// One focusable action button inside `Settings -> Server`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerAction {
    /// Sign out of the active server.
    SignOut,
    /// Open the GitHub latest stable release page for the native desktop & mobile client (web mode).
    DownloadClient,
    /// Pair a new `emuserver` instance.
    PairServer,
    /// Switch back to Local Library mode.
    UseLocal,
    /// Switch to saved server at `index`.
    SelectSaved(usize),
    /// Remove saved server at `index`.
    RemoveSaved(usize),
    /// Create a new server household profile.
    CreateProfile,
    /// Revoke and regenerate the primary login key for server profile at `index`.
    RegenerateProfileKey(usize),
    /// Open Profile Settings modal to edit server profile at `index`.
    EditProfile(usize),
    /// Delete server profile at `index`.
    DeleteProfile(usize),
    /// Create a new pairing/application key.
    CreateKey,
    /// Enlarge the newly created key's QR code.
    OpenQr,
    /// Copy the newly created key or pairing string to clipboard.
    CopyQr,
    /// Dismiss the one-time newly created key banner.
    DismissKey,
    /// Revoke key at `index`.
    RevokeKey(usize),
    /// Add a read-only ROM folder on the server.
    AddFolder,
    /// Trigger a server ROM folder rescan.
    Rescan,
    /// Remove server ROM folder at `index`.
    RemoveFolder(usize),
    /// Open Metadata providers settings.
    OpenMetadata,
    /// Trigger server metadata scrape for missing titles.
    ScrapeMissing,
    /// Clear local server cache.
    ClearCache,
    /// Open Live Rooms view.
    LiveRooms,
    /// Run OIDC sign-in test.
    TestOidc,
    /// Run reverse proxy sign-in test.
    TestProxy,
    /// Refresh sign-in settings & diagnostics.
    RefreshSignIn,
    /// Toggle boolean sign-in setting at `index`.
    ToggleSignIn(usize),
    /// Edit text sign-in setting at `index`.
    EditSignIn(usize),
    /// Open policy modal to edit the default profile policy for auto-created external users.
    EditNewUserPolicy,
    /// Open Profile Settings modal to edit the profile backing external login at `index`.
    EditLoginProfile(usize),
    /// Patch a login profile (`"approve"`, `"unbind"`, `"admin"`, `"disable"`).
    PatchProfile {
        /// Login row index.
        index: usize,
        /// Action identifier.
        action: &'static str,
    },
}

impl ServerAction {
    /// Short contextual hint label shown for the South (A) button when focused.
    #[must_use]
    pub fn label(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::SignOut => t("settings.server.sign_out"),
            Self::DownloadClient => t("settings.server.client_app_btn"),
            Self::PairServer => t("settings.server.pair_server"),
            Self::UseLocal => t("settings.server.use_local"),
            Self::SelectSaved(_) => t("settings.server.switch_server"),
            Self::RemoveSaved(_) => t("settings.server.remove_server"),
            Self::CreateProfile => t("settings.chrome.new_profile"),
            Self::RegenerateProfileKey(_) => t("settings.server.regen_key"),
            Self::EditProfile(_) => t("settings.server.edit_profile"),
            Self::DeleteProfile(_) => t("settings.server.delete_profile"),
            Self::CreateKey => t("settings.server.create_key"),
            Self::OpenQr => t("settings.server.enlarge_qr"),
            Self::CopyQr => t("settings.server.copy_key"),
            Self::DismissKey => t("common.dismiss"),
            Self::RevokeKey(_) => t("settings.server.revoke_key"),
            Self::AddFolder => t("settings.library.add_folder"),
            Self::Rescan => t("settings.chrome.rescan"),
            Self::RemoveFolder(_) => t("settings.chrome.remove_folder"),
            Self::OpenMetadata => t("settings.server.providers"),
            Self::ScrapeMissing => t("settings.server.scrape_missing"),
            Self::ClearCache => t("settings.server.clear_cache"),
            Self::LiveRooms => t("settings.server.live_rooms"),
            Self::TestOidc => t("settings.server.test_oidc"),
            Self::TestProxy => t("settings.server.test_proxy"),
            Self::RefreshSignIn => t("common.refresh"),
            Self::ToggleSignIn(_) => t("settings.chrome.toggle"),
            Self::EditSignIn(_) => t("common.edit"),
            Self::EditNewUserPolicy => t("settings.server.edit_default_policy"),
            Self::EditLoginProfile(_) => t("settings.server.edit_profile"),
            Self::PatchProfile { action, .. } => match action.as_bytes() {
                b"approve" => t("settings.server.approve"),
                b"unbind" => t("settings.server.unbind"),
                b"admin" => t("settings.server.toggle_admin"),
                _ => t("settings.server.toggle_login"),
            },
        }
    }
}

/// One sign-in setting shown in Settings -> Server -> Sign-in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerSignInSetting {
    /// Setting key (e.g. `"oidc_issuer"`).
    pub key: String,
    /// Display label.
    pub label: String,
    /// Current effective value (for secrets, `"set"` or `"not set"`).
    pub value: String,
    /// Whether this setting is a boolean toggle.
    pub is_bool: bool,
    /// Current boolean value when `is_bool`.
    pub bool_val: bool,
    /// `"page"` or `"environment"`.
    pub from: String,
    /// Whether editable through `PUT /api/server/signin`.
    pub writable: bool,
    /// Whether write-only secret.
    pub secret: bool,
}

/// One provider/proxy login shown in Settings -> Server -> Sign-in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerSignInLogin {
    /// Profile identifier.
    pub profile_id: String,
    /// Login name from the provider or proxy.
    pub login: String,
    /// `"oidc"`, `"proxy"`, or `""`.
    pub via: String,
    /// Whether an OIDC subject is bound.
    pub bound: bool,
    /// Whether waiting for admin approval.
    pub held: bool,
    /// Whether switched off by an admin.
    pub disabled: bool,
    /// Whether the provider granted admin on the last sign-in.
    pub provider_admin: bool,
    /// Whether the underlying profile is an admin.
    pub is_admin: bool,
    /// Effective profile role (`admin`, `user`, `kids`).
    pub role: crate::access::AccessRole,
}

/// Sign-in configuration, arrival diagnostics, proxy check, and logins on `emuserver`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerSignInInfo {
    /// Whether server key sign-in is enabled.
    pub root_sign_in: bool,
    /// Whether an admin group is configured.
    pub admins_from_provider: bool,
    /// Normalized `EMUSERVER_TRUSTED_PROXIES`.
    pub trusted_proxies: String,
    /// Peer address seen by the listener.
    pub peer: String,
    /// Whether the peer is trusted.
    pub trusted: bool,
    /// Resolved client IP.
    pub client: String,
    /// Whether the request arrived over HTTPS.
    pub https: bool,
    /// Effective public URL.
    pub public_url: String,
    /// OIDC redirect URI to register.
    pub oidc_redirect: String,
    /// Proxy check URL.
    pub proxy_check_url: String,
    /// Proxy check state (`"off"`, `"guarded"`, `"open"`, `"unreachable"`).
    pub proxy_state: String,
    /// Proxy check explanation.
    pub proxy_detail: String,
    /// Whether `EMUSERVER_PROXY_AUTH_UNCHECKED` is on.
    pub proxy_unchecked: bool,
    /// Optional status line from the last test or save.
    pub status: Option<String>,
    /// Baseline access policy applied to newly auto-created external-auth users.
    pub new_user_policy: crate::access::KeyPermissions,
    /// Where `new_user_policy` comes from (`"page"` or `"environment"`).
    pub new_user_policy_from: String,
    /// Ordered settings rows.
    pub settings: Vec<ServerSignInSetting>,
    /// Logins table.
    pub logins: Vec<ServerSignInLogin>,
}

impl Default for ServerSignInInfo {
    fn default() -> Self {
        Self {
            root_sign_in: true,
            admins_from_provider: false,
            trusted_proxies: String::new(),
            peer: String::new(),
            trusted: false,
            client: String::new(),
            https: false,
            public_url: String::new(),
            oidc_redirect: String::new(),
            proxy_check_url: String::new(),
            proxy_state: String::new(),
            proxy_detail: String::new(),
            proxy_unchecked: false,
            status: None,
            new_user_policy: crate::access::KeyPermissions::standard_user(),
            new_user_policy_from: "environment".into(),
            settings: Vec::new(),
            logins: Vec::new(),
        }
    }
}

/// Summary of one household/player profile (virtual user) on an `emuserver`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerProfileSummary {
    /// Profile identifier (e.g. `"admin"` or generated hex).
    pub id: String,
    /// Display name (e.g. `"Admin"`, `"Kids"`).
    pub name: String,
    /// Whether this profile can manage folders, scraper credentials, and profiles.
    pub is_admin: bool,
    /// Baseline access role for this virtual user (`admin`, `user`, `kids`).
    pub role: crate::access::AccessRole,
    /// Whether keys signed in as this profile can create/revoke their own child keys.
    pub can_issue_keys: bool,
    /// Baseline access policy enforced on every key under this profile.
    pub permissions: crate::access::KeyPermissions,
    /// Number of active keys bound to this profile.
    pub key_count: usize,
}

/// Summary of one `emuserver` pairing/application key shown inside Settings -> Server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerKeyInfo {
    /// Key identifier.
    pub id: String,
    /// Human-readable label.
    pub name: String,
    /// Safe non-secret prefix (e.g. `efk_ab12...`).
    pub prefix: String,
    /// Owning profile display name.
    pub profile: String,
    /// Optional client scope label (e.g. `"desktop"`, `"mobile"`, `"web"`).
    pub client: String,
    /// Creation timestamp (Unix seconds).
    pub created_at: i64,
    /// Last-used timestamp (Unix seconds), if any.
    pub last_used: Option<i64>,
    /// Optional expiration timestamp (Unix seconds).
    pub expires_at: Option<i64>,
    /// `"active"` or `"expired"`.
    pub state: String,
    /// Access role assigned to this key (`admin`, `user`, `kids`).
    pub role: crate::access::AccessRole,
    /// Whether this key can create/revoke child app keys for its own profile.
    pub can_issue_keys: bool,
    /// True for a Level 1 primary Profile Key (`is_profile_key = 1`), false for Level 2 App Keys.
    pub is_profile_key: bool,
    /// Effective permissions scoped onto this key.
    pub permissions: crate::access::KeyPermissions,
}

/// Live `emuserver` status displayed inside Settings -> Server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerInfo {
    /// Server version string.
    pub version: String,
    /// Reachable server base URL (e.g. `"http://192.168.1.50:8080"`).
    pub public_url: String,
    /// Active profile ID on this server.
    pub current_profile: String,
    /// Active profile display name.
    pub current_profile_name: String,
    /// Whether the active session/key has admin privileges.
    pub is_admin: bool,
    /// Number of games indexed across read-only folders.
    pub games: usize,
    /// Number of available `.wasm` cores.
    pub cores: usize,
    /// Configured read-only ROM directories on the server.
    pub folders: Vec<String>,
    /// Household/player profiles configured on the server.
    pub profiles: Vec<ServerProfileSummary>,
    /// Active pairing/application keys.
    pub keys: Vec<ServerKeyInfo>,
    /// Newly minted key shown once after creation.
    pub last_created_key: Option<String>,
    /// The pairing key with the address (`efk_<id>_<secret>@<url>`), for its QR code.
    pub last_created_qr: Option<String>,
    /// Browser auto-sign-in link (`<url>/#key=efk_...`) for camera QR scanning.
    pub last_created_browser_url: Option<String>,
    /// Label of the newly minted key.
    pub last_created_key_name: Option<String>,
    /// Profile name bound to the newly minted key.
    pub last_created_key_profile: Option<String>,
    /// Live scraper status summary (e.g. `"Scraping 4/20..."`).
    pub scrape_status: Option<String>,
    /// Whether IGDB credentials are configured on the server.
    pub has_igdb: bool,
    /// Whether a SteamGridDB API key is configured on the server.
    pub has_sgdb: bool,
    /// Number of entries cached locally (browser Cache API or native cache folder).
    pub cache_entries: usize,
    /// Total bytes cached locally across cores, ROMs, and artwork.
    pub cache_bytes: u64,
    /// Cached core bytes.
    pub cache_cores_bytes: u64,
    /// Cached ROM bytes.
    pub cache_roms_bytes: u64,
    /// Cached artwork bytes.
    pub cache_art_bytes: u64,
    /// Sign-in configuration, diagnostics, and logins (admin only).
    pub signin: Option<ServerSignInInfo>,
    /// Active access role for the current server session (`admin`, `user`, `kids`).
    pub role: crate::access::AccessRole,
    /// Whether the current session/key can issue and revoke child keys for its own profile.
    pub can_issue_keys: bool,
    /// Effective permissions for the current server session.
    pub permissions: crate::access::KeyPermissions,
    /// Canonical game keys currently in the server's Kids catalog.
    pub kids_games: Vec<String>,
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
    /// Counts of local games by identification state: `(verified, name_matched, manual, unidentified)`.
    pub id_counts: (usize, usize, usize, usize),
    /// Systems that currently have at least one game in the library.
    pub owned_systems: Vec<usize>,
    /// REG-Vault requests made today (UTC).
    pub regvault_today: u32,
    /// REG-Vault daily ceiling (1,000).
    pub regvault_limit: u32,
    /// Snapshot of automatic dynamic core downloads & installed versions.
    pub core_snapshot: crate::cores::UpdateSnapshot,
    /// Active background library rescan or metadata/artwork scrape notification banner.
    pub scan_banner: Option<crate::meta_ui::ScanBanner>,
    /// Live status of a user-triggered local or server library rescan.
    pub rescan_notice: Option<crate::meta_ui::RescanNotice>,
    /// Animation phase in seconds for an active rescan spinner.
    pub rescan_phase_secs: f32,
    /// Saved compatibility/bug reports waiting to be filed on GitHub.
    pub pending_reports: Vec<crate::report::PendingReport>,
    /// Names of changed frontend settings that require restarting the app to take full effect.
    pub restart_required: Vec<String>,
    /// Map of canonical game IDs (and ROM stems) to clean display titles from the library.
    pub game_titles: HashMap<String, String>,
    /// `true` when running connected to `emuserver` (exposes the Server admin category).
    pub server_mode: bool,
    /// Live `emuserver` status, folders, and pairing keys for Settings -> Server.
    pub server_info: ServerInfo,
}

/// Input field inside the manual Server Key sign-in modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerPairField {
    /// Server base URL (optional when the key field already holds `@host`, `#key=`, or `emuforge://pair?`).
    Url,
    /// Server key (`efr_...` / `efk_...`) or full pairing string.
    Key,
}

/// Modal state for manual server key entry and initial key authentication feedback.
#[derive(Clone, Debug)]
pub struct ServerPairPrompt {
    /// Server address input buffer (e.g. `http://192.168.1.50:8080`).
    pub url: String,
    /// Server key or full pairing string buffer (`efr_...`, `efk_...`, `efk_...@host`).
    pub key: String,
    /// Active text input (`None` = bottom action buttons focused).
    pub field: Option<ServerPairField>,
    /// Focused bottom button when `field` is `None` (`0=Paste`, `1=Cancel`, `2=Sign In`, `3=Scan QR` on Android).
    pub button: usize,
    /// Whether the server key field is revealed in plaintext.
    pub reveal_key: bool,
    /// Whether an authentication request is currently in flight.
    pub busy: bool,
    /// Live status line while authenticating.
    pub status: Option<String>,
    /// Inline validation or authentication error.
    pub error: Option<String>,
    /// Monotonic timestamp when auth started (drives the loading spinner).
    pub started_at: Option<forge_app::clock::Instant>,
}

impl Default for ServerPairPrompt {
    fn default() -> Self {
        Self::new()
    }
}

impl ServerPairPrompt {
    /// Opens a blank server key prompt focused on the server key field.
    #[must_use]
    pub fn new() -> Self {
        Self {
            url: String::new(),
            key: String::new(),
            field: Some(ServerPairField::Key),
            button: 2,
            reveal_key: false,
            busy: false,
            status: None,
            error: None,
            started_at: None,
        }
    }

    /// Parses pasted text into the URL and Server Key inputs intelligently.
    pub fn apply_paste(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            self.error = Some("Clipboard is empty".into());
            return;
        }
        self.error = None;
        if let Ok(spec) = crate::qr::parse_pairing(trimmed) {
            self.url = spec.url;
            self.key = spec.key;
            self.field = Some(ServerPairField::Key);
            return;
        }
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            self.url = trimmed.to_owned();
            self.field = Some(ServerPairField::Key);
            return;
        }
        match self.field {
            Some(ServerPairField::Url) => self.url = trimmed.to_owned(),
            _ => self.key = trimmed.to_owned(),
        }
    }

    /// Builds a normalized pairing string from the manual inputs, or explains what is missing.
    pub fn pairing_string(&self) -> Result<String, String> {
        let raw_key = self.key.trim();
        let raw_url = self.url.trim();
        if crate::qr::parse_pairing(raw_key).is_ok() {
            return Ok(raw_key.to_owned());
        }
        if crate::qr::parse_pairing(raw_url).is_ok() {
            return Ok(raw_url.to_owned());
        }
        if raw_key.is_empty() {
            return Err("Enter your server key (efr_... or efk_...) or a pairing link.".into());
        }
        if raw_url.is_empty() {
            return Err(
                "Enter the server address (for example http://192.168.1.50:8080) or paste key@host."
                    .into(),
            );
        }
        let combined = crate::qr::pairing_text(raw_key, raw_url);
        crate::qr::parse_pairing(&combined)?;
        Ok(combined)
    }

    /// Marks an authentication request as in flight with a live spinner status.
    pub fn begin_auth(&mut self, status: impl Into<String>) {
        self.busy = true;
        self.error = None;
        self.status = Some(status.into());
        self.started_at = Some(forge_app::clock::Instant::now());
    }

    /// Stops the loading state and records an optional inline error.
    pub fn finish_error(&mut self, error: impl Into<String>) {
        self.busy = false;
        self.status = None;
        self.started_at = None;
        self.error = Some(error.into());
    }

    /// Seconds elapsed since auth started (0.0 when idle).
    #[must_use]
    pub fn elapsed_secs(&self) -> f32 {
        self.started_at.map_or(0.0, |t| t.elapsed().as_secs_f32())
    }
}

/// Text field focused inside the scoped Create Key modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateKeyField {
    /// Human-readable key label.
    Name,
    /// Optional comma-separated allowed system folder IDs (empty = all systems).
    Systems,
}

/// Text field focused inside the Profile Settings (create / edit) modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileEditField {
    /// Profile display name.
    Name,
    /// Optional comma-separated allowed system folder IDs (empty = all systems).
    Systems,
}

/// Target being created or edited inside [`ProfileEditPrompt`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileEditTarget {
    /// Creating a new virtual-user profile.
    Create,
    /// Editing an existing virtual-user profile by ID.
    Profile(String),
    /// Editing the default access policy for newly auto-created external-auth users.
    NewUserDefault,
}

/// Modal state for creating or editing a virtual-user profile and its policy.
#[derive(Clone, Debug)]
pub struct ProfileEditPrompt {
    /// Target being created or edited.
    pub target: ProfileEditTarget,
    /// True when editing `NewUserDefault` and a page override is currently saved (can reset to env).
    pub can_reset_default: bool,
    /// True for the built-in `"admin"` profile (cannot be demoted or restricted).
    pub is_builtin_admin: bool,
    /// Active key count under this profile (for `"Revoke Keys (N)"`).
    pub key_count: usize,
    /// Profile display name.
    pub name: String,
    /// Profile role (`admin`, `user`, `kids`).
    pub role: crate::access::AccessRole,
    /// Whether this profile may create and manage its own child keys.
    pub can_issue_keys: bool,
    /// Optional comma-separated allowed system folder IDs. Empty = all systems.
    pub systems: String,
    /// Whether browser sign-in is permitted.
    pub allow_web: bool,
    /// Whether native app sign-in is permitted.
    pub allow_app: bool,
    /// Whether server streaming is permitted.
    pub allow_stream: bool,
    /// Whether ROM downloading is permitted.
    pub allow_download: bool,
    /// Whether co-op / multiplayer rooms are permitted.
    pub allow_multiplayer: bool,
    /// Whether syncing saves and savestates with the server is permitted (`false` = local only).
    pub allow_save_sync: bool,
    /// Kids savestates toggle.
    pub kids_allow_save_states: bool,
    /// Kids save delete toggle.
    pub kids_allow_save_delete: bool,
    /// Kids list edit toggle.
    pub kids_allow_favorites_edit: bool,
    /// Kids Settings access toggle.
    pub kids_allow_settings: bool,
    /// Focused text input field (`None` = navigating controls).
    pub field: Option<ProfileEditField>,
    /// Inline validation error.
    pub error: Option<String>,
}

impl ProfileEditPrompt {
    /// Opens a fresh modal for creating a new virtual-user profile.
    #[must_use]
    pub fn new_create() -> Self {
        Self {
            target: ProfileEditTarget::Create,
            can_reset_default: false,
            is_builtin_admin: false,
            key_count: 0,
            name: String::new(),
            role: crate::access::AccessRole::User,
            can_issue_keys: false,
            systems: String::new(),
            allow_web: true,
            allow_app: true,
            allow_stream: true,
            allow_download: true,
            allow_multiplayer: true,
            allow_save_sync: true,
            kids_allow_save_states: true,
            kids_allow_save_delete: false,
            kids_allow_favorites_edit: false,
            kids_allow_settings: false,
            field: Some(ProfileEditField::Name),
            error: None,
        }
    }

    /// Opens the modal pre-populated with an existing server profile's policy.
    #[must_use]
    pub fn from_profile(prof: &ServerProfileSummary) -> Self {
        let p = &prof.permissions;
        let role = if prof.is_admin { crate::access::AccessRole::Admin } else { prof.role };
        let systems = p.allowed_systems.as_ref().map(|list| list.join(", ")).unwrap_or_default();
        let kids = p.kids.clone().unwrap_or_default();
        Self {
            target: ProfileEditTarget::Profile(prof.id.clone()),
            can_reset_default: false,
            is_builtin_admin: prof.id == "admin",
            key_count: prof.key_count,
            name: prof.name.clone(),
            role,
            can_issue_keys: prof.is_admin || prof.can_issue_keys || p.can_issue_keys,
            systems,
            allow_web: p.allow_web,
            allow_app: p.allow_app,
            allow_stream: p.allow_stream,
            allow_download: p.allow_download,
            allow_multiplayer: p.allow_multiplayer,
            allow_save_sync: p.allow_save_sync,
            kids_allow_save_states: kids.allow_save_states,
            kids_allow_save_delete: kids.allow_save_delete,
            kids_allow_favorites_edit: kids.allow_favorites_edit,
            kids_allow_settings: kids.allow_settings,
            field: Some(ProfileEditField::Name),
            error: None,
        }
    }

    /// Opens the modal pre-populated with the default policy for newly auto-created external users.
    #[must_use]
    pub fn from_new_user_default(policy: &crate::access::KeyPermissions, from_page: bool) -> Self {
        let role = if policy.role == crate::access::AccessRole::Admin {
            crate::access::AccessRole::User
        } else {
            policy.role
        };
        let systems =
            policy.allowed_systems.as_ref().map(|list| list.join(", ")).unwrap_or_default();
        let kids = policy.kids.clone().unwrap_or_default();
        Self {
            target: ProfileEditTarget::NewUserDefault,
            can_reset_default: from_page,
            is_builtin_admin: false,
            key_count: 0,
            name: String::new(),
            role,
            can_issue_keys: policy.can_issue_keys,
            systems,
            allow_web: policy.allow_web,
            allow_app: policy.allow_app,
            allow_stream: policy.allow_stream,
            allow_download: policy.allow_download,
            allow_multiplayer: policy.allow_multiplayer,
            allow_save_sync: policy.allow_save_sync,
            kids_allow_save_states: kids.allow_save_states,
            kids_allow_save_delete: kids.allow_save_delete,
            kids_allow_favorites_edit: kids.allow_favorites_edit,
            kids_allow_settings: kids.allow_settings,
            field: None,
            error: None,
        }
    }

    /// Returns the existing profile ID if editing an existing profile.
    #[must_use]
    pub fn profile_id(&self) -> Option<&str> {
        match &self.target {
            ProfileEditTarget::Profile(id) => Some(id.as_str()),
            ProfileEditTarget::Create | ProfileEditTarget::NewUserDefault => None,
        }
    }

    /// Whether this modal edits the default policy for newly auto-created external users.
    #[must_use]
    pub const fn is_new_user_default(&self) -> bool {
        matches!(self.target, ProfileEditTarget::NewUserDefault)
    }

    /// Updates role and applies sensible capability defaults (preserving built-in admin).
    pub fn set_role(&mut self, role: crate::access::AccessRole) {
        if self.is_builtin_admin {
            self.role = crate::access::AccessRole::Admin;
            return;
        }
        if self.is_new_user_default() && role == crate::access::AccessRole::Admin {
            return;
        }
        self.role = role;
        match role {
            crate::access::AccessRole::Admin => {
                self.can_issue_keys = true;
                self.allow_web = true;
                self.allow_app = true;
                self.allow_stream = true;
                self.allow_download = true;
                self.allow_multiplayer = true;
                self.allow_save_sync = true;
            }
            crate::access::AccessRole::User => {
                self.allow_web = true;
                self.allow_app = true;
                self.allow_stream = true;
                self.allow_download = true;
                self.allow_multiplayer = true;
            }
            crate::access::AccessRole::Kids => {
                self.can_issue_keys = false;
                self.allow_stream = true;
                self.allow_download = false;
                self.allow_multiplayer = false;
                self.kids_allow_save_states = true;
                self.kids_allow_save_delete = false;
                self.kids_allow_favorites_edit = false;
                self.kids_allow_settings = false;
            }
        }
    }

    /// Toggles capability switch `idx`.
    pub fn toggle(&mut self, idx: usize) {
        if self.is_builtin_admin {
            return;
        }
        match idx {
            0 => self.can_issue_keys = !self.can_issue_keys,
            1 => self.allow_web = !self.allow_web,
            2 => self.allow_app = !self.allow_app,
            3 => self.allow_stream = !self.allow_stream,
            4 => self.allow_download = !self.allow_download,
            5 => self.allow_multiplayer = !self.allow_multiplayer,
            6 => self.allow_save_sync = !self.allow_save_sync,
            9 => self.kids_allow_save_states = !self.kids_allow_save_states,
            10 => self.kids_allow_save_delete = !self.kids_allow_save_delete,
            11 => self.kids_allow_favorites_edit = !self.kids_allow_favorites_edit,
            _ => self.kids_allow_settings = !self.kids_allow_settings,
        }
    }

    fn parsed_systems(&self) -> Option<Vec<String>> {
        let parsed: Vec<String> = self
            .systems
            .split([',', ' '])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        if parsed.is_empty() { None } else { Some(parsed) }
    }

    fn build_kids(&self) -> Option<crate::access::KidsConfig> {
        (self.role == crate::access::AccessRole::Kids).then_some(crate::access::KidsConfig {
            allow_favorites_edit: self.kids_allow_favorites_edit,
            allow_save_delete: self.kids_allow_save_delete,
            allow_save_states: self.kids_allow_save_states,
            allow_settings: self.kids_allow_settings,
        })
    }

    /// Converts the modal into a [`crate::access::CreateProfileRequest`].
    pub fn build_create_request(&self) -> Result<crate::access::CreateProfileRequest, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Enter a profile name (for example Kids, Living Room, or Alex).".into());
        }
        let kids = self.build_kids();
        let is_admin = self.role == crate::access::AccessRole::Admin;
        Ok(crate::access::CreateProfileRequest {
            name: name.to_owned(),
            is_admin: Some(is_admin),
            role: Some(self.role),
            can_issue_keys: Some(is_admin || self.can_issue_keys),
            allow_web: Some(self.allow_web),
            allow_app: Some(self.allow_app),
            allow_stream: Some(self.allow_stream),
            allow_download: Some(self.allow_download),
            allow_multiplayer: Some(self.allow_multiplayer),
            allow_save_sync: Some(self.allow_save_sync),
            allowed_systems: Some(self.parsed_systems()),
            kids,
        })
    }

    /// Converts the modal into an [`crate::access::UpdateProfileRequest`].
    pub fn build_update_request(&self) -> Result<crate::access::UpdateProfileRequest, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Enter a profile name.".into());
        }
        if self.is_builtin_admin {
            return Ok(crate::access::UpdateProfileRequest {
                name: Some(name.to_owned()),
                ..crate::access::UpdateProfileRequest::default()
            });
        }
        let kids = self.build_kids();
        let is_admin = self.role == crate::access::AccessRole::Admin;
        Ok(crate::access::UpdateProfileRequest {
            name: Some(name.to_owned()),
            is_admin: Some(is_admin),
            role: Some(self.role),
            can_issue_keys: Some(is_admin || self.can_issue_keys),
            allow_web: Some(self.allow_web),
            allow_app: Some(self.allow_app),
            allow_stream: Some(self.allow_stream),
            allow_download: Some(self.allow_download),
            allow_multiplayer: Some(self.allow_multiplayer),
            allow_save_sync: Some(self.allow_save_sync),
            allowed_systems: Some(self.parsed_systems()),
            kids,
        })
    }

    /// Converts the modal into a [`crate::access::KeyPermissions`] for `new_user_policy`.
    #[must_use]
    pub fn build_new_user_policy(&self) -> crate::access::KeyPermissions {
        let role = if self.role == crate::access::AccessRole::Admin {
            crate::access::AccessRole::User
        } else {
            self.role
        };
        crate::access::KeyPermissions {
            role,
            can_issue_keys: self.can_issue_keys,
            allow_web: self.allow_web,
            allow_app: self.allow_app,
            allow_stream: self.allow_stream,
            allow_download: self.allow_download,
            allow_multiplayer: self.allow_multiplayer,
            allow_save_sync: self.allow_save_sync,
            allowed_systems: self.parsed_systems(),
            kids: (role == crate::access::AccessRole::Kids).then_some(crate::access::KidsConfig {
                allow_favorites_edit: self.kids_allow_favorites_edit,
                allow_save_delete: self.kids_allow_save_delete,
                allow_save_states: self.kids_allow_save_states,
                allow_settings: self.kids_allow_settings,
            }),
        }
    }
}

/// Modal state for creating a Level 2 scoped App Key under the currently signed-in profile.
#[derive(Clone, Debug)]
pub struct CreateKeyPrompt {
    /// Display name of the currently signed-in profile shown in the modal.
    pub profile_name: String,
    /// Upper-bound policy enforced on this app key (signed-in profile/session permissions).
    pub policy_cap: Option<crate::access::KeyPermissions>,
    /// Key display name.
    pub name: String,
    /// Selected role.
    pub role: crate::access::AccessRole,
    /// Whether this key may issue its own child keys (only when permitted by `policy_cap`).
    pub can_issue_keys: bool,
    /// Optional comma-separated allowed systems (e.g. `"nes, snes"`). Empty = all.
    pub systems: String,
    /// Whether browser sign-in is permitted.
    pub allow_web: bool,
    /// Whether native app sign-in is permitted.
    pub allow_app: bool,
    /// Whether streaming is permitted.
    pub allow_stream: bool,
    /// Whether downloading is permitted.
    pub allow_download: bool,
    /// Whether multiplayer rooms are permitted.
    pub allow_multiplayer: bool,
    /// Whether syncing saves and savestates with the server is permitted (`false` = local only).
    pub allow_save_sync: bool,
    /// Whether savestates are permitted for a Kids app key.
    pub kids_allow_save_states: bool,
    /// Whether save deletion is permitted for a Kids app key.
    pub kids_allow_save_delete: bool,
    /// Whether editing the Kids list is permitted for a Kids app key.
    pub kids_allow_favorites_edit: bool,
    /// Whether Settings access is permitted for a Kids app key.
    pub kids_allow_settings: bool,
    /// Focused text input field (`None` = navigating controls).
    pub field: Option<CreateKeyField>,
    /// Inline error message.
    pub error: Option<String>,
}

impl Default for CreateKeyPrompt {
    fn default() -> Self {
        Self::new()
    }
}

impl CreateKeyPrompt {
    /// Opens a fresh scoped app key creation prompt.
    #[must_use]
    pub fn new() -> Self {
        Self {
            profile_name: String::new(),
            policy_cap: None,
            name: String::new(),
            role: crate::access::AccessRole::User,
            can_issue_keys: false,
            systems: String::new(),
            allow_web: true,
            allow_app: true,
            allow_stream: true,
            allow_download: true,
            allow_multiplayer: true,
            allow_save_sync: true,
            kids_allow_save_states: true,
            kids_allow_save_delete: false,
            kids_allow_favorites_edit: false,
            kids_allow_settings: false,
            field: Some(CreateKeyField::Name),
            error: None,
        }
    }

    /// Opens a Level 2 scoped App Key modal bounded strictly by the signed-in profile's policy.
    #[must_use]
    pub fn for_current_profile(profile_name: String, cap: crate::access::KeyPermissions) -> Self {
        let mut p = Self::new();
        p.profile_name = profile_name;
        p.policy_cap = Some(cap.clone());
        p.apply_policy(&cap);
        p
    }

    /// Applies defaults from `policy` onto this prompt's role and capability flags.
    pub fn apply_policy(&mut self, policy: &crate::access::KeyPermissions) {
        self.role = policy.role;
        self.can_issue_keys = false;
        self.allow_web = policy.allow_web;
        self.allow_app = policy.allow_app;
        self.allow_stream = policy.allow_stream;
        self.allow_download = policy.allow_download;
        self.allow_multiplayer = policy.allow_multiplayer;
        self.allow_save_sync = policy.allow_save_sync;
        self.systems =
            policy.allowed_systems.as_ref().map(|list| list.join(", ")).unwrap_or_default();
        if let Some(kids) = &policy.kids {
            self.kids_allow_save_states = kids.allow_save_states;
            self.kids_allow_save_delete = kids.allow_save_delete;
            self.kids_allow_favorites_edit = kids.allow_favorites_edit;
            self.kids_allow_settings = kids.allow_settings;
        }
    }

    /// Whether `role` is allowed under this prompt's `policy_cap`.
    #[must_use]
    pub fn allows_role(&self, role: crate::access::AccessRole) -> bool {
        self.policy_cap.as_ref().is_none_or(|cap| cap.allows_role(role))
    }

    /// Updates role and applies sensible default toggles bounded by `policy_cap`.
    pub fn set_role(&mut self, role: crate::access::AccessRole) {
        if !self.allows_role(role) {
            return;
        }
        self.role = role;
        match role {
            crate::access::AccessRole::Admin | crate::access::AccessRole::User => {
                self.allow_stream = true;
                self.allow_download = true;
                self.allow_multiplayer = true;
            }
            crate::access::AccessRole::Kids => {
                self.can_issue_keys = false;
                self.allow_stream = true;
                self.allow_download = false;
                self.allow_multiplayer = false;
                self.kids_allow_save_states = true;
                self.kids_allow_save_delete = false;
                self.kids_allow_favorites_edit = false;
                self.kids_allow_settings = false;
            }
        }
        self.clamp_to_cap();
    }

    /// Clamps every capability toggle against `policy_cap` so UI state never escalates.
    pub fn clamp_to_cap(&mut self) {
        let Some(cap) = self.policy_cap.clone() else { return };
        if !cap.allows_role(self.role) {
            self.role = cap.role;
        }
        self.can_issue_keys &= cap.can_issue_keys;
        self.allow_web &= cap.allow_web;
        self.allow_app &= cap.allow_app;
        self.allow_stream &= cap.allow_stream;
        self.allow_download &= cap.allow_download;
        self.allow_multiplayer &= cap.allow_multiplayer;
        self.allow_save_sync &= cap.allow_save_sync;
        if let Some(kids) = &cap.kids {
            self.kids_allow_save_states &= kids.allow_save_states;
            self.kids_allow_save_delete &= kids.allow_save_delete;
            self.kids_allow_favorites_edit &= kids.allow_favorites_edit;
            self.kids_allow_settings &= kids.allow_settings;
        }
    }

    /// Toggles capability `idx` while respecting `policy_cap`.
    pub fn toggle(&mut self, idx: usize) {
        match idx {
            0 => self.allow_stream = !self.allow_stream,
            1 => self.allow_download = !self.allow_download,
            2 => self.allow_multiplayer = !self.allow_multiplayer,
            3 => self.allow_save_sync = !self.allow_save_sync,
            6 => self.can_issue_keys = !self.can_issue_keys,
            7 => self.allow_web = !self.allow_web,
            8 => self.allow_app = !self.allow_app,
            9 => self.kids_allow_save_states = !self.kids_allow_save_states,
            10 => self.kids_allow_save_delete = !self.kids_allow_save_delete,
            11 => self.kids_allow_favorites_edit = !self.kids_allow_favorites_edit,
            _ => self.kids_allow_settings = !self.kids_allow_settings,
        }
        self.clamp_to_cap();
    }

    /// Converts the prompt into a wire [`crate::access::CreateKeyRequest`], strictly intersected
    /// with `policy_cap` when present so zero privilege escalation is possible.
    pub fn build_request(&self) -> Result<crate::access::CreateKeyRequest, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Enter a name for the key (for example Living Room or Kids Tablet).".into());
        }
        let parsed_systems: Vec<String> = self
            .systems
            .split([',', ' '])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_ascii_lowercase)
            .collect();
        let desired_systems = if parsed_systems.is_empty() { None } else { Some(parsed_systems) };
        let desired = crate::access::KeyPermissions {
            role: self.role,
            can_issue_keys: self.can_issue_keys,
            allow_web: self.allow_web,
            allow_app: self.allow_app,
            allow_stream: self.allow_stream,
            allow_download: self.allow_download,
            allow_multiplayer: self.allow_multiplayer,
            allow_save_sync: self.allow_save_sync,
            allowed_systems: desired_systems,
            kids: (self.role == crate::access::AccessRole::Kids).then_some(
                crate::access::KidsConfig {
                    allow_favorites_edit: self.kids_allow_favorites_edit,
                    allow_save_delete: self.kids_allow_save_delete,
                    allow_save_states: self.kids_allow_save_states,
                    allow_settings: self.kids_allow_settings,
                },
            ),
        };
        let eff = match &self.policy_cap {
            Some(cap) => cap.intersect(&desired),
            None => desired,
        };
        Ok(crate::access::CreateKeyRequest {
            name: name.to_owned(),
            profile_id: None,
            client: None,
            expires_days: None,
            role: Some(eff.role),
            can_issue_keys: Some(eff.can_issue_keys),
            allow_web: Some(eff.allow_web),
            allow_app: Some(eff.allow_app),
            allow_stream: Some(eff.allow_stream),
            allow_download: Some(eff.allow_download),
            allow_multiplayer: Some(eff.allow_multiplayer),
            allow_save_sync: Some(eff.allow_save_sync),
            allowed_systems: Some(eff.allowed_systems),
            kids: eff.kids,
        })
    }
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
    /// Whether the bottom sidebar `"Restore All Defaults"` button is currently focused.
    pub sidebar_restore_focus: bool,
    /// Focused row inside Global `Controllers` physical port tab (`0..=6`).
    pub port_row: usize,
    /// Focused item inside `Cores` (`0` = banner actions, `1..=SYSTEMS.len()` = core rows).
    pub cores_selected: usize,
    /// Focused button inside the `Cores` banner (`0` = Refresh, `1` = Check for Updates).
    pub cores_banner_col: usize,
    /// Focused section inside `Appearance` (`0` Layout, `1` Theme Mode, `2` Dynamic, `3` Emu Theme, `4` Fullscreen).
    pub appearance_section: usize,
    /// Focused emulator theme index inside `Appearance` (`0` = Default, `1..=EMULATOR_THEMES.len()`).
    pub appearance_emu_idx: usize,
    /// Focused language option index inside `Appearance` (`0` = Auto, `1..=Locale::COUNT`).
    pub appearance_lang_idx: usize,
    /// Focused control inside `Custom Theme` editor (`0..=6`).
    pub custom_theme_row: usize,
    /// The focused stop in `Metadata`'s account cards (below [`CARD_STOPS`]), or `None` in the rows.
    pub meta_card: Option<usize>,
    /// Focused item inside `About` (`0..3` links, `3..` pending reports).
    pub about_selected: usize,
    /// Focused row index inside `Category::Server`.
    pub server_row: usize,
    /// Focused button column inside the focused `Category::Server` row.
    pub server_col: usize,
    /// Selected row index on row-based pages.
    pub chosen: usize,
    /// Active confirmation dialog, if any.
    pub confirm: Option<Confirm>,
    /// Active manual Server Key / pairing modal over Settings -> Server.
    pub server_pair: Option<ServerPairPrompt>,
    /// Active scoped Create Key modal over Settings -> Server.
    pub create_key: Option<CreateKeyPrompt>,
    /// Active Profile Settings (create / edit virtual-user policy) modal over Settings -> Server.
    pub profile_edit: Option<ProfileEditPrompt>,
    /// Whether the enlarged Pair Device QR modal is open over Settings -> Server.
    pub qr_open: bool,
    /// `false` = key for the app (`efk_...@url`), `true` = browser link (`url/#key=...`).
    pub qr_browser_mode: bool,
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
    /// Editable SteamGridDB API v2 personal key buffer.
    pub sgdb_api_key: String,
    /// Whether the SteamGridDB API key is currently revealed in plaintext.
    pub sgdb_show_key: bool,
    /// Status of the latest live SteamGridDB key test: `Some((ok, message))`.
    pub sgdb_status: Option<(bool, String)>,
    /// Whether a SteamGridDB key test is currently in flight.
    pub sgdb_testing: bool,
    /// Active tab in the Controllers view.
    pub controller_tab: ControllerTab,
    /// Focused row index inside `ControllerTab::Navigation` (`0..=2` toggles, `3..13` bindings).
    pub nav_row: usize,
    /// Active input capture for rebinding a frontend [`crate::settings::NavAction`].
    pub nav_capture: Option<crate::settings::NavAction>,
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
    /// Battery saves & savestates management UI state (`Category::Saves`).
    pub saves: SavesUi,
    /// Remote markdown documentation viewer state (`Category::Docs`).
    pub docs: DocsState,
    /// How many co-op rooms are live on the servers that this device knows.
    pub live_rooms: usize,
    main_chosen: usize,
    holding: Option<String>,
}

fn count_text(count: usize) -> String {
    match count {
        0 => crate::i18n::t("settings.library.no_games").to_owned(),
        1 => crate::i18n::t("settings.library.one_game").to_owned(),
        n => crate::i18n::tf("settings.library.n_games", &[("n", &n.to_string())]),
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
        let sgdb_status = if creds.has_steamgriddb() {
            Some((true, "SteamGridDB key saved (click Verify Key to test)".into()))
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
            sidebar_restore_focus: false,
            port_row: 0,
            cores_selected: 0,
            cores_banner_col: 0,
            appearance_section: 0,
            appearance_emu_idx: 0,
            appearance_lang_idx: 0,
            custom_theme_row: 0,
            meta_card: None,
            about_selected: 0,
            server_row: 0,
            server_col: 0,
            chosen: 1,
            confirm: None,
            server_pair: None,
            create_key: None,
            profile_edit: None,
            qr_open: false,
            qr_browser_mode: false,
            said: None,
            facts,
            igdb_client_id: creds.igdb_client_id,
            igdb_client_secret: creds.igdb_client_secret,
            show_secret: false,
            igdb_focus: None,
            igdb_status,
            igdb_testing: false,
            sgdb_api_key: creds.steamgriddb_api_key,
            sgdb_show_key: false,
            sgdb_status,
            sgdb_testing: false,
            controller_tab: ControllerTab::Port(0),
            nav_row: 0,
            nav_capture: None,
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
            saves: SavesUi::default(),
            docs: DocsState::default(),
            live_rooms: 0,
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

    /// Opens the manual Server Key / pairing modal cleanly.
    pub fn open_server_pair(&mut self) {
        self.confirm = None;
        self.qr_open = false;
        self.create_key = None;
        self.profile_edit = None;
        self.igdb_focus = None;
        self.server_pair = Some(ServerPairPrompt::new());
        crate::draw::caret_reset();
    }

    /// Opens the native scoped Create Key modal cleanly.
    pub fn open_create_key(&mut self) {
        self.confirm = None;
        self.qr_open = false;
        self.server_pair = None;
        self.profile_edit = None;
        self.igdb_focus = None;
        self.create_key = Some(CreateKeyPrompt::new());
        crate::draw::caret_reset();
    }

    /// Opens the Level 2 scoped App Key modal bound strictly to the currently signed-in profile.
    pub fn open_create_app_key(&mut self) {
        self.confirm = None;
        self.qr_open = false;
        self.server_pair = None;
        self.profile_edit = None;
        self.igdb_focus = None;
        let info = &self.facts.server_info;
        let prompt = if self.facts.server_mode {
            let pname = if info.current_profile_name.is_empty() {
                if info.current_profile.is_empty() {
                    "Current Profile".to_owned()
                } else {
                    info.current_profile.clone()
                }
            } else {
                info.current_profile_name.clone()
            };
            CreateKeyPrompt::for_current_profile(pname, info.permissions.clone())
        } else {
            CreateKeyPrompt::new()
        };
        self.create_key = Some(prompt);
        crate::draw::caret_reset();
    }

    /// Opens the admin Profile Settings modal to create a new profile (`None`) or edit `Some(idx)`.
    pub fn open_profile_edit(&mut self, profile_idx: Option<usize>) {
        self.confirm = None;
        self.qr_open = false;
        self.server_pair = None;
        self.create_key = None;
        self.igdb_focus = None;
        let prompt = match profile_idx.and_then(|i| self.facts.server_info.profiles.get(i)) {
            Some(prof) => ProfileEditPrompt::from_profile(prof),
            None => ProfileEditPrompt::new_create(),
        };
        self.profile_edit = Some(prompt);
        crate::draw::caret_reset();
    }

    /// Opens the admin Profile Settings modal for the profile matching `profile_id` (used by
    /// external-auth Login rows in `Settings -> Server -> Sign-in`).
    pub fn open_profile_edit_by_id(&mut self, profile_id: &str) {
        if let Some(idx) = self.facts.server_info.profiles.iter().position(|p| p.id == profile_id) {
            self.open_profile_edit(Some(idx));
        }
    }

    /// Opens the policy modal to edit the default profile policy applied to newly auto-created
    /// external-auth users (`EMUSERVER_NEW_USER_POLICY`).
    pub fn open_new_user_policy_edit(&mut self) {
        self.confirm = None;
        self.qr_open = false;
        self.server_pair = None;
        self.create_key = None;
        self.igdb_focus = None;
        let (policy, from_page) = self.facts.server_info.signin.as_ref().map_or_else(
            || (crate::access::KeyPermissions::standard_user(), false),
            |si| (si.new_user_policy.clone(), si.new_user_policy_from == "page"),
        );
        self.profile_edit = Some(ProfileEditPrompt::from_new_user_default(&policy, from_page));
        crate::draw::caret_reset();
    }

    /// Resets the default policy for auto-created external users back to the environment setting.
    pub fn reset_new_user_policy(&mut self) -> Effect {
        self.profile_edit = None;
        Effect::ServerSaveSignIn {
            key: "new_user_policy".to_owned(),
            value: serde_json::Value::Null,
        }
    }

    /// Prompts to confirm deleting a server profile and revoking its key chain.
    pub fn ask_delete_server_profile(&mut self, id: String, name: String, key_count: usize) {
        let detail = if key_count == 1 {
            "Deletes this profile, revokes its 1 active key, and signs out active sessions.".into()
        } else if key_count > 1 {
            format!(
                "Deletes this profile, revokes all {key_count} keys under it, and signs out active sessions."
            )
        } else {
            "Removes this virtual-user profile from the server.".into()
        };
        self.confirm = Some(Confirm {
            question: format!("Delete profile \"{name}\"?"),
            detail,
            no_label: "Cancel",
            yes_label: "Delete Profile",
            yes: false,
            action: ConfirmAction::DeleteServerProfile { id, name },
        });
    }

    /// Prompts to confirm revoking a profile's current primary login key and minting a fresh one.
    pub fn ask_regenerate_server_profile_key(&mut self, id: String, name: String) {
        self.confirm = Some(Confirm {
            question: format!("Regenerate login key for \"{name}\"?"),
            detail: "Revokes this profile's current primary login key, signs out sessions using it, and generates a new login key."
                .into(),
            no_label: "Cancel",
            yes_label: "Regen Key",
            yes: false,
            action: ConfirmAction::RegenerateServerProfileKey { id },
        });
    }

    /// Prompts to confirm revoking every active key under a server profile.
    pub fn ask_revoke_server_profile_keys(&mut self, id: String, name: String, key_count: usize) {
        self.profile_edit = None;
        let detail = if key_count == 1 {
            "Revokes the 1 active key under this profile and immediately disconnects its sessions."
                .into()
        } else {
            format!(
                "Revokes all {key_count} active keys under this profile and immediately disconnects their sessions."
            )
        };
        self.confirm = Some(Confirm {
            question: format!("Revoke all keys for \"{name}\"?"),
            detail,
            no_label: "Cancel",
            yes_label: "Revoke All Keys",
            yes: false,
            action: ConfirmAction::RevokeServerProfileKeys { id },
        });
    }

    /// Validates and submits the Profile Settings modal.
    pub fn submit_profile_edit(&mut self) -> Effect {
        let Some(prompt) = &mut self.profile_edit else { return Effect::None };
        match prompt.target.clone() {
            ProfileEditTarget::Profile(id) => match prompt.build_update_request() {
                Ok(req) => {
                    self.profile_edit = None;
                    Effect::ServerUpdateProfile { id, req }
                }
                Err(err) => {
                    prompt.error = Some(err);
                    Effect::None
                }
            },
            ProfileEditTarget::Create => match prompt.build_create_request() {
                Ok(req) => {
                    self.profile_edit = None;
                    Effect::ServerCreateProfileWith(req)
                }
                Err(err) => {
                    prompt.error = Some(err);
                    Effect::None
                }
            },
            ProfileEditTarget::NewUserDefault => {
                let policy = prompt.build_new_user_policy();
                let value = serde_json::to_value(&policy).unwrap_or(serde_json::Value::Null);
                self.profile_edit = None;
                Effect::ServerSaveSignIn { key: "new_user_policy".to_owned(), value }
            }
        }
    }

    /// Validates and submits the scoped Create Key modal.
    pub fn submit_create_key(&mut self) -> Effect {
        let Some(prompt) = &mut self.create_key else { return Effect::None };
        match prompt.build_request() {
            Ok(req) => {
                self.create_key = None;
                Effect::ServerCreateKeyWith(req)
            }
            Err(err) => {
                prompt.error = Some(err);
                Effect::None
            }
        }
    }

    /// Validates and begins connecting from the manual Server Key modal.
    pub fn submit_server_pair(&mut self) -> Effect {
        let Some(prompt) = &mut self.server_pair else { return Effect::None };
        if prompt.busy {
            return Effect::None;
        }
        match prompt.pairing_string() {
            Ok(text) => {
                prompt.begin_auth("Signing in with server key...");
                Effect::ServerPairWith(text)
            }
            Err(err) => {
                prompt.error = Some(err);
                Effect::None
            }
        }
    }

    /// Switches sidebar category cleanly.
    pub fn set_category(&mut self, cat: Category, settings: &Settings) {
        let cat =
            if self.facts.android && cat == Category::Cores { Category::Library } else { cat };
        self.page = Page::Main;
        self.category = cat;
        self.sidebar_restore_focus = false;
        self.igdb_focus = None;
        self.touch_fullscreen = false;
        self.custom_theme_open = false;
        self.confirm = None;
        self.server_pair = None;
        self.create_key = None;
        self.profile_edit = None;
        self.said = None;
        self.controller_editor.capture = None;
        self.nav_capture = None;
        self.nav_row = 0;
        self.core_settings.prompt = None;
        self.port_row = 0;
        self.cores_selected = 0;
        self.cores_banner_col = 0;
        self.appearance_section = 0;
        self.custom_theme_row = 0;
        self.meta_card = None;
        self.about_selected = 0;
        self.server_row = 0;
        self.server_col = 0;
        if cat == Category::Controllers {
            self.mobile_ctrl_tab_pinned = false;
            if !self.live_pads.is_empty() {
                self.mobile_ctrl_tab = MobileCtrlTab::Gamepad;
            }
        }
        if cat == Category::CoreSettings {
            self.core_settings.page = CoreSettingsPage::CoreList;
            self.core_settings.selected = 0;
            self.core_settings.action_col = 0;
            self.core_settings.touch_row = 0;
        }
        if cat == Category::Saves {
            self.saves.page = SavesPage::CoreList;
            self.saves.selected = 0;
            self.saves.action_col = 0;
            self.saves.picker = None;
            if self.uses_server_saves() {
                self.saves.asks.push(SaveAsk::All);
            }
        }
        if cat == Category::Docs {
            self.docs.reader_btn = None;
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

    /// Goes to the next of the system's controllers, or of what else its layout has.
    pub fn next_touch_pad(&mut self, what: crate::mobile::TouchChoice) {
        what.turn(&mut self.touch_layout);
        self.touch_selected = None;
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
            let default_r = self.touch_layout.usual_bezel(self.touch_orient);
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
            let under = self.core_settings.store.under(&target);
            let system = &self.touch_layout.system;
            let under = core_settings::resolve_launch_touch(&under, &self.facts.data, system);
            let own = (text != under.to_text()).then_some(text);
            if let Some(data) = self.core_settings.store.target_data_mut(&target) {
                data.touch_layout = own;
                if let ProfileTarget::Game { game_id, .. } = &target {
                    self.core_settings.store.prune_game_if_default(game_id);
                }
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

    /// Returns `SYSTEMS` indices sorted alphabetically by console display name, matching how both
    /// desktop and mobile Cores menus render them.
    #[must_use]
    pub fn ordered_core_indices(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..SYSTEMS.len()).collect();
        order.sort_by(|&a, &b| {
            SYSTEMS[a]
                .name
                .to_ascii_lowercase()
                .cmp(&SYSTEMS[b].name.to_ascii_lowercase())
                .then_with(|| a.cmp(&b))
        });
        order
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
        self.core_settings.selected = 1; // Focus Default profile by default (row 0 = + New Profile)
        self.core_settings.action_col = 0;
        self.controller_editor.cancel_capture(None);
        self.touch_fullscreen = false;
        self.sidebar_focus = false;
        self.said = None;
    }

    /// Whether the player decides which releases of the cores there are: not on Android, whose app
    /// has them in it, and on a server only its admin.
    pub fn chooses_cores(&self) -> bool {
        let servers = cfg!(target_family = "wasm");
        !self.facts.android && (!servers || self.facts.server_info.is_admin)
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
        {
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
            // A volume does not go from silent to its loudest.
            let next = item.values.step(cur, up, item.values.slide(setting_name, cur).is_none());
            let persisted = item.values.format_persisted(next);
            let store = &mut self.core_settings.store;
            if let Some(data) = store.target_data_mut(&target) {
                data.settings.insert(setting_name.to_owned(), persisted);
                store.settle(&target, core_settings::defaults_of(&defs));
                let _ = store.save(&self.facts.data, &emulator);
            }
        }
    }

    /// Slides the volume at visible index `idx` to `at`, from 0 to 1. It is kept when it is let go.
    pub fn slide_profile_setting(&mut self, idx: usize, at: f32, keep: bool) {
        let CoreSettingsPage::Edit { emulator, target, tab, .. } = self.core_settings.page.clone()
        else {
            return;
        };
        let Some(found) = crate::cores::loaded(&emulator) else { return };
        let Ok(core) = found.core() else { return };
        let dir = core_settings::core_data_dir(&self.facts.data, self.facts.android, &emulator);
        let defs = core_settings::settings_for_emulator(core.emulator, Some(&dir));
        let Some(cat) = tab.setting_category() else { return };
        let resolved = self.core_settings.store.resolve_for_target(&target);
        let visible = core_settings::visible_items_for_category(&emulator, &defs, cat, &resolved);
        let Some(item) = visible.get(idx) else { return };
        let Some(value) = item.values.slid(&item.name, at) else { return };
        self.core_settings.selected = idx;
        self.sidebar_focus = false;
        let store = &mut self.core_settings.store;
        if let Some(data) = store.target_data_mut(&target) {
            data.settings.insert(item.name.clone(), item.values.format_persisted(value));
            if keep {
                store.settle(&target, core_settings::defaults_of(&defs));
                let _ = store.save(&self.facts.data, &emulator);
            }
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
        let under = self.core_settings.store.under(&target);
        let dir = core_settings::core_data_dir(&self.facts.data, self.facts.android, &emulator);
        let under = core_settings::resolve_launch_controls(&under, Some(&dir));
        let own = self.controller_editor.controls_unlike(under.as_deref());
        if let Some(data) = self.core_settings.store.target_data_mut(&target) {
            data.controls = own;
            if let ProfileTarget::Game { game_id, .. } = &target {
                self.core_settings.store.prune_game_if_default(game_id);
            }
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
        let osk_cursor = (self.controller_editor.mode == ControlUiMode::Gamepad).then_some((1, 0));
        self.core_settings.prompt =
            Some(ProfileNamePrompt { kind, text: initial.to_owned(), error: None, osk_cursor });
        self.sidebar_focus = false;
        crate::draw::caret_reset();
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

    /// Prompts to restore the currently open profile/default/game target back to defaults.
    pub fn ask_reset_profile_target(&mut self) {
        let CoreSettingsPage::Edit { emulator, display_name, target, .. } =
            self.core_settings.page.clone()
        else {
            return;
        };
        let (question, detail) = match &target {
            ProfileTarget::Default => (
                format!("Restore {display_name} Default to factory defaults?"),
                "Resets all settings, controller bindings, and touch layout overrides in this core's Default profile back to factory defaults.".into(),
            ),
            ProfileTarget::Named(name) => (
                format!("Restore profile \"{name}\" to defaults?"),
                "Clears all custom settings, controller bindings, and touch layout overrides in this profile so it inherits from the core's Default profile.".into(),
            ),
            ProfileTarget::Game { title, game_id } => {
                let lbl = if title.is_empty() { game_id.as_str() } else { title.as_str() };
                (
                    format!("Restore \"{lbl}\" to profile defaults?"),
                    "Clears this game's isolated custom settings, controller bindings, and touch layout overrides.".into(),
                )
            }
        };
        self.confirm = Some(Confirm {
            question,
            detail,
            no_label: "Cancel",
            yes_label: "Restore Defaults",
            yes: false,
            action: ConfirmAction::ResetProfileTarget { emulator, target },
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

    /// Steps one level up inside `Category::Saves`. Returns `true` if handled.
    pub fn back_saves(&mut self) -> bool {
        if self.saves.picker.take().is_some() {
            return true;
        }
        match self.saves.page.clone() {
            SavesPage::GameDetail { emulator, display_name, core_dir, .. } => {
                self.saves.page = SavesPage::CoreGames { emulator, display_name, core_dir };
                self.saves.selected = usize::from(!self.facts.android);
                self.saves.action_col = 0;
                true
            }
            SavesPage::CoreGames { .. } => {
                self.saves.page = SavesPage::CoreList;
                self.saves.selected = usize::from(!self.facts.android);
                self.saves.action_col = 0;
                true
            }
            SavesPage::CoreList => false,
        }
    }

    /// Handles a click/tap action inside the Global `Saves` view.
    pub fn apply_saves_hit(&mut self, hit: SavesHit) -> Effect {
        self.sidebar_focus = false;
        self.said = None;
        match hit {
            SavesHit::OpenServerGame(at) => {
                self.saves.selected = at;
                let game = self.saves.server.as_ref().and_then(|all| all.as_ref().ok()?.get(at));
                match game.map(|game| (game.file.clone(), game.name.clone())) {
                    Some((Some(file), name)) => {
                        let picker = SavePicker::new(file, name);
                        self.saves.asks.push(picker.ask());
                        self.saves.picker = Some(picker);
                    }
                    Some((None, _)) => {
                        self.said = Some("Its game is not on the server any more".into());
                    }
                    None => {}
                }
                Effect::None
            }
            SavesHit::Picker(hit) => {
                let flow = self.saves.picker.as_mut().map(|picker| picker.hit(hit));
                self.save_flow(flow);
                Effect::None
            }
            SavesHit::OpenDataFolder => Effect::OpenFolder(self.facts.data.clone()),
            SavesHit::OpenCoreFolder => match &self.saves.page {
                SavesPage::CoreGames { core_dir, .. } | SavesPage::GameDetail { core_dir, .. } => {
                    Effect::OpenFolder(core_dir.clone())
                }
                SavesPage::CoreList => Effect::OpenFolder(self.facts.data.clone()),
            },
            SavesHit::OpenCore(idx) => {
                let cores = crate::saves::scan_cores(
                    &self.facts.data,
                    self.facts.android,
                    &self.facts.game_titles,
                );
                if let Some(c) = cores.get(idx) {
                    self.saves.page = SavesPage::CoreGames {
                        emulator: c.emulator,
                        display_name: c.display_name,
                        core_dir: c.core_dir.clone(),
                    };
                    self.saves.selected = usize::from(!self.facts.android);
                    self.saves.action_col = 0;
                }
                Effect::None
            }
            SavesHit::OpenGame(idx) => {
                if let SavesPage::CoreGames { emulator, display_name, core_dir } =
                    self.saves.page.clone()
                {
                    let games = crate::saves::scan_core_games_in_dir(
                        &core_dir,
                        &self.facts.data,
                        emulator,
                        &self.facts.game_titles,
                    );
                    if let Some(g) = games.get(idx) {
                        self.saves.page = SavesPage::GameDetail {
                            emulator,
                            display_name,
                            core_dir,
                            game_id: g.game_id.clone(),
                            title: g.title.clone(),
                            tab: if g.save_path.is_some()
                                || g.backup_count > 0
                                || g.state_count == 0
                            {
                                SavesTab::BatterySaves
                            } else {
                                SavesTab::SaveStates
                            },
                        };
                        self.saves.selected = 0;
                        self.saves.action_col = 0;
                    }
                }
                Effect::None
            }
            SavesHit::Back => {
                self.back_saves();
                Effect::None
            }
            SavesHit::Tab(tab) => {
                if let SavesPage::GameDetail { tab: cur, .. } = &mut self.saves.page {
                    *cur = tab;
                    self.saves.selected = if tab == SavesTab::SaveStates { 1 } else { 0 };
                    self.saves.action_col = 0;
                }
                Effect::None
            }
            SavesHit::CreateBackup => {
                if let SavesPage::GameDetail { emulator, core_dir, game_id, title, .. } =
                    self.saves.page.clone()
                {
                    let games = crate::saves::scan_core_games_in_dir(
                        &core_dir,
                        &self.facts.data,
                        emulator,
                        &self.facts.game_titles,
                    );
                    if let Some(path) =
                        games.into_iter().find(|g| g.game_id == game_id).and_then(|g| g.save_path)
                    {
                        match std::fs::read(&path)
                            .map_err(|e| format!("cannot read save: {e}"))
                            .and_then(|b| crate::saves::create_backup(&core_dir, &game_id, &b))
                        {
                            Ok(_) => self.said = Some(format!("Created backup for \"{title}\"")),
                            Err(e) => self.said = Some(e),
                        }
                    } else {
                        self.said = Some("No active battery save file to back up".into());
                    }
                }
                Effect::None
            }
            SavesHit::ExportActiveSave => {
                if let SavesPage::GameDetail { emulator, core_dir, game_id, title, .. } =
                    self.saves.page.clone()
                {
                    let games = crate::saves::scan_core_games_in_dir(
                        &core_dir,
                        &self.facts.data,
                        emulator,
                        &self.facts.game_titles,
                    );
                    if let Some(path) =
                        games.into_iter().find(|g| g.game_id == game_id).and_then(|g| g.save_path)
                    {
                        match std::fs::read(&path)
                            .map_err(|e| format!("cannot read save: {e}"))
                            .and_then(|b| crate::saves::export_save(&core_dir, &title, "srm", &b))
                        {
                            Ok(dest) => {
                                self.said = Some(format!("Exported save to {}", dest.display()));
                            }
                            Err(e) => self.said = Some(e),
                        }
                    } else {
                        self.said = Some("No active battery save file to export".into());
                    }
                }
                Effect::None
            }
            SavesHit::DeleteActiveSave => {
                if let SavesPage::GameDetail { emulator, core_dir, game_id, title, .. } =
                    self.saves.page.clone()
                {
                    let games = crate::saves::scan_core_games_in_dir(
                        &core_dir,
                        &self.facts.data,
                        emulator,
                        &self.facts.game_titles,
                    );
                    if let Some(path) =
                        games.into_iter().find(|g| g.game_id == game_id).and_then(|g| g.save_path)
                    {
                        self.confirm = Some(Confirm {
                            question: format!("Delete battery save for \"{title}\"?"),
                            detail: "Removes the active in-game save file from disk. Existing backups and savestates stay untouched.".into(),
                            no_label: "Keep",
                            yes_label: "Delete Save",
                            yes: false,
                            action: ConfirmAction::DeleteActiveSave { path, title },
                        });
                    }
                }
                Effect::None
            }
            SavesHit::RestoreBackup(idx) => {
                if let SavesPage::GameDetail { emulator, core_dir, game_id, title, .. } =
                    self.saves.page.clone()
                {
                    let backups = crate::saves::list_backups(&core_dir, &game_id);
                    if let Some(b) = backups.get(idx) {
                        let games = crate::saves::scan_core_games_in_dir(
                            &core_dir,
                            &self.facts.data,
                            emulator,
                            &self.facts.game_titles,
                        );
                        let active_path = games
                            .into_iter()
                            .find(|g| g.game_id == game_id)
                            .and_then(|g| g.save_path);
                        self.confirm = Some(Confirm {
                            question: format!("Restore \"{}\" for \"{title}\"?", b.name),
                            detail: "Overwrites the active battery save (an automatic safety backup of the current save is created first).".into(),
                            no_label: "Cancel",
                            yes_label: "Restore Backup",
                            yes: false,
                            action: ConfirmAction::RestoreSaveBackup {
                                core_dir,
                                game_id,
                                active_path,
                                backup_path: b.path.clone(),
                                title,
                            },
                        });
                    }
                }
                Effect::None
            }
            SavesHit::DeleteBackup(idx) => {
                if let SavesPage::GameDetail { core_dir, game_id, .. } = self.saves.page.clone() {
                    let backups = crate::saves::list_backups(&core_dir, &game_id);
                    if let Some(b) = backups.get(idx) {
                        self.confirm = Some(Confirm {
                            question: format!("Delete backup \"{}\"?", b.name),
                            detail: "Removes this backup snapshot from disk. Your active save is not affected.".into(),
                            no_label: "Keep",
                            yes_label: "Delete",
                            yes: false,
                            action: ConfirmAction::DeleteSaveBackup {
                                path: b.path.clone(),
                                name: b.name.clone(),
                            },
                        });
                    }
                }
                Effect::None
            }
            SavesHit::ImportSave(idx) => {
                if let SavesPage::GameDetail { emulator, core_dir, game_id, title, .. } =
                    self.saves.page.clone()
                {
                    let imports = crate::saves::list_importable(&core_dir);
                    if let Some(imp) = imports.get(idx) {
                        let games = crate::saves::scan_core_games_in_dir(
                            &core_dir,
                            &self.facts.data,
                            emulator,
                            &self.facts.game_titles,
                        );
                        let active_path = games
                            .into_iter()
                            .find(|g| g.game_id == game_id)
                            .and_then(|g| g.save_path);
                        self.confirm = Some(Confirm {
                            question: format!("Import \"{}\" into \"{title}\"?", imp.name),
                            detail: "Replaces the active battery save (an automatic safety backup is created first if a save exists).".into(),
                            no_label: "Cancel",
                            yes_label: "Import Save",
                            yes: false,
                            action: ConfirmAction::ImportSaveFile {
                                core_dir,
                                game_id,
                                active_path,
                                import_path: imp.path.clone(),
                                title,
                            },
                        });
                    }
                }
                Effect::None
            }
            SavesHit::ExportState(slot) => {
                if let SavesPage::GameDetail { core_dir, game_id, title, .. } =
                    self.saves.page.clone()
                {
                    let slots = crate::saves::list_game_slots(&core_dir, &game_id);
                    if let Some(s) = slots.into_iter().find(|s| s.slot == slot) {
                        match crate::saves::export_state_slot(
                            &core_dir,
                            &title,
                            slot,
                            &s.state_path,
                        ) {
                            Ok(dest) => {
                                self.said =
                                    Some(format!("Exported slot {slot} to {}", dest.display()));
                            }
                            Err(e) => self.said = Some(e),
                        }
                    }
                }
                Effect::None
            }
            SavesHit::DeleteState(slot) => {
                if let SavesPage::GameDetail { emulator, core_dir, game_id, title, .. } =
                    self.saves.page.clone()
                {
                    self.confirm = Some(Confirm {
                        question: format!("Delete savestate Slot {slot} for \"{title}\"?"),
                        detail: "Removes the savestate, its thumbnail, and any orphaned state files from disk.".into(),
                        no_label: "Keep",
                        yes_label: "Delete Slot",
                        yes: false,
                        action: ConfirmAction::DeleteSaveState {
                            core_dir,
                            emulator,
                            game_id,
                            slot,
                        },
                    });
                }
                Effect::None
            }
            SavesHit::ClearAllStates => {
                if let SavesPage::GameDetail { emulator, core_dir, game_id, title, .. } =
                    self.saves.page.clone()
                {
                    self.confirm = Some(Confirm {
                        question: format!("Clear ALL savestates for \"{title}\"?"),
                        detail: "Deletes every savestate slot and thumbnail for this game. Battery saves and backups stay untouched.".into(),
                        no_label: "Cancel",
                        yes_label: "Clear All States",
                        yes: false,
                        action: ConfirmAction::ClearAllSaveStates {
                            core_dir,
                            emulator,
                            game_id,
                            title,
                        },
                    });
                }
                Effect::None
            }
        }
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
            CoreSettingsHit::SlideSetting(_) => {}
            CoreSettingsHit::StepSetting(idx, up) => {
                if let CoreSettingsPage::Edit { emulator, target, tab, .. } =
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
                    let defs = core_settings::settings_for_emulator(core.emulator, Some(&core_dir));
                    let resolved = self.core_settings.store.resolve_for_target(&target);
                    let items =
                        core_settings::visible_items_for_category(&emulator, &defs, cat, &resolved);
                    if let Some(item) = items.get(idx) {
                        self.core_settings.selected = idx;
                        self.step_profile_setting(&item.name, up);
                    }
                }
            }
            CoreSettingsHit::ResetSetting(idx) => {
                if let CoreSettingsPage::Edit { emulator, target, tab, .. } =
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
                    let defs = core_settings::settings_for_emulator(core.emulator, Some(&core_dir));
                    let resolved = self.core_settings.store.resolve_for_target(&target);
                    let items =
                        core_settings::visible_items_for_category(&emulator, &defs, cat, &resolved);
                    if let Some(item) = items.get(idx) {
                        self.core_settings.selected = idx;
                        self.reset_profile_setting(&item.name);
                    }
                }
            }
            CoreSettingsHit::RestoreTargetDefaults => {
                self.ask_reset_profile_target();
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
        use crate::i18n::{t, tf};
        match &self.page {
            Page::Main if self.category == Category::Appearance && self.custom_theme_open => {
                t("settings.appearance.custom_theme").into()
            }
            Page::Main if self.category == Category::CoreSettings => match &self.core_settings.page
            {
                CoreSettingsPage::CoreList => t("common.settings").into(),
                CoreSettingsPage::CoreHub { display_name, .. } => {
                    tf("settings.chrome.core_settings_for", &[("name", display_name)])
                }
                CoreSettingsPage::Edit { display_name, target, .. } => {
                    format!("{display_name} - {}", target.label())
                }
            },
            Page::Main if self.category == Category::Saves => match &self.saves.page {
                SavesPage::CoreList => t("common.settings").into(),
                SavesPage::CoreGames { display_name, .. } => {
                    tf("settings.chrome.saves_for", &[("name", display_name)])
                }
                SavesPage::GameDetail { title, .. } => {
                    tf("settings.chrome.saves_for", &[("name", title)])
                }
            },
            Page::Main if self.category == Category::Docs => match &self.docs.page {
                DocsPage::Systems => t("common.settings").into(),
                DocsPage::Topics { repo_idx } => {
                    crate::docs_viewer::doc_repos().get(*repo_idx).map_or_else(
                        || t("settings.categories.docs").into(),
                        |r| tf("settings.chrome.docs_for", &[("name", r.label)]),
                    )
                }
                DocsPage::Reader { title, .. } => {
                    tf("settings.chrome.docs_for", &[("name", title)])
                }
            },
            Page::Main => t("common.settings").into(),
            Page::BrowseRoot(_) => t("settings.chrome.choose_rom_root").into(),
            Page::Folders(system) => {
                tf("settings.chrome.override_folders", &[("system", SYSTEMS[*system].label)])
            }
            Page::Browse(system, _) => {
                tf("settings.chrome.choose_system_folder", &[("system", SYSTEMS[*system].label)])
            }
            Page::Regions => t("settings.library.region_priority").into(),
        }
    }

    /// Whether the user is currently inside a nested submenu within Settings.
    #[must_use]
    pub fn in_submenu(&self) -> bool {
        if !matches!(self.page, Page::Main) {
            return true;
        }
        if self.touch_fullscreen || self.custom_theme_open || self.core_settings.prompt.is_some() {
            return true;
        }
        if self.category == Category::CoreSettings
            && !matches!(self.core_settings.page, CoreSettingsPage::CoreList)
        {
            return true;
        }
        if self.category == Category::Saves && !matches!(self.saves.page, SavesPage::CoreList) {
            return true;
        }
        if self.category == Category::Docs && !matches!(self.docs.page, DocsPage::Systems) {
            return true;
        }
        false
    }

    /// Label shown on the top-bar Back button (`"Back"` inside submenus, `"Back to Library"` at top).
    #[must_use]
    pub fn back_button_label(&self) -> &'static str {
        if self.in_submenu() {
            crate::i18n::t("common.back")
        } else {
            crate::i18n::t("settings.chrome.back_to_library")
        }
    }

    /// Subtitle shown below the header on sub-pages.
    pub fn about(&self) -> String {
        use crate::i18n::{t, tf};
        match &self.page {
            Page::Main => String::new(),
            Page::BrowseRoot(_) => t("settings.chrome.browse_root_about").into(),
            Page::Folders(system) => {
                tf("settings.chrome.folders_about", &[("system", SYSTEMS[*system].name)])
            }
            Page::Browse(..) => String::new(),
            Page::Regions => t("settings.chrome.regions_about").into(),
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
                | Category::Saves
                | Category::Server
                | Category::Docs
                | Category::About => Vec::new(),
            },
            Page::BrowseRoot(browser) => browser_rows_root(browser),
            Page::Folders(system) => self.folder_rows(*system, settings),
            Page::Browse(_, browser) => browser_rows(browser),
            Page::Regions => self.region_rows(settings),
        }
    }

    fn library_rows(&self, settings: &Settings) -> Vec<Row> {
        use crate::i18n::{t, tf};
        let mut rows = vec![Row::heading(t("settings.library.game_folders"))];
        for place in settings.rom_roots.iter().filter(|_| !self.facts.server_mode) {
            let (label, summary) = self
                .facts
                .rom_root_summaries
                .iter()
                .find(|(p, _, _)| p == place)
                .map(|(_, l, s)| (l.clone(), s.clone()))
                .unwrap_or_else(|| {
                    (crate::places::name(place), t("settings.library.game_folder").into())
                });
            rows.push(
                Row::new(label, Kind::Folder, Act::RomRoot(place.clone()))
                    .icon(ui::FOLDER_OPEN)
                    .value(summary)
                    .detail(t("settings.library.rom_root_detail")),
            );
        }
        let server = self.facts.server_mode;
        let info = &self.facts.server_info;
        for folder in info.folders.iter().filter(|_| server) {
            rows.push(
                Row::new(folder.clone(), Kind::Fixed, Act::None)
                    .icon(ui::FOLDER_OPEN)
                    .value("on the server")
                    .detail("The server only reads it. Settings -> Server takes it from the list"),
            );
        }
        if !server || info.is_admin {
            rows.push(
                Row::new(t("settings.library.add_rom_folder"), Kind::Action, Act::AddRomRoot)
                    .icon(ui::PLUS)
                    .detail(t("settings.library.add_rom_detail")),
            );
            let rescan_val = match &self.facts.rescan_notice {
                Some(crate::meta_ui::RescanNotice::Running { .. }) => {
                    t("settings.library.scanning")
                }
                Some(crate::meta_ui::RescanNotice::Done { is_error: true, .. }) => {
                    t("common.warning")
                }
                Some(crate::meta_ui::RescanNotice::Done { is_error: false, .. }) => {
                    t("common.done")
                }
                None => "",
            };
            let mut rescan_row =
                Row::new(t("settings.library.rescan_all"), Kind::Action, Act::LookAgain)
                    .icon(ui::REFRESH)
                    .detail(t("settings.library.rescan_detail"));
            if !rescan_val.is_empty() {
                rescan_row = rescan_row.value(rescan_val);
            }
            rows.push(rescan_row);
        }
        #[cfg(not(target_family = "wasm"))]
        if !server {
            let (verified, named, manual, unid) = self.facts.id_counts;
            let total = verified + named + manual + unid;
            if total > 0 {
                let remaining = named + unid;
                let value = if remaining == 0 {
                    t("settings.library.all_verified").to_owned()
                } else {
                    tf(
                        "settings.library.n_unverified",
                        &[("n", &crate::library::format_count(remaining))],
                    )
                };
                let mut parts = Vec::new();
                if verified > 0 {
                    parts.push(format!("{} verified", crate::library::format_count(verified)));
                }
                if named > 0 {
                    parts.push(format!("{} name-matched", crate::library::format_count(named)));
                }
                if manual > 0 {
                    parts.push(format!("{} manual", crate::library::format_count(manual)));
                }
                if unid > 0 {
                    parts.push(format!("{} unidentified", crate::library::format_count(unid)));
                }
                rows.push(
                    Row::new(t("settings.library.deep_scan"), Kind::Action, Act::DeepScanLibrary)
                        .icon(ui::DATABASE)
                        .value(value)
                        .detail(format!(
                            "{} - select to verify remaining files by content hash",
                            parts.join(", ")
                        )),
                );
            }
        }
        rows.push(
            Row::new(
                t("settings.library.scan_missing_titles"),
                Kind::Action,
                Act::ScrapeSystem(None),
            )
            .icon(ui::CLOUD_DOWN)
            .value(self.provider_named(settings, None))
            .detail(t("settings.library.scan_missing_detail")),
        );
        #[cfg(not(target_family = "wasm"))]
        if info.cache_bytes > 0 || info.cache_entries > 0 {
            rows.push(Row::heading(t("settings.library.local_storage")));
            let mut parts = Vec::new();
            if info.cache_roms_bytes > 0 {
                parts.push(format!("ROMs: {}", crate::saves::format_bytes(info.cache_roms_bytes)));
            }
            if info.cache_cores_bytes > 0 {
                parts
                    .push(format!("Cores: {}", crate::saves::format_bytes(info.cache_cores_bytes)));
            }
            if info.cache_art_bytes > 0 {
                parts.push(format!("Art: {}", crate::saves::format_bytes(info.cache_art_bytes)));
            }
            let count = crate::library::format_count(info.cache_entries);
            let breakdown = if parts.is_empty() {
                format!("{count} cached server files")
            } else {
                format!("{count} cached server files ({})", parts.join(", "))
            };
            rows.push(
                Row::new(
                    t("settings.library.clear_server_cache"),
                    Kind::Action,
                    Act::ClearServerCache,
                )
                .icon(ui::TRASH)
                .value(crate::saves::format_bytes(info.cache_bytes))
                .detail(format!("{breakdown} - select to free disk space")),
            );
        }
        rows.push(Row::heading(t("settings.library.version_selection")));
        let regions: Vec<String> =
            settings.regions.iter().take(4).map(|r| region_name(r)).collect();
        let region_summary = if settings.ask_version_on_launch {
            format!("{}  -  {}", t("settings.library.ask_on_launch"), regions.join(", "))
        } else {
            regions.join(", ")
        };
        rows.push(
            Row::new(t("settings.library.region_versions"), Kind::Opens, Act::Regions)
                .icon(ui::GLOBE)
                .value(region_summary)
                .detail(t("settings.library.region_versions_detail")),
        );
        rows.push(
            Row::new(
                t("settings.library.limit_search_tab"),
                Kind::Switch(settings.search_limit_to_tab),
                Act::SearchLimit,
            )
            .icon(ui::SEARCH)
            .detail(t("settings.library.limit_search_detail")),
        );
        rows.push(
            Row::new(
                t("settings.library.hide_unidentified"),
                Kind::Switch(settings.hide_unidentified),
                Act::HideUnidentified,
            )
            .icon(ui::EYE_SLASH)
            .detail(t("settings.library.hide_unidentified_detail")),
        );
        rows.push(
            Row::new(t("settings.library.sort_order"), Kind::Choice, Act::SortMode)
                .icon(ui::LIST)
                .value(crate::home::sort_label(settings.sort_mode))
                .detail(t("settings.library.sort_order_detail")),
        );
        if server {
            return rows;
        }
        rows.push(Row::heading(t("settings.library.per_system_folders")));
        for (at, system) in SYSTEMS.iter().enumerate() {
            let added = settings.folders_of(system.folder);
            let games = self.facts.system_counts.get(at).copied().unwrap_or(0);
            let summary = match added.len() {
                0 => count_text(games),
                1 => format!("{}  -  {}", t("settings.library.one_folder"), count_text(games)),
                n => format!(
                    "{}  -  {}",
                    tf("settings.library.n_folders", &[("n", &n.to_string())]),
                    count_text(games)
                ),
            };
            rows.push(
                Row::new(system.name, Kind::Opens, Act::System(at))
                    .icon(ui::FOLDER)
                    .value(summary)
                    .detail(t("settings.library.per_system_detail")),
            );
        }
        rows
    }

    fn metadata_rows(&self, settings: &Settings) -> Vec<Row> {
        use crate::i18n::{t, tf};
        let mut rows = vec![Row::heading(t("settings.metadata.source_section"))];
        rows.push(
            Row::new(t("settings.metadata.active_provider"), Kind::Choice, Act::Provider)
                .icon(ui::DATABASE)
                .value(settings.provider.label())
                .detail(match settings.provider {
                    ProviderChoice::RegVault => t("settings.metadata.regvault_detail"),
                    _ => t("settings.metadata.igdb_detail"),
                }),
        );
        let arcade = crate::system(crate::identify::ARCADE_FOLDER).is_some();
        if arcade {
            rows.push(
                Row::new(t("settings.metadata.arcade_provider"), Kind::Choice, Act::ArcadeProvider)
                    .icon(ui::DATABASE)
                    .value(if self.igdb_linked() {
                        settings.arcade_provider.label()
                    } else {
                        ProviderChoice::ArcadeDb.label()
                    })
                    .detail(match settings.arcade_provider {
                        ProviderChoice::Igdb if self.igdb_linked() => {
                            t("settings.metadata.arcade_igdb_detail")
                        }
                        _ => t("settings.metadata.arcade_db_detail"),
                    }),
            );
        }
        if crate::system(crate::identify::NX2_FOLDER).is_some() {
            rows.push(
                Row::new(t("settings.metadata.switch2_provider"), Kind::Fixed, Act::None)
                    .icon(ui::DATABASE)
                    .value(if self.igdb_linked() {
                        t("settings.metadata.igdb_name_match")
                    } else {
                        t("settings.metadata.igdb_link_below")
                    })
                    .detail(t("settings.metadata.switch2_detail")),
            );
        }
        rows.push(
            Row::new(
                t("settings.metadata.allow_online"),
                Kind::Switch(settings.online),
                Act::Online,
            )
            .icon(ui::CLOUD_DOWN)
            .detail(t("settings.metadata.allow_online_detail")),
        );
        if arcade {
            rows.push(Row::heading(t("settings.metadata.arcade_artwork")));
            rows.push(
                Row::new(t("settings.metadata.arcade_banner"), Kind::Choice, Act::ArcadeBanner)
                    .icon(ui::SPARKLE)
                    .value(settings.arcade_art.banner.label())
                    .detail(t("settings.metadata.arcade_banner_detail")),
            );
            rows.push(
                Row::new(t("settings.metadata.arcade_cover"), Kind::Choice, Act::ArcadeCover)
                    .icon(ui::SPARKLE)
                    .value(settings.arcade_art.cover.label())
                    .detail(t("settings.metadata.arcade_cover_detail")),
            );
        }
        rows.push(Row::heading(t("settings.metadata.scan_section")));
        rows.push(
            Row::new(
                t("settings.library.scan_missing_titles"),
                Kind::Action,
                Act::ScrapeSystem(None),
            )
            .icon(ui::CLOUD_DOWN)
            .value(self.provider_named(settings, None))
            .detail(t("settings.library.scan_missing_detail")),
        );
        for &at in &self.facts.owned_systems {
            if let Some(system) = SYSTEMS.get(at) {
                let count = self.facts.system_counts.get(at).copied().unwrap_or(0);
                rows.push(
                    Row::new(
                        tf("settings.metadata.scan_missing_system", &[("system", system.label)]),
                        Kind::Action,
                        Act::ScrapeSystem(Some(at)),
                    )
                    .icon(ui::SPARKLE)
                    .value(count_text(count))
                    .detail(tf(
                        "settings.metadata.scan_missing_system_detail",
                        &[("system", system.name)],
                    )),
                );
            }
        }
        let remaining: Vec<(usize, &_)> = SYSTEMS
            .iter()
            .enumerate()
            .filter(|(at, _)| !self.facts.owned_systems.contains(at))
            .collect();
        if !remaining.is_empty() {
            rows.push(Row::heading(t("settings.metadata.all_other_systems")));
            for (at, system) in remaining {
                rows.push(
                    Row::new(
                        tf("settings.metadata.scan_missing_system", &[("system", system.label)]),
                        Kind::Action,
                        Act::ScrapeSystem(Some(at)),
                    )
                    .icon(ui::SPARKLE)
                    .detail(tf(
                        "settings.metadata.scan_missing_system_detail",
                        &[("system", system.name)],
                    )),
                );
            }
        }
        rows
    }

    fn appearance_rows(&self, settings: &Settings) -> Vec<Row> {
        use crate::i18n::t;
        let mode_label = match settings.theme.mode {
            Some(m) => m.label().to_owned(),
            None => t("settings.appearance.auto_os").to_owned(),
        };
        let mut rows = vec![
            Row::heading("LAYOUT & THEME"),
            Row::new(t("settings.appearance.collection_view_preset"), Kind::Choice, Act::View)
                .icon(settings.view.icon())
                .value(settings.view.label())
                .detail("Choose how your games are arranged on the home screen"),
            Row::new(t("settings.appearance.theme_mode"), Kind::Choice, Act::Scheme)
                .icon(ui::PALETTE)
                .value(mode_label)
                .detail("Choose Dark, Light, or Custom (hard override)"),
            Row::new(
                t("settings.appearance.dynamic_theme"),
                Kind::Switch(settings.theme.dynamic_emulator),
                Act::DynamicTheme,
            )
            .icon(ui::SPARKLE)
            .detail(t("settings.appearance.dynamic_home_desc")),
        ];
        if !self.facts.android {
            rows.push(Row::heading("WINDOW"));
            rows.push(
                Row::new(
                    t("settings.appearance.fullscreen"),
                    Kind::Switch(settings.fullscreen),
                    Act::Fullscreen,
                )
                .icon(ui::MONITOR)
                .detail(t("settings.appearance.fullscreen_desc")),
            );
        }
        rows
    }

    fn folder_rows(&self, system: usize, settings: &Settings) -> Vec<Row> {
        use crate::i18n::{t, tf};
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
                .detail(t("settings.library.builtin_folder_detail")),
        );
        rows.push(
            Row::new(t("settings.library.add_folder"), Kind::Action, Act::AddFolder)
                .icon(ui::PLUS)
                .detail(t("settings.library.add_console_folder_detail")),
        );
        let rescan_val = match &self.facts.rescan_notice {
            Some(crate::meta_ui::RescanNotice::Running { .. }) => t("settings.library.scanning"),
            Some(crate::meta_ui::RescanNotice::Done { is_error: true, .. }) => t("common.warning"),
            Some(crate::meta_ui::RescanNotice::Done { is_error: false, .. }) => t("common.done"),
            None => "",
        };
        let mut rescan_row =
            Row::new(t("settings.library.rescan_folders"), Kind::Action, Act::LookAgain)
                .icon(ui::REFRESH)
                .detail(t("settings.library.rescan_folders_detail"));
        if !rescan_val.is_empty() {
            rescan_row = rescan_row.value(rescan_val);
        }
        rows.push(rescan_row);
        rows.push(
            Row::new(
                tf("settings.metadata.scan_missing_system", &[("system", SYSTEMS[system].label)]),
                Kind::Action,
                Act::ScrapeSystem(Some(system)),
            )
            .icon(ui::CLOUD_DOWN)
            .value(self.provider_named(settings, Some(system)))
            .detail(tf(
                "settings.metadata.scan_missing_system_detail",
                &[("system", SYSTEMS[system].name)],
            )),
        );
        rows
    }

    fn region_rows(&self, settings: &Settings) -> Vec<Row> {
        use crate::i18n::t;
        let mut rows = vec![
            Row::heading(t("settings.library.multi_version_heading")),
            Row::new(
                t("settings.library.ask_version_on_launch"),
                Kind::Switch(settings.ask_version_on_launch),
                Act::AskVersionOnLaunch,
            )
            .icon(ui::LIST)
            .detail(t("settings.library.ask_version_detail")),
        ];
        if !settings.pinned_versions.is_empty() {
            let count = settings.pinned_versions.len();
            rows.push(
                Row::new(
                    t("settings.library.clear_pinned"),
                    Kind::Action,
                    Act::ClearPinnedVersions,
                )
                .icon(ui::TRASH)
                .value(if count == 1 { "1 pinned".into() } else { format!("{count} pinned") })
                .detail(t("settings.library.clear_pinned_detail")),
            );
        }
        rows.push(Row::heading(t("settings.library.region_priority_heading")));
        rows.extend(settings.all_regions().into_iter().enumerate().map(|(at, region)| {
            let held = self.holding.as_deref() == Some(region.as_str());
            Row::new(region_name(&region), Kind::Region(at + 1, held), Act::Region(region))
                .icon(ui::GLOBE)
                .detail(if held {
                    t("settings.library.region_hold_detail")
                } else {
                    t("settings.library.region_pick_detail")
                })
        }));
        rows
    }

    /// Whether a region is currently picked up for reordering on `Page::Regions`.
    #[must_use]
    pub fn is_holding_region(&self) -> bool {
        self.holding.is_some()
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

    /// Replaces a Metadata credential field cleanly with clipboard text.
    pub fn paste_igdb(&mut self, field: IgdbField, clip: &str) {
        let clean: String = clip.chars().filter(|c| !c.is_whitespace()).take(80).collect();
        match field {
            IgdbField::ClientId => self.igdb_client_id = clean,
            IgdbField::ClientSecret => self.igdb_client_secret = clean,
            IgdbField::SgdbApiKey => self.sgdb_api_key = clean,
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

    /// Says which accounts a server has, as it does not give them away.
    pub fn note_server_accounts(&mut self) {
        let info = &self.facts.server_info;
        if info.has_igdb && self.igdb_status.is_none() {
            self.igdb_status = Some((true, "The server has IGDB credentials".into()));
        }
        if info.has_sgdb && self.sgdb_status.is_none() {
            self.sgdb_status = Some((true, "The server has a SteamGridDB key".into()));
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

    /// Triggers live SteamGridDB API v2 key verification using the typed key.
    pub fn trigger_sgdb_test(&mut self) -> Effect {
        self.igdb_focus = None;
        self.sgdb_testing = true;
        self.sgdb_status = Some((true, "Contacting SteamGridDB API v2...".into()));
        Effect::TestSteamGridDb { api_key: self.sgdb_api_key.trim().to_owned() }
    }

    /// Applies the outcome of a live SteamGridDB key test.
    pub fn apply_sgdb_test(&mut self, res: Result<String, String>) {
        self.sgdb_testing = false;
        match res {
            Ok(msg) => {
                self.sgdb_status = Some((true, msg.clone()));
                self.said = Some(msg);
            }
            Err(err) => {
                self.sgdb_status = Some((false, err.clone()));
                self.said = Some(err);
            }
        }
    }

    /// Whether raw keyboard/gamepad capture is active (rebinding a button, hotkey, or frontend nav).
    pub fn capturing_input(&self) -> bool {
        if self.category == Category::Controllers && self.nav_capture.is_some() {
            return true;
        }
        let in_controls = self.category == Category::Controllers
            || (self.category == Category::CoreSettings
                && matches!(
                    self.core_settings.page,
                    CoreSettingsPage::Edit { tab: ProfileEditorTab::Controls, .. }
                ));
        in_controls && self.controller_editor.capture.is_some()
    }

    /// Delivers a captured raw keyboard key name. Returns `true` when `settings` changed.
    pub fn captured_key(&mut self, key_name: &str, settings: &mut Settings) -> bool {
        if let Some(act) = self.nav_capture {
            if key_name.eq_ignore_ascii_case("escape") {
                self.nav_capture = None;
                self.said = Some("Cancelled binding".into());
                return false;
            }
            if let Some(btn) = crate::settings::parse_nav_key_as_button(key_name) {
                settings.nav.set_binding(act, Some(btn));
                self.nav_capture = None;
                self.said = Some(format!(
                    "Bound {} to {}",
                    act.label(),
                    crate::settings::pretty_nav_button(Some(btn))
                ));
                return true;
            }
            self.said = Some("Press a gamepad button or mapped nav key (Esc cancels)".into());
            return false;
        }
        self.controller_editor.handle_captured_key(key_name);
        self.sync_profile_controls_if_dirty();
        false
    }

    /// Delivers a captured raw gamepad input name. Returns `true` when `settings` changed.
    pub fn captured_pad(&mut self, pad_name: &str, settings: &mut Settings) -> bool {
        if let Some(act) = self.nav_capture {
            if let Some(btn) = crate::settings::parse_nav_button(pad_name) {
                settings.nav.set_binding(act, Some(btn));
                self.nav_capture = None;
                self.said = Some(format!(
                    "Bound {} to {}",
                    act.label(),
                    crate::settings::pretty_nav_button(Some(btn))
                ));
                return true;
            }
            self.said = Some("Use a face, shoulder, trigger, Start, or Select button".into());
            return false;
        }
        self.controller_editor.handle_captured_pad(pad_name);
        self.sync_profile_controls_if_dirty();
        false
    }

    /// Ticks deliberate analog stick / trigger capture against the live gamepad snapshots.
    /// Returns `true` when the UI needs to repaint (binding committed or hold bar animating).
    pub fn tick_pad_capture(&mut self, now: forge_app::clock::Instant) -> bool {
        if !self.capturing_input() || self.nav_capture.is_some() {
            return false;
        }
        let port_idx = match self.controller_tab {
            ControllerTab::Port(p) => p,
            ControllerTab::Hotkeys | ControllerTab::Navigation => 0,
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
                self.nav_capture = None;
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
                self.nav_capture = None;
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
                        ControllerTab::Hotkeys | ControllerTab::Navigation => 0,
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
                    ControllerTab::Hotkeys | ControllerTab::Navigation => 0,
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
            CtrlHit::NavToggle(idx) => match idx {
                0 => {
                    settings.nav.swap_confirm_cancel = !settings.nav.swap_confirm_cancel;
                    Effect::Nav
                }
                1 => {
                    settings.nav.skip_letter_triggers = !settings.nav.skip_letter_triggers;
                    Effect::Nav
                }
                2 => {
                    settings.nav.wrap_navigation = !settings.nav.wrap_navigation;
                    Effect::Nav
                }
                _ => {
                    settings.ask_version_on_launch = !settings.ask_version_on_launch;
                    Effect::AskVersionOnLaunch
                }
            },
            CtrlHit::NavBind(act) => {
                if right_click {
                    settings.nav.set_binding(act, None);
                    self.nav_capture = None;
                    self.said = Some(format!("Unbound {}", act.label()));
                    Effect::Nav
                } else {
                    self.nav_capture = Some(act);
                    self.said =
                        Some(format!("Press a gamepad button for {} (Esc cancels)", act.label()));
                    Effect::None
                }
            }
            CtrlHit::NavUnbind(act) => {
                settings.nav.set_binding(act, None);
                self.nav_capture = None;
                self.said = Some(format!("Unbound {}", act.label()));
                Effect::Nav
            }
            CtrlHit::NavReset => {
                settings.nav = crate::settings::NavConfig::default();
                self.nav_capture = None;
                self.said = Some("Reset frontend navigation settings to defaults".into());
                Effect::Nav
            }
        }
    }

    /// Which text field the system's keyboard on the screen is for, if one is asked for. The
    /// folder browser jumps to what is typed, but is no field.
    pub fn keyboard(&self) -> Option<u32> {
        if !self.typing() {
            return None;
        }
        if let Some(prompt) = &self.server_pair {
            return prompt.field.map(|f| 10 + f as u32);
        }
        if let Some(prompt) = &self.create_key {
            return prompt.field.map(|f| 20 + f as u32);
        }
        if let Some(prompt) = &self.profile_edit {
            return prompt.field.map(|f| 25 + f as u32);
        }
        let field = self.igdb_focus.map(|field| 1 + field as u32);
        self.core_settings.prompt.as_ref().map_or(field, |_| Some(0))
    }

    /// Whether keyboard text input should be routed to `text()`.
    pub fn typing(&self) -> bool {
        if self.confirm.is_some() || self.capturing_input() {
            return false;
        }
        if let Some(prompt) = &self.server_pair {
            return !prompt.busy && prompt.field.is_some();
        }
        if let Some(prompt) = &self.create_key {
            return prompt.field.is_some();
        }
        if let Some(prompt) = &self.profile_edit {
            return prompt.field.is_some();
        }
        self.core_settings.prompt.is_some()
            || self.igdb_focus.is_some()
            || matches!(self.page, Page::Browse(..) | Page::BrowseRoot(..))
    }

    /// Handles typed or pasted text in server key prompts, profile name prompts, IGDB fields, or the folder browser.
    pub fn text(&mut self, typed: &str) {
        if let Some(prompt) = &mut self.server_pair {
            if prompt.busy {
                return;
            }
            let Some(field) = prompt.field else { return };
            prompt.error = None;
            if typed == "\x15" {
                match field {
                    ServerPairField::Url => prompt.url.clear(),
                    ServerPairField::Key => prompt.key.clear(),
                }
                return;
            }
            if typed == "\x08" {
                match field {
                    ServerPairField::Url => drop(prompt.url.pop()),
                    ServerPairField::Key => drop(prompt.key.pop()),
                }
                return;
            }
            if typed.len() > 8 && crate::qr::parse_pairing(typed).is_ok() {
                prompt.apply_paste(typed);
                return;
            }
            let buf = match field {
                ServerPairField::Url => &mut prompt.url,
                ServerPairField::Key => &mut prompt.key,
            };
            for ch in typed.chars() {
                if !ch.is_control() && !ch.is_whitespace() && buf.chars().count() < 256 {
                    buf.push(ch);
                }
            }
            return;
        }
        if let Some(prompt) = &mut self.create_key {
            let Some(field) = prompt.field else { return };
            prompt.error = None;
            let buf = match field {
                CreateKeyField::Name => &mut prompt.name,
                CreateKeyField::Systems => &mut prompt.systems,
            };
            if typed == "\x15" {
                buf.clear();
            } else if typed == "\x08" {
                buf.pop();
            } else {
                for ch in typed.chars() {
                    if !ch.is_control() && buf.chars().count() < 120 {
                        buf.push(ch);
                    }
                }
            }
            return;
        }
        if let Some(prompt) = &mut self.profile_edit {
            let Some(field) = prompt.field else { return };
            prompt.error = None;
            let buf = match field {
                ProfileEditField::Name => &mut prompt.name,
                ProfileEditField::Systems => &mut prompt.systems,
            };
            if typed == "\x15" {
                buf.clear();
            } else if typed == "\x08" {
                buf.pop();
            } else {
                for ch in typed.chars() {
                    if !ch.is_control() && buf.chars().count() < 120 {
                        buf.push(ch);
                    }
                }
            }
            return;
        }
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
                    IgdbField::SgdbApiKey => self.sgdb_api_key.clear(),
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
                    IgdbField::SgdbApiKey => drop(self.sgdb_api_key.pop()),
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
                IgdbField::SgdbApiKey => &mut self.sgdb_api_key,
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

        // Manual Server Key / pairing modal over Settings -> Server
        if self.server_pair.is_some() {
            let android = self.facts.android;
            let max_btn = if android { 3 } else { 2 };
            if let Some(prompt) = &mut self.server_pair {
                if prompt.busy {
                    if matches!(button, Button::East) {
                        self.server_pair = None;
                    }
                    return Effect::None;
                }
                match button {
                    Button::East => {
                        self.server_pair = None;
                        return Effect::None;
                    }
                    Button::Up => {
                        prompt.field = match prompt.field {
                            None => Some(ServerPairField::Key),
                            Some(ServerPairField::Key) => Some(ServerPairField::Url),
                            Some(ServerPairField::Url) => Some(ServerPairField::Url),
                        };
                        crate::draw::caret_reset();
                        return Effect::None;
                    }
                    Button::Down | Button::Select => {
                        prompt.field = match prompt.field {
                            Some(ServerPairField::Url) => Some(ServerPairField::Key),
                            Some(ServerPairField::Key) => None,
                            None => Some(ServerPairField::Url),
                        };
                        crate::draw::caret_reset();
                        return Effect::None;
                    }
                    Button::Left if prompt.field.is_none() => {
                        prompt.button = prompt.button.saturating_sub(1);
                        return Effect::None;
                    }
                    Button::Right if prompt.field.is_none() => {
                        prompt.button = (prompt.button + 1).min(max_btn);
                        return Effect::None;
                    }
                    Button::West => {
                        prompt.reveal_key = !prompt.reveal_key;
                        return Effect::None;
                    }
                    Button::South => {
                        if prompt.field.is_some() {
                            return self.submit_server_pair();
                        }
                        match prompt.button {
                            0 => {
                                if let Some(clip) = forge_app::shell::read_clipboard() {
                                    prompt.apply_paste(&clip);
                                } else {
                                    prompt.error =
                                        Some("Clipboard is empty or unavailable.".into());
                                }
                                return Effect::None;
                            }
                            1 => {
                                self.server_pair = None;
                                return Effect::None;
                            }
                            2 => return self.submit_server_pair(),
                            _ => return Effect::ServerPairScanQr,
                        }
                    }
                    _ => return Effect::None,
                }
            }
        }

        // Scoped Create Key modal over Settings -> Server
        if self.create_key.is_some() {
            match button {
                Button::East => {
                    self.create_key = None;
                    return Effect::None;
                }
                Button::South => return self.submit_create_key(),
                Button::L1 | Button::R1 => {
                    if let Some(prompt) = &mut self.create_key {
                        let mut next = prompt.role.next();
                        for _ in 0..4 {
                            if prompt.allows_role(next) {
                                prompt.set_role(next);
                                break;
                            }
                            next = next.next();
                        }
                    }
                    return Effect::None;
                }
                Button::Down | Button::Select => {
                    if let Some(prompt) = &mut self.create_key {
                        prompt.field = match prompt.field {
                            Some(CreateKeyField::Name) => Some(CreateKeyField::Systems),
                            _ => Some(CreateKeyField::Name),
                        };
                        crate::draw::caret_reset();
                    }
                    return Effect::None;
                }
                _ => return Effect::None,
            }
        }

        // Profile Settings (create / edit virtual-user policy) modal over Settings -> Server
        if self.profile_edit.is_some() {
            match button {
                Button::East => {
                    self.profile_edit = None;
                    return Effect::None;
                }
                Button::South => return self.submit_profile_edit(),
                Button::L1 | Button::R1 => {
                    if let Some(prompt) = &mut self.profile_edit
                        && !prompt.is_builtin_admin
                    {
                        let mut next = prompt.role.next();
                        if prompt.is_new_user_default() && next == crate::access::AccessRole::Admin
                        {
                            next = next.next();
                        }
                        prompt.set_role(next);
                    }
                    return Effect::None;
                }
                Button::Down | Button::Select => {
                    if let Some(prompt) = &mut self.profile_edit {
                        prompt.field = if prompt.is_new_user_default() {
                            match prompt.field {
                                Some(ProfileEditField::Systems) => None,
                                _ => Some(ProfileEditField::Systems),
                            }
                        } else {
                            match prompt.field {
                                Some(ProfileEditField::Name) => Some(ProfileEditField::Systems),
                                _ => Some(ProfileEditField::Name),
                            }
                        };
                        crate::draw::caret_reset();
                    }
                    return Effect::None;
                }
                _ => return Effect::None,
            }
        }

        // A QR code that is shown large, wherever the focus was when it was opened.
        if self.qr_open {
            match button {
                Button::East | Button::South => self.qr_open = false,
                Button::Left | Button::Right | Button::L1 | Button::R1 => {
                    self.qr_browser_mode = !self.qr_browser_mode;
                }
                Button::West => {
                    if let Some(text) = self.server_qr_copy_text() {
                        return Effect::ServerCopy(text);
                    }
                }
                _ => {}
            }
            return Effect::None;
        }

        // Typing / gamepad OSK navigation inside inline Core Profile name prompt
        if self.core_settings.prompt.is_some() {
            self.press_prompt(button);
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
                        IgdbField::ClientSecret => IgdbField::SgdbApiKey,
                        IgdbField::SgdbApiKey => IgdbField::ClientId,
                    });
                    crate::draw::caret_reset();
                }
                Button::South => {
                    return if field == IgdbField::SgdbApiKey {
                        self.trigger_sgdb_test()
                    } else {
                        self.trigger_igdb_test()
                    };
                }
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
                // The list of saves is over the page, and has every button.
                if self.category == Category::Saves && self.saves.picker.is_some() {
                    return self.press_server_saves(button);
                }
                let in_subtabs = !self.sidebar_focus
                    && (self.category == Category::Controllers
                        || (self.category == Category::CoreSettings
                            && matches!(self.core_settings.page, CoreSettingsPage::Edit { .. }))
                        || (self.category == Category::Saves
                            && matches!(self.saves.page, SavesPage::GameDetail { .. }))
                        || (self.category == Category::Docs
                            && matches!(self.docs.page, DocsPage::Reader { .. })));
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
                        if self.category == Category::Saves && self.back_saves() {
                            return Effect::None;
                        }
                        if self.category == Category::Docs && self.back_docs() {
                            return Effect::DocsScroll(DocsScroll::Top);
                        }
                        if !self.sidebar_focus {
                            self.sidebar_focus = true;
                            return Effect::None;
                        }
                        return Effect::Close;
                    }
                    Button::L1 if !in_subtabs => {
                        let cats =
                            Category::visible_for(self.facts.android, self.facts.server_mode);
                        let next = self.category.step_in(cats, -1);
                        self.set_category(next, settings);
                        return Effect::None;
                    }
                    Button::R1 if !in_subtabs => {
                        let cats =
                            Category::visible_for(self.facts.android, self.facts.server_mode);
                        let next = self.category.step_in(cats, 1);
                        self.set_category(next, settings);
                        return Effect::None;
                    }
                    _ => {}
                }
                // Strict Left/Right sidebar focus model (including bottom Restore All Defaults):
                if self.sidebar_focus {
                    let cats = Category::visible_for(self.facts.android, self.facts.server_mode);
                    let first = cats[0];
                    let last = *cats.last().unwrap_or(&Category::About);
                    match button {
                        Button::Up => {
                            if self.sidebar_restore_focus {
                                self.sidebar_restore_focus = false;
                                self.set_category(last, settings);
                            } else if self.category == first {
                                self.sidebar_restore_focus = true;
                            } else {
                                let next = self.category.step_in(cats, -1);
                                self.set_category(next, settings);
                            }
                        }
                        Button::Down => {
                            if self.sidebar_restore_focus {
                                self.sidebar_restore_focus = false;
                                self.set_category(first, settings);
                            } else if self.category == last {
                                self.sidebar_restore_focus = true;
                            } else {
                                let next = self.category.step_in(cats, 1);
                                self.set_category(next, settings);
                            }
                        }
                        Button::South if self.sidebar_restore_focus => {
                            self.ask_restore_general_defaults();
                        }
                        Button::Right | Button::South => {
                            self.sidebar_restore_focus = false;
                            self.sidebar_focus = false;
                        }
                        _ => {}
                    }
                    return Effect::None;
                }
                match self.category {
                    Category::Controllers => return self.press_controllers(button, settings),
                    Category::CoreSettings => return self.press_core_settings(button),
                    Category::Saves => return self.press_saves(button),
                    Category::Cores => return self.press_cores(button),
                    Category::Appearance => return self.press_appearance(button, settings),
                    Category::Server => return self.press_server(button, settings),
                    Category::Docs => return self.press_docs(button, settings.online),
                    Category::About => return self.press_about(button),
                    Category::Metadata => return self.press_metadata(button, settings),
                    Category::Library => {}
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
                Button::North => self.next_touch_pad(crate::mobile::TouchChoice::Controller),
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
            Button::L1 | Button::L2 => {
                let n = ControllerTab::ALL.len() as isize;
                let cur =
                    ControllerTab::ALL.iter().position(|&t| t == self.controller_tab).unwrap_or(0)
                        as isize;
                self.controller_tab = ControllerTab::ALL[(cur - 1).rem_euclid(n) as usize];
                self.controller_editor.cancel_capture(None);
                self.nav_capture = None;
                self.port_row = 0;
                return Effect::None;
            }
            Button::R1 | Button::R2 => {
                let n = ControllerTab::ALL.len() as isize;
                let cur =
                    ControllerTab::ALL.iter().position(|&t| t == self.controller_tab).unwrap_or(0)
                        as isize;
                self.controller_tab = ControllerTab::ALL[(cur + 1).rem_euclid(n) as usize];
                self.controller_editor.cancel_capture(None);
                self.nav_capture = None;
                self.port_row = 0;
                return Effect::None;
            }
            _ => {}
        }
        if self.controller_tab == ControllerTab::Hotkeys {
            self.controller_editor.press_in_content(button, true);
            return Effect::None;
        }
        if self.controller_tab == ControllerTab::Navigation {
            let total_rows = 4 + crate::settings::NavAction::ALL.len();
            self.nav_row = self.nav_row.min(total_rows - 1);
            return match button {
                Button::Up => {
                    self.nav_row = (self.nav_row + total_rows - 1) % total_rows;
                    Effect::None
                }
                Button::Down => {
                    self.nav_row = (self.nav_row + 1) % total_rows;
                    Effect::None
                }
                Button::Left => {
                    self.sidebar_focus = true;
                    Effect::None
                }
                Button::South => {
                    if self.nav_row < 4 {
                        self.apply_ctrl_hit(CtrlHit::NavToggle(self.nav_row), false, settings)
                    } else {
                        let act = crate::settings::NavAction::ALL[self.nav_row - 4];
                        self.apply_ctrl_hit(CtrlHit::NavBind(act), false, settings)
                    }
                }
                Button::West if self.nav_row >= 4 => {
                    let act = crate::settings::NavAction::ALL[self.nav_row - 4];
                    self.apply_ctrl_hit(CtrlHit::NavUnbind(act), false, settings)
                }
                Button::North => self.apply_ctrl_hit(CtrlHit::NavReset, false, settings),
                _ => Effect::None,
            };
        }
        let port_idx = match self.controller_tab {
            ControllerTab::Port(p) => p.min(3),
            ControllerTab::Hotkeys | ControllerTab::Navigation => 0,
        };
        const PORT_ROWS: usize = 7;
        self.port_row = self.port_row.min(PORT_ROWS - 1);
        match button {
            Button::Up => {
                self.port_row = (self.port_row + PORT_ROWS - 1) % PORT_ROWS;
                Effect::None
            }
            Button::Down => {
                self.port_row = (self.port_row + 1) % PORT_ROWS;
                Effect::None
            }
            Button::Left => match self.port_row {
                1 => self.cycle_port_device(port_idx, -1, settings),
                2 => self.step_port_deadzone(port_idx, -5, settings),
                4 => self.step_port_rumble_strength(port_idx, -10, settings),
                _ => {
                    self.sidebar_focus = true;
                    Effect::None
                }
            },
            Button::Right => match self.port_row {
                0 => self.toggle_port_connected(port_idx, settings),
                1 => self.cycle_port_device(port_idx, 1, settings),
                2 => self.step_port_deadzone(port_idx, 5, settings),
                3 => self.toggle_port_rumble(port_idx, settings),
                4 => self.step_port_rumble_strength(port_idx, 10, settings),
                _ => Effect::None,
            },
            Button::South => match self.port_row {
                0 => self.toggle_port_connected(port_idx, settings),
                1 => self.cycle_port_device(port_idx, 1, settings),
                2 => self.step_port_deadzone(port_idx, 5, settings),
                3 => self.toggle_port_rumble(port_idx, settings),
                4 => self.step_port_rumble_strength(port_idx, 10, settings),
                5 => {
                    self.set_category(Category::CoreSettings, settings);
                    self.sidebar_focus = false;
                    Effect::None
                }
                _ => {
                    self.ask_restore_gamepad_defaults();
                    Effect::None
                }
            },
            _ => Effect::None,
        }
    }

    fn press_prompt(&mut self, button: Button) {
        let Some(prompt) = self.core_settings.prompt.as_mut() else { return };
        match button {
            Button::East => {
                self.core_settings.prompt = None;
            }
            Button::Start => {
                self.commit_profile_name_prompt();
            }
            Button::West => {
                prompt.text.pop();
                prompt.error = None;
                crate::draw::caret_reset();
            }
            Button::Up | Button::Down | Button::Left | Button::Right => {
                let (mut r, mut c) = prompt.osk_cursor.unwrap_or((1, 0));
                match button {
                    Button::Up => {
                        r = (r + 4) % 5;
                        c = c.min(ProfileNamePrompt::osk_row_len(r) - 1);
                    }
                    Button::Down => {
                        r = (r + 1) % 5;
                        c = c.min(ProfileNamePrompt::osk_row_len(r) - 1);
                    }
                    Button::Left => {
                        let len = ProfileNamePrompt::osk_row_len(r);
                        c = (c + len - 1) % len;
                    }
                    Button::Right => {
                        let len = ProfileNamePrompt::osk_row_len(r);
                        c = (c + 1) % len;
                    }
                    _ => {}
                }
                prompt.osk_cursor = Some((r, c));
            }
            Button::South => {
                let Some((r, c)) = prompt.osk_cursor else {
                    self.commit_profile_name_prompt();
                    return;
                };
                if r < 4 {
                    let chars: Vec<char> = PROMPT_OSK_ROWS[r].chars().collect();
                    if let Some(&ch) = chars.get(c) {
                        self.text(&ch.to_string());
                        crate::draw::caret_reset();
                    } else if r == 3 && c == 9 {
                        self.text("\x08");
                        crate::draw::caret_reset();
                    }
                } else {
                    match c {
                        0 => {
                            self.text("\x15");
                            crate::draw::caret_reset();
                        }
                        1 => self.core_settings.prompt = None,
                        _ => self.commit_profile_name_prompt(),
                    }
                }
            }
            _ => {}
        }
    }

    /// Number of horizontal action buttons on `CoreHub` row `sel`.
    #[must_use]
    pub fn core_hub_row_actions(&self, sel: usize) -> usize {
        let profiles = self.core_settings.store.profile_names();
        if sel == 0 {
            1 // + New Profile
        } else if sel == 1 {
            if self.core_settings.store.default.is_empty() { 2 } else { 3 } // Edit, Copy[, Reset]
        } else if sel < 2 + profiles.len() {
            if self.facts.android { 2 } else { 3 } // Edit, [Rename,] Delete
        } else {
            let gi = sel - (2 + profiles.len());
            let is_custom = self
                .core_settings
                .store
                .games
                .values()
                .nth(gi)
                .is_some_and(|e| !e.custom.is_empty());
            if is_custom && !self.facts.android { 4 } else { 3 } // Profile, Edit, [Save Profile,] Clear
        }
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
                let games: Vec<(String, String, bool)> = self
                    .core_settings
                    .store
                    .games
                    .iter()
                    .map(|(k, v)| (k.clone(), v.title.clone(), !v.custom.is_empty()))
                    .collect();
                // Rows: 0 = + New Profile, 1 = Default, 2..2+profiles = named profiles, rest = games
                let total = 2 + profiles.len() + games.len();
                self.core_settings.selected = self.core_settings.selected.min(total - 1);
                let act_len = self.core_hub_row_actions(self.core_settings.selected).max(1);
                self.core_settings.action_col = self.core_settings.action_col.min(act_len - 1);
                match button {
                    Button::Up => {
                        self.core_settings.selected =
                            (self.core_settings.selected + total - 1) % total;
                        self.core_settings.action_col = 0;
                    }
                    Button::Down => {
                        self.core_settings.selected = (self.core_settings.selected + 1) % total;
                        self.core_settings.action_col = 0;
                    }
                    Button::Left => {
                        if self.core_settings.action_col > 0 {
                            self.core_settings.action_col -= 1;
                        } else {
                            self.back_core_settings();
                        }
                    }
                    Button::Right => {
                        if self.core_settings.action_col + 1 < act_len {
                            self.core_settings.action_col += 1;
                        }
                    }
                    Button::North => {
                        self.start_profile_name_prompt(ProfileNamePromptKind::Create, "");
                    }
                    Button::South => {
                        let sel = self.core_settings.selected;
                        let col = self.core_settings.action_col;
                        if sel == 0 {
                            self.start_profile_name_prompt(ProfileNamePromptKind::Create, "");
                        } else if sel == 1 {
                            match col {
                                0 => self.open_profile_editor(
                                    &emulator,
                                    &display_name,
                                    system_idx,
                                    ProfileTarget::Default,
                                    ProfileEditorTab::Video,
                                ),
                                1 => self.start_profile_name_prompt(
                                    ProfileNamePromptKind::Duplicate(None),
                                    "Custom Copy",
                                ),
                                _ => self.ask_reset_core_default(emulator),
                            }
                        } else if sel < 2 + profiles.len() {
                            let pi = sel - 2;
                            let name = profiles[pi].clone();
                            let mobile = self.facts.android;
                            match (col, mobile) {
                                (0, _) => self.open_profile_editor(
                                    &emulator,
                                    &display_name,
                                    system_idx,
                                    ProfileTarget::Named(name),
                                    ProfileEditorTab::Video,
                                ),
                                (1, false) => self.start_profile_name_prompt(
                                    ProfileNamePromptKind::Rename(name.clone()),
                                    &name,
                                ),
                                _ => self.ask_delete_core_profile(emulator, name),
                            }
                        } else {
                            let gi = sel - (2 + profiles.len());
                            if let Some((gid, title, is_custom)) = games.get(gi) {
                                let display =
                                    if title.is_empty() { gid.as_str() } else { title.as_str() };
                                let has_promote = *is_custom && !self.facts.android;
                                match col {
                                    0 => self.cycle_game_profile(gid, display, 1),
                                    1 => self.open_profile_editor(
                                        &emulator,
                                        &display_name,
                                        system_idx,
                                        ProfileTarget::Game {
                                            game_id: gid.clone(),
                                            title: title.clone(),
                                        },
                                        ProfileEditorTab::Video,
                                    ),
                                    2 if has_promote => self.start_profile_name_prompt(
                                        ProfileNamePromptKind::PromoteGame {
                                            game_id: gid.clone(),
                                            title: display.to_owned(),
                                        },
                                        display,
                                    ),
                                    _ => self.ask_clear_game_profile(
                                        emulator,
                                        gid.clone(),
                                        display.to_owned(),
                                    ),
                                }
                            }
                        }
                    }
                    _ => {}
                }
                Effect::None
            }
            CoreSettingsPage::Edit { emulator, target, tab, .. } => {
                match button {
                    Button::L1 | Button::L2 => {
                        self.set_profile_editor_tab(tab.step(-1));
                        return Effect::None;
                    }
                    Button::R1 | Button::R2 => {
                        self.set_profile_editor_tab(tab.step(1));
                        return Effect::None;
                    }
                    _ => {}
                }
                if tab == ProfileEditorTab::Controls {
                    if button == Button::Select {
                        self.ask_reset_profile_target();
                        return Effect::None;
                    }
                    let exited = self.controller_editor.press_in_content(button, false);
                    self.sync_profile_controls_if_dirty();
                    if exited {
                        self.back_core_settings();
                    }
                    return Effect::None;
                }
                if tab == ProfileEditorTab::Touch {
                    const TOUCH_ROWS: usize = 5;
                    self.core_settings.touch_row = self.core_settings.touch_row.min(TOUCH_ROWS - 1);
                    match button {
                        Button::Up => {
                            self.core_settings.touch_row =
                                (self.core_settings.touch_row + TOUCH_ROWS - 1) % TOUCH_ROWS;
                        }
                        Button::Down => {
                            self.core_settings.touch_row =
                                (self.core_settings.touch_row + 1) % TOUCH_ROWS;
                        }
                        Button::North => self.ask_reset_profile_target(),
                        Button::West => {
                            self.next_touch_pad(crate::mobile::TouchChoice::Controller);
                        }
                        Button::Left => match self.core_settings.touch_row {
                            2 => self.step_touch_opacity(-0.05),
                            0 => {
                                let next = match self.touch_layout.mode {
                                    TouchMode::Overlay => TouchMode::Bezel,
                                    TouchMode::Bezel => TouchMode::Overlay,
                                };
                                self.set_touch_mode(next);
                            }
                            1 => {
                                self.touch_orient = match self.touch_orient {
                                    TouchOrientation::Portrait => TouchOrientation::Landscape,
                                    TouchOrientation::Landscape => TouchOrientation::Portrait,
                                };
                            }
                            _ => {}
                        },
                        Button::Right | Button::South => match self.core_settings.touch_row {
                            0 => {
                                let next = match self.touch_layout.mode {
                                    TouchMode::Overlay => TouchMode::Bezel,
                                    TouchMode::Bezel => TouchMode::Overlay,
                                };
                                self.set_touch_mode(next);
                            }
                            1 => {
                                self.touch_orient = match self.touch_orient {
                                    TouchOrientation::Portrait => TouchOrientation::Landscape,
                                    TouchOrientation::Landscape => TouchOrientation::Portrait,
                                };
                            }
                            2 => self.step_touch_opacity(0.05),
                            3 => {
                                self.touch_fullscreen = true;
                            }
                            _ => self.reset_profile_touch_layout(),
                        },
                        _ => {}
                    }
                    return Effect::None;
                }
                if button == Button::North {
                    self.ask_reset_profile_target();
                    return Effect::None;
                }
                let Some(cat) = tab.setting_category() else { return Effect::None };
                {
                    let Some(found) = crate::cores::loaded(&emulator) else { return Effect::None };
                    let Ok(core) = found.core() else { return Effect::None };
                    let core_dir = core_settings::core_data_dir(
                        &self.facts.data,
                        self.facts.android,
                        &emulator,
                    );
                    let defs = core_settings::settings_for_emulator(core.emulator, Some(&core_dir));
                    let resolved = self.core_settings.store.resolve_for_target(&target);
                    let items: Vec<String> =
                        core_settings::visible_items_for_category(&emulator, &defs, cat, &resolved)
                            .into_iter()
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
                            self.core_settings.selected =
                                (self.core_settings.selected + len - 1) % len;
                        }
                        Button::Down => {
                            self.core_settings.selected = (self.core_settings.selected + 1) % len;
                        }
                        Button::Left => self.step_profile_setting(&active_name, false),
                        Button::South if active_name.ends_with("volume") => {}
                        Button::Right | Button::South => {
                            self.step_profile_setting(&active_name, true)
                        }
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
    }

    fn press_cores(&mut self, button: Button) -> Effect {
        let order = self.ordered_core_indices();
        let total = 1 + order.len();
        self.cores_selected = self.cores_selected.min(total - 1);
        if !self.chooses_cores() {
            self.cores_banner_col = 0;
        } else {
            self.cores_banner_col = self.cores_banner_col.min(1);
        }
        match button {
            Button::Up => {
                self.cores_selected = (self.cores_selected + total - 1) % total;
                Effect::None
            }
            Button::Down => {
                self.cores_selected = (self.cores_selected + 1) % total;
                Effect::None
            }
            Button::Left => {
                if self.cores_selected == 0 && self.cores_banner_col > 0 {
                    self.cores_banner_col -= 1;
                } else {
                    self.sidebar_focus = true;
                }
                Effect::None
            }
            Button::Right => {
                if self.cores_selected == 0 {
                    if self.chooses_cores() && self.cores_banner_col == 0 {
                        self.cores_banner_col = 1;
                    }
                    return Effect::None;
                }
                let sys_idx = order[self.cores_selected - 1];
                if self.chooses_cores()
                    && let Some(id) = SYSTEMS[sys_idx].emulator_id()
                    && (crate::cores::loaded(id).is_some() || crate::cores::is_own_on_disk(id))
                {
                    return Effect::SwitchCoreChannel(id.to_owned());
                }
                Effect::None
            }
            Button::South => {
                if self.cores_selected == 0 {
                    if !self.chooses_cores() {
                        return Effect::None;
                    }
                    return if self.cores_banner_col == 0 {
                        Effect::RefreshCores { manual: true }
                    } else {
                        Effect::CheckCoreUpdates
                    };
                }
                let sys_idx = order[self.cores_selected - 1];
                if self.chooses_cores()
                    && let Some(id) = SYSTEMS[sys_idx].emulator_id()
                    && (crate::cores::loaded(id).is_some() || crate::cores::is_own_on_disk(id))
                {
                    return Effect::SwitchCoreChannel(id.to_owned());
                }
                Effect::None
            }
            _ => Effect::None,
        }
    }

    fn press_appearance(&mut self, button: Button, settings: &mut Settings) -> Effect {
        if self.custom_theme_open {
            const ROWS: usize = 7;
            self.custom_theme_row = self.custom_theme_row.min(ROWS - 1);
            match button {
                Button::Up => {
                    self.custom_theme_row = (self.custom_theme_row + ROWS - 1) % ROWS;
                }
                Button::Down => {
                    self.custom_theme_row = (self.custom_theme_row + 1) % ROWS;
                }
                Button::Left | Button::Right => {
                    let dir = if button == Button::Right { 1.0 } else { -1.0 };
                    match self.custom_theme_row {
                        0 => {
                            let slots = CustomSlot::ALL;
                            let idx = slots
                                .iter()
                                .position(|&s| s == self.custom_theme_slot)
                                .unwrap_or(0) as isize;
                            let next = slots
                                [(idx + dir as isize).rem_euclid(slots.len() as isize) as usize];
                            self.custom_theme_slot = next;
                            self.sync_custom_hsv(&settings.theme.custom);
                            return Effect::None;
                        }
                        1 => {
                            let (h, s, v) = self.custom_hsv;
                            self.custom_hsv = ((h + dir * 10.0).rem_euclid(360.0), s, v);
                        }
                        2 => {
                            let (h, s, v) = self.custom_hsv;
                            self.custom_hsv = (h, (s + dir * 0.05).clamp(0.0, 1.0), v);
                        }
                        3 => {
                            let (h, s, v) = self.custom_hsv;
                            self.custom_hsv = (h, s, (v + dir * 0.05).clamp(0.0, 1.0));
                        }
                        _ => return Effect::None,
                    }
                    let (h, s, v) = self.custom_hsv;
                    settings.theme.custom.set(self.custom_theme_slot, hsv_to_rgb(h, s, v));
                    settings.theme.mode = Some(ThemeMode::Custom);
                    return Effect::Scheme;
                }
                Button::South => match self.custom_theme_row {
                    4 => {
                        settings.theme.custom = CustomTheme::from_theme(&crate::theme::DARK);
                        settings.theme.mode = Some(ThemeMode::Custom);
                        self.sync_custom_hsv(&settings.theme.custom);
                        return Effect::Scheme;
                    }
                    5 => {
                        settings.theme.custom = CustomTheme::from_theme(&crate::theme::LIGHT);
                        settings.theme.mode = Some(ThemeMode::Custom);
                        self.sync_custom_hsv(&settings.theme.custom);
                        return Effect::Scheme;
                    }
                    6 => {
                        self.custom_theme_open = false;
                    }
                    _ => {}
                },
                _ => {}
            }
            return Effect::None;
        }

        let android = self.facts.android;
        let total = if android { 6 } else { 8 };
        let sec_mobile = if android { usize::MAX } else { 1 };
        let sec_layout = if android { 1 } else { 2 };
        let sec_mode = sec_layout + 1;
        let sec_dyn = sec_layout + 2;
        let sec_emu = sec_layout + 3;
        let sec_lang = sec_layout + 4;
        self.appearance_section = self.appearance_section.min(total - 1);
        match button {
            Button::Up => {
                self.appearance_section = (self.appearance_section + total - 1) % total;
                Effect::None
            }
            Button::Down => {
                self.appearance_section = (self.appearance_section + 1) % total;
                Effect::None
            }
            Button::Left => {
                if self.appearance_section == sec_emu && self.appearance_emu_idx > 0 {
                    self.appearance_emu_idx -= 1;
                } else if self.appearance_section == sec_lang && self.appearance_lang_idx > 0 {
                    self.appearance_lang_idx -= 1;
                } else {
                    self.sidebar_focus = true;
                }
                Effect::None
            }
            Button::Right => {
                let sec = self.appearance_section;
                if sec == 0 {
                    settings.theme.style = settings.theme.style.step(1);
                    Effect::Scheme
                } else if sec == sec_mobile {
                    settings.mobile_mode = !settings.mobile_mode;
                    Effect::MobileMode
                } else if sec == sec_layout {
                    let all = crate::home::Layout::ALL;
                    let cur = all.iter().position(|&l| l == settings.view).unwrap_or(0);
                    settings.view = all[(cur + 1) % all.len()];
                    Effect::View
                } else if sec == sec_mode {
                    let cur = match settings.theme.mode {
                        Some(ThemeMode::Light) => 1,
                        Some(ThemeMode::Custom) => 2,
                        _ => 0,
                    };
                    settings.theme.mode = Some(ThemeMode::ALL[(cur + 1) % 3]);
                    Effect::Scheme
                } else if sec == sec_dyn {
                    settings.theme.dynamic_emulator = !settings.theme.dynamic_emulator;
                    Effect::Scheme
                } else if sec == sec_emu {
                    let emu_total = 1 + EMULATOR_THEMES.len();
                    self.appearance_emu_idx = (self.appearance_emu_idx + 1) % emu_total;
                    Effect::None
                } else if sec == sec_lang {
                    let lang_total = 1 + crate::i18n::Locale::COUNT;
                    self.appearance_lang_idx = (self.appearance_lang_idx + 1) % lang_total;
                    Effect::None
                } else {
                    settings.fullscreen = !settings.fullscreen;
                    Effect::Fullscreen
                }
            }
            Button::South => {
                let sec = self.appearance_section;
                if sec == 0 {
                    settings.theme.style = settings.theme.style.step(1);
                    Effect::Scheme
                } else if sec == sec_mobile {
                    settings.mobile_mode = !settings.mobile_mode;
                    Effect::MobileMode
                } else if sec == sec_layout {
                    let all = crate::home::Layout::ALL;
                    let cur = all.iter().position(|&l| l == settings.view).unwrap_or(0);
                    settings.view = all[(cur + 1) % all.len()];
                    Effect::View
                } else if sec == sec_mode {
                    if settings.theme.mode == Some(ThemeMode::Custom) {
                        self.sync_custom_hsv(&settings.theme.custom);
                        self.custom_theme_open = true;
                        self.custom_theme_row = 0;
                        Effect::None
                    } else {
                        let next = match settings.theme.mode {
                            Some(ThemeMode::Light) => ThemeMode::Custom,
                            Some(ThemeMode::Dark) | None => ThemeMode::Light,
                            Some(ThemeMode::Custom) => ThemeMode::Dark,
                        };
                        settings.theme.mode = Some(next);
                        if next == ThemeMode::Custom {
                            self.sync_custom_hsv(&settings.theme.custom);
                            self.custom_theme_open = true;
                            self.custom_theme_row = 0;
                        }
                        Effect::Scheme
                    }
                } else if sec == sec_dyn {
                    settings.theme.dynamic_emulator = !settings.theme.dynamic_emulator;
                    Effect::Scheme
                } else if sec == sec_emu {
                    if self.appearance_emu_idx == 0 {
                        settings.theme.emulator = None;
                    } else if let Some(et) = EMULATOR_THEMES.get(self.appearance_emu_idx - 1) {
                        if settings.theme.emulator.as_deref() == Some(et.id) {
                            settings.theme.emulator = None;
                        } else {
                            settings.theme.emulator = Some(et.id.to_owned());
                        }
                    }
                    Effect::Scheme
                } else if sec == sec_lang {
                    if self.appearance_lang_idx == 0 {
                        settings.language = None;
                    } else if let Some(&loc) =
                        crate::i18n::Locale::ALL.get(self.appearance_lang_idx - 1)
                    {
                        settings.language = Some(loc.code().to_owned());
                    }
                    Effect::Language
                } else {
                    settings.fullscreen = !settings.fullscreen;
                    Effect::Fullscreen
                }
            }
            _ => Effect::None,
        }
    }

    /// The provider that a scan of `system`, or of the whole library, asks.
    fn provider_named(&self, settings: &Settings, system: Option<usize>) -> String {
        let arcade = crate::system(crate::identify::ARCADE_FOLDER);
        let has_arcade = arcade.is_some_and(|at| self.facts.owned_systems.contains(&at));
        ProviderChoice::named(settings.provider, settings.arcade_provider, system, has_arcade)
    }

    /// Whether the player's IGDB account is there to be asked.
    fn igdb_linked(&self) -> bool {
        !self.igdb_client_id.trim().is_empty() && !self.igdb_client_secret.trim().is_empty()
    }

    /// The place of the first row that is under the account cards on the Metadata page.
    pub fn metadata_split(rows: &[Row]) -> usize {
        let heading = crate::i18n::t("settings.metadata.all_other_systems");
        rows.iter()
            .position(|r| r.kind == Kind::Heading && r.label == heading)
            .unwrap_or(rows.len())
    }

    /// The gamepad on the Metadata page: down the rows, through the [`CARD_STOPS`] of the account
    /// cards ([`Setup::meta_card`]), down the rows under them, and round again.
    fn press_metadata(&mut self, button: Button, settings: &mut Settings) -> Effect {
        let rows = self.rows(settings);
        let (above, below) = rows.split_at(Self::metadata_split(&rows));
        let last_above = above.iter().rposition(Row::choosable);
        let first_below = below.iter().position(Row::choosable).map(|at| above.len() + at);
        let first = first_choosable(&rows);
        let last = rows.iter().rposition(Row::choosable).unwrap_or(first);
        if button == Button::Left {
            self.sidebar_focus = true;
            return Effect::None;
        }
        if let Some(stop) = self.meta_card {
            let mut row = |at: usize| {
                self.meta_card = None;
                self.chosen = at;
            };
            match button {
                Button::Up if stop == 0 => row(last_above.unwrap_or(first)),
                Button::Up => self.meta_card = Some(stop - 1),
                Button::Down if stop + 1 == CARD_STOPS => row(first_below.unwrap_or(first)),
                Button::Down => self.meta_card = Some(stop + 1),
                Button::West if stop == 1 => self.show_secret = !self.show_secret,
                Button::West if stop == 3 => self.sgdb_show_key = !self.sgdb_show_key,
                Button::South => match stop {
                    0 => self.focus_credential(IgdbField::ClientId),
                    1 => self.focus_credential(IgdbField::ClientSecret),
                    2 => return self.trigger_igdb_test(),
                    3 => self.focus_credential(IgdbField::SgdbApiKey),
                    4 => return self.trigger_sgdb_test(),
                    _ => {
                        match stop {
                            5 => settings.sgdb_heroes = !settings.sgdb_heroes,
                            6 => settings.sgdb_logos = !settings.sgdb_logos,
                            _ => settings.sgdb_grids = !settings.sgdb_grids,
                        }
                        return Effect::SgdbOptions;
                    }
                },
                _ => {}
            }
            return Effect::None;
        }
        self.chosen = self.chosen.min(rows.len().saturating_sub(1));
        match button {
            Button::Up if self.chosen <= first => match first_below {
                Some(_) => self.chosen = last,
                None => self.meta_card = Some(CARD_STOPS - 1),
            },
            Button::Up if Some(self.chosen) == first_below => {
                self.meta_card = Some(CARD_STOPS - 1);
            }
            Button::Up => self.move_chosen(&rows, -1),
            Button::Down if Some(self.chosen) == last_above => self.meta_card = Some(0),
            Button::Down if self.chosen >= last => self.chosen = first,
            Button::Down => self.move_chosen(&rows, 1),
            Button::South => {
                if let Some(row) = rows.get(self.chosen) {
                    return self.activate(&row.act.clone(), 0, settings);
                }
            }
            _ => {}
        }
        Effect::None
    }

    fn focus_credential(&mut self, field: IgdbField) {
        self.igdb_focus = Some(field);
        crate::draw::caret_reset();
    }

    fn save_flow(&mut self, flow: Option<SaveFlow>) {
        match flow {
            Some(SaveFlow::Close) => self.saves.picker = None,
            Some(SaveFlow::Ask(ask)) => self.saves.asks.push(ask),
            Some(SaveFlow::Stay) | None => {}
        }
    }

    /// The page of the saves on a server.
    fn press_server_saves(&mut self, button: Button) -> Effect {
        if self.saves.picker.is_some() {
            let flow = self.saves.picker.as_mut().map(|picker| picker.press(button));
            self.save_flow(flow);
            return Effect::None;
        }
        let count = self.saves.server.as_ref().map_or(0, |all| all.as_ref().map_or(0, Vec::len));
        self.saves.selected = self.saves.selected.min(count.saturating_sub(1));
        match button {
            Button::Left => self.sidebar_focus = true,
            Button::Up if count > 0 => {
                self.saves.selected = (self.saves.selected + count - 1) % count;
            }
            Button::Down if count > 0 => self.saves.selected = (self.saves.selected + 1) % count,
            Button::South if count > 0 => {
                return self.apply_saves_hit(SavesHit::OpenServerGame(self.saves.selected));
            }
            _ => {}
        }
        Effect::None
    }

    /// Whether Settings -> Saves delegates to the remote/host save list instead of local filesystem saves.
    ///
    /// On native builds, disabling `allow_save_sync` keeps Settings -> Saves strictly on the local
    /// device filesystem. On WASM, the browser host intercepts `SaveAsk` and serves local IndexedDB
    /// saves when `allow_save_sync` is false without making server requests.
    #[must_use]
    pub fn uses_server_saves(&self) -> bool {
        self.facts.server_mode
            && (cfg!(target_family = "wasm") || self.facts.server_info.permissions.allow_save_sync)
    }

    fn press_saves(&mut self, button: Button) -> Effect {
        if self.uses_server_saves() {
            return self.press_server_saves(button);
        }
        let base_idx = usize::from(!self.facts.android);
        match self.saves.page.clone() {
            SavesPage::CoreList => {
                let cores = crate::saves::scan_cores(
                    &self.facts.data,
                    self.facts.android,
                    &self.facts.game_titles,
                );
                let total = base_idx + cores.len();
                if total == 0 {
                    if button == Button::Left {
                        self.sidebar_focus = true;
                    }
                    return Effect::None;
                }
                self.saves.selected = self.saves.selected.min(total - 1);
                match button {
                    Button::Up => {
                        self.saves.selected = (self.saves.selected + total - 1) % total;
                        Effect::None
                    }
                    Button::Down => {
                        self.saves.selected = (self.saves.selected + 1) % total;
                        Effect::None
                    }
                    Button::Left => {
                        self.sidebar_focus = true;
                        Effect::None
                    }
                    Button::South | Button::Right => {
                        if !self.facts.android && self.saves.selected == 0 {
                            self.apply_saves_hit(SavesHit::OpenDataFolder)
                        } else {
                            self.apply_saves_hit(SavesHit::OpenCore(self.saves.selected - base_idx))
                        }
                    }
                    _ => Effect::None,
                }
            }
            SavesPage::CoreGames { emulator, core_dir, .. } => {
                let games = crate::saves::scan_core_games_in_dir(
                    &core_dir,
                    &self.facts.data,
                    emulator,
                    &self.facts.game_titles,
                );
                let total = base_idx + games.len();
                if total == 0 {
                    if button == Button::Left {
                        self.back_saves();
                    }
                    return Effect::None;
                }
                self.saves.selected = self.saves.selected.min(total - 1);
                match button {
                    Button::Up => {
                        self.saves.selected = (self.saves.selected + total - 1) % total;
                        Effect::None
                    }
                    Button::Down => {
                        self.saves.selected = (self.saves.selected + 1) % total;
                        Effect::None
                    }
                    Button::Left => {
                        self.back_saves();
                        Effect::None
                    }
                    Button::South | Button::Right => {
                        if !self.facts.android && self.saves.selected == 0 {
                            self.apply_saves_hit(SavesHit::OpenCoreFolder)
                        } else {
                            self.apply_saves_hit(SavesHit::OpenGame(self.saves.selected - base_idx))
                        }
                    }
                    _ => Effect::None,
                }
            }
            SavesPage::GameDetail { emulator, core_dir, game_id, tab, .. } => {
                if matches!(button, Button::L1 | Button::R1 | Button::L2 | Button::R2) {
                    return self.apply_saves_hit(SavesHit::Tab(tab.toggle()));
                }
                match tab {
                    SavesTab::BatterySaves => {
                        let games = crate::saves::scan_core_games_in_dir(
                            &core_dir,
                            &self.facts.data,
                            emulator,
                            &self.facts.game_titles,
                        );
                        let has_save = games
                            .into_iter()
                            .find(|g| g.game_id == game_id)
                            .is_some_and(|g| g.save_path.is_some());
                        let backups = crate::saves::list_backups(&core_dir, &game_id);
                        let imports = crate::saves::list_importable(&core_dir);
                        let total = 1 + backups.len() + imports.len();
                        self.saves.selected = self.saves.selected.min(total - 1);
                        let act_len = if self.saves.selected == 0 {
                            if has_save { 3 } else { 1 }
                        } else if self.saves.selected <= backups.len() {
                            2
                        } else {
                            1
                        };
                        self.saves.action_col = self.saves.action_col.min(act_len - 1);
                        match button {
                            Button::Up => {
                                self.saves.selected = (self.saves.selected + total - 1) % total;
                                self.saves.action_col = 0;
                                Effect::None
                            }
                            Button::Down => {
                                self.saves.selected = (self.saves.selected + 1) % total;
                                self.saves.action_col = 0;
                                Effect::None
                            }
                            Button::Left => {
                                if self.saves.action_col > 0 {
                                    self.saves.action_col -= 1;
                                } else {
                                    self.back_saves();
                                }
                                Effect::None
                            }
                            Button::Right => {
                                if self.saves.action_col + 1 < act_len {
                                    self.saves.action_col += 1;
                                }
                                Effect::None
                            }
                            Button::South => {
                                let sel = self.saves.selected;
                                let col = self.saves.action_col;
                                if sel == 0 {
                                    if !has_save {
                                        Effect::None
                                    } else {
                                        match col {
                                            0 => self.apply_saves_hit(SavesHit::CreateBackup),
                                            1 => self.apply_saves_hit(SavesHit::ExportActiveSave),
                                            _ => self.apply_saves_hit(SavesHit::DeleteActiveSave),
                                        }
                                    }
                                } else if sel <= backups.len() {
                                    let bi = sel - 1;
                                    if col == 0 {
                                        self.apply_saves_hit(SavesHit::RestoreBackup(bi))
                                    } else {
                                        self.apply_saves_hit(SavesHit::DeleteBackup(bi))
                                    }
                                } else {
                                    let ii = sel - 1 - backups.len();
                                    self.apply_saves_hit(SavesHit::ImportSave(ii))
                                }
                            }
                            _ => Effect::None,
                        }
                    }
                    SavesTab::SaveStates => {
                        let slots = crate::saves::list_game_slots(&core_dir, &game_id);
                        if slots.is_empty() {
                            if button == Button::Left {
                                self.back_saves();
                            }
                            return Effect::None;
                        }
                        let total = 1 + slots.len(); // 0 = Clear All States, 1.. = slots
                        self.saves.selected = self.saves.selected.min(total - 1);
                        let act_len = if self.saves.selected == 0 { 1 } else { 2 };
                        self.saves.action_col = self.saves.action_col.min(act_len - 1);
                        match button {
                            Button::Up => {
                                self.saves.selected = (self.saves.selected + total - 1) % total;
                                self.saves.action_col = 0;
                                Effect::None
                            }
                            Button::Down => {
                                self.saves.selected = (self.saves.selected + 1) % total;
                                self.saves.action_col = 0;
                                Effect::None
                            }
                            Button::Left => {
                                if self.saves.action_col > 0 {
                                    self.saves.action_col -= 1;
                                } else {
                                    self.back_saves();
                                }
                                Effect::None
                            }
                            Button::Right => {
                                if self.saves.action_col + 1 < act_len {
                                    self.saves.action_col += 1;
                                }
                                Effect::None
                            }
                            Button::South => {
                                if self.saves.selected == 0 {
                                    self.apply_saves_hit(SavesHit::ClearAllStates)
                                } else if let Some(s) = slots.get(self.saves.selected - 1) {
                                    if self.saves.action_col == 0 {
                                        self.apply_saves_hit(SavesHit::ExportState(s.slot))
                                    } else {
                                        self.apply_saves_hit(SavesHit::DeleteState(s.slot))
                                    }
                                } else {
                                    Effect::None
                                }
                            }
                            _ => Effect::None,
                        }
                    }
                }
            }
        }
    }

    /// Steps one level up inside `Category::Docs`. Returns `true` if handled.
    pub fn back_docs(&mut self) -> bool {
        match &self.docs.page {
            DocsPage::Systems => false,
            DocsPage::Topics { repo_idx } => {
                self.docs.selected = *repo_idx;
                self.docs.reader_btn = None;
                self.docs.page = DocsPage::Systems;
                true
            }
            DocsPage::Reader { repo_idx, .. } => {
                let r = *repo_idx;
                self.docs.reader_btn = None;
                self.docs.page = DocsPage::Topics { repo_idx: r };
                true
            }
        }
    }

    /// Applies a mouse, touch, or gamepad hit inside `Category::Docs`.
    pub fn apply_docs_hit(&mut self, hit: DocsHit, online: bool) -> Effect {
        self.sidebar_focus = false;
        let repos = crate::docs_viewer::doc_repos();
        match hit {
            DocsHit::Back => {
                if self.back_docs() {
                    Effect::DocsScroll(DocsScroll::Top)
                } else {
                    Effect::None
                }
            }
            DocsHit::OpenWeb => Effect::OpenUrl(self.docs.current_web_url()),
            DocsHit::OpenRepo(idx) => {
                let Some(repo) = repos.get(idx) else { return Effect::None };
                self.docs.page = DocsPage::Topics { repo_idx: idx };
                self.docs.selected = 0;
                self.docs.reader_btn = None;
                if matches!(self.docs.tocs.get(repo.repo), Some(LoadState::Ready(..))) {
                    return Effect::DocsScroll(DocsScroll::Top);
                }
                self.docs.tocs.insert(repo.repo.to_owned(), LoadState::Loading);
                Effect::FetchDoc(DocsRequest {
                    repo: repo.repo.to_owned(),
                    path: "SUMMARY.md".into(),
                    is_summary: true,
                    online,
                    force_refresh: false,
                    server: None,
                })
            }
            DocsHit::OpenPage(page_idx) => {
                let DocsPage::Topics { repo_idx } = self.docs.page else {
                    return Effect::None;
                };
                let Some(repo) = repos.get(repo_idx) else { return Effect::None };
                let pages = self.docs.current_pages();
                let Some((title, path)) = pages.get(page_idx).cloned() else {
                    return Effect::None;
                };
                self.docs.selected = page_idx;
                self.docs.reader_btn = None;
                self.docs.page = DocsPage::Reader { repo_idx, path: path.clone(), title };
                let key = DocsState::doc_key(repo.repo, &path);
                if matches!(self.docs.docs.get(&key), Some(LoadState::Ready(..))) {
                    return Effect::DocsScroll(DocsScroll::Top);
                }
                self.docs.docs.insert(key, LoadState::Loading);
                Effect::FetchDoc(DocsRequest {
                    repo: repo.repo.to_owned(),
                    path,
                    is_summary: false,
                    online,
                    force_refresh: false,
                    server: None,
                })
            }
            DocsHit::Refresh => match &self.docs.page {
                DocsPage::Systems => Effect::None,
                DocsPage::Topics { repo_idx } => {
                    let Some(repo) = repos.get(*repo_idx) else { return Effect::None };
                    self.docs.tocs.insert(repo.repo.to_owned(), LoadState::Loading);
                    Effect::FetchDoc(DocsRequest {
                        repo: repo.repo.to_owned(),
                        path: "SUMMARY.md".into(),
                        is_summary: true,
                        online,
                        force_refresh: true,
                        server: None,
                    })
                }
                DocsPage::Reader { repo_idx, path, .. } => {
                    let Some(repo) = repos.get(*repo_idx) else { return Effect::None };
                    let path = path.clone();
                    let key = DocsState::doc_key(repo.repo, &path);
                    self.docs.docs.insert(key, LoadState::Loading);
                    Effect::FetchDoc(DocsRequest {
                        repo: repo.repo.to_owned(),
                        path,
                        is_summary: false,
                        online,
                        force_refresh: true,
                        server: None,
                    })
                }
            },
        }
    }

    fn press_docs(&mut self, button: Button, online: bool) -> Effect {
        match &self.docs.page {
            DocsPage::Systems => {
                let total = crate::docs_viewer::doc_repos().len();
                if total == 0 {
                    return Effect::None;
                }
                self.docs.selected = self.docs.selected.min(total - 1);
                match button {
                    Button::Up => {
                        self.docs.selected = self.docs.selected.saturating_sub(1);
                        Effect::None
                    }
                    Button::Down => {
                        self.docs.selected = (self.docs.selected + 1).min(total - 1);
                        Effect::None
                    }
                    Button::Left => {
                        self.sidebar_focus = true;
                        Effect::None
                    }
                    Button::South => {
                        self.apply_docs_hit(DocsHit::OpenRepo(self.docs.selected), online)
                    }
                    _ => Effect::None,
                }
            }
            DocsPage::Topics { .. } => {
                let pages = self.docs.current_pages();
                if let Some(slot) = self.docs.reader_btn {
                    match button {
                        Button::Left => {
                            if slot > 0 {
                                self.docs.reader_btn = Some(slot - 1);
                            } else {
                                self.docs.reader_btn = None;
                                self.sidebar_focus = true;
                            }
                            Effect::None
                        }
                        Button::Right => {
                            self.docs.reader_btn = Some((slot + 1).min(2));
                            Effect::None
                        }
                        Button::Down if !pages.is_empty() => {
                            self.docs.reader_btn = None;
                            self.docs.selected = 0;
                            Effect::None
                        }
                        Button::South => match slot {
                            0 => self.apply_docs_hit(DocsHit::Back, online),
                            1 => self.apply_docs_hit(DocsHit::Refresh, online),
                            _ => self.apply_docs_hit(DocsHit::OpenWeb, online),
                        },
                        _ => Effect::None,
                    }
                } else {
                    match button {
                        Button::Up => {
                            if self.docs.selected > 0 && !pages.is_empty() {
                                self.docs.selected -= 1;
                            } else {
                                self.docs.reader_btn = Some(0);
                            }
                            Effect::None
                        }
                        Button::Down => {
                            if !pages.is_empty() {
                                self.docs.selected = (self.docs.selected + 1).min(pages.len() - 1);
                            }
                            Effect::None
                        }
                        Button::Left => {
                            self.sidebar_focus = true;
                            Effect::None
                        }
                        Button::West => self.apply_docs_hit(DocsHit::Refresh, online),
                        Button::South => {
                            if pages.is_empty() {
                                self.apply_docs_hit(DocsHit::Refresh, online)
                            } else {
                                let idx = self.docs.selected.min(pages.len() - 1);
                                self.apply_docs_hit(DocsHit::OpenPage(idx), online)
                            }
                        }
                        _ => Effect::None,
                    }
                }
            }
            DocsPage::Reader { .. } => match button {
                Button::Up => {
                    self.docs.reader_btn = None;
                    Effect::DocsScroll(DocsScroll::Delta(-72))
                }
                Button::Down => {
                    self.docs.reader_btn = None;
                    Effect::DocsScroll(DocsScroll::Delta(72))
                }
                Button::L1 | Button::L2 => {
                    self.docs.reader_btn = None;
                    Effect::DocsScroll(DocsScroll::PagePercent(-75))
                }
                Button::R1 | Button::R2 => {
                    self.docs.reader_btn = None;
                    Effect::DocsScroll(DocsScroll::PagePercent(75))
                }
                Button::Left => match self.docs.reader_btn {
                    None => {
                        self.docs.reader_btn = Some(0);
                        Effect::None
                    }
                    Some(0) => {
                        self.docs.reader_btn = None;
                        self.sidebar_focus = true;
                        Effect::None
                    }
                    Some(s) => {
                        self.docs.reader_btn = Some(s - 1);
                        Effect::None
                    }
                },
                Button::Right => {
                    self.docs.reader_btn = Some(match self.docs.reader_btn {
                        None => 1,
                        Some(s) => (s + 1).min(2),
                    });
                    Effect::None
                }
                Button::West => self.apply_docs_hit(DocsHit::Refresh, online),
                Button::South => match self.docs.reader_btn {
                    Some(0) => self.apply_docs_hit(DocsHit::Back, online),
                    Some(1) => self.apply_docs_hit(DocsHit::Refresh, online),
                    Some(2) => self.apply_docs_hit(DocsHit::OpenWeb, online),
                    _ => Effect::DocsScroll(DocsScroll::PagePercent(50)),
                },
                _ => Effect::None,
            },
        }
    }

    /// Pairing or key text currently shown in the newly created key banner / QR modal.
    fn server_qr_copy_text(&self) -> Option<String> {
        let info = &self.facts.server_info;
        self.qr_browser_mode
            .then(|| info.last_created_browser_url.clone())
            .flatten()
            .or_else(|| info.last_created_qr.clone())
            .or_else(|| info.last_created_key.clone())
    }

    /// Ordered visual rows of focusable controls on `Settings -> Server` (top-to-bottom,
    /// left-to-right within each row), shared by gamepad navigation, rendering, and `inspect.rs`.
    #[must_use]
    pub fn server_action_rows(&self, settings: &Settings) -> Vec<Vec<ServerAction>> {
        let info = &self.facts.server_info;
        let connected = self.facts.server_mode;
        let is_admin = !connected || info.is_admin;
        let show_local = !cfg!(target_family = "wasm");
        let show_cache = connected
            || info.cache_entries > 0
            || info.cache_bytes > 0
            || !cfg!(target_family = "wasm");

        let mut rows: Vec<Vec<ServerAction>> = Vec::new();

        // 1. Overview card
        if connected {
            rows.push(vec![ServerAction::SignOut]);
        }

        // 1b. Native desktop & mobile client download card (shown in emuserver web host)
        if cfg!(target_family = "wasm") {
            rows.push(vec![ServerAction::DownloadClient]);
        }

        // 2. Library Source & Servers card
        rows.push(vec![ServerAction::PairServer]);
        if show_local {
            let local_active = settings.active_server.is_none() && !connected;
            if !local_active {
                rows.push(vec![ServerAction::UseLocal]);
            }
        }
        for (i, srv) in settings.servers.iter().enumerate() {
            let active = settings.active_server.as_deref() == Some(srv.id.as_str());
            let mut row = Vec::new();
            if !active {
                row.push(ServerAction::SelectSaved(i));
            }
            row.push(ServerAction::RemoveSaved(i));
            rows.push(row);
        }

        // 3. Virtual-User Profiles card (admin only)
        if connected && is_admin {
            rows.push(vec![ServerAction::CreateProfile]);
            for (i, prof) in info.profiles.iter().enumerate() {
                let mut row = Vec::new();
                if prof.id != "admin" {
                    row.push(ServerAction::RegenerateProfileKey(i));
                }
                row.push(ServerAction::EditProfile(i));
                if !prof.is_admin {
                    row.push(ServerAction::DeleteProfile(i));
                }
                rows.push(row);
            }
        }

        // 4. Keys card (admin sees Profile Keys & App Keys; non-admin with can_issue_keys sees own App Keys)
        let can_manage_keys =
            connected && (is_admin || info.can_issue_keys || info.permissions.can_issue_keys);
        if can_manage_keys {
            rows.push(vec![ServerAction::CreateKey]);
            if info.last_created_key.is_some() {
                rows.push(vec![
                    ServerAction::OpenQr,
                    ServerAction::CopyQr,
                    ServerAction::DismissKey,
                ]);
            }
            for (i, k) in info.keys.iter().enumerate() {
                if is_admin || !k.is_profile_key {
                    rows.push(vec![ServerAction::RevokeKey(i)]);
                }
            }
        }

        // 5. Read-Only ROM Folders card
        if connected && is_admin {
            rows.push(vec![ServerAction::AddFolder, ServerAction::Rescan]);
            for i in 0..info.folders.len() {
                rows.push(vec![ServerAction::RemoveFolder(i)]);
            }
        }

        // 6. Metadata & Artwork Scraper card
        if connected && is_admin {
            rows.push(vec![ServerAction::OpenMetadata, ServerAction::ScrapeMissing]);
        }

        // 7. Local Server Cache card
        if show_cache {
            rows.push(vec![ServerAction::ClearCache]);
        }

        // 7b. Live Rooms card
        if connected && info.permissions.allow_multiplayer {
            rows.push(vec![ServerAction::LiveRooms]);
        }

        // 8. Sign-in & Reverse Proxy card
        if connected && is_admin {
            if let Some(si) = &info.signin {
                rows.push(vec![
                    ServerAction::TestOidc,
                    ServerAction::TestProxy,
                    ServerAction::RefreshSignIn,
                ]);
                for (s_idx, item) in si.settings.iter().enumerate() {
                    if item.writable {
                        rows.push(vec![if item.is_bool {
                            ServerAction::ToggleSignIn(s_idx)
                        } else {
                            ServerAction::EditSignIn(s_idx)
                        }]);
                    }
                }
                rows.push(vec![ServerAction::EditNewUserPolicy]);
                for (idx, login) in si.logins.iter().enumerate() {
                    let mut row = Vec::new();
                    if login.held {
                        row.push(ServerAction::PatchProfile { index: idx, action: "approve" });
                    }
                    if login.bound {
                        row.push(ServerAction::PatchProfile { index: idx, action: "unbind" });
                    }
                    row.push(ServerAction::EditLoginProfile(idx));
                    row.push(ServerAction::PatchProfile { index: idx, action: "admin" });
                    row.push(ServerAction::PatchProfile { index: idx, action: "disable" });
                    rows.push(row);
                }
            } else {
                rows.push(vec![ServerAction::RefreshSignIn]);
            }
        }

        rows
    }

    /// Currently focused action button on `Settings -> Server`, if any.
    #[must_use]
    pub fn focused_server_action(&self, settings: &Settings) -> Option<ServerAction> {
        let rows = self.server_action_rows(settings);
        if rows.is_empty() {
            return None;
        }
        let r = self.server_row.min(rows.len() - 1);
        let row = &rows[r];
        let c = self.server_col.min(row.len().saturating_sub(1));
        row.get(c).copied()
    }

    fn activate_server_action(&mut self, action: ServerAction, settings: &Settings) -> Effect {
        let info = &self.facts.server_info;
        match action {
            ServerAction::SignOut => Effect::ServerSignOut,
            ServerAction::DownloadClient => Effect::OpenUrl(FRONTEND_RELEASES_URL.into()),
            ServerAction::PairServer => Effect::ServerPairServer,
            ServerAction::UseLocal => Effect::ServerSelectSource(None),
            ServerAction::SelectSaved(i) => settings
                .servers
                .get(i)
                .map_or(Effect::None, |s| Effect::ServerSelectSource(Some(s.id.clone()))),
            ServerAction::RemoveSaved(i) => settings
                .servers
                .get(i)
                .map_or(Effect::None, |s| Effect::ServerRemoveSaved(s.id.clone())),
            ServerAction::CreateProfile => {
                self.open_profile_edit(None);
                Effect::None
            }
            ServerAction::RegenerateProfileKey(i) => {
                if let Some(p) = info.profiles.get(i).cloned()
                    && p.id != "admin"
                {
                    self.ask_regenerate_server_profile_key(p.id, p.name);
                }
                Effect::None
            }
            ServerAction::EditProfile(i) => {
                self.open_profile_edit(Some(i));
                Effect::None
            }
            ServerAction::DeleteProfile(i) => {
                if let Some(p) = info.profiles.get(i).cloned() {
                    self.ask_delete_server_profile(p.id, p.name, p.key_count);
                }
                Effect::None
            }
            ServerAction::CreateKey => {
                self.open_create_app_key();
                Effect::None
            }
            ServerAction::OpenQr => {
                self.qr_open = true;
                Effect::None
            }
            ServerAction::CopyQr => {
                self.server_qr_copy_text().map_or(Effect::None, Effect::ServerCopy)
            }
            ServerAction::DismissKey => Effect::ServerDismissKey,
            ServerAction::RevokeKey(i) => {
                info.keys.get(i).map_or(Effect::None, |k| Effect::ServerRevokeKey(k.id.clone()))
            }
            ServerAction::AddFolder => Effect::ServerAddFolder(String::new()),
            ServerAction::Rescan => Effect::ServerRescan,
            ServerAction::RemoveFolder(i) => {
                info.folders.get(i).cloned().map_or(Effect::None, Effect::ServerRemoveFolder)
            }
            ServerAction::OpenMetadata => Effect::ServerOpenMetadata,
            ServerAction::ScrapeMissing => Effect::ServerScrapeMissing,
            ServerAction::ClearCache => Effect::ServerClearCache,
            ServerAction::LiveRooms => Effect::LiveRooms,
            ServerAction::TestOidc => Effect::ServerTestSignIn("oidc".to_owned()),
            ServerAction::TestProxy => Effect::ServerTestSignIn("proxy".to_owned()),
            ServerAction::RefreshSignIn => Effect::ServerRefreshSignIn,
            ServerAction::ToggleSignIn(i) => info
                .signin
                .as_ref()
                .and_then(|si| si.settings.get(i))
                .map_or(Effect::None, |s| Effect::ServerToggleSignIn(s.key.clone())),
            ServerAction::EditSignIn(i) => info
                .signin
                .as_ref()
                .and_then(|si| si.settings.get(i))
                .map_or(Effect::None, |s| Effect::ServerEditSignIn(s.key.clone())),
            ServerAction::EditNewUserPolicy => {
                self.open_new_user_policy_edit();
                Effect::None
            }
            ServerAction::EditLoginProfile(i) => {
                if let Some(pid) = info
                    .signin
                    .as_ref()
                    .and_then(|si| si.logins.get(i))
                    .map(|l| l.profile_id.clone())
                {
                    self.open_profile_edit_by_id(&pid);
                }
                Effect::None
            }
            ServerAction::PatchProfile { index, action } => info
                .signin
                .as_ref()
                .and_then(|si| si.logins.get(index))
                .map_or(Effect::None, |login| Effect::ServerPatchProfile {
                    id: login.profile_id.clone(),
                    action: action.to_owned(),
                }),
        }
    }

    fn press_server(&mut self, button: Button, settings: &mut Settings) -> Effect {
        let rows = self.server_action_rows(settings);
        if rows.is_empty() {
            if matches!(button, Button::Left | Button::East) {
                self.sidebar_focus = true;
            }
            return Effect::None;
        }
        self.server_row = self.server_row.min(rows.len() - 1);
        self.server_col = self.server_col.min(rows[self.server_row].len().saturating_sub(1));
        match button {
            Button::Up => {
                self.server_row = (self.server_row + rows.len() - 1) % rows.len();
                self.server_col =
                    self.server_col.min(rows[self.server_row].len().saturating_sub(1));
                Effect::None
            }
            Button::Down => {
                self.server_row = (self.server_row + 1) % rows.len();
                self.server_col =
                    self.server_col.min(rows[self.server_row].len().saturating_sub(1));
                Effect::None
            }
            Button::Left => {
                if self.server_col > 0 {
                    self.server_col -= 1;
                } else {
                    self.sidebar_focus = true;
                }
                Effect::None
            }
            Button::Right => {
                if self.server_col + 1 < rows[self.server_row].len() {
                    self.server_col += 1;
                }
                Effect::None
            }
            Button::South => {
                let act = rows[self.server_row][self.server_col];
                self.activate_server_action(act, settings)
            }
            Button::East => {
                self.sidebar_focus = true;
                Effect::None
            }
            _ => Effect::None,
        }
    }

    fn press_about(&mut self, button: Button) -> Effect {
        const URLS: [&str; 3] = [
            "https://github.com/emuforge/frontend/issues/new",
            "https://github.com/emuforge/harness",
            "https://emuforge.org",
        ];
        let total = URLS.len() + self.facts.pending_reports.len();
        self.about_selected = self.about_selected.min(total.saturating_sub(1));
        match button {
            Button::Up => {
                self.about_selected = (self.about_selected + total - 1) % total;
                Effect::None
            }
            Button::Down => {
                self.about_selected = (self.about_selected + 1) % total;
                Effect::None
            }
            Button::Left => {
                if self.about_selected > 0 && self.about_selected < URLS.len() {
                    self.about_selected -= 1;
                } else {
                    self.sidebar_focus = true;
                }
                Effect::None
            }
            Button::Right => {
                if self.about_selected + 1 < URLS.len() {
                    self.about_selected += 1;
                }
                Effect::None
            }
            Button::South => {
                if self.about_selected < URLS.len() {
                    Effect::OpenUrl(URLS[self.about_selected].to_owned())
                } else {
                    Effect::FilePendingReport(self.about_selected - URLS.len())
                }
            }
            _ => Effect::None,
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
        let first_region = rows.iter().position(|r| matches!(r.act, Act::Region(_))).unwrap_or(0);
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
                    self.chosen = self.chosen.saturating_sub(1).max(first_region);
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
                } else if let Some(row) = rows.get(self.chosen) {
                    self.activate(&row.act.clone(), 0, settings)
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
        if matches!(self.page, Page::Main)
            && self.category == Category::CoreSettings
            && self.back_core_settings()
        {
            return Effect::None;
        }
        if matches!(self.page, Page::Main) && self.category == Category::Saves && self.back_saves()
        {
            return Effect::None;
        }
        if matches!(self.page, Page::Main) && self.category == Category::Docs && self.back_docs() {
            return Effect::DocsScroll(DocsScroll::Top);
        }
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
                settings.mobile_mode = def.mobile_mode;
                settings.online = def.online;
                settings.provider = def.provider;
                settings.arcade_provider = def.arcade_provider;
                settings.arcade_art = def.arcade_art;
                settings.ask_version_on_launch = def.ask_version_on_launch;
                settings.pinned_versions.clear();
                settings.nav = crate::settings::NavConfig::default();
                settings.core_channels.clear();
                for i in 0..settings.ports.len() {
                    settings.ports[i] = PortConfig::for_port(i);
                }
                settings.nav = crate::settings::NavConfig::default();
                self.nav_capture = None;
                self.controller_editor.hotkeys = forge_app::hotkeys::Hotkeys::default();
                self.controller_editor.save_hotkeys();
                core_settings::clear_all_stores(&self.facts.data);
                self.core_settings.store = CoreProfileStore::default();
                self.core_settings.page = CoreSettingsPage::CoreList;
                self.core_settings.prompt = None;
                self.core_settings.selected = 0;
                self.custom_theme_open = false;
                self.said =
                    Some("Restored all frontend, controller, and core settings to defaults".into());
                Effect::RestoreGeneralDefaults
            }
            ConfirmAction::RestoreGamepadDefaults => {
                for i in 0..settings.ports.len() {
                    settings.ports[i] = PortConfig::for_port(i);
                }
                settings.nav = crate::settings::NavConfig::default();
                self.nav_capture = None;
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
            ConfirmAction::ResetProfileTarget { emulator, target } => {
                self.core_settings.store = CoreProfileStore::load(&self.facts.data, &emulator);
                self.core_settings.store.reset_target(&target);
                let _ = self.core_settings.store.save(&self.facts.data, &emulator);
                let resolved = self.core_settings.store.resolve_for_target(&target);
                let core_dir =
                    core_settings::core_data_dir(&self.facts.data, self.facts.android, &emulator);
                let ctrl_text = core_settings::resolve_launch_controls(&resolved, Some(&core_dir));
                self.controller_editor.apply_controls_text(ctrl_text.as_deref());
                let sys_idx = match &self.core_settings.page {
                    CoreSettingsPage::Edit { system_idx, .. } => *system_idx,
                    _ => self.touch_system,
                };
                let folder = SYSTEMS.get(sys_idx).map_or("nes", |s| s.folder);
                self.touch_layout =
                    core_settings::resolve_launch_touch(&resolved, &self.facts.data, folder);
                self.touch_selected = None;
                self.said = Some(format!("Restored {} to defaults", target.label()));
                Effect::None
            }
            ConfirmAction::ClearGameProfile { emulator, game_id, title } => {
                self.core_settings.store = CoreProfileStore::load(&self.facts.data, &emulator);
                self.core_settings.store.clear_game(&game_id);
                let _ = self.core_settings.store.save(&self.facts.data, &emulator);
                self.said = Some(format!("Cleared custom settings for \"{title}\""));
                Effect::None
            }
            ConfirmAction::DeleteActiveSave { path, title } => {
                match crate::saves::delete_active_save(&path) {
                    Ok(()) => self.said = Some(format!("Deleted battery save for \"{title}\"")),
                    Err(e) => self.said = Some(e),
                }
                Effect::None
            }
            ConfirmAction::RestoreSaveBackup {
                core_dir,
                game_id,
                active_path,
                backup_path,
                title,
            } => {
                match crate::saves::restore_backup_to_save(
                    &core_dir,
                    &game_id,
                    active_path.as_deref(),
                    &backup_path,
                ) {
                    Ok(_) => self.said = Some(format!("Restored backup for \"{title}\"")),
                    Err(e) => self.said = Some(e),
                }
                Effect::None
            }
            ConfirmAction::DeleteSaveBackup { path, name } => {
                match crate::saves::delete_backup(&path) {
                    Ok(()) => self.said = Some(format!("Deleted backup \"{name}\"")),
                    Err(e) => self.said = Some(e),
                }
                Effect::None
            }
            ConfirmAction::ImportSaveFile {
                core_dir,
                game_id,
                active_path,
                import_path,
                title,
            } => {
                match crate::saves::import_save_to_game(
                    &core_dir,
                    &game_id,
                    active_path.as_deref(),
                    &import_path,
                ) {
                    Ok(_) => self.said = Some(format!("Imported save into \"{title}\"")),
                    Err(e) => self.said = Some(e),
                }
                Effect::None
            }
            ConfirmAction::DeleteSaveState { core_dir, emulator, game_id, slot } => {
                match crate::saves::delete_state_slot(&core_dir, emulator, &game_id, slot) {
                    Ok(()) => self.said = Some(format!("Deleted savestate Slot {slot}")),
                    Err(e) => self.said = Some(e),
                }
                Effect::None
            }
            ConfirmAction::AcceptCertificate(pairing) => Effect::ServerPairWith(pairing),
            ConfirmAction::DeleteServerProfile { id, .. } => Effect::ServerDeleteProfile(id),
            ConfirmAction::RevokeServerProfileKeys { id } => Effect::ServerRevokeProfileKeys(id),
            ConfirmAction::RegenerateServerProfileKey { id } => {
                Effect::ServerRegenerateProfileKey(id)
            }
            ConfirmAction::ClearAllSaveStates { core_dir, emulator, game_id, title } => {
                match crate::saves::clear_all_game_states(&core_dir, emulator, &game_id) {
                    Ok(n) => self.said = Some(format!("Cleared {n} savestates for \"{title}\"")),
                    Err(e) => self.said = Some(e),
                }
                Effect::None
            }
        }
    }

    /// Adds a root ROM folder, returning to Library settings.
    pub fn add_rom_root(&mut self, place: Place, settings: &mut Settings) -> Effect {
        let added = settings.add_rom_root(place.clone());
        self.page = Page::Main;
        self.category = Category::Library;
        self.chosen = first_choosable(&self.rows(settings));
        if added {
            let msg = if let Some(root_path) = crate::places::root(&place) {
                let display = crate::places::name(&place);
                let found = crate::places::discover_in_root_named(&root_path, Some(&display));
                if found.is_empty() {
                    "Added folder (no console detected - add it under a console in Per-System Folders if needed)".into()
                } else if found.len() == 1 && found[0].1 == root_path {
                    let sys_name = SYSTEMS[found[0].0].name;
                    if let Some((parent, siblings)) =
                        crate::places::sibling_systems_in_parent(&root_path)
                    {
                        let p =
                            parent.file_name().and_then(|n| n.to_str()).unwrap_or("parent folder");
                        let others = if siblings.len() == 1 {
                            "1 other console".to_owned()
                        } else {
                            format!("{} other consoles", siblings.len())
                        };
                        format!("Added {sys_name} folder ({p} also has {others})")
                    } else {
                        format!("Added {sys_name} folder")
                    }
                } else {
                    format!("Added ROM folder ({} consoles detected)", found.len())
                }
            } else {
                "Added ROM folder and scanned matching console subfolders".into()
            };
            self.said = Some(msg);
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

    /// Asks if a server's certificate, which nobody vouches for, is accepted.
    pub fn ask_certificate(&mut self, url: &str, sha256: &str, changed: bool, pairing: String) {
        let why = if changed {
            "It has another certificate than the one you accepted, and nobody vouches for it."
        } else {
            "Nobody vouches for its certificate: servers at home mostly make their own."
        };
        let groups: Vec<String> =
            sha256.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect();
        self.confirm = Some(Confirm {
            question: format!("Trust {}?", url.trim_start_matches("https://")),
            detail: format!("{why} SHA-256: {}", groups.join(" ")),
            no_label: "Cancel",
            yes_label: "Accept",
            yes: !changed,
            action: ConfirmAction::AcceptCertificate(pairing),
        });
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

    /// Prompts to restore ALL frontend, controller, and per-core/profile settings to defaults
    /// (ROM folders, game files, saves, and savestates are never touched).
    pub fn ask_restore_general_defaults(&mut self) {
        self.confirm = Some(Confirm {
            question: "Restore ALL settings to defaults?".into(),
            detail: "Full reset across the board: resets appearance, preferences, controller ports, hotkeys, and every core's Default profile, custom profiles, and per-game overrides. ROM folders, games, saves, and savestates are kept.".into(),
            no_label: crate::i18n::t("common.cancel"),
            yes_label: crate::i18n::t("settings.appearance.restore_defaults"),
            yes: false,
            action: ConfirmAction::RestoreGeneralDefaults,
        });
    }

    /// Prompts to restore all 4 gamepad ports, hotkeys, and active console bindings to defaults.
    pub fn ask_restore_gamepad_defaults(&mut self) {
        self.confirm = Some(Confirm {
            question: "Restore all gamepad settings to defaults?".into(),
            detail: "Resets all 4 controller ports, hotkeys, and active console mappings.".into(),
            no_label: crate::i18n::t("common.cancel"),
            yes_label: crate::i18n::t("game_menu.restore_defaults"),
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
            // The folders of a server are its own.
            Act::AddRomRoot if dir == 0 && self.facts.server_mode => {
                Effect::ServerAddFolder(String::new())
            }
            Act::LookAgain if dir == 0 && self.facts.server_mode => Effect::ServerRescan,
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
            Act::LookAgain if dir == 0 => Effect::RescanLocal,
            #[cfg(not(target_family = "wasm"))]
            Act::DeepScanLibrary if dir == 0 => Effect::DeepScanLibrary,
            #[cfg(not(target_family = "wasm"))]
            Act::ClearServerCache if dir == 0 => Effect::ServerClearCache,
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
            Act::HideUnidentified => {
                let next = match dir {
                    -1 => false,
                    1 => true,
                    _ => !settings.hide_unidentified,
                };
                if next == settings.hide_unidentified {
                    return Effect::None;
                }
                settings.hide_unidentified = next;
                Effect::HideUnidentified
            }
            Act::SortMode => {
                let len = crate::home::FORGE_SORTS.len() as isize;
                let step = if dir == 0 { 1 } else { dir };
                settings.sort_mode = (settings.sort_mode as isize + step).rem_euclid(len) as usize;
                Effect::SortMode
            }
            Act::AskVersionOnLaunch => {
                let next = match dir {
                    -1 => false,
                    1 => true,
                    _ => !settings.ask_version_on_launch,
                };
                if next == settings.ask_version_on_launch {
                    return Effect::None;
                }
                settings.ask_version_on_launch = next;
                Effect::AskVersionOnLaunch
            }
            Act::ClearPinnedVersions if dir == 0 => {
                let n = settings.pinned_versions.len();
                settings.pinned_versions.clear();
                self.said = Some(if n == 1 {
                    "Cleared 1 pinned version".into()
                } else {
                    format!("Cleared {n} pinned versions")
                });
                Effect::PinnedVersions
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
                let by = if dir == 0 { 1 } else { dir };
                let next = settings.provider.step(ProviderChoice::CONSOLES, by);
                if next == settings.provider {
                    return Effect::None;
                }
                settings.provider = next;
                Effect::Provider
            }
            Act::ArcadeProvider if !self.igdb_linked() => {
                settings.arcade_provider = ProviderChoice::ArcadeDb;
                self.said = Some("Link an IGDB account below to choose it for arcade games".into());
                Effect::ArcadeProvider
            }
            Act::ArcadeProvider => {
                let by = if dir == 0 { 1 } else { dir };
                settings.arcade_provider =
                    settings.arcade_provider.step(ProviderChoice::ARCADE, by);
                Effect::ArcadeProvider
            }
            Act::ArcadeBanner => {
                settings.arcade_art.banner =
                    settings.arcade_art.banner.step(if dir == 0 { 1 } else { dir });
                Effect::ArcadeArt
            }
            Act::ArcadeCover => {
                settings.arcade_art.cover =
                    settings.arcade_art.cover.step(if dir == 0 { 1 } else { dir });
                Effect::ArcadeArt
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
    use crate::i18n::t;
    let discovered = browser.at.as_ref().map_or(0, |at| crate::places::discover_in_root(at).len());
    browser
        .rows
        .iter()
        .enumerate()
        .map(|(at, row)| match row {
            browse::Row::Use => {
                Row::new(t("settings.chrome.use_this_roms_folder"), Kind::Action, Act::Browse(at))
                    .icon(ui::CHECK)
                    .value(if discovered == 1 {
                        "1 console subfolder matched".into()
                    } else {
                        format!("{discovered} console subfolders matched")
                    })
            }
            browse::Row::Up => {
                let label = if browser.at.as_ref().is_some_and(|a| a.parent().is_some()) {
                    t("settings.chrome.up_a_folder")
                } else {
                    t("settings.chrome.places")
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
    use crate::i18n::t;
    browser
        .rows
        .iter()
        .enumerate()
        .map(|(at, row)| match row {
            browse::Row::Use => {
                Row::new(t("settings.chrome.use_this_folder"), Kind::Action, Act::Browse(at))
                    .icon(ui::CHECK)
                    .value(count_text(browser.games_here) + " right here")
            }
            browse::Row::Up => {
                let label = if browser.at.as_ref().is_some_and(|a| a.parent().is_some()) {
                    t("settings.chrome.up_a_folder")
                } else {
                    t("settings.chrome.places")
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
    fn back_closes_a_qr_code_and_not_the_settings() {
        let mut settings = Settings::default();
        let mut setup = Setup::new(facts());
        setup.category = Category::Server;
        (setup.sidebar_focus, setup.qr_open) = (true, true);
        assert!(matches!(setup.press(Button::East, &mut settings), Effect::None));
        assert!(!setup.qr_open && setup.sidebar_focus);
    }

    #[test]
    fn the_folders_of_a_server_are_its_own() {
        let facts = |is_admin| Facts {
            server_mode: true,
            server_info: ServerInfo {
                folders: vec!["/srv/roms".into()],
                is_admin,
                ..ServerInfo::default()
            },
            ..Facts::default()
        };
        let mut settings = Settings::default();
        settings.rom_roots.push(Place::Path("/home/me/roms".into()));
        let mut setup = Setup::new(facts(true));
        let names: Vec<String> =
            setup.library_rows(&settings).into_iter().map(|row| row.label).collect();
        assert!(names.contains(&"/srv/roms".into()) && names.contains(&"Add ROM Folder".into()));
        assert!(!names.iter().any(|n| n == "/home/me/roms" || n == "PER-SYSTEM FOLDERS"));
        let add = setup.activate(&Act::AddRomRoot, 0, &mut settings);
        assert!(matches!(add, Effect::ServerAddFolder(_)) && matches!(setup.page, Page::Main));
        assert!(matches!(setup.activate(&Act::LookAgain, 0, &mut settings), Effect::ServerRescan));
        // A player has nothing there that the server would refuse.
        let names: Vec<String> =
            Setup::new(facts(false)).library_rows(&settings).into_iter().map(|r| r.label).collect();
        assert!(!names.iter().any(|n| n == "Add ROM Folder" || n == "Rescan All Folders"));
    }

    #[test]
    fn arcade_games_have_igdb_only_with_an_account() {
        let mut settings = Settings::default();
        let mut setup = Setup::new(facts());
        (setup.igdb_client_id, setup.igdb_client_secret) = (String::new(), String::new());
        assert_eq!(settings.arcade_provider, ProviderChoice::ArcadeDb);
        setup.activate(&Act::ArcadeProvider, 0, &mut settings);
        assert_eq!(settings.arcade_provider, ProviderChoice::ArcadeDb);
        assert!(setup.said.is_some(), "it says what is missing");
        (setup.igdb_client_id, setup.igdb_client_secret) = ("id".into(), "secret".into());
        setup.activate(&Act::ArcadeProvider, 0, &mut settings);
        assert_eq!(settings.arcade_provider, ProviderChoice::Igdb);
        setup.activate(&Act::ArcadeProvider, 0, &mut settings);
        assert_eq!(settings.arcade_provider, ProviderChoice::ArcadeDb);
        // The other systems' provider is never one that only knows the arcade.
        assert_eq!(Settings::parse("provider = arcadedb").provider, ProviderChoice::RegVault);
        assert_eq!(
            Settings::parse("arcade_provider = regvault").arcade_provider,
            ProviderChoice::ArcadeDb
        );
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
        assert_eq!(settings.theme.style, crate::theme::UiStyle::Deck);
        // South on section 0 cycles Interface Style (DECK -> KART)
        assert_eq!(setup.press(Button::South, &mut settings), Effect::Scheme);
        assert_eq!(settings.theme.style, crate::theme::UiStyle::Kart);
        // Down to section 1 (Mobile Mode), South toggles Mobile Mode on
        setup.press(Button::Down, &mut settings);
        assert!(!settings.mobile_mode);
        assert_eq!(setup.press(Button::South, &mut settings), Effect::MobileMode);
        assert!(settings.mobile_mode);
        // Down to section 2 (Collection View), South cycles View (Showcase -> Compact)
        setup.press(Button::Down, &mut settings);
        assert_eq!(settings.view, Layout::Showcase);
        assert_eq!(setup.press(Button::South, &mut settings), Effect::View);
        assert_eq!(settings.view, Layout::Compact);
        // Down to section 3 (Theme Mode), South cycles Dark -> Light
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
        settings.view = Layout::Compact;
        settings.theme.style = crate::theme::UiStyle::Forge01;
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
        assert_eq!(settings.view, Layout::Showcase);
        assert_eq!(settings.theme.style, crate::theme::UiStyle::Deck);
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

    #[test]
    fn back_button_steps_through_submenus_before_closing_settings() {
        let mut settings = Settings::default();
        let mut setup = Setup::new(facts());
        setup.set_category(Category::CoreSettings, &settings);
        assert!(!setup.in_submenu());
        assert_eq!(setup.back_button_label(), "Back to Library");

        setup.open_core_hub("nesemu", "NES", 0);
        assert!(setup.in_submenu());
        assert_eq!(setup.back_button_label(), "Back");

        setup.open_profile_editor(
            "nesemu",
            "NES",
            0,
            ProfileTarget::Default,
            ProfileEditorTab::Video,
        );
        assert_eq!(setup.back_button_label(), "Back");
        // Edit -> CoreHub
        assert_eq!(setup.back_button(&mut settings), Effect::None);
        assert!(matches!(setup.core_settings.page, CoreSettingsPage::CoreHub { .. }));
        // CoreHub -> CoreList
        assert_eq!(setup.back_button(&mut settings), Effect::None);
        assert!(matches!(setup.core_settings.page, CoreSettingsPage::CoreList));
        assert_eq!(setup.back_button_label(), "Back to Library");
        // CoreList -> Close
        assert_eq!(setup.back_button(&mut settings), Effect::Close);
    }

    #[test]
    fn per_profile_and_global_restore_defaults_work_as_expected() {
        let dir = tempfile::tempdir().unwrap();
        let mut f = facts();
        f.data = dir.path().to_path_buf();
        let mut settings = Settings::default();
        settings.add_rom_root(Place::Path(PathBuf::from("/my-roms")));
        let mut setup = Setup::new(f);

        // Seed a named profile with custom settings
        let mut store = CoreProfileStore::default();
        store.default.settings.insert("vsync".into(), "0".into());
        store.create_profile("CRT", None).unwrap();
        store.profiles.get_mut("CRT").unwrap().settings.insert("aspect".into(), "1".into());
        store.save(dir.path(), "nesemu").unwrap();

        // Restore just the named profile via per-profile Restore Defaults
        setup.set_category(Category::CoreSettings, &settings);
        setup.open_profile_editor(
            "nesemu",
            "NES",
            0,
            ProfileTarget::Named("CRT".into()),
            ProfileEditorTab::Video,
        );
        setup.ask_reset_profile_target();
        assert!(setup.confirm.is_some());
        assert_eq!(setup.answer(true, &mut settings), Effect::None);
        let reloaded = CoreProfileStore::load(dir.path(), "nesemu");
        assert!(reloaded.profiles.contains_key("CRT"), "named profile kept");
        assert!(reloaded.profiles["CRT"].is_empty(), "named profile overrides cleared");
        assert!(!reloaded.default.is_empty(), "core Default untouched by named profile reset");

        // Now full Restore All Defaults wipes core_settings/*.json and ports, keeping ROM roots
        settings.ports[0].deadzone = 40;
        setup.ask_restore_general_defaults();
        assert_eq!(setup.answer(true, &mut settings), Effect::RestoreGeneralDefaults);
        assert_eq!(settings.ports[0].deadzone, 15);
        assert_eq!(settings.rom_roots.len(), 1);
        let after_all = CoreProfileStore::load(dir.path(), "nesemu");
        assert!(after_all.default.is_empty());
        assert!(after_all.profiles.is_empty());
    }

    #[test]
    fn controller_nav_reaches_sidebar_restore_and_prompt_osk() {
        let mut settings = Settings::default();
        let mut setup = Setup::new(facts());
        // Up from top category (Library) focuses bottom "Restore All Defaults" button
        assert_eq!(setup.category, Category::Library);
        setup.press(Button::Up, &mut settings);
        assert!(setup.sidebar_restore_focus);
        setup.press(Button::South, &mut settings);
        assert!(setup.confirm.is_some());
        setup.press(Button::East, &mut settings);
        assert!(setup.confirm.is_none());

        // Profile name prompt supports desktop gamepad OSK navigation
        setup.set_category(Category::CoreSettings, &settings);
        setup.open_core_hub("nesemu", "NES", 0);
        setup.start_profile_name_prompt(ProfileNamePromptKind::Create, "");
        setup.press(Button::Down, &mut settings); // activates OSK cursor
        assert!(setup.core_settings.prompt.as_ref().unwrap().osk_cursor.is_some());
        setup.press(Button::South, &mut settings); // types a character
        assert!(!setup.core_settings.prompt.as_ref().unwrap().text.is_empty());
        setup.press(Button::West, &mut settings); // backspaces
        assert!(setup.core_settings.prompt.as_ref().unwrap().text.is_empty());
    }

    #[test]
    fn server_tab_gamepad_navigates_and_activates_all_controls() {
        let mut settings = Settings::default();
        settings.servers.push(crate::settings::ServerProfile {
            id: "home".into(),
            name: "Home NAS".into(),
            url: "http://192.168.1.50:8080".into(),
            profile: "Admin".into(),
            key: "efk_test".into(),
        });
        let mut setup = Setup::new(facts());
        setup.set_category(Category::Server, &settings);
        assert!(setup.sidebar_focus);

        // Entering the Server pane from the sidebar focuses "+ Pair Server"
        setup.press(Button::Right, &mut settings);
        assert!(!setup.sidebar_focus);
        assert_eq!(setup.focused_server_action(&settings), Some(ServerAction::PairServer));
        assert_eq!(setup.press(Button::South, &mut settings), Effect::ServerPairServer);

        // Down moves to the saved server row (Switch, then Right moves to Remove)
        setup.press(Button::Down, &mut settings);
        assert_eq!(setup.focused_server_action(&settings), Some(ServerAction::SelectSaved(0)));
        assert_eq!(
            setup.press(Button::South, &mut settings),
            Effect::ServerSelectSource(Some("home".into()))
        );
        setup.press(Button::Right, &mut settings);
        assert_eq!(setup.focused_server_action(&settings), Some(ServerAction::RemoveSaved(0)));
        assert_eq!(
            setup.press(Button::South, &mut settings),
            Effect::ServerRemoveSaved("home".into())
        );

        // Left steps back to Switch, and Left again returns to sidebar
        setup.press(Button::Left, &mut settings);
        assert_eq!(setup.focused_server_action(&settings), Some(ServerAction::SelectSaved(0)));
        setup.press(Button::Left, &mut settings);
        assert!(setup.sidebar_focus);

        // Connected admin mode exposes Sign Out, profiles, keys, folders, scraper, cache, rooms
        setup.facts.server_mode = true;
        setup.facts.server_info.is_admin = true;
        setup.facts.server_info.folders = vec!["/roms".into()];
        setup.facts.server_info.last_created_key = Some("efk_new".into());
        setup.facts.server_info.last_created_qr = Some("efk_new@http://192.168.1.50:8080".into());
        setup.set_category(Category::Server, &settings);
        setup.press(Button::Right, &mut settings);
        assert_eq!(setup.focused_server_action(&settings), Some(ServerAction::SignOut));
        assert_eq!(setup.press(Button::South, &mut settings), Effect::ServerSignOut);

        let all_actions: Vec<ServerAction> =
            setup.server_action_rows(&settings).into_iter().flatten().collect();
        assert!(all_actions.contains(&ServerAction::CreateKey));
        assert!(all_actions.contains(&ServerAction::OpenQr));
        assert!(all_actions.contains(&ServerAction::CopyQr));
        assert!(all_actions.contains(&ServerAction::AddFolder));
        assert!(all_actions.contains(&ServerAction::Rescan));
        assert!(all_actions.contains(&ServerAction::RemoveFolder(0)));
        assert!(all_actions.contains(&ServerAction::ScrapeMissing));
        assert!(all_actions.contains(&ServerAction::LiveRooms));
        assert!(all_actions.contains(&ServerAction::RefreshSignIn));
    }

    #[test]
    fn ordered_core_indices_are_alphabetical_by_display_name() {
        let setup = Setup::new(facts());
        let order = setup.ordered_core_indices();
        assert_eq!(order.len(), SYSTEMS.len());
        let names: Vec<String> =
            order.iter().map(|&i| SYSTEMS[i].name.to_ascii_lowercase()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
    }
}
