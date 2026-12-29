//! **The front end's settings**, kept in `settings.txt` in its data folder: a line for each, its
//! name, `=` and its value. Lines that it does not know are kept as they are, so that a newer
//! version's settings survive an older one, and other parts of the app can read their own.
//!
//! ```text
//! view = list
//! regions = world, usa, europe, japan
//! fullscreen = off
//! online = on
//! folder = md /games/Mega Drive
//! folder = snes content://com.android.externalstorage.documents/tree/primary%3AGames
//! ```
//!
//! | Name | Values | What it is |
//! |---|---|---|
//! | `view` | `list`, `tiles` | how games are shown when the app starts; Select changes it, and it is kept |
//! | `regions` | regions, by `,` | the order of regions for a game's usual version; others come after them |
//! | `fullscreen` | `on`, `off` | the window, on the desktop; F11 changes it, and it is kept |
//! | `online` | `on`, `off` | whether games are looked up on the network (names, pictures): **off sends nothing** |
//! | `folder` | a system, a space, a folder | a folder of a system's games, one line for each |
//! | `libretro` | a folder | the player's folder of libretro cores, on the desktop (`crate::libretro`); used from the next start |
//!
//! **Before this file, the folders were in `folders.txt`,** a line for each with the system and the
//! folder. When there is no `settings.txt`, they are read from there, and the first change writes
//! them here. `folders.txt` is left as it was.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use forge_app::shell::Button;

use crate::cores::Channel;
use crate::home::Layout;
use crate::meta::{ArcadeArt, ArcadeBanner, ArcadeCover, ProviderChoice};
use crate::theme::ThemeSpec;

/// The settings' file, in the data folder.
pub const FILE: &str = "settings.txt";

/// The file that had the folders before [`FILE`].
pub const OLD_FILE: &str = "folders.txt";

/// The name of the switch for looking games up on the network. Whatever looks them up reads it
/// ([`Settings::online`]).
pub const ONLINE: &str = "online";

/// **The regions that the player can put in order,** by the names that No-Intro's and Redump's
/// files have in brackets, made lower case. The order is the usual one, for a player who chose
/// none.
pub const REGIONS: [&str; 14] = [
    "world",
    "usa",
    "europe",
    "japan",
    "uk",
    "canada",
    "australia",
    "germany",
    "france",
    "spain",
    "italy",
    "korea",
    "brazil",
    "asia",
];

/// Where a system's games are.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    /// A folder.
    Path(PathBuf),
    /// A folder that Android's folder picker gave, by its tree's address (`content://...`). The
    /// app reads it only through the picker's grant.
    Tree(String),
}

impl Place {
    /// It, as the settings' file has it.
    pub fn text(&self) -> String {
        match self {
            Self::Path(path) => path.display().to_string(),
            Self::Tree(tree) => tree.clone(),
        }
    }

    /// It, from the settings' file.
    pub fn parse(text: &str) -> Self {
        if text.starts_with("content://") {
            Self::Tree(text.to_owned())
        } else {
            Self::Path(PathBuf::from(text))
        }
    }
}

/// A folder of a system's games.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Folder {
    /// The system, by its folder's name (`md`).
    pub system: String,
    /// Where it is.
    pub place: Place,
}

/// Configuration for one controller port (Player 1 to Player 4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortConfig {
    /// Whether a virtual controller is plugged into this port.
    pub connected: bool,
    /// Selected physical input device (`"Auto"`, `"Keyboard"`, or a specific gamepad name).
    pub device: String,
    /// Analog stick deadzone percentage (5 to 45).
    pub deadzone: u8,
    /// Whether rumble feedback is enabled on this port.
    pub rumble: bool,
    /// Rumble intensity percentage (0 to 100).
    pub rumble_strength: u8,
    /// Named profile label associated with this port.
    pub profile: String,
}

impl PortConfig {
    /// Default configuration for port `index` (0 = Player 1 connected, 1..3 auto-connected on pad).
    pub fn for_port(index: usize) -> Self {
        Self {
            connected: index == 0,
            device: "Auto".into(),
            deadzone: 15,
            rumble: true,
            rumble_strength: 80,
            profile: "Default".into(),
        }
    }

    /// Converts this port's settings into [`forge_app::standalone::PortTuning`] for live play.
    pub fn to_tuning(&self, _index: usize) -> forge_app::standalone::PortTuning {
        let device_name = match self.device.as_str() {
            "Auto" | "Keyboard" | "" => None,
            other => Some(other.to_owned()),
        };
        forge_app::standalone::PortTuning {
            connected: self.connected,
            device_name,
            deadzone: f32::from(self.deadzone) / 100.0,
            range: 1.0,
            rumble: self.rumble,
            rumble_strength: f32::from(self.rumble_strength) / 100.0,
        }
    }

    fn text(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}|{}",
            on_off(self.connected),
            self.device.replace('|', " "),
            self.deadzone,
            on_off(self.rumble),
            self.rumble_strength,
            self.profile.replace('|', " ")
        )
    }

    fn parse(value: &str, index: usize) -> Self {
        let mut cfg = Self::for_port(index);
        let parts: Vec<&str> = value.split('|').collect();
        if let Some(p) = parts.first() {
            cfg.connected = *p == "on";
        }
        if let Some(p) = parts.get(1)
            && !p.trim().is_empty()
        {
            cfg.device = p.trim().to_owned();
        }
        if let Some(p) = parts.get(2)
            && let Ok(dz) = p.trim().parse::<u8>()
        {
            cfg.deadzone = dz.clamp(5, 45);
        }
        if let Some(p) = parts.get(3) {
            cfg.rumble = *p != "off";
        }
        if let Some(p) = parts.get(4)
            && let Ok(st) = p.trim().parse::<u8>()
        {
            cfg.rumble_strength = st.min(100);
        }
        if let Some(p) = parts.get(5)
            && !p.trim().is_empty()
        {
            cfg.profile = p.trim().to_owned();
        }
        cfg
    }
}

/// High-level frontend navigation action that can be rebound or unbound in
/// `Settings -> Controllers -> Navigation`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavAction {
    /// Confirm selection / launch game (`South` / A by default).
    Confirm,
    /// Back / cancel (`East` / B by default).
    Back,
    /// Versions & Core picker or Game Actions menu (`West` / X by default).
    VersionsOrActions,
    /// Open library search (`North` / Y by default).
    Search,
    /// Open quick menu / settings (`Start` by default).
    QuickMenu,
    /// Open Game Info / details (`Select` by default).
    GameInfo,
    /// Previous system tab (`L1` / LB by default).
    PrevTab,
    /// Next system tab (`R1` / RB by default).
    NextTab,
    /// Jump to previous alphabet letter (`L2` / LT by default).
    PrevLetter,
    /// Jump to next alphabet letter (`R2` / RT by default).
    NextLetter,
}

impl NavAction {
    /// All customizable frontend navigation actions in display order.
    pub const ALL: [Self; 10] = [
        Self::Confirm,
        Self::Back,
        Self::VersionsOrActions,
        Self::Search,
        Self::QuickMenu,
        Self::GameInfo,
        Self::PrevTab,
        Self::NextTab,
        Self::PrevLetter,
        Self::NextLetter,
    ];

    /// Stable lowercase key used in `settings.txt` (`nav_bind = <key> <button|none>`).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Confirm => "confirm",
            Self::Back => "back",
            Self::VersionsOrActions => "versions_or_actions",
            Self::Search => "search",
            Self::QuickMenu => "quick_menu",
            Self::GameInfo => "game_info",
            Self::PrevTab => "prev_tab",
            Self::NextTab => "next_tab",
            Self::PrevLetter => "prev_letter",
            Self::NextLetter => "next_letter",
        }
    }

    /// Parses a `NavAction` from its `settings.txt` key.
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        match key.trim().to_ascii_lowercase().as_str() {
            "confirm" => Some(Self::Confirm),
            "back" => Some(Self::Back),
            "versions_or_actions" => Some(Self::VersionsOrActions),
            "search" => Some(Self::Search),
            "quick_menu" => Some(Self::QuickMenu),
            "game_info" => Some(Self::GameInfo),
            "prev_tab" => Some(Self::PrevTab),
            "next_tab" => Some(Self::NextTab),
            "prev_letter" => Some(Self::PrevLetter),
            "next_letter" => Some(Self::NextLetter),
            _ => None,
        }
    }

    /// Human-readable label shown in `Settings -> Controllers -> Navigation`.
    #[must_use]
    pub fn label(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Confirm => t("settings.controllers.nav_confirm"),
            Self::Back => t("settings.controllers.nav_back"),
            Self::VersionsOrActions => t("settings.controllers.nav_versions"),
            Self::Search => t("settings.controllers.nav_search"),
            Self::QuickMenu => t("settings.controllers.nav_quick_menu"),
            Self::GameInfo => t("settings.controllers.nav_game_info"),
            Self::PrevTab => t("settings.controllers.nav_prev_tab"),
            Self::NextTab => t("settings.controllers.nav_next_tab"),
            Self::PrevLetter => t("settings.controllers.nav_prev_letter"),
            Self::NextLetter => t("settings.controllers.nav_next_letter"),
        }
    }

    /// Canonical default frontend button for this action.
    #[must_use]
    pub const fn default_button(self) -> Button {
        match self {
            Self::Confirm => Button::South,
            Self::Back => Button::East,
            Self::VersionsOrActions => Button::West,
            Self::Search => Button::North,
            Self::QuickMenu => Button::Start,
            Self::GameInfo => Button::Select,
            Self::PrevTab => Button::L1,
            Self::NextTab => Button::R1,
            Self::PrevLetter => Button::L2,
            Self::NextLetter => Button::R2,
        }
    }
}

/// Stable lowercase serialization token for a bindable frontend navigation button.
#[must_use]
pub const fn nav_button_key(b: Button) -> Option<&'static str> {
    match b {
        Button::South => Some("south"),
        Button::East => Some("east"),
        Button::West => Some("west"),
        Button::North => Some("north"),
        Button::L1 => Some("l1"),
        Button::R1 => Some("r1"),
        Button::L2 => Some("l2"),
        Button::R2 => Some("r2"),
        Button::Start => Some("start"),
        Button::Select => Some("select"),
        _ => None,
    }
}

/// Parses a gamepad input token (`"south"`, `"east"`, `"l1"`, ...) into a bindable frontend button.
#[must_use]
pub fn parse_nav_button(raw: &str) -> Option<Button> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "south" | "a" | "cross" => Some(Button::South),
        "east" | "b" | "circle" => Some(Button::East),
        "west" | "x" | "square" => Some(Button::West),
        "north" | "y" | "triangle" => Some(Button::North),
        "l1" | "lb" => Some(Button::L1),
        "r1" | "rb" => Some(Button::R1),
        "l2" | "lt" => Some(Button::L2),
        "r2" | "rt" => Some(Button::R2),
        "start" => Some(Button::Start),
        "select" | "back" => Some(Button::Select),
        _ => None,
    }
}

/// Maps a keyboard key name from input capture to the corresponding bindable frontend button.
#[must_use]
pub fn parse_nav_key_as_button(key_name: &str) -> Option<Button> {
    match key_name.trim().to_ascii_lowercase().as_str() {
        "return" | "enter" | "z" => Some(Button::South),
        "backspace" | "x" => Some(Button::East),
        "c" => Some(Button::West),
        "v" | "/" => Some(Button::North),
        "1" => Some(Button::L1),
        "2" => Some(Button::R1),
        "q" | "pageup" => Some(Button::L2),
        "e" | "pagedown" => Some(Button::R2),
        "space" => Some(Button::Start),
        "tab" => Some(Button::Select),
        _ => None,
    }
}

/// Friendly display label for a bound or unbound frontend navigation button.
#[must_use]
pub fn pretty_nav_button(btn: Option<Button>) -> &'static str {
    use crate::i18n::t;
    match btn {
        Some(Button::South) => t("settings.controllers.btn_south"),
        Some(Button::East) => t("settings.controllers.btn_east"),
        Some(Button::West) => t("settings.controllers.btn_west"),
        Some(Button::North) => t("settings.controllers.btn_north"),
        Some(Button::L1) => "L1 / LB",
        Some(Button::R1) => "R1 / RB",
        Some(Button::L2) => "L2 / LT",
        Some(Button::R2) => "R2 / RT",
        Some(Button::Start) => t("settings.controllers.btn_start"),
        Some(Button::Select) => t("settings.controllers.btn_select"),
        Some(_) => t("common.custom"),
        None => t("settings.controllers.unbound"),
    }
}

/// General frontend navigation and input behavior settings (`Settings -> Controllers -> Navigation`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavConfig {
    /// Swap Confirm (`A` / South) and Back (`B` / East) across menus (Nintendo / Japanese layout).
    pub swap_confirm_cancel: bool,
    /// Enable `L2` / `R2` alphabet letter skipping in the game library.
    pub skip_letter_triggers: bool,
    /// Wrap around when stepping past the first or last system tab.
    pub wrap_navigation: bool,
    /// Explicit per-action overrides (`Some(btn)` = bound, `None` = unbound).
    pub bindings: HashMap<NavAction, Option<Button>>,
}

impl Default for NavConfig {
    fn default() -> Self {
        Self {
            swap_confirm_cancel: false,
            skip_letter_triggers: true,
            wrap_navigation: true,
            bindings: HashMap::new(),
        }
    }
}

impl NavConfig {
    /// Effective button currently bound to `action`, or `None` if explicitly unbound.
    #[must_use]
    pub fn binding(&self, action: NavAction) -> Option<Button> {
        if let Some(&override_btn) = self.bindings.get(&action) {
            return override_btn;
        }
        if self.swap_confirm_cancel {
            match action {
                NavAction::Confirm => return Some(Button::East),
                NavAction::Back => return Some(Button::South),
                _ => {}
            }
        }
        Some(action.default_button())
    }

    /// Sets a custom button binding (or `None` to unbind) for `action`.
    pub fn set_binding(&mut self, action: NavAction, button: Option<Button>) {
        // When rebinding to a specific button, clear any duplicate assignment on another action so
        // two frontend actions never collide on the same button.
        if let Some(btn) = button {
            for other in NavAction::ALL {
                if other != action && self.binding(other) == Some(btn) {
                    self.bindings.insert(other, None);
                }
            }
        }
        self.bindings.insert(action, button);
    }

    /// Translates a raw frontend [`Button`] press according to custom bindings and behavior flags.
    /// Returns `None` when the button has been unbound or disabled for the current context.
    #[must_use]
    pub fn translate_button(&self, raw: Button, in_home_library: bool) -> Option<Button> {
        if matches!(raw, Button::Up | Button::Down | Button::Left | Button::Right) {
            return Some(raw);
        }
        for action in NavAction::ALL {
            if self.binding(action) == Some(raw) {
                if in_home_library
                    && !self.skip_letter_triggers
                    && matches!(action, NavAction::PrevLetter | NavAction::NextLetter)
                {
                    return None;
                }
                return Some(action.default_button());
            }
        }
        None
    }
}

/// Saved `emuserver` connection profile (allows swapping between local mode and multiple servers).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerProfile {
    /// Stable short identifier (e.g. `"srv-1"` or generated hex).
    pub id: String,
    /// Friendly label (e.g. `"Home NAS"`).
    pub name: String,
    /// Normalized server base URL (e.g. `"http://192.168.1.50:8080"`).
    pub url: String,
    /// Profile name reported by the server (e.g. `"Admin"` or `"Kids"`).
    pub profile: String,
    /// Scoped application key (`efk_<id>_<secret>`) or server key (`efr_...`).
    pub key: String,
}

impl ServerProfile {
    /// Formats for `settings.txt` (`id|name|url|profile|key`).
    pub fn text(&self) -> String {
        let clean = |s: &str| s.replace(['|', '\n', '\r'], " ").trim().to_owned();
        format!(
            "{}|{}|{}|{}|{}",
            clean(&self.id),
            clean(&self.name),
            clean(&self.url),
            clean(&self.profile),
            clean(&self.key),
        )
    }

    /// Its address, without the certificate that was accepted for it.
    pub fn address(&self) -> &str {
        self.url.split('#').next().unwrap_or_default()
    }

    /// Parses a `server = ...` line from `settings.txt`.
    pub fn parse(raw: &str) -> Option<Self> {
        let mut parts = raw.splitn(5, '|');
        let id = parts.next()?.trim().to_owned();
        let name = parts.next()?.trim().to_owned();
        let url = parts.next()?.trim().trim_end_matches('/').to_owned();
        let profile = parts.next().unwrap_or("").trim().to_owned();
        let key = parts.next().unwrap_or("").trim().to_owned();
        if id.is_empty() || url.is_empty() {
            return None;
        }
        Some(Self { id, name: if name.is_empty() { url.clone() } else { name }, url, profile, key })
    }
}

/// **The settings.**
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Root ROM folders scanned automatically by console subfolder name (ES-DE & No-Intro).
    pub rom_roots: Vec<Place>,
    /// Explicit per-system folders of games (overrides / legacy), in the order they were added.
    pub folders: Vec<Folder>,
    /// How games are shown when the app starts.
    pub view: Layout,
    /// Theme configuration (Dark/Light/Custom override, optional emulator theme, dynamic mode,
    /// and custom color palette).
    pub theme: ThemeSpec,
    /// Optional explicit UI language tag (`None` = follow OS/browser hint automatically).
    pub language: Option<String>,
    /// The order of regions for a game's usual version, by [`REGIONS`]' names.
    pub regions: Vec<String>,
    /// Fullscreen, on the desktop.
    pub fullscreen: bool,
    /// Force the touch-friendly mobile/handheld UI layout (useful on smaller touch computers and
    /// for developing/testing mobile layouts on desktop).
    pub mobile_mode: bool,
    /// Whether manual online metadata lookups are allowed.
    pub online: bool,
    /// Active online metadata provider for manual scrapes (`regvault` or `igdb`).
    pub provider: ProviderChoice,
    /// The provider of arcade games, whatever the other systems' is.
    pub arcade_provider: ProviderChoice,
    /// Which pictures stand for an arcade game.
    pub arcade_art: ArcadeArt,
    /// Fetch SteamGridDB widescreen Hero banners when a SteamGridDB API key is configured.
    pub sgdb_heroes: bool,
    /// Fetch SteamGridDB transparent game title Logos when a SteamGridDB API key is configured.
    pub sgdb_logos: bool,
    /// Fetch SteamGridDB uniform 2:3 Grid posters when a SteamGridDB API key is configured.
    pub sgdb_grids: bool,
    /// The folder of libretro cores, on the desktop.
    pub libretro: Option<PathBuf>,
    /// Controller port configurations (Player 1 to Player 4).
    pub ports: [PortConfig; 4],
    /// General frontend navigation bindings and menu input behavior.
    pub nav: NavConfig,
    /// Post-download per-emulator channel preference (`stable` or `nightly`).
    pub core_channels: HashMap<String, Channel>,
    /// Favorited game keys (`"<system_folder>:<canonical_name>"`) shown in the Favorites tab.
    pub favorites: Vec<String>,
    /// Curated game keys (`"<system_folder>:<canonical_name>"`) visible to Kids profiles.
    pub kids_games: Vec<String>,
    /// Whether Search filters only the active tab (`true`) or searches all systems (`false`, default).
    pub search_limit_to_tab: bool,
    /// Whether unidentified and unsupported ROMs are hidden from the library (`false`, default).
    pub hide_unidentified: bool,
    /// Library sort order (`0` = Title A-Z, `1` = Year, `2` = Compat, `3` = System / Subsystem).
    pub sort_mode: usize,
    /// When `true`, launching a multi-version title opens the Versions picker first (unless pinned).
    pub ask_version_on_launch: bool,
    /// Per-title pinned version filename (`favorite_key(sys, plain)` -> ROM filename) chosen via
    /// the "Always launch this version" checkbox in the Versions picker.
    pub pinned_versions: HashMap<String, String>,
    /// Saved `emuserver` connections (local mode is active when `active_server` is `None`).
    pub servers: Vec<ServerProfile>,
    /// ID of the active `ServerProfile` (`None` = Local Library mode).
    pub active_server: Option<String>,
    /// The microphone for a co-op room, by its id in the system; empty for the system's choice.
    pub room_mic: String,
    /// The camera for a co-op room, likewise.
    pub room_camera: String,
    /// The lines that this version does not know, kept as they are.
    other: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            rom_roots: Vec::new(),
            folders: Vec::new(),
            view: Layout::Showcase,
            theme: ThemeSpec::default(),
            language: None,
            regions: crate::groups::USUAL_REGIONS.iter().map(|&r| r.to_owned()).collect(),
            fullscreen: false,
            mobile_mode: false,
            online: true,
            provider: ProviderChoice::RegVault,
            arcade_provider: ProviderChoice::ArcadeDb,
            arcade_art: ArcadeArt::default(),
            sgdb_heroes: true,
            sgdb_logos: true,
            sgdb_grids: false,
            libretro: None,
            ports: [
                PortConfig::for_port(0),
                PortConfig::for_port(1),
                PortConfig::for_port(2),
                PortConfig::for_port(3),
            ],
            nav: NavConfig::default(),
            core_channels: HashMap::new(),
            favorites: Vec::new(),
            kids_games: Vec::new(),
            search_limit_to_tab: false,
            hide_unidentified: false,
            sort_mode: 0,
            ask_version_on_launch: false,
            pinned_versions: HashMap::new(),
            servers: Vec::new(),
            active_server: None,
            room_mic: String::new(),
            room_camera: String::new(),
            other: Vec::new(),
        }
    }
}

fn on_off(value: bool) -> &'static str {
    if value { "on" } else { "off" }
}

impl Settings {
    /// **Reads the settings** of a data folder: its [`FILE`], or else the folders of its
    /// [`OLD_FILE`]. What is missing or wrong is as it is by default.
    pub fn read(data: &Path) -> Self {
        match std::fs::read_to_string(data.join(FILE)) {
            Ok(text) => Self::parse(&text),
            Err(_) => {
                let old = std::fs::read_to_string(data.join(OLD_FILE)).unwrap_or_default();
                Self { folders: old_folders(&old), ..Self::default() }
            }
        }
    }

    /// The settings of a file's text.
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        for line in text.lines() {
            let known = line.split_once('=').is_some_and(|(name, value)| {
                let value = value.trim();
                match name.trim() {
                    "view" => match Layout::parse(value) {
                        Some(layout) => settings.view = layout,
                        None => return false,
                    },
                    "language" => {
                        if value.is_empty() || value.eq_ignore_ascii_case("auto") {
                            settings.language = None;
                        } else if let Some(loc) = crate::i18n::Locale::resolve(value) {
                            settings.language = Some(loc.code().to_owned());
                        } else {
                            return false;
                        }
                    }
                    k if settings.theme.read_line(k, value).is_some() => {
                        if settings.theme.read_line(k, value) == Some(false) {
                            return false;
                        }
                    }
                    "sgdb_heroes" => {
                        settings.sgdb_heroes = value != "off" && value != "false";
                    }
                    "sgdb_logos" => {
                        settings.sgdb_logos = value != "off" && value != "false";
                    }
                    "sgdb_grids" => {
                        settings.sgdb_grids = value == "on" || value == "true";
                    }
                    "arcade_provider" => match ProviderChoice::parse(value) {
                        Some(chosen) if ProviderChoice::ARCADE.contains(&chosen) => {
                            settings.arcade_provider = chosen;
                        }
                        _ => return false,
                    },
                    "arcade_banner" => match ArcadeBanner::parse(value) {
                        Some(banner) => settings.arcade_art.banner = banner,
                        None => return false,
                    },
                    "arcade_cover" => match ArcadeCover::parse(value) {
                        Some(cover) => settings.arcade_art.cover = cover,
                        None => return false,
                    },
                    "provider" => match ProviderChoice::parse(value) {
                        Some(ProviderChoice::ArcadeDb) => return false,
                        Some(provider) => settings.provider = provider,
                        None => return false,
                    },
                    "regions" => {
                        settings.regions = Vec::new();
                        for region in value.split(',').map(|r| r.trim().to_lowercase()) {
                            if REGIONS.contains(&region.as_str())
                                && !settings.regions.contains(&region)
                            {
                                settings.regions.push(region);
                            }
                        }
                    }
                    "fullscreen" => settings.fullscreen = value == "on",
                    "mobile_mode" => settings.mobile_mode = value == "on" || value == "true",
                    "search_limit_tab" => settings.search_limit_to_tab = value == "on",
                    "hide_unidentified" => settings.hide_unidentified = value == "on",
                    "sort" => match value.to_ascii_lowercase().as_str() {
                        "title" | "0" => settings.sort_mode = 0,
                        "year" | "1" => settings.sort_mode = 1,
                        "compat" | "2" => settings.sort_mode = 2,
                        "system" | "subsystem" | "3" => settings.sort_mode = 3,
                        _ => return false,
                    },
                    "ask_version_on_launch" => {
                        settings.ask_version_on_launch = value == "on" || value == "true";
                    }
                    "pinned_version" => {
                        let Some((key, file)) = value.split_once('|') else {
                            return false;
                        };
                        let (key, file) = (key.trim(), file.trim());
                        if key.is_empty() || file.is_empty() {
                            return false;
                        }
                        settings.pinned_versions.insert(key.to_owned(), file.to_owned());
                    }
                    "favorite" if !value.is_empty() => {
                        let key = value.to_owned();
                        if !settings.favorites.contains(&key) {
                            settings.favorites.push(key);
                        }
                    }
                    "kids_game" if !value.is_empty() => {
                        let key = value.to_owned();
                        if !settings.kids_games.contains(&key) {
                            settings.kids_games.push(key);
                        }
                    }
                    ONLINE => settings.online = value != "off",
                    "libretro" if !value.is_empty() => settings.libretro = Some(value.into()),
                    "port1" => settings.ports[0] = PortConfig::parse(value, 0),
                    "port2" => settings.ports[1] = PortConfig::parse(value, 1),
                    "port3" => settings.ports[2] = PortConfig::parse(value, 2),
                    "port4" => settings.ports[3] = PortConfig::parse(value, 3),
                    "nav_swap_confirm" => {
                        settings.nav.swap_confirm_cancel = value == "on" || value == "true";
                    }
                    "nav_letter_triggers" => {
                        settings.nav.skip_letter_triggers = value != "off" && value != "false";
                    }
                    "nav_wrap" => {
                        settings.nav.wrap_navigation = value != "off" && value != "false";
                    }
                    "nav_bind" => {
                        let Some((act_str, btn_str)) = value.split_once([' ', '\t']) else {
                            return false;
                        };
                        let Some(action) = NavAction::parse(act_str) else {
                            return false;
                        };
                        let btn_str = btn_str.trim();
                        if btn_str.eq_ignore_ascii_case("none")
                            || btn_str.eq_ignore_ascii_case("unbound")
                        {
                            settings.nav.bindings.insert(action, None);
                        } else if let Some(btn) = parse_nav_button(btn_str) {
                            settings.nav.bindings.insert(action, Some(btn));
                        } else {
                            return false;
                        }
                    }
                    "core_channel" => {
                        let Some((emu, chan)) = value.split_once([' ', '\t']) else {
                            return false;
                        };
                        let Some(channel) = Channel::parse(chan) else {
                            return false;
                        };
                        settings.core_channels.insert(emu.trim().to_owned(), channel);
                    }
                    "roms" if !value.is_empty() => {
                        let place = Place::parse(value);
                        if !settings.rom_roots.contains(&place) {
                            settings.rom_roots.push(place);
                        }
                    }
                    "active_server" => {
                        settings.active_server =
                            if value.is_empty() || value.eq_ignore_ascii_case("local") {
                                None
                            } else {
                                Some(value.to_owned())
                            };
                    }
                    "server" => {
                        if let Some(srv) = ServerProfile::parse(value) {
                            settings.servers.retain(|s| s.id != srv.id);
                            settings.servers.push(srv);
                        } else {
                            return false;
                        }
                    }
                    "room_mic" => settings.room_mic = value.to_owned(),
                    "room_camera" => settings.room_camera = value.to_owned(),
                    "folder" => {
                        let Some((system, place)) = value.split_once([' ', '\t']) else {
                            return false;
                        };
                        let folder =
                            Folder { system: system.to_owned(), place: Place::parse(place.trim()) };
                        if !settings.folders.contains(&folder) {
                            settings.folders.push(folder);
                        }
                    }
                    _ => return false,
                }
                true
            });
            let comment = line.trim().is_empty() || line.trim_start().starts_with('#');
            if !known && !comment {
                settings.other.push(line.to_owned());
            }
        }
        settings
    }

    /// The file's text.
    pub fn text(&self) -> String {
        let mut text = String::from(
            "# emuforge's front end. Its settings screen changes this file; \
             a line it does not know is kept.\n",
        );
        text.push_str(&format!("view = {}\n", self.view.key()));
        if let Some(lang) = &self.language {
            text.push_str(&format!("language = {lang}\n"));
        }
        text.push_str(&self.theme.lines());
        text.push_str(&format!("sgdb_heroes = {}\n", on_off(self.sgdb_heroes)));
        text.push_str(&format!("sgdb_logos = {}\n", on_off(self.sgdb_logos)));
        text.push_str(&format!("sgdb_grids = {}\n", on_off(self.sgdb_grids)));
        text.push_str(&format!("provider = {}\n", self.provider.name()));
        // Only once they were changed: a build without the arcade has no use for them.
        if self.arcade_provider != ProviderChoice::ArcadeDb {
            text.push_str(&format!("arcade_provider = {}\n", self.arcade_provider.name()));
        }
        if self.arcade_art != ArcadeArt::default() {
            text.push_str(&format!("arcade_banner = {}\n", self.arcade_art.banner.name()));
            text.push_str(&format!("arcade_cover = {}\n", self.arcade_art.cover.name()));
        }
        text.push_str(&format!("regions = {}\n", self.regions.join(", ")));
        text.push_str(&format!("fullscreen = {}\n", on_off(self.fullscreen)));
        text.push_str(&format!("mobile_mode = {}\n", on_off(self.mobile_mode)));
        text.push_str(&format!("search_limit_tab = {}\n", on_off(self.search_limit_to_tab)));
        text.push_str(&format!("hide_unidentified = {}\n", on_off(self.hide_unidentified)));
        let sort_name = match self.sort_mode {
            1 => "year",
            2 => "compat",
            3 => "system",
            _ => "title",
        };
        text.push_str(&format!("sort = {sort_name}\n"));
        text.push_str(&format!("ask_version_on_launch = {}\n", on_off(self.ask_version_on_launch)));
        let mut pins: Vec<(&String, &String)> = self.pinned_versions.iter().collect();
        pins.sort_by(|a, b| a.0.cmp(b.0));
        for (key, file) in pins {
            text.push_str(&format!("pinned_version = {key}|{file}\n"));
        }
        text.push_str(&format!("{ONLINE} = {}\n", on_off(self.online)));
        for fav in &self.favorites {
            text.push_str(&format!("favorite = {fav}\n"));
        }
        for kg in &self.kids_games {
            text.push_str(&format!("kids_game = {kg}\n"));
        }
        for (i, port) in self.ports.iter().enumerate() {
            text.push_str(&format!("port{} = {}\n", i + 1, port.text()));
        }
        if self.nav.swap_confirm_cancel {
            text.push_str("nav_swap_confirm = on\n");
        }
        if !self.nav.skip_letter_triggers {
            text.push_str("nav_letter_triggers = off\n");
        }
        if !self.nav.wrap_navigation {
            text.push_str("nav_wrap = off\n");
        }
        for action in NavAction::ALL {
            if let Some(&override_btn) = self.nav.bindings.get(&action) {
                let tok = override_btn.and_then(nav_button_key).unwrap_or("none");
                text.push_str(&format!("nav_bind = {} {tok}\n", action.key()));
            }
        }
        for root in &self.rom_roots {
            text.push_str(&format!("roms = {}\n", root.text()));
        }
        for folder in &self.folders {
            text.push_str(&format!("folder = {} {}\n", folder.system, folder.place.text()));
        }
        if let Some(folder) = &self.libretro {
            text.push_str(&format!("libretro = {}\n", folder.display()));
        }
        let mut channels: Vec<(&String, &Channel)> = self.core_channels.iter().collect();
        channels.sort_by(|a, b| a.0.cmp(b.0));
        for (emu, ch) in channels {
            text.push_str(&format!("core_channel = {emu} {}\n", ch.as_str()));
        }
        for srv in &self.servers {
            text.push_str(&format!("server = {}\n", srv.text()));
        }
        if let Some(active) = &self.active_server {
            text.push_str(&format!("active_server = {active}\n"));
        }
        for (key, id) in [("room_mic", &self.room_mic), ("room_camera", &self.room_camera)] {
            if !id.is_empty() {
                text.push_str(&format!("{key} = {id}\n"));
            }
        }
        for line in &self.other {
            text.push_str(line);
            text.push('\n');
        }
        text
    }

    /// **Keeps them** in the data folder, by writing a new file and putting it in the old one's
    /// place, so that a file is never half written.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn write(&self, data: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data)?;
        let new = data.join(format!("{FILE}.new"));
        std::fs::write(&new, self.text())?;
        std::fs::rename(new, data.join(FILE))
    }

    /// Converts all 4 port configurations to [`forge_app::standalone::PortTuning`].
    pub fn port_tunings(&self) -> [forge_app::standalone::PortTuning; 4] {
        [
            self.ports[0].to_tuning(0),
            self.ports[1].to_tuning(1),
            self.ports[2].to_tuning(2),
            self.ports[3].to_tuning(3),
        ]
    }

    /// Active SteamGridDB artwork fetch preferences.
    #[must_use]
    pub const fn sgdb_options(&self) -> crate::meta::SgdbOptions {
        crate::meta::SgdbOptions {
            heroes: self.sgdb_heroes,
            logos: self.sgdb_logos,
            grids: self.sgdb_grids,
        }
    }

    /// Preferred release channel for an emulator (defaults to `Stable`).
    pub fn channel_for(&self, emulator_id: &str) -> Channel {
        self.core_channels.get(emulator_id).copied().unwrap_or(Channel::Stable)
    }

    /// Adds a root ROM folder for automatic ES-DE/No-Intro subfolder discovery.
    pub fn add_rom_root(&mut self, place: Place) -> bool {
        if self.rom_roots.contains(&place) {
            return false;
        }
        self.rom_roots.push(place);
        true
    }

    /// Removes a root ROM folder, returning whether it existed.
    pub fn remove_rom_root(&mut self, place: &Place) -> bool {
        let before = self.rom_roots.len();
        self.rom_roots.retain(|p| p != place);
        self.rom_roots.len() != before
    }

    /// Adds a folder of a system's games, and says whether it was not there.
    pub fn add_folder(&mut self, system: &str, place: Place) -> bool {
        let folder = Folder { system: system.to_owned(), place };
        if self.folders.contains(&folder) {
            return false;
        }
        self.folders.push(folder);
        true
    }

    /// Removes a folder of a system's games, and says whether it was there.
    pub fn remove_folder(&mut self, system: &str, place: &Place) -> bool {
        let before = self.folders.len();
        self.folders.retain(|f| !(f.system == system && &f.place == place));
        self.folders.len() != before
    }

    /// A system's folders, by its folder's name.
    pub fn folders_of(&self, system: &str) -> Vec<&Place> {
        self.folders.iter().filter(|f| f.system == system).map(|f| &f.place).collect()
    }

    /// **How much a region is wanted** for a game's usual version: less is more. A region that
    /// was not put in order comes after those that were.
    pub fn region_rank(&self, region: &str) -> Option<usize> {
        self.regions.iter().position(|r| r == region)
    }

    /// Moves a region up (`-1`) or down (`1`) in the order; a region that was not in it is added
    /// at its end first.
    pub fn move_region(&mut self, region: &str, by: isize) {
        if !self.regions.iter().any(|r| r == region) {
            self.regions.push(region.to_owned());
        }
        let Some(at) = self.regions.iter().position(|r| r == region) else { return };
        let to = (at as isize + by).clamp(0, self.regions.len() as isize - 1) as usize;
        let region = self.regions.remove(at);
        self.regions.insert(to, region);
    }

    /// Every region, in the order that the player sees it: those that were put in order, then
    /// the others.
    pub fn all_regions(&self) -> Vec<String> {
        let mut all = self.regions.clone();
        let rest = REGIONS.iter().filter(|&&r| !self.regions.iter().any(|o| o == r));
        all.extend(rest.map(|&r| r.to_owned()));
        all
    }
}

/// The folders of `folders.txt`: a line for each, with the system's folder name, a tab or a
/// space, and the folder.
fn old_folders(text: &str) -> Vec<Folder> {
    let mut folders = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let Some((system, place)) = line.split_once(['\t', ' ']) else { continue };
        let folder = Folder { system: system.to_owned(), place: Place::parse(place.trim()) };
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// A region's name as a player reads it.
pub fn region_name(region: &str) -> String {
    match region {
        "usa" => "USA".into(),
        "uk" => "UK".into(),
        _ => {
            let mut name = region.to_owned();
            if let Some(first) = name.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            name
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_read_as_they_were_written_and_lines_that_are_not_known_are_kept() {
        let mut settings = Settings::default();
        assert!(settings.add_folder("md", Place::Path("/games/Mega Drive".into())));
        assert!(!settings.add_folder("md", Place::Path("/games/Mega Drive".into())));
        settings.add_folder("snes", Place::Tree("content://x/tree/primary%3AGames".into()));
        settings.view = Layout::Tiles;
        settings.online = false;
        settings.mobile_mode = true;
        settings.search_limit_to_tab = true;
        settings.hide_unidentified = true;
        settings.favorites.push("nes:metroid".into());
        settings.move_region("japan", -3);
        let mut text = settings.text();
        text.push_str("theme = dark\n");
        let again = Settings::parse(&text);
        assert_eq!(again.folders, settings.folders);
        assert_eq!(again.view, Layout::Tiles);
        assert!(!again.online);
        assert!(again.mobile_mode);
        assert!(again.search_limit_to_tab);
        assert!(again.hide_unidentified);
        assert_eq!(again.favorites, ["nes:metroid"]);
        assert_eq!(again.regions, ["japan", "world", "usa", "europe"]);
        assert!(again.text().contains("theme = dark\n"));
        assert_eq!(again.folders_of("snes").len(), 1);
    }

    #[test]
    fn the_old_folders_file_is_read_when_there_are_no_settings() {
        let home = tempfile::tempdir().expect("a folder");
        std::fs::write(home.path().join(OLD_FILE), "md /games/Mega Drive\n# no\nsnes\t/s\n")
            .expect("the old file");
        let mut settings = Settings::read(home.path());
        assert_eq!(settings.folders.len(), 2);
        assert_eq!(settings.folders[0].place, Place::Path("/games/Mega Drive".into()));
        assert!(settings.remove_folder("snes", &Place::Path("/s".into())));
        settings.write(home.path()).expect("written");
        // The settings win from now on, and the old file stays as it was.
        let again = Settings::read(home.path());
        assert_eq!(again.folders.len(), 1);
        assert!(home.path().join(OLD_FILE).exists());
    }

    #[test]
    fn regions_are_put_in_order_and_the_others_follow() {
        let mut settings = Settings::default();
        assert_eq!(settings.region_rank("usa"), Some(1));
        assert_eq!(settings.region_rank("korea"), None);
        settings.move_region("korea", -10);
        assert_eq!(settings.regions[0], "korea");
        let all = settings.all_regions();
        assert_eq!(all.len(), REGIONS.len());
        assert_eq!(region_name("usa"), "USA");
        assert_eq!(region_name("europe"), "Europe");
    }
}
