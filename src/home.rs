//! **The front end's home**: the player's games, by system, one entry for each game with its
//! versions in it, rendered across four built-in collection views (`List`, `Tiles`, `Showcase`,
//! and `Compact`), with manual per-title and per-system metadata scraping, a persistent REG-Vault
//! 1,000 calls/day usage bar, right-click context menus, a Manual Metadata Editor, and an
//! Interactive Re-Search picker.

#[cfg(not(target_family = "wasm"))]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use forge_app::clock::Instant;
use forge_app::shell::{
    Button, DisplayMetrics, Ended, Flow, Game, GameMenu, Point, View, WindowCommand,
};
use forge_app::standalone::Waker;

use crate::SYSTEMS;
use crate::cards;
use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::game_menu::InGame;
use crate::groups::{self, Group};
use crate::icons::ui;
use crate::library::{Entry, IdKind, Library};
use crate::live_rooms::{self, Rooms, RoomsHit};
use crate::meta::{self, ArtChoice, ArtSlot, How, Meta, ProviderChoice};
use crate::meta_ui::{
    self, ArtHit, ArtModal, ContextAction, ContextHit, ContextMenu, EDIT_FIELDS, EditHit,
    EditModal, IdentifyCandidate, IdentifyHit, IdentifyModal, ResearchHit, ResearchModal, ScanHit,
};
use crate::save_picker::{self, SaveAsk, SaveFlow, SaveHit, SavePicker};
use crate::theme::{DARK, Theme, ThemeSpec};

/// How long the bottom bar says something.
pub(crate) const SAID: Duration = Duration::from_secs(6);

/// How long a letter that was skipped to is shown.
const LETTER: Duration = Duration::from_millis(700);

/// A key of the keyboard on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Char(char),
    Space,
    Delete,
    Done,
}

/// The keyboard on the screen: rows of keys, each with how many units wide it is (13 a row).
pub(crate) fn keyboard() -> Vec<Vec<(Key, u32)>> {
    let row = |text: &str| text.chars().map(|c| (Key::Char(c), 1)).collect::<Vec<_>>();
    vec![
        row("ABCDEFGHIJKLM"),
        row("NOPQRSTUVWXYZ"),
        row("0123456789-'&"),
        vec![(Key::Space, 5), (Key::Delete, 4), (Key::Done, 4)],
    ]
}

/// How games are shown: four built-in collection layout presets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// A list, with rich details and quick actions beside it.
    List,
    /// Responsive box-art grid (tiles).
    Tiles,
    /// Hero showcase panel on top with a horizontal cover strip along the bottom.
    Showcase,
    /// Dense multi-column desktop table for large collections.
    Compact,
}

impl Layout {
    /// All layouts in cycling order.
    pub const ALL: [Self; 4] = [Self::List, Self::Tiles, Self::Showcase, Self::Compact];

    /// Identifier stored in `settings.txt`.
    pub fn key(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Tiles => "tiles",
            Self::Showcase => "showcase",
            Self::Compact => "compact",
        }
    }

    /// Display name.
    pub fn label(self) -> &'static str {
        match self {
            Self::List => "List & Details",
            Self::Tiles => "Box Art Grid",
            Self::Showcase => "Hero Showcase",
            Self::Compact => "Compact Table",
        }
    }

    /// Phosphor icon for this layout.
    pub fn icon(self) -> &'static str {
        match self {
            Self::List => ui::LIST,
            Self::Tiles => ui::GRID,
            Self::Showcase => ui::IMAGE,
            Self::Compact => ui::TABLE,
        }
    }

    /// Parses from `settings.txt`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "list" => Some(Self::List),
            "tiles" => Some(Self::Tiles),
            "showcase" => Some(Self::Showcase),
            "compact" => Some(Self::Compact),
            _ => None,
        }
    }

    /// Cycles to the next or previous layout.
    pub fn step(self, by: isize) -> Self {
        let at = Self::ALL.iter().position(|&l| l == self).unwrap_or(0) as isize;
        Self::ALL[(at + by).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// A game that was chosen to be played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Play {
    /// Its system, by its place in [`SYSTEMS`].
    pub system: usize,
    /// Its file.
    pub path: PathBuf,
    /// Its name.
    pub name: String,
}

/// How many games have their pictures read ahead at most.
const NEAR: usize = 48;

/// How a game should be launched when started from the Home screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LaunchMode {
    /// Local native / browser WASM core (falls back to solo stream if no browser core exists and
    /// server streaming is enabled).
    #[default]
    Local,
    /// Single-player server-side video stream.
    Stream,
    /// Multiplayer co-op server-side stream room (rendered and focusable; non-op stub until rooms
    /// land).
    MultiStream,
}

impl LaunchMode {
    /// Canonical lowercase wire string for WASM / JS launch payloads.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Stream => "stream",
            Self::MultiStream => "multi",
        }
    }
}

/// Which focus zone currently holds gamepad / keyboard navigation on the Home screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FocusZone {
    /// Navigating the game list or grid.
    #[default]
    Games,
    /// Navigating the top-right toolbar buttons: Search (0), Layout (1), Settings (2), Fullscreen (3).
    TopBar(usize),
    /// The light over the top bar that says there are live rooms ([`crate::live_rooms`]).
    Live,
    /// Navigating the Game Info / Details buttons: Play (0), Scrape (1), Re-search (2), Edit (3).
    /// FORGE-01 uses its own order, see [`Home::forge_detail_hit`].
    Details(usize),
    /// Streaming launch buttons beside Play when connected to a streaming-capable server:
    /// `1` = Solo Stream (`DetailStream`), `2` = Co-op Multiplayer Stream (`DetailMultiStream`).
    Launch(usize),
    /// FORGE-01 library filter strip: stage chips All (0), Playable (1), In-Game+ (2),
    /// Unscraped (3), and the Sort chip (4).
    Filter(usize),
    /// FORGE-01 per-row actions on the chosen game row: Favorite star (0) and More `...` (1).
    Row(usize),
    /// Collapsible left sidebar / Atelier Rail navigation (used by FOLIO and future sidebar shells).
    Sidebar(usize),
}

/// FORGE-01 library stage filters shown as chips above the game list.
pub(crate) const FORGE_FILTERS: [&str; 4] = ["ALL", "PLAYABLE", "IN-GAME+", "UNSCRAPED"];
/// FORGE-01 library sort orders cycled by the Sort chip.
pub(crate) const FORGE_SORTS: [&str; 4] = ["TITLE A-Z", "YEAR", "COMPAT", "SYSTEM"];

/// What the FORGE-01 shell drew this frame, so gamepad navigation follows the real geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ForgeNav {
    /// Highest focusable [`FocusZone::Details`] index drawn (0 when there is no action strip).
    pub details_max: usize,
    /// Whether the action strip sits below the games (compact dock or docked mobile bay).
    pub details_below: bool,
    /// Whether the action strip is laid out as PLAY on its own row above the other actions.
    pub details_two_rows: bool,
    /// Whether the filter strip was drawn.
    pub filters: bool,
    /// Whether per-row Favorite / More buttons were drawn on game rows.
    pub row_actions: bool,
    /// Whether the game collection is a horizontal shelf (Hero view).
    pub shelf: bool,
    /// Rows of header controls (2 on a portrait phone, where search has its own row).
    pub header_rows: usize,
    /// Where the chosen game's `...` button is, for opening its actions menu from the pad.
    pub more_at: (i32, i32),
}

/// What the DECK shell drew this frame, so gamepad navigation follows the real geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeckNav {
    /// Whether a Hero CTA / Slim Inspector details bar was drawn above the games.
    pub has_details: bool,
    /// Highest focusable [`FocusZone::Details`] index drawn (`0..=3`).
    pub details_max: usize,
    /// Whether the Details CTAs are stacked in 2 rows (portrait mobile: `0/1` over `2/3`).
    pub details_two_rows: bool,
    /// Whether the Details bar is the Big Grid slim inspector (`0=Play, 1=Fav, 2=Actions`).
    pub is_slim_grid: bool,
}

/// What the FOLIO shell drew this frame, so gamepad navigation follows the real geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FolioNav {
    /// Whether the left Atelier Rail was drawn this frame.
    pub has_rail: bool,
    /// Whether the masthead collapse/expand button was drawn at the top of the rail.
    pub rail_has_toggle: bool,
    /// Number of collection/system tabs currently visible in the rail.
    pub rail_tabs: usize,
    /// Whether the Spotlight/Hero/Dossier/Table action strip was drawn.
    pub has_details: bool,
    /// Whether the Details action strip sits ABOVE the games (Gallery, Hero, Table).
    pub details_above: bool,
    /// Whether the Details panel sits to the RIGHT of the games (Index & Dossier).
    pub details_right: bool,
    /// Highest focusable [`FocusZone::Details`] index drawn (`0..=3`: Play, Fav, Versions, More).
    pub details_max: usize,
    /// Whether the 4-tab inline View Switcher pill was drawn in the TopBar.
    pub has_view_tabs: bool,
    /// Number of TopBar controls drawn (`5` with 4-tab switcher + Menu, or `2` compact).
    pub topbar_count: usize,
    /// Whether the games area is a single horizontal strip (Hero filmstrip).
    pub horizontal_strip: bool,
    /// Whether the bottom mobile dock was drawn (portrait phone).
    pub has_mobile_dock: bool,
}

impl FolioNav {
    /// Total focusable vertical items inside the left Atelier Rail.
    pub(crate) const fn rail_total(self) -> usize {
        (if self.rail_has_toggle { 1 } else { 0 }) + self.rail_tabs + 2
    }

    /// Sidebar focus index for collection/system tab `tab_idx`.
    pub(crate) const fn rail_tab_slot(self, tab_idx: usize) -> usize {
        (if self.rail_has_toggle { 1 } else { 0 }) + tab_idx
    }

    /// Sidebar focus index for Search Archive.
    pub(crate) const fn rail_search_slot(self) -> usize {
        (if self.rail_has_toggle { 1 } else { 0 }) + self.rail_tabs
    }

    /// Sidebar focus index for Settings.
    pub(crate) const fn rail_settings_slot(self) -> usize {
        self.rail_search_slot() + 1
    }
}

/// What the KART shell drew this frame, so gamepad navigation follows the real geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct KartNav {
    /// Whether the inline 4-tab view switcher (`RACK | MARQUEE | SPINES | CATALOG`) was drawn.
    pub has_view_tabs: bool,
    /// Number of focusable TopBar controls drawn (`7` wide, `4` compact, `2` mobile).
    pub topbar_count: usize,
    /// Whether a Details / PVM / Marquee / Launch dock action strip was drawn.
    pub has_details: bool,
    /// Whether Details controls sit ABOVE the games (Marquee Lightbox, Catalog Dock).
    pub details_above: bool,
    /// Whether Details controls sit to the RIGHT of the games (Rack PVM Bay, Spines PVM Bay).
    pub details_right: bool,
    /// Whether Details controls sit BELOW the games (Portrait Mobile Launch Dock).
    pub details_below: bool,
    /// Highest focusable [`FocusZone::Details`] index drawn (`0..=5`).
    pub details_max: usize,
    /// Whether the PVM Bay has two rows of controls (`0..=2` above `3..=5`).
    pub details_two_rows: bool,
    /// Whether the Console Switch Deck (horizontal) or Console Rail (vertical) was drawn.
    pub has_deck: bool,
    /// Whether the Console Switch Deck is a vertical left rail (mobile landscape).
    pub deck_vertical: bool,
    /// Number of console switches currently visible in the deck/rail.
    pub deck_tabs: usize,
    /// Whether the games area is a horizontal cartridge caddy strip (Marquee view).
    pub horizontal_strip: bool,
    /// Whether the portrait mobile 4-tab bottom dock was drawn (console deck sits above games).
    pub has_mobile_dock: bool,
}

/// The library as a room's games menu shows it ([`Home::open_picker`]).
pub(crate) struct Picker {
    /// The games the server has, by their ids: only those are shown, and can be chosen.
    ids: std::collections::HashSet<String>,
    /// The game chosen, by its id on the server, for the room to change to.
    picked: Option<String>,
}

/// What can be pointed at on the home screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    /// The list of saves.
    Saves(SaveHit),
    /// The light of the live rooms, and their screen.
    Rooms(RoomsHit),
    TitleBarDrag,
    WinMinimize,
    WinMaximize,
    WinClose,
    Tab(usize),
    TabStep(isize),
    Game(usize),
    GamePlay(usize),
    CarouselStep(isize),
    Versions,
    Version(usize),
    VersionPinToggle,
    Key(usize, u32),
    Search,
    SearchClose,
    SearchLimitToggle,
    ViewCycle,
    SetLayout(Layout),
    StartMenu,
    DetailActions,
    FullscreenToggle,
    Settings,
    DetailPlay,
    DetailStream,
    DetailMultiStream,
    DetailFavorite,
    DetailScrape,
    DetailResearch,
    DetailEdit,
    EmptyAddFolder,
    /// Pairs with a server.
    EmptyPair,
    /// Opens the settings of servers and of the own library.
    SwitchSource,
    /// Stops what is coming from the server.
    CancelTransfer,
    /// Asks the server again.
    RetrySource,
    StartItem(usize),
    StartOutside,
    InfoAction(usize),
    InfoPanel,
    InfoOutside,
    Scan(ScanHit),
    Context(ContextHit),
    Edit(EditHit),
    Research(ResearchHit),
    Identify(IdentifyHit),
    Art(ArtHit),
    QuitOutside,
    QuitPanel,
    QuitConfirm(bool),
    MobileLibraryTab,
    MobileSystemsSheet,
    MobileSystemsClose,
    MobileSystemPick(usize),
    Outside,
    /// FORGE-01 favorite star on a game row.
    RowFavorite(usize),
    /// FORGE-01 `...` game actions button on a game row.
    RowMore(usize),
    /// FORGE-01 stage filter chip.
    StageFilter(usize),
    /// FORGE-01 sort chip (cycles the sort order).
    SortCycle,
    /// FORGE-01 table column header sort (0 = title, 1 = year, 2 = compat).
    SortBy(usize),
    /// FORGE-01 command palette: jump to a matching game.
    PaletteJump(usize),
    /// FORGE-01 command palette quick command.
    PaletteCmd(usize),
    /// FORGE-01 hardware prompt bar shortcut (same action as its gamepad button).
    Hint(usize),
    /// Collapsible sidebar / Atelier Rail toggle button (universal across sidebar shells).
    ToggleSidebar,
    /// Kids Mode passkey modal: focus input field.
    KidsPasskeyInput,
    /// Kids Mode passkey modal: submit passkey.
    KidsPasskeySubmit,
    /// Kids Mode passkey modal: cancel / dismiss modal.
    KidsPasskeyCancel,
    /// Kids Mode passkey modal: backdrop outside card.
    KidsPasskeyOutside,
}

/// FORGE-01 command palette quick commands: label and tag.
pub(crate) const FORGE_COMMANDS: [(&str, &str); 5] = [
    ("Scrape Current Game", "ACTION"),
    ("Scrape All Missing Metadata", "BATCH"),
    ("Rescan ROM Folders", "LIBRARY"),
    ("Cycle Library View (Split / Hero / Wall / Table)", "VIEW"),
    ("Open Settings (8 Modules)", "CONFIG"),
];

/// FORGE-01 hardware prompt bar entries: key cap and action label.
pub(crate) const FORGE_HINTS: [(&str, &str); 6] = [
    ("A", "PLAY"),
    ("X", "VERSIONS"),
    ("Y", "COMMANDS"),
    ("START", "QUICK MENU"),
    ("SEL", "DETAILS"),
    ("LB/RB", "SYSTEM"),
];

/// Action items shown in the controller-first Home Start menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartAction {
    EditTitle,
    ChangeArtwork,
    ToggleKidsGame,
    KidsMode,
    ScrapeCurrent,
    ScrapeAll,
    AddRomFolder,
    Rescan,
    SwitchView,
    SortOrder,
    Search,
    LiveRooms,
    Settings,
    Fullscreen,
    Quit,
}

/// What a tab at the top of the home screen filters by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabKind {
    Favorites,
    All,
    System(usize),
}

/// Compact badge code for unselected system pills when no core icon PNG is loaded yet.
pub(crate) fn short_system_code(folder: &str) -> &'static str {
    match folder {
        "nes" => "NES",
        "snes" => "SNES",
        "md" => "MD",
        "n64" => "N64",
        "sms" => "SMS",
        "sg1000" => "SG",
        "gb" => "GB",
        "gba" => "GBA",
        "nds" => "DS",
        "xbox" => "XBOX",
        "psx" => "PS1",
        "ps2" => "PS2",
        "dc" => "DC",
        "gc" => "GC",
        "pcengine" => "PCE",
        "neogeo" => "NG",
        "ngp" => "NGP",
        "lynx" => "LYNX",
        "wonderswan" => "WS",
        "colecovision" => "CV",
        "atari2600" => "2600",
        "intellivision" => "INTV",
        "odyssey2" => "O2",
        "vectrex" => "VEX",
        "arcade" => "ARC",
        "nx2" => "NS2",
        _ => "SYS",
    }
}

/// Stable canonical key for persisting a favorited game across rescans and storage providers.
pub fn favorite_key(system: usize, group_name: &str) -> String {
    format!("{}:{}", SYSTEMS[system].folder, group_name.trim().to_ascii_lowercase())
}

/// Action buttons inside the Select Game Info overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InfoBtn {
    Play,
    Identify,
    Artwork,
    Edit,
    CopyTitle,
    CopyDescription,
    CopyInfo,
    Favorite,
    Kids,
    Scrape,
    Research,
    Versions,
    Close,
}

/// What action the Kids Mode passkey modal unlocks upon successful verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KidsPasskeyIntent {
    /// Leave Kids Mode and return to the full library.
    ExitKidsMode,
    /// Open Settings while Kids Mode is active.
    OpenSettings,
}

/// Pending "Add to Kids" / "Remove from Kids" catalog toggle requested from the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KidsGameToggle {
    /// Canonical game key (`"<system_folder>:<lowercase_plain_title>"`).
    pub key: String,
    /// Optional server game ID.
    pub game_id: Option<String>,
    /// System folder ID.
    pub system: String,
    /// Human-readable display title.
    pub title: String,
    /// `true` to add, `false` to remove.
    pub add: bool,
}

/// Passkey unlock modal displayed when exiting Kids Mode or opening Settings in Kids Mode.
#[derive(Clone, Debug)]
pub struct KidsPasskeyModal {
    /// Entered passkey text.
    pub input: String,
    /// What action to execute once verified.
    pub intent: KidsPasskeyIntent,
    /// Focused bottom button (`0=Cancel`, `1=Unlock`).
    pub button: usize,
    /// Whether the input field itself is focused (`false` = buttons focused).
    pub typing: bool,
    /// Whether server passkey verification is currently in flight.
    pub busy: bool,
    /// Inline error text after an invalid passkey.
    pub error: Option<String>,
    /// Monotonic timestamp when verification started.
    pub started_at: Option<Instant>,
}

impl KidsPasskeyModal {
    /// Opens a fresh passkey prompt for `intent`.
    #[must_use]
    pub fn new(intent: KidsPasskeyIntent) -> Self {
        Self {
            input: String::new(),
            intent,
            button: 1,
            typing: true,
            busy: false,
            error: None,
            started_at: None,
        }
    }
}

/// A search, while it is open, and what it found after.
#[derive(Default)]
pub(crate) struct Search {
    pub(crate) query: String,
    pub(crate) open: bool,
    pub(crate) keys: Option<(usize, u32)>,
}

/// The pictures that the home screen shows.
pub(crate) struct Logos {
    pub(crate) icon: Option<Image>,
    pub(crate) name: Option<Image>,
    pub(crate) systems: Vec<Option<Image>>,
}

/// Cached derived tab counts and filtered/sorted visible group indices so rendering and input
/// stay O(1) across 50,000+ game libraries instead of rescanning every frame.
#[derive(Default)]
struct LibraryCache {
    tabs_gen: (u64, u64, u64, u64, bool),
    tabs_hide_unidentified: bool,
    tabs_valid: bool,
    tabs: Vec<TabKind>,
    system_counts: Vec<usize>,
    all_count: usize,
    favorite_count: usize,
    vis_valid: bool,
    vis_groups_gen: u64,
    vis_favorites_gen: u64,
    vis_meta_gen: u64,
    vis_permissions_gen: u64,
    vis_kids_gen: u64,
    vis_kids_mode: bool,
    vis_tab: usize,
    vis_query: String,
    vis_limit_to_tab: bool,
    vis_hide_unidentified: bool,
    vis_stage_filter: usize,
    vis_sort_mode: usize,
    /// Whether the list was made for the room's games menu.
    vis_picker: bool,
    visible: std::sync::Arc<[usize]>,
    visible_gen: u64,
    telemetry_gen: (u64, u64),
    telemetry_valid: bool,
    scraped_count: usize,
    playable_count: usize,
}

/// What is coming from a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    /// What it is.
    pub title: String,
    /// How many bytes are there.
    pub there: u64,
    /// How many there will be, or 0 when that is not known.
    pub size: u64,
    /// Whether it is played when it is there: then the button that goes back stops it.
    pub to_play: bool,
}

/// A question with two answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// The question.
    pub title: String,
    /// What there is to know for it.
    pub detail: String,
    /// The answer that does it.
    pub yes: &'static str,
}

/// A server whose library is to be shown, and which did not answer yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwaitedSource {
    /// Its name.
    pub name: String,
    /// Why not, once that is known. It is asked again all the same.
    pub why: Option<String>,
    /// When the current connection attempt started (drives the loading spinner).
    pub started: Option<Instant>,
}

/// The home screen.
pub struct Home {
    /// The library.
    pub library: Library,
    /// Its games, each with its versions.
    pub(crate) groups: Vec<Group>,
    pub(crate) text: Text,
    pub(crate) logos: Logos,
    theme_spec: ThemeSpec,
    /// **The room's games menu** ([`Home::open_picker`]): the library as its landing shows it,
    /// within the menu over a game that plays from the server, for the host to change the game.
    picker: Option<Picker>,
    /// The library as the room's games menu drew it last, and its size.
    #[cfg(not(target_family = "wasm"))]
    picker_pixels: (Vec<u8>, (u32, u32)),
    /// The last click in the games menu, for a double click.
    #[cfg(not(target_family = "wasm"))]
    picker_click: Option<(Instant, (f32, f32))>,
    /// Whether the window's GPU draws the library in the games menu, as a layer of its own.
    #[cfg(not(target_family = "wasm"))]
    picker_gpu: bool,
    /// Whether the library in the games menu moved since it was drawn.
    #[cfg(not(target_family = "wasm"))]
    picker_moved: bool,
    /// The theme of the room this person is a guest in, which stands for their own while they are
    /// in it, and is never kept.
    room_theme: Option<ThemeSpec>,
    pub(crate) theme: Theme,
    pub(crate) provider: ProviderChoice,
    /// The provider of arcade games.
    arcade_provider: ProviderChoice,
    arcade_art: meta::ArcadeArt,
    /// The system that was scanned last, or all of them.
    last_scan: Option<usize>,
    pub(crate) tab: usize,
    pub(crate) tabs_moved: f32,
    pub(crate) layout: Layout,
    pub(crate) chosen: usize,
    pub(crate) top: f32,
    changed: bool,
    pub(crate) hits: Vec<(Rect, Hit)>,
    hover_rect: Option<Rect>,
    pub(crate) seen: (usize, usize),
    pub(crate) search: Search,
    pub(crate) versions: Option<usize>,
    /// Whether the "Always launch this version" checkbox in the Versions picker is checked.
    pub(crate) versions_pin_checked: bool,
    /// Whether gamepad focus inside the Versions picker is currently on the checkbox row.
    pub(crate) versions_focus_checkbox: bool,
    /// Launch mode remembered when the Versions picker was opened by a launch attempt.
    versions_launch_mode: LaunchMode,
    /// When `true`, launching a multi-version title opens the Versions picker first unless pinned.
    pub ask_version_on_launch: bool,
    /// When `true`, stepping past the first or last system tab wraps around.
    pub wrap_navigation: bool,
    /// Per-title pinned version filename (`favorite_key(sys, plain)` -> ROM filename).
    pub pinned_versions: std::collections::HashMap<String, String>,
    pinned_versions_changed: bool,
    pub(crate) start_menu: Option<usize>,
    /// Controller / Start-menu quit confirmation nag (`false` = Cancel, `true` = Exit).
    pub(crate) quit_confirm: Option<bool>,
    pub(crate) info_overlay: Option<usize>,
    pub(crate) context: Option<ContextMenu>,
    pub(crate) edit_modal: Option<EditModal>,
    pub(crate) research_modal: Option<ResearchModal>,
    pub(crate) identify_modal: Option<IdentifyModal>,
    pub(crate) art_modal: Option<ArtModal>,
    wants_art_file: bool,
    pub(crate) save_picker: Option<SavePicker>,
    /// The live rooms of the servers that this device knows.
    pub rooms: Rooms,
    /// What the list of saves asks of the server, for the host.
    pub(crate) save_asks: Vec<SaveAsk>,
    /// A server's game that was started and is not on this computer, for the host to get.
    pub(crate) wants_game: Option<PathBuf>,
    /// A game that the player chose to play on the server, for the app to open there.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) wants_stream: Option<crate::stream_play::Ask>,
    /// The game that plays from the server now.
    #[cfg(not(target_family = "wasm"))]
    streaming: Option<std::sync::Arc<crate::stream_play::Playing>>,
    /// The co-op bar over the game that plays from the server.
    #[cfg(not(target_family = "wasm"))]
    stream_bar: Option<crate::stream_play::NativeBar>,
    /// The microphone and the camera that were chosen for a room, as the settings have them.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) room_devices: (String, String),
    /// The file here of the server's game that is started now.
    #[cfg(not(target_family = "wasm"))]
    game_here: Option<PathBuf>,
    waker: Waker,
    /// What the bottom bar says for a while, such as why a game did not start.
    pub said: Option<(String, Instant)>,
    /// A game that is being played: nothing else is done in the meantime.
    pub playing: Option<String>,
    game: Option<Game>,
    in_game: InGame,
    /// Pending browser launch request populated when Play/Stream is pressed on WebAssembly.
    #[cfg(target_family = "wasm")]
    pub pending_launch: Option<(usize, String, String, String, LaunchMode)>,
    /// Whether the connected `emuserver` supports server-side game streaming (renders the Stream
    /// and Co-op launch buttons across all UI themes).
    pub server_streaming: bool,
    /// Native emulator IDs the connected server can stream (empty = all systems streamable when
    /// `server_streaming` is true).
    pub server_stream_cores: std::collections::HashSet<String>,
    /// The discs of the server's game that is started next ([`Home::play_fetched`]).
    #[cfg(not(target_family = "wasm"))]
    discs_here: Vec<crate::game_menu::DiscChoice>,
    /// Whether each game gets a socket that programs control it through (`--control`).
    pub control: bool,
    play: Option<Play>,
    pub(crate) data: Option<PathBuf>,
    empty: Vec<String>,
    pub(crate) touch: bool,
    /// User-enabled Mobile Mode override (from Settings -> Appearance).
    pub mobile_mode: bool,
    /// Whether text is typed on the system's own keyboard on the screen, which the app opens
    /// ([`Home::keyboard`]), in place of this one's for a finger.
    pub system_keyboard: bool,
    /// How often a finger asked for the keyboard.
    asked_keyboard: u32,
    regions: Vec<String>,
    /// Whether the player asked for the settings, until the app takes it.
    pub wants_settings: bool,
    /// Whether the player asked to jump straight to Metadata settings (e.g. Link IGDB).
    pub wants_meta_settings: bool,
    /// Whether the player clicked Add ROM Folder on the landing page or Start menu.
    pub wants_add_rom_folder: bool,
    /// Whether to pair with a server.
    pub wants_pair: bool,
    /// The server that is not there yet.
    pub source: Option<AwaitedSource>,
    /// Whether to choose another server, or the own library.
    pub wants_source: bool,
    /// Whether to ask the server again.
    pub wants_retry: bool,
    /// What is coming from the server, as it is shown.
    pub transfer: Option<Transfer>,
    /// The letter that was skipped to, and when.
    letter: Option<(char, Instant)>,
    /// Whether a game comes to the own library.
    pub downloading: bool,
    /// Whether to stop what is coming.
    pub wants_cancel: bool,
    /// The server's game to download to the own library.
    pub wants_download: Option<PathBuf>,
    /// What the player is asked, in place of whether to quit.
    question: Option<Question>,
    /// What they said.
    pub answered: Option<bool>,
    /// Whether the player requested an immediate ROM library rescan from the Start menu.
    pub wants_rescan: bool,
    /// Whether the player toggled fullscreen from the top bar or Start menu.
    pub wants_fullscreen: bool,
    /// Text queued for host-managed clipboard copy (e.g. browser/WASM or fallback).
    pub(crate) pending_clipboard: Option<String>,
    /// Most recent game text copied to the clipboard (useful for tests and diagnostics).
    pub last_copied: Option<String>,
    /// FORGE-01 stage filter (index into [`FORGE_FILTERS`]); 0 shows everything.
    pub(crate) stage_filter: usize,
    /// FORGE-01 sort order (index into [`FORGE_SORTS`]); 0 keeps the library's title order.
    pub(crate) sort_mode: usize,
    /// What the FORGE-01 shell drew last frame, for geometry-true gamepad navigation.
    pub(crate) forge_nav: ForgeNav,
    /// What the DECK shell drew last frame, for geometry-true gamepad navigation.
    pub(crate) deck_nav: DeckNav,
    /// What the FOLIO shell drew last frame, for geometry-true gamepad navigation.
    pub(crate) folio_nav: FolioNav,
    /// What the KART shell drew last frame, for geometry-true gamepad navigation.
    pub(crate) kart_nav: KartNav,
    /// Whether a shell's collapsible left sidebar (e.g. FOLIO Atelier Rail) is collapsed.
    pub(crate) sidebar_collapsed: bool,
    /// Whether the window is currently fullscreen (for the top-bar icon and CSD chrome).
    pub is_fullscreen: bool,
    /// Whether the window is currently maximized (for the CSD maximize/restore glyph).
    pub is_maximized: bool,
    /// Pending client-side window command requested by clicking CSD chrome or dragging the top bar.
    pub window_cmd: Option<WindowCommand>,
    /// Active controller / keyboard focus zone (`Games`, `TopBar`, or `Details`).
    pub(crate) focus: FocusZone,
    /// What providers know of the games, and their pictures, once it is opened.
    pub meta: Option<Meta>,
    /// Live 4-port controller tuning passed to `Game::with_ports`.
    pub ports: [forge_app::standalone::PortTuning; 4],
    /// Frontend data directory (used by in-game pause menu for pending reports and controls).
    pub frontend_data: PathBuf,
    /// Latest Chromium-style dynamic core auto-update phase.
    pub core_phase: crate::cores::UpdatePhase,
    /// Number of saved compatibility/bug reports waiting to be filed on GitHub.
    pub pending_reports: usize,
    /// Whether hardware GPU acceleration is active for UI rendering (`false` gates complex
    /// animations and heavy full-screen effects for software / GPU-less fallback).
    pub gpu_accelerated: bool,
    /// GPU-only UI animation state (mini-zooms, smooth carousel glides, Hero crossfades, pop-ins).
    /// Automatically snapped to resting state with zero timer wakeups on CPU fallback.
    pub(crate) anim: crate::anim::HomeAnim,
    /// Host display scale, safe-area insets, and primary touch mode.
    pub display: DisplayMetrics,
    /// Bounds of the mobile horizontal system-chip strip for swipe scrolling.
    pub(crate) mobile_tab_strip: Rect,
    /// Maximum horizontal scroll offset for the mobile system-chip strip.
    pub(crate) tabs_max_scroll: f32,
    /// Maximum row scroll offset for mobile games grid/list (for bottom-edge overscroll).
    pub(crate) games_max_top: f32,
    /// Rubber-band overscroll state for the mobile games grid/list.
    pub(crate) games_over: crate::mobile::Overscroll,
    /// Rubber-band overscroll state for the mobile system tab strip/rail.
    pub(crate) tabs_over: crate::mobile::Overscroll,
    /// Rubber-band overscroll & kinetic fling state for the mobile detail sheet body.
    detail_over: crate::mobile::Overscroll,
    /// Rubber-band overscroll & kinetic fling state for the mobile systems sheet modal.
    pub(crate) systems_sheet_over: crate::mobile::Overscroll,
    /// Last mobile UI unit scale `u` (for scaling rubber-band pull cap).
    pub(crate) last_u: f32,
    /// Whether the mobile system strip should auto-scroll to bring the selected tab into view.
    pub(crate) tabs_follow: bool,
    /// Physical pixels per scroll row/tile step for 1:1 finger drag scrolling.
    pub(crate) scroll_step_px: f32,
    /// Favorited game keys (`"<system_folder>:<canonical_name>"`).
    favorites: Vec<String>,
    /// O(1) zero-allocation favorites lookup indexed by `system_folder -> plain_name`.
    favorites_index: std::collections::HashMap<String, std::collections::HashSet<String>>,
    /// Generation counters for automatic cache validation.
    groups_gen: u64,
    favorites_gen: u64,
    meta_gen: u64,
    permissions_gen: u64,
    kids_gen: u64,
    /// Active access-control permissions (server key/session or unrestricted local default).
    pub permissions: crate::access::KeyPermissions,
    /// Whether Kids Mode filtering and passkey gating are currently active.
    pub kids_mode: bool,
    /// Whether Kids Mode is locked on by a scoped server `kids` key/session.
    pub kids_enforced: bool,
    /// Whether a Kids Mode passkey is configured (server or local).
    pub kids_passkey_configured: bool,
    /// Canonical game keys in the Kids Mode catalog.
    kids_games: Vec<String>,
    /// O(1) zero-allocation Kids catalog lookup by `system_folder -> plain_name`.
    kids_index: std::collections::HashMap<String, std::collections::HashSet<String>>,
    /// O(1) lookup for raw server game IDs or identity IDs in the Kids catalog.
    kids_ids: std::collections::HashSet<String>,
    /// Active Kids Mode passkey unlock modal.
    pub kids_passkey_modal: Option<KidsPasskeyModal>,
    /// Pending "Add to Kids" / "Remove from Kids" request for `Front` to sync.
    pub wants_kids_toggle: Option<KidsGameToggle>,
    /// Pending passkey verification `(passkey, intent)` for `Front` to verify.
    pub wants_kids_passkey: Option<(String, KidsPasskeyIntent)>,
    /// Pending local/admin Kids Mode toggle (`Some(true)` = enter, `Some(false)` = exit).
    pub wants_kids_mode_change: Option<bool>,
    /// Whether `KioskTier::SingleGame` with `auto_launch` has already triggered once.
    pub kiosk_auto_launched: bool,
    /// Cached tabs, per-system counts, and filtered/sorted visible game list.
    lib_cache: std::cell::RefCell<LibraryCache>,
    /// The games near those that are shown, by their systems and ids: their pictures are read ahead,
    /// and those beside the chosen one with their banners.
    near: Vec<(usize, String, bool)>,
    /// Last viewport key passed to `want_seen()` so unchanged frames skip rebuilding `meta::Game`s.
    last_want_seen: Option<(u64, u64, usize, usize, usize, i32)>,
    /// Dirty flag read by `Front` to persist updated favorites to `settings.txt`.
    favorites_changed: bool,
    /// Whether initial tab selection has already landed on Favorites when present.
    landed_favorites: bool,
    /// Whether Search filters only the active tab (`true`) or searches all systems (`false`).
    pub search_limit_to_tab: bool,
    /// Whether unidentified and unsupported ROMs are hidden from the library (`false`, default).
    pub hide_unidentified: bool,
    /// Vertical scroll offset inside the mobile game detail sheet's description/facts body.
    detail_scroll: f32,
    /// Maximum vertical scroll offset inside the mobile game detail sheet.
    detail_max_scroll: f32,
    /// Whether DECK Mobile's 2-column Systems touch sheet modal is open.
    pub(crate) systems_sheet: bool,
    /// Vertical scroll offset inside DECK Mobile's Systems sheet.
    pub(crate) systems_sheet_scroll: f32,
    /// Maximum vertical scroll offset inside DECK Mobile's Systems sheet.
    pub(crate) systems_sheet_max: f32,
    /// Bounds of DECK Mobile's horizontal carousel / hero strip for touch horizontal swiping.
    pub(crate) mobile_carousel_rect: Rect,
}

impl Home {
    /// Replaces the displayed library entries with remote server entries and refreshes cached views.
    pub fn set_remote_entries(&mut self, mut games: Vec<Entry>) {
        // What was played since the server was asked is known here only.
        let played: std::collections::HashMap<&Path, (Option<i64>, u32)> =
            (self.library.games.iter()).map(|g| (g.path.as_path(), (g.played, g.plays))).collect();
        for game in &mut games {
            if let Some(&(played, plays)) = played.get(game.path.as_path())
                && played > game.played
            {
                (game.played, game.plays) = (played, plays.max(game.plays));
            }
        }
        // The groups are of the games that were there before, of which there can be more.
        let chosen = self.chosen_path();
        self.library.set_entries(games);
        self.regroup_keeping(chosen);
        self.changed = true;
    }

    /// Notes that the server's game with this id was played now.
    #[cfg(target_family = "wasm")]
    pub fn played_remote(&mut self, id: &str) {
        let is_it = |g: &&Entry| crate::remote::id_of(&g.path) == Some(id);
        if let Some(path) = self.library.games.iter().find(is_it).map(|g| g.path.clone()) {
            self.library.played(&path);
            self.regroup();
        }
    }

    /// Takes a pending WebAssembly game launch request `(system_idx, emulator_id, path, title, mode)`.
    #[cfg(target_family = "wasm")]
    pub fn take_pending_launch(&mut self) -> Option<(usize, String, String, String, LaunchMode)> {
        self.pending_launch.take()
    }

    /// Marks the home view dirty so the host redraws on the next frame.
    pub fn mark_changed(&mut self) {
        self.changed = true;
    }

    /// Returns the currently active `ThemeSpec`.
    #[cfg(target_family = "wasm")]
    #[must_use]
    pub fn theme_spec(&self) -> &ThemeSpec {
        &self.theme_spec
    }

    /// The home screen of a library.
    pub fn new(library: Library, empty: Vec<String>, touch: bool, data: Option<PathBuf>) -> Self {
        let logos = Logos {
            icon: crate::DESKTOP.icon.and_then(Image::png),
            name: Image::png(crate::NAME_LOGO),
            systems: SYSTEMS.iter().map(|s| s.icon_png().and_then(|b| Image::png(&b))).collect(),
        };
        let regions: Vec<String> = groups::USUAL_REGIONS.iter().map(|&r| r.to_owned()).collect();
        let groups = groups::group_by(&library.games, &regions);
        let frontend_data = data.clone().unwrap_or_default();
        Self {
            library,
            groups,
            text: Text::new(),
            logos,
            theme_spec: ThemeSpec::default(),
            room_theme: None,
            picker: None,
            #[cfg(not(target_family = "wasm"))]
            picker_pixels: (Vec::new(), (0, 0)),
            #[cfg(not(target_family = "wasm"))]
            picker_click: None,
            #[cfg(not(target_family = "wasm"))]
            picker_gpu: false,
            #[cfg(not(target_family = "wasm"))]
            picker_moved: false,
            theme: DARK,
            provider: ProviderChoice::RegVault,
            arcade_provider: ProviderChoice::ArcadeDb,
            arcade_art: meta::ArcadeArt::default(),
            last_scan: None,
            tab: 0,
            tabs_moved: 0.0,
            layout: Layout::Showcase,
            chosen: 0,
            top: 0.0,
            changed: true,
            hits: Vec::new(),
            hover_rect: None,
            seen: (1, 1),
            search: Search::default(),
            versions: None,
            versions_pin_checked: false,
            versions_focus_checkbox: false,
            versions_launch_mode: LaunchMode::Local,
            ask_version_on_launch: false,
            wrap_navigation: true,
            pinned_versions: std::collections::HashMap::new(),
            pinned_versions_changed: false,
            start_menu: None,
            quit_confirm: None,
            info_overlay: None,
            context: None,
            edit_modal: None,
            research_modal: None,
            identify_modal: None,
            art_modal: None,
            wants_art_file: false,
            save_picker: None,
            rooms: Rooms::default(),
            save_asks: Vec::new(),
            wants_game: None,
            #[cfg(not(target_family = "wasm"))]
            wants_stream: None,
            #[cfg(not(target_family = "wasm"))]
            streaming: None,
            #[cfg(not(target_family = "wasm"))]
            stream_bar: None,
            #[cfg(not(target_family = "wasm"))]
            room_devices: Default::default(),
            #[cfg(not(target_family = "wasm"))]
            game_here: None,
            waker: Waker::none(),
            said: None,
            playing: None,
            game: None,
            in_game: InGame::new(),
            #[cfg(target_family = "wasm")]
            pending_launch: None,
            server_streaming: false,
            server_stream_cores: std::collections::HashSet::new(),
            #[cfg(not(target_family = "wasm"))]
            discs_here: Vec::new(),
            control: false,
            play: None,
            data,
            empty,
            touch,
            mobile_mode: false,
            system_keyboard: false,
            asked_keyboard: 0,
            regions,
            wants_settings: false,
            wants_meta_settings: false,
            wants_add_rom_folder: false,
            wants_pair: false,
            source: None,
            wants_source: false,
            wants_retry: false,
            transfer: None,
            letter: None,
            downloading: false,
            wants_cancel: false,
            wants_download: None,
            question: None,
            answered: None,
            wants_rescan: false,
            wants_fullscreen: false,
            pending_clipboard: None,
            last_copied: None,
            stage_filter: 0,
            sort_mode: 0,
            forge_nav: ForgeNav::default(),
            deck_nav: DeckNav::default(),
            folio_nav: FolioNav::default(),
            kart_nav: KartNav::default(),
            sidebar_collapsed: false,
            is_fullscreen: false,
            is_maximized: false,
            window_cmd: None,
            focus: FocusZone::Games,
            meta: None,
            ports: [
                crate::settings::PortConfig::for_port(0).to_tuning(0),
                crate::settings::PortConfig::for_port(1).to_tuning(1),
                crate::settings::PortConfig::for_port(2).to_tuning(2),
                crate::settings::PortConfig::for_port(3).to_tuning(3),
            ],
            frontend_data,
            core_phase: crate::cores::UpdatePhase::Idle,
            pending_reports: 0,
            gpu_accelerated: true,
            anim: crate::anim::HomeAnim::default(),
            display: DisplayMetrics { scale: 1.0, insets: [0.0; 4], touch, dark_mode: None },
            mobile_tab_strip: Rect::new(0.0, 0.0, 0.0, 0.0),
            tabs_max_scroll: 0.0,
            games_max_top: 0.0,
            games_over: crate::mobile::Overscroll::default(),
            tabs_over: crate::mobile::Overscroll::default(),
            detail_over: crate::mobile::Overscroll::default(),
            systems_sheet_over: crate::mobile::Overscroll::default(),
            last_u: 1.0,
            tabs_follow: true,
            scroll_step_px: 56.0,
            favorites: Vec::new(),
            favorites_index: std::collections::HashMap::new(),
            groups_gen: 1,
            favorites_gen: 1,
            meta_gen: 1,
            permissions_gen: 1,
            kids_gen: 1,
            permissions: crate::access::KeyPermissions::unrestricted(),
            kids_mode: false,
            kids_enforced: false,
            kids_passkey_configured: false,
            kids_games: Vec::new(),
            kids_index: std::collections::HashMap::new(),
            kids_ids: std::collections::HashSet::new(),
            kids_passkey_modal: None,
            wants_kids_toggle: None,
            wants_kids_passkey: None,
            wants_kids_mode_change: None,
            kiosk_auto_launched: false,
            lib_cache: std::cell::RefCell::new(LibraryCache::default()),
            near: Vec::new(),
            last_want_seen: None,
            favorites_changed: false,
            landed_favorites: false,
            search_limit_to_tab: false,
            hide_unidentified: false,
            detail_scroll: 0.0,
            detail_max_scroll: 0.0,
            systems_sheet: false,
            systems_sheet_scroll: 0.0,
            systems_sheet_max: 0.0,
            mobile_carousel_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
        }
    }

    /// Whether something is open over the library, or it is searched.
    pub fn goes_back(&self) -> bool {
        self.has_modal() || self.search.open || !self.search.query.is_empty()
    }

    pub(crate) fn has_modal(&self) -> bool {
        self.info_overlay.is_some()
            || self.versions.is_some()
            || self.edit_modal.is_some()
            || self.research_modal.is_some()
            || self.identify_modal.is_some()
            || self.save_picker.is_some()
            || self.art_modal.is_some()
            || self.start_menu.is_some()
            || self.context.is_some()
            || self.quit_confirm.is_some()
            || self.kids_passkey_modal.is_some()
            || self.systems_sheet
            || self.rooms.open()
    }

    /// Reloads dynamic system icons after newly downloaded `forge-c` cores register.
    pub fn refresh_system_icons(&mut self) {
        self.logos.systems =
            SYSTEMS.iter().map(|s| s.icon_png().and_then(|b| Image::png(&b))).collect();
        self.changed = true;
    }

    /// How games are shown.
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// Sets the active view preset, keeping the chosen game selected.
    pub fn set_layout(&mut self, layout: Layout) {
        if layout == self.layout {
            return;
        }
        self.layout = layout;
        let chosen = self.chosen;
        self.top = 0.0;
        self.seen = (1, 1);
        self.select(chosen);
        self.anim.on_view_change(self.top, self.gpu_accelerated);
    }

    /// Updates the theme specification and resolves the active theme (including live per-system
    /// dynamic theming when enabled).
    pub fn set_theme_spec(&mut self, spec: ThemeSpec) {
        self.theme_spec = spec;
        self.refresh_theme();
    }

    /// Re-resolves the active theme from [`Self::theme_spec`], OS dark/light preference, and the
    /// currently selected Home tab.
    pub fn refresh_theme(&mut self) {
        let active_folder = match self.active_tab() {
            TabKind::System(s) => SYSTEMS.get(s).map(|sys| sys.folder),
            TabKind::All | TabKind::Favorites => None,
        };
        let next = match &self.room_theme {
            Some(spec) => spec.resolve(self.display.dark_mode, None),
            None => self.theme_spec.resolve(self.display.dark_mode, active_folder),
        };
        if self.theme != next {
            self.theme = next;
            self.in_game.set_theme(next);
            self.changed = true;
        }
    }

    /// **Opens the room's games menu**: the library as its landing shows it, with only the games
    /// that the server has (`ids`), drawn into the menu ([`Home::draw_picker`]). What is
    /// launched there is not played but taken ([`Home::take_picked`]).
    pub fn open_picker(&mut self, ids: &[String]) {
        let ids: std::collections::HashSet<String> = ids.iter().cloned().collect();
        if self.picker.as_ref().is_some_and(|p| p.ids == ids) {
            return;
        }
        self.picker = Some(Picker { ids, picked: None });
        self.lib_cache.borrow_mut().vis_valid = false;
        // While a game plays the library and its pictures rest; the menu shows them.
        self.library.pause(false);
        if let Some(meta) = &self.meta {
            meta.pause(false);
        }
        self.changed = true;
    }

    /// Closes the room's games menu.
    pub fn close_picker(&mut self) {
        if self.picker.take().is_none() {
            return;
        }
        self.lib_cache.borrow_mut().vis_valid = false;
        if self.playing.is_some() {
            self.library.pause(true);
            if let Some(meta) = &self.meta {
                meta.pause(true);
            }
        }
        self.changed = true;
    }

    /// **Whether the room's games menu is open**: only ever while a game plays, so that the
    /// home screen is never left in the menu's ways when the game or the room ends.
    #[must_use]
    pub fn picker_open(&self) -> bool {
        self.picker.is_some() && self.playing.is_some()
    }

    /// The game chosen in the room's games menu since the last call, by its id on the server.
    pub fn take_picked(&mut self) -> Option<String> {
        self.picker.as_mut()?.picked.take()
    }

    /// Draws the library as the room's games menu shows it, into a picture of `size`.
    pub fn draw_picker(&mut self, rgba: &mut [u8], size: (u32, u32)) {
        View::draw(self, rgba, size);
    }

    /// The id on the server of group `at`'s chosen version, or of another of its versions.
    fn group_on_server(&self, at: usize) -> Option<&str> {
        let picker = self.picker.as_ref()?;
        let group = &self.groups[at];
        std::iter::once(group.chosen())
            .chain(group.versions.iter().copied())
            .filter_map(|v| crate::remote::id_of(&self.entry(v).path))
            .find(|id| picker.ids.contains(*id))
    }

    /// **The art of a room's games**, by their ids on the server, as the main window's cards
    /// have it: the library's entry of each, and what the providers gave for it so far.
    pub fn room_art(
        &mut self,
        ids: &[String],
    ) -> std::collections::HashMap<String, crate::room_ui::GameArt> {
        let wanted: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
        let mut found: Vec<(String, usize)> = Vec::new();
        for (at, game) in self.library.games.iter().enumerate() {
            if let Some(id) = crate::remote::id_of(&game.path)
                && wanted.contains(id)
                && !found.iter().any(|(known, _)| known == id)
            {
                found.push((id.to_owned(), at));
            }
        }
        let mut art = std::collections::HashMap::new();
        for (id, at) in found {
            let game = self.library.games[at].clone();
            let (hero, logo, cover, blur) = self.artwork_of(&game);
            let facts = self.facts_only_of(&game);
            art.insert(
                id,
                crate::room_ui::GameArt {
                    name: self.display_name(&game),
                    system: game.system,
                    cover,
                    hero,
                    logo,
                    blur,
                    year: facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value),
                    stage: facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(stage, _)| *stage),
                },
            );
        }
        art
    }

    /// **The theme of a room this person is a guest in**, as its host's lines give it; `None`
    /// when they leave it.
    pub fn set_room_theme(&mut self, lines: Option<&str>) {
        let spec = lines.map(ThemeSpec::from_lines);
        if self.room_theme != spec {
            self.room_theme = spec;
            self.refresh_theme();
        }
    }

    /// **This person's theme as a room's guests see it**: its lines, with the dark or light
    /// that it shows now rather than the guest's own system's.
    #[must_use]
    pub fn theme_lines(&self) -> String {
        let mut spec = self.theme_spec.clone();
        if spec.mode.is_none() {
            let light = crate::style::is_light(self.theme.colours.background);
            spec.mode = Some(if light {
                crate::theme::ThemeMode::Light
            } else {
                crate::theme::ThemeMode::Dark
            });
        }
        spec.dynamic_emulator = false;
        spec.lines()
    }

    /// The currently resolved theme for drawing Home and Settings.
    #[must_use]
    pub fn active_theme(&self) -> Theme {
        self.theme
    }

    /// Sets the active online metadata provider.
    pub fn set_provider(&mut self, provider: ProviderChoice) {
        self.provider = provider;
        self.changed = true;
    }

    /// Chooses each game's usual version by this order of regions from now on.
    pub fn set_regions(&mut self, regions: Vec<String>) {
        if self.regions == regions {
            return;
        }
        self.regions = regions;
        self.regroup();
    }

    fn rebuild_favorites_index(&mut self) {
        self.favorites_index.clear();
        for key in &self.favorites {
            if let Some((folder, name)) = key.split_once(':') {
                self.favorites_index.entry(folder.to_owned()).or_default().insert(name.to_owned());
            }
        }
        self.favorites_gen = self.favorites_gen.wrapping_add(1);
    }

    /// Loads persisted favorites and lands on the Favorites tab by default when non-empty.
    pub fn set_favorites(&mut self, favorites: Vec<String>) {
        self.favorites = favorites;
        self.rebuild_favorites_index();
        if !self.landed_favorites && self.favorite_count() > 0 {
            self.tab = 0;
            self.tabs_follow = true;
            self.landed_favorites = true;
        }
        self.refresh_theme();
        self.changed = true;
    }

    /// Current favorited game keys.
    pub fn favorites(&self) -> &[String] {
        &self.favorites
    }

    /// Returns `true` once after the player stars or unstars a game so `Front` persists it.
    pub fn take_favorites_changed(&mut self) -> bool {
        std::mem::take(&mut self.favorites_changed)
    }

    pub(crate) fn is_group_favorite(&self, group: &Group) -> bool {
        self.favorites_index
            .get(SYSTEMS[group.system].folder)
            .is_some_and(|names| names.contains(group.plain.as_str()))
    }

    /// Applies active session/key permissions and refreshes filtered views in O(1).
    pub fn set_permissions(&mut self, perms: crate::access::KeyPermissions) {
        if self.permissions == perms {
            return;
        }
        self.permissions = perms;
        self.permissions_gen = self.permissions_gen.wrapping_add(1);
        self.kiosk_auto_launched = false;
        self.clamp_tab_and_selection();
        self.changed = true;
    }

    fn rebuild_kids_index(&mut self) {
        self.kids_index.clear();
        self.kids_ids.clear();
        for key in &self.kids_games {
            let trimmed = key.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some((folder, name)) = trimmed.split_once(':') {
                self.kids_index
                    .entry(folder.to_ascii_lowercase())
                    .or_default()
                    .insert(name.to_ascii_lowercase());
            } else {
                self.kids_ids.insert(trimmed.to_ascii_lowercase());
            }
        }
        self.kids_gen = self.kids_gen.wrapping_add(1);
    }

    /// Replaces the Kids Mode catalog keys and invalidates cached views.
    pub fn set_kids_games(&mut self, keys: Vec<String>) {
        if self.kids_games == keys {
            return;
        }
        self.kids_games = keys;
        self.rebuild_kids_index();
        self.clamp_tab_and_selection();
        self.changed = true;
    }

    /// Current Kids Mode catalog keys.
    pub fn kids_games(&self) -> &[String] {
        &self.kids_games
    }

    /// Updates active Kids Mode state (whether active, server-enforced, and passkey configured).
    pub fn set_kids_mode(&mut self, active: bool, enforced: bool, passkey_configured: bool) {
        let changed = self.kids_mode != active
            || self.kids_enforced != enforced
            || self.kids_passkey_configured != passkey_configured;
        self.kids_mode = active || enforced;
        self.kids_enforced = enforced;
        self.kids_passkey_configured = passkey_configured;
        if changed {
            self.kids_gen = self.kids_gen.wrapping_add(1);
            self.clamp_tab_and_selection();
            self.changed = true;
        }
    }

    fn clamp_tab_and_selection(&mut self) {
        let tabs_len = self.tabs().len();
        if self.tab >= tabs_len {
            self.tab = tabs_len.saturating_sub(1);
        }
        let vis_len = self.visible().len();
        if self.chosen >= vis_len {
            self.chosen = vis_len.saturating_sub(1);
        }
        self.refresh_theme();
    }

    /// Whether `group` is present in the Kids Mode catalog (O(1) lookup).
    pub(crate) fn is_group_kids(&self, group: &Group) -> bool {
        let folder = SYSTEMS[group.system].folder;
        if self.kids_index.get(folder).is_some_and(|names| names.contains(group.plain.as_str())) {
            return true;
        }
        if !self.kids_ids.is_empty() {
            for &v in &group.versions {
                let entry = &self.library.games[v];
                if let Some(rid) = crate::remote::id_of(&entry.path)
                    && self.kids_ids.contains(&rid.to_ascii_lowercase())
                {
                    return true;
                }
                if let Some(id) = &entry.identity
                    && self.kids_ids.contains(&id.id.to_ascii_lowercase())
                {
                    return true;
                }
            }
        }
        false
    }

    /// Whether the active user can add/remove games in the Kids catalog.
    pub(crate) fn can_manage_kids(&self) -> bool {
        if self.permissions.is_kiosk() {
            return false;
        }
        if self.kids_enforced {
            return self.permissions.allows_favorites_edit();
        }
        !self.kids_mode && self.permissions.role == crate::access::AccessRole::Admin
    }

    /// Whether multiplayer / co-op sessions are permitted for the active profile or key.
    pub(crate) fn allows_multiplayer(&self) -> bool {
        self.permissions.allow_multiplayer
            && !self.permissions.is_kiosk()
            && (!self.kids_mode || self.kids_enforced)
    }

    /// Whether local ROM downloads from a server are permitted for the active profile or key.
    pub(crate) fn allows_download(&self) -> bool {
        self.permissions.allow_download
            && !self.permissions.is_kiosk()
            && (!self.kids_mode || self.kids_enforced)
    }

    /// Whether `group` is visible under active `KeyPermissions`, Kiosk tier, and Kids Mode rules.
    pub(crate) fn group_allowed(&self, group: &Group) -> bool {
        if !self.permissions.allows_system(group.system) {
            return false;
        }
        if self.permissions.is_kiosk() {
            let entry = self.entry(group.chosen());
            let remote_id = crate::remote::id_of(&entry.path);
            let identity_id = entry.identity.as_ref().map(|i| i.id.as_str());
            if !self.permissions.allows_kiosk_game(
                group.system,
                &group.plain,
                remote_id,
                identity_id,
            ) {
                return false;
            }
        }
        !self.kids_mode || self.is_group_kids(group)
    }

    /// Adds or removes the currently selected game from the Kids Mode catalog.
    pub fn toggle_kids_chosen(&mut self) {
        if !self.can_manage_kids() {
            return;
        }
        let Some(group) = self.chosen_group().cloned() else { return };
        let entry = self.entry(group.chosen()).clone();
        let display = self.display_name(&entry);
        let key = favorite_key(group.system, &group.plain);
        let in_kids = self.is_group_kids(&group);
        let add = !in_kids;
        if add {
            if !self.kids_games.iter().any(|k| k.eq_ignore_ascii_case(&key)) {
                self.kids_games.push(key.clone());
            }
        } else {
            let remote_id = crate::remote::id_of(&entry.path).map(str::to_owned);
            self.kids_games.retain(|k| {
                !k.eq_ignore_ascii_case(&key)
                    && remote_id.as_deref().is_none_or(|rid| !k.eq_ignore_ascii_case(rid))
            });
        }
        self.rebuild_kids_index();
        self.wants_kids_toggle = Some(KidsGameToggle {
            key,
            game_id: crate::remote::id_of(&entry.path).map(str::to_owned),
            system: SYSTEMS[group.system].folder.to_owned(),
            title: display.clone(),
            add,
        });
        self.say(if add {
            format!("Added \"{display}\" to Kids")
        } else {
            format!("Removed \"{display}\" from Kids")
        });
        self.changed = true;
    }

    /// Requests opening Settings, honoring Kiosk lock and Kids Mode capability / passkey rules.
    pub fn request_settings(&mut self) {
        if self.permissions.is_kiosk() && !self.permissions.allows_settings() {
            self.say("Kiosk mode: Settings are locked");
            return;
        }
        if self.kids_mode {
            if self.kids_enforced && self.permissions.allows_settings() {
                self.wants_settings = true;
                return;
            }
            if self.kids_passkey_configured {
                self.open_kids_passkey_modal(KidsPasskeyIntent::OpenSettings);
                return;
            }
            if self.kids_enforced && !self.permissions.allows_settings() {
                self.say("Kids profile: Settings are locked");
                return;
            }
        }
        self.wants_settings = true;
    }

    /// Requests entering or exiting Kids Mode (prompting for passkey on exit when configured).
    pub fn request_toggle_kids_mode(&mut self) {
        if self.permissions.is_kiosk() {
            return;
        }
        if !self.kids_mode {
            if self.kids_games.is_empty() {
                self.say("Add at least one game with \"Add to Kids\" before entering Kids Mode");
                return;
            }
            self.set_kids_mode(true, self.kids_enforced, self.kids_passkey_configured);
            self.wants_kids_mode_change = Some(true);
            self.say("Entered Kids Mode");
            return;
        }
        if self.kids_enforced {
            if self.kids_passkey_configured {
                self.open_kids_passkey_modal(KidsPasskeyIntent::OpenSettings);
            } else {
                self.say("Signed in with a Kids key: switch accounts in Settings -> Server");
                self.wants_settings = true;
            }
            return;
        }
        if self.kids_passkey_configured {
            self.open_kids_passkey_modal(KidsPasskeyIntent::ExitKidsMode);
        } else {
            self.set_kids_mode(false, false, false);
            self.wants_kids_mode_change = Some(false);
            self.say("Exited Kids Mode");
        }
    }

    /// Opens the Kids Mode passkey modal for `intent`.
    pub fn open_kids_passkey_modal(&mut self, intent: KidsPasskeyIntent) {
        self.start_menu = None;
        self.context = None;
        self.info_overlay = None;
        self.kids_passkey_modal = Some(KidsPasskeyModal::new(intent));
        crate::draw::caret_reset();
        self.changed = true;
    }

    /// Delivers the result of verifying the Kids Mode passkey.
    pub fn apply_kids_passkey_result(&mut self, valid: bool, error: Option<String>) {
        let Some(modal) = &mut self.kids_passkey_modal else { return };
        modal.busy = false;
        modal.started_at = None;
        if valid {
            let intent = modal.intent;
            self.kids_passkey_modal = None;
            match intent {
                KidsPasskeyIntent::ExitKidsMode => {
                    self.set_kids_mode(false, false, self.kids_passkey_configured);
                    self.wants_kids_mode_change = Some(false);
                    self.say("Exited Kids Mode");
                }
                KidsPasskeyIntent::OpenSettings => {
                    self.wants_settings = true;
                }
            }
        } else {
            modal.input.clear();
            modal.typing = true;
            modal.error = Some(error.unwrap_or_else(|| "Incorrect passkey".into()));
            crate::draw::caret_reset();
        }
        self.changed = true;
    }

    fn submit_kids_passkey(&mut self) {
        let Some(modal) = &mut self.kids_passkey_modal else { return };
        if modal.busy {
            return;
        }
        let code = modal.input.trim().to_owned();
        if code.is_empty() {
            modal.error = Some("Enter the Kids Mode passkey.".into());
            self.changed = true;
            return;
        }
        let intent = modal.intent;
        modal.busy = true;
        modal.error = None;
        modal.started_at = Some(Instant::now());
        self.wants_kids_passkey = Some((code, intent));
        self.changed = true;
    }

    /// Short display label for the scoped mode pill (`KIOSK · ...` or `KIDS MODE`), if active.
    pub(crate) fn mode_badge_label(&self) -> Option<String> {
        if self.permissions.is_kiosk() {
            let tier = self
                .permissions
                .kiosk
                .as_ref()
                .map_or(crate::access::KioskTier::Systems, |k| k.tier)
                .label()
                .to_ascii_uppercase();
            Some(format!("KIOSK · {tier}"))
        } else if self.kids_mode {
            Some("KIDS MODE".into())
        } else {
            None
        }
    }

    /// Whether `group` has at least one identified, non-failed version.
    pub(crate) fn is_group_identified(&self, group: &Group) -> bool {
        group.versions.iter().any(|&v| {
            let entry = &self.library.games[v];
            entry.id_kind.is_identified() && entry.failed.is_none()
        })
    }

    /// Toggles whether unidentified and unsupported ROMs are hidden from the library.
    pub fn set_hide_unidentified(&mut self, hide: bool) {
        if self.hide_unidentified == hide {
            return;
        }
        self.hide_unidentified = hide;
        {
            let mut cache = self.lib_cache.borrow_mut();
            cache.tabs_valid = false;
            cache.vis_valid = false;
        }
        let tabs_len = self.tabs().len();
        if self.tab >= tabs_len {
            self.tab = tabs_len.saturating_sub(1);
        }
        let vis_len = self.visible().len();
        if self.chosen >= vis_len {
            self.chosen = vis_len.saturating_sub(1);
        }
        self.changed = true;
    }

    fn ensure_tabs_cache(&self) {
        let mut cache = self.lib_cache.borrow_mut();
        let version = (
            self.groups_gen,
            self.favorites_gen,
            self.permissions_gen,
            self.kids_gen,
            self.kids_mode,
        );
        if cache.tabs_valid
            && cache.tabs_gen == version
            && cache.tabs_hide_unidentified == self.hide_unidentified
        {
            return;
        }
        cache.system_counts.clear();
        cache.system_counts.resize(SYSTEMS.len(), 0);
        let mut all_count = 0usize;
        let mut fav_count = 0usize;
        for g in &self.groups {
            if self.hide_unidentified && !self.is_group_identified(g) {
                continue;
            }
            if !self.group_allowed(g) {
                continue;
            }
            all_count += 1;
            if let Some(slot) = cache.system_counts.get_mut(g.system) {
                *slot += 1;
            }
            if self.is_group_favorite(g) {
                fav_count += 1;
            }
        }
        cache.all_count = all_count;
        cache.favorite_count = fav_count;
        let LibraryCache { system_counts, tabs, .. } = &mut *cache;
        tabs.clear();
        if fav_count > 0 {
            tabs.push(TabKind::Favorites);
        }
        tabs.push(TabKind::All);
        for (s, &count) in system_counts.iter().enumerate() {
            if count > 0 {
                tabs.push(TabKind::System(s));
            }
        }
        cache.tabs_gen = version;
        cache.tabs_hide_unidentified = self.hide_unidentified;
        cache.tabs_valid = true;
    }

    pub(crate) fn favorite_count(&self) -> usize {
        self.ensure_tabs_cache();
        self.lib_cache.borrow().favorite_count
    }

    /// Cached count of allowed grouped games shown in the `All` tab (O(1)).
    pub(crate) fn all_count(&self) -> usize {
        self.ensure_tabs_cache();
        self.lib_cache.borrow().all_count
    }

    /// Cached count of grouped games belonging to system `s` (O(1)).
    pub(crate) fn system_count(&self, s: usize) -> usize {
        self.ensure_tabs_cache();
        self.lib_cache.borrow().system_counts.get(s).copied().unwrap_or(0)
    }

    /// Stars or unstars the currently selected game while keeping the player on their current tab
    /// (falling back to `All` only if they unstar the very last favorite while viewing Favorites).
    pub fn toggle_favorite_chosen(&mut self) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let prev_kind = self.active_tab();
        let chosen_path = self.entry(group.chosen()).path.clone();
        let key = favorite_key(group.system, &group.plain);
        let added = if let Some(pos) = self.favorites.iter().position(|k| k == &key) {
            self.favorites.remove(pos);
            false
        } else {
            self.favorites.push(key);
            true
        };
        self.rebuild_favorites_index();
        self.favorites_changed = true;
        let display = self.display_name(self.entry(group.chosen()));
        self.say(if added {
            format!("Added \"{display}\" to Favorites")
        } else {
            format!("Removed \"{display}\" from Favorites")
        });
        // Keep the user on the same logical tab across tab-list index shifts.
        let tabs = self.tabs();
        self.tab = tabs
            .iter()
            .position(|&t| t == prev_kind)
            .or_else(|| tabs.iter().position(|&t| t == TabKind::All))
            .unwrap_or(0);
        self.tabs_follow = true;
        let vis = self.visible();
        let new_at = vis
            .iter()
            .position(|&g| self.entry(self.groups[g].chosen()).path == chosen_path)
            .unwrap_or(0);
        self.select(new_at.min(vis.len().saturating_sub(1)));
        self.refresh_theme();
        self.changed = true;
    }

    /// **Lists the games in these folders** at once (`Library::rescan`).
    pub fn rescan(&mut self, folders: &[(usize, PathBuf)]) {
        let path = self.chosen_path();
        if let Err(e) = self.library.rescan(folders) {
            self.say(format!("The library: {e}"));
        }
        self.finish_rescan_view(path);
    }

    /// Applies a background filesystem walk to the library, refreshing groupings and returning
    /// exact added/removed/total counts and folder warnings.
    #[cfg(not(target_family = "wasm"))]
    pub fn apply_rescan_walk(
        &mut self,
        walk: crate::library::LocalWalk,
    ) -> Result<crate::library::RescanSummary, String> {
        let path = self.chosen_path();
        let res = self.library.apply_walk(walk);
        self.finish_rescan_view(path);
        res
    }

    fn finish_rescan_view(&mut self, path: Option<PathBuf>) {
        self.regroup_keeping(path);
        if !self.landed_favorites && self.favorite_count() > 0 {
            self.tab = 0;
            self.tabs_follow = true;
            self.landed_favorites = true;
        }
        let count = self.visible().len();
        if self.chosen >= count {
            self.chosen = count.saturating_sub(1);
        }
        self.refresh_theme();
    }

    /// Turns online lookups on or off at once.
    pub fn set_online(&self, on: bool) {
        if let Some(meta) = &self.meta {
            meta.set_online(on);
        }
    }

    /// Attaches the metadata subsystem.
    pub fn with_meta(mut self, meta: Meta) -> Self {
        let needs_regroup = meta.has_groups();
        self.meta = Some(meta);
        self.meta_gen = self.meta_gen.wrapping_add(1);
        if needs_regroup {
            self.regroup();
        }
        self
    }

    /// What is known of the games.
    pub fn meta(&self) -> Option<&Meta> {
        self.meta.as_ref()
    }

    /// See [`Home::meta`].
    pub fn meta_mut(&mut self) -> Option<&mut Meta> {
        self.meta.as_mut()
    }

    /// Shows the metadata of another library from now on: a server's, or the app's own.
    pub fn set_meta(&mut self, mut meta: Meta) {
        meta.set_waker(self.waker.clone());
        self.meta = Some(meta);
        self.meta_gen = self.meta_gen.wrapping_add(1);
        self.set_arcade(self.arcade_provider, self.arcade_art);
        self.regroup();
    }

    /// The name of the game that the library has at `path`.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn name_at(&self, path: &Path) -> Option<String> {
        self.library.games.iter().find(|game| game.path == path).map(|game| self.display_name(game))
    }

    /// Starts the server's game that is at `path` in the library, whose file is `here` now.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn play_fetched(
        &mut self,
        path: &Path,
        here: PathBuf,
        discs: Vec<crate::game_menu::DiscChoice>,
    ) {
        let Some(at) = self.library.games.iter().position(|game| game.path == path) else { return };
        let Some(group) = self.groups.iter().position(|g| g.versions.contains(&at)) else { return };
        // The player may have gone on to another game in the meantime: this one is played.
        let Some(shown) = self.visible().iter().position(|&g| g == group) else { return };
        self.select(shown);
        self.game_here = Some(here);
        self.discs_here = discs;
        let version = self.groups[group].versions.iter().position(|&v| v == at);
        self.play_version(version);
        self.game_here = None;
        self.discs_here.clear();
    }

    /// The library's file of the disc that was put in while the last game was played, if one was.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn disc_put_in(&self) -> Option<&Path> {
        self.in_game.disc_put_in().map(PathBuf::as_path)
    }

    /// The discs of the game that has this file, by their names.
    /// The menu over a game, for a host that runs the game itself.
    pub fn in_game(&mut self) -> &mut InGame {
        &mut self.in_game
    }

    /// See [`crate::library::discs_of`].
    pub fn discs_of(&self, path: &Path) -> Vec<(String, PathBuf)> {
        crate::library::discs_of(&self.library.games, path)
    }

    /// All top-bar tabs in display order (`Favorites` first when non-empty, then `All`, then systems).
    pub(crate) fn tabs(&self) -> Vec<TabKind> {
        self.ensure_tabs_cache();
        self.lib_cache.borrow().tabs.clone()
    }

    /// The logical kind of the currently active tab.
    fn active_tab(&self) -> TabKind {
        self.ensure_tabs_cache();
        self.lib_cache.borrow().tabs.get(self.tab).copied().unwrap_or(TabKind::All)
    }

    /// Short display label for the active tab (used by the search scope checkbox).
    pub(crate) fn active_tab_label(&self) -> &'static str {
        match self.active_tab() {
            TabKind::Favorites => "Favorites",
            TabKind::All => "All",
            TabKind::System(s) => SYSTEMS[s].label,
        }
    }

    /// The system selected by the active tab, or `None` for "All" or "Favorites".
    pub(crate) fn active_tab_system(&self) -> Option<usize> {
        match self.active_tab() {
            TabKind::System(s) => Some(s),
            TabKind::Favorites | TabKind::All => None,
        }
    }

    /// The games that are shown, by their places in `groups` (cached in O(1) across frames).
    pub(crate) fn visible(&self) -> std::sync::Arc<[usize]> {
        let meta_matters = self.stage_filter != 0 || matches!(self.sort_mode, 1 | 2);
        let relevant_meta = if meta_matters { self.meta_gen } else { 0 };
        {
            let cache = self.lib_cache.borrow();
            if cache.vis_valid
                && cache.vis_groups_gen == self.groups_gen
                && cache.vis_favorites_gen == self.favorites_gen
                && cache.vis_meta_gen == relevant_meta
                && cache.vis_permissions_gen == self.permissions_gen
                && cache.vis_kids_gen == self.kids_gen
                && cache.vis_kids_mode == self.kids_mode
                && cache.vis_tab == self.tab
                && cache.vis_limit_to_tab == self.search_limit_to_tab
                && cache.vis_hide_unidentified == self.hide_unidentified
                && cache.vis_stage_filter == self.stage_filter
                && cache.vis_sort_mode == self.sort_mode
                && cache.vis_query == self.search.query
                && cache.vis_picker == self.picker_open()
            {
                return std::sync::Arc::clone(&cache.visible);
            }
        }
        let plain_query = groups::plain(&self.search.query);
        let searching = !plain_query.is_empty();
        let tab = self.active_tab();
        let filter_by_tab = !searching || self.search_limit_to_tab;
        let mut shown: Vec<usize> = (0..self.groups.len())
            .filter(|&at| !self.hide_unidentified || self.is_group_identified(&self.groups[at]))
            .filter(|&at| self.group_allowed(&self.groups[at]))
            .filter(|&at| {
                if !filter_by_tab {
                    return true;
                }
                match tab {
                    TabKind::All => true,
                    TabKind::Favorites => self.is_group_favorite(&self.groups[at]),
                    TabKind::System(s) => self.groups[at].system == s,
                }
            })
            .filter(|&at| !searching || groups::matches_plain(&self.groups[at].plain, &plain_query))
            .filter(|&at| self.stage_filter == 0 || self.passes_stage_filter(at))
            .filter(|&at| !self.picker_open() || self.group_on_server(at).is_some())
            .collect();
        if searching {
            shown.sort_by_key(|&at| groups::closeness_plain(&self.groups[at].plain, &plain_query));
        } else if self.sort_mode == 1 {
            shown.sort_by_key(|&at| std::cmp::Reverse(self.group_year(at)));
        } else if self.sort_mode == 2 {
            shown.sort_by_key(|&at| std::cmp::Reverse(self.group_stage(at).map(|s| s.at())));
        } else if self.sort_mode == 3 {
            shown.sort_by(|&a, &b| {
                let ga = &self.groups[a];
                let gb = &self.groups[b];
                let sa = self.entry(ga.chosen()).subsystem();
                let sb = self.entry(gb.chosen()).subsystem();
                (ga.system, sa.order, sa.label, &ga.plain)
                    .cmp(&(gb.system, sb.order, sb.label, &gb.plain))
            });
        }
        let arc: std::sync::Arc<[usize]> = shown.into();
        let mut cache = self.lib_cache.borrow_mut();
        cache.vis_valid = true;
        cache.vis_groups_gen = self.groups_gen;
        cache.vis_favorites_gen = self.favorites_gen;
        cache.vis_meta_gen = relevant_meta;
        cache.vis_permissions_gen = self.permissions_gen;
        cache.vis_kids_gen = self.kids_gen;
        cache.vis_kids_mode = self.kids_mode;
        cache.vis_tab = self.tab;
        cache.vis_query.clear();
        cache.vis_query.push_str(&self.search.query);
        cache.vis_limit_to_tab = self.search_limit_to_tab;
        cache.vis_hide_unidentified = self.hide_unidentified;
        cache.vis_stage_filter = self.stage_filter;
        cache.vis_sort_mode = self.sort_mode;
        cache.vis_picker = self.picker_open();
        cache.visible = std::sync::Arc::clone(&arc);
        cache.visible_gen = cache.visible_gen.wrapping_add(1);
        arc
    }

    /// Facts of the chosen version of group `at`, without loading any pictures.
    fn group_facts(&self, at: usize) -> Option<&meta::Facts> {
        let entry = self.entry(self.groups[at].chosen());
        let identity = entry.identity.as_ref()?;
        self.meta.as_ref()?.facts(entry.system, &identity.id)
    }

    /// Compatibility stage measured for group `at`, if any.
    pub(crate) fn group_stage(&self, at: usize) -> Option<meta::Stage> {
        self.group_facts(at).and_then(|f| f.stage.as_ref()).map(|(s, _)| *s)
    }

    fn group_year(&self, at: usize) -> Option<u16> {
        self.group_facts(at).and_then(|f| f.year.as_ref()).map(|y| y.value)
    }

    /// Cached `(scraped, playable)` counts across all groups in O(1), recomputed only when
    /// `groups_gen` or `meta_gen` changes.
    pub(crate) fn scraped_and_playable_counts(&self) -> (usize, usize) {
        let key = (self.groups_gen, self.meta_gen);
        {
            let cache = self.lib_cache.borrow();
            if cache.telemetry_valid && cache.telemetry_gen == key {
                return (cache.scraped_count, cache.playable_count);
            }
        }
        let mut scraped = 0usize;
        let mut playable = 0usize;
        for g in 0..self.groups.len() {
            if let Some(f) = self.group_facts(g) {
                if f.picture.is_some() || f.description.is_some() || f.year.is_some() {
                    scraped += 1;
                }
                if f.stage.as_ref().is_some_and(|(s, _)| *s == meta::Stage::Playable) {
                    playable += 1;
                }
            }
        }
        let mut cache = self.lib_cache.borrow_mut();
        cache.telemetry_gen = key;
        cache.telemetry_valid = true;
        cache.scraped_count = scraped;
        cache.playable_count = playable;
        (scraped, playable)
    }

    /// Whether group `at` has scraped metadata (a title, picture or description).
    pub(crate) fn group_scraped(&self, at: usize) -> bool {
        self.group_facts(at)
            .is_some_and(|f| f.picture.is_some() || f.description.is_some() || f.year.is_some())
    }

    fn passes_stage_filter(&self, at: usize) -> bool {
        match self.stage_filter {
            1 => self.group_stage(at) == Some(meta::Stage::Playable),
            2 => self.group_stage(at).is_some_and(|s| s.at() >= meta::Stage::InGame.at()),
            3 => !self.group_scraped(at),
            _ => true,
        }
    }

    /// Sets the FORGE-01 stage filter and keeps the selection in range.
    pub(crate) fn set_stage_filter(&mut self, filter: usize) {
        self.stage_filter = filter.min(FORGE_FILTERS.len() - 1);
        self.top = 0.0;
        self.select(0);
    }

    /// Sets the library sort order (`0` = Title A-Z, `1` = Year, `2` = Compat, `3` = System).
    pub fn set_sort_mode(&mut self, mode: usize) {
        let clamped = mode.min(FORGE_SORTS.len() - 1);
        if self.sort_mode == clamped {
            return;
        }
        self.sort_mode = clamped;
        self.top = 0.0;
        self.select(0);
        self.changed = true;
    }

    /// Steps the sort order.
    pub(crate) fn cycle_sort(&mut self) {
        self.sort_mode = (self.sort_mode + 1) % FORGE_SORTS.len();
        self.top = 0.0;
        self.select(0);
        self.changed = true;
    }

    /// FORGE-01 view order: Split -> Hero -> Wall -> Table.
    pub(crate) fn forge_cycle_layout(&mut self) {
        let next = match self.layout {
            Layout::List => Layout::Showcase,
            Layout::Showcase => Layout::Tiles,
            Layout::Tiles => Layout::Compact,
            Layout::Compact => Layout::List,
        };
        self.set_layout(next);
    }

    /// The hit a FORGE-01 [`FocusZone::Details`] slot stands for.
    pub(crate) const fn forge_detail_hit(slot: usize) -> Hit {
        match slot {
            0 => Hit::DetailPlay,
            1 => Hit::Versions,
            2 => Hit::DetailScrape,
            3 => Hit::DetailEdit,
            4 => Hit::DetailFavorite,
            _ => Hit::DetailResearch,
        }
    }

    /// Whether the currently selected game can be launched locally (`can_local`) and/or streamed
    /// from the connected server (`can_stream`).
    ///
    /// When a game cannot be played locally (for example N64 or Xbox in browser mode where no
    /// `.wasm` core exists) and streaming is available, `Stream` is promoted into the primary
    /// slot and `Play` is omitted.
    pub(crate) fn chosen_launch_caps(&self) -> (bool, bool) {
        let stream_allowed = self.server_streaming && self.permissions.allow_stream;
        let Some(group) = self.chosen_group() else {
            return (true, stream_allowed);
        };
        let entry = self.entry(group.chosen());
        let player = crate::games::player_for(entry.system, &entry.path);
        let can_stream = stream_allowed
            && (self.server_stream_cores.is_empty()
                || self.server_stream_cores.contains(&player.name()));
        #[cfg(target_family = "wasm")]
        let can_local = crate::cores::loaded(&player.name()).is_some_and(|c| c.is_playable());
        #[cfg(not(target_family = "wasm"))]
        let can_local = true;
        if !can_local && !can_stream { (true, false) } else { (can_local, can_stream) }
    }

    /// Number of secondary launch buttons (`FocusZone::Launch(1..=n)`) beside the primary button.
    pub(crate) fn extra_launch_count(&self) -> usize {
        let mp = self.allows_multiplayer();
        match (self.chosen_launch_caps(), mp) {
            ((true, true), true) => 2,  // Play | Stream | Co-op
            ((true, true), false) => 1, // Play | Stream
            ((false, true), true) => 1, // Stream (primary) | Co-op
            _ => 0,                     // Play or Stream only
        }
    }

    /// **Whether the room's games menu leaves out what `hit` does**: the landing there only
    /// switches the game, so settings, the quick menu, the window's controls, the other launches
    /// and a game's actions are not offered.
    pub(crate) fn picker_hides(&self, hit: Hit) -> bool {
        self.picker_open()
            && matches!(
                hit,
                Hit::Settings
                    | Hit::Rooms(_)
                    | Hit::StartMenu
                    | Hit::FullscreenToggle
                    | Hit::TitleBarDrag
                    | Hit::WinMinimize
                    | Hit::WinMaximize
                    | Hit::WinClose
                    | Hit::DetailMultiStream
                    | Hit::DetailActions
                    | Hit::DetailFavorite
                    | Hit::DetailScrape
                    | Hit::DetailResearch
                    | Hit::DetailEdit
                    | Hit::EmptyAddFolder
                    | Hit::EmptyPair
                    | Hit::SwitchSource
                    | Hit::RowFavorite(_)
                    | Hit::RowMore(_)
            )
    }

    /// Primary launch button `(Hit, label)` rendered in the `Details(0)` hero slot.
    pub(crate) fn primary_launch(&self) -> (Hit, &'static str) {
        if self.picker_open() {
            return (Hit::DetailStream, "Switch Game");
        }
        match self.chosen_launch_caps() {
            (false, true) => (Hit::DetailStream, "Stream"),
            _ => (Hit::DetailPlay, "Play"),
        }
    }

    /// Secondary launch buttons `(label, Hit, FocusZone::Launch slot)` rendered beside primary.
    pub(crate) fn extra_launch_buttons(&self) -> Vec<(&'static str, Hit, usize)> {
        if self.picker_open() {
            return Vec::new();
        }
        let mp = self.allows_multiplayer();
        match (self.chosen_launch_caps(), mp) {
            ((true, true), true) => {
                vec![("Stream", Hit::DetailStream, 1), ("Co-op", Hit::DetailMultiStream, 2)]
            }
            ((true, true), false) => vec![("Stream", Hit::DetailStream, 1)],
            ((false, true), true) => vec![("Co-op", Hit::DetailMultiStream, 1)],
            _ => Vec::new(),
        }
    }

    /// Which [`LaunchMode`] corresponds to `FocusZone::Launch(slot)` for the chosen game.
    fn launch_slot_mode(&self, slot: usize) -> LaunchMode {
        match self.chosen_launch_caps() {
            (false, true) => LaunchMode::MultiStream,
            _ if slot <= 1 => LaunchMode::Stream,
            _ => LaunchMode::MultiStream,
        }
    }

    /// Shared hit-focus test for `DetailPlay`, `DetailStream`, and `DetailMultiStream`.
    fn launch_hit_focused(&self, hit: Hit) -> Option<bool> {
        let f = self.focus;
        let (can_local, can_stream) = self.chosen_launch_caps();
        let mp = self.allows_multiplayer();
        let extra = self.extra_launch_count();
        Some(match hit {
            Hit::DetailPlay => can_local && f == FocusZone::Details(0),
            Hit::DetailStream => {
                can_stream
                    && ((!can_local && f == FocusZone::Details(0))
                        || (can_local && f == FocusZone::Launch(1)))
            }
            Hit::DetailMultiStream => {
                mp && can_stream && extra > 0 && f == FocusZone::Launch(extra)
            }
            _ => return None,
        })
    }

    /// Whether `hit` holds gamepad focus in the FORGE-01 shell (`None` when focus does not
    /// depend on the shell for this kind of hit).
    pub(crate) fn forge_focus_of(&self, hit: Hit) -> Option<bool> {
        if let Some(foc) = self.launch_hit_focused(hit) {
            return Some(foc);
        }
        let f = self.focus;
        Some(match hit {
            Hit::Search => {
                f == FocusZone::TopBar(0) || (self.search.open && self.search.keys.is_none())
            }
            Hit::SetLayout(l) => f == FocusZone::TopBar(1) && l == self.layout,
            Hit::ViewCycle => f == FocusZone::TopBar(1),
            Hit::Settings => f == FocusZone::TopBar(2),
            Hit::StartMenu => f == FocusZone::TopBar(3),
            Hit::StageFilter(i) => f == FocusZone::Filter(i),
            Hit::SortCycle => f == FocusZone::Filter(FORGE_FILTERS.len()),
            Hit::RowFavorite(line) => f == FocusZone::Row(0) && line == self.chosen,
            Hit::RowMore(line) => f == FocusZone::Row(1) && line == self.chosen,
            Hit::Versions => f == FocusZone::Details(1),
            Hit::DetailScrape => f == FocusZone::Details(2),
            Hit::DetailEdit => f == FocusZone::Details(3),
            Hit::DetailFavorite => f == FocusZone::Details(4),
            Hit::DetailResearch => f == FocusZone::Details(5),
            _ => return None,
        })
    }

    /// Runs the FORGE-01 action behind a [`FocusZone::Details`] slot.
    fn forge_detail_action(&mut self, slot: usize) -> Flow {
        match Self::forge_detail_hit(slot) {
            Hit::DetailPlay => return self.launch_version(None, LaunchMode::Local),
            Hit::DetailStream => return self.launch_version(None, LaunchMode::Stream),
            Hit::DetailMultiStream => return self.launch_version(None, LaunchMode::MultiStream),
            Hit::Versions => self.forge_versions_or_actions(),
            Hit::DetailScrape => self.scrape_chosen(),
            Hit::DetailEdit => self.open_edit_modal(),
            Hit::DetailFavorite => self.toggle_favorite_chosen(),
            _ => self.open_research_modal(),
        }
        Flow::Stay
    }

    /// Opens the standard game details/options overlay (`game_info`) for the chosen game.
    pub(crate) fn open_game_info(&mut self) {
        if self.chosen_group().is_some() {
            self.info_overlay = Some(0);
            self.detail_scroll = 0.0;
            self.detail_max_scroll = 0.0;
        }
    }

    /// Cycles the active library layout in the active shell's natural view order.
    pub(crate) fn cycle_layout(&mut self) {
        if self.is_mobile_mode()
            && !matches!(
                self.theme.style,
                crate::theme::UiStyle::Deck
                    | crate::theme::UiStyle::Forge01
                    | crate::theme::UiStyle::Folio
                    | crate::theme::UiStyle::Kart
            )
        {
            let next = if self.layout == Layout::List { Layout::Tiles } else { Layout::List };
            self.set_layout(next);
        } else if self.theme.style == crate::theme::UiStyle::Deck {
            let next = match self.layout {
                Layout::Showcase => Layout::Compact,
                Layout::Compact => Layout::Tiles,
                Layout::Tiles => Layout::List,
                Layout::List => Layout::Showcase,
            };
            self.set_layout(next);
        } else if self.theme.style == crate::theme::UiStyle::Kart {
            // KART collector view order: Rack -> Marquee -> Spines -> Catalog.
            let next = match self.layout {
                Layout::Tiles => Layout::Showcase,
                Layout::Showcase => Layout::List,
                Layout::List => Layout::Compact,
                Layout::Compact => Layout::Tiles,
            };
            self.set_layout(next);
        } else if self.theme.style == crate::theme::UiStyle::Folio {
            // FOLIO view order: Gallery + Spotlight -> Hero Exhibition -> Index & Dossier -> Table.
            let next = match self.layout {
                Layout::Showcase => Layout::Tiles,
                Layout::Tiles => Layout::List,
                Layout::List => Layout::Compact,
                Layout::Compact => Layout::Showcase,
            };
            self.set_layout(next);
        } else if self.theme.style == crate::theme::UiStyle::Forge01 {
            self.forge_cycle_layout();
        } else {
            self.set_layout(self.layout.step(1));
        }
    }

    /// Returns `true` once if the player pinned or unpinned a preferred version in the UI.
    pub fn take_pinned_versions_changed(&mut self) -> bool {
        std::mem::take(&mut self.pinned_versions_changed)
    }

    /// Dynamic label for the West (`X`) button and Versions CTA based on the chosen title's
    /// version count and available cores: `(full_label, short_label, opens_versions)`.
    #[must_use]
    pub(crate) fn west_action_label(&self) -> (String, &'static str, bool) {
        let Some(g) = self.chosen_group() else {
            return ("Actions".into(), "Actions", false);
        };
        let multi_ver = g.versions.len() > 1;
        let multi_core = SYSTEMS[g.system].cores.len() > 1;
        match (multi_ver, multi_core) {
            (true, true) => (format!("Versions ({}) & Core", g.versions.len()), "Versions", true),
            (true, false) => (format!("Versions ({})", g.versions.len()), "Versions", true),
            (false, true) => ("Switch Core".into(), "Core", true),
            (false, false) => ("Actions".into(), "Actions", false),
        }
    }

    /// Index inside `group.versions` of the player's pinned version, if any.
    #[must_use]
    pub(crate) fn pinned_version_index(&self, group: &Group) -> Option<usize> {
        let key = favorite_key(group.system, &group.plain);
        let pinned_file = self.pinned_versions.get(&key)?;
        group.versions.iter().position(|&at| {
            self.library
                .games
                .get(at)
                .and_then(|g| g.path.file_name())
                .is_some_and(|n| n.to_string_lossy() == pinned_file.as_str())
        })
    }

    /// Opens the Versions & Core picker when a game has multiple versions or cores, or falls back
    /// to the game actions menu when there is only one version and one core.
    pub(crate) fn versions_or_actions(&mut self, at: (f32, f32)) {
        let cores = |g: &Group| SYSTEMS[g.system].cores.len();
        if self.chosen_group().is_some_and(|g| g.versions.len() > 1 || cores(g) > 1) {
            self.open_versions();
        } else {
            self.open_game_context(at);
        }
    }

    /// Whether `hit` holds gamepad focus in the active shell (`None` when focus falls back to the
    /// default element metadata in `inspect.rs`).
    pub(crate) fn shell_focus_of(&self, hit: Hit) -> Option<bool> {
        match self.theme.style {
            crate::theme::UiStyle::Forge01 => self.forge_focus_of(hit),
            crate::theme::UiStyle::Deck => self.deck_focus_of(hit),
            crate::theme::UiStyle::Folio => self.folio_focus_of(hit),
            crate::theme::UiStyle::Kart => self.kart_focus_of(hit),
        }
    }

    /// Universal gamepad shortcut handler shared by DECK, FOLIO, and future shells:
    /// `L1`/`R1` switch system tabs, `Select` opens `game_info`, `North` opens Search + OSK,
    /// `West` opens Versions/Actions, and `Start` opens Quick Menu.
    pub(crate) fn handle_common_pad_shortcut(
        &mut self,
        button: Button,
        has_game: bool,
        actions_at: (f32, f32),
    ) -> Option<Flow> {
        let tabs = self.tabs().len().max(1);
        match button {
            Button::L1 | Button::R1 => {
                if matches!(self.focus, FocusZone::Details(_)) {
                    self.focus = FocusZone::Games;
                }
                let next = if button == Button::L1 {
                    if self.wrap_navigation {
                        (self.tab + tabs - 1) % tabs
                    } else {
                        self.tab.saturating_sub(1)
                    }
                } else if self.wrap_navigation {
                    (self.tab + 1) % tabs
                } else {
                    (self.tab + 1).min(tabs - 1)
                };
                self.change_tab(next);
                Some(Flow::Stay)
            }
            Button::Select => {
                self.focus = FocusZone::Games;
                self.open_game_info();
                Some(Flow::Stay)
            }
            Button::North => {
                self.focus = FocusZone::Games;
                self.open_search(true);
                Some(Flow::Stay)
            }
            Button::West if has_game => {
                self.versions_or_actions(actions_at);
                Some(Flow::Stay)
            }
            Button::Start => {
                self.focus = FocusZone::Games;
                self.start_menu = Some(0);
                self.anim.on_overlay_open(self.gpu_accelerated);
                Some(Flow::Stay)
            }
            _ => None,
        }
    }

    /// Whether `hit` holds gamepad focus in the KART shell.
    pub(crate) fn kart_focus_of(&self, hit: Hit) -> Option<bool> {
        let f = self.focus;
        let nav = self.kart_nav;
        let tools_base = if nav.has_view_tabs { 4 } else { 1 };
        Some(match hit {
            Hit::Tab(i) => nav.has_deck && i < nav.deck_tabs && f == FocusZone::Sidebar(i),
            Hit::SetLayout(l) => {
                let slot = match l {
                    Layout::Tiles => 0,
                    Layout::Showcase => 1,
                    Layout::List => 2,
                    Layout::Compact => 3,
                };
                nav.has_view_tabs && f == FocusZone::TopBar(slot)
            }
            Hit::ViewCycle => !nav.has_view_tabs && f == FocusZone::TopBar(0),
            Hit::Search => {
                (nav.topbar_count >= 4 && f == FocusZone::TopBar(tools_base))
                    || (self.search.open && self.search.keys.is_none())
            }
            Hit::StartMenu => {
                let slot = if nav.topbar_count == 2 { 1 } else { tools_base + 1 };
                f == FocusZone::TopBar(slot)
            }
            Hit::Settings => nav.topbar_count >= 4 && f == FocusZone::TopBar(tools_base + 2),
            Hit::DetailPlay | Hit::DetailStream | Hit::DetailMultiStream => {
                return self.launch_hit_focused(hit);
            }
            Hit::Versions => f == FocusZone::Details(1),
            Hit::DetailFavorite => nav.details_max >= 2 && f == FocusZone::Details(2),
            Hit::DetailActions => {
                !nav.details_two_rows && nav.details_max >= 3 && f == FocusZone::Details(3)
            }
            Hit::DetailScrape => nav.details_two_rows && f == FocusZone::Details(3),
            Hit::DetailResearch => nav.details_two_rows && f == FocusZone::Details(4),
            Hit::DetailEdit => nav.details_two_rows && f == FocusZone::Details(5),
            _ => return None,
        })
    }

    /// KART gamepad navigation following the real rendered geometry
    /// (`TopBar` <-> `Details` / `Games` <-> `Sidebar` Console Switch Deck/Rail).
    fn press_kart(&mut self, button: Button) -> Option<Flow> {
        let nav = self.kart_nav;
        let count = self.visible().len();
        let has_game = count > 0;

        if let Some(flow) = self.handle_common_pad_shortcut(button, has_game, (340.0, 220.0)) {
            return Some(flow);
        }

        let active_deck_slot = self.tab.min(nav.deck_tabs.saturating_sub(1));

        match self.focus {
            FocusZone::Sidebar(idx) => {
                if !nav.has_deck || nav.deck_tabs == 0 {
                    self.focus = FocusZone::Games;
                    return Some(Flow::Stay);
                }
                let total = nav.deck_tabs;
                let cur = idx.min(total - 1);
                if nav.deck_vertical {
                    match button {
                        Button::Up if cur > 0 => self.focus = FocusZone::Sidebar(cur - 1),
                        Button::Down if cur + 1 < total => self.focus = FocusZone::Sidebar(cur + 1),
                        Button::Right => {
                            self.focus =
                                if has_game { FocusZone::Games } else { FocusZone::TopBar(0) };
                        }
                        Button::East => self.focus = FocusZone::Games,
                        Button::South => {
                            self.change_tab(cur);
                            self.focus = FocusZone::Games;
                        }
                        _ => {}
                    }
                } else {
                    match button {
                        Button::Left if cur > 0 => self.focus = FocusZone::Sidebar(cur - 1),
                        Button::Right if cur + 1 < total => {
                            self.focus = FocusZone::Sidebar(cur + 1)
                        }
                        Button::Up => {
                            if nav.has_mobile_dock {
                                self.focus = FocusZone::TopBar(0);
                            } else {
                                self.focus = FocusZone::Games;
                            }
                        }
                        Button::Down if nav.has_mobile_dock => self.focus = FocusZone::Games,
                        Button::East => self.focus = FocusZone::Games,
                        Button::South => {
                            self.change_tab(cur);
                            self.focus = FocusZone::Games;
                        }
                        _ => {}
                    }
                }
                Some(Flow::Stay)
            }
            FocusZone::TopBar(idx) => {
                let n = nav.topbar_count.max(1);
                let cur = idx.min(n - 1);
                match button {
                    Button::Left if cur > 0 => self.focus = FocusZone::TopBar(cur - 1),
                    Button::Left if nav.has_deck && nav.deck_vertical => {
                        self.focus = FocusZone::Sidebar(active_deck_slot);
                    }
                    Button::Right if cur + 1 < n => self.focus = FocusZone::TopBar(cur + 1),
                    Button::Down => {
                        if has_game && nav.has_details && nav.details_above {
                            self.focus = FocusZone::Details(0);
                        } else if nav.has_deck && !nav.deck_vertical && nav.has_mobile_dock {
                            self.focus = FocusZone::Sidebar(active_deck_slot);
                        } else {
                            self.focus = FocusZone::Games;
                        }
                    }
                    Button::East => self.focus = FocusZone::Games,
                    Button::South => {
                        if nav.has_view_tabs {
                            match cur {
                                0 => self.set_layout(Layout::Tiles),
                                1 => self.set_layout(Layout::Showcase),
                                2 => self.set_layout(Layout::List),
                                3 => self.set_layout(Layout::Compact),
                                4 => {
                                    self.focus = FocusZone::Games;
                                    self.open_search(true);
                                }
                                5 => {
                                    self.focus = FocusZone::Games;
                                    self.start_menu = Some(0);
                                    self.anim.on_overlay_open(self.gpu_accelerated);
                                }
                                _ => {
                                    self.focus = FocusZone::Games;
                                    self.wants_settings = true;
                                }
                            }
                        } else if nav.topbar_count == 2 {
                            match cur {
                                0 => self.cycle_layout(),
                                _ => {
                                    self.focus = FocusZone::Games;
                                    self.start_menu = Some(0);
                                    self.anim.on_overlay_open(self.gpu_accelerated);
                                }
                            }
                        } else {
                            match cur {
                                0 => self.cycle_layout(),
                                1 => {
                                    self.focus = FocusZone::Games;
                                    self.open_search(true);
                                }
                                2 => {
                                    self.focus = FocusZone::Games;
                                    self.start_menu = Some(0);
                                    self.anim.on_overlay_open(self.gpu_accelerated);
                                }
                                _ => {
                                    self.focus = FocusZone::Games;
                                    self.wants_settings = true;
                                }
                            }
                        }
                    }
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Launch(slot) => {
                let extra = self.extra_launch_count();
                if extra == 0 {
                    self.focus = FocusZone::Details(0);
                    return Some(Flow::Stay);
                }
                let slot = slot.clamp(1, extra);
                match button {
                    Button::Left => {
                        self.focus = if slot <= 1 {
                            FocusZone::Details(0)
                        } else {
                            FocusZone::Launch(slot - 1)
                        };
                    }
                    Button::Right => {
                        if slot < extra {
                            self.focus = FocusZone::Launch(slot + 1);
                        } else if nav.details_max >= 1 {
                            self.focus = FocusZone::Details(1);
                        }
                    }
                    Button::Up => {
                        self.focus =
                            if nav.details_below { FocusZone::Games } else { FocusZone::TopBar(0) };
                    }
                    Button::Down => {
                        if nav.details_two_rows && nav.details_max >= 3 {
                            self.focus = FocusZone::Details(3);
                        } else if nav.details_above {
                            self.focus = FocusZone::Games;
                        } else if nav.has_deck && !nav.deck_vertical && !nav.has_mobile_dock {
                            self.focus = FocusZone::Sidebar(active_deck_slot);
                        }
                    }
                    Button::East => self.focus = FocusZone::Games,
                    Button::South => {
                        self.focus = FocusZone::Games;
                        let mode = self.launch_slot_mode(slot);
                        return Some(self.launch_version(None, mode));
                    }
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Details(idx) => {
                let extra = self.extra_launch_count();
                let max = nav.details_max.min(5);
                let cur = idx.min(max);
                match button {
                    Button::Left => {
                        if nav.details_two_rows && cur == 3 {
                            self.focus = FocusZone::Games;
                        } else if cur == 1 && extra > 0 {
                            self.focus = FocusZone::Launch(extra);
                        } else if cur > 0 {
                            self.focus = FocusZone::Details(cur - 1);
                        } else if nav.details_right {
                            self.focus = FocusZone::Games;
                        } else if nav.has_deck && nav.deck_vertical {
                            self.focus = FocusZone::Sidebar(active_deck_slot);
                        }
                    }
                    Button::Right => {
                        if cur == 0 && extra > 0 {
                            self.focus = FocusZone::Launch(1);
                        } else if nav.details_two_rows {
                            if cur < 2 || (cur >= 3 && cur < max) {
                                self.focus = FocusZone::Details(cur + 1);
                            }
                        } else if cur < max {
                            self.focus = FocusZone::Details(cur + 1);
                        }
                    }
                    Button::Up => {
                        if nav.details_two_rows && cur >= 3 {
                            self.focus = FocusZone::Details(cur - 3);
                        } else if nav.details_below {
                            self.focus = FocusZone::Games;
                        } else {
                            self.focus = FocusZone::TopBar(0);
                        }
                    }
                    Button::Down => {
                        if nav.details_two_rows && cur < 3 {
                            self.focus = FocusZone::Details((cur + 3).min(max));
                        } else if nav.details_above {
                            self.focus = FocusZone::Games;
                        } else if nav.has_deck && !nav.deck_vertical && !nav.has_mobile_dock {
                            self.focus = FocusZone::Sidebar(active_deck_slot);
                        }
                    }
                    Button::East => self.focus = FocusZone::Games,
                    Button::South => {
                        self.focus = FocusZone::Games;
                        match cur {
                            0 => return Some(self.play_version(None)),
                            1 => self.versions_or_actions((340.0, 220.0)),
                            2 => self.toggle_favorite_chosen(),
                            3 if nav.details_two_rows => self.scrape_chosen(),
                            3 => self.open_game_context((340.0, 220.0)),
                            4 => self.open_research_modal(),
                            _ => self.open_edit_modal(),
                        }
                    }
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Games | FocusZone::Live => {
                if !has_game {
                    return match button {
                        Button::Up => {
                            self.focus = FocusZone::TopBar(0);
                            Some(Flow::Stay)
                        }
                        Button::Down
                            if nav.has_deck && !nav.deck_vertical && !nav.has_mobile_dock =>
                        {
                            self.focus = FocusZone::Sidebar(active_deck_slot);
                            Some(Flow::Stay)
                        }
                        Button::Left if nav.has_deck && nav.deck_vertical => {
                            self.focus = FocusZone::Sidebar(active_deck_slot);
                            Some(Flow::Stay)
                        }
                        Button::East => {
                            self.ask_to_quit();
                            Some(Flow::Stay)
                        }
                        _ => Some(Flow::Stay),
                    };
                }
                let (_, columns) = self.seen;
                let cols = columns.max(1);
                let up_zone = if nav.has_details && nav.details_above {
                    FocusZone::Details(0)
                } else if nav.has_deck && !nav.deck_vertical && nav.has_mobile_dock {
                    FocusZone::Sidebar(active_deck_slot)
                } else {
                    FocusZone::TopBar(0)
                };
                let down_zone = if nav.has_details && nav.details_below {
                    Some(FocusZone::Details(0))
                } else if nav.has_deck && !nav.deck_vertical && !nav.has_mobile_dock {
                    Some(FocusZone::Sidebar(active_deck_slot))
                } else {
                    None
                };

                if nav.horizontal_strip {
                    match button {
                        Button::Left if self.chosen == 0 && nav.has_deck && nav.deck_vertical => {
                            self.focus = FocusZone::Sidebar(active_deck_slot);
                        }
                        Button::Left => self.move_by(-1),
                        Button::Right => self.move_by(1),
                        Button::Up => self.focus = up_zone,
                        Button::Down if down_zone.is_some() => {
                            if let Some(z) = down_zone {
                                self.focus = z;
                            }
                        }
                        Button::South => return Some(self.play_version(None)),
                        Button::East if self.search.open || !self.search.query.is_empty() => {
                            self.close_search(true);
                        }
                        Button::East => self.ask_to_quit(),
                        _ => {}
                    }
                } else if matches!(self.layout, Layout::List | Layout::Compact) {
                    match button {
                        Button::Up if self.chosen == 0 => self.focus = up_zone,
                        Button::Up => self.move_by(-1),
                        Button::Down if self.chosen + 1 >= count => {
                            if let Some(z) = down_zone {
                                self.focus = z;
                            }
                        }
                        Button::Down => self.move_by(1),
                        Button::Left if nav.has_deck && nav.deck_vertical => {
                            self.focus = FocusZone::Sidebar(active_deck_slot);
                        }
                        Button::Right if nav.has_details && nav.details_right => {
                            self.focus = FocusZone::Details(0);
                        }
                        Button::South => return Some(self.play_version(None)),
                        Button::East if self.search.open || !self.search.query.is_empty() => {
                            self.close_search(true);
                        }
                        Button::East => self.ask_to_quit(),
                        _ => {}
                    }
                } else {
                    // Multi-column illuminated Rack shelves (Layout::Tiles).
                    match button {
                        Button::Left
                            if self.chosen.is_multiple_of(cols)
                                && nav.has_deck
                                && nav.deck_vertical =>
                        {
                            self.focus = FocusZone::Sidebar(active_deck_slot);
                        }
                        Button::Left => self.move_by(-1),
                        Button::Right
                            if ((self.chosen % cols == cols - 1) || self.chosen + 1 == count)
                                && nav.has_details
                                && nav.details_right =>
                        {
                            self.focus = FocusZone::Details(0);
                        }
                        Button::Right => self.move_by(1),
                        Button::Up if self.chosen < cols => self.focus = up_zone,
                        Button::Up => self.move_by(-(cols as isize)),
                        Button::Down => {
                            if self.chosen + cols < count {
                                self.move_by(cols as isize);
                            } else if self.chosen / cols + 1 < count.div_ceil(cols) {
                                self.select(count - 1);
                            } else if let Some(z) = down_zone {
                                self.focus = z;
                            }
                        }
                        Button::South => return Some(self.play_version(None)),
                        Button::East if self.search.open || !self.search.query.is_empty() => {
                            self.close_search(true);
                        }
                        Button::East => self.ask_to_quit(),
                        _ => {}
                    }
                }
                Some(Flow::Stay)
            }
            FocusZone::Filter(_) | FocusZone::Row(_) => {
                self.focus = FocusZone::Games;
                Some(Flow::Stay)
            }
        }
    }

    /// Whether `hit` holds gamepad focus in the FOLIO shell.
    pub(crate) fn folio_focus_of(&self, hit: Hit) -> Option<bool> {
        let f = self.focus;
        let nav = self.folio_nav;
        Some(match hit {
            Hit::ToggleSidebar => nav.rail_has_toggle && f == FocusZone::Sidebar(0),
            Hit::Tab(i) => {
                nav.has_rail && i < nav.rail_tabs && f == FocusZone::Sidebar(nav.rail_tab_slot(i))
            }
            Hit::Search => {
                (nav.has_rail && f == FocusZone::Sidebar(nav.rail_search_slot()))
                    || (!nav.has_rail && f == FocusZone::TopBar(1))
                    || (self.search.open && self.search.keys.is_none())
            }
            Hit::Settings => {
                (nav.has_rail && f == FocusZone::Sidebar(nav.rail_settings_slot()))
                    || (!nav.has_rail && f == FocusZone::TopBar(2))
            }
            Hit::SetLayout(l) => {
                let slot = match l {
                    Layout::Showcase => 0,
                    Layout::Tiles => 1,
                    Layout::List => 2,
                    Layout::Compact => 3,
                };
                nav.has_view_tabs && f == FocusZone::TopBar(slot)
            }
            Hit::ViewCycle => !nav.has_view_tabs && f == FocusZone::TopBar(0),
            Hit::StartMenu => {
                let slot = if nav.has_view_tabs {
                    4
                } else if nav.has_rail {
                    1
                } else {
                    3
                };
                f == FocusZone::TopBar(slot)
            }
            Hit::DetailPlay | Hit::DetailStream | Hit::DetailMultiStream => {
                return self.launch_hit_focused(hit);
            }
            Hit::DetailFavorite => f == FocusZone::Details(1),
            Hit::Versions => f == FocusZone::Details(2),
            Hit::DetailActions => f == FocusZone::Details(3),
            Hit::DetailScrape | Hit::DetailResearch | Hit::DetailEdit => false,
            _ => return None,
        })
    }

    /// FOLIO gamepad navigation following the real rendered geometry
    /// (`Sidebar` (Atelier Rail) <-> `TopBar` <-> `Details` (Spotlight/Hero/Dossier) <-> `Games`).
    fn press_folio(&mut self, button: Button) -> Option<Flow> {
        let nav = self.folio_nav;
        let count = self.visible().len();
        let has_game = count > 0;

        if let Some(flow) = self.handle_common_pad_shortcut(button, has_game, (340.0, 220.0)) {
            return Some(flow);
        }

        let active_rail_slot = nav.rail_tab_slot(self.tab.min(nav.rail_tabs.saturating_sub(1)));

        match self.focus {
            FocusZone::Sidebar(idx) => {
                if !nav.has_rail {
                    self.focus = FocusZone::Games;
                    return Some(Flow::Stay);
                }
                let total = nav.rail_total().max(1);
                let cur = idx.min(total - 1);
                match button {
                    Button::Up if cur > 0 => self.focus = FocusZone::Sidebar(cur - 1),
                    Button::Down if cur + 1 < total => self.focus = FocusZone::Sidebar(cur + 1),
                    Button::Right => {
                        if nav.rail_has_toggle && cur == 0 {
                            self.focus = FocusZone::TopBar(0);
                        } else if has_game {
                            self.focus = FocusZone::Games;
                        } else {
                            self.focus = FocusZone::TopBar(0);
                        }
                    }
                    Button::East => self.focus = FocusZone::Games,
                    Button::South => {
                        if nav.rail_has_toggle && cur == 0 {
                            self.sidebar_collapsed = !self.sidebar_collapsed;
                        } else if cur == nav.rail_search_slot() {
                            self.focus = FocusZone::Games;
                            self.open_search(true);
                        } else if cur == nav.rail_settings_slot() {
                            self.focus = FocusZone::Games;
                            self.wants_settings = true;
                        } else {
                            let tab_idx =
                                cur.saturating_sub(if nav.rail_has_toggle { 1 } else { 0 });
                            if tab_idx < nav.rail_tabs {
                                self.change_tab(tab_idx);
                            }
                        }
                    }
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::TopBar(idx) => {
                let n = nav.topbar_count.max(1);
                let cur = idx.min(n - 1);
                match button {
                    Button::Left if cur > 0 => self.focus = FocusZone::TopBar(cur - 1),
                    Button::Left if nav.has_rail => self.focus = FocusZone::Sidebar(0),
                    Button::Right if cur + 1 < n => self.focus = FocusZone::TopBar(cur + 1),
                    Button::Down => {
                        if has_game && nav.has_details && nav.details_above {
                            self.focus = FocusZone::Details(0);
                        } else {
                            self.focus = FocusZone::Games;
                        }
                    }
                    Button::East => self.focus = FocusZone::Games,
                    Button::South => {
                        if nav.has_view_tabs {
                            match cur {
                                0 => self.set_layout(Layout::Showcase),
                                1 => self.set_layout(Layout::Tiles),
                                2 => self.set_layout(Layout::List),
                                3 => self.set_layout(Layout::Compact),
                                _ => {
                                    self.focus = FocusZone::Games;
                                    self.start_menu = Some(0);
                                    self.anim.on_overlay_open(self.gpu_accelerated);
                                }
                            }
                        } else if nav.has_rail {
                            match cur {
                                0 => self.cycle_layout(),
                                _ => {
                                    self.focus = FocusZone::Games;
                                    self.start_menu = Some(0);
                                    self.anim.on_overlay_open(self.gpu_accelerated);
                                }
                            }
                        } else {
                            match cur {
                                0 => self.cycle_layout(),
                                1 => {
                                    self.focus = FocusZone::Games;
                                    self.open_search(true);
                                }
                                2 => {
                                    self.focus = FocusZone::Games;
                                    self.wants_settings = true;
                                }
                                _ => {
                                    self.focus = FocusZone::Games;
                                    self.start_menu = Some(0);
                                    self.anim.on_overlay_open(self.gpu_accelerated);
                                }
                            }
                        }
                    }
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Launch(slot) => {
                let extra = self.extra_launch_count();
                if extra == 0 {
                    self.focus = FocusZone::Details(0);
                    return Some(Flow::Stay);
                }
                let slot = slot.clamp(1, extra);
                match button {
                    Button::Left => {
                        self.focus = if slot <= 1 {
                            FocusZone::Details(0)
                        } else {
                            FocusZone::Launch(slot - 1)
                        };
                    }
                    Button::Right => {
                        if slot < extra {
                            self.focus = FocusZone::Launch(slot + 1);
                        } else if nav.details_max >= 1 {
                            self.focus = FocusZone::Details(1);
                        }
                    }
                    Button::Up => self.focus = FocusZone::TopBar(0),
                    Button::Down if nav.details_above => self.focus = FocusZone::Games,
                    Button::East => self.focus = FocusZone::Games,
                    Button::South => {
                        self.focus = FocusZone::Games;
                        let mode = self.launch_slot_mode(slot);
                        return Some(self.launch_version(None, mode));
                    }
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Details(idx) => {
                let extra = self.extra_launch_count();
                let max = nav.details_max.min(3);
                let cur = idx.min(max);
                match button {
                    Button::Left if cur == 1 && extra > 0 => {
                        self.focus = FocusZone::Launch(extra);
                    }
                    Button::Left if cur > 0 => self.focus = FocusZone::Details(cur - 1),
                    Button::Left if nav.details_right => self.focus = FocusZone::Games,
                    Button::Left if nav.has_rail => {
                        self.focus = FocusZone::Sidebar(active_rail_slot);
                    }
                    Button::Right if cur == 0 && extra > 0 => {
                        self.focus = FocusZone::Launch(1);
                    }
                    Button::Right if cur < max => self.focus = FocusZone::Details(cur + 1),
                    Button::Up => self.focus = FocusZone::TopBar(0),
                    Button::Down if nav.details_above => self.focus = FocusZone::Games,
                    Button::East => self.focus = FocusZone::Games,
                    Button::South => {
                        self.focus = FocusZone::Games;
                        match cur {
                            0 => return Some(self.play_version(None)),
                            1 => self.toggle_favorite_chosen(),
                            2 => self.versions_or_actions((340.0, 220.0)),
                            _ => self.open_game_context((340.0, 220.0)),
                        }
                    }
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Games | FocusZone::Live => {
                if !has_game {
                    return match button {
                        Button::Up => {
                            self.focus = FocusZone::TopBar(0);
                            Some(Flow::Stay)
                        }
                        Button::Left if nav.has_rail => {
                            self.focus = FocusZone::Sidebar(active_rail_slot);
                            Some(Flow::Stay)
                        }
                        Button::East => {
                            self.ask_to_quit();
                            Some(Flow::Stay)
                        }
                        _ => Some(Flow::Stay),
                    };
                }
                let (_, columns) = self.seen;
                let cols = columns.max(1);
                let up_zone = if nav.has_details && nav.details_above {
                    FocusZone::Details(0)
                } else {
                    FocusZone::TopBar(0)
                };
                if nav.horizontal_strip {
                    match button {
                        Button::Left if self.chosen == 0 && nav.has_rail => {
                            self.focus = FocusZone::Sidebar(active_rail_slot);
                        }
                        Button::Left => self.move_by(-1),
                        Button::Right => self.move_by(1),
                        Button::Up => self.focus = up_zone,
                        Button::South => return Some(self.play_version(None)),
                        Button::East if self.search.open || !self.search.query.is_empty() => {
                            self.close_search(true);
                        }
                        Button::East => self.ask_to_quit(),
                        _ => {}
                    }
                } else if matches!(self.layout, Layout::List | Layout::Compact) {
                    match button {
                        Button::Up if self.chosen == 0 => self.focus = up_zone,
                        Button::Up => self.move_by(-1),
                        Button::Down => self.move_by(1),
                        Button::Left if nav.has_rail => {
                            self.focus = FocusZone::Sidebar(active_rail_slot);
                        }
                        Button::Right if nav.has_details && nav.details_right => {
                            self.focus = FocusZone::Details(0);
                        }
                        Button::South => return Some(self.play_version(None)),
                        Button::East if self.search.open || !self.search.query.is_empty() => {
                            self.close_search(true);
                        }
                        Button::East => self.ask_to_quit(),
                        _ => {}
                    }
                } else {
                    // Multi-column gallery grid (Showcase desktop/mobile).
                    match button {
                        Button::Left if self.chosen.is_multiple_of(cols) && nav.has_rail => {
                            self.focus = FocusZone::Sidebar(active_rail_slot);
                        }
                        Button::Left => self.move_by(-1),
                        Button::Right => self.move_by(1),
                        Button::Up if self.chosen < cols => self.focus = up_zone,
                        Button::Up => self.move_by(-(cols as isize)),
                        Button::Down => {
                            if self.chosen + cols < count {
                                self.move_by(cols as isize);
                            } else if self.chosen / cols + 1 < count.div_ceil(cols) {
                                self.select(count - 1);
                            }
                        }
                        Button::South => return Some(self.play_version(None)),
                        Button::East if self.search.open || !self.search.query.is_empty() => {
                            self.close_search(true);
                        }
                        Button::East => self.ask_to_quit(),
                        _ => {}
                    }
                }
                Some(Flow::Stay)
            }
            FocusZone::Filter(_) | FocusZone::Row(_) => {
                self.focus = FocusZone::Games;
                Some(Flow::Stay)
            }
        }
    }

    /// Whether `hit` holds gamepad focus in the DECK shell.
    pub(crate) fn deck_focus_of(&self, hit: Hit) -> Option<bool> {
        let f = self.focus;
        let slim = self.deck_nav.is_slim_grid;
        Some(match hit {
            Hit::StartMenu => f == FocusZone::TopBar(5),
            Hit::Search => {
                f == FocusZone::TopBar(0) || (self.search.open && self.search.keys.is_none())
            }
            Hit::ViewCycle => f == FocusZone::TopBar(1),
            Hit::Settings => f == FocusZone::TopBar(2),
            Hit::FullscreenToggle => f == FocusZone::TopBar(3),
            Hit::DetailPlay | Hit::DetailStream | Hit::DetailMultiStream => {
                return self.launch_hit_focused(hit);
            }
            Hit::DetailFavorite => f == FocusZone::Details(1),
            Hit::Versions => !slim && f == FocusZone::Details(2),
            Hit::DetailActions => {
                if slim {
                    f == FocusZone::Details(2)
                } else {
                    f == FocusZone::Details(3)
                }
            }
            Hit::DetailScrape | Hit::DetailResearch | Hit::DetailEdit => false,
            _ => return None,
        })
    }

    /// DECK gamepad navigation following the actual rendered top-to-bottom geometry
    /// (`TopBar` <-> `Details` <-> `Games`) across all 4 layouts and desktop/mobile.
    fn press_deck(&mut self, button: Button) -> Option<Flow> {
        let nav = self.deck_nav;
        let count = self.visible().len();
        let has_game = count > 0;
        let mobile = self.is_mobile_mode();

        // Global shortcuts consistent across all zones.
        if let Some(flow) = self.handle_common_pad_shortcut(button, has_game, (260.0, 220.0)) {
            return Some(flow);
        }

        match self.focus {
            FocusZone::TopBar(idx) => {
                // Visual left-to-right order:
                // Brand/StartMenu(5), Search(0), ViewCycle(1), Settings(2), [Fullscreen(3)]
                let mut order = Vec::with_capacity(5);
                order.push(5usize);
                order.push(0);
                order.push(1);
                order.push(2);
                if !mobile {
                    order.push(3);
                }
                let pos = order.iter().position(|&o| o == idx).unwrap_or(1);
                match button {
                    Button::Left if pos > 0 => {
                        self.focus = FocusZone::TopBar(order[pos - 1]);
                    }
                    Button::Right if pos + 1 < order.len() => {
                        self.focus = FocusZone::TopBar(order[pos + 1]);
                    }
                    Button::Down => {
                        if has_game && nav.has_details {
                            self.focus = FocusZone::Details(0);
                        } else {
                            self.focus = FocusZone::Games;
                        }
                    }
                    Button::East => self.focus = FocusZone::Games,
                    Button::South => match idx {
                        5 => {
                            self.focus = FocusZone::Games;
                            self.start_menu = Some(0);
                            self.anim.on_overlay_open(self.gpu_accelerated);
                        }
                        0 => {
                            self.focus = FocusZone::Games;
                            self.open_search(true);
                        }
                        1 => self.cycle_layout(),
                        2 => {
                            self.focus = FocusZone::Games;
                            self.wants_settings = true;
                        }
                        3 => {
                            self.focus = FocusZone::Games;
                            self.wants_fullscreen = true;
                        }
                        _ => {}
                    },
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Launch(slot) => {
                if !has_game || !nav.has_details {
                    self.focus = FocusZone::Games;
                    return Some(Flow::Stay);
                }
                let extra = self.extra_launch_count();
                if extra == 0 {
                    self.focus = FocusZone::Details(0);
                    return Some(Flow::Stay);
                }
                let slot = slot.clamp(1, extra);
                match button {
                    Button::East => self.focus = FocusZone::Games,
                    Button::South => {
                        self.focus = FocusZone::Games;
                        let mode = self.launch_slot_mode(slot);
                        return Some(self.launch_version(None, mode));
                    }
                    // In two rows they are the first with Play, and all else is in the second.
                    Button::Left if slot > 1 => self.focus = FocusZone::Launch(slot - 1),
                    Button::Left => self.focus = FocusZone::Details(0),
                    Button::Right if slot < extra => self.focus = FocusZone::Launch(slot + 1),
                    Button::Right if nav.details_two_rows => {}
                    Button::Right if nav.details_max >= 1 => self.focus = FocusZone::Details(1),
                    Button::Down if nav.details_two_rows => {
                        self.focus = FocusZone::Details((slot + 1).min(nav.details_max));
                    }
                    Button::Up => self.focus = FocusZone::TopBar(0),
                    Button::Down => self.focus = FocusZone::Games,
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Details(idx) => {
                if !has_game || !nav.has_details {
                    self.focus = FocusZone::Games;
                    return Some(Flow::Stay);
                }
                let extra = self.extra_launch_count();
                let max = nav.details_max;
                let idx = idx.min(max);
                match button {
                    Button::East => self.focus = FocusZone::Games,
                    Button::South => {
                        self.focus = FocusZone::Games;
                        if nav.is_slim_grid {
                            match idx {
                                0 => return Some(self.play_version(None)),
                                1 => self.toggle_favorite_chosen(),
                                _ => self.open_game_context((260.0, 220.0)),
                            }
                        } else {
                            match idx {
                                0 => return Some(self.play_version(None)),
                                1 => self.toggle_favorite_chosen(),
                                2 => self.versions_or_actions((340.0, 220.0)),
                                _ => self.open_game_context((260.0, 220.0)),
                            }
                        }
                    }
                    _ if nav.details_two_rows && extra > 0 => match (button, idx) {
                        (Button::Right, 0) => self.focus = FocusZone::Launch(1),
                        (Button::Down, 0) => self.focus = FocusZone::Details(1.min(max)),
                        (Button::Up, 0) => self.focus = FocusZone::TopBar(0),
                        (Button::Up, 1) => self.focus = FocusZone::Details(0),
                        (Button::Up, _) => self.focus = FocusZone::Launch((idx - 1).min(extra)),
                        (Button::Left, 2..) => self.focus = FocusZone::Details(idx - 1),
                        (Button::Right, _) if idx < max => {
                            self.focus = FocusZone::Details(idx + 1);
                        }
                        (Button::Down, _) => self.focus = FocusZone::Games,
                        _ => {}
                    },
                    _ if nav.details_two_rows => match button {
                        Button::Left if idx == 1 => self.focus = FocusZone::Details(0),
                        Button::Left if idx == 3 => self.focus = FocusZone::Details(2),
                        Button::Right if idx == 0 && max >= 1 => {
                            self.focus = FocusZone::Details(1);
                        }
                        Button::Right if idx == 2 && max >= 3 => {
                            self.focus = FocusZone::Details(3);
                        }
                        Button::Up if idx <= 1 => self.focus = FocusZone::TopBar(0),
                        Button::Up if idx == 2 => self.focus = FocusZone::Details(0),
                        Button::Up => self.focus = FocusZone::Details(1.min(max)),
                        Button::Down if idx == 0 && max >= 2 => {
                            self.focus = FocusZone::Details(2);
                        }
                        Button::Down if idx == 1 && max >= 3 => {
                            self.focus = FocusZone::Details(3);
                        }
                        Button::Down => self.focus = FocusZone::Games,
                        _ => {}
                    },
                    Button::Left if idx == 1 && extra > 0 => {
                        self.focus = FocusZone::Launch(extra);
                    }
                    Button::Left if idx > 0 => self.focus = FocusZone::Details(idx - 1),
                    Button::Right if idx == 0 && extra > 0 => {
                        self.focus = FocusZone::Launch(1);
                    }
                    Button::Right if idx < max => self.focus = FocusZone::Details(idx + 1),
                    Button::Up => self.focus = FocusZone::TopBar(0),
                    Button::Down => self.focus = FocusZone::Games,
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Games | FocusZone::Live => {
                if !has_game {
                    return match button {
                        Button::Up => {
                            self.focus = FocusZone::TopBar(0);
                            Some(Flow::Stay)
                        }
                        _ => None,
                    };
                }
                let (_, columns) = self.seen;
                let cols = columns.max(1);
                let up_zone = if nav.has_details {
                    FocusZone::Details(if nav.details_two_rows && nav.details_max >= 2 {
                        2
                    } else {
                        0
                    })
                } else {
                    FocusZone::TopBar(0)
                };
                match self.layout {
                    Layout::Showcase | Layout::Compact => match button {
                        Button::Left => self.move_by(-1),
                        Button::Right => self.move_by(1),
                        Button::Up => self.focus = up_zone,
                        Button::Down => {}
                        Button::South => return Some(self.play_version(None)),
                        Button::East if self.search.open || !self.search.query.is_empty() => {
                            self.close_search(true);
                        }
                        Button::East => self.ask_to_quit(),
                        _ => {}
                    },
                    Layout::Tiles => match button {
                        Button::Left => self.move_by(-1),
                        Button::Right => self.move_by(1),
                        Button::Up if self.chosen < cols => self.focus = up_zone,
                        Button::Up => self.move_by(-(cols as isize)),
                        Button::Down => {
                            if self.chosen + cols < count {
                                self.move_by(cols as isize);
                            } else if self.chosen / cols + 1 < count.div_ceil(cols) {
                                self.select(count - 1);
                            }
                        }
                        Button::South => return Some(self.play_version(None)),
                        Button::East if self.search.open || !self.search.query.is_empty() => {
                            self.close_search(true);
                        }
                        Button::East => self.ask_to_quit(),
                        _ => {}
                    },
                    Layout::List => match button {
                        Button::Up if self.chosen == 0 => self.focus = up_zone,
                        Button::Up => self.move_by(-1),
                        Button::Down => self.move_by(1),
                        Button::South => return Some(self.play_version(None)),
                        Button::East if self.search.open || !self.search.query.is_empty() => {
                            self.close_search(true);
                        }
                        Button::East => self.ask_to_quit(),
                        _ => {}
                    },
                }
                Some(Flow::Stay)
            }
            FocusZone::Filter(_) | FocusZone::Row(_) | FocusZone::Sidebar(_) => {
                self.focus = FocusZone::Games;
                Some(Flow::Stay)
            }
        }
    }

    /// FORGE-01 `X`: the Versions & Core picker, or the game actions menu when there is only
    /// one version and one core to choose from.
    fn forge_versions_or_actions(&mut self) {
        let at = (self.forge_nav.more_at.0 as f32, self.forge_nav.more_at.1 as f32);
        self.versions_or_actions(at);
    }

    /// FORGE-01 gamepad navigation, following what the shell drew last frame
    /// ([`ForgeNav`]). Returns `None` to fall back to the shared handling.
    fn press_forge01(&mut self, button: Button) -> Option<Flow> {
        let nav = self.forge_nav;
        let tabs = self.tabs().len().max(1);
        let count = self.visible().len();
        let has_game = count > 0;
        // Buttons that act the same in every zone.
        match button {
            Button::L1 | Button::R1 => {
                if matches!(self.focus, FocusZone::Details(_) | FocusZone::Row(_)) {
                    self.focus = FocusZone::Games;
                }
                let next = if button == Button::L1 {
                    (self.tab + tabs - 1) % tabs
                } else {
                    (self.tab + 1) % tabs
                };
                self.change_tab(next);
                return Some(Flow::Stay);
            }
            Button::Select => {
                self.focus = FocusZone::Games;
                if self.chosen_group().is_some() {
                    self.info_overlay = Some(0);
                    self.detail_scroll = 0.0;
                    self.detail_max_scroll = 0.0;
                }
                return Some(Flow::Stay);
            }
            Button::North => {
                self.focus = FocusZone::Games;
                self.open_search(true);
                return Some(Flow::Stay);
            }
            Button::West if has_game => {
                self.forge_versions_or_actions();
                return Some(Flow::Stay);
            }
            Button::Start => {
                self.focus = FocusZone::Games;
                self.start_menu = Some(0);
                self.anim.on_overlay_open(self.gpu_accelerated);
                return Some(Flow::Stay);
            }
            _ => {}
        }
        let filter_home = FocusZone::Filter(self.stage_filter.min(FORGE_FILTERS.len() - 1));
        match self.focus {
            FocusZone::TopBar(idx) => {
                // Visual order: Search, View switch, START MENU, Settings. On a portrait phone the
                // search bar sits on its own row under the other three.
                let order = [0usize, 1, 3, 2];
                let pos = order.iter().position(|&o| o == idx).unwrap_or(0);
                let two_rows = nav.header_rows > 1;
                match button {
                    Button::Left if two_rows && idx == 0 => {}
                    Button::Right if two_rows && idx == 0 => {}
                    Button::Left if pos > 0 && !(two_rows && pos == 1) => {
                        self.focus = FocusZone::TopBar(order[pos - 1]);
                    }
                    Button::Right if pos + 1 < order.len() => {
                        self.focus = FocusZone::TopBar(order[pos + 1]);
                    }
                    Button::Down if two_rows && idx != 0 => self.focus = FocusZone::TopBar(0),
                    Button::Up if two_rows && idx == 0 => self.focus = FocusZone::TopBar(1),
                    Button::Down => {
                        self.focus = if nav.filters { filter_home } else { FocusZone::Games };
                    }
                    Button::South => match idx {
                        0 => {
                            self.focus = FocusZone::Games;
                            self.open_search(true);
                        }
                        1 => self.forge_cycle_layout(),
                        2 => {
                            self.focus = FocusZone::Games;
                            self.wants_settings = true;
                        }
                        _ => {
                            self.focus = FocusZone::Games;
                            self.start_menu = Some(0);
                            self.anim.on_overlay_open(self.gpu_accelerated);
                        }
                    },
                    Button::East => self.focus = FocusZone::Games,
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Filter(idx) => {
                let last = FORGE_FILTERS.len();
                match button {
                    Button::Left if idx > 0 => self.focus = FocusZone::Filter(idx - 1),
                    Button::Right if idx < last => self.focus = FocusZone::Filter(idx + 1),
                    Button::Up => {
                        self.focus = FocusZone::TopBar(0);
                    }
                    Button::Down => {
                        self.focus = if nav.shelf && nav.details_max > 0 && has_game {
                            FocusZone::Details(0)
                        } else {
                            FocusZone::Games
                        };
                    }
                    Button::South if idx < last => self.set_stage_filter(idx),
                    Button::South => self.cycle_sort(),
                    Button::East => self.focus = FocusZone::Games,
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Row(k) => {
                match button {
                    Button::Up if self.chosen == 0 => {
                        self.focus = if nav.filters { filter_home } else { FocusZone::TopBar(0) };
                    }
                    Button::Up => self.move_by(-1),
                    Button::Down if self.chosen + 1 >= count && nav.details_below => {
                        self.focus = FocusZone::Details(0);
                    }
                    Button::Down => self.move_by(1),
                    Button::Right if k == 0 => self.focus = FocusZone::Games,
                    Button::Right if nav.details_max > 0 && !nav.details_below && has_game => {
                        self.focus = FocusZone::Details(0);
                    }
                    Button::Left if k == 1 => self.focus = FocusZone::Games,
                    Button::South if k == 0 => self.toggle_favorite_chosen(),
                    Button::South => {
                        let at = (self.forge_nav.more_at.0 as f32, self.forge_nav.more_at.1 as f32);
                        self.open_game_context(at);
                    }
                    Button::East => self.focus = FocusZone::Games,
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Launch(slot) => {
                if !has_game || nav.details_max == 0 {
                    self.focus = FocusZone::Games;
                    return Some(Flow::Stay);
                }
                let extra = self.extra_launch_count();
                if extra == 0 {
                    self.focus = FocusZone::Details(0);
                    return Some(Flow::Stay);
                }
                let slot = slot.clamp(1, extra);
                let max = nav.details_max;
                match button {
                    Button::South => {
                        let mode = self.launch_slot_mode(slot);
                        return Some(self.launch_version(None, mode));
                    }
                    Button::East => self.focus = FocusZone::Games,
                    Button::Left => {
                        self.focus = if slot <= 1 {
                            FocusZone::Details(0)
                        } else {
                            FocusZone::Launch(slot - 1)
                        };
                    }
                    Button::Right => {
                        if slot < extra {
                            self.focus = FocusZone::Launch(slot + 1);
                        } else if !nav.details_two_rows && max >= 1 {
                            self.focus = FocusZone::Details(1);
                        }
                    }
                    Button::Down if nav.details_two_rows && max >= 1 => {
                        self.focus = FocusZone::Details(1);
                    }
                    Button::Down if max >= 5 => self.focus = FocusZone::Details(5),
                    Button::Down if nav.shelf => self.focus = FocusZone::Games,
                    Button::Up if nav.details_below => self.focus = FocusZone::Games,
                    Button::Up if nav.details_two_rows => self.focus = FocusZone::TopBar(1),
                    Button::Up if nav.shelf => {
                        self.focus = FocusZone::TopBar(0);
                    }
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Details(idx) => {
                if !has_game || nav.details_max == 0 {
                    self.focus = FocusZone::Games;
                    return Some(Flow::Stay);
                }
                let extra = self.extra_launch_count();
                let max = nav.details_max;
                let idx = idx.min(max);
                // The action row holds slots 0..=row_last; slot 5 (Re-search) sits below it.
                let row_last = max.min(4);
                match button {
                    Button::South => return Some(self.forge_detail_action(idx)),
                    Button::East => self.focus = FocusZone::Games,
                    _ if nav.details_two_rows => match button {
                        Button::Up if idx == 0 && !nav.details_below => {
                            self.focus = FocusZone::TopBar(1);
                        }
                        Button::Left if matches!(idx, 0 | 1 | 5) && !nav.details_below => {
                            self.focus =
                                if nav.row_actions { FocusZone::Row(1) } else { FocusZone::Games };
                        }
                        Button::Up if idx == 0 => self.focus = FocusZone::Games,
                        Button::Up if idx <= 4 => self.focus = FocusZone::Details(0),
                        Button::Up => self.focus = FocusZone::Details(row_last),
                        Button::Down if idx == 0 && max >= 1 => self.focus = FocusZone::Details(1),
                        Button::Down if (1..=4).contains(&idx) && max >= 5 => {
                            self.focus = FocusZone::Details(5);
                        }
                        Button::Right if idx == 0 && extra > 0 => {
                            self.focus = FocusZone::Launch(1);
                        }
                        Button::Left if (2..=4).contains(&idx) => {
                            self.focus = FocusZone::Details(idx - 1);
                        }
                        Button::Right if (1..row_last).contains(&idx) => {
                            self.focus = FocusZone::Details(idx + 1);
                        }
                        _ => {}
                    },
                    Button::Left if idx == 0 || idx == 5 => {
                        if !nav.details_below && !nav.shelf {
                            self.focus =
                                if nav.row_actions { FocusZone::Row(1) } else { FocusZone::Games };
                        }
                    }
                    Button::Left if idx == 1 && extra > 0 => {
                        self.focus = FocusZone::Launch(extra);
                    }
                    Button::Left => self.focus = FocusZone::Details(idx - 1),
                    Button::Right if idx == 0 && extra > 0 => {
                        self.focus = FocusZone::Launch(1);
                    }
                    Button::Right if idx < row_last => self.focus = FocusZone::Details(idx + 1),
                    Button::Down if idx <= 4 && max >= 5 => self.focus = FocusZone::Details(5),
                    Button::Down if nav.shelf => self.focus = FocusZone::Games,
                    Button::Up if idx == 5 => self.focus = FocusZone::Details(row_last),
                    Button::Up if nav.details_below => self.focus = FocusZone::Games,
                    Button::Up if nav.shelf => {
                        self.focus = if nav.filters { filter_home } else { FocusZone::TopBar(0) };
                    }
                    Button::Up => self.focus = FocusZone::TopBar(1),
                    _ => {}
                }
                Some(Flow::Stay)
            }
            FocusZone::Games | FocusZone::Live => {
                if !has_game {
                    return match button {
                        Button::Up => {
                            self.focus =
                                if nav.filters { filter_home } else { FocusZone::TopBar(0) };
                            Some(Flow::Stay)
                        }
                        _ => None,
                    };
                }
                let (_, columns) = self.seen;
                let cols = columns.max(1);
                let up_out = if nav.filters { filter_home } else { FocusZone::TopBar(0) };
                match self.layout {
                    _ if nav.shelf => match button {
                        Button::Left => self.move_by(-1),
                        Button::Right => self.move_by(1),
                        Button::Up if nav.details_max > 0 => self.focus = FocusZone::Details(0),
                        Button::Up => self.focus = up_out,
                        Button::Down => {}
                        _ => return None,
                    },
                    Layout::Tiles => match button {
                        Button::Left => self.move_by(-1),
                        Button::Right => self.move_by(1),
                        Button::Up if self.chosen < cols => self.focus = up_out,
                        Button::Up => self.move_by(-(cols as isize)),
                        Button::Down if self.chosen / cols + 1 >= count.div_ceil(cols) => {
                            if nav.details_max > 0 {
                                self.focus = FocusZone::Details(0);
                            }
                        }
                        Button::Down => {
                            let next = (self.chosen + cols).min(count - 1);
                            self.select(next);
                        }
                        _ => return None,
                    },
                    _ => match button {
                        Button::Up if self.chosen == 0 => self.focus = up_out,
                        Button::Up => self.move_by(-1),
                        Button::Down if self.chosen + 1 >= count => {
                            if nav.details_below && nav.details_max > 0 {
                                self.focus = FocusZone::Details(0);
                            }
                        }
                        Button::Down => self.move_by(1),
                        Button::Left if nav.row_actions => self.focus = FocusZone::Row(0),
                        Button::Right if nav.details_max > 0 && !nav.details_below => {
                            self.focus = FocusZone::Details(0);
                        }
                        Button::Right if nav.row_actions => self.focus = FocusZone::Row(1),
                        Button::Left | Button::Right => {}
                        _ => return None,
                    },
                }
                Some(Flow::Stay)
            }
            FocusZone::Sidebar(_) => {
                self.focus = FocusZone::Games;
                Some(Flow::Stay)
            }
        }
    }

    pub(crate) fn chosen_group(&self) -> Option<&Group> {
        self.visible().get(self.chosen).map(|&at| &self.groups[at])
    }

    pub(crate) fn entry(&self, at: usize) -> &Entry {
        &self.library.games[at]
    }

    /// Display name of an entry: honors player manual title edits first.
    pub(crate) fn display_name(&self, game: &Entry) -> String {
        if let (Some(meta), Some(identity)) = (&self.meta, &game.identity)
            && let Some(facts) = meta.facts(game.system, &identity.id)
            && let Some(t) = &facts.title
            && t.how == How::Player
        {
            return t.value.clone();
        }
        game.name()
    }

    /// Builds a [`meta::Game`] for a group if its chosen entry has been identified.
    fn meta_game_for(&self, group: &Group) -> Option<meta::Game> {
        let chosen = meta::Version::of(&self.library.games[group.chosen()])?;
        let mut versions = vec![chosen];
        for &v in group.versions.iter().skip(1) {
            if let Some(ver) = meta::Version::of(&self.library.games[v]) {
                versions.push(ver);
            }
        }
        Some(meta::Game { versions })
    }

    /// Manually scrapes the currently selected title.
    pub fn scrape_chosen(&mut self) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let Some(mgame) = self.meta_game_for(&group) else {
            let why = self.entry(group.chosen()).failed.clone();
            self.say(why.map_or_else(
                || "Still identifying game; try again in a moment".into(),
                |why| format!("It is not known what this file is: {why}"),
            ));
            return;
        };
        let name = self.display_name(self.entry(group.chosen()));
        if let Some(meta) = &mut self.meta {
            meta.scrape(vec![mgame], self.provider, false, name.clone());
            let provider = self.provider_of(Some(group.system));
            self.say(format!("Scraping \"{name}\" via {}...", provider.label()));
        }
    }

    /// Manually scrapes all games in `system` (or all systems if `None`).
    pub fn scrape_system(&mut self, system: Option<usize>, missing_only: bool) {
        let label = system.map_or_else(|| "Library".to_owned(), |s| SYSTEMS[s].label.to_owned());
        self.last_scan = system;
        let games: Vec<meta::Game> = self
            .groups
            .iter()
            .filter(|g| system.is_none_or(|s| g.system == s))
            .filter_map(|g| self.meta_game_for(g))
            .collect();
        if games.is_empty() {
            self.say(format!("No identified games in {label} yet"));
            return;
        }
        let count = games.len();
        if let Some(meta) = &mut self.meta {
            meta.scrape(games, self.provider, missing_only, label.clone());
            let provider = self.provider_of(system);
            self.say(format!("Scraping {count} games in {label} via {}...", provider.label()));
        }
    }

    /// The provider that games of `system` are asked of.
    fn provider_of(&self, system: Option<usize>) -> ProviderChoice {
        if system.is_some_and(|s| SYSTEMS[s].folder == crate::identify::ARCADE_FOLDER) {
            self.arcade_provider
        } else if system.is_some_and(|s| SYSTEMS[s].folder == crate::identify::NX2_FOLDER) {
            ProviderChoice::Igdb
        } else {
            self.provider
        }
    }

    /// Which provider arcade games are asked of from now on, and which pictures stand for one.
    pub fn set_arcade(&mut self, provider: ProviderChoice, art: meta::ArcadeArt) {
        (self.arcade_provider, self.arcade_art) = (provider, art);
        if let Some(meta) = &mut self.meta {
            meta.set_arcade(crate::system(crate::identify::ARCADE_FOLDER), provider, art);
        }
        self.last_want_seen = None;
        self.changed = true;
    }

    /// Fetches the pictures that now stand for the arcade games whose metadata is there.
    pub fn fetch_arcade_art(&mut self) {
        let Some(system) = crate::system(crate::identify::ARCADE_FOLDER) else { return };
        let games: Vec<meta::Game> = self
            .groups
            .iter()
            .filter(|g| g.system == system)
            .filter(|g| {
                let game = self.entry(g.chosen());
                self.facts_only_of(game).is_some_and(|f| f.description.is_some())
            })
            .filter_map(|g| self.meta_game_for(g))
            .collect();
        if let Some(meta) = &mut self.meta
            && !games.is_empty()
            && meta.online()
        {
            self.last_scan = Some(system);
            meta.scrape(games, self.provider, true, "arcade artwork");
        }
    }

    fn open_art_modal(&mut self, slot: ArtSlot) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let Some(mgame) = self.meta_game_for(&group) else {
            self.say("Still identifying game; try again in a moment");
            return;
        };
        let name = self.display_name(self.entry(group.chosen()));
        self.art_modal = Some(ArtModal::new(name, slot));
        self.context = None;
        self.edit_modal = None;
        if let Some(meta) = &mut self.meta {
            meta.browse_artwork(mgame, slot, None, None);
        }
        self.changed = true;
    }

    fn reload_art_modal(&mut self, slot: ArtSlot, sgdb_id: Option<u64>) {
        if let Some(modal) = &mut self.art_modal {
            modal.slot = slot;
            modal.loading = self.meta.is_some();
            modal.candidates.clear();
            modal.chosen = 0;
            modal.scroll_row = 0;
            modal.note = None;
            modal.local_path = None;
            modal.selected_sgdb_id = sgdb_id;
        }
        if let Some(group) = self.chosen_group().cloned()
            && let Some(mgame) = self.meta_game_for(&group)
            && let Some(meta) = &mut self.meta
        {
            meta.browse_artwork(mgame, slot, sgdb_id, None);
        }
        self.changed = true;
    }

    fn apply_art_choice(&mut self, choice: ArtChoice) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let Some(mgame) = self.meta_game_for(&group) else { return };
        let Some(slot) = self.art_modal.as_ref().map(|m| m.slot) else { return };
        let sgdb_id = self.art_modal.as_ref().and_then(|m| m.selected_sgdb_id);
        if let Some(meta) = &mut self.meta {
            meta.set_player_artwork(mgame.clone(), slot, choice.clone());
            // Refresh candidate active/override flags right away while keeping the modal open
            // so players can tweak Cover, Hero, and Logo in one smooth visit!
            meta.browse_artwork(mgame, slot, sgdb_id, None);
        }
        if let Some(modal) = &mut self.art_modal {
            match &choice {
                ArtChoice::Url(url) => {
                    for c in &mut modal.candidates {
                        c.is_current = c.url == *url;
                    }
                    modal.has_player_override = true;
                    modal.is_hidden = false;
                }
                ArtChoice::Hide => {
                    for c in &mut modal.candidates {
                        c.is_current = false;
                    }
                    modal.has_player_override = true;
                    modal.is_hidden = true;
                }
                ArtChoice::Reset => {
                    modal.has_player_override = false;
                    modal.is_hidden = false;
                }
                ArtChoice::LocalFile(_) | ArtChoice::Image(_) => {
                    modal.local_path = None;
                    modal.has_player_override = true;
                    modal.is_hidden = false;
                }
            }
        }
        self.changed = true;
    }

    /// Lets the player give a picture of their own: by its path, or in a browser, which has no
    /// paths, with its file picker.
    fn open_own_art(&mut self) {
        if cfg!(target_family = "wasm") {
            self.wants_art_file = self.art_modal.is_some();
        } else if let Some(modal) = &mut self.art_modal {
            modal.local_path = Some(String::new());
        }
    }

    /// Whether the player wants to give a picture of their own, which the host asks for and
    /// brings to [`Home::own_art`].
    pub fn take_wants_art_file(&mut self) -> bool {
        std::mem::take(&mut self.wants_art_file)
    }

    /// The picture that the player gave for the slot that is open: the bytes of its file.
    pub fn own_art(&mut self, bytes: Vec<u8>) {
        self.apply_art_choice(ArtChoice::Image(bytes));
    }

    fn apply_art_local_path(&mut self) {
        let Some(raw) = self.art_modal.as_ref().and_then(|m| m.local_path.clone()) else { return };
        let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
        if trimmed.is_empty() {
            self.say("Enter or paste a path to a PNG, JPG, or WebP image");
            return;
        }
        let expanded = if let Some(rest) = trimmed.strip_prefix("~/")
            && let Ok(home) = std::env::var("HOME")
        {
            PathBuf::from(home).join(rest)
        } else {
            PathBuf::from(trimmed)
        };
        if !expanded.is_file() {
            self.say(format!("Image file not found: {}", expanded.display()));
            return;
        }
        self.apply_art_choice(ArtChoice::LocalFile(expanded));
    }

    fn open_edit_modal(&mut self) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let entry = self.entry(group.chosen()).clone();
        let name = self.display_name(&entry);
        let facts = self
            .meta
            .as_ref()
            .zip(entry.identity.as_ref())
            .and_then(|(m, id)| m.facts(entry.system, &id.id));
        let list_pub = entry.title.filter(|t| !t.publisher.is_empty()).map(|t| t.publisher);
        self.edit_modal = Some(EditModal::new(&name, facts, list_pub));
        self.context = None;
        self.changed = true;
    }

    fn open_research_modal(&mut self) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let Some(mgame) = self.meta_game_for(&group) else {
            self.say("Still identifying game; try again in a moment");
            return;
        };
        let name = self.display_name(self.entry(group.chosen()));
        let providers = ProviderChoice::of_game(self.entry(group.chosen()));
        let chosen =
            if self.entry(group.chosen()).is_set() { self.arcade_provider } else { self.provider };
        let provider = if providers.contains(&chosen) { chosen } else { providers[0] };
        self.research_modal = Some(ResearchModal::new(name.clone(), provider, providers));
        self.context = None;
        if let Some(meta) = &mut self.meta {
            meta.search(mgame, name, provider);
        }
        self.changed = true;
    }

    fn trigger_research_query(&mut self) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let Some(mgame) = self.meta_game_for(&group) else { return };
        let Some(modal) = &mut self.research_modal else { return };
        modal.loading = true;
        modal.error = None;
        modal.results.clear();
        modal.chosen = 0;
        let query = modal.query.clone();
        let provider = modal.provider;
        if let Some(meta) = &mut self.meta {
            meta.search(mgame, query, provider);
        }
        self.changed = true;
    }

    fn apply_research_candidate(&mut self, index: usize) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let Some(mgame) = self.meta_game_for(&group) else { return };
        let Some(cand) = self.research_modal.as_ref().and_then(|m| m.results.get(index)).cloned()
        else {
            return;
        };
        let title = cand.title.clone();
        if let Some(meta) = &mut self.meta {
            meta.apply_candidate(mgame, cand);
        }
        self.research_modal = None;
        self.say(format!("Applied match \"{title}\""));
    }

    fn save_edit_modal(&mut self) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let Some(mgame) = self.meta_game_for(&group) else { return };
        let Some(modal) = self.edit_modal.take() else { return };
        if let Some(meta) = &mut self.meta {
            meta.save_player_edit(mgame, modal.edit);
        }
        self.say("Saved manual metadata edits");
    }

    fn reset_player_edits(&mut self) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let Some(mgame) = self.meta_game_for(&group) else { return };
        if let Some(meta) = &mut self.meta {
            meta.reset_player_edit(mgame);
        }
        self.edit_modal = None;
        self.context = None;
        self.say("Cleared manual edits for this title");
    }

    pub(crate) fn open_game_context(&mut self, at: (f32, f32)) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let entry = self.entry(group.chosen()).clone();
        let title = self.display_name(&entry);
        let has_versions = group.versions.len() > 1 || SYSTEMS[group.system].cores.len() > 1;
        let facts = self.facts_only_of(&entry);
        let has_edits =
            facts.as_ref().is_some_and(|f| f.matched.iter().any(|(_, how)| *how == How::Player));
        let has_description = facts
            .as_ref()
            .and_then(|f| f.description.as_ref())
            .is_some_and(|d| !d.value.trim().is_empty());
        let has_saves = crate::remote::id_of(&entry.path).is_some()
            && (self.permissions.allows_save_states() || self.permissions.allows_save_delete());
        let allow_curation = !self.kids_mode && self.permissions.allows_library_curation();
        let kids_state = self.can_manage_kids().then(|| self.is_group_kids(&group));
        self.context = Some(
            ContextMenu::for_game(
                at,
                title,
                has_versions,
                has_edits,
                has_saves,
                has_description,
                self.download_choice(&entry),
            )
            .with_access(allow_curation, kids_state),
        );
        self.changed = true;
    }

    /// Formats the chosen game's title, system, metadata facts, file details, and description into
    /// clean plain text suitable for copying to the system clipboard.
    #[must_use]
    pub fn format_chosen_game_info(&self) -> Option<String> {
        let group = self.chosen_group()?;
        let entry = self.entry(group.chosen());
        let display = self.display_name(entry);
        let sys = &SYSTEMS[entry.system];
        let facts = self.facts_only_of(entry);

        let mut out = String::new();
        out.push_str("Title: ");
        out.push_str(&display);
        out.push('\n');
        out.push_str("System: ");
        out.push_str(sys.name);
        out.push('\n');
        let tags = entry.tags();
        if !tags.is_empty() {
            out.push_str("Release: ");
            out.push_str(&tags);
            out.push('\n');
        }
        if group.versions.len() > 1 {
            out.push_str(&format!("Versions: {}\n", group.versions.len()));
        }
        let publisher_known = entry.title.is_some_and(|t| !t.publisher.is_empty());
        if let Some(t) = entry.title
            && !t.publisher.is_empty()
        {
            out.push_str("Publisher: ");
            out.push_str(t.publisher);
            out.push('\n');
        }
        if let Some(f) = &facts {
            for (k, v) in cards::lines(f, publisher_known) {
                out.push_str(k);
                out.push_str(": ");
                out.push_str(&v);
                out.push('\n');
            }
        }
        out.push_str("Identity: ");
        out.push_str(entry.id_kind.description());
        if let Some(id) = &entry.identity
            && !id.id.is_empty()
        {
            out.push_str(" (");
            out.push_str(&id.id);
            out.push(')');
        }
        out.push('\n');
        let file = entry.path.file_name().unwrap_or_default().to_string_lossy();
        if !file.is_empty() {
            out.push_str(&format!("File: {file} ({})\n", bytes(entry.size)));
        }
        if let Some(f) = &facts
            && let Some(desc) = &f.description
            && !desc.value.trim().is_empty()
        {
            out.push('\n');
            out.push_str(desc.value.trim());
            if let Some(credit) = cards::credit(f) {
                out.push('\n');
                out.push('(');
                out.push_str(&credit);
                out.push(')');
            }
            out.push('\n');
        }
        Some(out.trim_end().to_owned())
    }

    fn copy_text_to_clipboard(&mut self, text: String, label: &str) {
        self.last_copied = Some(text.clone());
        #[cfg(not(target_family = "wasm"))]
        {
            if forge_app::shell::write_clipboard(&text) {
                self.say(format!("Copied {label} to clipboard"));
            } else {
                self.pending_clipboard = Some(text);
                #[cfg(any(target_os = "android", target_os = "ios"))]
                self.say(format!("Copied {label} to clipboard"));
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                self.say(format!("Prepared {label} (no desktop clipboard helper found)"));
            }
        }
        #[cfg(target_family = "wasm")]
        {
            self.pending_clipboard = Some(text);
            self.say(format!("Copied {label} to clipboard"));
        }
    }

    /// Copies the chosen game's display title to the clipboard.
    pub fn copy_chosen_title(&mut self) {
        let Some(group) = self.chosen_group() else { return };
        let entry = self.entry(group.chosen());
        let title = self.display_name(entry);
        self.copy_text_to_clipboard(title, "title");
    }

    /// Copies the chosen game's description text to the clipboard.
    pub fn copy_chosen_description(&mut self) {
        let Some(group) = self.chosen_group() else { return };
        let entry = self.entry(group.chosen());
        let desc = self
            .facts_only_of(entry)
            .and_then(|f| f.description.as_ref().map(|d| d.value.trim().to_owned()))
            .filter(|d| !d.is_empty());
        match desc {
            Some(text) => self.copy_text_to_clipboard(text, "description"),
            None => self.say("No description available to copy"),
        }
    }

    /// Copies the chosen game's full title, metadata, and description to the clipboard.
    pub fn copy_chosen_info(&mut self) {
        let Some(text) = self.format_chosen_game_info() else { return };
        self.copy_text_to_clipboard(text, "game info");
    }

    /// Searches offline `assets/titles/*.tsv`, Neo Geo sets, and cached hub title lists for manual
    /// identification candidates on `system`.
    fn search_identify_candidates(&self, system: usize, query: &str) -> Vec<IdentifyCandidate> {
        let folder = SYSTEMS[system].folder;
        let mut out: Vec<IdentifyCandidate> = Vec::new();
        let mut seen_names: std::collections::HashSet<String> = std::collections::HashSet::new();

        for rec in crate::titles::search(folder, query, 60) {
            let mut sub_parts = Vec::new();
            let region = rec
                .title
                .release
                .split('-')
                .take_while(|tok| !tok.chars().all(|c| c.is_ascii_hexdigit()) || tok.len() < 7)
                .collect::<Vec<_>>()
                .join(" ");
            if !region.is_empty() {
                sub_parts.push(region.to_uppercase());
            }
            if !rec.title.publisher.is_empty() {
                sub_parts.push(rec.title.publisher.to_owned());
            }
            seen_names.insert(groups::plain(rec.title.name));
            out.push(IdentifyCandidate {
                id: rec.sha1.to_owned(),
                name: rec.title.name.to_owned(),
                subtitle: sub_parts.join("  \u{00b7}  "),
                title: Some(rec.title),
            });
        }

        for (hub_id, hub_name, hub_pub) in self.library.search_hub_titles(system, query, 60) {
            let plain = groups::plain(&hub_name);
            if !seen_names.insert(plain) {
                continue;
            }
            let subtitle = if hub_pub.is_empty() {
                "emuforge hub".to_owned()
            } else {
                format!("{hub_pub}  \u{00b7}  emuforge hub")
            };
            out.push(IdentifyCandidate { id: hub_id, name: hub_name, subtitle, title: None });
            if out.len() >= 60 {
                break;
            }
        }
        out
    }

    pub(crate) fn open_identify_modal(&mut self) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let entry = self.entry(group.chosen()).clone();
        if crate::remote::id_of(&entry.path).is_some() {
            self.say("Server games are identified on the server");
            return;
        }
        let (stem_name, _) = crate::library::file_name_parts(&entry.path);
        let query = if !stem_name.is_empty() { stem_name } else { entry.name() };
        let results = self.search_identify_candidates(entry.system, &query);
        let file_name = entry.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.identify_modal = Some(IdentifyModal {
            path: entry.path.clone(),
            system: entry.system,
            file_name,
            file_size: bytes(entry.size),
            current_kind: entry.id_kind,
            current_label: entry
                .identity
                .as_ref()
                .and_then(|i| i.label.clone())
                .or_else(|| entry.title.map(|t| t.name.to_owned())),
            query,
            typing: false,
            results,
            chosen: 0,
            footer_btn: None,
        });
        self.context = None;
        self.info_overlay = None;
        self.changed = true;
    }

    fn refresh_identify_results(&mut self) {
        let Some((system, query)) =
            self.identify_modal.as_ref().map(|m| (m.system, m.query.clone()))
        else {
            return;
        };
        let results = self.search_identify_candidates(system, &query);
        if let Some(modal) = &mut self.identify_modal {
            modal.results = results;
            modal.chosen = 0;
            if modal.results.is_empty() {
                modal.footer_btn = Some(0);
            }
        }
        self.changed = true;
    }

    fn apply_identify_candidate(&mut self, index: usize) {
        let Some((path, cand)) = self
            .identify_modal
            .as_ref()
            .and_then(|m| m.results.get(index).cloned().map(|c| (m.path.clone(), c)))
        else {
            return;
        };
        let name = cand.name.clone();
        if self.library.set_manual_identity(&path, cand.id, Some(cand.name), cand.title) {
            self.regroup_keeping(Some(path));
            self.say(format!("Identified as \"{name}\""));
        }
        self.identify_modal = None;
        self.changed = true;
    }

    fn deep_scan_chosen(&mut self) {
        let path =
            self.identify_modal.as_ref().map(|m| m.path.clone()).or_else(|| self.chosen_path());
        let Some(path) = path else { return };
        if crate::remote::id_of(&path).is_some() {
            self.say("Server games are identified on the server");
            return;
        }
        self.identify_modal = None;
        if self.library.deep_scan_file(&path) {
            self.say("Deep scanning file by content hash...");
        }
        self.changed = true;
    }

    fn clear_chosen_identity(&mut self) {
        let Some(path) = self.identify_modal.as_ref().map(|m| m.path.clone()) else { return };
        self.identify_modal = None;
        if self.library.clear_identity(&path) {
            self.regroup_keeping(Some(path));
            self.say("Cleared match; re-identifying file...");
        }
        self.changed = true;
    }

    /// Triggers a full content-hash deep scan of all games that are currently unidentified or
    /// filename-matched, returning how many files were queued.
    pub fn deep_scan_library(&mut self) -> usize {
        let queued = self.library.deep_scan_all();
        if queued > 0 {
            self.say(format!(
                "Deep scanning {} games by content hash...",
                crate::library::format_count(queued)
            ));
        } else {
            self.say("All games are already hash-verified or manually matched");
        }
        self.changed = true;
        queued
    }

    /// Handles clicks on the background scan/scrape notification strip (shared by Home and Settings).
    pub(crate) fn handle_scan_hit(&mut self, hit: ScanHit) {
        match hit {
            ScanHit::Again => self.scrape_system(self.last_scan, true),
            ScanHit::Close => {
                if let Some(meta) = &mut self.meta {
                    if meta.progress().is_some_and(|p| p.active) {
                        self.said = Some(("Scan cancelled".into(), Instant::now()));
                    }
                    meta.cancel_scrape();
                }
            }
        }
        self.changed = true;
    }

    fn run_context_action(&mut self, action: ContextAction) -> Flow {
        self.context = None;
        self.changed = true;
        match action {
            ContextAction::Play => return self.play_version(None),
            ContextAction::IdentifyGame => self.open_identify_modal(),
            ContextAction::DeepScanFile => self.deep_scan_chosen(),
            ContextAction::ScrapeTitle => self.scrape_chosen(),
            ContextAction::ResearchTitle => self.open_research_modal(),
            ContextAction::ChangeArtwork => self.open_art_modal(ArtSlot::Cover),
            ContextAction::EditMetadata => self.open_edit_modal(),
            ContextAction::CopyTitle => self.copy_chosen_title(),
            ContextAction::CopyDescription => self.copy_chosen_description(),
            ContextAction::CopyInfo => self.copy_chosen_info(),
            ContextAction::Versions => self.open_versions(),
            ContextAction::Saves => self.open_saves(),
            ContextAction::Download if self.downloading => self.wants_cancel = true,
            ContextAction::Download => self.wants_download = self.chosen_path(),
            ContextAction::ToggleKids => self.toggle_kids_chosen(),
            ContextAction::ResetEdits => self.reset_player_edits(),
            ContextAction::ScrapeSystemMissing(sys) => self.scrape_system(sys, true),
            ContextAction::ScrapeSystemAll(sys) => self.scrape_system(sys, false),
        }
        Flow::Stay
    }

    /// Whether a game can be downloaded to the own library, and whether one is now.
    fn download_choice(&self, entry: &Entry) -> Option<bool> {
        let can = !cfg!(target_family = "wasm")
            && crate::remote::id_of(&entry.path).is_some()
            && self.allows_download();
        can.then_some(self.downloading)
    }

    /// Asks the player something. The answer is in `answered`.
    pub fn ask(&mut self, question: Question) {
        self.quit_confirm = Some(false);
        self.question = Some(question);
        self.changed = true;
    }

    /// Whether the player is asked something.
    pub fn asks(&self) -> bool {
        self.question.is_some()
    }

    /// Takes the answer to a question: whether the app is to close, where that was the question.
    fn answer(&mut self, yes: bool) -> bool {
        self.quit_confirm = None;
        if self.question.take().is_some() {
            self.answered = Some(yes);
            return false;
        }
        yes
    }

    /// Opens the list of the chosen game's saves on the server.
    fn open_saves(&mut self) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let entry = self.entry(group.chosen()).clone();
        let Some(file) = crate::remote::id_of(&entry.path) else { return };
        let picker = SavePicker::new(file.to_owned(), self.display_name(&entry));
        self.save_asks.push(picker.ask());
        self.save_picker = Some(picker);
        self.anim.on_overlay_open(self.gpu_accelerated);
    }

    /// The gamepad on the light of the live rooms, which is over the top bar. Whether the press
    /// was for it.
    fn press_light(&mut self, button: Button) -> bool {
        // On a phone held upright, FORGE-01 has its search under the other buttons.
        let under = self.theme.style == crate::theme::UiStyle::Forge01
            && self.forge_nav.header_rows > 1
            && self.focus == FocusZone::TopBar(0);
        match self.focus {
            FocusZone::TopBar(_) if button == Button::Up && self.rooms.lit && !under => {
                self.focus = FocusZone::Live;
                true
            }
            FocusZone::Live if !self.rooms.lit => {
                // The last room ended.
                self.focus = FocusZone::Games;
                false
            }
            FocusZone::Live => {
                match button {
                    Button::South => self.rooms.show(),
                    Button::Down | Button::Left | Button::Right => {
                        self.focus = FocusZone::TopBar(0);
                    }
                    Button::East => self.focus = FocusZone::Games,
                    Button::Up => {}
                    _ => {
                        self.focus = FocusZone::Games;
                        return false;
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn save_flow(&mut self, flow: SaveFlow) {
        match flow {
            SaveFlow::Stay => {}
            SaveFlow::Close => self.save_picker = None,
            SaveFlow::Ask(ask) => self.save_asks.push(ask),
        }
        self.changed = true;
    }

    fn chosen_path(&self) -> Option<PathBuf> {
        self.chosen_group().map(|g| self.entry(g.chosen()).path.clone())
    }

    fn regroup(&mut self) {
        let path = self.chosen_path();
        self.regroup_keeping(path);
    }

    fn regroup_keeping(&mut self, path: Option<PathBuf>) {
        let meta = self.meta.as_ref();
        self.groups = groups::group_with(&self.library.games, &self.regions, |entry| {
            let id = &entry.identity.as_ref()?.id;
            meta?.group(entry.system, id).map(str::to_owned)
        });
        self.groups_gen = self.groups_gen.wrapping_add(1);
        self.last_want_seen = None;
        if let Some(path) = path
            && let Some(at) = self.visible().iter().position(|&g| {
                self.groups[g].versions.iter().any(|&v| self.library.games[v].path == path)
            })
        {
            self.chosen = at;
        }
        self.changed = true;
    }

    /// Says something in the bottom bar for a few seconds.
    pub fn say(&mut self, what: impl Into<String>) {
        self.said = Some((what.into(), Instant::now()));
        self.changed = true;
    }

    /// What a game from the server is started with. Its core has a folder of its own as one that
    /// plays here has: on a phone the folder over it has the app's own `settings.txt`.
    #[cfg(not(target_family = "wasm"))]
    fn stream_args(&self, file: &str, emulator: &str) -> Vec<OsString> {
        let mut args = vec![OsString::from(format!("server/{file}"))];
        if let Some(data) = &self.data {
            args.extend(["--data-dir".into(), data.join(emulator).into()]);
        }
        args
    }

    /// **Plays a game from the server**, in the window, with the room that it is in.
    #[cfg(not(target_family = "wasm"))]
    pub fn play_stream(
        &mut self,
        title: String,
        file: String,
        core: forge_app::standalone::Core,
        room: Option<crate::room_menu::RoomView>,
        playing: std::sync::Arc<crate::stream_play::Playing>,
    ) {
        self.in_game.set_context(crate::game_menu::MenuContext {
            frontend_data: self.frontend_data.clone(),
            android: self.data.is_some(),
            mobile_mode: self.mobile_mode,
            game_name: Some(title.clone()),
            started_at: Some(Instant::now()),
            streamed: true,
            ..Default::default()
        });
        let port: std::sync::Arc<dyn crate::room_menu::RoomPort> = playing.clone();
        playing.set_room(room.clone());
        self.in_game.set_room_port(room, Some(port));
        self.stream_bar = Some(crate::stream_play::NativeBar::new(
            playing.clone(),
            self.active_theme(),
            self.room_devices.clone(),
        ));
        {
            use crate::room_menu::RoomPort;
            if playing.hosting {
                playing.ask(forge_stream::room::ToRoom::Theme { lines: self.theme_lines() });
            }
            crate::core_settings::find_stream_decodes();
        }
        self.library.pause(true);
        if let Some(meta) = &self.meta {
            meta.pause(true);
        }
        self.rooms.left();
        self.playing = Some(title.clone());
        self.streaming = Some(playing);
        let args = self.stream_args(&file, core.emulator.name);
        self.game = Some(Game::new(core, args).with_ports(self.ports.clone()));
        self.changed = true;
    }

    /// The microphone and the camera for a room, when others were chosen in it since the last call.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn take_room_devices(&mut self) -> Option<(String, String)> {
        let chosen = self.stream_bar.as_mut()?.take_devices()?;
        self.room_devices.clone_from(&chosen);
        Some(chosen)
    }

    fn back_from(&mut self, failed: Option<String>) {
        // The room's games menu goes with the game it was over.
        if self.picker.take().is_some() {
            self.lib_cache.borrow_mut().vis_valid = false;
        }
        #[cfg(not(target_family = "wasm"))]
        if self.streaming.take().is_some() {
            self.in_game.set_room_port(None, None);
            self.stream_bar = None;
        }
        let playing = self.playing.take();
        // The game goes on with the disc that was in the drive, where its states are.
        #[cfg(not(target_family = "wasm"))]
        if let Some(disc) = self.in_game.disc_put_in() {
            self.library.played(disc);
        }
        self.library.pause(false);
        if let Some(meta) = &self.meta {
            meta.pause(false);
        }
        // In a browser the page plays it, and only its name is known here.
        let name = self.play.take().map(|play| play.name).or(playing);
        if let (Some(name), Some(why)) = (name, failed) {
            log::warn!(target: "app", "{name}: {why}");
            self.say(format!("{name}: {why}"));
        }
        self.regroup();
    }

    fn select(&mut self, at: usize) {
        self.changed = true;
        let count = self.visible().len();
        if count == 0 {
            self.chosen = 0;
            self.anim.scroll.snap(0.0);
            return;
        }
        let old = self.chosen;
        let next = at.min(count - 1);
        if next != old && self.gpu_accelerated {
            let (prev_blur, prev_hero, prev_logo) = self
                .chosen_group()
                .cloned()
                .map(|g| {
                    let entry = self.entry(g.chosen()).clone();
                    let (hero, logo, _, blur) = self.artwork_of(&entry);
                    (blur, hero, logo)
                })
                .unwrap_or((None, None, None));
            self.anim.on_focus_change(Some(old), prev_blur, prev_hero, prev_logo, true);
        }
        self.chosen = next;
        let (rows, columns) = self.seen;
        if self.is_horizontal_games_strip() {
            let vis = columns.max(1) as f32;
            let pos = self.chosen as f32;
            if pos < self.top {
                self.top = pos;
            } else if pos >= self.top + vis {
                self.top = (pos + 1.0 - vis).max(0.0);
            }
            self.anim.scroll.set_target(self.top, self.gpu_accelerated);
            return;
        }
        let row = (self.chosen / columns.max(1)) as f32;
        if row < self.top {
            self.top = row;
        } else if row >= self.top + rows as f32 {
            self.top = row + 1.0 - rows as f32;
        }
        self.anim.scroll.set_target(self.top, self.gpu_accelerated);
    }

    /// Whether the active shell and layout arrange games in a 1D horizontal strip where
    /// `self.top` indexes individual cards rather than vertical grid rows.
    #[must_use]
    pub(crate) fn is_horizontal_games_strip(&self) -> bool {
        match self.theme.style {
            crate::theme::UiStyle::Folio => self.layout == Layout::Tiles,
            crate::theme::UiStyle::Deck => {
                matches!(self.layout, Layout::Showcase | Layout::Compact)
            }
            crate::theme::UiStyle::Kart | crate::theme::UiStyle::Forge01 => {
                self.layout == Layout::Showcase
            }
        }
    }

    /// The letter that a game of the list is under: its name's first one, or `#`.
    fn letter_of(&self, at: usize) -> char {
        let Some(&group) = self.visible().get(at) else { return '#' };
        let name = self.entry(self.groups[group].chosen()).name();
        let first = name.chars().find(|c| c.is_alphanumeric()).filter(|c| c.is_alphabetic());
        first.and_then(|c| c.to_uppercase().next()).unwrap_or('#')
    }

    /// **Goes to the first game of the next letter**, or of the one before, and shows which it is.
    fn skip_letter(&mut self, forward: bool) {
        let count = self.visible().len();
        let here = self.letter_of(self.chosen);
        let start_of = |home: &Self, mut at: usize| {
            let letter = home.letter_of(at);
            while at > 0 && home.letter_of(at - 1) == letter {
                at -= 1;
            }
            at
        };
        let to = if forward {
            (self.chosen + 1..count).find(|&at| self.letter_of(at) != here)
        } else {
            (0..self.chosen)
                .rev()
                .find(|&at| self.letter_of(at) != here)
                .map(|at| start_of(self, at))
        };
        // In the first or the last letter, it goes to that end of the list.
        self.select(to.unwrap_or(if forward { count - 1 } else { 0 }));
        self.focus = FocusZone::Games;
        self.letter = Some((self.letter_of(self.chosen), Instant::now()));
        self.changed = true;
    }

    /// Shows the letter that was just skipped to, large and for a moment.
    pub(crate) fn draw_letter(&mut self, canvas: &mut Canvas<'_>, safe: Rect, u: f32) {
        self.letter = self.letter.filter(|(_, at)| at.elapsed() < LETTER);
        let Some((letter, _)) = self.letter.filter(|_| !self.has_modal()) else { return };
        let c = self.theme.colours;
        let side = 148.0 * u;
        let x = safe.x + (safe.w - side) * 0.5;
        let r = Rect::new(x, safe.y + (safe.h - side) * 0.5, side, side);
        canvas.rounded(r, 26.0 * u, c.panel.alpha(236));
        canvas.outline(r, 26.0 * u, 2.5 * u, c.accent);
        let size = 92.0 * u;
        let at = (r.x + side * 0.5, r.y + side * 0.5 + size * 0.36);
        self.text.draw_centred(canvas, at, &letter.to_string(), size, Face::Bold, c.accent);
    }

    fn move_by(&mut self, by: isize) {
        let count = self.visible().len() as isize;
        if count > 0 {
            self.select((self.chosen as isize + by).clamp(0, count - 1) as usize);
        }
    }

    fn change_tab(&mut self, tab: usize) {
        let path = self.chosen_group().map(|g| self.entry(g.chosen()).path.clone());
        let max_tab = self.tabs().len().saturating_sub(1);
        self.tab = tab.min(max_tab);
        self.tabs_follow = true;
        self.top = 0.0;
        self.games_over.reset();
        self.refresh_theme();
        let at = path.and_then(|path| {
            self.visible().iter().position(|&g| self.entry(self.groups[g].chosen()).path == path)
        });
        self.chosen = 0;
        self.anim.scroll.snap(0.0);
        self.select(at.unwrap_or(0));
        self.anim.view_fade.trigger(self.gpu_accelerated);
    }

    fn play_version(&mut self, version: Option<usize>) -> Flow {
        self.launch_version(version, LaunchMode::Local)
    }

    fn launch_version(&mut self, version: Option<usize>, mode: LaunchMode) -> Flow {
        let Some(group) = self.chosen_group() else { return Flow::Stay };
        if self.picker_open() {
            // The room's games menu: the game chosen is the room's next, on the server.
            let at = version.and_then(|v| group.versions.get(v).copied()).unwrap_or(group.chosen());
            let id = crate::remote::id_of(&self.entry(at).path).map(str::to_owned).or_else(|| {
                let group = self.chosen_group()?.clone();
                group
                    .versions
                    .iter()
                    .find_map(|&v| crate::remote::id_of(&self.entry(v).path).map(str::to_owned))
            });
            match id.filter(|id| {
                self.picker.as_ref().is_some_and(|p| p.ids.contains(id)) && self.picker_open()
            }) {
                Some(id) => {
                    if let Some(picker) = &mut self.picker {
                        picker.picked = Some(id);
                    }
                }
                None => self.say("This version is not on the server".to_owned()),
            }
            let _ = mode;
            return Flow::Stay;
        }
        let group_clone = group.clone();
        let at = if let Some(v) = version {
            group_clone.versions.get(v).copied().unwrap_or_else(|| group_clone.chosen())
        } else if group_clone.versions.len() > 1 {
            if let Some(pin_idx) = self.pinned_version_index(&group_clone) {
                group_clone.versions.get(pin_idx).copied().unwrap_or_else(|| group_clone.chosen())
            } else if self.ask_version_on_launch {
                self.open_versions_for_launch(mode);
                return Flow::Stay;
            } else {
                group_clone.chosen()
            }
        } else {
            group_clone.chosen()
        };
        let entry_snapshot = self.entry(at).clone();
        let game = &entry_snapshot;
        let play = Play { system: game.system, path: game.path.clone(), name: game.name() };
        let known_title = game.title;
        let fallback_tags = game.tags();
        let fallback_id = game.identity.as_ref().map(|i| i.id.clone());
        let player = crate::games::player_for(play.system, &play.path);
        #[cfg(target_family = "wasm")]
        {
            let _ = fallback_id;
            let has_local = crate::cores::loaded(&player.name()).is_some_and(|c| c.is_playable());
            let effective_mode = if matches!(mode, LaunchMode::Stream | LaunchMode::MultiStream) {
                mode
            } else if !has_local {
                if self.server_streaming {
                    LaunchMode::Stream
                } else {
                    self.versions = None;
                    self.say(format!("{} has no browser core available yet", player.name()));
                    return Flow::Stay;
                }
            } else {
                LaunchMode::Local
            };
            self.versions = None;
            self.context = None;
            self.search.open = false;
            self.search.keys = None;
            self.library.played(&play.path);
            self.playing = Some(play.name.clone());
            let (title_id, game_name, release) = match known_title {
                Some(t) => (t.id.to_owned(), t.name.to_owned(), Some(t.release.to_owned())),
                None => {
                    let slug = crate::report::slugify_title(&play.name);
                    (slug, play.name.clone(), (!fallback_tags.is_empty()).then_some(fallback_tags))
                }
            };
            let (hero, logo, cover, _) = self.artwork_of(&entry_snapshot);
            let stage =
                self.facts_only_of(&entry_snapshot).and_then(|f| f.stage.as_ref().map(|s| s.0));
            let discs: Vec<_> = (self.discs_of(&entry_snapshot.path).into_iter())
                .map(|(name, path)| crate::game_menu::DiscChoice { name, path, fetch: None })
                .collect();
            let disc = discs.iter().position(|d| d.path == entry_snapshot.path).unwrap_or(0);
            self.in_game.set_context(crate::game_menu::MenuContext {
                system_idx: Some(play.system),
                frontend_data: self.frontend_data.clone(),
                android: false,
                mobile_mode: self.mobile_mode,
                title_id: Some(title_id),
                game_name: Some(game_name),
                release,
                stage: stage.map(crate::report::CompatStage::of),
                started_at: Some(Instant::now()),
                hero,
                logo,
                cover,
                discs,
                disc,
                streamed: matches!(effective_mode, LaunchMode::Stream | LaunchMode::MultiStream),
            });
            self.pending_launch = Some((
                play.system,
                player.name(),
                play.path.to_string_lossy().into_owned(),
                play.name,
                effective_mode,
            ));
            self.changed = true;
            return Flow::Stay;
        }
        #[cfg(not(target_family = "wasm"))]
        {
            if matches!(mode, LaunchMode::Stream | LaunchMode::MultiStream) {
                self.versions = None;
                let Some(id) = crate::remote::id_of(&play.path).map(str::to_owned) else {
                    self.say("Only a server's games play from the server");
                    return Flow::Stay;
                };
                self.context = None;
                self.say(format!("Starting {} on the server...", play.name));
                self.wants_stream = Some(crate::stream_play::Ask {
                    game_id: id,
                    file: play
                        .path
                        .file_name()
                        .map_or_else(String::new, |f| f.to_string_lossy().into_owned()),
                    title: play.name,
                    listed: mode == LaunchMode::MultiStream,
                    stream_settings: serde_json::Map::new(),
                });
                return Flow::Stay;
            }
            let core = match player.core() {
                Ok(core) => core,
                Err(why) => {
                    self.versions = None;
                    self.say(format!("{}: {why}", player.name()));
                    return Flow::Stay;
                }
            };
            let mut play = play;
            if crate::remote::id_of(&play.path).is_some() {
                let Some(here) = self.game_here.take() else {
                    self.versions = None;
                    self.context = None;
                    self.say(format!("Getting {}...", play.name));
                    self.wants_game = Some(play.path);
                    return Flow::Stay;
                };
                play.path = here;
            }
            self.versions = None;
            self.context = None;
            self.search.open = false;
            self.search.keys = None;
            self.library.played(&entry_snapshot.path);
            self.library.pause(true);
            if let Some(meta) = &self.meta {
                meta.pause(true);
            }
            self.playing = Some(play.name.clone());
            self.changed = true;
            let mut args: Vec<OsString> = vec![play.path.clone().into()];
            let data = self.data.as_ref().map(|data| data.join(core.emulator.name));
            if let Some(data) = data.or_else(|| player.data_dir()) {
                args.extend(["--data-dir".into(), data.into()]);
            }
            if self.control {
                args.push("--control".into());
            }
            log::info!(target: "app", "{}: {}", core.emulator.name, play.path.display());
            let sys_folder = SYSTEMS[play.system].folder;
            let core_ident = crate::cores::loaded(core.emulator.name)
                .and_then(|found| found.identify(&play.path).ok());
            let resolved_title = known_title.or_else(|| {
                core_ident
                    .as_ref()
                    .and_then(|ident| crate::titles::find(sys_folder, &ident.id))
                    .or_else(|| {
                        fallback_id.as_deref().and_then(|id| crate::titles::find(sys_folder, id))
                    })
            });
            let (title_id, game_name, release) = if let Some(t) = resolved_title {
                (Some(t.id.to_owned()), Some(t.name.to_owned()), Some(t.release.to_owned()))
            } else if sys_folder == "xbox" {
                let id = core_ident.as_ref().map(|i| i.id.clone()).or(fallback_id);
                let rel = core_ident
                    .as_ref()
                    .and_then(|i| i.version.clone().or_else(|| i.region.clone()))
                    .or_else(|| (!fallback_tags.is_empty()).then_some(fallback_tags));
                (id, Some(play.name.clone()), rel)
            } else {
                let slug = crate::report::slugify_title(&play.name);
                let rel = core_ident
                    .as_ref()
                    .and_then(|i| match (i.region.as_deref(), i.version.as_deref()) {
                        (Some(r), Some(v)) if !r.is_empty() && !v.is_empty() => {
                            Some(format!("{r}-{v}"))
                        }
                        (Some(r), _) if !r.is_empty() => Some(r.to_owned()),
                        (_, Some(v)) if !v.is_empty() => Some(v.to_owned()),
                        _ => None,
                    })
                    .or_else(|| (!fallback_tags.is_empty()).then_some(fallback_tags));
                (Some(slug), Some(play.name.clone()), rel)
            };
            let game_key =
                title_id.as_deref().filter(|id| !id.is_empty()).map(str::to_owned).unwrap_or_else(
                    || crate::report::slugify_title(game_name.as_deref().unwrap_or(&play.name)),
                );
            let core_dir = crate::core_settings::core_data_dir(
                &self.frontend_data,
                self.data.is_some(),
                core.emulator.name,
            );
            let profile_store = crate::core_settings::CoreProfileStore::load(
                &self.frontend_data,
                core.emulator.name,
            );
            let resolved_profile = profile_store.resolve_for_game(&game_key);
            let launch_settings = crate::core_settings::resolve_launch_settings(
                core.emulator,
                Some(&core_dir),
                &resolved_profile,
            );
            let launch_controls =
                crate::core_settings::resolve_launch_controls(&resolved_profile, Some(&core_dir));
            let launch_touch = crate::core_settings::resolve_launch_touch(
                &resolved_profile,
                &self.frontend_data,
                sys_folder,
            );
            let (art_hero, art_logo, art_cover, _) = self.artwork_of(&entry_snapshot);
            let mut discs = std::mem::take(&mut self.discs_here);
            if crate::remote::id_of(&entry_snapshot.path).is_none() {
                let local = |(name, path)| crate::game_menu::DiscChoice { name, path, fetch: None };
                let named = crate::library::playlist_discs(&entry_snapshot.path);
                let found = named.unwrap_or_else(|| self.discs_of(&entry_snapshot.path));
                discs = found.into_iter().map(local).collect();
            }
            let disc = discs.iter().position(|d| d.path == entry_snapshot.path).unwrap_or(0);
            self.in_game.set_context(crate::game_menu::MenuContext {
                system_idx: Some(play.system),
                frontend_data: self.frontend_data.clone(),
                android: self.data.is_some(),
                mobile_mode: self.mobile_mode,
                title_id,
                game_name,
                release,
                stage: None,
                started_at: Some(std::time::Instant::now()),
                hero: art_hero,
                logo: art_logo,
                cover: art_cover,
                discs,
                disc,
                streamed: false,
            });
            self.game = Some(
                Game::new(core, args)
                    .with_ports(self.ports.clone())
                    .with_settings(launch_settings)
                    .with_controls_text(launch_controls)
                    .with_touch_layout(Some(launch_touch))
                    .with_managed_settings(true),
            );
            self.play = Some(play);
            Flow::Stay
        }
    }

    fn open_versions(&mut self) {
        self.open_versions_for_launch(LaunchMode::Local);
    }

    fn open_versions_for_launch(&mut self, mode: LaunchMode) {
        let cores = |g: &Group| SYSTEMS[g.system].cores.len();
        let Some(group) = self.chosen_group().cloned() else { return };
        if group.versions.len() > 1 || cores(&group) > 1 {
            let pinned = self.pinned_version_index(&group);
            self.versions = Some(pinned.unwrap_or(0));
            self.versions_pin_checked = pinned.is_some();
            self.versions_focus_checkbox = false;
            self.versions_launch_mode = mode;
            self.anim.on_overlay_open(self.gpu_accelerated);
            self.changed = true;
        }
    }

    fn launch_chosen_version_from_picker(&mut self, line: usize) -> Flow {
        let mode = self.versions_launch_mode;
        if let Some(group) = self.chosen_group().cloned()
            && group.versions.len() > 1
            && let Some(&entry_at) = group.versions.get(line)
        {
            let key = favorite_key(group.system, &group.plain);
            let file_name = self
                .entry(entry_at)
                .path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if self.versions_pin_checked {
                if !file_name.is_empty()
                    && self.pinned_versions.get(&key).map(String::as_str)
                        != Some(file_name.as_str())
                {
                    self.pinned_versions.insert(key, file_name);
                    self.pinned_versions_changed = true;
                    self.say("Pinned version for future launches");
                }
            } else if self.pinned_versions.remove(&key).is_some() {
                self.pinned_versions_changed = true;
            }
        }
        self.versions_focus_checkbox = false;
        self.launch_version(Some(line), mode)
    }

    fn next_core(&mut self, version: usize, by: isize) {
        let Some(group) = self.chosen_group() else { return };
        let Some(&at) = group.versions.get(version) else { return };
        let (system, path) = (group.system, self.entry(at).path.clone());
        let cores = &SYSTEMS[system].cores;
        let now = crate::games::player_for(system, &path).name();
        let place = cores.iter().position(|c| c.name() == now).unwrap_or(0) as isize;
        let next = cores[(place + by).rem_euclid(cores.len() as isize) as usize].name();
        crate::games::choose(system, &path, Some(&next), false);
        self.changed = true;
    }

    fn open_search(&mut self, on_screen: bool) {
        self.versions = None;
        self.context = None;
        self.search.open = true;
        // Asked for again, the system's keyboard comes back after it was closed.
        self.asked_keyboard += 1;
        self.search.keys = (on_screen && !self.system_keyboard).then_some((0, 0));
        self.anim.on_overlay_open(self.gpu_accelerated);
        self.changed = true;
    }

    fn close_search(&mut self, clear: bool) {
        self.search.open = false;
        self.search.keys = None;
        if clear {
            self.search.query.clear();
        }
        self.top = 0.0;
        self.select(0);
    }

    fn type_text(&mut self, text: &str) {
        if self.search.query.chars().count() < 40 {
            self.search.query.push_str(text);
        }
        self.top = 0.0;
        self.select(0);
    }

    fn delete(&mut self) {
        if self.search.query.pop().is_none() {
            self.close_search(true);
        } else {
            self.select(0);
        }
    }

    pub(crate) fn key_at(row: usize, unit: u32) -> (usize, Key) {
        let keys = keyboard();
        let mut start = 0;
        for (at, &(key, width)) in keys[row].iter().enumerate() {
            if unit < start + width {
                return (at, key);
            }
            start += width;
        }
        let last = keys[row].len() - 1;
        (last, keys[row][last].0)
    }

    fn press_key(&mut self, key: Key) {
        match key {
            Key::Char(c) => self.type_text(&c.to_lowercase().to_string()),
            Key::Space => {
                if !self.search.query.is_empty() && !self.search.query.ends_with(' ') {
                    self.type_text(" ");
                }
            }
            Key::Delete => self.delete(),
            Key::Done => self.close_search(false),
        }
    }

    fn move_key(&mut self, button: Button) {
        let Some((row, unit)) = self.search.keys else { return };
        let keys = keyboard();
        let (at, _) = Self::key_at(row, unit);
        let starts: Vec<u32> = keys[row]
            .iter()
            .scan(0, |start, &(_, width)| Some(std::mem::replace(start, *start + width)))
            .collect();
        let middle = starts[at] + keys[row][at].1 / 2;
        self.search.keys = Some(match button {
            Button::Left => (row, starts[(at + starts.len() - 1) % starts.len()]),
            Button::Right => (row, starts[(at + 1) % starts.len()]),
            Button::Up => ((row + keys.len() - 1) % keys.len(), middle),
            Button::Down => ((row + 1) % keys.len(), middle),
            _ => (row, unit),
        });
    }

    pub(crate) fn unit((width, height): (f32, f32)) -> f32 {
        (height / 720.0).min(width / 960.0).max(0.6)
    }

    /// Catches active inertial flings when a finger touches down so a coasting list stops
    /// immediately under the thumb while preserving momentum for chained flicks.
    pub fn touch_down(&mut self) {
        self.games_over.touch_down();
        self.tabs_over.touch_down();
        self.detail_over.touch_down();
        self.systems_sheet_over.touch_down();
    }

    /// Stops any active inertial flings (e.g. on tap or gamepad navigation).
    pub fn stop_flings(&mut self) {
        self.games_over.stop_fling();
        self.tabs_over.stop_fling();
        self.detail_over.stop_fling();
        self.systems_sheet_over.stop_fling();
    }

    pub(crate) fn is_mobile_mode(&self) -> bool {
        self.mobile_mode || self.touch || self.display.touch
    }

    pub(crate) fn typing_active(&self) -> bool {
        <Self as View>::typing(self)
    }

    pub(crate) fn draw_all(&mut self, canvas: &mut Canvas<'_>) {
        let fm = crate::mobile::FrameMetrics::compute(
            canvas.size(),
            self.display,
            self.touch || self.mobile_mode,
        );
        let fm = live_rooms::reserve_strip(self, fm);
        self.text.set_least(fm.least_text());
        if fm.mobile {
            self.draw_mobile(canvas, fm);
            return;
        }
        crate::shells::draw_desktop(self, canvas);
    }

    /// Touch-first responsive layout for phones and small/touch screens (portrait & landscape).
    fn draw_mobile(&mut self, canvas: &mut Canvas<'_>, fm: crate::mobile::FrameMetrics) {
        if self.theme.style == crate::theme::UiStyle::Deck {
            crate::shells::deck::draw_mobile(self, canvas, fm);
            return;
        }
        if self.theme.style == crate::theme::UiStyle::Forge01 {
            crate::shells::forge01::draw_mobile(self, canvas, fm);
            return;
        }
        if self.theme.style == crate::theme::UiStyle::Folio {
            crate::shells::folio::draw_mobile(self, canvas, fm);
            return;
        }
        if self.theme.style == crate::theme::UiStyle::Kart {
            crate::shells::kart::draw_mobile(self, canvas, fm);
            return;
        }
        let theme = &{ self.theme };
        let c = &theme.colours;
        let size = fm.size;
        let safe = fm.safe;
        let u = fm.u;
        self.last_u = u;
        let pad = 12.0 * u;
        let active_sys_col = self
            .chosen_group()
            .map(|g| c.system(g.system))
            .or_else(|| self.active_tab_system().map(|s| c.system(s)))
            .unwrap_or(c.accent);
        let focused_blur = self.chosen_group().cloned().and_then(|g| {
            let entry = self.entry(g.chosen()).clone();
            entry
                .identity
                .as_ref()
                .and_then(|id| self.meta.as_mut().and_then(|m| m.hero_blur(entry.system, &id.id)))
        });
        crate::style::draw_backdrop(
            canvas,
            Rect::new(0.0, 0.0, size.0, size.1),
            theme,
            u,
            focused_blur.as_deref(),
            active_sys_col,
        );
        self.hits.clear();

        let view_icon = if self.layout == Layout::List { ui::GRID } else { ui::LIST };
        let focused_bar = match self.focus {
            FocusZone::TopBar(i) => Some(i),
            _ => None,
        };

        // In Landscape, place menu actions & system filters in a compact left sidebar rail so
        // 100% of vertical screen height goes to the game grid/list on the right.
        let (content_x, content_w, mut cur_y) = if fm.portrait {
            let header_h = 54.0 * u;
            let header_bottom = safe.y + header_h;
            canvas.fill(Rect::new(0.0, 0.0, size.0, header_bottom), c.panel);
            canvas.fill(Rect::new(0.0, header_bottom - 1.0, size.0, 1.0), c.high);
            let header = Rect::new(safe.x, safe.y, safe.w, header_h);
            let baseline = header.y + header.h * 0.5 + 5.5 * u;

            let lx = header.x + pad;
            if let Some(name) = &self.logos.name {
                let h = 24.0 * u;
                canvas.image(
                    Rect::new(lx, header.y + (header.h - h) * 0.5, h * name.shape(), h),
                    name,
                    1.0,
                );
            } else {
                self.text.draw(
                    canvas,
                    (lx, baseline + 2.0 * u),
                    "emuforge",
                    20.0 * u,
                    Face::Bold,
                    c.text,
                );
            }

            let btn_s = 42.0 * u;
            let btn_y = header.y + (header.h - btn_s) * 0.5;
            let mut rx = header.x + header.w - pad;
            for (bar_idx, icon, hit, lit) in [
                (2usize, ui::GEAR, Hit::Settings, false),
                (1usize, view_icon, Hit::ViewCycle, false),
                (
                    0usize,
                    ui::SEARCH,
                    Hit::Search,
                    self.search.open || !self.search.query.is_empty(),
                ),
            ]
            .into_iter()
            .filter(|&(_, _, hit, _)| !self.picker_hides(hit))
            .collect::<Vec<_>>()
            {
                let r = Rect::new(rx - btn_s, btn_y, btn_s, btn_s);
                canvas.rounded(r, 12.0 * u, if lit { c.accent } else { c.raised });
                if focused_bar == Some(bar_idx) {
                    canvas.outline(r, 12.0 * u, 2.5 * u, c.accent);
                }
                let fg = if lit { c.on_accent } else { c.text };
                self.text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + r.h * 0.5 + 6.5 * u),
                    icon,
                    19.0 * u,
                    Face::Icons,
                    fg,
                );
                self.hits.push((r, hit));
                rx = r.x - 8.0 * u;
            }

            let mut cy = header_bottom;
            if !self.library.games.is_empty() {
                let strip_h = 48.0 * u;
                let strip = Rect::new(safe.x, cy, safe.w, strip_h);
                self.mobile_tab_strip = strip;
                self.draw_mobile_systems(canvas, strip, u);
                cy += strip_h;
            } else {
                self.mobile_tab_strip = Rect::new(0.0, 0.0, 0.0, 0.0);
            }
            (safe.x, safe.w, cy)
        } else {
            // Landscape compact left sidebar rail (full height from top to bottom).
            let rail_w = 68.0 * u;
            let rail_right = safe.x + rail_w;
            canvas.fill(Rect::new(0.0, 0.0, rail_right, size.1), c.panel);
            canvas.fill(Rect::new(rail_right - 1.0, 0.0, 1.0, size.1), c.high);
            self.mobile_tab_strip = Rect::new(0.0, 0.0, 0.0, 0.0);

            let btn_s = 40.0 * u;
            let bx = safe.x + (rail_w - btn_s) * 0.5;
            let mut ry = safe.y + 8.0 * u;
            for (bar_idx, icon, hit, lit) in [
                (
                    0usize,
                    ui::SEARCH,
                    Hit::Search,
                    self.search.open || !self.search.query.is_empty(),
                ),
                (1usize, view_icon, Hit::ViewCycle, false),
                (2usize, ui::GEAR, Hit::Settings, false),
            ]
            .into_iter()
            .filter(|&(_, _, hit, _)| !self.picker_hides(hit))
            .collect::<Vec<_>>()
            {
                let r = Rect::new(bx, ry, btn_s, btn_s);
                canvas.rounded(r, 11.0 * u, if lit { c.accent } else { c.raised });
                if focused_bar == Some(bar_idx) {
                    canvas.outline(r, 11.0 * u, 2.5 * u, c.accent);
                }
                let fg = if lit { c.on_accent } else { c.text };
                self.text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + r.h * 0.5 + 6.0 * u),
                    icon,
                    18.0 * u,
                    Face::Icons,
                    fg,
                );
                self.hits.push((r, hit));
                ry += btn_s + 6.0 * u;
            }
            canvas.fill(Rect::new(safe.x + 10.0 * u, ry + 2.0 * u, rail_w - 20.0 * u, 1.0), c.high);
            ry += 9.0 * u;

            // Vertical system icon rail below the 3 action buttons.
            if !self.library.games.is_empty() {
                let rail_tabs =
                    Rect::new(safe.x, ry, rail_w, (safe.y + safe.h - ry - 6.0 * u).max(40.0 * u));
                self.draw_mobile_landscape_systems(canvas, rail_tabs, u);
            }
            (rail_right, (safe.x + safe.w - rail_right).max(120.0 * u), safe.y)
        };

        if let Some(progress) = crate::shells::scan_of(self) {
            let h = meta_ui::SCAN_STRIP_H * u;
            let bar = Rect::new(content_x + pad, cur_y + 4.0 * u, content_w - pad * 2.0, h);
            crate::shells::draw_scan(self, canvas, bar, &progress, u);
            cur_y += h + 8.0 * u;
        }

        // Search input bar + persistent scope checkbox when active.
        if self.search.open || !self.search.query.is_empty() {
            let sh = 46.0 * u;
            let sbar = Rect::new(content_x + pad, cur_y + 4.0 * u, content_w - pad * 2.0, sh);
            self.draw_mobile_search_bar(canvas, sbar, u);
            cur_y += sh + 8.0 * u;

            let scope_h = 38.0 * u;
            let scope_r = Rect::new(content_x + pad, cur_y, content_w - pad * 2.0, scope_h);
            self.draw_mobile_search_scope(canvas, scope_r, u);
            cur_y += scope_h + 6.0 * u;
        }

        let safe_bottom = safe.y + safe.h;
        let mut content_h = (safe_bottom - cur_y).max(60.0 * u);

        // Reserve space for the on-screen touch keyboard anchored above bottom gesture inset,
        // and draw it AFTER the game list so cards never overlap the keyboard.
        let keys_area = if self.search.keys.is_some() {
            let kh = (4.0 * 48.0 * u + 16.0 * u).min(content_h * 0.55);
            content_h = (content_h - kh).max(40.0 * u);
            Some(Rect::new(content_x, cur_y + content_h, content_w, kh))
        } else {
            None
        };

        let content = Rect::new(content_x, cur_y, content_w, content_h);
        if self.library.games.is_empty() {
            self.draw_mobile_empty(canvas, content, fm);
        } else if self.visible().is_empty() {
            let words = format!("No game matches \"{}\"", self.search.query);
            self.text.draw_centred(
                canvas,
                (content.x + content.w * 0.5, content.y + 64.0 * u),
                &words,
                16.0 * u,
                Face::Regular,
                c.dim,
            );
        } else if keys_area.is_some() || self.layout == Layout::List {
            self.draw_mobile_list(canvas, content, u);
        } else {
            self.draw_mobile_tiles(canvas, content, fm);
        }

        if let Some(ka) = keys_area {
            canvas.fill(Rect::new(content_x, ka.y, size.0 - content_x, size.1 - ka.y), c.panel);
            canvas.hairline_h(content_x, ka.y, size.0 - content_x, c.high);
            self.draw_mobile_keyboard(canvas, ka, u);
        }

        // Floating status toast (clear of gesture pill).
        if self.said.as_ref().is_some_and(|(_, at)| at.elapsed() >= SAID) {
            self.said = None;
        }
        if let Some((said, _)) = &self.said {
            let toast_h = 38.0 * u;
            let max_w = (content_w - pad * 2.0).min(420.0 * u);
            let fitted = self.text.fit(said, 13.5 * u, Face::Bold, max_w - 28.0 * u);
            let tw = (self.text.width(&fitted, 13.5 * u, Face::Bold) + 28.0 * u).min(max_w);
            let tr = Rect::new(
                content_x + (content_w - tw) * 0.5,
                safe_bottom - toast_h - 10.0 * u,
                tw,
                toast_h,
            );
            canvas.rounded(tr, 19.0 * u, c.accent);
            self.text.draw_centred(
                canvas,
                (tr.x + tr.w * 0.5, tr.y + tr.h * 0.5 + 5.0 * u),
                &fitted,
                13.5 * u,
                Face::Bold,
                c.on_accent,
            );
        }

        // Full-screen modals / bottom sheets.
        let full = Rect::new(0.0, 0.0, size.0, size.1);
        if self.start_menu.is_some() {
            self.draw_start_menu(canvas, full, u);
        }
        if let Some(menu) = self.context.clone() {
            let mut chits = Vec::new();
            meta_ui::draw_context_menu(
                canvas,
                &mut self.text,
                theme,
                u,
                full,
                &menu,
                Some(fm.safe),
                &mut chits,
            );
            for (r, h) in chits {
                self.hits.push((r, Hit::Context(h)));
            }
        }
        if self.info_overlay.is_some() {
            self.draw_mobile_detail_sheet(canvas, fm);
        }
        if self.versions.is_some() {
            self.draw_mobile_versions(canvas, fm);
        }
        if let Some(modal) = self.edit_modal.clone() {
            self.hits.push((full, Hit::Edit(EditHit::Outside)));
            let mut ehits = Vec::new();
            meta_ui::draw_edit_modal(canvas, &mut self.text, theme, u, safe, &modal, &mut ehits);
            for (r, h) in ehits {
                self.hits.push((r, Hit::Edit(h)));
            }
        }
        if let Some(modal) = self.research_modal.clone() {
            self.hits.push((full, Hit::Research(ResearchHit::Outside)));
            let mut rhits = Vec::new();
            meta_ui::draw_research_modal(
                canvas,
                &mut self.text,
                theme,
                u,
                safe,
                &modal,
                &mut rhits,
            );
            for (r, h) in rhits {
                self.hits.push((r, Hit::Research(h)));
            }
        }
        if let Some(modal) = self.identify_modal.clone() {
            self.hits.push((full, Hit::Identify(IdentifyHit::Outside)));
            let mut ihits = Vec::new();
            meta_ui::draw_identify_modal(
                canvas,
                &mut self.text,
                theme,
                u,
                safe,
                &modal,
                self.library.is_working(),
                &mut ihits,
            );
            for (r, h) in ihits {
                self.hits.push((r, Hit::Identify(h)));
            }
        }
        if let Some(mut modal) = self.art_modal.take() {
            self.hits.push((full, Hit::Art(ArtHit::Outside)));
            let mut ahits = Vec::new();
            meta_ui::draw_art_modal(canvas, &mut self.text, theme, u, safe, &mut modal, &mut ahits);
            for (r, h) in ahits {
                self.hits.push((r, Hit::Art(h)));
            }
            self.art_modal = Some(modal);
        }
        self.draw_transfer(canvas, safe, u);
        self.draw_letter(canvas, safe, u);
        self.draw_save_picker(canvas, full, safe, u);
        if let Some(yes) = self.quit_confirm {
            self.draw_quit_confirm(canvas, full, u, yes);
        }
    }

    /// Draws the list of saves, if it is open, in `safe` over all of `full`.
    pub(crate) fn draw_save_picker(
        &mut self,
        canvas: &mut Canvas<'_>,
        full: Rect,
        safe: Rect,
        u: f32,
    ) {
        let Some(picker) = &self.save_picker else { return };
        self.hits.push((full, Hit::Saves(SaveHit::Outside)));
        let mut found = Vec::new();
        let theme = self.theme;
        save_picker::draw(canvas, &mut self.text, &theme, u, safe, picker, &mut found);
        self.hits.extend(found.into_iter().map(|(place, hit)| (place, Hit::Saves(hit))));
    }

    fn draw_mobile_landscape_systems(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        self.mobile_tab_strip = area;
        let c = self.theme.colours;
        let fav_col = Rgba::hex(0xd99b26);
        let tab_kinds = self.tabs();
        let active_idx = self.tab.min(tab_kinds.len().saturating_sub(1));
        let btn_s = 40.0 * u;
        let gap = 6.0 * u;
        let step = btn_s + gap;
        let whole = tab_kinds.len() as f32 * step - gap;
        self.tabs_max_scroll = (whole - area.h).max(0.0);
        if self.tabs_follow && self.tabs_max_scroll > 0.0 {
            let start = active_idx as f32 * step;
            if start < self.tabs_moved {
                self.tabs_moved = start;
            } else if start + btn_s > self.tabs_moved + area.h {
                self.tabs_moved = start + btn_s - area.h;
            }
        }
        self.tabs_moved = self.tabs_moved.clamp(0.0, self.tabs_max_scroll);

        canvas.clip(area);
        let bx = area.x + (area.w - btn_s) * 0.5;
        let icon_s = 24.0 * u;
        for (at, &kind) in tab_kinds.iter().enumerate() {
            let y = area.y + at as f32 * step - (self.tabs_moved + self.tabs_over.offset);
            let r = Rect::new(bx, y, btn_s, btn_s);
            if r.y + r.h < area.y || r.y > area.y + area.h {
                continue;
            }
            let selected = at == active_idx;
            let bg = if selected {
                match kind {
                    TabKind::Favorites => fav_col,
                    TabKind::All => c.all,
                    TabKind::System(s) => c.system(s),
                }
            } else {
                c.raised
            };
            canvas.rounded(r, 11.0 * u, bg);
            let ink = if selected { Rgba::hex(0xffffff) } else { c.text };
            match kind {
                TabKind::Favorites => {
                    self.text.draw_centred(
                        canvas,
                        (r.x + r.w * 0.5, r.y + r.h * 0.5 + 5.5 * u),
                        ui::STAR,
                        17.0 * u,
                        Face::Icons,
                        if selected { Rgba::hex(0xffffff) } else { fav_col },
                    );
                }
                TabKind::All => {
                    self.text.draw_centred(
                        canvas,
                        (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                        "All",
                        12.5 * u,
                        Face::Bold,
                        ink,
                    );
                }
                TabKind::System(s) => {
                    if let Some(img) = self.logos.systems[s].as_ref() {
                        canvas.image(
                            Rect::new(
                                r.x + (r.w - icon_s) * 0.5,
                                r.y + (r.h - icon_s) * 0.5,
                                icon_s,
                                icon_s,
                            ),
                            img,
                            1.0,
                        );
                    } else {
                        let short = short_system_code(SYSTEMS[s].folder);
                        self.text.draw_centred(
                            canvas,
                            (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                            short,
                            11.5 * u,
                            Face::Bold,
                            ink,
                        );
                    }
                }
            }
            let y0 = r.y.max(area.y);
            let y1 = (r.y + r.h).min(area.y + area.h);
            if y1 > y0 {
                self.hits.push((Rect::new(area.x, y0, area.w, y1 - y0), Hit::Tab(at)));
            }
        }
        canvas.unclip();
    }

    fn draw_mobile_systems(&mut self, canvas: &mut Canvas<'_>, strip: Rect, u: f32) {
        let c = self.theme.colours;
        let pad = 12.0 * u;
        let fav_col = Rgba::hex(0xd99b26);
        let tab_kinds = self.tabs();
        let active_idx = self.tab.min(tab_kinds.len().saturating_sub(1));
        let fav_count = self.favorite_count();

        let icon = 24.0 * u;
        let gap = 8.0 * u;
        let chip_h = 38.0 * u;
        let chip_y = strip.y + (strip.h - chip_h) * 0.5;
        let baseline = chip_y + chip_h * 0.5 + 5.0 * u;

        // Build full (expanded) and compact (unselected) labels just like desktop.
        let entries: Vec<(TabKind, String, String, bool)> = tab_kinds
            .iter()
            .map(|&kind| match kind {
                TabKind::Favorites => (
                    kind,
                    format!("Favorites  {fav_count}"),
                    String::new(), // Star icon alone when unselected
                    false,
                ),
                TabKind::All => {
                    (kind, format!("All  {}", self.groups.len()), "All".to_owned(), false)
                }
                TabKind::System(s) => {
                    let count = self.system_count(s);
                    let full = format!("{}  {count}", SYSTEMS[s].label);
                    let short = short_system_code(SYSTEMS[s].folder).to_owned();
                    let has_img = self.logos.systems[s].is_some();
                    (kind, full, short, has_img)
                }
            })
            .collect();

        let view_w = (strip.w - pad * 2.0).max(40.0 * u);
        let chip_width = |text: &Text,
                          at: usize,
                          (kind, full, short, has_img): &(TabKind, String, String, bool),
                          compact: bool| {
            let selected = at == active_idx;
            match kind {
                TabKind::Favorites => {
                    if compact && !selected {
                        icon + 18.0 * u
                    } else {
                        icon + 6.0 * u + text.width(full, 13.5 * u, Face::Bold) + 22.0 * u
                    }
                }
                TabKind::All => {
                    let lbl = if compact && !selected { short.as_str() } else { full.as_str() };
                    text.width(lbl, 13.5 * u, Face::Bold) + 24.0 * u
                }
                TabKind::System(_) => {
                    if compact && !selected {
                        if *has_img {
                            icon + 18.0 * u
                        } else {
                            text.width(short, 13.0 * u, Face::Bold) + 20.0 * u
                        }
                    } else {
                        text.width(full, 13.5 * u, Face::Bold)
                            + 24.0 * u
                            + if *has_img { icon + 6.0 * u } else { 0.0 }
                    }
                }
            }
        };

        let full_total: f32 = entries
            .iter()
            .enumerate()
            .map(|(at, e)| chip_width(&self.text, at, e, false) + gap)
            .sum::<f32>()
            - gap;
        // Leverage icons / short codes and expand the selected tab whenever full names exceed width
        // (matching desktop's compact-and-expand behavior).
        let compact = full_total > view_w;
        let widths: Vec<f32> = entries
            .iter()
            .enumerate()
            .map(|(at, e)| chip_width(&self.text, at, e, compact))
            .collect();
        let starts: Vec<f32> =
            widths.iter().scan(0.0, |x, w| Some(std::mem::replace(x, *x + w + gap))).collect();
        let whole: f32 = widths.iter().map(|w| w + gap).sum::<f32>() - gap;
        self.tabs_max_scroll = (whole - view_w).max(0.0);

        if self.tabs_follow && self.tabs_max_scroll > 0.0 {
            let start = starts[active_idx];
            let width = widths[active_idx];
            let margin = 28.0 * u;
            if start < self.tabs_moved + margin {
                self.tabs_moved = (start - margin).max(0.0);
            } else if start + width > self.tabs_moved + view_w - margin {
                self.tabs_moved = start + width - view_w + margin;
            }
        }
        self.tabs_moved = self.tabs_moved.clamp(0.0, self.tabs_max_scroll);

        let clip = Rect::new(0.0, strip.y, canvas.size().0, strip.h);
        let clip_right = clip.x + clip.w;
        canvas.push_scroll_clip(clip);
        for (at, ((kind, full, short, has_img), &w)) in entries.iter().zip(&widths).enumerate() {
            let x = strip.x + pad + starts[at] - (self.tabs_moved + self.tabs_over.offset);
            let pill = Rect::new(x, chip_y, w, chip_h);
            if pill.x + pill.w < clip.x || pill.x > clip_right {
                continue;
            }
            let selected = at == active_idx;
            let bg = if selected {
                match kind {
                    TabKind::Favorites => fav_col,
                    TabKind::All => c.all,
                    TabKind::System(s) => c.system(*s),
                }
            } else {
                c.raised
            };
            canvas.rounded(pill, 12.0 * u, bg);
            let ink = if selected { Rgba::hex(0xffffff) } else { c.text };

            match kind {
                TabKind::Favorites => {
                    let star_col = if selected { Rgba::hex(0xffffff) } else { fav_col };
                    if compact && !selected {
                        self.text.draw_centred(
                            canvas,
                            (pill.x + pill.w * 0.5, baseline),
                            ui::STAR,
                            16.5 * u,
                            Face::Icons,
                            star_col,
                        );
                    } else {
                        let tx = pill.x + 11.0 * u;
                        self.text.draw(
                            canvas,
                            (tx, baseline),
                            ui::STAR,
                            16.0 * u,
                            Face::Icons,
                            star_col,
                        );
                        self.text.draw(
                            canvas,
                            (tx + icon + 4.0 * u, baseline),
                            full,
                            13.5 * u,
                            Face::Bold,
                            ink,
                        );
                    }
                }
                TabKind::All => {
                    let lbl = if compact && !selected { short.as_str() } else { full.as_str() };
                    self.text.draw_centred(
                        canvas,
                        (pill.x + pill.w * 0.5, baseline),
                        lbl,
                        13.5 * u,
                        Face::Bold,
                        ink,
                    );
                }
                TabKind::System(s) => {
                    if compact && !selected && *has_img {
                        if let Some(img) = self.logos.systems[*s].as_ref() {
                            canvas.image(
                                Rect::new(
                                    pill.x + (pill.w - icon) * 0.5,
                                    pill.y + (pill.h - icon) * 0.5,
                                    icon,
                                    icon,
                                ),
                                img,
                                1.0,
                            );
                        }
                    } else if compact && !selected {
                        // Subtle colored dot accent + crisp short code when no icon PNG is loaded.
                        self.text.draw_centred(
                            canvas,
                            (pill.x + pill.w * 0.5, baseline),
                            short,
                            13.0 * u,
                            Face::Bold,
                            ink,
                        );
                    } else {
                        let mut tx = pill.x + 12.0 * u;
                        if let Some(img) = self.logos.systems[*s].as_ref() {
                            canvas.image(
                                Rect::new(tx, pill.y + (pill.h - icon) * 0.5, icon, icon),
                                img,
                                1.0,
                            );
                            tx += icon + 6.0 * u;
                        }
                        self.text.draw(canvas, (tx, baseline), full, 13.5 * u, Face::Bold, ink);
                    }
                }
            }

            let x0 = pill.x.max(strip.x);
            let x1 = (pill.x + pill.w).min(strip.x + strip.w);
            if x1 - x0 >= 36.0 * u {
                self.hits.push((Rect::new(x0, strip.y, x1 - x0, strip.h), Hit::Tab(at)));
            }
        }
        canvas.pop_clip();
    }

    pub(crate) fn draw_mobile_search_scope(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = self.theme.colours;
        let checked = self.search_limit_to_tab;
        let tab_name = self.active_tab_label();
        let label = if self.active_tab() == TabKind::All {
            "Limit search to selected tab".to_owned()
        } else {
            format!("Limit search to {tab_name} only")
        };
        let box_s = 20.0 * u;
        let box_y = area.y + (area.h - box_s) * 0.5;
        let bx = area.x + 2.0 * u;
        let box_r = Rect::new(bx, box_y, box_s, box_s);
        canvas.rounded(box_r, 6.0 * u, if checked { c.accent } else { c.raised });
        if !checked {
            canvas.outline(box_r, 6.0 * u, 1.5 * u, c.high);
        } else {
            self.text.draw_centred(
                canvas,
                (box_r.x + box_r.w * 0.5, box_r.y + box_r.h * 0.5 + 4.5 * u),
                ui::CHECK,
                13.0 * u,
                Face::Icons,
                c.on_accent,
            );
        }
        let baseline = area.y + area.h * 0.5 + 4.5 * u;
        let found = self.visible().len();
        let count = if found == 1 { "1 game".to_owned() } else { format!("{found} games") };
        let cw = self.text.width(&count, 12.5 * u, Face::Regular);
        let max_lw = (area.w - box_s - cw - 24.0 * u).max(80.0 * u);
        let lfit = self.text.fit(&label, 13.0 * u, Face::Regular, max_lw);
        self.text.draw(
            canvas,
            (bx + box_s + 8.0 * u, baseline),
            &lfit,
            13.0 * u,
            Face::Regular,
            if checked { c.text } else { c.dim },
        );
        self.text.draw(
            canvas,
            (area.x + area.w - cw - 2.0 * u, baseline),
            &count,
            12.5 * u,
            Face::Regular,
            c.dim,
        );
        self.hits.push((area, Hit::SearchLimitToggle));
    }

    pub(crate) fn draw_mobile_search_bar(&mut self, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
        let c = self.theme.colours;
        canvas.rounded(bar, 12.0 * u, c.raised);
        if self.search.open {
            canvas.outline(bar, 12.0 * u, 2.0 * u, c.accent);
        }
        let baseline = bar.y + bar.h * 0.5 + 5.5 * u;
        let mut x = bar.x + 14.0 * u;
        x += self.text.draw(canvas, (x, baseline), ui::SEARCH, 17.0 * u, Face::Icons, c.dim)
            + 8.0 * u;
        let close_w = 40.0 * u;
        let close_r =
            Rect::new(bar.x + bar.w - close_w - 4.0 * u, bar.y + 3.0 * u, close_w, bar.h - 6.0 * u);
        let max_q = (close_r.x - x - 12.0 * u).max(40.0 * u);
        if self.search.query.is_empty() {
            self.text.draw(
                canvas,
                (x, baseline),
                "Search games...",
                15.0 * u,
                Face::Regular,
                c.dim,
            );
        } else {
            let q = self.text.fit(&self.search.query, 15.5 * u, Face::Regular, max_q);
            let qw = self.text.draw(canvas, (x, baseline), &q, 15.5 * u, Face::Regular, c.text);
            if self.search.open {
                canvas.fill(
                    Rect::new(x + qw + 2.0 * u, bar.y + 10.0 * u, 2.0 * u, bar.h - 20.0 * u),
                    c.accent,
                );
            }
        }
        self.hits.push((Rect::new(bar.x, bar.y, close_r.x - bar.x, bar.h), Hit::Search));
        canvas.rounded(close_r, 9.0 * u, c.panel);
        self.text.draw_centred(
            canvas,
            (close_r.x + close_r.w * 0.5, close_r.y + close_r.h * 0.5 + 5.5 * u),
            ui::CLOSE,
            15.0 * u,
            Face::Icons,
            c.text,
        );
        self.hits.push((close_r, Hit::SearchClose));
    }

    pub(crate) fn draw_mobile_keyboard(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = self.theme.colours;
        let pad = 6.0 * u;
        let rows = keyboard();
        let row_h = ((area.h - pad * 2.0) / rows.len() as f32).min(48.0 * u);
        let inner_w = (area.w - pad * 2.0).min(720.0 * u);
        let left = area.x + (area.w - inner_w) * 0.5;
        let unit = inner_w / 13.0;
        let gap = 4.0 * u;
        let (chosen_row, chosen_unit) = self.search.keys.unwrap_or((0, 0));
        let (chosen_at, _) = Self::key_at(chosen_row, chosen_unit);
        let show_pad_focus = !self.touch;
        for (row, keys) in rows.iter().enumerate() {
            let y = area.y + pad + row as f32 * row_h;
            let mut start = 0;
            for (at, &(key, span)) in keys.iter().enumerate() {
                let x = left + start as f32 * unit + gap * 0.5;
                let place = Rect::new(x, y + gap * 0.5, span as f32 * unit - gap, row_h - gap);
                let is_done = key == Key::Done;
                let chosen = show_pad_focus && row == chosen_row && at == chosen_at;
                if chosen && canvas.is_gpu() {
                    canvas.focus_glow(place, 8.0 * u, 8.0 * u, c.accent.alpha(140));
                }
                canvas.rounded(place, 8.0 * u, if chosen || is_done { c.accent } else { c.raised });
                if chosen && is_done {
                    canvas.outline(place, 8.0 * u, 2.0 * u, c.text);
                }
                let label = match key {
                    Key::Char(ch) => ch.to_string(),
                    Key::Space => "Space".into(),
                    Key::Delete => "Del".into(),
                    Key::Done => "Done".into(),
                };
                let fg = if chosen || is_done { c.on_accent } else { c.text };
                self.text.draw_centred(
                    canvas,
                    (place.x + place.w * 0.5, place.y + place.h * 0.5 + 6.0 * u),
                    &label,
                    16.0 * u,
                    Face::Bold,
                    fg,
                );
                self.hits.push((place, Hit::Key(row, start)));
                start += span;
            }
        }
    }

    pub(crate) fn draw_mobile_empty(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: Rect,
        fm: crate::mobile::FrameMetrics,
    ) {
        let c = self.theme.colours;
        let u = fm.u;
        if self.draw_source(canvas, area, u) {
            return;
        }
        let pad = 16.0 * u;
        let card_w = (area.w - pad * 2.0).min(460.0 * u);
        let stacked = fm.portrait || card_w < 380.0 * u;
        let mut buttons = vec![
            ("+ Add ROM Folder", Hit::EmptyAddFolder),
            ("Connect to Server", Hit::EmptyPair),
            ("Open Settings", Hit::Settings),
        ];
        // A browser's library is its server's.
        if cfg!(target_family = "wasm") {
            buttons.remove(1);
        }
        buttons.retain(|&(_, hit)| !self.picker_hides(hit));
        let card_h = if buttons.is_empty() {
            200.0
        } else if stacked {
            320.0 + 58.0 * (buttons.len() as f32 - 2.0)
        } else {
            250.0
        } * u;
        let card = Rect::new(
            area.x + (area.w - card_w) * 0.5,
            area.y + ((area.h - card_h) * 0.42).max(12.0 * u),
            card_w,
            card_h.min(area.h - 24.0 * u),
        );
        canvas.rounded(card, 18.0 * u, c.panel);
        canvas.outline(card, 18.0 * u, 1.5 * u, c.high);
        let cx = card.x + card.w * 0.5;
        let mut y = card.y + 48.0 * u;
        self.text.draw_centred(canvas, (cx, y), ui::FOLDER_OPEN, 36.0 * u, Face::Icons, c.accent);
        y += 38.0 * u;
        self.text.draw_centred(
            canvas,
            (cx, y),
            "Welcome to emuforge",
            22.0 * u,
            Face::Bold,
            c.text,
        );
        y += 26.0 * u;
        for line in self.text.wrap(
            if cfg!(target_family = "wasm") {
                "Choose your ROMs folder to scan your games automatically by console subfolder."
            } else {
                "Choose your folder of games, with a subfolder for each console, or play those of your emuserver."
            },
            14.0 * u,
            Face::Regular,
            card.w - 36.0 * u,
            2,
        ) {
            self.text.draw_centred(canvas, (cx, y), &line, 14.0 * u, Face::Regular, c.dim);
            y += 20.0 * u;
        }
        y += 14.0 * u;
        let btn_h = 48.0 * u;
        let gap = 10.0 * u;
        let n = buttons.len() as f32;
        let whole = card.w - 36.0 * u;
        let bw = if stacked { whole } else { (whole - gap * (n - 1.0)) / n };
        let size = if stacked || n < 3.0 { 15.0 } else { 13.0 } * u;
        for (i, (label, hit)) in buttons.into_iter().enumerate() {
            let at = i as f32;
            let (dx, dy) = if stacked { (0.0, at * (btn_h + gap)) } else { (at * (bw + gap), 0.0) };
            let r = Rect::new(card.x + 18.0 * u + dx, y + dy, bw, btn_h);
            let (back, front) = if i == 0 { (c.accent, c.on_accent) } else { (c.raised, c.text) };
            canvas.rounded(r, 12.0 * u, back);
            let at = (r.x + r.w * 0.5, r.y + r.h * 0.5 + 5.5 * u);
            self.text.draw_centred(canvas, at, label, size, Face::Bold, front);
            self.hits.push((r, hit));
        }
    }

    fn draw_mobile_tiles(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: Rect,
        fm: crate::mobile::FrameMetrics,
    ) {
        let c = self.theme.colours;
        let u = fm.u;
        let visible = self.visible();
        let cols = fm.grid_columns().max(1);
        let pad = 12.0 * u;
        let gap = 12.0 * u;
        let tile_w = ((area.w - pad * 2.0 - (cols as f32 - 1.0) * gap) / cols as f32).max(96.0 * u);
        let art_h = (tile_w * 1.15).round();
        let label_h = 44.0 * u;
        let step_y = art_h + label_h + gap;
        self.scroll_step_px = step_y;

        let total_rows = visible.len().div_ceil(cols);
        let rows_fit = ((area.h - pad) / step_y).max(1.0);
        self.seen = (rows_fit.ceil() as usize, cols);
        let max_top = (total_rows as f32 - rows_fit).max(0.0);
        self.games_max_top = max_top;
        self.top = self.top.clamp(0.0, max_top);

        canvas.clip(area);
        let first_row = self.top.floor() as usize;
        let offset_y = (self.top - first_row as f32) * step_y + self.games_over.offset;
        let last_row = (first_row + rows_fit.ceil() as usize + 1).min(total_rows);

        let show_sys_badge = matches!(self.active_tab(), TabKind::All | TabKind::Favorites)
            || (!self.search.query.trim().is_empty() && !self.search_limit_to_tab);
        for row in first_row..last_row {
            let y = area.y + pad + (row - first_row) as f32 * step_y - offset_y;
            for col in 0..cols {
                let line = row * cols + col;
                let Some(&group_at) = visible.get(line) else { break };
                let group = &self.groups[group_at];
                let system = group.system;
                let is_fav = self.is_group_favorite(group);
                let game = self.entry(group.chosen()).clone();
                let x = area.x + pad + col as f32 * (tile_w + gap);
                let tile = Rect::new(x, y, tile_w, art_h + label_h);
                let art = Rect::new(x, y, tile_w, art_h);
                self.draw_mobile_art(canvas, art, &game, u);
                if line == self.chosen && self.focus == FocusZone::Games {
                    canvas.outline(art, self.theme.cards.radius * u, 2.5 * u, c.accent);
                }

                // System badge in top-left corner when showing multiple systems (All, Favorites, or global search).
                if show_sys_badge {
                    let sys_lbl = SYSTEMS[system].label;
                    let bw = self.text.width(sys_lbl, 10.5 * u, Face::Bold) + 12.0 * u;
                    let badge = Rect::new(art.x + 6.0 * u, art.y + 6.0 * u, bw, 20.0 * u);
                    canvas.rounded(badge, 6.0 * u, c.system(system).alpha(230));
                    self.text.draw_centred(
                        canvas,
                        (badge.x + badge.w * 0.5, badge.y + badge.h * 0.5 + 3.5 * u),
                        sys_lbl,
                        10.5 * u,
                        Face::Bold,
                        Rgba::hex(0xffffff),
                    );
                }
                if is_fav {
                    let bs = 22.0 * u;
                    let star_r = Rect::new(art.x + art.w - bs - 6.0 * u, art.y + 6.0 * u, bs, bs);
                    canvas.rounded(star_r, bs * 0.5, Rgba(15, 19, 27, 210));
                    self.text.draw_centred(
                        canvas,
                        (star_r.x + star_r.w * 0.5, star_r.y + star_r.h * 0.5 + 4.5 * u),
                        ui::STAR,
                        13.0 * u,
                        Face::Icons,
                        Rgba::hex(0xf5b942),
                    );
                }

                let name = self.display_name(&game);
                let lines = self.text.wrap(&name, 13.0 * u, Face::Bold, tile_w - 4.0 * u, 2);
                let mut ty = art.y + art.h + 18.0 * u;
                for l in lines {
                    self.text.draw(canvas, (x + 2.0 * u, ty), &l, 13.0 * u, Face::Bold, c.text);
                    ty += 16.0 * u;
                }
                let hit_r = Rect::new(
                    tile.x,
                    tile.y.max(area.y),
                    tile.w,
                    (tile.y + tile.h).min(area.y + area.h) - tile.y.max(area.y),
                );
                if hit_r.h > 4.0 {
                    self.hits.push((hit_r, Hit::Game(line)));
                }
            }
        }
        canvas.unclip();
    }

    fn draw_mobile_list(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = self.theme.colours;
        let visible = self.visible();
        let pad = 12.0 * u;
        let gap = 8.0 * u;
        let row_h = 72.0 * u;
        let step = row_h + gap;
        self.scroll_step_px = step;

        let rows_fit = ((area.h - pad) / step).max(1.0);
        self.seen = (rows_fit.ceil() as usize, 1);
        let max_top = (visible.len() as f32 - rows_fit).max(0.0);
        self.games_max_top = max_top;
        self.top = self.top.clamp(0.0, max_top);

        canvas.clip(area);
        let first = self.top.floor() as usize;
        let offset = (self.top - first as f32) * step + self.games_over.offset;
        let last = (first + rows_fit.ceil() as usize + 1).min(visible.len());

        for (line, &group_at) in visible.iter().enumerate().take(last).skip(first) {
            let group = &self.groups[group_at];
            let is_fav = self.is_group_favorite(group);
            let game = self.entry(group.chosen()).clone();
            let under_raw = self.under(group);
            let y = area.y + pad + (line - first) as f32 * step - offset;
            let card = Rect::new(area.x + pad, y, area.w - pad * 2.0, row_h);
            let selected = line == self.chosen;
            canvas.rounded(card, 12.0 * u, if selected { c.raised } else { c.panel });
            if selected {
                canvas.outline(card, 12.0 * u, 1.5 * u, c.accent.alpha(160));
            }

            // Cover thumbnail on left.
            let thumb_s = 54.0 * u;
            let thumb =
                Rect::new(card.x + 9.0 * u, card.y + (card.h - thumb_s) * 0.5, thumb_s, thumb_s);
            self.draw_mobile_art(canvas, thumb, &game, u * 0.7);

            // Quick-play circular button on right.
            let play_s = 42.0 * u;
            let play_r = Rect::new(
                card.x + card.w - play_s - 12.0 * u,
                card.y + (card.h - play_s) * 0.5,
                play_s,
                play_s,
            );
            canvas.rounded(play_r, play_s * 0.5, c.accent.alpha(42));
            self.text.draw_centred(
                canvas,
                (play_r.x + play_r.w * 0.5 + 1.0 * u, play_r.y + play_r.h * 0.5 + 6.0 * u),
                ui::PLAY,
                17.0 * u,
                Face::Icons,
                c.accent,
            );

            // Title & subtitle in center.
            let mut tx = thumb.x + thumb.w + 12.0 * u;
            let mut tw = (play_r.x - tx - 10.0 * u).max(60.0 * u);
            if is_fav {
                self.text.draw(
                    canvas,
                    (tx, card.y + 30.0 * u),
                    ui::STAR,
                    14.5 * u,
                    Face::Icons,
                    Rgba::hex(0xf5b942),
                );
                tx += 19.0 * u;
                tw = (tw - 19.0 * u).max(40.0 * u);
            }
            let title_raw = self.display_name(&game);
            let title = self.text.fit(&title_raw, 15.0 * u, Face::Bold, tw);
            self.text.draw(canvas, (tx, card.y + 30.0 * u), &title, 15.0 * u, Face::Bold, c.text);
            let under_x = thumb.x + thumb.w + 12.0 * u;
            let under_w = (play_r.x - under_x - 10.0 * u).max(60.0 * u);
            let under = self.text.fit(&under_raw, 12.5 * u, Face::Regular, under_w);
            self.text.draw(
                canvas,
                (under_x, card.y + 52.0 * u),
                &under,
                12.5 * u,
                Face::Regular,
                c.dim,
            );

            let y0 = card.y.max(area.y);
            let y1 = (card.y + card.h).min(area.y + area.h);
            if y1 > y0 {
                self.hits
                    .push((Rect::new(card.x, y0, play_r.x - card.x, y1 - y0), Hit::Game(line)));
                self.hits.push((
                    Rect::new(play_r.x, y0, card.x + card.w - play_r.x, y1 - y0),
                    Hit::GamePlay(line),
                ));
            }
        }
        canvas.unclip();
    }

    /// Draws a mobile cover card: real box art when scraped, or a clean icon-only console card
    /// (without redundant title text inside the box, since the title is shown outside on mobile).
    fn draw_mobile_art(&mut self, canvas: &mut Canvas<'_>, card: Rect, game: &Entry, u: f32) {
        let theme = &{ self.theme };
        let c = &theme.colours;
        let (facts, picture) = self.facts_of(game);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref().map(|(s, _)| *s));
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        if let Some(image) = picture {
            cards::picture(canvas, card, &image, theme, u);
            if let Some(stage) = stage
                && card.w >= 86.0 * u
            {
                cards::stage(canvas, &mut self.text, card, stage, theme, u);
            }
            return;
        }
        let display = self.display_name(game);
        let sys = &SYSTEMS[game.system];
        let short = short_system_code(sys.folder);
        let logo = self.logos.systems[game.system].as_ref();
        crate::style::draw_no_art_card(
            canvas,
            &mut self.text,
            card,
            &display,
            sys.label,
            short,
            year,
            logo,
            c.system(game.system),
            theme,
            u * 0.88,
            false,
        );
        if let Some(stage) = stage
            && card.w >= 90.0 * u
        {
            cards::stage(canvas, &mut self.text, card, stage, theme, u);
        }
    }

    /// Draws the scrollable metadata facts + full description + source credit inside `body`.
    fn draw_mobile_detail_body(
        &mut self,
        canvas: &mut Canvas<'_>,
        body: Rect,
        facts: Option<&meta::Facts>,
        u: f32,
    ) {
        let c = self.theme.colours;
        let Some(facts) = facts else {
            self.detail_max_scroll = 0.0;
            self.detail_scroll = 0.0;
            return;
        };
        let meta_lines = cards::lines(facts, false);
        let desc = facts.description.as_ref().map(|d| d.value.trim()).filter(|s| !s.is_empty());
        let credit = cards::credit(facts);
        if meta_lines.is_empty() && desc.is_none() {
            self.detail_max_scroll = 0.0;
            self.detail_scroll = 0.0;
            return;
        }

        // Subtle top divider separating header from scrollable info body.
        canvas.fill(Rect::new(body.x, body.y, body.w, 1.0 * u), c.high.alpha(110));
        let inner = Rect::new(body.x, body.y + 8.0 * u, body.w, (body.h - 8.0 * u).max(1.0));
        let bar_space = 10.0 * u;
        let text_w = (inner.w - bar_space).max(80.0 * u);

        // Pre-wrap description lines so we know exact total content height before clipping/clamping.
        let meta_size = 13.0 * u;
        let meta_h = 20.0 * u;
        let desc_size = 14.0 * u;
        let desc_h = 20.5 * u;
        let credit_size = 12.0 * u;

        let wrapped_desc: Vec<String> = desc
            .map(|d| self.text.wrap(d, desc_size, Face::Regular, text_w, 120))
            .unwrap_or_default();

        let mut total_h = 4.0 * u;
        if !meta_lines.is_empty() {
            total_h += meta_lines.len() as f32 * meta_h + 8.0 * u;
        }
        if !wrapped_desc.is_empty() {
            total_h += wrapped_desc.len() as f32 * desc_h + 8.0 * u;
        }
        if credit.is_some() {
            total_h += 22.0 * u;
        }
        total_h += 8.0 * u;

        self.detail_max_scroll = (total_h - inner.h).max(0.0);
        self.detail_scroll = self.detail_scroll.clamp(0.0, self.detail_max_scroll);

        canvas.clip(inner);
        let mut y = inner.y + 16.0 * u - (self.detail_scroll + self.detail_over.offset);
        for (k, v) in &meta_lines {
            let key_txt = format!("{k}: ");
            let kw = self.text.draw(canvas, (inner.x, y), &key_txt, meta_size, Face::Bold, c.dim);
            let vfit = self.text.fit(v, meta_size, Face::Regular, (text_w - kw).max(40.0 * u));
            self.text.draw(canvas, (inner.x + kw, y), &vfit, meta_size, Face::Regular, c.text);
            y += meta_h;
        }
        if !meta_lines.is_empty() && !wrapped_desc.is_empty() {
            y += 6.0 * u;
        }
        for line in &wrapped_desc {
            if y >= inner.y - desc_h && y <= inner.y + inner.h + desc_h {
                self.text.draw(canvas, (inner.x, y), line, desc_size, Face::Regular, c.text);
            }
            y += desc_h;
        }
        if let Some(cred) = credit {
            y += 6.0 * u;
            let cfit = self.text.fit(&cred, credit_size, Face::Regular, text_w);
            self.text.draw(canvas, (inner.x, y), &cfit, credit_size, Face::Regular, c.dim);
        }

        // Draw a visible scrollbar indicator whenever the body overflows.
        if self.detail_max_scroll > 1.0 {
            let track_x = inner.x + inner.w - 4.0 * u;
            let track_h = inner.h;
            let thumb_h = ((inner.h / total_h) * track_h).clamp(24.0 * u, track_h * 0.85);
            let frac = self.detail_scroll / self.detail_max_scroll;
            let thumb_y = inner.y + frac * (track_h - thumb_h);
            canvas.rounded(Rect::new(track_x, inner.y, 3.5 * u, track_h), 2.0 * u, c.raised);
            canvas.rounded(Rect::new(track_x, thumb_y, 3.5 * u, thumb_h), 2.0 * u, c.dim);
        }
        canvas.unclip();
    }

    pub(crate) fn draw_mobile_detail_sheet(
        &mut self,
        canvas: &mut Canvas<'_>,
        fm: crate::mobile::FrameMetrics,
    ) {
        let c = self.theme.colours;
        let u = fm.u;
        let Some(group) = self.chosen_group().cloned() else {
            self.info_overlay = None;
            return;
        };
        let game = self.entry(group.chosen()).clone();
        let display = self.display_name(&game);
        let (facts, _) = self.facts_of(&game);
        let full = Rect::new(0.0, 0.0, fm.size.0, fm.size.1);
        canvas.fill(full, c.shade);
        self.hits.push((full, Hit::InfoOutside));

        let safe = fm.safe;
        let pad = 16.0 * u;
        let btns = self.info_overlay_buttons();
        // Filter out Play, Favorite (shown as dedicated Star button in header), and Close (X button).
        let secondary: Vec<(usize, &str, &str)> = btns
            .iter()
            .enumerate()
            .filter(|(_, (_, _, b))| {
                !matches!(b, InfoBtn::Play | InfoBtn::Favorite | InfoBtn::Close)
            })
            .map(|(i, (ic, lb, _))| (i, *ic, *lb))
            .collect();
        let play_idx = btns.iter().position(|(_, _, b)| *b == InfoBtn::Play).unwrap_or(0);
        let is_fav = self.is_group_favorite(&group);
        let fav_col = Rgba::hex(0xf5b942);

        if fm.portrait {
            // Bottom sheet anchored cleanly above gesture inset; grow when description/facts exist
            // so the user has comfortable space to read and scroll long descriptions.
            let has_body = facts.as_ref().is_some_and(|f| {
                f.description.as_ref().is_some_and(|d| !d.value.trim().is_empty())
                    || !cards::lines(f, false).is_empty()
            });
            let target_h =
                if has_body { (safe.h * 0.72).clamp(430.0 * u, 560.0 * u) } else { 318.0 * u };
            let sheet_h = target_h.min(safe.h - 24.0 * u);
            let sheet_y = safe.y + safe.h - sheet_h;
            // Extend background fill cleanly to bottom edge of screen.
            let bg_rect = Rect::new(0.0, sheet_y, fm.size.0, fm.size.1 - sheet_y);
            canvas.rounded(bg_rect, 22.0 * u, c.panel);
            canvas.fill(
                Rect::new(0.0, sheet_y + 22.0 * u, fm.size.0, fm.size.1 - sheet_y - 22.0 * u),
                c.panel,
            );
            self.hits.push((bg_rect, Hit::InfoPanel));

            // Drag handle pill.
            canvas.rounded(
                Rect::new((fm.size.0 - 40.0 * u) * 0.5, sheet_y + 8.0 * u, 40.0 * u, 4.0 * u),
                2.0 * u,
                c.high,
            );

            // Top-right Close and Favorite Star buttons.
            let close_s = 38.0 * u;
            let close_r =
                Rect::new(safe.x + safe.w - pad - close_s, sheet_y + 14.0 * u, close_s, close_s);
            canvas.rounded(close_r, close_s * 0.5, c.raised);
            self.text.draw_centred(
                canvas,
                (close_r.x + close_r.w * 0.5, close_r.y + close_r.h * 0.5 + 5.5 * u),
                ui::CLOSE,
                15.0 * u,
                Face::Icons,
                c.text,
            );
            self.hits.push((close_r, Hit::InfoOutside));

            let show_fav = !self.picker_hides(Hit::DetailFavorite);
            let fav_r = if show_fav {
                Rect::new(close_r.x - close_s - 8.0 * u, close_r.y, close_s, close_s)
            } else {
                Rect::new(close_r.x, close_r.y, 0.0, close_s)
            };
            if show_fav {
                let back = if is_fav { fav_col.alpha(48) } else { c.raised };
                canvas.rounded(fav_r, close_s * 0.5, back);
                if is_fav {
                    canvas.outline(fav_r, close_s * 0.5, 1.5 * u, fav_col);
                }
                self.text.draw_centred(
                    canvas,
                    (fav_r.x + fav_r.w * 0.5, fav_r.y + fav_r.h * 0.5 + 5.5 * u),
                    ui::STAR,
                    17.0 * u,
                    Face::Icons,
                    if is_fav { fav_col } else { c.dim },
                );
                self.hits.push((fav_r, Hit::DetailFavorite));
            }

            // Top row: optional Hero backdrop tint behind header + cover art + title + file info.
            let (hero_img, logo_img, _box_img, _blur_img) = self.artwork_of(&game);
            if let Some(hero) = hero_img.as_deref() {
                let banner = Rect::new(0.0, sheet_y, fm.size.0, 152.0 * u);
                let under = Rect { h: banner.h - crate::draw::UNDER_SHADES, ..banner };
                canvas.image_rounded(under, 22.0 * u, hero, 0.52, true);
                canvas.fade_v(banner, c.panel, false);
                if let Some(logo) = logo_img.as_deref() {
                    let lw = (safe.w * 0.44).min(170.0 * u);
                    let lh = 46.0 * u;
                    canvas.image_contain(
                        Rect::new(safe.x + safe.w - pad - lw, sheet_y + 62.0 * u, lw, lh),
                        logo,
                        0.92,
                    );
                }
            }
            let top_y = sheet_y + 26.0 * u;
            let art_w = (100.0 * u).min(safe.w * 0.30);
            let art_h = art_w * 1.26;
            let art = Rect::new(safe.x + pad, top_y, art_w, art_h);
            self.draw_mobile_art(canvas, art, &game, u * 0.85);

            let ix = art.x + art.w + 12.0 * u;
            let iw = (fav_r.x - ix - 8.0 * u).max(80.0 * u);
            let sys = &SYSTEMS[game.system];
            let pw = (self.text.width(sys.label, 12.0 * u, Face::Bold) + 16.0 * u).min(iw);
            let pill = Rect::new(ix, top_y, pw, 22.0 * u);
            canvas.rounded(pill, 7.0 * u, c.system(game.system));
            let sys_fit = self.text.fit(sys.label, 12.0 * u, Face::Bold, (pw - 10.0 * u).max(16.0));
            self.text.draw_centred(
                canvas,
                (pill.x + pill.w * 0.5, pill.y + pill.h * 0.5 + 4.0 * u),
                &sys_fit,
                12.0 * u,
                Face::Bold,
                Rgba::hex(0xffffff),
            );

            let mut ty = pill.y + pill.h + 24.0 * u;
            let title_face = if self.theme.style == crate::theme::UiStyle::Folio {
                Face::SerifBold
            } else {
                Face::Bold
            };
            for line in self.text.wrap(&display, 17.5 * u, title_face, iw, 2) {
                self.text.draw(canvas, (ix, ty), &line, 17.5 * u, title_face, c.text);
                ty += 21.5 * u;
            }
            let file = game.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let file_raw = format!("{file} ({})", bytes(game.size));
            let file_fit =
                self.text.fit(&file_raw, 12.5 * u, Face::Regular, safe.x + safe.w - pad - ix);
            self.text.draw(canvas, (ix, ty + 4.0 * u), &file_fit, 12.5 * u, Face::Regular, c.dim);

            // Scrollable facts + full description between art row and fixed action buttons.
            let desc_y = top_y + art_h + 14.0 * u;
            let sec_h = 44.0 * u;
            let play_h = 50.0 * u;
            let sec_y = safe.y + safe.h - pad - sec_h;
            let play_y = sec_y - 10.0 * u - play_h;
            if play_y > desc_y + 20.0 * u {
                let body =
                    Rect::new(safe.x + pad, desc_y, safe.w - pad * 2.0, play_y - desc_y - 10.0 * u);
                self.draw_mobile_detail_body(canvas, body, facts.as_deref(), u);
            } else {
                self.detail_max_scroll = 0.0;
                self.detail_scroll = 0.0;
            }

            // Full-width Play primary button.
            let focused_btn = self.info_overlay.unwrap_or(0);
            let play_r = Rect::new(safe.x + pad, play_y, safe.w - pad * 2.0, play_h);
            canvas.rounded(play_r, 14.0 * u, c.accent);
            if focused_btn == play_idx {
                canvas.outline(play_r, 14.0 * u, 2.5 * u, Rgba::hex(0xffffff));
            }
            self.text.draw_centred(
                canvas,
                (play_r.x + play_r.w * 0.5, play_r.y + play_r.h * 0.5 + 6.0 * u),
                "Play Game",
                16.5 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((play_r, Hit::InfoAction(play_idx)));

            // Secondary action row.
            if !secondary.is_empty() {
                let gap = 8.0 * u;
                let bw = (safe.w - pad * 2.0 - gap * (secondary.len() as f32 - 1.0))
                    / secondary.len() as f32;
                for (col, (btn_idx, icon, label)) in secondary.iter().enumerate() {
                    let r = Rect::new(safe.x + pad + col as f32 * (bw + gap), sec_y, bw, sec_h);
                    canvas.rounded(r, 11.0 * u, c.raised);
                    if focused_btn == *btn_idx {
                        canvas.outline(r, 11.0 * u, 2.5 * u, c.accent);
                    }
                    let text_fit = self.text.fit(label, 12.5 * u, Face::Bold, bw - 12.0 * u);
                    if bw > 82.0 * u {
                        self.text.draw_centred(
                            canvas,
                            (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                            &text_fit,
                            12.5 * u,
                            Face::Bold,
                            c.text,
                        );
                    } else {
                        self.text.draw_centred(
                            canvas,
                            (r.x + r.w * 0.5, r.y + r.h * 0.5 + 5.5 * u),
                            icon,
                            16.0 * u,
                            Face::Icons,
                            c.text,
                        );
                    }
                    self.hits.push((r, Hit::InfoAction(*btn_idx)));
                }
            }
        } else {
            // Landscape centered modal card inside safe area.
            let w = (safe.w - 32.0 * u).min(640.0 * u);
            let h = (safe.h - 20.0 * u).min(340.0 * u);
            let panel = Rect::new(safe.x + (safe.w - w) * 0.5, safe.y + (safe.h - h) * 0.5, w, h);
            canvas.rounded(panel, 18.0 * u, c.panel);
            canvas.outline(panel, 18.0 * u, 1.5 * u, c.high);
            self.hits.push((panel, Hit::InfoPanel));

            let close_s = 36.0 * u;
            let close_r =
                Rect::new(panel.x + panel.w - pad - close_s, panel.y + 12.0 * u, close_s, close_s);
            canvas.rounded(close_r, close_s * 0.5, c.raised);
            self.text.draw_centred(
                canvas,
                (close_r.x + close_r.w * 0.5, close_r.y + close_r.h * 0.5 + 5.5 * u),
                ui::CLOSE,
                15.0 * u,
                Face::Icons,
                c.text,
            );
            self.hits.push((close_r, Hit::InfoOutside));

            let show_fav = !self.picker_hides(Hit::DetailFavorite);
            let fav_r = if show_fav {
                Rect::new(close_r.x - close_s - 8.0 * u, close_r.y, close_s, close_s)
            } else {
                Rect::new(close_r.x, close_r.y, 0.0, close_s)
            };
            if show_fav {
                let back = if is_fav { fav_col.alpha(48) } else { c.raised };
                canvas.rounded(fav_r, close_s * 0.5, back);
                if is_fav {
                    canvas.outline(fav_r, close_s * 0.5, 1.5 * u, fav_col);
                }
                self.text.draw_centred(
                    canvas,
                    (fav_r.x + fav_r.w * 0.5, fav_r.y + fav_r.h * 0.5 + 5.5 * u),
                    ui::STAR,
                    16.0 * u,
                    Face::Icons,
                    if is_fav { fav_col } else { c.dim },
                );
                self.hits.push((fav_r, Hit::DetailFavorite));
            }

            let art_w = (w * 0.30).min(180.0 * u);
            let art = Rect::new(panel.x + pad, panel.y + pad, art_w, h - pad * 2.0);
            self.draw_mobile_art(canvas, art, &game, u * 0.9);

            let ix = art.x + art.w + 16.0 * u;
            let iw = (panel.x + panel.w - pad - ix).max(160.0 * u);
            let sys = &SYSTEMS[game.system];
            let pw = self.text.width(sys.name, 12.0 * u, Face::Bold) + 16.0 * u;
            let pill = Rect::new(ix, panel.y + pad, pw.min(fav_r.x - ix - 8.0 * u), 22.0 * u);
            canvas.rounded(pill, 7.0 * u, c.system(game.system));
            let sfit = self.text.fit(sys.name, 12.0 * u, Face::Bold, pill.w - 10.0 * u);
            self.text.draw_centred(
                canvas,
                (pill.x + pill.w * 0.5, pill.y + pill.h * 0.5 + 4.0 * u),
                &sfit,
                12.0 * u,
                Face::Bold,
                Rgba::hex(0xffffff),
            );

            let mut ty = pill.y + pill.h + 24.0 * u;
            for line in self.text.wrap(&display, 19.0 * u, Face::Bold, iw, 2) {
                self.text.draw(canvas, (ix, ty), &line, 19.0 * u, Face::Bold, c.text);
                ty += 23.0 * u;
            }
            let file = game.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let file_raw = format!("{file} ({})", bytes(game.size));
            let file_fit = self.text.fit(&file_raw, 12.5 * u, Face::Regular, iw);
            self.text.draw(canvas, (ix, ty + 4.0 * u), &file_fit, 12.5 * u, Face::Regular, c.dim);

            let sec_h = 40.0 * u;
            let play_h = 46.0 * u;
            let sec_y = panel.y + panel.h - pad - sec_h;
            let play_y = sec_y - 8.0 * u - play_h;
            let body_y = ty + 16.0 * u;
            if play_y > body_y + 24.0 * u {
                let body = Rect::new(ix, body_y, iw, play_y - body_y - 8.0 * u);
                self.draw_mobile_detail_body(canvas, body, facts.as_deref(), u);
            } else {
                self.detail_max_scroll = 0.0;
                self.detail_scroll = 0.0;
            }
            let focused_btn = self.info_overlay.unwrap_or(0);
            let play_r = Rect::new(ix, play_y, iw, play_h);
            canvas.rounded(play_r, 12.0 * u, c.accent);
            if focused_btn == play_idx {
                canvas.outline(play_r, 12.0 * u, 2.5 * u, Rgba::hex(0xffffff));
            }
            self.text.draw_centred(
                canvas,
                (play_r.x + play_r.w * 0.5, play_r.y + play_r.h * 0.5 + 5.5 * u),
                "Play Game",
                15.5 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((play_r, Hit::InfoAction(play_idx)));

            if !secondary.is_empty() {
                let gap = 8.0 * u;
                let bw = (iw - gap * (secondary.len() as f32 - 1.0)) / secondary.len() as f32;
                for (col, (btn_idx, _, label)) in secondary.iter().enumerate() {
                    let r = Rect::new(ix + col as f32 * (bw + gap), sec_y, bw, sec_h);
                    canvas.rounded(r, 10.0 * u, c.raised);
                    if focused_btn == *btn_idx {
                        canvas.outline(r, 10.0 * u, 2.5 * u, c.accent);
                    }
                    let lf = self.text.fit(label, 12.5 * u, Face::Bold, bw - 8.0 * u);
                    self.text.draw_centred(
                        canvas,
                        (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                        &lf,
                        12.5 * u,
                        Face::Bold,
                        c.text,
                    );
                    self.hits.push((r, Hit::InfoAction(*btn_idx)));
                }
            }
        }
    }

    pub(crate) fn draw_mobile_versions(
        &mut self,
        canvas: &mut Canvas<'_>,
        fm: crate::mobile::FrameMetrics,
    ) {
        let c = self.theme.colours;
        let u = fm.u;
        let Some(group) = self.chosen_group().cloned() else { return };
        let full = Rect::new(0.0, 0.0, fm.size.0, fm.size.1);
        canvas.fill(full, c.shade);
        self.hits.push((full, Hit::Outside));

        let safe = fm.safe;
        let pad = 16.0 * u;
        let row_h = 54.0 * u;
        let show_pin = group.versions.len() > 1;
        let pin_h = if show_pin { 48.0 * u } else { 0.0 };
        let w = (safe.w - pad * 2.0).min(480.0 * u);
        let max_h = safe.h - 40.0 * u;
        let h =
            (64.0 * u + group.versions.len() as f32 * (row_h + 8.0 * u) + pin_h + pad).min(max_h);
        let panel = Rect::new(safe.x + (safe.w - w) * 0.5, safe.y + (safe.h - h) * 0.5, w, h);
        canvas.rounded(panel, 18.0 * u, c.panel);
        canvas.outline(panel, 18.0 * u, 1.5 * u, c.high);
        self.hits.push((panel, Hit::InfoPanel));

        let pinned_idx = self.pinned_version_index(&group);
        self.text.draw(
            canvas,
            (panel.x + pad, panel.y + 36.0 * u),
            "Choose Version",
            18.0 * u,
            Face::Bold,
            c.text,
        );
        let list_bottom = panel.y + panel.h - pad - pin_h;
        let mut y = panel.y + 56.0 * u;
        for (line, &entry_at) in group.versions.iter().enumerate() {
            if y + row_h > list_bottom {
                break;
            }
            let entry = self.entry(entry_at);
            let r = Rect::new(panel.x + pad, y, w - pad * 2.0, row_h);
            let active = !self.versions_focus_checkbox && self.versions == Some(line);
            canvas.rounded(r, 12.0 * u, if active { c.accent } else { c.raised });
            let mut label =
                entry.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if pinned_idx == Some(line) {
                label = format!("{label}  (pinned)");
            }
            let fit = self.text.fit(&label, 14.0 * u, Face::Bold, r.w - 24.0 * u);
            let fg = if active { c.on_accent } else { c.text };
            self.text.draw(
                canvas,
                (r.x + 12.0 * u, r.y + r.h * 0.5 + 5.0 * u),
                &fit,
                14.0 * u,
                Face::Bold,
                fg,
            );
            self.hits.push((r, Hit::Version(line)));
            y += row_h + 8.0 * u;
        }
        if show_pin {
            let cb_r = Rect::new(
                panel.x + pad,
                panel.y + panel.h - pad - 40.0 * u,
                w - pad * 2.0,
                40.0 * u,
            );
            canvas.rounded(
                cb_r,
                10.0 * u,
                if self.versions_focus_checkbox { c.high } else { c.raised },
            );
            if self.versions_focus_checkbox {
                canvas.outline(cb_r, 10.0 * u, 1.5 * u, c.accent);
            }
            let box_s = 20.0 * u;
            let bx = Rect::new(cb_r.x + 12.0 * u, cb_r.y + (cb_r.h - box_s) * 0.5, box_s, box_s);
            canvas.rounded(bx, 5.0 * u, if self.versions_pin_checked { c.accent } else { c.panel });
            canvas.outline(
                bx,
                5.0 * u,
                1.5 * u,
                if self.versions_pin_checked { c.accent } else { c.dim },
            );
            if self.versions_pin_checked {
                self.text.draw_centred(
                    canvas,
                    (bx.x + bx.w * 0.5, bx.y + bx.h * 0.5 + 4.5 * u),
                    ui::CHECK,
                    13.0 * u,
                    Face::Icons,
                    c.on_accent,
                );
            }
            let lbl = self.text.fit(
                "Always launch this version",
                13.5 * u,
                Face::Bold,
                cb_r.w - 46.0 * u,
            );
            self.text.draw(
                canvas,
                (bx.x + bx.w + 10.0 * u, cb_r.y + cb_r.h * 0.5 + 4.5 * u),
                &lbl,
                13.5 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((cb_r, Hit::VersionPinToggle));
        }
    }

    pub(crate) fn draw_search_bar(&mut self, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
        canvas.push_region(
            forge_app::ui_inspect::UiRegionKind::SearchBar,
            "search_bar",
            "Search",
            bar,
        );
        let c = self.theme.colours;
        canvas.rounded(bar, 10.0 * u, if self.search.open { c.raised } else { c.panel });
        if self.search.open {
            canvas.outline(bar, 10.0 * u, 2.0 * u, c.accent);
        }
        let baseline = bar.y + bar.h / 2.0 + 6.0 * u;
        let mut x = bar.x + 16.0 * u;
        x += self.text.draw(canvas, (x, baseline), ui::SEARCH, 17.0 * u, Face::Icons, c.dim)
            + 10.0 * u;
        let query = self.search.query.clone();
        if query.is_empty() {
            self.text.draw(
                canvas,
                (x + 3.0 * u, baseline),
                "Type to search games...",
                16.0 * u,
                Face::Regular,
                c.dim,
            );
            if self.search.open && crate::draw::caret_visible(Instant::now()) {
                canvas.fill(
                    Rect::new(x, bar.y + 11.0 * u, (2.0 * u).max(1.5), bar.h - 22.0 * u),
                    c.accent,
                );
            }
        } else {
            x += self.text.draw(canvas, (x, baseline), &query, 18.0 * u, Face::Regular, c.text);
            if self.search.open && crate::draw::caret_visible(Instant::now()) {
                canvas.fill(
                    Rect::new(x + 2.0 * u, bar.y + 11.0 * u, (2.0 * u).max(1.5), bar.h - 22.0 * u),
                    c.accent,
                );
            }
        }
        let found = self.visible().len();
        let count = if found == 1 { "1 game".to_owned() } else { format!("{found} games") };
        let width = self.text.width(&count, 15.0 * u, Face::Regular);
        let count_x = bar.x + bar.w - width - 16.0 * u;
        self.text.draw(canvas, (count_x, baseline), &count, 15.0 * u, Face::Regular, c.dim);

        // Persistent search-scope checkbox pill ("Limit to <Tab>").
        let scope_label = if self.active_tab() == TabKind::All {
            "Limit to tab".to_owned()
        } else {
            format!("{} only", self.active_tab_label())
        };
        let box_s = 16.0 * u;
        let lw = self.text.width(&scope_label, 13.5 * u, Face::Bold);
        let pill_w = box_s + lw + 24.0 * u;
        let pill_h = (bar.h - 8.0 * u).max(38.0 * u).min(bar.h);
        let pill =
            Rect::new(count_x - pill_w - 14.0 * u, bar.y + (bar.h - pill_h) * 0.5, pill_w, pill_h);
        let show_pill = pill.x > x + 16.0 * u;
        let search_hit = if show_pill {
            Rect::new(bar.x, bar.y, (pill.x - bar.x - 4.0 * u).max(40.0 * u), bar.h)
        } else {
            bar
        };
        self.hits.push((search_hit, Hit::Search));
        if show_pill {
            let checked = self.search_limit_to_tab;
            canvas.rounded(pill, 8.0 * u, if checked { c.accent.alpha(42) } else { c.panel });
            let box_r = Rect::new(pill.x + 8.0 * u, pill.y + (pill.h - box_s) * 0.5, box_s, box_s);
            canvas.rounded(box_r, 4.0 * u, if checked { c.accent } else { c.raised });
            if !checked {
                canvas.outline(box_r, 4.0 * u, 1.2 * u, c.high);
            } else {
                self.text.draw_centred(
                    canvas,
                    (box_r.x + box_r.w * 0.5, box_r.y + box_r.h * 0.5 + 3.5 * u),
                    ui::CHECK,
                    11.0 * u,
                    Face::Icons,
                    c.on_accent,
                );
            }
            self.text.draw(
                canvas,
                (box_r.x + box_r.w + 7.0 * u, baseline - 0.5 * u),
                &scope_label,
                13.5 * u,
                Face::Bold,
                if checked { c.text } else { c.dim },
            );
            self.hits.push((pill, Hit::SearchLimitToggle));
        }
    }

    pub(crate) fn draw_keyboard(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        canvas.push_region(
            forge_app::ui_inspect::UiRegionKind::Osk,
            "osk",
            "On-Screen Keyboard",
            area,
        );
        let c = self.theme.colours;
        let light = crate::style::is_light(c.background);
        let pad_x = 16.0 * u;
        let card = Rect::new(
            area.x + pad_x,
            area.y + 2.0 * u,
            (area.w - pad_x * 2.0).max(200.0 * u),
            (area.h - 4.0 * u).max(120.0 * u),
        );
        let rad = 16.0 * u;
        if canvas.is_gpu() {
            canvas.shadow(card, rad, 14.0 * u, 4.0 * u, Rgba(0, 0, 0, 110));
        }
        let panel_bg = if light { Rgba(255, 255, 255, 242) } else { Rgba(13, 20, 36, 242) };
        let border = if light { c.high } else { Rgba(255, 255, 255, 36) };
        canvas.rounded(card, rad, panel_bg);
        canvas.outline(card, rad, 1.2, border);

        // Compact controller hint strip along top of the OSK card
        let hint_h = 22.0 * u;
        let hint = "D-Pad / Stick: Move    A: Type    X: Backspace    Start: Done    B: Close";
        let hfit = self.text.fit(hint, 11.5 * u, Face::Regular, card.w - 28.0 * u);
        self.text.draw_centred(
            canvas,
            (card.x + card.w * 0.5, card.y + 15.5 * u),
            &hfit,
            11.5 * u,
            Face::Regular,
            c.dim,
        );

        let width = (card.w - 28.0 * u).min(900.0 * u);
        let unit = width / 13.0;
        let left = card.x + (card.w - width) * 0.5;
        let rows_top = card.y + hint_h + 6.0 * u;
        let rows_avail = (card.y + card.h - 10.0 * u - rows_top).max(80.0 * u);
        let row_step = (rows_avail / 4.0).clamp(28.0 * u, 50.0 * u);
        let key_h = (row_step - 6.0 * u).max(22.0 * u);
        let font_sz = (key_h * 0.44).clamp(13.0 * u, 18.5 * u);
        let (chosen_row, chosen_unit) = self.search.keys.unwrap_or((0, 0));
        let (chosen_at, _) = Self::key_at(chosen_row, chosen_unit);
        for (row, keys) in keyboard().iter().enumerate() {
            let y = rows_top + row as f32 * row_step;
            let mut start = 0;
            for (at, &(key, span)) in keys.iter().enumerate() {
                let x = left + start as f32 * unit + 3.0 * u;
                let place = Rect::new(x, y, span as f32 * unit - 6.0 * u, key_h);
                let chosen = row == chosen_row && at == chosen_at;
                if chosen && canvas.is_gpu() {
                    canvas.focus_glow(place, 9.0 * u, 10.0 * u, c.accent.alpha(140));
                }
                canvas.rounded(place, 9.0 * u, if chosen { c.accent } else { c.raised });
                if !chosen {
                    canvas.outline(place, 9.0 * u, 1.0, border);
                }
                let label = match key {
                    Key::Char(ch) => ch.to_string(),
                    Key::Space => "Space".into(),
                    Key::Delete => "Delete".into(),
                    Key::Done => "Done".into(),
                };
                let fg = if chosen { c.on_accent } else { c.text };
                let centre = (place.x + place.w * 0.5, place.y + place.h * 0.5 + font_sz * 0.36);
                self.text.draw_centred(canvas, centre, &label, font_sz, Face::Bold, fg);
                self.hits.push((place, Hit::Key(row, start)));
                start += span;
            }
        }
    }

    /// Says that the server is not there yet, with a way to another source.
    fn draw_source(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) -> bool {
        let Some(source) = self.source.clone() else { return false };
        let c = self.theme.colours;
        let w = (area.w - 32.0 * u).min(460.0 * u);
        let title = match source.why {
            Some(_) => format!("{} cannot be reached", source.name),
            None => format!("Connecting to {}...", source.name),
        };
        let why = source.why.as_deref().unwrap_or_default();
        let lines = self.text.wrap(why, 13.5 * u, Face::Regular, w - 36.0 * u, 3);
        let h = (206.0 + 20.0 * lines.len() as f32) * u;
        let card = Rect::new(
            area.x + (area.w - w) * 0.5,
            area.y + ((area.h - h) * 0.42).max(12.0 * u),
            w,
            h,
        );
        canvas.rounded(card, 18.0 * u, c.panel);
        canvas.outline(card, 18.0 * u, 1.5 * u, c.high);
        let cx = card.x + w * 0.5;
        if source.why.is_none() {
            let elapsed = source.started.map_or(0.0, |t| t.elapsed().as_secs_f32());
            crate::style::draw_spinner(
                canvas,
                (cx, card.y + 42.0 * u),
                16.0 * u,
                elapsed,
                c.accent,
            );
        } else {
            self.text.draw_centred(
                canvas,
                (cx, card.y + 48.0 * u),
                ui::CLOUD_DOWN,
                36.0 * u,
                Face::Icons,
                c.accent,
            );
        }
        let title = self.text.fit(&title, 20.0 * u, Face::Bold, w - 36.0 * u).into_owned();
        self.text.draw_centred(
            canvas,
            (cx, card.y + 88.0 * u),
            &title,
            20.0 * u,
            Face::Bold,
            c.text,
        );
        let mut y = card.y + 114.0 * u;
        if lines.is_empty() && source.why.is_none() {
            let sub = self.text.fit(
                "Signing in with server key and loading library...",
                13.5 * u,
                Face::Regular,
                w - 36.0 * u,
            );
            self.text.draw_centred(canvas, (cx, y), &sub, 13.5 * u, Face::Regular, c.dim);
        } else {
            for line in lines {
                self.text.draw_centred(canvas, (cx, y), &line, 13.5 * u, Face::Regular, c.dim);
                y += 20.0 * u;
            }
        }
        let gap = 10.0 * u;
        let mut buttons = vec![
            ("Switch Source", Hit::SwitchSource, c.accent, c.on_accent),
            ("Try Again", Hit::RetrySource, c.raised, c.text),
        ];
        buttons.retain(|&(_, hit, ..)| !self.picker_hides(hit));
        let n = buttons.len().max(1) as f32;
        let bw = (w - 36.0 * u - gap * (n - 1.0)) / n;
        for (i, (label, hit, back, front)) in buttons.into_iter().enumerate() {
            let x = card.x + 18.0 * u + i as f32 * (bw + gap);
            let r = Rect::new(x, card.y + h - 66.0 * u, bw, 48.0 * u);
            canvas.rounded(r, 12.0 * u, back);
            let at = (r.x + bw * 0.5, r.y + r.h * 0.5 + 5.5 * u);
            self.text.draw_centred(canvas, at, label, 15.0 * u, Face::Bold, front);
            self.hits.push((r, hit));
        }
        true
    }

    pub(crate) fn draw_empty(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        if self.draw_source(canvas, area, u) {
            return;
        }
        let c = self.theme.colours;
        let card_w = (area.w * 0.62).clamp(480.0 * u, 680.0 * u).min(area.w - 40.0 * u);
        let card_h = 310.0 * u;
        let card = Rect::new(
            area.x + (area.w - card_w) / 2.0,
            area.y + (area.h - card_h) / 2.0 - 10.0 * u,
            card_w,
            card_h,
        );
        canvas.rounded(card, 18.0 * u, c.panel);
        canvas.outline(card, 18.0 * u, 1.5 * u, c.high);
        let cx = card.x + card.w / 2.0;
        let mut y = card.y + 62.0 * u;
        self.text.draw_centred(canvas, (cx, y), ui::FOLDER_OPEN, 44.0 * u, Face::Icons, c.accent);
        y += 42.0 * u;
        self.text.draw_centred(
            canvas,
            (cx, y),
            "Welcome to emuforge",
            28.0 * u,
            Face::Bold,
            c.text,
        );
        y += 28.0 * u;
        let sub = "Select your ROMs folder to automatically discover games by console folder name.";
        let sub_fit = self.text.fit(sub, 15.0 * u, Face::Regular, card.w - 48.0 * u);
        self.text.draw_centred(canvas, (cx, y), &sub_fit, 15.0 * u, Face::Regular, c.dim);
        y += 22.0 * u;
        let sub2 = "Supports ES-DE shortnames (nes, snes, md, gb, gba, nds, n64, xbox, ...) & No-Intro names.";
        let sub2_fit = self.text.fit(sub2, 13.5 * u, Face::Regular, card.w - 48.0 * u);
        self.text.draw_centred(canvas, (cx, y), &sub2_fit, 13.5 * u, Face::Regular, c.dim);
        y += 34.0 * u;

        // Primary CTA: Add ROM Folder + Secondary: Connect to Server (native) + Open Settings
        let mut btns: Vec<(&str, &str, Hit, bool)> = Vec::new();
        if !self.picker_hides(Hit::EmptyAddFolder) {
            btns.push((ui::PLUS, "Add ROM Folder", Hit::EmptyAddFolder, true));
        }
        if !cfg!(target_family = "wasm") && !self.picker_hides(Hit::EmptyPair) {
            btns.push((ui::CLOUD_DOWN, "Connect to Server", Hit::EmptyPair, false));
        }
        if !self.picker_hides(Hit::Settings) {
            btns.push((ui::GEAR, "Settings", Hit::Settings, false));
        }
        let gap = 12.0 * u;
        let btn_h = 44.0 * u;
        let pad_x = 24.0 * u;
        let widths: Vec<f32> = btns
            .iter()
            .map(|(icon, label, _, primary)| {
                let sz = if *primary { 15.0 * u } else { 14.5 * u };
                let iw = self.text.width(icon, 16.0 * u, Face::Icons);
                let lw = self.text.width(label, sz, Face::Bold);
                iw + 8.0 * u + lw + 28.0 * u
            })
            .collect();
        let (places, _) = crate::style::flow(
            &widths,
            (card.x + pad_x, y),
            (card.w - pad_x * 2.0).max(160.0 * u),
            btn_h,
            gap,
        );
        // Center single-row layout cleanly inside the card.
        let one_row =
            places.first().zip(places.last()).is_some_and(|(a, b)| (a.y - b.y).abs() < 1.0);
        let shift_x = if one_row {
            let right = places.last().map_or(card.x + pad_x, |r| r.x + r.w);
            let row_w = right - (card.x + pad_x);
            ((card.w - pad_x * 2.0 - row_w) * 0.5).max(0.0)
        } else {
            0.0
        };
        for (mut btn, (icon, label, hit, primary)) in places.into_iter().zip(btns) {
            btn.x += shift_x;
            let (bg, fg) = if primary { (c.accent, c.on_accent) } else { (c.raised, c.text) };
            let sz = if primary { 15.0 * u } else { 14.5 * u };
            canvas.rounded(btn, 11.0 * u, bg);
            let iw = self.text.width(icon, 16.0 * u, Face::Icons);
            let lw = self.text.width(label, sz, Face::Bold);
            let bx = btn.x + (btn.w - (iw + 7.0 * u + lw)) * 0.5;
            let by = btn.y + btn.h * 0.64;
            self.text.draw(canvas, (bx, by), icon, 16.0 * u, Face::Icons, fg);
            self.text.draw(canvas, (bx + iw + 7.0 * u, by), label, sz, Face::Bold, fg);
            self.hits.push((btn, hit));
        }

        if let Some(last) = self.empty.last() {
            let note = self.text.fit(last, 12.5 * u, Face::Regular, card.w - 40.0 * u);
            self.text.draw_centred(
                canvas,
                (cx, card.y + card.h - 22.0 * u),
                &note,
                12.5 * u,
                Face::Regular,
                c.dim,
            );
        }
    }

    fn start_menu_items(&self) -> Vec<(&'static str, String, String, StartAction)> {
        let sys_label = self
            .active_tab_system()
            .map_or_else(|| "All Systems".to_owned(), |s| SYSTEMS[s].label.to_owned());
        let arcade = crate::system(crate::identify::ARCADE_FOLDER);
        let has_arcade = arcade.is_some_and(|at| self.system_count(at) > 0);
        // The default one alone goes without saying.
        let asks = |system| {
            let (consoles, arcade) = (self.provider, self.arcade_provider);
            let name = ProviderChoice::named(consoles, arcade, system, has_arcade);
            if name == ProviderChoice::RegVault.short() { String::new() } else { name }
        };
        let allow_curation = !self.kids_mode && self.permissions.allows_library_curation();
        let mut items = Vec::new();
        if let Some(group) = self.chosen_group() {
            let title = self.display_name(self.entry(group.chosen()));
            if allow_curation {
                items.push((
                    ui::EDIT,
                    "Edit Title Metadata".into(),
                    title.clone(),
                    StartAction::EditTitle,
                ));
                items.push((
                    ui::IMAGE,
                    "Change Artwork".into(),
                    title.clone(),
                    StartAction::ChangeArtwork,
                ));
            }
            if self.can_manage_kids() {
                let in_kids = self.is_group_kids(group);
                items.push((
                    ui::STAR,
                    if in_kids { "Remove from Kids".into() } else { "Add to Kids".into() },
                    title,
                    StartAction::ToggleKidsGame,
                ));
            }
        }
        if allow_curation && !self.library.games.is_empty() {
            items.push((
                ui::CLOUD_DOWN,
                format!("Scrape {sys_label} (Missing)"),
                asks(self.active_tab_system()),
                StartAction::ScrapeCurrent,
            ));
            items.push((
                ui::SPARKLE,
                "Scrape Entire Library (Missing)".into(),
                asks(None),
                StartAction::ScrapeAll,
            ));
        }
        if allow_curation {
            items.push((
                ui::PLUS,
                "Add ROM Folder".into(),
                "ES-DE / No-Intro".into(),
                StartAction::AddRomFolder,
            ));
            items.push((
                ui::REFRESH,
                "Rescan ROM Folders".into(),
                String::new(),
                StartAction::Rescan,
            ));
        }
        let view_lbl = crate::shells::shell_layout_label(self.theme.style, self.layout);
        items.push((
            self.layout.icon(),
            "Switch View".into(),
            view_lbl.to_owned(),
            StartAction::SwitchView,
        ));
        items.push((
            ui::LIST,
            "Sort Order".into(),
            FORGE_SORTS[self.sort_mode.min(FORGE_SORTS.len() - 1)].to_owned(),
            StartAction::SortOrder,
        ));
        items.push((ui::SEARCH, "Search Library".into(), String::new(), StartAction::Search));
        if !self.permissions.is_kiosk() && (!self.kids_enforced || self.kids_passkey_configured) {
            let (label, detail) = if self.kids_mode {
                (
                    if self.kids_enforced {
                        "Unlock Kids Settings".into()
                    } else {
                        "Exit Kids Mode".into()
                    },
                    if self.kids_passkey_configured {
                        "Passkey required".into()
                    } else {
                        String::new()
                    },
                )
            } else {
                let count = self.kids_games.len();
                (
                    "Enter Kids Mode".into(),
                    if count == 0 { "Add games first".into() } else { format!("{count} games") },
                )
            };
            items.push((ui::STAR, label, detail, StartAction::KidsMode));
        }
        if self.allows_multiplayer() {
            let live = match self.rooms.live() {
                0 => String::new(),
                1 => "1 live".into(),
                n => format!("{n} live"),
            };
            items.push((ui::CONTROLLER, "Live Rooms".into(), live, StartAction::LiveRooms));
        }
        let show_settings = if self.permissions.is_kiosk() {
            self.permissions.allows_settings()
        } else if self.kids_enforced {
            self.permissions.allows_settings() || self.kids_passkey_configured
        } else {
            true
        };
        if show_settings {
            items.push((
                ui::GEAR,
                "Settings".into(),
                if self.kids_mode
                    && self.kids_passkey_configured
                    && !(self.kids_enforced && self.permissions.allows_settings())
                {
                    "Passkey required".into()
                } else if self.provider == ProviderChoice::RegVault {
                    "Link IGDB / Controllers".into()
                } else {
                    "Controllers / Library".into()
                },
                StartAction::Settings,
            ));
        }
        // An app on Android has the whole screen.
        if !self.system_keyboard {
            items.push((
                if self.is_fullscreen { ui::EXIT_FULLSCREEN } else { ui::FULLSCREEN },
                if self.is_fullscreen {
                    "Exit Fullscreen".into()
                } else {
                    "Enter Fullscreen".into()
                },
                "F11".into(),
                StartAction::Fullscreen,
            ));
        }
        // A browser closes its tabs itself.
        if !cfg!(target_family = "wasm") {
            items.push((ui::CLOSE, "Quit emuforge".into(), String::new(), StartAction::Quit));
        }
        items
    }

    fn ask_to_quit(&mut self) {
        if !cfg!(target_family = "wasm") {
            self.quit_confirm = Some(false);
        }
    }

    fn run_start_action(&mut self, action: StartAction) -> Flow {
        match action {
            StartAction::EditTitle => {
                self.start_menu = None;
                self.open_edit_modal();
            }
            StartAction::ChangeArtwork => {
                self.start_menu = None;
                self.open_art_modal(ArtSlot::Cover);
            }
            StartAction::ToggleKidsGame => {
                self.start_menu = None;
                self.toggle_kids_chosen();
            }
            StartAction::KidsMode => {
                self.start_menu = None;
                self.request_toggle_kids_mode();
            }
            StartAction::ScrapeCurrent => {
                self.start_menu = None;
                let sys = self.active_tab_system();
                self.scrape_system(sys, true);
            }
            StartAction::ScrapeAll => {
                self.start_menu = None;
                self.scrape_system(None, true);
            }
            StartAction::AddRomFolder => {
                self.start_menu = None;
                self.wants_add_rom_folder = true;
            }
            StartAction::Rescan => {
                self.start_menu = None;
                self.wants_rescan = true;
            }
            StartAction::SwitchView => {
                self.cycle_layout();
            }
            StartAction::SortOrder => {
                self.cycle_sort();
                self.say(format!(
                    "Sorted by {}",
                    FORGE_SORTS[self.sort_mode.min(FORGE_SORTS.len() - 1)]
                ));
            }
            StartAction::Search => {
                self.start_menu = None;
                self.open_search(true);
            }
            StartAction::LiveRooms => {
                self.start_menu = None;
                self.rooms.show();
            }
            StartAction::Settings => {
                self.start_menu = None;
                self.request_settings();
            }
            StartAction::Fullscreen => {
                self.start_menu = None;
                self.wants_fullscreen = true;
            }
            StartAction::Quit => {
                self.start_menu = None;
                self.ask_to_quit();
            }
        }
        self.changed = true;
        Flow::Stay
    }

    /// Shows what is coming from the server, with a way to stop it.
    pub(crate) fn draw_transfer(&mut self, canvas: &mut Canvas<'_>, safe: Rect, u: f32) {
        let Some(transfer) = self.transfer.clone().filter(|_| !self.has_modal()) else { return };
        let c = self.theme.colours;
        let w = (safe.w - 24.0 * u).min(540.0 * u);
        let h = 68.0 * u;
        // Over what the bottom of the screen has, and over a word that is said there.
        let bottom = if self.said.is_some() { 142.0 } else { 98.0 } * u;
        let r = Rect::new(safe.x + (safe.w - w) * 0.5, safe.y + safe.h - bottom - h, w, h);
        canvas.rounded(r, 14.0 * u, c.panel);
        canvas.outline(r, 14.0 * u, 1.5 * u, c.accent);
        self.hits.push((r, Hit::InfoPanel));
        let stop = Rect::new(r.x + w - 100.0 * u, r.y + 13.0 * u, 88.0 * u, 42.0 * u);
        canvas.rounded(stop, 10.0 * u, c.raised);
        let at = (stop.x + stop.w * 0.5, stop.y + stop.h * 0.5 + 5.0 * u);
        self.text.draw_centred(canvas, at, "Cancel", 14.0 * u, Face::Bold, c.text);
        self.hits.push((stop, Hit::CancelTransfer));

        let (x, room) = (r.x + 16.0 * u, stop.x - r.x - 32.0 * u);
        let title = self.text.fit(&transfer.title, 14.0 * u, Face::Bold, room).into_owned();
        self.text.draw(canvas, (x, r.y + 24.0 * u), &title, 14.0 * u, Face::Bold, c.text);
        let share = if transfer.size == 0 {
            0.0
        } else {
            (transfer.there as f32 / transfer.size as f32).clamp(0.0, 1.0)
        };
        let mb = |bytes: u64| format!("{:.1}", bytes as f64 / 1e6);
        let much = if transfer.size == 0 {
            "Starting...".into()
        } else {
            let percent = (share * 100.0) as u32;
            format!("{percent}%   {} of {} MB", mb(transfer.there), mb(transfer.size))
        };
        let much = self.text.fit(&much, 12.0 * u, Face::Mono, room).into_owned();
        self.text.draw(canvas, (x, r.y + 42.0 * u), &much, 12.0 * u, Face::Mono, c.dim);
        let bar = Rect::new(x, r.y + 52.0 * u, room, 5.0 * u);
        canvas.rounded(bar, 2.5 * u, c.raised);
        if share > 0.0 {
            let done = Rect::new(bar.x, bar.y, (bar.w * share).max(5.0 * u), bar.h);
            canvas.rounded(done, 2.5 * u, c.accent);
        }
    }

    pub(crate) fn draw_quit_confirm(
        &mut self,
        canvas: &mut Canvas<'_>,
        area: Rect,
        u: f32,
        yes: bool,
    ) {
        let c = self.theme.colours;
        canvas.fill(area, c.shade);
        self.hits.push((area, Hit::QuitOutside));
        let question = self.question.clone().unwrap_or_else(|| Question {
            title: "Exit emuforge?".into(),
            detail: "Close the application and return to your desktop.".into(),
            yes: "Exit emuforge",
        });
        let w = (460.0 * u).min(area.w - 32.0 * u);
        let pad = 22.0 * u;
        let detail = self.text.wrap(&question.detail, 14.5 * u, Face::Regular, w - pad * 2.0, 6);
        let h = (134.0 + 20.0 * detail.len().max(1) as f32) * u;
        let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
        canvas.rounded(panel, 16.0 * u, c.panel);
        canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);
        self.hits.push((panel, Hit::QuitPanel));

        let title =
            self.text.fit(&question.title, 19.0 * u, Face::Bold, w - pad * 2.0).into_owned();
        let at = (panel.x + pad, panel.y + 42.0 * u);
        self.text.draw(canvas, at, &title, 19.0 * u, Face::Bold, c.text);
        for (i, line) in detail.iter().enumerate() {
            let at = (panel.x + pad, panel.y + (74.0 + 20.0 * i as f32) * u);
            self.text.draw(canvas, at, line, 14.5 * u, Face::Regular, c.dim);
        }

        let bw = (w - pad * 2.0 - 12.0 * u) / 2.0;
        let by = panel.y + h - 54.0 * u;
        for (i, (label, is_exit, bg)) in [
            ("Cancel", false, if !yes { c.accent } else { c.raised }),
            (question.yes, true, if yes { c.danger } else { c.raised }),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::new(panel.x + pad + i as f32 * (bw + 12.0 * u), by, bw, 36.0 * u);
            canvas.rounded(r, 9.0 * u, bg);
            let active = (is_exit && yes) || (!is_exit && !yes);
            let fg = if active { Rgba::hex(0xffffff) } else { c.text };
            self.text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, r.y + 23.0 * u),
                label,
                15.0 * u,
                Face::Bold,
                fg,
            );
            self.hits.push((r, Hit::QuitConfirm(is_exit)));
        }
    }

    pub(crate) fn draw_start_menu(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = self.theme.colours;
        let items = self.start_menu_items();
        let chosen = self.start_menu.unwrap_or(0).min(items.len().saturating_sub(1));
        let anim_t = if canvas.is_gpu() { self.anim.overlay_fade.quint() } else { 1.0 };
        canvas.fill(area, c.shade.alpha(crate::anim::fade_alpha(c.shade.3, anim_t)));
        self.hits.push((area, Hit::StartOutside));
        let area = if self.is_mobile_mode() {
            crate::mobile::FrameMetrics::compute(canvas.size(), self.display, true).safe
        } else {
            area
        };

        if self.theme.style == crate::theme::UiStyle::Deck {
            // DECK SteamOS-style left slide-out Quick Menu drawer.
            let light = crate::style::is_light(c.background);
            let glass = if light { Rgba(255, 255, 255, 245) } else { Rgba(15, 22, 40, 244) };
            let border = if light { c.high } else { Rgba(255, 255, 255, 42) };
            let pad = 14.0 * u;
            // The rows have what the panel's head and its insets leave.
            let room = area.h - pad * 2.0 - 92.0 * u;
            let touch = self.is_mobile_mode();
            let (columns, touch_row) =
                if touch { crate::mobile::menu_rows(items.len(), room, u) } else { (1, 0.0) };
            let rows = items.len().div_ceil(columns).max(1);
            let w = (376.0 * u * columns as f32).min(area.w - pad * 2.0);
            let slide = (1.0 - anim_t) * (w + pad);
            let panel = Rect::new(
                area.x + pad - slide,
                area.y + pad,
                w,
                (area.h - pad * 2.0).max(200.0 * u),
            );
            if canvas.is_gpu() {
                canvas.shadow(panel, 22.0 * u, 16.0 * u, 6.0 * u, Rgba(0, 0, 0, 120));
            }
            canvas.rounded(panel, 22.0 * u, glass);
            canvas.outline(panel, 22.0 * u, 1.2, border);

            // Header: active shell emblem + Quick Menu + Close pill.
            let inner = panel.inset(16.0 * u);
            let mut hx = inner.x;
            let logo_r = Rect::new(hx, inner.y + 3.0 * u, 32.0 * u, 28.0 * u);
            crate::style::draw_shell_logo(
                canvas,
                &mut self.text,
                logo_r,
                self.theme.style,
                c.accent,
                c.raised,
                c.text,
                u,
            );
            hx += logo_r.w + 10.0 * u;
            self.text.draw(
                canvas,
                (hx, inner.y + 20.0 * u),
                "Quick Menu",
                16.5 * u,
                Face::Bold,
                c.text,
            );
            let sub = format!("{} games in library", self.groups.len());
            self.text.draw(canvas, (hx, inner.y + 36.0 * u), &sub, 11.5 * u, Face::Regular, c.dim);
            let close_s = 32.0 * u;
            let close_r =
                Rect::new(inner.x + inner.w - close_s, inner.y + 2.0 * u, close_s, close_s);
            canvas.rounded(close_r, close_s * 0.5, c.raised);
            canvas.outline(close_r, close_s * 0.5, 1.0, border);
            self.text.draw_centred(
                canvas,
                (close_r.x + close_r.w * 0.5, close_r.y + close_r.h * 0.5 + 4.5 * u),
                ui::CLOSE,
                13.0 * u,
                Face::Icons,
                c.text,
            );
            self.hits.push((close_r, Hit::StartOutside));

            let mut y = inner.y + 48.0 * u;
            canvas.hairline_h(inner.x, y, inner.w, border);
            y += 12.0 * u;

            let avail_h = (inner.y + inner.h - y).max(120.0 * u);
            let row_h = if touch {
                touch_row
            } else {
                (avail_h / items.len().max(1) as f32).clamp(36.0 * u, 48.0 * u)
            };
            let gap = if touch { 4.0 * u } else { 6.0 * u };
            let col_w = (inner.w - 8.0 * u * (columns - 1) as f32) / columns as f32;
            for (i, (icon, label, badge, act)) in items.iter().enumerate() {
                let x = inner.x + (i / rows) as f32 * (col_w + 8.0 * u);
                let r = Rect::new(x, y + (i % rows) as f32 * row_h, col_w, row_h - gap);
                let is_quit = *act == StartAction::Quit;
                let active = i == chosen;
                let bg = if active {
                    c.accent.alpha(if light { 34 } else { 42 })
                } else if light {
                    c.raised.alpha(160)
                } else {
                    Rgba(255, 255, 255, 16)
                };
                canvas.rounded(r, 13.0 * u, bg);
                if active {
                    crate::style::draw_focus_ring(canvas, r, 13.0 * u, c.accent, &self.theme, u);
                }
                let by = r.y + r.h * 0.5 + 5.0 * u;
                let fg = if is_quit { c.danger } else { c.text };
                let ic_col = if is_quit {
                    c.danger
                } else if active {
                    c.accent
                } else {
                    c.dim
                };
                let iw = self.text.draw(
                    canvas,
                    (r.x + 13.0 * u, by),
                    icon,
                    15.0 * u,
                    Face::Icons,
                    ic_col,
                );
                let bw_res = if badge.is_empty() {
                    12.0 * u
                } else {
                    self.text.width(badge, 11.0 * u, Face::Bold) + 28.0 * u
                };
                let lfit = self.text.fit(
                    label,
                    14.0 * u,
                    Face::Bold,
                    (r.w - iw - bw_res - 26.0 * u).max(40.0 * u),
                );
                self.text.draw(
                    canvas,
                    (r.x + 13.0 * u + iw + 10.0 * u, by),
                    &lfit,
                    14.0 * u,
                    Face::Bold,
                    fg,
                );
                if !badge.is_empty() {
                    let bw = self.text.width(badge, 11.0 * u, Face::Bold) + 16.0 * u;
                    let bh = 22.0 * u;
                    let br = Rect::new(r.x + r.w - bw - 10.0 * u, r.y + (r.h - bh) * 0.5, bw, bh);
                    canvas.rounded(br, bh * 0.5, c.raised);
                    self.text.draw_centred(
                        canvas,
                        (br.x + br.w * 0.5, br.y + bh * 0.5 + 3.8 * u),
                        badge,
                        11.0 * u,
                        Face::Bold,
                        c.dim,
                    );
                }
                self.hits.push((r, Hit::StartItem(i)));
            }
            return;
        }

        let show_quota = crate::shells::regvault_scan(self);
        let quota_h = if show_quota { 34.0 * u } else { 0.0 };
        let header_and_pad = 72.0 * u + quota_h + 16.0 * u;
        let max_panel_h = (area.h - 24.0 * u).max(180.0 * u);
        let room = max_panel_h - header_and_pad;
        let touch = self.is_mobile_mode();
        let (columns, row_h) = if touch {
            crate::mobile::menu_rows(items.len(), room, u)
        } else {
            (1, (room / items.len().max(1) as f32).clamp(32.0 * u, 44.0 * u))
        };
        let rows = items.len().div_ceil(columns).max(1);
        let w = if columns > 1 {
            (380.0 * u * columns as f32).min(area.w - 28.0 * u)
        } else {
            (area.w * 0.48).clamp(420.0 * u, 540.0 * u).min(area.w - 28.0 * u)
        };
        let h = (header_and_pad + rows as f32 * row_h).min(max_panel_h);
        let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
        let is_folio = self.theme.style == crate::theme::UiStyle::Folio;
        let is_kart = self.theme.style == crate::theme::UiStyle::Kart;
        let radius = if is_kart {
            9.0 * u
        } else if is_folio {
            12.0 * u
        } else {
            16.0 * u
        };
        canvas.rounded(panel, radius, c.panel);
        canvas.outline(
            panel,
            radius,
            1.5 * u,
            if is_kart { crate::style::kart_gold(c.background) } else { c.high },
        );

        let title_face = if is_folio { Face::SerifBold } else { Face::Bold };
        self.text.draw(
            canvas,
            (panel.x + 22.0 * u, panel.y + 36.0 * u),
            if is_folio { "Menu" } else { "Main Menu" },
            22.0 * u,
            title_face,
            c.text,
        );
        let mut y = panel.y + 56.0 * u;
        if show_quota {
            let used = self.meta.as_ref().map_or(0, Meta::regvault_today);
            let limit = self.meta.as_ref().map_or(1000, Meta::regvault_limit);
            let note = format!(
                "Metadata scrape: REG-Vault ({used}/{limit} calls today) - link IGDB in Settings for higher limits"
            );
            let banner = Rect::new(panel.x + 16.0 * u, y - 6.0 * u, w - 32.0 * u, 28.0 * u);
            canvas.rounded(banner, 7.0 * u, c.raised);
            let fitted = self.text.fit(&note, 12.0 * u, Face::Regular, banner.w - 18.0 * u);
            self.text.draw(
                canvas,
                (banner.x + 10.0 * u, banner.y + 18.5 * u),
                &fitted,
                12.0 * u,
                Face::Regular,
                c.accent,
            );
            y += quota_h;
        }
        let item_fs = (row_h * 0.36).clamp(13.0 * u, 15.5 * u);
        let badge_fs = (row_h * 0.29).clamp(10.5 * u, 12.5 * u);
        for (i, (icon, label, badge, _)) in items.iter().enumerate() {
            let col_w = (w - 28.0 * u) / columns as f32;
            let r = Rect::new(
                panel.x + 14.0 * u + (i / rows) as f32 * col_w,
                y + (i % rows) as f32 * row_h,
                col_w,
                (row_h - if touch { 2.0 * u } else { 4.0 * u }).max(28.0 * u),
            );
            if i == chosen {
                canvas.rounded(r, 9.0 * u, c.raised);
                if is_folio || is_kart {
                    crate::style::draw_focus_ring(canvas, r, 9.0 * u, c.accent, &self.theme, u);
                } else {
                    canvas.rounded(
                        Rect::new(r.x, r.y + 7.0 * u, 4.0 * u, r.h - 14.0 * u),
                        2.0 * u,
                        c.accent,
                    );
                }
            }
            let by = r.y + r.h * 0.5 + item_fs * 0.34;
            let ic_col = if i == chosen { c.accent } else { c.dim };
            let iw = self.text.draw(
                canvas,
                (r.x + 16.0 * u, by),
                icon,
                item_fs + 0.5 * u,
                Face::Icons,
                ic_col,
            );
            let max_badge_w = (r.w * 0.38).max(60.0 * u);
            let badge_fit = if badge.is_empty() {
                std::borrow::Cow::Borrowed("")
            } else {
                self.text.fit(badge, badge_fs, Face::Regular, max_badge_w)
            };
            let bw = if badge_fit.is_empty() {
                0.0
            } else {
                self.text.width(&badge_fit, badge_fs, Face::Regular)
            };
            let label_max = (r.w
                - (16.0 * u + iw + 12.0 * u)
                - if bw > 0.0 { bw + 26.0 * u } else { 14.0 * u })
            .max(48.0 * u);
            let lfit = self.text.fit(
                label,
                item_fs,
                if i == chosen { Face::Bold } else { Face::Regular },
                label_max,
            );
            self.text.draw(
                canvas,
                (r.x + 16.0 * u + iw + 12.0 * u, by),
                &lfit,
                item_fs,
                if i == chosen { Face::Bold } else { Face::Regular },
                c.text,
            );
            if !badge_fit.is_empty() {
                self.text.draw(
                    canvas,
                    (r.x + r.w - bw - 14.0 * u, by),
                    &badge_fit,
                    badge_fs,
                    Face::Regular,
                    c.dim,
                );
            }
            self.hits.push((r, Hit::StartItem(i)));
        }
    }

    fn info_overlay_buttons(&self) -> Vec<(&'static str, &'static str, InfoBtn)> {
        let has_versions = self
            .chosen_group()
            .is_some_and(|g| g.versions.len() > 1 || SYSTEMS[g.system].cores.len() > 1);
        let is_fav = self.chosen_group().is_some_and(|g| self.is_group_favorite(g));
        let is_kids = self.chosen_group().is_some_and(|g| self.is_group_kids(g));
        let (_, primary_lbl) = self.primary_launch();
        let is_local = self
            .chosen_group()
            .is_some_and(|g| crate::remote::id_of(&self.entry(g.chosen()).path).is_none());
        let allow_curation = !self.kids_mode && self.permissions.allows_library_curation();
        let has_desc = self
            .chosen_group()
            .and_then(|g| self.facts_only_of(self.entry(g.chosen())))
            .and_then(|f| f.description.as_ref().map(|d| !d.value.trim().is_empty()))
            .unwrap_or(false);
        let mut btns = vec![(ui::PLAY, primary_lbl, InfoBtn::Play)];
        if allow_curation && is_local {
            btns.push((ui::DATABASE, "Identify", InfoBtn::Identify));
        }
        if allow_curation {
            btns.push((ui::IMAGE, "Artwork", InfoBtn::Artwork));
            btns.push((ui::EDIT, "Edit", InfoBtn::Edit));
        }
        btns.push((ui::PASTE, "Copy Info", InfoBtn::CopyInfo));
        btns.push((ui::PASTE, "Copy Title", InfoBtn::CopyTitle));
        if has_desc {
            btns.push((ui::PASTE, "Copy Desc", InfoBtn::CopyDescription));
        }
        if self.permissions.allows_favorites_edit() {
            btns.push((
                ui::STAR,
                if is_fav { "Unfavorite" } else { "Favorite" },
                InfoBtn::Favorite,
            ));
        }
        if self.can_manage_kids() {
            btns.push((
                ui::STAR,
                if is_kids { "Remove Kids" } else { "Add to Kids" },
                InfoBtn::Kids,
            ));
        }
        if allow_curation {
            btns.push((ui::CLOUD_DOWN, "Scrape", InfoBtn::Scrape));
            btns.push((ui::SEARCH, "Re-search", InfoBtn::Research));
        }
        if has_versions {
            btns.push((ui::LIST, "Versions", InfoBtn::Versions));
        }
        btns.push((ui::CLOSE, "Close", InfoBtn::Close));
        btns
    }

    fn run_info_button(&mut self, btn: InfoBtn) -> Flow {
        self.info_overlay = None;
        self.changed = true;
        match btn {
            InfoBtn::Play => return self.play_version(None),
            InfoBtn::Identify => self.open_identify_modal(),
            InfoBtn::Artwork => self.open_art_modal(ArtSlot::Cover),
            InfoBtn::Edit => self.open_edit_modal(),
            InfoBtn::CopyTitle => self.copy_chosen_title(),
            InfoBtn::CopyDescription => self.copy_chosen_description(),
            InfoBtn::CopyInfo => self.copy_chosen_info(),
            InfoBtn::Favorite => self.toggle_favorite_chosen(),
            InfoBtn::Kids => self.toggle_kids_chosen(),
            InfoBtn::Scrape => self.scrape_chosen(),
            InfoBtn::Research => self.open_research_modal(),
            InfoBtn::Versions => self.open_versions(),
            InfoBtn::Close => {}
        }
        Flow::Stay
    }

    /// Renders the Kids Mode passkey unlock modal over the home screen.
    pub(crate) fn draw_kids_passkey_modal(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let Some(modal) = self.kids_passkey_modal.clone() else { return };
        let c = self.theme.colours;
        let vp = Rect::new(0.0, 0.0, area.x + area.w, area.y + area.h);
        canvas.fill(vp, Rgba(c.background.0, c.background.1, c.background.2, 224));
        self.hits.push((vp, Hit::KidsPasskeyOutside));

        let mw = (area.w - 32.0 * u).min(420.0 * u).max(260.0 * u);
        let pad = 20.0 * u;
        let inner_w = mw - pad * 2.0;
        let btn_h = if self.is_mobile_mode() { 44.0 * u } else { 38.0 * u };
        let mh = (224.0 * u + btn_h).min(area.h - 24.0 * u);
        let card = Rect::new(area.x + (area.w - mw) * 0.5, area.y + (area.h - mh) * 0.44, mw, mh);
        canvas.rounded(card, 16.0 * u, c.panel);
        canvas.outline(card, 16.0 * u, 1.5 * u, c.accent);
        self.hits.push((card, Hit::InfoPanel));

        let x = card.x + pad;
        let mut y = card.y + pad;
        let heading = match modal.intent {
            KidsPasskeyIntent::ExitKidsMode => "Exit Kids Mode",
            KidsPasskeyIntent::OpenSettings => "Unlock Settings",
        };
        self.text.draw(canvas, (x, y + 18.0 * u), heading, 18.0 * u, Face::Bold, c.text);
        y += 30.0 * u;
        let sub = "Enter the Kids Mode passkey to continue.";
        let sub_fit = self.text.fit(sub, 12.5 * u, Face::Regular, inner_w).into_owned();
        self.text.draw(canvas, (x, y + 12.0 * u), &sub_fit, 12.5 * u, Face::Regular, c.dim);
        y += 28.0 * u;

        let inp = Rect::new(x, y, inner_w, 42.0 * u);
        let masked = "\u{2022}".repeat(modal.input.chars().count().min(32));
        crate::draw::draw_text_input(
            canvas,
            &mut self.text,
            inp,
            u,
            &masked,
            "Enter passkey...",
            !modal.busy && modal.typing,
            15.0 * u,
            &c,
        );
        self.hits.push((inp, Hit::KidsPasskeyInput));
        y += 54.0 * u;

        if modal.busy {
            let sr = 9.0 * u;
            let elapsed = modal.started_at.map_or(0.0, |t| t.elapsed().as_secs_f32());
            crate::style::draw_spinner(
                canvas,
                (x + sr + 2.0 * u, y + 12.0 * u),
                sr,
                elapsed,
                c.accent,
            );
            self.text.draw(
                canvas,
                (x + sr * 2.0 + 12.0 * u, y + 16.0 * u),
                "Verifying passkey...",
                12.5 * u,
                Face::Bold,
                c.accent,
            );
        } else if let Some(err) = &modal.error {
            let efit = self.text.fit(err, 12.5 * u, Face::Bold, inner_w).into_owned();
            self.text.draw(canvas, (x, y + 16.0 * u), &efit, 12.5 * u, Face::Bold, c.danger);
        } else {
            let hint = self
                .text
                .fit("Type passkey · Enter unlocks · Esc cancels", 12.0 * u, Face::Regular, inner_w)
                .into_owned();
            self.text.draw(canvas, (x, y + 16.0 * u), &hint, 12.0 * u, Face::Regular, c.dim);
        }

        let gap = 10.0 * u;
        let bw = (inner_w - gap) * 0.5;
        let by = card.y + card.h - pad - btn_h;
        let cancel_r = Rect::new(x, by, bw, btn_h);
        let unlock_r = Rect::new(x + bw + gap, by, bw, btn_h);
        let cancel_foc = !modal.busy && !modal.typing && modal.button == 0;
        let unlock_foc = !modal.busy && !modal.typing && modal.button == 1;

        canvas.rounded(cancel_r, 9.0 * u, if cancel_foc { c.accent } else { c.raised });
        if cancel_foc {
            canvas.outline(cancel_r, 9.0 * u, 2.0 * u, c.text);
        } else {
            canvas.outline(cancel_r, 9.0 * u, 1.0 * u, c.high);
        }
        self.text.draw_centred(
            canvas,
            (cancel_r.x + cancel_r.w * 0.5, cancel_r.y + cancel_r.h * 0.5 + 4.5 * u),
            "Cancel",
            13.5 * u,
            Face::Bold,
            if cancel_foc { c.on_accent } else { c.text },
        );
        self.hits.push((cancel_r, Hit::KidsPasskeyCancel));

        canvas.rounded(unlock_r, 9.0 * u, if modal.busy { c.raised } else { c.accent });
        if unlock_foc {
            canvas.outline(unlock_r, 9.0 * u, 2.0 * u, c.text);
        }
        self.text.draw_centred(
            canvas,
            (unlock_r.x + unlock_r.w * 0.5, unlock_r.y + unlock_r.h * 0.5 + 4.5 * u),
            if modal.busy { "Checking..." } else { "Unlock" },
            13.5 * u,
            Face::Bold,
            if modal.busy { c.dim } else { c.on_accent },
        );
        if !modal.busy {
            self.hits.push((unlock_r, Hit::KidsPasskeySubmit));
        }
    }

    pub(crate) fn draw_info_overlay(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = self.theme.colours;
        let Some(group) = self.chosen_group().cloned() else {
            self.info_overlay = None;
            return;
        };
        let game = self.entry(group.chosen()).clone();
        let display = self.display_name(&game);
        let (facts, _) = self.facts_of(&game);
        canvas.fill(area, c.shade);
        self.hits.push((area, Hit::InfoOutside));

        let w = (area.w * 0.78).clamp(560.0 * u, 820.0 * u).min(area.w - 32.0 * u);
        let h = (area.h * 0.78).clamp(380.0 * u, 540.0 * u).min(area.h - 24.0 * u);
        let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
        canvas.rounded(panel, 16.0 * u, c.panel);
        canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);

        let pad = 22.0 * u;
        let btns = self.info_overlay_buttons();
        let widths: Vec<f32> = btns
            .iter()
            .map(|(icon, label, _)| {
                self.text.width(icon, 15.0 * u, Face::Icons)
                    + self.text.width(label, 14.0 * u, Face::Bold)
                    + 26.0 * u
            })
            .collect();
        let (places, btn_top) = crate::style::dialog_buttons(
            &widths,
            btns.len(),
            (panel.x + pad, w - pad * 2.0),
            panel.y + panel.h - pad,
            38.0 * u,
            10.0 * u,
        );
        let art_w = (w * 0.34).min(240.0 * u);
        let art_h = (btn_top - 20.0 * u - panel.y - pad).max(40.0 * u);
        let art = Rect::new(panel.x + pad, panel.y + pad, art_w, art_h);
        self.draw_card(canvas, art, &game, u, true);

        let ix = art.x + art.w + 22.0 * u;
        let iw = panel.x + panel.w - pad - ix;
        let sub = game.subsystem();
        let fmt = game.file_format();
        let pill_w = self.text.width(sub.label, 13.0 * u, Face::Bold) + 20.0 * u;
        let pill = Rect::new(ix, panel.y + pad, pill_w, 24.0 * u);
        canvas.rounded(pill, 7.0 * u, c.system(game.system));
        self.text.draw_centred(
            canvas,
            (pill.x + pill.w / 2.0, pill.y + 16.5 * u),
            sub.label,
            13.0 * u,
            Face::Bold,
            Rgba::hex(0xffffff),
        );
        let fmt_w = self.text.width(&fmt, 11.5 * u, Face::MonoBold) + 16.0 * u;
        let fmt_r = Rect::new(pill.x + pill.w + 8.0 * u, panel.y + pad, fmt_w, 24.0 * u);
        if fmt_r.x + fmt_r.w <= panel.x + panel.w - pad {
            canvas.rounded(fmt_r, 7.0 * u, c.raised);
            canvas.outline(fmt_r, 7.0 * u, 1.0, c.high);
            self.text.draw_centred(
                canvas,
                (fmt_r.x + fmt_r.w / 2.0, fmt_r.y + 16.0 * u),
                &fmt,
                11.5 * u,
                Face::MonoBold,
                c.text,
            );
        }
        let id_x = fmt_r.x + fmt_r.w + 8.0 * u;
        let id_room = (panel.x + panel.w - pad - id_x).max(0.0);
        if id_room > 50.0 * u {
            let _ = crate::shells::draw_id_badge(
                canvas,
                &mut self.text,
                id_x,
                pill.y + pill.h * 0.5,
                id_room,
                game.id_kind,
                self.library.is_working(),
                &self.theme,
                u,
            );
        }

        let mut y = pill.y + pill.h + 32.0 * u;
        for line in self.text.wrap(&display, 24.0 * u, Face::Bold, iw, 2) {
            self.text.draw(canvas, (ix, y), &line, 24.0 * u, Face::Bold, c.text);
            y += 28.0 * u;
        }
        if let Some(facts) = &facts {
            let end = cards::description(
                canvas,
                &mut self.text,
                (ix, y),
                (iw, btn_top - 80.0 * u),
                facts,
                &self.theme,
                u,
            );
            if end > y {
                y = end + 12.0 * u;
            }
            for (k, v) in cards::lines(facts, false) {
                if y > btn_top - 16.0 * u {
                    break;
                }
                self.text.draw(canvas, (ix, y), k, 13.5 * u, Face::Bold, c.dim);
                let vf = self.text.fit(&v, 13.5 * u, Face::Regular, iw - 105.0 * u);
                self.text.draw(canvas, (ix + 105.0 * u, y), &vf, 13.5 * u, Face::Regular, c.text);
                y += 21.0 * u;
            }
        }
        if y <= btn_top - 38.0 * u {
            self.text.draw(canvas, (ix, y), "Identity", 13.5 * u, Face::Bold, c.dim);
            let id_desc = if game.id_kind == IdKind::None && self.library.is_working() {
                "Identifying in background..."
            } else {
                game.id_kind.description()
            };
            let idf = self.text.fit(id_desc, 13.5 * u, Face::Regular, iw - 105.0 * u);
            self.text.draw(canvas, (ix + 105.0 * u, y), &idf, 13.5 * u, Face::Regular, c.text);
            y += 21.0 * u;
        }
        let file = game.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if y <= btn_top - 16.0 * u {
            self.text.draw(canvas, (ix, y), "File", 13.5 * u, Face::Bold, c.dim);
            let file_raw = format!("{fmt}  ·  {}  ·  {file}", bytes(game.size));
            let ff = self.text.fit(&file_raw, 13.5 * u, Face::Regular, iw - 105.0 * u);
            self.text.draw(canvas, (ix + 105.0 * u, y), &ff, 13.5 * u, Face::Regular, c.text);
        }

        // Bottom controller-navigable action bar
        let chosen = self.info_overlay.unwrap_or(0).min(btns.len().saturating_sub(1));
        for (i, ((icon, label, _), r)) in btns.iter().zip(places).enumerate() {
            let icw = self.text.width(icon, 15.0 * u, Face::Icons);
            let start = r.x + (r.w - widths[i]) * 0.5 + 10.0 * u;
            let active = i == chosen;
            canvas.rounded(r, 9.0 * u, if active { c.accent } else { c.raised });
            let fg = if active { c.on_accent } else { c.text };
            let ty = r.y + r.h * 0.65;
            self.text.draw(canvas, (start, ty), icon, 15.0 * u, Face::Icons, fg);
            self.text.draw(canvas, (start + icw + 6.0 * u, ty), label, 14.0 * u, Face::Bold, fg);
            self.hits.push((r, Hit::InfoAction(i)));
        }
    }

    fn under(&self, group: &Group) -> String {
        let game = self.entry(group.chosen());
        let sub = game.subsystem();
        let fmt = game.file_format();
        let mut under = format!("{}  ·  {fmt}", sub.label);
        let tags = game.tags();
        if group.versions.len() > 1 {
            under = format!("{under}  ·  {} versions", group.versions.len());
        } else if !tags.is_empty() {
            under = format!("{under}  ·  {tags}");
        }
        let facts = self.meta.as_ref().zip(game.identity.as_ref());
        let facts = facts.and_then(|(meta, identity)| meta.facts(game.system, &identity.id));
        if let Some(year) = facts.and_then(|f| f.year.as_ref()) {
            under = format!("{under}  ·  {}", year.value);
        }
        if let Some((stage, _)) = facts.and_then(|f| f.stage.as_ref()) {
            under = format!("{under}  ·  {}", stage.words());
        }
        if game.id_kind == IdKind::None {
            let status = if self.library.is_working() { "Identifying..." } else { "Unidentified" };
            under = format!("{under}  ·  {status}");
        }
        under
    }

    /// Has the pictures near what is shown read. This is before that is drawn, as what is asked for
    /// last is read first.
    fn read_ahead(&mut self) {
        if let Some(meta) = &mut self.meta {
            for (system, id, whole) in &self.near {
                meta.read_ahead(*system, id, *whole);
            }
        }
    }

    /// Loads ONLY locally cached SQLite metadata and local picture files for visible games
    /// (zero automatic online API calls).
    fn want_seen(&mut self) {
        if self.meta.is_none() {
            return;
        }
        let shown = self.visible();
        let vis_gen = self.lib_cache.borrow().visible_gen;
        let key = (
            self.groups_gen,
            vis_gen,
            self.chosen,
            self.seen.0,
            self.seen.1,
            self.top.floor() as i32,
        );
        if self.last_want_seen == Some(key) {
            if let Some(meta) = &mut self.meta {
                meta.drawn();
            }
            return;
        }
        self.last_want_seen = Some(key);
        let Some(meta) = &self.meta else { return };
        let (rows, columns) = (self.seen.0.max(1), self.seen.1.max(1));
        let mut seen: Vec<usize> = shown.get(self.chosen).copied().into_iter().collect();
        if self.is_horizontal_games_strip() {
            // Horizontal strips store `self.top` in card indices, NOT row indices.
            // Preload visible cards plus generous neighbors to both left and right so
            // carousel covers and Hero banners are already loaded before you step onto them.
            let first = (self.top.floor() as usize).saturating_sub(2);
            seen.extend(shown.iter().skip(first).take(columns + 6).copied());
            let around = self.chosen.saturating_sub(3);
            seen.extend(shown.iter().skip(around).take(columns + 6).copied());
        } else {
            let first = (self.top.floor() as usize).saturating_sub(1) * columns;
            seen.extend(shown.iter().skip(first).take((rows + 3) * columns).copied());
        }
        let beside = self.chosen.saturating_sub(1)..self.chosen + 2;
        let mut near = Vec::new();
        for (at, whole) in (beside.filter_map(|at| shown.get(at)).map(|&at| (at, true)))
            .chain(seen.iter().map(|&at| (at, false)))
        {
            let entry = &self.library.games[self.groups[at].chosen()];
            if let Some(identity) = &entry.identity {
                let (system, id) = (entry.system, identity.id.clone());
                if !near.iter().any(|(s, i, _)| *s == system && *i == id) {
                    near.push((system, id, whole));
                }
            }
        }
        near.truncate(NEAR);
        self.near = near;
        let mut asked_here = std::collections::HashSet::with_capacity(seen.len());
        let mut games = Vec::new();
        for at in seen {
            if !asked_here.insert(at) {
                continue;
            }
            let group = &self.groups[at];
            let chosen_entry = &self.library.games[group.chosen()];
            let Some(identity) = chosen_entry.identity.as_ref() else {
                continue;
            };
            if meta.was_asked_id(chosen_entry.system, &identity.id) {
                continue;
            }
            let Some(chosen) = meta::Version::of(chosen_entry) else {
                continue;
            };
            let mut versions = vec![chosen];
            for &v in group.versions.iter().skip(1) {
                if let Some(ver) = meta::Version::of(&self.library.games[v]) {
                    versions.push(ver);
                }
            }
            games.push(meta::Game { versions });
        }
        if let Some(meta) = &mut self.meta {
            if !games.is_empty() {
                meta.want(games);
            }
            meta.drawn();
        }
    }

    /// Returns cached metadata [`meta::Facts`] without cloning or triggering any image decodes.
    pub(crate) fn facts_only_of(&self, game: &Entry) -> Option<std::sync::Arc<meta::Facts>> {
        let identity = game.identity.as_ref()?;
        self.meta.as_ref()?.facts_arc(game.system, &identity.id)
    }

    /// Returns only the primary cover/grid image for `game` (no hero/logo/blur loads).
    pub(crate) fn cover_of(&mut self, game: &Entry) -> Option<std::sync::Arc<Image>> {
        let (meta, identity) = (self.meta.as_mut()?, game.identity.as_ref()?);
        meta.grid(game.system, &identity.id).or_else(|| meta.picture(game.system, &identity.id))
    }

    /// Returns only the widescreen Hero banner image for `game` (no blur/logo/cover loads).
    pub(crate) fn hero_of(&mut self, game: &Entry) -> Option<std::sync::Arc<Image>> {
        let (meta, identity) = (self.meta.as_mut()?, game.identity.as_ref()?);
        meta.hero(game.system, &identity.id)
    }

    pub(crate) fn facts_of(
        &mut self,
        game: &Entry,
    ) -> (Option<std::sync::Arc<meta::Facts>>, Option<std::sync::Arc<Image>>) {
        let (Some(meta), Some(identity)) = (self.meta.as_mut(), game.identity.as_ref()) else {
            return (None, None);
        };
        let picture = meta
            .grid(game.system, &identity.id)
            .or_else(|| meta.picture(game.system, &identity.id));
        (meta.facts_arc(game.system, &identity.id), picture)
    }

    /// Returns `(hero, logo, box_art, blurred_backdrop)` cached images for `game`.
    #[allow(clippy::type_complexity)]
    pub(crate) fn artwork_of(
        &mut self,
        game: &Entry,
    ) -> (
        Option<std::sync::Arc<Image>>,
        Option<std::sync::Arc<Image>>,
        Option<std::sync::Arc<Image>>,
        Option<std::sync::Arc<Image>>,
    ) {
        let (Some(meta), Some(identity)) = (self.meta.as_mut(), game.identity.as_ref()) else {
            return (None, None, None, None);
        };
        let hero = meta.hero(game.system, &identity.id);
        let logo = meta.logo(game.system, &identity.id);
        let box_art = meta
            .grid(game.system, &identity.id)
            .or_else(|| meta.picture(game.system, &identity.id));
        let blur =
            if self.gpu_accelerated { meta.hero_blur(game.system, &identity.id) } else { None };
        (hero, logo, box_art, blur)
    }

    pub(crate) fn draw_card(
        &mut self,
        canvas: &mut Canvas<'_>,
        card: Rect,
        game: &Entry,
        u: f32,
        big: bool,
    ) {
        let theme = &{ self.theme };
        let c = &theme.colours;
        let cards = theme.cards;
        let display = self.display_name(game);
        let (facts, picture) = self.facts_of(game);
        let stage = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(stage, _)| *stage);
        let year = facts.as_ref().and_then(|f| f.year.as_ref()).map(|y| y.value);
        if let Some(image) = picture {
            let mut area = card;
            if !big {
                let kind = cards.tile_name;
                area.h -= kind.size * u * 1.9;
                let nface = if theme.style == crate::theme::UiStyle::Folio {
                    Face::SerifBold
                } else {
                    kind.face
                };
                let name = self.text.fit(&display, kind.size * u, nface, card.w - 8.0 * u);
                let at = (card.x + card.w / 2.0, card.y + card.h - kind.size * u * 0.45);
                self.text.draw_centred(canvas, at, &name, kind.size * u, nface, c.text);
            }
            cards::picture(canvas, area, &image, theme, u);
            if let Some(stage) = stage {
                cards::stage(canvas, &mut self.text, area, stage, theme, u);
            }
            return;
        }
        let sys = &SYSTEMS[game.system];
        let short = short_system_code(sys.folder);
        let logo = self.logos.systems[game.system].as_ref();
        crate::style::draw_no_art_card(
            canvas,
            &mut self.text,
            card,
            &display,
            sys.label,
            short,
            year,
            logo,
            c.system(game.system),
            theme,
            u,
            big,
        );
        if let Some(stage) = stage {
            cards::stage(canvas, &mut self.text, card, stage, theme, u);
        }
    }

    #[allow(dead_code)]
    pub(crate) fn draw_tiles(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let theme = &{ self.theme };
        let c = &theme.colours;
        let shown = self.visible();
        let inner = area.inset(16.0 * u);
        let gap = 14.0 * u;
        let least = theme.cards.tile_width * u;
        let columns = (((inner.w + gap) / (least + gap)).floor() as usize).max(1);
        let tile_w = (inner.w - gap * (columns as f32 - 1.0)) / columns as f32;
        let tile_h = tile_w * theme.cards.tile_shape;
        let rows = (((inner.h + gap) / (tile_h + gap)).floor() as usize).max(1);
        self.seen = (rows, columns);
        self.top = self.top.clamp(0.0, shown.len().div_ceil(columns).saturating_sub(rows) as f32);
        canvas.clip(inner);
        let first = self.top.floor() as usize;
        let offset = (self.top - first as f32) * (tile_h + gap);
        let seen = shown.iter().enumerate().skip(first * columns).take((rows + 1) * columns);
        for (at, &group_at) in seen {
            let (row, column) = (at / columns - first, at % columns);
            let tile = Rect::new(
                inner.x + column as f32 * (tile_w + gap),
                inner.y + row as f32 * (tile_h + gap) - offset,
                tile_w,
                tile_h,
            );
            let group = self.groups[group_at].clone();
            let game = self.entry(group.chosen()).clone();
            crate::style::draw_surface(
                canvas,
                tile,
                theme,
                u,
                c.panel.alpha(236),
                at == self.chosen,
            );
            self.draw_card(canvas, tile.inset(6.0 * u), &game, u, false);
            if group.versions.len() > 1 {
                let badge = format!("{}", group.versions.len());
                let w = self.text.width(&badge, 12.0 * u, Face::MonoBold) + 12.0 * u;
                let place =
                    Rect::new(tile.x + tile.w - w - 10.0 * u, tile.y + 12.0 * u, w, 20.0 * u);
                canvas.rounded(place, 10.0 * u, Rgba(10, 12, 18, 210));
                self.text.draw_centred(
                    canvas,
                    (place.x + place.w * 0.5, place.y + 14.0 * u),
                    &badge,
                    12.0 * u,
                    Face::MonoBold,
                    Rgba::hex(0xffffff),
                );
            }
            if at == self.chosen {
                crate::style::draw_focus_ring(
                    canvas,
                    tile,
                    theme.sizes.panel_radius * u,
                    c.system(game.system),
                    theme,
                    u,
                );
            }
            self.hits.push((tile, Hit::Game(at)));
        }
        canvas.unclip();
    }

    /// Compact desktop table preset: Title, System, Year, Publisher, Stage, Size.
    #[allow(dead_code)]
    pub(crate) fn draw_compact(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let theme = &{ self.theme };
        let c = theme.colours;
        let shown = self.visible();
        let inner = area.inset(16.0 * u);
        crate::style::draw_surface(canvas, inner, theme, u, c.panel.alpha(240), true);
        let header_h = 36.0 * u;
        let row_h = 38.0 * u;
        let cols = [
            ("Title", 0.36_f32),
            ("System", 0.14),
            ("Year", 0.08),
            ("Developer / Publisher", 0.22),
            ("Status", 0.11),
            ("Size", 0.09),
        ];
        let hdr_face = match theme.style {
            crate::theme::UiStyle::Kart | crate::theme::UiStyle::Forge01 => Face::MonoBold,
            _ => Face::Bold,
        };
        let mut cx = inner.x + 14.0 * u;
        let usable_w = inner.w - 28.0 * u;
        for (name, share) in cols {
            self.text.draw(canvas, (cx, inner.y + 24.0 * u), name, 12.0 * u, hdr_face, c.dim);
            cx += usable_w * share;
        }
        canvas.hairline_h(inner.x + 8.0 * u, inner.y + header_h, inner.w - 16.0 * u, c.high);

        let body = Rect::new(
            inner.x + 6.0 * u,
            inner.y + header_h + 4.0 * u,
            inner.w - 12.0 * u,
            inner.h - header_h - 10.0 * u,
        );
        let rows = ((body.h / row_h).floor() as usize).max(1);
        self.seen = (rows, 1);
        self.top = self.top.clamp(0.0, shown.len().saturating_sub(rows) as f32);
        canvas.clip(body);
        let first = self.top.floor() as usize;
        let offset = (self.top - first as f32) * row_h;
        for (line, &group_at) in shown.iter().enumerate().skip(first).take(rows + 1) {
            let y = body.y + (line - first) as f32 * row_h - offset;
            let row = Rect::new(body.x, y, body.w, row_h - 2.0 * u);
            let group = self.groups[group_at].clone();
            let game = self.entry(group.chosen()).clone();
            if line == self.chosen {
                crate::style::draw_surface(canvas, row, theme, u, c.raised, false);
                canvas.rounded(
                    Rect::new(row.x + 2.0 * u, row.y + 6.0 * u, 3.5 * u, row.h - 12.0 * u),
                    2.0 * u,
                    c.system(game.system),
                );
            } else if line % 2 == 1 {
                canvas.rounded(row, 4.0 * u, c.background.alpha(70));
            }
            let display = self.display_name(&game);
            let (facts, _) = self.facts_of(&game);
            let year = facts
                .as_ref()
                .and_then(|f| f.year.as_ref())
                .map(|y| y.value.to_string())
                .unwrap_or_else(|| "-".into());
            let dev = facts
                .as_ref()
                .and_then(|f| f.developer.as_ref().or(f.publisher.as_ref()))
                .map(|d| d.value.clone())
                .or_else(|| {
                    game.title.filter(|t| !t.publisher.is_empty()).map(|t| t.publisher.to_owned())
                })
                .unwrap_or_else(|| "-".into());
            let stage_opt = facts.as_ref().and_then(|f| f.stage.as_ref()).map(|(s, _)| *s);
            let stage = stage_opt.map(|s| s.words().to_owned()).unwrap_or_else(|| "-".into());
            let values = [
                display,
                SYSTEMS[game.system].label.to_owned(),
                year,
                dev,
                stage,
                bytes(game.size),
            ];
            let mut tx = inner.x + 14.0 * u;
            let by = row.y + row.h * 0.68;
            for (idx, ((_, share), val)) in cols.iter().zip(values.iter()).enumerate() {
                let col_w = usable_w * *share - 10.0 * u;
                if idx == 4
                    && theme.style == crate::theme::UiStyle::Forge01
                    && let Some(st) = stage_opt
                {
                    canvas.led_bar(
                        Rect::new(
                            tx,
                            row.y + (row.h - 7.0 * u) * 0.5,
                            (48.0 * u).min(col_w),
                            7.0 * u,
                        ),
                        (st.at() + 1).min(5),
                        5,
                        c.stages[st.at()],
                        c.high.alpha(90),
                        2.0 * u,
                    );
                    tx += usable_w * *share;
                    continue;
                }
                let face = match idx {
                    0 if theme.style == crate::theme::UiStyle::Folio => Face::SerifBold,
                    0 => Face::Bold,
                    2 | 5 => Face::Mono,
                    _ if theme.style == crate::theme::UiStyle::Forge01 => Face::Mono,
                    _ => Face::Regular,
                };
                let fitted = self.text.fit(val, 13.5 * u, face, col_w);
                let ink = if idx == 0 { c.text } else { c.dim };
                self.text.draw(canvas, (tx, by), &fitted, 13.5 * u, face, ink);
                tx += usable_w * *share;
            }
            self.hits.push((row, Hit::Game(line)));
        }
        canvas.unclip();
    }

    pub(crate) fn draw_versions(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = self.theme.colours;
        let Some(group) = self.chosen_group().cloned() else { return };
        let chosen = self.versions.unwrap_or(0);
        canvas.fill(area, c.shade);
        self.hits.push((area, Hit::Outside));
        let row_h = 58.0 * u;
        let show_pin = group.versions.len() > 1;
        let extra_h = if show_pin { 82.0 * u } else { 32.0 * u };
        let room = ((area.h - 140.0 * u - extra_h) / row_h).floor().max(1.0) as usize;
        let shown = group.versions.len().min(room);
        let first = chosen.saturating_sub(shown - 1);
        let w = (area.w * 0.6).max(480.0 * u).min(area.w - 32.0 * u);
        let h = 80.0 * u + shown as f32 * row_h + extra_h;
        let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
        canvas.rounded(panel, 16.0 * u, c.panel);
        canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);
        let name = self.entry(group.chosen()).name();
        let title = if group.versions.len() > 1 {
            format!("Versions of {name}")
        } else {
            format!("Core for {name}")
        };
        let title = self.text.fit(&title, 22.0 * u, Face::Bold, w - 40.0 * u);
        self.text.draw(
            canvas,
            (panel.x + 20.0 * u, panel.y + 42.0 * u),
            &title,
            22.0 * u,
            Face::Bold,
            c.text,
        );
        let pinned_idx = self.pinned_version_index(&group);
        for (line, &at) in group.versions.iter().enumerate().skip(first).take(shown) {
            let y = panel.y + 64.0 * u + (line - first) as f32 * row_h;
            let row = Rect::new(panel.x + 12.0 * u, y, w - 24.0 * u, row_h - 4.0 * u);
            if !self.versions_focus_checkbox && line == chosen {
                canvas.rounded(row, 10.0 * u, c.high);
                canvas.outline(row, 10.0 * u, 1.5 * u, c.accent);
            }
            let game = self.entry(at).clone();
            let tags = game.tags();
            let mut label = if tags.is_empty() { game.name() } else { tags };
            if pinned_idx == Some(line) {
                label = format!("{label}   (pinned)");
            } else if line == 0 && group.versions.len() > 1 {
                label = format!("{label}   (usual)");
            }
            let label = self.text.fit(&label, 19.0 * u, Face::Regular, row.w - 32.0 * u);
            self.text.draw(
                canvas,
                (row.x + 16.0 * u, row.y + 24.0 * u),
                &label,
                19.0 * u,
                Face::Regular,
                c.text,
            );
            let file = game.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let fmt = game.file_format();
            let sub = game.subsystem();
            let mut under = format!("{fmt}  ·  {}  ·  {file}  ({})", sub.label, bytes(game.size));
            if SYSTEMS[game.system].cores.len() > 1 {
                let player = crate::games::player_for(game.system, &game.path);
                let note = player.note().map(|n| format!(" ({n})")).unwrap_or_default();
                under = format!("{}{note}  ·  {under}", player.name());
            }
            if let Some(played) = game.played {
                under = format!("{under}  ·  played {}", ago(played));
            }
            let under = self.text.fit(&under, 13.0 * u, Face::Regular, row.w - 32.0 * u);
            self.text.draw(
                canvas,
                (row.x + 16.0 * u, row.y + 44.0 * u),
                &under,
                13.0 * u,
                Face::Regular,
                c.dim,
            );
            self.hits.push((row, Hit::Version(line)));
        }
        let mut foot_y = panel.y + 68.0 * u + shown as f32 * row_h;
        if show_pin {
            let cb_r = Rect::new(panel.x + 16.0 * u, foot_y, w - 32.0 * u, 38.0 * u);
            canvas.rounded(
                cb_r,
                9.0 * u,
                if self.versions_focus_checkbox { c.high } else { c.raised },
            );
            if self.versions_focus_checkbox {
                canvas.outline(cb_r, 9.0 * u, 1.5 * u, c.accent);
            }
            let box_s = 18.0 * u;
            let bx = Rect::new(cb_r.x + 12.0 * u, cb_r.y + (cb_r.h - box_s) * 0.5, box_s, box_s);
            canvas.rounded(bx, 4.0 * u, if self.versions_pin_checked { c.accent } else { c.panel });
            canvas.outline(
                bx,
                4.0 * u,
                1.5 * u,
                if self.versions_pin_checked { c.accent } else { c.dim },
            );
            if self.versions_pin_checked {
                self.text.draw_centred(
                    canvas,
                    (bx.x + bx.w * 0.5, bx.y + bx.h * 0.5 + 4.0 * u),
                    ui::CHECK,
                    12.0 * u,
                    Face::Icons,
                    c.on_accent,
                );
            }
            let cb_lbl = "Always launch this version";
            self.text.draw(
                canvas,
                (bx.x + bx.w + 10.0 * u, cb_r.y + cb_r.h * 0.5 + 4.8 * u),
                cb_lbl,
                14.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((cb_r, Hit::VersionPinToggle));
            foot_y += 46.0 * u;
        }
        let hint = if show_pin && SYSTEMS[group.system].cores.len() > 1 {
            "A Launch   ·   Y Always launch this version   ·   Left/Right Core   ·   B Back"
        } else if show_pin {
            "A Launch   ·   Y Always launch this version   ·   B Back"
        } else {
            "A Launch   ·   Left/Right Core   ·   B Back"
        };
        let hint_fit = self.text.fit(hint, 12.0 * u, Face::Regular, w - 36.0 * u);
        self.text.draw(
            canvas,
            (panel.x + 20.0 * u, foot_y + 16.0 * u),
            &hint_fit,
            12.0 * u,
            Face::Regular,
            c.dim,
        );
    }

    fn press_versions(&mut self, button: Button, chosen: usize) -> Flow {
        let count = self.chosen_group().map_or(0, |g| g.versions.len());
        let has_pin = count > 1;
        match button {
            Button::Up | Button::L1 | Button::L2 if count > 0 => {
                if self.versions_focus_checkbox {
                    self.versions_focus_checkbox = false;
                    self.versions = Some(count - 1);
                } else if chosen == 0 && has_pin {
                    self.versions_focus_checkbox = true;
                } else {
                    self.versions = Some((chosen + count - 1) % count);
                }
            }
            Button::Down | Button::R1 | Button::R2 if count > 0 => {
                if self.versions_focus_checkbox {
                    self.versions_focus_checkbox = false;
                    self.versions = Some(0);
                } else if chosen + 1 == count && has_pin {
                    self.versions_focus_checkbox = true;
                } else {
                    self.versions = Some((chosen + 1) % count);
                }
            }
            Button::North if has_pin => {
                self.versions_pin_checked = !self.versions_pin_checked;
            }
            Button::South if self.versions_focus_checkbox && has_pin => {
                self.versions_pin_checked = !self.versions_pin_checked;
            }
            Button::South | Button::Start => {
                return self.launch_chosen_version_from_picker(chosen);
            }
            Button::Left
                if !self.versions_focus_checkbox
                    && SYSTEMS[self.tab_system_of_chosen()].cores.len() > 1 =>
            {
                self.next_core(chosen, -1);
            }
            Button::Right
                if !self.versions_focus_checkbox
                    && SYSTEMS[self.tab_system_of_chosen()].cores.len() > 1 =>
            {
                self.next_core(chosen, 1);
            }
            Button::Select if SYSTEMS[self.tab_system_of_chosen()].cores.len() > 1 => {
                self.core_for_system(chosen);
            }
            _ => {
                self.versions = None;
                self.versions_focus_checkbox = false;
            }
        }
        self.changed = true;
        Flow::Stay
    }

    fn tab_system_of_chosen(&self) -> usize {
        self.chosen_group().map_or(0, |g| g.system)
    }

    fn core_for_system(&mut self, version: usize) {
        let Some(group) = self.chosen_group() else { return };
        let Some(&at) = group.versions.get(version) else { return };
        let (system, path) = (group.system, self.entry(at).path.clone());
        let core = crate::games::player_for(system, &path).name();
        crate::games::choose(system, &path, Some(&core), true);
        self.say(format!("{core} plays {} games now", SYSTEMS[system].label));
    }

    fn press_keyboard(&mut self, button: Button) -> Flow {
        match button {
            Button::Up | Button::Down | Button::Left | Button::Right => self.move_key(button),
            Button::South => {
                let (row, unit) = self.search.keys.unwrap_or((0, 0));
                self.press_key(Self::key_at(row, unit).1);
            }
            Button::East => self.delete(),
            Button::West => self.press_key(Key::Space),
            Button::Start => self.close_search(false),
            Button::North | Button::Select => self.close_search(true),
            Button::L1 | Button::L2 => self.move_by(-1),
            Button::R1 | Button::R2 => self.move_by(1),
        }
        self.changed = true;
        Flow::Stay
    }
}

pub(crate) fn ago(then: i64) -> String {
    let now = forge_app::clock::unix_secs() as i64;
    match (now - then).max(0) / 86_400 {
        0 => "today".into(),
        1 => "yesterday".into(),
        days => format!("{days} days ago"),
    }
}

pub(crate) fn bytes(size: u64) -> String {
    let size = size as f64;
    if size >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", size / (1024.0 * 1024.0 * 1024.0))
    } else if size >= 1024.0 * 1024.0 {
        format!("{:.1} MB", size / (1024.0 * 1024.0))
    } else {
        format!("{} KB", (size / 1024.0).ceil())
    }
}

impl View for Home {
    fn shown(&mut self, waker: Waker) {
        if let Some(meta) = &mut self.meta {
            meta.set_waker(waker.clone());
        }
        self.library.set_waker(waker.clone());
        self.waker = waker;
        self.library.start();
        self.changed = true;
    }

    fn changed(&self) -> bool {
        self.changed
            || self.said.as_ref().is_some_and(|(_, at)| at.elapsed() >= SAID)
            || self.letter.is_some_and(|(_, at)| at.elapsed() >= LETTER)
    }

    fn set_gpu_accelerated(&mut self, on: bool) {
        if self.gpu_accelerated != on {
            self.gpu_accelerated = on;
            if !on {
                self.anim.snap_all();
                self.games_over.reset();
                self.tabs_over.reset();
                self.detail_over.reset();
                self.systems_sheet_over.reset();
            }
            self.changed = true;
        }
    }

    fn draw_gpu(&mut self, frame: &mut forge_app::ui_gpu::UiFrame) -> bool {
        if self.said.as_ref().is_some_and(|(_, at)| at.elapsed() >= SAID) {
            self.said = None;
        }
        self.read_ahead();
        let mut canvas = Canvas::recording(frame);
        self.draw_all(&mut canvas);
        self.changed = false;
        self.want_seen();
        true
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32)) {
        if self.said.as_ref().is_some_and(|(_, at)| at.elapsed() >= SAID) {
            self.said = None;
        }
        self.read_ahead();
        let mut canvas = Canvas::new(rgba, size);
        self.draw_all(&mut canvas);
        self.changed = false;
        self.want_seen();
    }

    fn hover(&mut self, at: Option<(f64, f64)>) -> bool {
        if self.playing.is_some() && !self.picker_open() {
            return false;
        }
        let next = at.and_then(|(x, y)| {
            let pos = (x as f32, y as f32);
            self.hits.iter().rev().find_map(|(rect, hit)| {
                if !rect.contains(pos) {
                    return None;
                }
                if matches!(
                    hit,
                    Hit::QuitOutside
                        | Hit::QuitPanel
                        | Hit::Rooms(RoomsHit::Outside | RoomsHit::Panel)
                ) {
                    return None;
                }
                Some(*rect)
            })
        });
        self.hover_rect = next;
        next.is_some()
    }

    fn press(&mut self, button: Button) -> Flow {
        if self.playing.is_some() && !self.picker_open() {
            return Flow::Stay;
        }
        self.stop_flings();
        self.touch = false;

        // 0. Kids Mode passkey unlock modal
        if self.kids_passkey_modal.is_some() {
            if let Some(modal) = &mut self.kids_passkey_modal {
                if modal.busy {
                    if button == Button::East {
                        self.kids_passkey_modal = None;
                    }
                    self.changed = true;
                    return Flow::Stay;
                }
                match button {
                    Button::East => {
                        self.kids_passkey_modal = None;
                    }
                    Button::Up => {
                        modal.typing = true;
                        crate::draw::caret_reset();
                    }
                    Button::Down => {
                        modal.typing = false;
                    }
                    Button::Left if !modal.typing => {
                        modal.button = 0;
                    }
                    Button::Right if !modal.typing => {
                        modal.button = 1;
                    }
                    Button::South => {
                        if modal.typing || modal.button == 1 {
                            self.submit_kids_passkey();
                        } else {
                            self.kids_passkey_modal = None;
                        }
                    }
                    _ => {}
                }
            }
            self.changed = true;
            return Flow::Stay;
        }

        // 0. Exit application confirmation nag
        if let Some(yes) = self.quit_confirm {
            match button {
                Button::Left | Button::Right | Button::Up | Button::Down => {
                    self.quit_confirm = Some(!yes);
                }
                Button::South => {
                    if self.answer(yes) {
                        return Flow::Leave;
                    }
                }
                Button::East | Button::Start => {
                    self.answer(false);
                }
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        let coming = self.transfer.as_ref().is_some_and(|transfer| transfer.to_play);
        if button == Button::East && coming && !self.has_modal() {
            self.wants_cancel = true;
            return Flow::Stay;
        }

        if self.systems_sheet {
            let tabs = self.tabs().len().max(1);
            match button {
                Button::Left | Button::Up => self.change_tab((self.tab + tabs - 1) % tabs),
                Button::Right | Button::Down => self.change_tab((self.tab + 1) % tabs),
                Button::South | Button::East | Button::Start => self.systems_sheet = false,
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        if self.rooms.open() {
            self.wants_pair |= self.rooms.press(button);
            self.changed = true;
            return Flow::Stay;
        }
        if !self.has_modal() && self.press_light(button) {
            self.changed = true;
            return Flow::Stay;
        }

        if let Some(flow) = self.save_picker.as_mut().map(|picker| picker.press(button)) {
            self.save_flow(flow);
            return Flow::Stay;
        }

        // 0. Change Artwork picker modal
        let is_mobile_now = self.is_mobile_mode();
        if let Some(modal) = &mut self.art_modal {
            if modal.local_path.is_some() {
                match button {
                    Button::South => {
                        self.apply_art_local_path();
                    }
                    Button::East => {
                        modal.local_path = None;
                    }
                    _ => {}
                }
                self.changed = true;
                return Flow::Stay;
            }
            let n = modal.candidates.len();
            let cols = modal.cols.max(1);
            let min_footer = if cfg!(target_os = "android") || is_mobile_now { 1 } else { 0 };
            if let Some(fb) = modal.footer_btn {
                match button {
                    Button::L1 => {
                        let cur = ArtSlot::ALL.iter().position(|s| *s == modal.slot).unwrap_or(0);
                        let next =
                            ArtSlot::ALL[(cur + ArtSlot::ALL.len() - 1) % ArtSlot::ALL.len()];
                        let sgdb_id = modal.selected_sgdb_id;
                        self.reload_art_modal(next, sgdb_id);
                        return Flow::Stay;
                    }
                    Button::R1 => {
                        let cur = ArtSlot::ALL.iter().position(|s| *s == modal.slot).unwrap_or(0);
                        let next = ArtSlot::ALL[(cur + 1) % ArtSlot::ALL.len()];
                        let sgdb_id = modal.selected_sgdb_id;
                        self.reload_art_modal(next, sgdb_id);
                        return Flow::Stay;
                    }
                    Button::Up if n > 0 => {
                        modal.footer_btn = None;
                    }
                    Button::Left => {
                        let next = if fb <= min_footer { 4 } else { fb - 1 };
                        modal.footer_btn = Some(if next == 3 && n == 0 { 2 } else { next });
                    }
                    Button::Right => {
                        let mut next = if fb >= 4 { min_footer } else { fb + 1 };
                        if next == 3 && n == 0 {
                            next = 4;
                        }
                        modal.footer_btn = Some(next);
                    }
                    Button::South => match fb {
                        0 => self.open_own_art(),
                        1 => {
                            self.apply_art_choice(ArtChoice::Hide);
                            return Flow::Stay;
                        }
                        2 => {
                            self.apply_art_choice(ArtChoice::Reset);
                            return Flow::Stay;
                        }
                        3 if n > 0 => {
                            let url = modal.candidates[modal.chosen].url.clone();
                            self.apply_art_choice(ArtChoice::Url(url));
                            return Flow::Stay;
                        }
                        4 => self.art_modal = None,
                        _ => {}
                    },
                    Button::East => self.art_modal = None,
                    _ => {}
                }
                self.changed = true;
                return Flow::Stay;
            }
            match button {
                Button::L1 => {
                    let cur = ArtSlot::ALL.iter().position(|s| *s == modal.slot).unwrap_or(0);
                    let next = ArtSlot::ALL[(cur + ArtSlot::ALL.len() - 1) % ArtSlot::ALL.len()];
                    let sgdb_id = modal.selected_sgdb_id;
                    self.reload_art_modal(next, sgdb_id);
                    return Flow::Stay;
                }
                Button::R1 => {
                    let cur = ArtSlot::ALL.iter().position(|s| *s == modal.slot).unwrap_or(0);
                    let next = ArtSlot::ALL[(cur + 1) % ArtSlot::ALL.len()];
                    let sgdb_id = modal.selected_sgdb_id;
                    self.reload_art_modal(next, sgdb_id);
                    return Flow::Stay;
                }
                Button::West if modal.sgdb_matches.len() > 1 => {
                    let cur = modal
                        .selected_sgdb_id
                        .and_then(|id| modal.sgdb_matches.iter().position(|m| m.id == id))
                        .unwrap_or(0);
                    let next_id = modal.sgdb_matches[(cur + 1) % modal.sgdb_matches.len()].id;
                    let slot = modal.slot;
                    self.reload_art_modal(slot, Some(next_id));
                    return Flow::Stay;
                }
                Button::Left if n > 0 => {
                    modal.chosen = (modal.chosen + n - 1) % n;
                    modal.keep_chosen_visible(2);
                }
                Button::Right if n > 0 => {
                    modal.chosen = (modal.chosen + 1) % n;
                    modal.keep_chosen_visible(2);
                }
                Button::Up if n > 0 => {
                    if modal.chosen < cols {
                        modal.footer_btn = Some(min_footer);
                    } else {
                        modal.chosen = modal.chosen.saturating_sub(cols);
                        modal.keep_chosen_visible(2);
                    }
                }
                Button::Down => {
                    if n == 0 || modal.chosen + cols >= n {
                        modal.footer_btn = Some(min_footer);
                    } else {
                        modal.chosen = (modal.chosen + cols).min(n - 1);
                        modal.keep_chosen_visible(2);
                    }
                }
                Button::South if n > 0 => {
                    let url = modal.candidates[modal.chosen].url.clone();
                    self.apply_art_choice(ArtChoice::Url(url));
                    return Flow::Stay;
                }
                Button::East => {
                    self.art_modal = None;
                }
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        // 1. Edit Metadata modal (fields 0..7 + bottom buttons 0=Reset, 1=Artwork, 2=Cancel, 3=Save)
        if let Some(modal) = &mut self.edit_modal {
            if let Some(btn) = modal.button {
                match button {
                    Button::Left => modal.button = Some((btn + 3) % 4),
                    Button::Right => modal.button = Some((btn + 1) % 4),
                    Button::Up => {
                        modal.button = None;
                        modal.field = EDIT_FIELDS.len() - 1;
                    }
                    Button::Down | Button::Select => {
                        modal.button = None;
                        modal.field = 0;
                    }
                    Button::South => match btn {
                        0 => {
                            self.reset_player_edits();
                            return Flow::Stay;
                        }
                        1 => {
                            self.open_art_modal(ArtSlot::Cover);
                            return Flow::Stay;
                        }
                        2 => self.edit_modal = None,
                        3 => {
                            self.save_edit_modal();
                            return Flow::Stay;
                        }
                        _ => {}
                    },
                    Button::East => self.edit_modal = None,
                    _ => {}
                }
                self.changed = true;
                return Flow::Stay;
            }
            match button {
                Button::Up => {
                    if modal.field == 0 {
                        modal.button = Some(1); // jump straight to Artwork...
                    } else {
                        modal.field -= 1;
                    }
                }
                Button::Down | Button::Select => {
                    if modal.field + 1 >= EDIT_FIELDS.len() {
                        modal.button = Some(1); // jump straight to Artwork...
                    } else {
                        modal.field += 1;
                    }
                }
                Button::R1 => {
                    self.open_art_modal(ArtSlot::Cover);
                    return Flow::Stay;
                }
                Button::South => {
                    self.save_edit_modal();
                    return Flow::Stay;
                }
                Button::East => {
                    self.edit_modal = None;
                }
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        // 2. Interactive Re-search modal
        if let Some(modal) = &mut self.research_modal {
            if modal.typing {
                match button {
                    Button::South => {
                        modal.typing = false;
                        self.trigger_research_query();
                    }
                    Button::East => {
                        modal.typing = false;
                    }
                    _ => {}
                }
                self.changed = true;
                return Flow::Stay;
            }
            match button {
                Button::Up if !modal.results.is_empty() => {
                    let n = modal.results.len();
                    modal.chosen = (modal.chosen + n - 1) % n;
                }
                Button::Down if !modal.results.is_empty() => {
                    modal.chosen = (modal.chosen + 1) % modal.results.len();
                }
                Button::Left | Button::Right => {
                    let by = if button == Button::Left { -1 } else { 1 };
                    modal.provider = modal.provider.step(modal.providers, by);
                    self.trigger_research_query();
                    return Flow::Stay;
                }
                Button::North => modal.typing = true,
                Button::South => {
                    let idx = modal.chosen;
                    self.apply_research_candidate(idx);
                    return Flow::Stay;
                }
                Button::East => self.research_modal = None,
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        // 2b. Manual Identify Game modal
        if let Some(modal) = &mut self.identify_modal {
            if modal.typing {
                match button {
                    Button::South | Button::East => modal.typing = false,
                    _ => {}
                }
                self.changed = true;
                return Flow::Stay;
            }
            let fcount = modal.footer_count();
            let can_clear = modal.can_clear();
            match button {
                Button::Up => {
                    if modal.footer_btn.is_some() {
                        if !modal.results.is_empty() {
                            modal.footer_btn = None;
                            modal.chosen = modal.results.len() - 1;
                        }
                    } else if modal.chosen > 0 {
                        modal.chosen -= 1;
                    } else {
                        modal.footer_btn = Some(0);
                    }
                }
                Button::Down => {
                    if modal.footer_btn.is_some() {
                        if !modal.results.is_empty() {
                            modal.footer_btn = None;
                            modal.chosen = 0;
                        }
                    } else if modal.chosen + 1 < modal.results.len() {
                        modal.chosen += 1;
                    } else {
                        modal.footer_btn = Some(0);
                    }
                }
                Button::Left => {
                    let cur = modal.footer_btn.unwrap_or(0);
                    modal.footer_btn = Some((cur + fcount - 1) % fcount);
                }
                Button::Right => {
                    let cur = modal.footer_btn.unwrap_or(fcount - 1);
                    modal.footer_btn = Some((cur + 1) % fcount);
                }
                Button::North => modal.typing = true,
                Button::West => {
                    self.deep_scan_chosen();
                    return Flow::Stay;
                }
                Button::South => {
                    if let Some(btn) = modal.footer_btn {
                        if btn == 0 {
                            self.deep_scan_chosen();
                        } else if can_clear && btn == 1 {
                            self.clear_chosen_identity();
                        } else {
                            self.identify_modal = None;
                        }
                        return Flow::Stay;
                    }
                    let idx = modal.chosen;
                    if !modal.results.is_empty() {
                        self.apply_identify_candidate(idx);
                    } else {
                        self.deep_scan_chosen();
                    }
                    return Flow::Stay;
                }
                Button::East => self.identify_modal = None,
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        // 3. Context menu (Pac-Man wrapped)
        if let Some(menu) = &mut self.context {
            let n = menu.items.len();
            match button {
                Button::Up if n > 0 => menu.chosen = (menu.chosen + n - 1) % n,
                Button::Down if n > 0 => menu.chosen = (menu.chosen + 1) % n,
                Button::South if n > 0 => {
                    let act = menu.items[menu.chosen].2;
                    return self.run_context_action(act);
                }
                Button::East => self.context = None,
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        // 4. Controller Start Main Menu (Pac-Man wrapped)
        if let Some(chosen) = self.start_menu {
            let items = self.start_menu_items();
            let n = items.len();
            match button {
                Button::Up if n > 0 => self.start_menu = Some((chosen + n - 1) % n),
                Button::Down if n > 0 => self.start_menu = Some((chosen + 1) % n),
                Button::South if n > 0 => {
                    let act = items[chosen.min(n - 1)].3;
                    return self.run_start_action(act);
                }
                Button::East | Button::Start => self.start_menu = None,
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        // 5. Select Game Info Overlay (Pac-Man wrapped)
        if let Some(chosen) = self.info_overlay {
            let btns = self.info_overlay_buttons();
            let n = btns.len();
            match button {
                Button::Left | Button::Up if n > 0 => {
                    self.info_overlay = Some((chosen + n - 1) % n);
                }
                Button::Right | Button::Down if n > 0 => {
                    self.info_overlay = Some((chosen + 1) % n);
                }
                Button::South if n > 0 => {
                    let btn = btns[chosen.min(n - 1)].2;
                    return self.run_info_button(btn);
                }
                Button::East | Button::Select => self.info_overlay = None,
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        if let Some(chosen) = self.versions {
            return self.press_versions(button, chosen);
        }
        if self.search.keys.is_some() {
            return self.press_keyboard(button);
        }
        if matches!(button, Button::L2 | Button::R2) && !self.visible().is_empty() {
            self.skip_letter(button == Button::R2);
            return Flow::Stay;
        }
        if self.theme.style == crate::theme::UiStyle::Forge01
            && !self.library.games.is_empty()
            && let Some(flow) = self.press_forge01(button)
        {
            self.changed = true;
            return flow;
        }
        if self.theme.style == crate::theme::UiStyle::Deck
            && !self.library.games.is_empty()
            && let Some(flow) = self.press_deck(button)
        {
            self.changed = true;
            return flow;
        }
        if self.theme.style == crate::theme::UiStyle::Folio
            && !self.library.games.is_empty()
            && let Some(flow) = self.press_folio(button)
        {
            self.changed = true;
            return flow;
        }
        if self.theme.style == crate::theme::UiStyle::Kart
            && !self.library.games.is_empty()
            && let Some(flow) = self.press_kart(button)
        {
            self.changed = true;
            return flow;
        }
        // Top-right / left-rail toolbar controller focus:
        // Mobile has 3 buttons (0=Search, 1=Layout, 2=Settings); desktop adds 3=Fullscreen.
        if let FocusZone::TopBar(idx) = self.focus {
            let tabs = self.tabs().len().max(1);
            let n = if self.is_mobile_mode() { 3 } else { 4 };
            let cur = idx.min(n - 1);
            let vertical_rail =
                self.is_mobile_mode() && self.mobile_tab_strip.h > self.mobile_tab_strip.w;
            match button {
                Button::Up if vertical_rail => self.focus = FocusZone::TopBar((cur + n - 1) % n),
                Button::Down if vertical_rail => self.focus = FocusZone::TopBar((cur + 1) % n),
                Button::Right | Button::East if vertical_rail => self.focus = FocusZone::Games,
                Button::Left | Button::Up if !vertical_rail => {
                    self.focus = FocusZone::TopBar((cur + n - 1) % n);
                }
                Button::Right if !vertical_rail => self.focus = FocusZone::TopBar((cur + 1) % n),
                Button::Down | Button::East if !vertical_rail => self.focus = FocusZone::Games,
                Button::L1 => self.change_tab((self.tab + tabs - 1) % tabs),
                Button::R1 => self.change_tab((self.tab + 1) % tabs),
                Button::South => {
                    self.focus = FocusZone::Games;
                    match cur {
                        0 => self.open_search(true),
                        1 => {
                            if self.is_mobile_mode()
                                && self.theme.style != crate::theme::UiStyle::Deck
                            {
                                let next = if self.layout == Layout::List {
                                    Layout::Tiles
                                } else {
                                    Layout::List
                                };
                                self.set_layout(next);
                            } else {
                                self.set_layout(self.layout.step(1));
                            }
                        }
                        2 => self.wants_settings = true,
                        3 => self.wants_fullscreen = true,
                        _ => {}
                    }
                }
                Button::Start => {
                    self.focus = FocusZone::Games;
                    self.start_menu = Some(0);
                }
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        // Game Info / Details action buttons focus:
        // In DECK Carousel / Hero Banner: 0=Play, 1=Favorite, 2=Versions & Core, 3=... Actions.
        // In List / Split shells: 0=Play, 1=Scrape, 2=Re-search, 3=Edit.
        if let FocusZone::Details(idx) = self.focus {
            let tabs = self.tabs().len().max(1);
            let deck_horizontal = self.theme.style == crate::theme::UiStyle::Deck
                && matches!(self.layout, Layout::Showcase | Layout::Compact);
            match button {
                Button::Left => {
                    if idx > 0 {
                        self.focus = FocusZone::Details(idx - 1);
                    } else {
                        self.focus = FocusZone::Games;
                    }
                }
                Button::Right => self.focus = FocusZone::Details((idx + 1).min(3)),
                Button::East => self.focus = FocusZone::Games,
                Button::Up => {
                    if self.layout == Layout::Showcase || deck_horizontal {
                        self.focus = FocusZone::Games;
                    } else {
                        self.move_by(-1);
                    }
                }
                Button::Down => {
                    if self.layout == Layout::Showcase || deck_horizontal {
                        self.focus = FocusZone::Games;
                    } else if self.layout == Layout::List {
                        self.move_by(1);
                    }
                }
                Button::L1 => {
                    self.focus = FocusZone::Games;
                    self.change_tab((self.tab + tabs - 1) % tabs);
                }
                Button::R1 => {
                    self.focus = FocusZone::Games;
                    self.change_tab((self.tab + 1) % tabs);
                }
                Button::South => {
                    self.focus = FocusZone::Games;
                    if deck_horizontal {
                        match idx {
                            0 => return self.play_version(None),
                            1 => self.toggle_favorite_chosen(),
                            2 => self.open_versions(),
                            3 => self.open_game_context((260.0, 220.0)),
                            _ => {}
                        }
                    } else {
                        match idx {
                            0 => return self.play_version(None),
                            1 => self.scrape_chosen(),
                            2 => self.open_research_modal(),
                            3 => self.open_edit_modal(),
                            _ => {}
                        }
                    }
                }
                Button::Select => {
                    self.focus = FocusZone::Games;
                    if self.chosen_group().is_some() {
                        self.info_overlay = Some(0);
                        self.detail_scroll = 0.0;
                        self.detail_max_scroll = 0.0;
                    }
                }
                Button::Start => {
                    self.focus = FocusZone::Games;
                    self.start_menu = Some(0);
                }
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        if self.library.games.is_empty() {
            match button {
                Button::Up => self.focus = FocusZone::TopBar(2),
                Button::South if self.source.is_some() => self.wants_source = true,
                Button::West if self.source.is_some() => self.wants_retry = true,
                Button::South => self.wants_add_rom_folder = true,
                Button::Start => {
                    self.start_menu = Some(0);
                    self.anim.on_overlay_open(self.gpu_accelerated);
                }
                Button::East => self.ask_to_quit(),
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }
        let (rows, columns) = self.seen;
        let deck_hero =
            self.layout == Layout::Compact && self.theme.style == crate::theme::UiStyle::Deck;
        let (across, down) = match self.layout {
            Layout::List => (0, 1),
            Layout::Compact if deck_hero => (1, 1),
            Layout::Compact => (0, 1),
            Layout::Tiles => (1, columns as isize),
            Layout::Showcase => (1, 1),
        };
        let tabs = self.tabs().len().max(1);
        let at_top_row = match self.layout {
            Layout::Tiles => self.chosen < columns.max(1),
            Layout::Showcase => true,
            Layout::Compact if deck_hero => true,
            Layout::List | Layout::Compact => self.chosen == 0,
        };
        let mobile = self.is_mobile_mode();
        match button {
            Button::Up if at_top_row => self.focus = FocusZone::TopBar(0),
            Button::Up => self.move_by(-down),
            Button::Down
                if !mobile
                    && (self.layout == Layout::Showcase || deck_hero)
                    && self.chosen_group().is_some() =>
            {
                self.focus = FocusZone::Details(0);
            }
            Button::Down => self.move_by(down),
            Button::Right
                if !mobile && self.layout == Layout::List && self.chosen_group().is_some() =>
            {
                self.focus = FocusZone::Details(0);
            }
            Button::Left if across > 0 => self.move_by(-across),
            Button::Right if across > 0 => self.move_by(across),
            Button::Left if mobile => self.focus = FocusZone::TopBar(2),
            Button::Left => self.move_by(-(rows as isize * down)),
            Button::Right => self.move_by(rows as isize * down),
            // They skip by letter, before any view hears of them.
            Button::L2 | Button::R2 => {}
            Button::L1 => self.change_tab((self.tab + tabs - 1) % tabs),
            Button::R1 => self.change_tab((self.tab + 1) % tabs),
            Button::Select => {
                if self.chosen_group().is_some() {
                    self.info_overlay = Some(0);
                    self.detail_scroll = 0.0;
                    self.detail_max_scroll = 0.0;
                }
            }
            Button::North => self.open_search(true),
            Button::West => {
                if mobile && self.chosen_group().is_some() {
                    self.info_overlay = Some(0);
                    self.detail_scroll = 0.0;
                    self.detail_max_scroll = 0.0;
                } else {
                    self.open_game_context((260.0, 220.0));
                }
            }
            Button::Start => {
                self.start_menu = Some(0);
                self.anim.on_overlay_open(self.gpu_accelerated);
            }
            Button::South => return self.play_version(None),
            Button::East if self.search.open => self.delete(),
            Button::East if !self.search.query.is_empty() => self.close_search(true),
            Button::East => self.ask_to_quit(),
        }
        self.changed = true;
        Flow::Stay
    }

    fn point(&mut self, at: (f64, f64), how: Point) -> Flow {
        if self.playing.is_some() && !self.picker_open() {
            return Flow::Stay;
        }
        // What the room's games menu leaves out is not there to be pointed at.
        let pos = (at.0 as f32, at.1 as f32);
        if let Some(&(_, hit)) = self.hits.iter().rev().find(|(r, _)| r.contains(pos))
            && self.picker_hides(hit)
        {
            return Flow::Stay;
        }
        self.stop_flings();
        if how == Point::Touch {
            if self.is_mobile_mode() {
                self.touch = true;
            }
        } else {
            self.touch = false;
        }
        self.focus = FocusZone::Games;
        let pos = (at.0 as f32, at.1 as f32);
        let Some(&(_, hit)) = self.hits.iter().rev().find(|(rect, _)| rect.contains(pos)) else {
            return Flow::Stay;
        };
        let play = matches!(how, Point::Touch | Point::DoubleClick);
        self.changed = true;

        match hit {
            Hit::QuitOutside => {
                self.answer(false);
                return Flow::Stay;
            }
            Hit::QuitPanel => return Flow::Stay,
            Hit::QuitConfirm(yes) => {
                if self.answer(yes) {
                    return Flow::Leave;
                }
                return Flow::Stay;
            }
            Hit::TitleBarDrag => {
                if how == Point::DoubleClick {
                    self.window_cmd = Some(WindowCommand::ToggleMaximize);
                } else if how == Point::Click {
                    self.window_cmd = Some(WindowCommand::DragMove);
                }
                return Flow::Stay;
            }
            Hit::WinMinimize => {
                self.window_cmd = Some(WindowCommand::Minimize);
                return Flow::Stay;
            }
            Hit::WinMaximize => {
                self.window_cmd = Some(WindowCommand::ToggleMaximize);
                return Flow::Stay;
            }
            Hit::WinClose => {
                self.window_cmd = Some(WindowCommand::Close);
                return Flow::Stay;
            }
            Hit::Edit(eh) => {
                match eh {
                    EditHit::Field(i) => {
                        if let Some(m) = &mut self.edit_modal {
                            m.field = i;
                            m.button = None;
                        }
                    }
                    EditHit::Save => self.save_edit_modal(),
                    EditHit::ChangeArtwork => self.open_art_modal(ArtSlot::Cover),
                    EditHit::Reset => self.reset_player_edits(),
                    EditHit::Cancel | EditHit::Outside => self.edit_modal = None,
                }
                return Flow::Stay;
            }
            Hit::Art(ah) => {
                match ah {
                    ArtHit::Tab(slot) => {
                        let sgdb_id = self.art_modal.as_ref().and_then(|m| m.selected_sgdb_id);
                        self.reload_art_modal(slot, sgdb_id);
                    }
                    ArtHit::MatchStep(delta) => {
                        if let Some(m) = &self.art_modal
                            && m.sgdb_matches.len() > 1
                        {
                            let len = m.sgdb_matches.len() as isize;
                            let cur = m
                                .selected_sgdb_id
                                .and_then(|id| m.sgdb_matches.iter().position(|x| x.id == id))
                                .unwrap_or(0) as isize;
                            let next = (cur + delta).rem_euclid(len) as usize;
                            let next_id = m.sgdb_matches[next].id;
                            let slot = m.slot;
                            self.reload_art_modal(slot, Some(next_id));
                        }
                    }
                    ArtHit::Candidate(i) => {
                        let url = self.art_modal.as_mut().and_then(|m| {
                            if i < m.candidates.len() {
                                m.chosen = i;
                                Some(m.candidates[i].url.clone())
                            } else {
                                None
                            }
                        });
                        if let Some(url) = url {
                            self.apply_art_choice(ArtChoice::Url(url));
                        }
                    }
                    ArtHit::ApplySelected => {
                        let url = self
                            .art_modal
                            .as_ref()
                            .and_then(|m| m.candidates.get(m.chosen))
                            .map(|c| c.url.clone());
                        if let Some(url) = url {
                            self.apply_art_choice(ArtChoice::Url(url));
                        }
                    }
                    ArtHit::LocalToggle => match &mut self.art_modal {
                        Some(m) if m.local_path.is_some() => m.local_path = None,
                        _ => self.open_own_art(),
                    },
                    ArtHit::LocalInput => {
                        if self.art_modal.as_ref().is_some_and(|m| m.local_path.is_none()) {
                            self.open_own_art();
                        }
                    }
                    ArtHit::LocalApply => self.apply_art_local_path(),
                    ArtHit::Hide => self.apply_art_choice(ArtChoice::Hide),
                    ArtHit::Reset => self.apply_art_choice(ArtChoice::Reset),
                    ArtHit::Close | ArtHit::Outside => self.art_modal = None,
                }
                return Flow::Stay;
            }
            Hit::Research(rh) => {
                match rh {
                    ResearchHit::QueryBox => {
                        if let Some(m) = &mut self.research_modal {
                            m.typing = true;
                        }
                    }
                    ResearchHit::Provider(p) => {
                        if let Some(m) = &mut self.research_modal {
                            m.provider = p;
                            m.typing = false;
                        }
                        self.trigger_research_query();
                    }
                    ResearchHit::SearchNow => {
                        if let Some(m) = &mut self.research_modal {
                            m.typing = false;
                        }
                        self.trigger_research_query();
                    }
                    ResearchHit::Candidate(i) => self.apply_research_candidate(i),
                    ResearchHit::Close | ResearchHit::Outside => self.research_modal = None,
                }
                return Flow::Stay;
            }
            Hit::Identify(ih) => {
                match ih {
                    IdentifyHit::QueryBox => {
                        if let Some(m) = &mut self.identify_modal {
                            m.typing = true;
                        }
                    }
                    IdentifyHit::Candidate(i) => self.apply_identify_candidate(i),
                    IdentifyHit::DeepScan => self.deep_scan_chosen(),
                    IdentifyHit::Clear => self.clear_chosen_identity(),
                    IdentifyHit::Close | IdentifyHit::Outside => self.identify_modal = None,
                }
                return Flow::Stay;
            }
            Hit::Rooms(hit) => {
                self.wants_pair |= self.rooms.hit(hit);
                return Flow::Stay;
            }
            Hit::Saves(hit) => {
                if let Some(flow) = self.save_picker.as_mut().map(|picker| picker.hit(hit)) {
                    self.save_flow(flow);
                }
                return Flow::Stay;
            }
            Hit::Context(ch) => {
                match ch {
                    ContextHit::Item(i) => {
                        if let Some(act) =
                            self.context.as_ref().and_then(|m| m.items.get(i)).map(|x| x.2)
                        {
                            return self.run_context_action(act);
                        }
                    }
                    ContextHit::Outside => self.context = None,
                }
                return Flow::Stay;
            }
            Hit::Outside => {
                if self.versions.is_some() {
                    self.versions = None;
                    self.versions_focus_checkbox = false;
                } else if self.search.open || self.search.keys.is_some() {
                    self.close_search(false);
                }
            }
            Hit::VersionPinToggle => {
                self.versions_pin_checked = !self.versions_pin_checked;
            }
            Hit::Version(line) => {
                self.versions_focus_checkbox = false;
                if play || self.versions == Some(line) {
                    return self.launch_chosen_version_from_picker(line);
                }
                self.versions = Some(line);
            }
            _ if self.versions.is_some() => {}
            Hit::Tab(tab) => {
                self.change_tab(tab);
                if how == Point::RightClick {
                    let sys = self.active_tab_system();
                    let label = sys
                        .map_or_else(|| "All Systems".to_owned(), |s| SYSTEMS[s].label.to_owned());
                    self.context = Some(ContextMenu::for_system(pos, label, sys));
                }
            }
            Hit::TabStep(delta) => {
                let len = self.tabs().len();
                if len > 0 {
                    let next = (self.tab as isize + delta).rem_euclid(len as isize) as usize;
                    self.change_tab(next);
                }
            }
            Hit::CarouselStep(delta) => {
                let len = self.visible().len();
                if len > 0 {
                    let next = (self.chosen as isize + delta).clamp(0, len as isize - 1) as usize;
                    self.select(next);
                }
            }
            Hit::Search => self.open_search(how == Point::Touch || self.is_mobile_mode()),
            Hit::SearchClose => self.close_search(true),
            Hit::SearchLimitToggle => {
                self.search_limit_to_tab = !self.search_limit_to_tab;
                self.top = 0.0;
                self.select(0);
            }
            Hit::ViewCycle => self.cycle_layout(),
            Hit::SetLayout(layout) => self.set_layout(layout),
            Hit::StartMenu => {
                self.start_menu = Some(0);
                self.anim.on_overlay_open(self.gpu_accelerated);
            }
            Hit::DetailActions => self.open_game_context(pos),
            Hit::FullscreenToggle => self.wants_fullscreen = true,
            Hit::Settings => self.request_settings(),
            Hit::KidsPasskeyInput => {
                if let Some(modal) = &mut self.kids_passkey_modal
                    && !modal.busy
                {
                    modal.typing = true;
                    crate::draw::caret_reset();
                }
            }
            Hit::KidsPasskeySubmit => self.submit_kids_passkey(),
            Hit::KidsPasskeyCancel | Hit::KidsPasskeyOutside => {
                self.kids_passkey_modal = None;
            }
            Hit::EmptyAddFolder => self.wants_add_rom_folder = true,
            Hit::EmptyPair => self.wants_pair = true,
            Hit::SwitchSource => self.wants_source = true,
            Hit::CancelTransfer => self.wants_cancel = true,
            Hit::RetrySource => self.wants_retry = true,
            Hit::StartOutside => self.start_menu = None,
            Hit::StartItem(i) => {
                let items = self.start_menu_items();
                if let Some(&(_, _, _, act)) = items.get(i) {
                    return self.run_start_action(act);
                }
            }
            Hit::InfoPanel => {}
            Hit::InfoOutside => {
                self.info_overlay = None;
                self.detail_scroll = 0.0;
                self.detail_max_scroll = 0.0;
            }
            Hit::InfoAction(i) => {
                let btns = self.info_overlay_buttons();
                if let Some(&(_, _, btn)) = btns.get(i) {
                    return self.run_info_button(btn);
                }
            }
            Hit::DetailFavorite => self.toggle_favorite_chosen(),
            _ if self.info_overlay.is_some() => {}
            Hit::DetailPlay => return self.launch_version(None, LaunchMode::Local),
            Hit::DetailStream => return self.launch_version(None, LaunchMode::Stream),
            Hit::DetailMultiStream => return self.launch_version(None, LaunchMode::MultiStream),
            Hit::DetailScrape => self.scrape_chosen(),
            Hit::DetailResearch => self.open_research_modal(),
            Hit::DetailEdit => self.open_edit_modal(),
            Hit::Scan(hit) => self.handle_scan_hit(hit),
            Hit::Key(row, unit) => {
                self.search.keys = Some((row, unit));
                self.press_key(Self::key_at(row, unit).1);
            }
            Hit::Versions => self.versions_or_actions(pos),
            Hit::GamePlay(line) => {
                self.select(line);
                return self.play_version(None);
            }
            Hit::MobileLibraryTab => {
                self.systems_sheet = false;
                if self.search.open {
                    self.close_search(false);
                }
            }
            Hit::MobileSystemsSheet => {
                self.systems_sheet = !self.systems_sheet;
                self.systems_sheet_scroll = 0.0;
                if self.systems_sheet {
                    self.anim.on_overlay_open(self.gpu_accelerated);
                }
            }
            Hit::MobileSystemsClose => {
                self.systems_sheet = false;
            }
            Hit::MobileSystemPick(tab) => {
                self.change_tab(tab);
                self.systems_sheet = false;
            }
            Hit::RowFavorite(line) => {
                self.select(line);
                self.toggle_favorite_chosen();
            }
            Hit::RowMore(line) => {
                self.select(line);
                self.open_game_context(pos);
            }
            Hit::StageFilter(i) => self.set_stage_filter(i),
            Hit::SortCycle => self.cycle_sort(),
            Hit::SortBy(k) => {
                self.sort_mode = k.min(FORGE_SORTS.len() - 1);
                self.top = 0.0;
                self.select(0);
            }
            Hit::PaletteJump(line) => {
                let group = self.visible().get(line).copied();
                self.close_search(true);
                if let Some(group) = group {
                    if self.stage_filter != 0 && !self.visible().contains(&group) {
                        self.stage_filter = 0;
                    }
                    if !self.visible().contains(&group) {
                        self.change_tab(
                            self.tabs().iter().position(|t| *t == TabKind::All).unwrap_or(0),
                        );
                    }
                    if let Some(at) = self.visible().iter().position(|&g| g == group) {
                        self.select(at);
                    }
                }
            }
            Hit::PaletteCmd(i) if i >= FORGE_COMMANDS.len() => {
                self.close_search(false);
            }
            Hit::PaletteCmd(i) => {
                self.close_search(true);
                match i {
                    0 => self.scrape_chosen(),
                    1 => self.scrape_system(None, true),
                    2 => self.wants_rescan = true,
                    3 => self.forge_cycle_layout(),
                    _ => self.wants_settings = true,
                }
            }
            Hit::Hint(i) => match i {
                0 => return self.play_version(None),
                1 => self.forge_versions_or_actions(),
                2 => self.open_search(how == Point::Touch || self.is_mobile_mode()),
                3 => {
                    self.start_menu = Some(0);
                    self.anim.on_overlay_open(self.gpu_accelerated);
                }
                4 => {
                    if self.chosen_group().is_some() {
                        self.info_overlay = Some(0);
                        self.detail_scroll = 0.0;
                        self.detail_max_scroll = 0.0;
                    }
                }
                _ => {
                    let len = self.tabs().len().max(1);
                    self.change_tab((self.tab + 1) % len);
                }
            },
            Hit::ToggleSidebar => {
                self.sidebar_collapsed = !self.sidebar_collapsed;
            }
            Hit::Game(line) => {
                let again = line == self.chosen;
                self.select(line);
                if how == Point::RightClick {
                    self.open_game_context(pos);
                } else if self.is_mobile_mode()
                    && matches!(
                        self.theme.style,
                        crate::theme::UiStyle::Deck
                            | crate::theme::UiStyle::Forge01
                            | crate::theme::UiStyle::Folio
                            | crate::theme::UiStyle::Kart
                    )
                {
                    // DECK Mobile already shows the full Hero Stage above: first tap focuses,
                    // second tap (or double-click) launches directly!
                    if again || how == Point::DoubleClick {
                        return self.play_version(None);
                    }
                } else if how == Point::Touch && self.display.touch {
                    self.info_overlay = Some(0);
                    self.detail_scroll = 0.0;
                    self.detail_max_scroll = 0.0;
                } else if play || again {
                    return self.play_version(None);
                }
            }
        }
        Flow::Stay
    }

    fn scroll(&mut self, by: f64) -> Flow {
        let u = self.last_u.max(1.0);
        let elastic = self.is_mobile_mode();
        if self.rooms.open() {
            self.rooms.scroll(by as f32);
            self.changed = true;
            return Flow::Stay;
        }
        if let Some(modal) = &mut self.art_modal {
            let total_rows = modal.candidates.len().div_ceil(modal.cols.max(1));
            if by > 0.0 && modal.scroll_row + 1 < total_rows {
                modal.scroll_row += 1;
                self.changed = true;
            } else if by < 0.0 && modal.scroll_row > 0 {
                modal.scroll_row -= 1;
                self.changed = true;
            }
            return Flow::Stay;
        }
        if self.info_overlay.is_some()
            && self.versions.is_none()
            && self.edit_modal.is_none()
            && self.research_modal.is_none()
            && self.identify_modal.is_none()
            && self.save_picker.is_none()
            && self.art_modal.is_none()
            && self.quit_confirm.is_none()
        {
            if elastic {
                self.detail_over.apply(
                    &mut self.detail_scroll,
                    self.detail_max_scroll,
                    by as f32,
                    64.0 * u,
                );
                self.changed = true;
            } else if self.detail_max_scroll > 0.0 {
                self.detail_scroll =
                    (self.detail_scroll + by as f32).clamp(0.0, self.detail_max_scroll);
                self.changed = true;
            }
            return Flow::Stay;
        }
        if self.systems_sheet {
            if elastic {
                self.systems_sheet_over.apply(
                    &mut self.systems_sheet_scroll,
                    self.systems_sheet_max,
                    by as f32,
                    56.0 * u,
                );
                self.changed = true;
            } else if self.systems_sheet_max > 0.0 {
                self.systems_sheet_scroll =
                    (self.systems_sheet_scroll + by as f32).clamp(0.0, self.systems_sheet_max);
                self.changed = true;
            }
            return Flow::Stay;
        }
        if self.has_modal() {
            return Flow::Stay;
        }
        let step = self.scroll_step_px.max(24.0);
        if elastic {
            let mut pos_px = self.top * step;
            let max_px = self.games_max_top * step;
            self.games_over.apply(&mut pos_px, max_px, by as f32, 76.0 * u);
            self.top = pos_px / step;
        } else {
            self.top = (self.top + by as f32 / step).max(0.0);
        }
        self.anim.scroll.snap(self.top);
        self.changed = true;
        Flow::Stay
    }

    fn scroll_x(&mut self, origin: (f64, f64), by: f64) -> Flow {
        let u = self.last_u.max(1.0);
        let elastic = self.is_mobile_mode();
        if self.systems_sheet {
            if elastic {
                self.systems_sheet_over.apply(
                    &mut self.systems_sheet_scroll,
                    self.systems_sheet_max,
                    by as f32,
                    56.0 * u,
                );
                self.changed = true;
            } else if self.systems_sheet_max > 0.0 {
                self.systems_sheet_scroll =
                    (self.systems_sheet_scroll + by as f32).clamp(0.0, self.systems_sheet_max);
                self.changed = true;
            }
            return Flow::Stay;
        }
        if self.has_modal() {
            return Flow::Stay;
        }
        let pt = (origin.0 as f32, origin.1 as f32);
        if self.mobile_tab_strip.contains(pt) {
            self.tabs_follow = false;
            if elastic {
                self.tabs_over.apply(
                    &mut self.tabs_moved,
                    self.tabs_max_scroll,
                    by as f32,
                    56.0 * u,
                );
            } else {
                self.tabs_moved = (self.tabs_moved + by as f32).clamp(0.0, self.tabs_max_scroll);
            }
            self.changed = true;
        } else if self.is_horizontal_games_strip()
            && (self.mobile_carousel_rect.contains(pt) || elastic)
        {
            let step = self.scroll_step_px.max(110.0);
            if elastic {
                let mut pos_px = self.top * step;
                let max_px = self.games_max_top * step;
                self.games_over.apply(&mut pos_px, max_px, by as f32, 76.0 * u);
                self.top = pos_px / step;
            } else {
                self.top = (self.top + by as f32 / step).clamp(0.0, self.games_max_top);
            }
            self.anim.scroll.snap(self.top);
            self.changed = true;
        }
        Flow::Stay
    }

    fn scroll_end(&mut self) {
        if !self.gpu_accelerated {
            let had_over = self.games_over.offset != 0.0
                || self.tabs_over.offset != 0.0
                || self.detail_over.offset != 0.0
                || self.systems_sheet_over.offset != 0.0;
            self.games_over.reset();
            self.tabs_over.reset();
            self.detail_over.reset();
            self.systems_sheet_over.reset();
            if had_over {
                self.changed = true;
            }
            return;
        }
        self.games_over.release();
        self.tabs_over.release();
        self.detail_over.release();
        self.systems_sheet_over.release();
        if self.games_over.is_animating()
            || self.tabs_over.is_animating()
            || self.detail_over.is_animating()
            || self.systems_sheet_over.is_animating()
        {
            self.changed = true;
        }
    }

    fn close(&mut self) -> Flow {
        if self.rooms.open() {
            self.rooms.press(Button::East);
            self.changed = true;
            return Flow::Stay;
        }
        if self.edit_modal.take().is_some()
            || self.research_modal.take().is_some()
            || self.identify_modal.take().is_some()
            || self.save_picker.take().is_some()
            || self.art_modal.take().is_some()
            || self.versions.take().is_some()
            || self.info_overlay.take().is_some()
            || self.start_menu.take().is_some()
            || self.context.take().is_some()
            || std::mem::take(&mut self.systems_sheet)
        {
            self.changed = true;
            return Flow::Stay;
        }
        // Back answers no; a window's close button closes it.
        if self.quit_confirm.is_some() && self.is_mobile_mode() {
            self.answer(false);
            self.changed = true;
            return Flow::Stay;
        }
        // A game that comes to be played is stopped, as with a gamepad.
        if self.is_mobile_mode() && self.transfer.as_ref().is_some_and(|transfer| transfer.to_play)
        {
            self.wants_cancel = true;
            return Flow::Stay;
        }
        if self.search.open || !self.search.query.is_empty() {
            self.close_search(true);
            return Flow::Stay;
        }
        Flow::Leave
    }

    fn display_metrics(&mut self, metrics: DisplayMetrics) {
        if self.display != metrics {
            self.display = metrics;
            self.touch = metrics.touch;
            self.in_game.display_metrics(metrics);
            self.refresh_theme();
            self.changed = true;
        }
    }

    fn woken(&mut self) -> Flow {
        let now = Instant::now();
        if self.said.as_ref().is_some_and(|(_, at)| at.elapsed() >= SAID) {
            self.said = None;
            self.changed = true;
        }
        self.changed |= self.playing.is_none() && self.rooms.turn(now);
        let step = if self.is_horizontal_games_strip() {
            self.scroll_step_px.max(110.0)
        } else {
            self.scroll_step_px.max(24.0)
        };
        let mut games_px = self.top * step;
        let games_max_px = self.games_max_top * step;
        let games_moved = self.games_over.tick_pos(&mut games_px, games_max_px, now);
        if games_moved {
            self.top = games_px / step;
            self.anim.scroll.snap(self.top);
        }
        if games_moved
            | self.tabs_over.tick_pos(&mut self.tabs_moved, self.tabs_max_scroll, now)
            | self.detail_over.tick_pos(&mut self.detail_scroll, self.detail_max_scroll, now)
            | self.systems_sheet_over.tick_pos(
                &mut self.systems_sheet_scroll,
                self.systems_sheet_max,
                now,
            )
            | self.anim.tick(now, self.gpu_accelerated)
        {
            self.changed = true;
        }
        let path = self.chosen_path();
        let found = self.library.take_found_batch();
        if found.updated {
            self.changed = true;
        }
        let mut regroup = found.regrouped;
        let mut notice = None;
        let mut finished_note = found
            .finished
            .filter(|&total| total >= 20)
            .map(|total| format!("Identified {} games", crate::library::format_count(total)));
        if let Some(meta) = &mut self.meta {
            let (changed, grouped) = meta.take_found();
            if changed {
                self.meta_gen = self.meta_gen.wrapping_add(1);
            }
            self.changed |= changed;
            regroup |= grouped;
            if let Some(res) = meta.take_search()
                && let Some(modal) = &mut self.research_modal
                && modal.provider == res.provider
            {
                modal.loading = false;
                match res.result {
                    Ok(list) => {
                        modal.results = list;
                        modal.error = None;
                    }
                    Err(e) => {
                        modal.results.clear();
                        modal.error = Some(e);
                    }
                }
                self.changed = true;
            }
            if let Some(outcome) = meta.take_art_browse()
                && let Some(modal) = &mut self.art_modal
                && modal.slot == outcome.slot
            {
                modal.apply_outcome(outcome);
                self.changed = true;
            }
            let thumbs = meta.take_art_thumbs();
            if !thumbs.is_empty()
                && let Some(modal) = &mut self.art_modal
            {
                for (url, img) in thumbs {
                    modal.thumbs.insert(url, img);
                }
                self.changed = true;
            }
            notice = meta.take_notice();
            // One that stopped stays on the screen until the player has read why.
            if meta.progress().is_some_and(|p| !p.active && !p.shown()) {
                if let Some(note) = meta.progress().and_then(|p| p.note.clone()) {
                    finished_note = Some(note);
                }
                meta.clear_progress();
                self.changed = true;
            }
        }
        if let Some(msg) = notice {
            self.say(msg);
        }
        if self.source.as_ref().is_some_and(|s| s.why.is_none())
            || self.kids_passkey_modal.as_ref().is_some_and(|m| m.busy)
        {
            self.changed = true;
        }
        if let Some(msg) = finished_note {
            self.say(msg);
        }
        if regroup {
            self.regroup_keeping(path);
        }
        Flow::Stay
    }

    fn next(&self) -> Option<Instant> {
        let now = Instant::now();
        let said = self.said.as_ref().map(|(_, at)| *at + SAID).filter(|at| *at > now);
        let letter = self.letter.map(|(_, at)| at + LETTER).filter(|at| *at > now);
        let rooms = self.rooms.next().filter(|_| self.playing.is_none());
        let connecting = self
            .source
            .as_ref()
            .filter(|s| s.why.is_none())
            .map(|_| now + Duration::from_millis(if self.gpu_accelerated { 50 } else { 140 }));
        let passkey_spin = self
            .kids_passkey_modal
            .as_ref()
            .filter(|m| m.busy)
            .map(|_| now + Duration::from_millis(if self.gpu_accelerated { 50 } else { 140 }));
        let said =
            said.into_iter().chain(letter).chain(rooms).chain(connecting).chain(passkey_spin).min();
        if !self.gpu_accelerated {
            // Software fallback disables multi-frame spring/elastic animation wakeups.
            return said;
        }
        [
            said,
            self.games_over.next_frame(),
            self.tabs_over.next_frame(),
            self.detail_over.next_frame(),
            self.systems_sheet_over.next_frame(),
            self.anim.next_frame(true),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn light(&self) -> bool {
        crate::style::is_light(self.theme.colours.background)
    }

    fn keyboard(&self) -> Option<u32> {
        // A gamepad types on this screen's own keys.
        (View::typing(self) && self.search.keys.is_none()).then_some(self.asked_keyboard)
    }

    fn typing(&self) -> bool {
        if self.playing.is_some() && !self.picker_open() {
            return false;
        }
        if let Some(modal) = &self.kids_passkey_modal {
            return !modal.busy && modal.typing;
        }
        if self.edit_modal.is_some() {
            return true;
        }
        if self.art_modal.as_ref().is_some_and(|m| m.local_path.is_some()) {
            return true;
        }
        if self.research_modal.as_ref().is_some_and(|m| m.typing) {
            return true;
        }
        if self.identify_modal.as_ref().is_some_and(|m| m.typing) {
            return true;
        }
        self.search.open && self.versions.is_none()
    }

    fn text(&mut self, text: &str) -> Flow {
        if let Some(modal) = &mut self.kids_passkey_modal {
            if modal.busy || !modal.typing {
                return Flow::Stay;
            }
            modal.error = None;
            if text == "\x15" {
                modal.input.clear();
            } else if text == "\x08" {
                modal.input.pop();
            } else {
                for ch in text.chars() {
                    if !ch.is_control() && modal.input.chars().count() < 32 {
                        modal.input.push(ch);
                    }
                }
            }
            self.changed = true;
            return Flow::Stay;
        }
        if text == "\x15" {
            if let Some(modal) = &mut self.edit_modal {
                modal.active_mut().clear();
                self.changed = true;
                return Flow::Stay;
            }
            if let Some(modal) = &mut self.art_modal
                && let Some(path) = &mut modal.local_path
            {
                path.clear();
                self.changed = true;
                return Flow::Stay;
            }
            if let Some(modal) = &mut self.research_modal
                && modal.typing
            {
                modal.query.clear();
                self.changed = true;
                return Flow::Stay;
            }
            if let Some(modal) = &mut self.identify_modal
                && modal.typing
            {
                modal.query.clear();
                self.refresh_identify_results();
                return Flow::Stay;
            }
            self.search.query.clear();
            self.select(0);
            return Flow::Stay;
        }
        if text == "\x08" {
            if let Some(modal) = &mut self.edit_modal {
                modal.active_mut().pop();
                self.changed = true;
                return Flow::Stay;
            }
            if let Some(modal) = &mut self.art_modal
                && let Some(path) = &mut modal.local_path
            {
                path.pop();
                self.changed = true;
                return Flow::Stay;
            }
            if let Some(modal) = &mut self.research_modal
                && modal.typing
            {
                modal.query.pop();
                self.changed = true;
                return Flow::Stay;
            }
            if let Some(modal) = &mut self.identify_modal
                && modal.typing
            {
                modal.query.pop();
                self.refresh_identify_results();
                return Flow::Stay;
            }
            self.delete();
            return Flow::Stay;
        }
        if let Some(modal) = &mut self.edit_modal {
            modal.push_str(text);
            self.changed = true;
            return Flow::Stay;
        }
        if let Some(modal) = &mut self.art_modal
            && let Some(path) = &mut modal.local_path
        {
            for ch in text.chars() {
                if !ch.is_control() && path.chars().count() < 512 {
                    path.push(ch);
                }
            }
            self.changed = true;
            return Flow::Stay;
        }
        if let Some(modal) = &mut self.research_modal
            && modal.typing
        {
            for ch in text.chars() {
                if modal.query.chars().count() < 80 {
                    modal.query.push(ch);
                }
            }
            self.changed = true;
            return Flow::Stay;
        }
        if let Some(modal) = &mut self.identify_modal
            && modal.typing
        {
            for ch in text.chars() {
                if !ch.is_control() && modal.query.chars().count() < 80 {
                    modal.query.push(ch);
                }
            }
            self.refresh_identify_results();
            return Flow::Stay;
        }
        self.search.keys = None;
        self.type_text(&text.to_lowercase());
        Flow::Stay
    }

    fn find(&mut self) -> Flow {
        if self.playing.is_none()
            && self.edit_modal.is_none()
            && self.research_modal.is_none()
            && self.identify_modal.is_none()
            && self.save_picker.is_none()
            && self.art_modal.is_none()
        {
            self.open_search(false);
        }
        Flow::Stay
    }

    fn game(&mut self) -> Option<Game> {
        self.game.take()
    }

    fn ended(&mut self, ended: Ended) {
        self.back_from(match ended {
            Ended::Quit => None,
            Ended::Failed(why) => Some(why),
        });
    }

    fn game_menu(&mut self) -> Option<&mut dyn GameMenu> {
        Some(&mut self.in_game)
    }

    #[cfg(not(target_family = "wasm"))]
    fn game_bar(&mut self) -> Option<&mut dyn forge_app::shell::GameBar> {
        // The room's bar, with this landing in its games menu ([`RoomBar`]).
        self.stream_bar.as_ref()?;
        if let Some(ids) =
            self.stream_bar.as_ref().and_then(crate::stream_play::NativeBar::art_wanted)
        {
            let art = self.room_art(&ids);
            if let Some(bar) = self.stream_bar.as_mut() {
                bar.set_art(art);
            }
        }
        Some(self)
    }

    #[cfg(not(target_family = "wasm"))]
    fn inspect(&mut self, size: (u32, u32), out: &mut forge_app::ui_inspect::UiRecorder) {
        crate::inspect::inspect_home(self, size, out);
    }
}

/// **The room's bar in the app, with this landing in its games menu**: the room's own UI
/// ([`crate::stream_play::NativeBar`]), and where its games menu leaves room, the library as the
/// home screen draws it, which takes the pointer, the wheel and the keys there. What is launched
/// there is the room's next game.
#[cfg(not(target_family = "wasm"))]
impl forge_app::shell::GameBar for Home {
    fn shows(&self) -> bool {
        self.stream_bar.as_ref().is_some_and(forge_app::shell::GameBar::shows)
    }

    fn changed(&mut self) -> bool {
        let Some(bar) = self.stream_bar.as_mut() else { return false };
        let mut changed = bar.changed();
        let open = bar.games_open();
        let ids = if open { bar.room_games() } else { Vec::new() };
        if open && !self.picker_open() {
            self.open_picker(&ids);
            changed = true;
        } else if !open && self.picker_open() {
            self.close_picker();
            changed = true;
        }
        if let Some(id) = self.take_picked()
            && let Some(bar) = self.stream_bar.as_mut()
        {
            bar.change_game(id);
            self.close_picker();
            changed = true;
        }
        if self.picker_open() {
            let _ = View::woken(self);
            let moved =
                View::changed(self) || View::next(self).is_some_and(|at| at <= Instant::now());
            // On the GPU the library is a layer of its own, drawn without the rest of the bar.
            if self.picker_gpu {
                self.picker_moved |= moved;
            } else {
                changed |= moved;
            }
        }
        changed
    }

    fn layer(&self) -> Option<[f32; 4]> {
        let area = self.stream_bar.as_ref()?.picker()?;
        self.picker_open().then_some([area.x, area.y, area.w, area.h])
    }

    fn set_gpu(&mut self, on: bool) {
        self.picker_gpu = on;
        if let Some(bar) = self.stream_bar.as_mut() {
            forge_app::shell::GameBar::set_gpu(bar, on);
        }
    }

    fn draw_gpu(&mut self, frame: &mut forge_app::ui_gpu::UiFrame) -> bool {
        self.stream_bar.as_mut().is_some_and(|bar| forge_app::shell::GameBar::draw_gpu(bar, frame))
    }

    fn pictures(&mut self, frame: &mut forge_app::ui_gpu::UiFrame) -> bool {
        self.stream_bar.as_mut().is_some_and(|bar| forge_app::shell::GameBar::pictures(bar, frame))
    }

    fn layer_changed(&mut self) -> bool {
        std::mem::take(&mut self.picker_moved)
    }

    fn draw_layer(&mut self, frame: &mut forge_app::ui_gpu::UiFrame) -> bool {
        // The bar is inside the screen's edges.
        let edges = self.display.insets;
        self.display.insets = edges.map(|edge| edge.min(1.0));
        let drawn = self.picker_open() && View::draw_gpu(self, frame);
        self.display.insets = edges;
        drawn
    }

    fn scrolls_at(&self, at: (f64, f64)) -> bool {
        let picker = self.stream_bar.as_ref().and_then(crate::stream_play::NativeBar::picker);
        picker.is_some_and(|r| r.contains((at.0 as f32, at.1 as f32)))
    }

    fn next(&self) -> Option<Instant> {
        let bar = self.stream_bar.as_ref().and_then(forge_app::shell::GameBar::next);
        let home = if self.picker_open() { View::next(self) } else { None };
        [bar, home].into_iter().flatten().min()
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32)) {
        let Some(bar) = self.stream_bar.as_mut() else { return };
        bar.draw(rgba, size);
        if self.picker_gpu {
            return;
        }
        let Some(area) = bar.picker() else { return };
        let (w, h) = (area.w.max(1.0) as u32, area.h.max(1.0) as u32);
        let mut pixels = std::mem::take(&mut self.picker_pixels.0);
        pixels.clear();
        pixels.resize(w as usize * h as usize * 4, 0);
        self.draw_picker(&mut pixels, (w, h));
        let (x0, y0) = (area.x.max(0.0) as usize, area.y.max(0.0) as usize);
        let stride = size.0 as usize * 4;
        for row in 0..h as usize {
            let y = y0 + row;
            if y >= size.1 as usize {
                break;
            }
            let from = &pixels[row * w as usize * 4..(row + 1) * w as usize * 4];
            let n = from.len().min(stride.saturating_sub(x0 * 4));
            rgba[y * stride + x0 * 4..y * stride + x0 * 4 + n].copy_from_slice(&from[..n]);
        }
        self.picker_pixels = (pixels, (w, h));
    }

    fn pointer(&mut self, at: (f64, f64), what: forge_app::shell::Pointer) -> bool {
        use forge_app::shell::Pointer;
        let point = (at.0 as f32, at.1 as f32);
        let Some(bar) = self.stream_bar.as_mut() else { return false };
        let Some(area) = bar.picker().filter(|r| r.contains(point)) else {
            return bar.pointer(at, what);
        };
        let local = (f64::from(point.0 - area.x), f64::from(point.1 - area.y));
        match what {
            Pointer::Move => {
                let _ = View::hover(self, Some(local));
            }
            Pointer::Down => {
                let now = Instant::now();
                let double = self.picker_click.is_some_and(|(when, was)| {
                    now.duration_since(when) < Duration::from_millis(400)
                        && (was.0 - point.0).hypot(was.1 - point.1) < 6.0
                });
                self.picker_click = Some((now, point));
                let how = if double {
                    forge_app::shell::Point::DoubleClick
                } else {
                    forge_app::shell::Point::Click
                };
                let _ = View::point(self, local, how);
            }
            Pointer::Up => {}
        }
        true
    }

    fn wheel(&mut self, at: (f64, f64), lines: f32) -> bool {
        let point = (at.0 as f32, at.1 as f32);
        let Some(bar) = self.stream_bar.as_mut() else { return false };
        if bar.picker().is_some_and(|r| r.contains(point)) {
            let _ = View::scroll(self, f64::from(lines) * 48.0);
            return true;
        }
        bar.wheel(at, lines)
    }

    fn inset(&self) -> u32 {
        self.stream_bar.as_ref().map_or(0, forge_app::shell::GameBar::inset)
    }

    fn set_scale(&mut self, scale: f32) {
        if let Some(bar) = self.stream_bar.as_mut() {
            bar.set_scale(scale);
        }
    }

    fn set_fullscreen(&mut self, on: bool) {
        if let Some(bar) = self.stream_bar.as_mut() {
            bar.set_fullscreen(on);
        }
    }

    fn is_open(&self) -> bool {
        self.picker_open()
            || self.stream_bar.as_ref().is_some_and(forge_app::shell::GameBar::is_open)
    }

    fn typing(&self) -> bool {
        if self.picker_open() {
            return View::typing(self);
        }
        self.stream_bar.as_ref().is_some_and(forge_app::shell::GameBar::typing)
    }

    fn text(&mut self, text: &str) {
        if self.picker_open() && View::typing(self) {
            let _ = View::text(self, text);
            return;
        }
        if let Some(bar) = self.stream_bar.as_mut() {
            bar.text(text);
        }
    }

    fn press(&mut self, button: forge_app::shell::Button) {
        if self.picker_open() && button != forge_app::shell::Button::Start {
            let _ = View::press(self, button);
            return;
        }
        if let Some(bar) = self.stream_bar.as_mut() {
            bar.press(button);
        }
    }

    fn toggle(&mut self) {
        if let Some(bar) = self.stream_bar.as_mut() {
            bar.toggle();
        }
    }

    fn hotkey(&mut self, action: forge_app::hotkeys::HotkeyAction) {
        if let Some(bar) = self.stream_bar.as_mut() {
            bar.hotkey(action);
        }
    }

    fn stream(&self) -> Option<forge_app::shell::StreamFigures> {
        self.stream_bar.as_ref().and_then(forge_app::shell::GameBar::stream)
    }

    fn leaves(&mut self) -> bool {
        self.stream_bar.as_mut().is_some_and(forge_app::shell::GameBar::leaves)
    }

    fn away(&mut self, away: bool) {
        if let Some(bar) = self.stream_bar.as_mut() {
            forge_app::shell::GameBar::away(bar, away);
        }
    }

    fn wants_fullscreen(&mut self) -> bool {
        self.stream_bar.as_mut().is_some_and(forge_app::shell::GameBar::wants_fullscreen)
    }

    fn wants_menu(&mut self) -> bool {
        self.stream_bar.as_mut().is_some_and(forge_app::shell::GameBar::wants_menu)
    }

    fn keeps_view_awake(&self) -> bool {
        self.picker_open()
    }

    fn targets(&self) -> Vec<([f32; 4], String)> {
        self.stream_bar.as_ref().map(forge_app::shell::GameBar::targets).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nes(folder: &std::path::Path, name: &str) {
        let mut file = b"NES\x1a".to_vec();
        file.resize(16 + 32, name.len() as u8);
        file.extend(name.bytes());
        std::fs::write(folder.join(format!("{name}.nes")), file).expect("a game");
    }

    #[test]
    fn the_rooms_games_menu_never_outlives_its_game() {
        let library = Library::in_memory(&[]).expect("a library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        screen.playing = Some("A game".into());
        screen.open_picker(&["g1".to_owned()]);
        assert!(screen.picker_open());
        assert_eq!(screen.primary_launch().1, "Switch Game");
        // The game ends with the menu open: the home screen is its own again.
        screen.back_from(None);
        assert!(!screen.picker_open());
        assert!(screen.picker.is_none());
        assert_ne!(screen.primary_launch().1, "Switch Game");
        // A menu left behind with no game is not the home screen's either.
        screen.picker = Some(Picker { ids: std::collections::HashSet::new(), picked: None });
        assert!(!screen.picker_open());
        assert!(!screen.picker_hides(Hit::Settings));
    }

    #[test]
    fn removing_a_folder_with_the_chosen_game_keeps_the_screen_working() {
        let home = tempfile::tempdir().expect("a folder");
        let (old, new) = (home.path().join("old"), home.path().join("new"));
        std::fs::create_dir_all(&old).expect("a folder");
        std::fs::create_dir_all(&new).expect("a folder");
        for at in 0..40 {
            nes(&old, &format!("Old game {at:02}"));
        }
        for at in 0..3 {
            nes(&new, &format!("New game {at}"));
        }
        let folders = vec![(0, old.clone()), (0, new.clone())];
        let library = Library::in_memory(&folders).expect("a library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        screen.select(39);
        let mut pixels = vec![0u8; 960 * 720 * 4];
        screen.draw(&mut pixels, (960, 720));
        screen.rescan(&[(0, new)]);
        screen.draw(&mut pixels, (960, 720));
        assert_eq!(screen.visible().len(), 3);
        assert!(screen.chosen < 3);
        let _ = screen.press(Button::Down);
        screen.draw(&mut pixels, (960, 720));
    }

    #[test]
    fn many_systems_fit_the_top_bar() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = home.path().join("nes");
        std::fs::create_dir_all(&folder).expect("a folder");
        nes(&folder, "A game");
        let library = Library::in_memory(&[(0, folder)]).expect("a library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        let mut pixels = vec![0u8; 480 * 720 * 4];
        screen.draw(&mut pixels, (480, 720));
        let search = screen.hits.iter().find(|(_, hit)| *hit == Hit::Search).expect("search").0;
        for (rect, hit) in &screen.hits {
            if matches!(hit, Hit::Tab(_)) {
                assert!(rect.x + rect.w <= search.x, "a tab under the search button");
            }
        }
    }

    #[test]
    fn all_four_collection_layouts_draw_cleanly() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = home.path().join("nes");
        std::fs::create_dir_all(&folder).expect("a folder");
        nes(&folder, "Super Mario Bros");
        nes(&folder, "Metroid");
        let library = Library::in_memory(&[(0, folder)]).expect("a library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        screen.set_layout(Layout::List);
        let mut pixels = vec![0u8; 960 * 720 * 4];
        for layout in Layout::ALL {
            screen.set_layout(layout);
            screen.draw(&mut pixels, (960, 720));
        }
    }

    #[test]
    fn controller_reaches_top_bar_and_detail_buttons() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = home.path().join("nes");
        std::fs::create_dir_all(&folder).expect("a folder");
        nes(&folder, "Super Mario Bros");
        let library = Library::in_memory(&[(0, folder)]).expect("a library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        screen
            .set_theme_spec(ThemeSpec { style: crate::theme::UiStyle::Kart, ..Default::default() });
        screen.set_layout(Layout::List);
        let mut pixels = vec![0u8; 960 * 720 * 4];
        screen.draw(&mut pixels, (960, 720));

        // Up from top of Spines enters TopBar -> Right to Setup -> South opens Settings.
        let _ = screen.press(Button::Up);
        assert_eq!(screen.focus, FocusZone::TopBar(0));
        let setup_slot = screen.kart_nav.topbar_count - 1;
        for _ in 0..setup_slot {
            let _ = screen.press(Button::Right);
        }
        assert_eq!(screen.focus, FocusZone::TopBar(setup_slot));
        let _ = screen.press(Button::South);
        assert!(screen.wants_settings);
        assert_eq!(screen.focus, FocusZone::Games);

        // Right from Spines enters PVM Bay Details (row 0: Play/Ver/Fav, row 1: Scrape/Re-search/Edit).
        let _ = screen.press(Button::Right);
        assert_eq!(screen.focus, FocusZone::Details(0));
        let _ = screen.press(Button::Down);
        assert_eq!(screen.focus, FocusZone::Details(3));
        let _ = screen.press(Button::Right);
        let _ = screen.press(Button::Right);
        assert_eq!(screen.focus, FocusZone::Details(5));
        let _ = screen.press(Button::South);
        assert!(screen.edit_modal.is_some());
    }

    #[test]
    fn all_four_ui_styles_render_desktop_and_mobile_cleanly() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = home.path().join("nes");
        std::fs::create_dir_all(&folder).expect("a folder");
        nes(&folder, "Super Mario Bros");
        nes(&folder, "Metroid");
        let library = Library::in_memory(&[(0, folder)]).expect("a library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        let mut desktop = vec![0u8; 1280 * 720 * 4];
        let mut mobile = vec![0u8; 390 * 844 * 4];
        for style in crate::theme::UiStyle::ALL {
            for mode in [crate::theme::ThemeMode::Dark, crate::theme::ThemeMode::Light] {
                let spec = ThemeSpec {
                    style,
                    mode: Some(mode),
                    ambient_hero: true,
                    ..ThemeSpec::default()
                };
                screen.set_theme_spec(spec);
                for layout in Layout::ALL {
                    screen.set_layout(layout);
                    screen.touch = false;
                    screen.draw(&mut desktop, (1280, 720));
                    assert!(
                        screen.hits.iter().any(|(_, h)| matches!(h, Hit::Game(_))),
                        "{style:?} {mode:?} {layout:?} desktop should expose game hit targets"
                    );
                }
                screen.touch = true;
                screen.set_layout(Layout::Tiles);
                screen.draw(&mut mobile, (390, 844));
                assert!(
                    screen.hits.iter().any(|(_, h)| matches!(h, Hit::Game(_))),
                    "{style:?} {mode:?} mobile portrait should expose game hit targets"
                );
            }
        }
    }

    #[test]
    fn a_game_from_the_server_keeps_its_files_apart_from_the_apps_on_a_phone() {
        let home = tempfile::tempdir().expect("a folder");
        let library = Library::in_memory(&[]).expect("a library");
        let data = home.path().to_path_buf();
        let phone = Home::new(library, Vec::new(), false, Some(data.clone()));
        let args = phone.stream_args("Game.nes", "nesemu");
        let own = data.join("nesemu");
        assert_eq!(args, ["server/Game.nes".into(), OsString::from("--data-dir"), own.into()]);
        // On a computer a core has a folder of its own by itself.
        let library = Library::in_memory(&[]).expect("a library");
        let computer = Home::new(library, Vec::new(), false, None);
        assert_eq!(computer.stream_args("Game.nes", "nesemu"), ["server/Game.nes"]);
    }

    #[test]
    fn csd_window_buttons_hidden_in_fullscreen() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = home.path().join("nes");
        std::fs::create_dir_all(&folder).expect("a folder");
        nes(&folder, "Metroid");
        let library = Library::in_memory(&[(0, folder)]).expect("a library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        screen.set_layout(Layout::List);
        let mut pixels = vec![0u8; 960 * 720 * 4];

        screen.is_fullscreen = false;
        screen.draw(&mut pixels, (960, 720));
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::WinMinimize));
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::WinMaximize));
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::WinClose));

        screen.is_fullscreen = true;
        screen.draw(&mut pixels, (960, 720));
        assert!(!screen.hits.iter().any(|(_, h)| *h == Hit::WinMinimize));
        assert!(!screen.hits.iter().any(|(_, h)| *h == Hit::WinMaximize));
        assert!(!screen.hits.iter().any(|(_, h)| *h == Hit::WinClose));
    }

    #[test]
    fn controller_exit_shows_confirm_nag_and_exits_on_confirm() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = home.path().join("nes");
        std::fs::create_dir_all(&folder).expect("a folder");
        nes(&folder, "Metroid");
        let library = Library::in_memory(&[(0, folder)]).expect("a library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        screen.set_layout(Layout::List);
        let mut pixels = vec![0u8; 960 * 720 * 4];
        screen.draw(&mut pixels, (960, 720));

        // Pressing B at Home root opens Exit confirmation defaulting to Cancel.
        assert_eq!(screen.press(Button::East), Flow::Stay);
        assert_eq!(screen.quit_confirm, Some(false));
        screen.draw(&mut pixels, (960, 720));
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::QuitConfirm(false)));
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::QuitConfirm(true)));

        // Pressing A immediately cancels safely without leaving.
        assert_eq!(screen.press(Button::South), Flow::Stay);
        assert_eq!(screen.quit_confirm, None);

        // Start menu Quit also opens the confirmation nag rather than exiting immediately.
        assert_eq!(screen.run_start_action(StartAction::Quit), Flow::Stay);
        assert_eq!(screen.quit_confirm, Some(false));

        // Moving to Exit and pressing A exits the application.
        assert_eq!(screen.press(Button::Right), Flow::Stay);
        assert_eq!(screen.quit_confirm, Some(true));
        assert_eq!(screen.press(Button::South), Flow::Leave);
    }

    #[test]
    fn favorites_tab_lands_by_default_and_search_searches_all_unless_limited() {
        let home = tempfile::tempdir().expect("a folder");
        let nes_dir = home.path().join("nes");
        let snes_dir = home.path().join("snes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        std::fs::create_dir_all(&snes_dir).expect("snes dir");
        nes(&nes_dir, "Metroid");
        std::fs::write(snes_dir.join("Chrono Trigger.sfc"), vec![0u8; 4096]).expect("snes");
        let snes_sys = crate::system("snes").expect("snes system");
        let library = Library::in_memory(&[(0, nes_dir), (snes_sys, snes_dir)]).expect("library");

        let mut screen = Home::new(library, Vec::new(), true, None);
        // Without favorites, lands on All.
        assert_eq!(screen.active_tab(), TabKind::All);

        // With favorites loaded, lands on Favorites tab first by default.
        screen.set_favorites(vec![favorite_key(0, "Metroid")]);
        assert_eq!(screen.active_tab(), TabKind::Favorites);
        assert_eq!(screen.visible().len(), 1);

        // Searching on Favorites searches ALL systems by default (finds SNES Chrono Trigger!).
        screen.search.query = "chrono".into();
        assert_eq!(screen.visible().len(), 1, "global search finds SNES game while on Favorites");

        // Enabling persistent search_limit_to_tab limits search to Favorites only.
        screen.search_limit_to_tab = true;
        assert_eq!(screen.visible().len(), 0, "limited search restricts to active Favorites tab");

        // Unstarring the last favorite on Favorites falls back cleanly to All.
        screen.search.query.clear();
        screen.toggle_favorite_chosen();
        assert!(screen.take_favorites_changed());
        assert_eq!(screen.active_tab(), TabKind::All);
        assert_eq!(screen.visible().len(), 2);
    }

    #[test]
    fn mobile_detail_sheet_blocks_background_scroll_and_clicks() {
        let home = tempfile::tempdir().expect("a folder");
        let nes_dir = home.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        for i in 0..8 {
            nes(&nes_dir, &format!("Game {i}"));
        }
        let library = Library::in_memory(&[(0, nes_dir)]).expect("library");
        let mut screen = Home::new(library, Vec::new(), true, None);
        screen.display_metrics(DisplayMetrics {
            scale: 2.0,
            insets: [0.0, 48.0, 0.0, 48.0],
            touch: true,
            dark_mode: Some(true),
        });
        screen.set_layout(Layout::Tiles);
        let mut pixels = vec![0u8; 800 * 1600 * 4];
        screen.draw(&mut pixels, (800, 1600));

        // Open detail sheet for game 0.
        screen.info_overlay = Some(0);
        screen.detail_max_scroll = 240.0;
        screen.draw(&mut pixels, (800, 1600));
        screen.detail_max_scroll = 240.0;

        // Vertical drag scrolls the detail description, never the background game grid.
        let top_before = screen.top;
        screen.scroll(120.0);
        assert_eq!(
            screen.top, top_before,
            "background game grid must not scroll while detail sheet is open"
        );
        assert_eq!(screen.detail_scroll, 120.0, "detail description scrolls vertically");

        // Horizontal drag must not scroll the background system tab strip.
        let tabs_before = screen.tabs_moved;
        let strip_pt = (
            f64::from(screen.mobile_tab_strip.x + 20.0),
            f64::from(screen.mobile_tab_strip.y + 10.0),
        );
        screen.scroll_x(strip_pt, 80.0);
        assert_eq!(
            screen.tabs_moved, tabs_before,
            "system tabs must not scroll behind detail sheet"
        );

        // Tapping inside the detail sheet body never switches chosen game to a card behind it.
        let chosen_before = screen.chosen;
        let panel_rect = screen
            .hits
            .iter()
            .find(|(_, h)| *h == Hit::InfoPanel)
            .expect("detail sheet panel hit")
            .0;
        screen.point(
            (f64::from(panel_rect.x + panel_rect.w * 0.5), f64::from(panel_rect.y + 100.0)),
            Point::Touch,
        );
        assert_eq!(screen.chosen, chosen_before);
        assert!(screen.info_overlay.is_some());
    }

    #[test]
    fn gpu_display_list_records_all_four_shells_and_reuses_textures() {
        let home_dir = tempfile::tempdir().expect("a folder");
        let nes_dir = home_dir.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        nes(&nes_dir, "Chrono Trigger");
        nes(&nes_dir, "Super Metroid");
        let library = Library::in_memory(&[(0, nes_dir)]).expect("library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        let mut frame = forge_app::ui_gpu::UiFrame::default();

        for style in crate::theme::UiStyle::ALL {
            let spec = crate::theme::ThemeSpec { style, ..Default::default() };
            screen.set_theme_spec(spec);
            frame.begin((1920, 1080), 1);
            assert!(screen.draw_gpu(&mut frame));
            assert!(
                !frame.commands.is_empty(),
                "{style:?} GPU display list must emit draw commands"
            );
            assert!(!screen.changed(), "{style:?} must clear dirty flag after GPU draw");
        }

        // Second frame at the same GPU epoch should upload zero redundant textures!
        frame.begin((1920, 1080), 1);
        assert!(screen.draw_gpu(&mut frame));
        assert!(
            frame.uploads.is_empty(),
            "repeated GPU frame at same epoch must reuse cached VRAM textures and glyph atlas"
        );

        // Software fallback gates overscroll animation timers and still draws cleanly.
        screen.set_gpu_accelerated(false);
        let mut pixels = vec![0u8; 960 * 720 * 4];
        screen.draw(&mut pixels, (960, 720));
        assert!(!screen.changed());
        assert!(screen.next().is_none());
    }

    #[test]
    fn idle_after_toast_expires_does_not_spin_redraws() {
        let home_dir = tempfile::tempdir().expect("a folder");
        let nes_dir = home_dir.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        nes(&nes_dir, "Test Game");
        let library = Library::in_memory(&[(0, nes_dir)]).expect("library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        let mut pixels = vec![0u8; 1280 * 720 * 4];

        for style in crate::theme::UiStyle::ALL {
            let spec = crate::theme::ThemeSpec { style, ..Default::default() };
            screen.set_theme_spec(spec);
            screen.draw(&mut pixels, (1280, 720));
            assert!(!screen.changed(), "{style:?} should be clean immediately after draw");

            // Simulate an expired toast (`at.elapsed() >= SAID`): it must trigger one redraw to
            // clear itself and then return cleanly to idle (`changed() == false`).
            screen.said = Some((
                "Status toast".into(),
                Instant::now().checked_sub(SAID + Duration::from_secs(1)).unwrap(),
            ));
            assert!(screen.changed(), "{style:?} should request one redraw when toast expires");
            screen.draw(&mut pixels, (1280, 720));
            assert!(screen.said.is_none(), "{style:?} must clear expired toast on draw");
            assert!(
                !screen.changed(),
                "{style:?} must NOT stay dirty and spin CPU after clearing expired toast"
            );
            assert!(
                screen.next().is_none(),
                "{style:?} must NOT schedule idle timer wakeups after toast clears"
            );
        }
    }

    #[test]
    fn the_triggers_skip_by_letter_in_every_view_and_show_it() {
        let home_dir = tempfile::tempdir().expect("a folder");
        let nes_dir = home_dir.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        for name in ["1942", "Castlevania", "Contra", "Metroid", "Zanac", "Zelda"] {
            nes(&nes_dir, name);
        }
        let library = Library::in_memory(&[(0, nes_dir)]).expect("library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        let mut pixels = vec![0u8; 1280 * 720 * 4];
        for style in crate::theme::UiStyle::ALL {
            screen.set_theme_spec(ThemeSpec { style, ..Default::default() });
            for layout in Layout::ALL {
                screen.set_layout(layout);
                screen.select(0);
                screen.draw(&mut pixels, (1280, 720));
                let mut skip = |button| {
                    screen.press(button);
                    screen.draw(&mut pixels, (1280, 720));
                    (screen.chosen, screen.letter.map(|(letter, _)| letter))
                };
                for (button, to) in [
                    (Button::R2, (1, 'C')),
                    (Button::R2, (3, 'M')),
                    (Button::R2, (4, 'Z')),
                    (Button::R2, (5, 'Z')),
                    (Button::L2, (3, 'M')),
                    (Button::L2, (1, 'C')),
                    (Button::L2, (0, '#')),
                ] {
                    assert_eq!(skip(button), (to.0, Some(to.1)), "{style:?} {layout:?}");
                }
            }
        }
        // It goes away by itself.
        screen.letter =
            screen.letter.map(|(l, _)| (l, Instant::now().checked_sub(LETTER).unwrap()));
        assert!(screen.changed());
        screen.draw(&mut pixels, (1280, 720));
        assert!(screen.letter.is_none());
    }

    #[test]
    fn deck_mobile_renders_all_four_views_bottom_nav_and_systems_sheet() {
        let home_dir = tempfile::tempdir().expect("a folder");
        let nes_dir = home_dir.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        nes(&nes_dir, "Super Mario Bros");
        nes(&nes_dir, "Metroid");
        let library = Library::in_memory(&[(0, nes_dir)]).expect("library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        screen.mobile_mode = true;
        screen
            .set_theme_spec(ThemeSpec { style: crate::theme::UiStyle::Deck, ..Default::default() });

        for (w, h) in [(390u32, 844u32), (1280u32, 720u32)] {
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            for layout in Layout::ALL {
                screen.set_layout(layout);
                screen.draw(&mut pixels, (w, h));
                assert!(
                    screen.hits.iter().any(|(_, h)| *h == Hit::MobileSystemsSheet),
                    "DECK mobile ({w}x{h}, {layout:?}) must render Systems bottom nav tab"
                );
                assert!(
                    screen.hits.iter().any(|(_, h)| *h == Hit::DetailPlay),
                    "DECK mobile ({w}x{h}, {layout:?}) must render Hero Play CTA"
                );
            }
        }

        // Clicking Systems tab opens the 2-column Systems sheet, and picking a system closes it.
        let mut pixels = vec![0u8; 390 * 844 * 4];
        screen.draw(&mut pixels, (390, 844));
        let sys_btn = screen
            .hits
            .iter()
            .rev()
            .find(|(_, h)| *h == Hit::MobileSystemsSheet)
            .map(|(r, _)| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5)))
            .expect("Systems tab hit");
        screen.point(sys_btn, Point::Click);
        assert!(screen.systems_sheet);

        screen.draw(&mut pixels, (390, 844));
        let pick_nes = screen
            .hits
            .iter()
            .rev()
            .find(|(_, h)| matches!(h, Hit::MobileSystemPick(1)))
            .map(|(r, _)| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5)))
            .expect("NES system tile rendered in Systems sheet");
        screen.point(pick_nes, Point::Click);
        assert!(!screen.systems_sheet);
        assert_eq!(screen.tab, 1);
    }

    #[test]
    fn controller_search_osk_does_not_overlap_results_across_shells_and_mobile() {
        let home_dir = tempfile::tempdir().expect("a folder");
        let nes_dir = home_dir.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        nes(&nes_dir, "Super Mario Bros");
        nes(&nes_dir, "Metroid");
        nes(&nes_dir, "Castlevania");
        nes(&nes_dir, "Zelda");
        let library = Library::in_memory(&[(0, nes_dir)]).expect("library");
        let mut screen = Home::new(library, Vec::new(), false, None);

        // Open search via controller North (Y) so the gamepad on-screen keyboard is active.
        screen.press(Button::North);
        assert!(screen.search.open && screen.search.keys.is_some());

        let mut pixels = vec![0u8; 1280 * 720 * 4];
        for style in crate::theme::UiStyle::ALL {
            screen.set_theme_spec(ThemeSpec { style, ..Default::default() });
            for layout in Layout::ALL {
                screen.set_layout(layout);
                screen.draw(&mut pixels, (1280, 720));
                let first_key_y = screen
                    .hits
                    .iter()
                    .filter(|(_, h)| matches!(h, Hit::Key(_, _)))
                    .map(|(r, _)| r.y)
                    .fold(f32::INFINITY, f32::min);
                let max_game_bottom = screen
                    .hits
                    .iter()
                    .filter(|(_, h)| matches!(h, Hit::Game(_) | Hit::GamePlay(_)))
                    .map(|(r, _)| r.y + r.h)
                    .fold(0.0f32, f32::max);
                assert!(
                    first_key_y.is_finite(),
                    "{style:?} {layout:?}: gamepad keyboard keys must render"
                );
                assert!(
                    max_game_bottom <= first_key_y,
                    "{style:?} {layout:?}: search results bottom ({max_game_bottom}) must not overlap keyboard top ({first_key_y})"
                );
            }
        }

        // Also check DECK Mobile Mode portrait with controller/touch OSK open.
        screen.mobile_mode = true;
        screen
            .set_theme_spec(ThemeSpec { style: crate::theme::UiStyle::Deck, ..Default::default() });
        let mut mpix = vec![0u8; 390 * 844 * 4];
        screen.draw(&mut mpix, (390, 844));
        let m_key_y = screen
            .hits
            .iter()
            .filter(|(_, h)| matches!(h, Hit::Key(_, _)))
            .map(|(r, _)| r.y)
            .fold(f32::INFINITY, f32::min);
        let m_game_bottom = screen
            .hits
            .iter()
            .filter(|(_, h)| matches!(h, Hit::Game(_) | Hit::GamePlay(_)))
            .map(|(r, _)| r.y + r.h)
            .fold(0.0f32, f32::max);
        assert!(m_key_y.is_finite(), "mobile DECK OSK keys must render");
        assert!(
            m_game_bottom <= m_key_y,
            "mobile DECK results ({m_game_bottom}) must not overlap OSK ({m_key_y})"
        );
    }

    #[test]
    fn a_game_that_did_not_start_says_why() {
        let mut screen = Home::new(Library::from_entries(Vec::new()), Vec::new(), false, None);
        screen.playing = Some("Some Game".into());
        screen.back_from(Some("there is no disc".into()));
        assert_eq!(screen.said.as_ref().map(|s| s.0.as_str()), Some("Some Game: there is no disc"));
        assert!(screen.playing.is_none());
    }

    #[test]
    fn a_servers_list_does_not_forget_what_was_played_since_it_was_asked() {
        let disc = |n: u32, played: Option<i64>| {
            crate::remote::RemoteGame {
                id: format!("f{n}"),
                system: "nes".into(),
                file: format!("Some Game (USA) (Disc {n}).nes"),
                plays: u32::from(played.is_some()),
                played,
                ..Default::default()
            }
            .entry()
            .expect("an entry")
        };
        let mut screen = Home::new(Library::from_entries(Vec::new()), Vec::new(), false, None);
        let first = |screen: &Home| screen.entry(screen.groups[0].chosen()).path.clone();
        screen.set_remote_entries(vec![disc(1, Some(100)), disc(2, None)]);
        assert_eq!(first(&screen), disc(1, None).path);
        let two = disc(2, None).path;
        screen.library.played(&two);
        // It was asked before that.
        screen.set_remote_entries(vec![disc(1, Some(100)), disc(2, None)]);
        assert_eq!(first(&screen), two);
        // A library with fewer games.
        screen.select(0);
        screen.set_remote_entries(vec![disc(1, Some(100))]);
        screen.set_remote_entries(Vec::new());
        screen.set_remote_entries(vec![disc(1, Some(100)), disc(2, None)]);
        // Another device played the first one later.
        screen.set_remote_entries(vec![disc(1, Some(i64::MAX)), disc(2, Some(200))]);
        assert_eq!(first(&screen), disc(1, None).path);
    }

    #[test]
    fn the_saves_of_a_servers_game_are_chosen_from_in_every_shell() {
        let game = crate::remote::RemoteGame {
            id: "f1".into(),
            system: "nes".into(),
            file: "Some Game (USA).nes".into(),
            game: Some(crate::identify::Identity { id: "abc".into(), ..Default::default() }),
            ..Default::default()
        };
        let mut screen = Home::new(Library::from_entries(Vec::new()), Vec::new(), false, None);
        screen.set_remote_entries(vec![game.entry().expect("an entry")]);
        let save = |id, at, in_use| crate::remote::Save {
            id,
            at,
            in_use,
            kind: "battery".into(),
            device: "deck".into(),
            ..Default::default()
        };
        for style in crate::theme::UiStyle::ALL {
            screen.set_theme_spec(ThemeSpec { style, ..Default::default() });
            for (size, mobile) in [((1280, 720), false), ((390, 844), true), ((844, 390), true)] {
                screen.mobile_mode = mobile;
                screen.open_game_context((200.0, 200.0));
                let menu = screen.context.clone().expect("a menu");
                let at = menu.items.iter().position(|item| item.2 == ContextAction::Saves);
                screen.run_context_action(menu.items[at.expect("its saves")].2);
                assert_eq!(
                    std::mem::take(&mut screen.save_asks),
                    [SaveAsk::Of { file: "f1".into() }]
                );
                let picker = screen.save_picker.as_mut().expect("the list");
                picker.came(Ok((1..=9).map(|id| save(id, id * 1000, id == 4)).collect()));
                let mut pixels = vec![0; size.0 as usize * size.1 as usize * 4];
                let press = |screen: &mut Home, pixels: &mut Vec<u8>, want: SaveHit| {
                    screen.draw(pixels, size);
                    let place = screen.hits.iter().rev().find(|(_, hit)| *hit == Hit::Saves(want));
                    let (r, _) = place.unwrap_or_else(|| panic!("{want:?} {style:?} {size:?}"));
                    assert!(
                        r.x >= 0.0 && r.x + r.w <= size.0 as f32,
                        "{want:?} {style:?} {size:?}"
                    );
                    assert!(
                        r.y >= 0.0 && r.y + r.h <= size.1 as f32,
                        "{want:?} {style:?} {size:?}"
                    );
                    let at = (f64::from(r.x + r.w / 2.0), f64::from(r.y + r.h / 2.0));
                    screen.point(at, Point::Click);
                };
                press(&mut screen, &mut pixels, SaveHit::Row(1));
                press(&mut screen, &mut pixels, SaveHit::Use);
                let ask = SaveAsk::Use { file: "f1".into(), id: 9 };
                assert_eq!(std::mem::take(&mut screen.save_asks), [ask]);
                press(&mut screen, &mut pixels, SaveHit::Delete);
                press(&mut screen, &mut pixels, SaveHit::Keep);
                assert!(screen.save_asks.is_empty());
                press(&mut screen, &mut pixels, SaveHit::Close);
                assert!(screen.save_picker.is_none(), "{style:?}");
            }
        }
    }

    #[test]
    fn change_artwork_modal_renders_switches_tabs_and_handles_local_input() {
        let home_dir = tempfile::tempdir().expect("a folder");
        let nes_dir = home_dir.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        nes(&nes_dir, "Super Mario Bros");
        let library = Library::in_memory(&[(0, nes_dir)]).expect("library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        screen
            .set_theme_spec(ThemeSpec { style: crate::theme::UiStyle::Deck, ..Default::default() });

        let mut modal = ArtModal::new("Super Mario Bros".into(), ArtSlot::Cover);
        modal.apply_outcome(meta::ArtBrowseOutcome {
            game_key: (0, "demo".into()),
            slot: ArtSlot::Cover,
            sgdb_matches: vec![
                meta::ArtGameMatch { id: 1, name: "Super Mario Bros.".into(), year: Some(1985) },
                meta::ArtGameMatch {
                    id: 2,
                    name: "Super Mario Bros. Deluxe".into(),
                    year: Some(1999),
                },
            ],
            selected_sgdb_id: Some(1),
            candidates: vec![
                meta::ArtCandidate {
                    source: "SGDB".into(),
                    label: "600x900 · alternate".into(),
                    url: "https://cdn2.steamgriddb.com/grid/1.png".into(),
                    thumb_url: "https://cdn2.steamgriddb.com/thumb/1.png".into(),
                    is_current: true,
                },
                meta::ArtCandidate {
                    source: "REG-Vault".into(),
                    label: "Box Art".into(),
                    url: "https://regvault.org/box/1.png".into(),
                    thumb_url: "https://regvault.org/box/1.png".into(),
                    is_current: false,
                },
            ],
            has_player_override: true,
            is_hidden: false,
            note: None,
        });
        screen.art_modal = Some(modal);

        // Render on Desktop and verify tabs, match switcher, candidates, and footer actions.
        let mut pixels = vec![0u8; 1280 * 764 * 4];
        screen.draw(&mut pixels, (1280, 764));
        for slot in ArtSlot::ALL {
            assert!(screen.hits.iter().any(|(_, h)| *h == Hit::Art(ArtHit::Tab(slot))));
        }
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::Art(ArtHit::MatchStep(1))));
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::Art(ArtHit::Candidate(0))));
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::Art(ArtHit::Candidate(1))));
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::Art(ArtHit::Hide)));
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::Art(ArtHit::Reset)));

        // Controller R1 switches from Cover -> Hero, L1 back to Cover, East closes.
        screen.press(Button::R1);
        assert_eq!(screen.art_modal.as_ref().unwrap().slot, ArtSlot::Hero);
        screen.press(Button::L1);
        assert_eq!(screen.art_modal.as_ref().unwrap().slot, ArtSlot::Cover);

        // Toggle local image input and type a path.
        let local_btn = screen
            .hits
            .iter()
            .rev()
            .find(|(_, h)| *h == Hit::Art(ArtHit::LocalToggle))
            .map(|(r, _)| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5)))
            .expect("Local Image button rendered");
        screen.point(local_btn, Point::Click);
        assert!(screen.typing());
        screen.text("/tmp/art.png");
        assert_eq!(screen.art_modal.as_ref().unwrap().local_path.as_deref(), Some("/tmp/art.png"));
        screen.press(Button::East); // closes local path input first
        assert!(screen.art_modal.as_ref().unwrap().local_path.is_none());

        // Render on Mobile Portrait (390x844) cleanly.
        screen.mobile_mode = true;
        let mut mpix = vec![0u8; 390 * 844 * 4];
        screen.draw(&mut mpix, (390, 844));
        assert!(screen.hits.iter().any(|(_, h)| *h == Hit::Art(ArtHit::Close)));

        // East closes the modal cleanly.
        screen.press(Button::East);
        assert!(screen.art_modal.is_none());
    }

    #[test]
    fn deck_carousel_hero_gamepad_never_traps_and_start_select_reach_edit_and_artwork() {
        let home_dir = tempfile::tempdir().expect("a folder");
        let nes_dir = home_dir.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        for i in 1..=18 {
            nes(&nes_dir, &format!("Game {i:02}"));
        }
        let library = Library::in_memory(&[(0, nes_dir)]).expect("library");
        let mut screen = Home::new(library, Vec::new(), false, None);
        screen
            .set_theme_spec(ThemeSpec { style: crate::theme::UiStyle::Deck, ..Default::default() });
        let mut pixels = vec![0u8; 1280 * 720 * 4];

        // 1. Both DECK Carousel (Showcase) and DECK Hero Banner (Compact):
        // Up focuses Details(0) -> Up focuses TopBar -> Down returns to Details -> Down returns
        // cleanly to Games without moving chosen, and Down from Games never jumps backward!
        for layout in [Layout::Showcase, Layout::Compact] {
            screen.set_layout(layout);
            screen.draw(&mut pixels, (1280, 720));
            screen.press(Button::Right);
            let before = screen.chosen;
            assert!(before >= 1);

            // Down from bottom carousel/shelf stays on Games (no reversed upward jump).
            screen.press(Button::Down);
            assert_eq!(screen.focus, FocusZone::Games);

            // Up enters Hero Stage CTAs (Details), Right steps to Favorite, Up enters TopBar.
            screen.press(Button::Up);
            assert_eq!(screen.focus, FocusZone::Details(0));
            screen.press(Button::Right);
            assert_eq!(screen.focus, FocusZone::Details(1));
            screen.press(Button::Up);
            assert_eq!(
                screen.focus,
                FocusZone::TopBar(0),
                "{layout:?}: Up from Details must reach TopBar"
            );

            // Down steps cleanly TopBar -> Details(0) -> Games without changing chosen!
            screen.press(Button::Down);
            assert_eq!(screen.focus, FocusZone::Details(0));
            screen.press(Button::Down);
            assert_eq!(
                screen.focus,
                FocusZone::Games,
                "{layout:?}: Down from Details must return cleanly to Games"
            );
            assert_eq!(
                screen.chosen, before,
                "{layout:?}: vertical focus navigation must not move carousel"
            );
        }

        // 2. Big Grid shows at least 2 full visible rows (2.5+ rows total) at 1280x720.
        screen.set_layout(Layout::Tiles);
        screen.draw(&mut pixels, (1280, 720));
        assert!(
            screen.seen.0 >= 2 && screen.seen.1 >= 6,
            "Big Grid should fit >= 2 full rows x 6+ cols, got {:?}",
            screen.seen
        );

        // 3. Start Quick Menu puts Edit Title Metadata (0) and Change Artwork (1) at the top.
        screen.press(Button::Start);
        assert_eq!(screen.start_menu, Some(0));
        screen.press(Button::South); // opens Edit Metadata
        assert!(screen.edit_modal.is_some());

        // Start background ROM identification so Change Artwork opens cleanly.
        screen.library.start();
        for _ in 0..80 {
            if screen.library.take_found() {
                screen.regroup();
            }
            if screen.chosen_group().is_some_and(|g| screen.entry(g.chosen()).identity.is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        // Inside Edit Metadata, Up from field 0 focuses the Artwork... button -> South opens ArtModal!
        screen.press(Button::Up);
        assert_eq!(screen.edit_modal.as_ref().unwrap().button, Some(1));
        screen.press(Button::South);
        assert!(screen.edit_modal.is_none());
        assert!(screen.art_modal.is_some(), "Artwork... button in EditModal must open ArtModal");
        screen.press(Button::East);
        assert!(screen.art_modal.is_none());

        // 4. Select overlay exposes Play (0), Artwork (1), and Edit (2).
        screen.press(Button::Select);
        assert_eq!(screen.info_overlay, Some(0));
        let btns = screen.info_overlay_buttons();
        assert!(btns.iter().any(|(_, _, b)| *b == InfoBtn::Artwork));
        assert!(btns.iter().any(|(_, _, b)| *b == InfoBtn::Edit));
        screen.press(Button::East);
        assert!(screen.info_overlay.is_none());
    }

    #[test]
    fn massive_library_10k_cached_lookups_are_o1() {
        let mut screen =
            Home::new(Library::in_memory(&[]).expect("empty"), Vec::new(), false, None);
        let nes = SYSTEMS.iter().position(|s| s.folder == "nes").expect("nes");
        let snes = SYSTEMS.iter().position(|s| s.folder == "snes").expect("snes");
        let count = 10_000usize;
        screen.library.games = (0..count)
            .map(|i| Entry {
                system: if i % 2 == 0 { nes } else { snes },
                path: PathBuf::from(format!("/roms/game_{i:05}.nes")),
                size: 32768,
                modified: 0,
                identity: None,
                id_kind: crate::library::IdKind::None,
                failed: None,
                title: None,
                plays: 0,
                played: None,
            })
            .collect();
        screen.groups = (0..count)
            .map(|i| {
                let sys = if i % 2 == 0 { nes } else { snes };
                let plain = groups::plain(&format!("Game {i:05}"));
                groups::Group { system: sys, versions: vec![i], plain }
            })
            .collect();
        screen.groups_gen = screen.groups_gen.wrapping_add(1);
        screen.set_favorites(vec!["nes:game 00000".into(), "snes:game 00001".into()]);

        // Prime caches once, then verify repeated calls are O(1) and reuse Arc<[usize]>.
        let v1 = screen.visible();
        let v2 = screen.visible();
        assert!(std::sync::Arc::ptr_eq(&v1, &v2), "visible() must reuse cached Arc across frames");
        assert_eq!(screen.system_count(nes), 5_000);
        assert_eq!(screen.system_count(snes), 5_000);
        assert_eq!(screen.favorite_count(), 2);
        assert_eq!(screen.scraped_and_playable_counts(), (0, 0));

        let t0 = Instant::now();
        for _ in 0..500 {
            let v = screen.visible();
            assert_eq!(v.len(), v1.len());
            assert_eq!(screen.system_count(nes), 5_000);
            assert_eq!(screen.favorite_count(), 2);
            assert_eq!(screen.scraped_and_playable_counts(), (0, 0));
        }
        assert!(
            t0.elapsed() < Duration::from_millis(250),
            "500 cached frame queries on 10k games should stay sub-millisecond (took {:?})",
            t0.elapsed()
        );
    }

    #[test]
    fn hide_unidentified_filters_unidentified_and_failed_games_and_updates_tab_counts() {
        let mut screen =
            Home::new(Library::in_memory(&[]).expect("empty"), Vec::new(), false, None);
        let nes = SYSTEMS.iter().position(|s| s.folder == "nes").expect("nes");
        let arcade = SYSTEMS.iter().position(|s| s.folder == "arcade").expect("arcade");
        let mk = |system, name: &str, id_kind: IdKind, failed: Option<&str>| Entry {
            system,
            path: PathBuf::from(format!("/roms/{name}")),
            size: 1024,
            modified: 0,
            identity: id_kind
                .is_identified()
                .then(|| crate::identify::Identity { id: name.into(), ..Default::default() }),
            id_kind,
            failed: failed.map(str::to_owned),
            title: None,
            plays: 0,
            played: None,
        };
        screen.library.set_entries(vec![
            mk(nes, "Verified.nes", IdKind::Hash, None),
            mk(nes, "NameMatched.nes", IdKind::Name, None),
            mk(nes, "Manual.nes", IdKind::Manual, None),
            mk(nes, "Unidentified.nes", IdKind::None, None),
            mk(arcade, "unsupported.zip", IdKind::None, Some("cabemu does not know this set")),
        ]);
        screen.regroup();

        // Default is off: all 5 games and both systems are visible.
        assert!(!screen.hide_unidentified);
        assert_eq!(screen.visible().len(), 5);
        assert_eq!(screen.system_count(nes), 4);
        assert_eq!(screen.system_count(arcade), 1);

        // Enabling hide_unidentified hides unidentified + failed games and updates system counts.
        screen.set_hide_unidentified(true);
        assert_eq!(screen.visible().len(), 3);
        assert_eq!(screen.system_count(nes), 3);
        assert_eq!(screen.system_count(arcade), 0);

        // Turning it off restores them cleanly.
        screen.set_hide_unidentified(false);
        assert_eq!(screen.visible().len(), 5);
        assert_eq!(screen.system_count(nes), 4);
        assert_eq!(screen.system_count(arcade), 1);
    }

    #[test]
    fn sort_by_system_groups_subsystems_within_multi_system_emulators() {
        let mut screen =
            Home::new(Library::in_memory(&[]).expect("empty"), Vec::new(), false, None);
        let atari = SYSTEMS.iter().position(|s| s.folder == "atari2600").expect("atari2600");
        let md = SYSTEMS.iter().position(|s| s.folder == "md").expect("md");
        let mk = |system, path: &str| Entry {
            system,
            path: PathBuf::from(path),
            size: 1024,
            modified: 0,
            identity: Some(crate::identify::Identity { id: path.into(), ..Default::default() }),
            id_kind: IdKind::Hash,
            failed: None,
            title: None,
            plays: 0,
            played: None,
        };
        screen.library.set_entries(vec![
            mk(atari, "/roms/atari7800/Asteroids.a78"),
            mk(atari, "/roms/atari5200/Berzerk.a52"),
            mk(atari, "/roms/atari2600/Yars Revenge.a26"),
            mk(atari, "/roms/atari5200/Aero.a52"),
            mk(md, "/roms/sega32x/After Burner.32x"),
            mk(md, "/roms/segacd/Lunar.cue"),
            mk(md, "/roms/md/Zero Wing.md"),
        ]);
        screen.regroup();

        // Sort by System (sort_mode == 3) groups by emulator then subsystem order, then title.
        screen.set_sort_mode(3);
        let names: Vec<(&'static str, String)> = screen
            .visible()
            .iter()
            .map(|&g| {
                let e = screen.entry(screen.groups[g].chosen());
                (e.subsystem().label, e.name())
            })
            .collect();
        let md_part: Vec<_> = names
            .iter()
            .filter(|(s, _)| matches!(*s, "Mega Drive" | "Sega CD" | "Sega 32X"))
            .map(|(s, n)| (*s, n.as_str()))
            .collect();
        assert_eq!(
            md_part,
            vec![("Mega Drive", "Zero Wing"), ("Sega CD", "Lunar"), ("Sega 32X", "After Burner")]
        );
        let atari_part: Vec<_> = names
            .iter()
            .filter(|(s, _)| s.starts_with("Atari "))
            .map(|(s, n)| (*s, n.as_str()))
            .collect();
        assert_eq!(
            atari_part,
            vec![
                ("Atari 2600", "Yars Revenge"),
                ("Atari 5200", "Aero"),
                ("Atari 5200", "Berzerk"),
                ("Atari 7800", "Asteroids"),
            ]
        );
    }
}
