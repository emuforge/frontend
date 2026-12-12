//! **The front end's home**: the player's games, by system, one entry for each game with its
//! versions in it, rendered across four built-in collection views (`List`, `Tiles`, `Showcase`,
//! and `Compact`), with manual per-title and per-system metadata scraping, a persistent REG-Vault
//! 1,000 calls/day usage bar, right-click context menus, a Manual Metadata Editor, and an
//! Interactive Re-Search picker.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use forge_app::shell::{Button, Ended, Flow, Game, GameMenu, Point, View, WindowCommand};
use forge_app::standalone::Waker;

use crate::SYSTEMS;
use crate::cards;
use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::game_menu::InGame;
use crate::groups::{self, Group};
use crate::icons::{prompt, ui};
use crate::library::{Entry, Library};
use crate::meta::{self, How, Meta, ProviderChoice};
use crate::meta_ui::{
    self, ContextAction, ContextHit, ContextMenu, EDIT_FIELDS, EditHit, EditModal, QuotaBarHit,
    ResearchHit, ResearchModal,
};
use crate::theme::{ColorScheme, DARK, Theme};

/// How long the bottom bar says something.
const SAID: Duration = Duration::from_secs(6);

/// A key of the keyboard on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Char(char),
    Space,
    Delete,
    Done,
}

/// The keyboard on the screen: rows of keys, each with how many units wide it is (13 a row).
fn keyboard() -> Vec<Vec<(Key, u32)>> {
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
            Self::Showcase => "Showcase",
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

/// Which focus zone currently holds gamepad / keyboard navigation on the Home screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FocusZone {
    /// Navigating the game list or grid.
    #[default]
    Games,
    /// Navigating the top-right toolbar buttons: Search (0), Layout (1), Settings (2), Fullscreen (3).
    TopBar(usize),
    /// Navigating the Game Info / Details buttons: Play (0), Scrape (1), Re-search (2), Edit (3).
    Details(usize),
}

/// What can be pointed at on the home screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    TitleBarDrag,
    WinMinimize,
    WinMaximize,
    WinClose,
    Tab(usize),
    TabsBack,
    TabsOn,
    Game(usize),
    Versions,
    Version(usize),
    Key(usize, u32),
    Search,
    ViewCycle,
    FullscreenToggle,
    Settings,
    DetailPlay,
    DetailScrape,
    DetailResearch,
    DetailEdit,
    EmptyAddFolder,
    StartItem(usize),
    StartOutside,
    InfoAction(usize),
    InfoOutside,
    Quota(QuotaBarHit),
    Context(ContextHit),
    Edit(EditHit),
    Research(ResearchHit),
    QuitOutside,
    QuitPanel,
    QuitConfirm(bool),
    Outside,
}

/// Action items shown in the controller-first Home Start menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartAction {
    ScrapeCurrent,
    ScrapeAll,
    AddRomFolder,
    Rescan,
    SwitchView,
    Search,
    Settings,
    Fullscreen,
    Quit,
}

/// Action buttons inside the Select Game Info overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InfoBtn {
    Play,
    Scrape,
    Research,
    Edit,
    Versions,
    Close,
}

/// A search, while it is open, and what it found after.
#[derive(Default)]
struct Search {
    query: String,
    open: bool,
    keys: Option<(usize, u32)>,
}

/// The pictures that the home screen shows.
struct Logos {
    name: Option<Image>,
    systems: Vec<Option<Image>>,
}

/// The home screen.
pub struct Home {
    /// The library.
    pub library: Library,
    /// Its games, each with its versions.
    groups: Vec<Group>,
    text: Text,
    logos: Logos,
    theme: &'static Theme,
    provider: ProviderChoice,
    tab: usize,
    tabs_moved: f32,
    layout: Layout,
    chosen: usize,
    top: f32,
    changed: bool,
    hits: Vec<(Rect, Hit)>,
    seen: (usize, usize),
    search: Search,
    versions: Option<usize>,
    start_menu: Option<usize>,
    /// Controller / Start-menu quit confirmation nag (`false` = Cancel, `true` = Exit).
    quit_confirm: Option<bool>,
    info_overlay: Option<usize>,
    context: Option<ContextMenu>,
    edit_modal: Option<EditModal>,
    research_modal: Option<ResearchModal>,
    /// What the bottom bar says for a while, such as why a game did not start.
    pub said: Option<(String, Instant)>,
    /// A game that is being played: nothing else is done in the meantime.
    pub playing: Option<String>,
    game: Option<Game>,
    in_game: InGame,
    /// Whether each game gets a socket that programs control it through (`--control`).
    pub control: bool,
    play: Option<Play>,
    data: Option<PathBuf>,
    empty: Vec<String>,
    touch: bool,
    regions: Vec<String>,
    /// Whether the player asked for the settings, until the app takes it.
    pub wants_settings: bool,
    /// Whether the player asked to jump straight to Metadata settings (e.g. Link IGDB).
    pub wants_meta_settings: bool,
    /// Whether the player clicked Add ROM Folder on the landing page or Start menu.
    pub wants_add_rom_folder: bool,
    /// Whether the player requested an immediate ROM library rescan from the Start menu.
    pub wants_rescan: bool,
    /// Whether the player toggled fullscreen from the top bar or Start menu.
    pub wants_fullscreen: bool,
    /// Whether the window is currently fullscreen (for the top-bar icon and CSD chrome).
    pub is_fullscreen: bool,
    /// Whether the window is currently maximized (for the CSD maximize/restore glyph).
    pub is_maximized: bool,
    /// Pending client-side window command requested by clicking CSD chrome or dragging the top bar.
    pub window_cmd: Option<WindowCommand>,
    /// Active controller / keyboard focus zone (`Games`, `TopBar`, or `Details`).
    focus: FocusZone,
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
}

impl Home {
    /// The home screen of a library.
    pub fn new(library: Library, empty: Vec<String>, touch: bool, data: Option<PathBuf>) -> Self {
        let logos = Logos {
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
            theme: &DARK,
            provider: ProviderChoice::RegVault,
            tab: 0,
            tabs_moved: 0.0,
            layout: Layout::List,
            chosen: 0,
            top: 0.0,
            changed: true,
            hits: Vec::new(),
            seen: (1, 1),
            search: Search::default(),
            versions: None,
            start_menu: None,
            quit_confirm: None,
            info_overlay: None,
            context: None,
            edit_modal: None,
            research_modal: None,
            said: None,
            playing: None,
            game: None,
            in_game: InGame::new(),
            control: false,
            play: None,
            data,
            empty,
            touch,
            regions,
            wants_settings: false,
            wants_meta_settings: false,
            wants_add_rom_folder: false,
            wants_rescan: false,
            wants_fullscreen: false,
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
        }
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
    }

    /// Sets the active color scheme.
    pub fn set_scheme(&mut self, scheme: ColorScheme) {
        self.theme = scheme.theme();
        self.changed = true;
    }

    /// Sets the active online metadata provider.
    pub fn set_provider(&mut self, provider: ProviderChoice) {
        self.provider = provider;
        self.changed = true;
    }

    /// Chooses each game's usual version by this order of regions from now on.
    pub fn set_regions(&mut self, regions: Vec<String>) {
        self.regions = regions;
        self.regroup();
    }

    /// **Lists the games in these folders** at once (`Library::rescan`).
    pub fn rescan(&mut self, folders: &[(usize, PathBuf)]) {
        let path = self.chosen_path();
        if let Err(e) = self.library.rescan(folders) {
            self.say(format!("The library: {e}"));
        }
        self.regroup_keeping(path);
        let count = self.visible().len();
        if self.chosen >= count {
            self.chosen = count.saturating_sub(1);
        }
    }

    /// Turns online lookups on or off at once.
    pub fn set_online(&self, on: bool) {
        if let Some(meta) = &self.meta {
            meta.set_online(on);
        }
    }

    /// Attaches the metadata subsystem.
    pub fn with_meta(mut self, meta: Meta) -> Self {
        self.meta = Some(meta);
        self.regroup();
        self
    }

    /// The systems that have games, by their places in [`SYSTEMS`].
    fn systems(&self) -> Vec<usize> {
        let mut all: Vec<usize> = self.groups.iter().map(|g| g.system).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The system selected by the active tab, or `None` for "All".
    fn active_tab_system(&self) -> Option<usize> {
        let systems = self.systems();
        self.tab.checked_sub(1).and_then(|at| systems.get(at).copied())
    }

    /// The games that are shown, by their places in `groups`.
    fn visible(&self) -> Vec<usize> {
        let only = self.active_tab_system();
        let mut shown: Vec<usize> = (0..self.groups.len())
            .filter(|&at| only.is_none_or(|s| self.groups[at].system == s))
            .filter(|&at| groups::matches(&self.groups[at].plain, &self.search.query))
            .collect();
        if !self.search.query.is_empty() {
            shown.sort_by_key(|&at| groups::closeness(&self.groups[at].plain, &self.search.query));
        }
        shown
    }

    fn chosen_group(&self) -> Option<&Group> {
        self.visible().get(self.chosen).map(|&at| &self.groups[at])
    }

    fn entry(&self, at: usize) -> &Entry {
        &self.library.games[at]
    }

    /// Display name of an entry: honors player manual title edits first.
    fn display_name(&self, game: &Entry) -> String {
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
            self.say("Still identifying game; try again in a moment");
            return;
        };
        let name = self.display_name(self.entry(group.chosen()));
        if let Some(meta) = &mut self.meta {
            meta.scrape(vec![mgame], self.provider, false, name.clone());
            self.say(format!("Scraping \"{name}\" via {}...", self.provider.label()));
        }
    }

    /// Manually scrapes all games in `system` (or all systems if `None`).
    pub fn scrape_system(&mut self, system: Option<usize>, missing_only: bool) {
        let label = system.map_or_else(|| "Library".to_owned(), |s| SYSTEMS[s].label.to_owned());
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
            self.say(format!("Scraping {count} games in {label} via {}...", self.provider.label()));
        }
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
        let modal = ResearchModal::new(name.clone(), self.provider);
        self.research_modal = Some(modal);
        self.context = None;
        if let Some(meta) = &mut self.meta {
            meta.search(mgame, name, self.provider);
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

    fn open_game_context(&mut self, at: (f32, f32)) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let entry = self.entry(group.chosen()).clone();
        let title = self.display_name(&entry);
        let has_versions = group.versions.len() > 1 || SYSTEMS[group.system].cores.len() > 1;
        let has_edits = self
            .meta
            .as_ref()
            .zip(entry.identity.as_ref())
            .and_then(|(m, id)| m.facts(entry.system, &id.id))
            .is_some_and(|f| f.matched.iter().any(|(_, how)| *how == How::Player));
        self.context = Some(ContextMenu::for_game(at, title, has_versions, has_edits));
        self.changed = true;
    }

    fn run_context_action(&mut self, action: ContextAction) -> Flow {
        self.context = None;
        self.changed = true;
        match action {
            ContextAction::Play => return self.play_version(None),
            ContextAction::ScrapeTitle => self.scrape_chosen(),
            ContextAction::ResearchTitle => self.open_research_modal(),
            ContextAction::EditMetadata => self.open_edit_modal(),
            ContextAction::Versions => self.open_versions(),
            ContextAction::ResetEdits => self.reset_player_edits(),
            ContextAction::ScrapeSystemMissing(sys) => self.scrape_system(sys, true),
            ContextAction::ScrapeSystemAll(sys) => self.scrape_system(sys, false),
        }
        Flow::Stay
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

    fn back_from(&mut self, failed: Option<String>) {
        self.playing = None;
        self.library.pause(false);
        if let Some(meta) = &self.meta {
            meta.pause(false);
        }
        if let (Some(play), Some(why)) = (self.play.take(), failed) {
            log::warn!(target: "app", "{}: {why}", play.path.display());
            self.say(format!("{}: {why}", play.name));
        }
        self.regroup();
    }

    fn select(&mut self, at: usize) {
        self.changed = true;
        let count = self.visible().len();
        if count == 0 {
            self.chosen = 0;
            return;
        }
        self.chosen = at.min(count - 1);
        let (rows, columns) = self.seen;
        if self.layout == Layout::Showcase {
            let vis = columns.max(1) as f32;
            let pos = self.chosen as f32;
            if pos < self.top {
                self.top = pos;
            } else if pos >= self.top + vis {
                self.top = (pos + 1.0 - vis).max(0.0);
            }
            return;
        }
        let row = (self.chosen / columns.max(1)) as f32;
        if row < self.top {
            self.top = row;
        } else if row >= self.top + rows as f32 {
            self.top = row + 1.0 - rows as f32;
        }
    }

    fn move_by(&mut self, by: isize) {
        let count = self.visible().len() as isize;
        if count > 0 {
            self.select((self.chosen as isize + by).clamp(0, count - 1) as usize);
        }
    }

    fn change_tab(&mut self, tab: usize) {
        let path = self.chosen_group().map(|g| self.entry(g.chosen()).path.clone());
        self.tab = tab;
        self.top = 0.0;
        let at = path.and_then(|path| {
            self.visible().iter().position(|&g| self.entry(self.groups[g].chosen()).path == path)
        });
        self.chosen = 0;
        self.select(at.unwrap_or(0));
    }

    fn play_version(&mut self, version: Option<usize>) -> Flow {
        let Some(group) = self.chosen_group() else { return Flow::Stay };
        let at = version.and_then(|v| group.versions.get(v).copied()).unwrap_or(group.chosen());
        let game = self.entry(at);
        let play = Play { system: game.system, path: game.path.clone(), name: game.name() };
        let known_title = game.title;
        let fallback_tags = game.tags();
        let fallback_id = game.identity.as_ref().map(|i| i.id.clone());
        let player = crate::games::player_for(play.system, &play.path);
        let core = match player.core() {
            Ok(core) => core,
            Err(why) => {
                self.versions = None;
                self.say(format!("{}: {why}", player.name()));
                return Flow::Stay;
            }
        };
        self.versions = None;
        self.context = None;
        self.search.open = false;
        self.search.keys = None;
        self.library.played(&play.path);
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
        self.in_game.set_context(crate::game_menu::MenuContext {
            system_idx: Some(play.system),
            frontend_data: self.frontend_data.clone(),
            android: self.data.is_some(),
            title_id,
            game_name,
            release,
            started_at: Some(std::time::Instant::now()),
        });
        self.game = Some(Game::new(core, args).with_ports(self.ports.clone()));
        self.play = Some(play);
        Flow::Stay
    }

    fn open_versions(&mut self) {
        let cores = |g: &Group| SYSTEMS[g.system].cores.len();
        if self.chosen_group().is_some_and(|g| g.versions.len() > 1 || cores(g) > 1) {
            self.versions = Some(0);
        }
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
        self.search.keys = on_screen.then_some((0, 0));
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

    fn key_at(row: usize, unit: u32) -> (usize, Key) {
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

    fn unit((width, height): (f32, f32)) -> f32 {
        (height / 720.0).min(width / 960.0).max(0.6)
    }

    fn draw_all(&mut self, canvas: &mut Canvas<'_>) {
        let theme = self.theme;
        let c = &theme.colours;
        let size = canvas.size();
        let u = Self::unit(size);
        canvas.clear(c.background);
        self.hits.clear();
        let top_bar = 62.0 * u;
        let bottom_bar = 44.0 * u;
        self.draw_tabs(canvas, Rect::new(0.0, 0.0, size.0, top_bar), u);
        let mut content = Rect::new(0.0, top_bar, size.0, size.1 - top_bar - bottom_bar);

        // Show the scrape progress / REG-Vault quota strip ONLY while actively scraping.
        let active_progress = self.meta.as_ref().and_then(Meta::progress).cloned();
        if let Some(progress) = active_progress {
            let qh = 40.0 * u;
            let qbar = Rect::new(16.0 * u, content.y + 4.0 * u, size.0 - 32.0 * u, qh);
            let used = self.meta.as_ref().map_or(0, Meta::regvault_today);
            let limit = self.meta.as_ref().map_or(1000, Meta::regvault_limit);
            let scrape_label = self
                .active_tab_system()
                .map_or_else(|| "All".to_owned(), |s| SYSTEMS[s].label.to_owned());
            let mut qhits = Vec::new();
            meta_ui::draw_quota_bar(
                canvas,
                &mut self.text,
                theme,
                u,
                qbar,
                self.provider,
                used,
                limit,
                Some(&progress),
                &scrape_label,
                &mut qhits,
            );
            for (r, h) in qhits {
                self.hits.push((r, Hit::Quota(h)));
            }
            content.y += qh + 8.0 * u;
            content.h -= qh + 8.0 * u;
        }

        if self.search.open || !self.search.query.is_empty() {
            let bar = Rect::new(16.0 * u, content.y + 4.0 * u, size.0 - 32.0 * u, 46.0 * u);
            self.draw_search_bar(canvas, bar, u);
            content.y += 54.0 * u;
            content.h -= 54.0 * u;
        }
        if self.search.keys.is_some() {
            let height = 4.0 * 50.0 * u + 24.0 * u;
            content.h -= height;
            let keys = Rect::new(0.0, content.y + content.h, size.0, height);
            self.draw_keyboard(canvas, keys, u);
        }
        if self.library.games.is_empty() {
            self.draw_empty(canvas, content, u);
        } else if self.visible().is_empty() {
            let x = content.x + content.w / 2.0;
            let words = format!("No game has \"{}\"", self.search.query);
            let y = content.y + 80.0 * u;
            self.text.draw_centred(canvas, (x, y), &words, 20.0 * u, Face::Regular, c.dim);
        } else {
            match self.layout {
                Layout::List => self.draw_list(canvas, content, u),
                Layout::Tiles => self.draw_tiles(canvas, content, u),
                Layout::Showcase => self.draw_showcase(canvas, content, u),
                Layout::Compact => self.draw_compact(canvas, content, u),
            }
        }
        let overlay = Rect::new(0.0, top_bar, size.0, size.1 - top_bar - bottom_bar);
        if self.info_overlay.is_some() {
            self.draw_info_overlay(canvas, overlay, u);
        }
        if self.start_menu.is_some() {
            self.draw_start_menu(canvas, overlay, u);
        }
        if self.versions.is_some() {
            self.draw_versions(canvas, overlay, u);
        }
        if let Some(menu) = self.context.clone() {
            let mut chits = Vec::new();
            meta_ui::draw_context_menu(
                canvas,
                &mut self.text,
                theme,
                u,
                Rect::new(0.0, 0.0, size.0, size.1),
                &menu,
                &mut chits,
            );
            for (r, h) in chits {
                self.hits.push((r, Hit::Context(h)));
            }
        }
        if let Some(modal) = self.edit_modal.clone() {
            let mut ehits = Vec::new();
            meta_ui::draw_edit_modal(canvas, &mut self.text, theme, u, overlay, &modal, &mut ehits);
            for (r, h) in ehits {
                self.hits.push((r, Hit::Edit(h)));
            }
        }
        if let Some(modal) = self.research_modal.clone() {
            let mut rhits = Vec::new();
            meta_ui::draw_research_modal(
                canvas,
                &mut self.text,
                theme,
                u,
                overlay,
                &modal,
                &mut rhits,
            );
            for (r, h) in rhits {
                self.hits.push((r, Hit::Research(h)));
            }
        }
        self.draw_bottom(canvas, Rect::new(0.0, size.1 - bottom_bar, size.0, bottom_bar), u);
        if let Some(yes) = self.quit_confirm {
            self.draw_quit_confirm(canvas, Rect::new(0.0, 0.0, size.0, size.1), u, yes);
        }
    }

    fn draw_tabs(&mut self, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
        let c = &self.theme.colours;
        // Empty titlebar background drags or double-clicks to maximize (underneath all buttons).
        self.hits.push((bar, Hit::TitleBarDrag));

        let baseline = bar.y + bar.h / 2.0 + 5.0 * u;
        let mut x = 20.0 * u;
        if let Some(name) = &self.logos.name {
            let h = 28.0 * u;
            canvas.image(Rect::new(x, bar.y + (bar.h - h) / 2.0, h * name.shape(), h), name, 1.0);
            x += h * name.shape() + 20.0 * u;
        } else {
            let at = (x, baseline + 3.0 * u);
            x += self.text.draw(canvas, at, "emuforge", 24.0 * u, Face::Bold, c.text) + 20.0 * u;
        }

        // Custom client-side window controls (Minimize / Maximize / Close), hidden in fullscreen & Android.
        let mut right = if !self.is_fullscreen && self.data.is_none() {
            let ([min_r, max_r, close_r], next_right) = crate::draw::draw_window_controls(
                canvas,
                &mut self.text,
                bar,
                u,
                self.is_maximized,
                c,
            );
            self.hits.push((min_r, Hit::WinMinimize));
            self.hits.push((max_r, Hit::WinMaximize));
            self.hits.push((close_r, Hit::WinClose));
            next_right
        } else {
            bar.w - 18.0 * u
        };

        let fs_icon = if self.is_fullscreen { ui::EXIT_FULLSCREEN } else { ui::FULLSCREEN };
        // Drawn right-to-left; TopBar focus index is left-to-right: 0=Search, 1=Layout, 2=Settings, 3=Fullscreen.
        let buttons = [
            (3usize, fs_icon, Hit::FullscreenToggle, self.is_fullscreen),
            (2usize, ui::GEAR, Hit::Settings, false),
            (1usize, self.layout.icon(), Hit::ViewCycle, false),
            (0usize, ui::SEARCH, Hit::Search, self.search.open),
        ];
        let btn_w = 38.0 * u;
        let buttons_w: f32 = buttons.len() as f32 * (btn_w + 8.0 * u);
        let strip = Rect::new(x, bar.y, (right - buttons_w - 10.0 * u - x).max(0.0), bar.h);
        self.draw_systems(canvas, strip, u, baseline);

        for (focus_idx, icon, hit, lit) in buttons {
            let pill = Rect::new(right - btn_w, bar.y + 12.0 * u, btn_w, bar.h - 24.0 * u);
            let focused = self.focus == FocusZone::TopBar(focus_idx);
            canvas.rounded(pill, 10.0 * u, if lit || focused { c.accent } else { c.raised });
            if focused {
                canvas.outline(pill, 10.0 * u, 2.0 * u, Rgba::hex(0xffffff));
            }
            let fg = if lit || focused { c.on_accent } else { c.text };
            self.text.draw_centred(
                canvas,
                (pill.x + pill.w / 2.0, baseline),
                icon,
                17.0 * u,
                Face::Icons,
                fg,
            );
            self.hits.push((pill, hit));
            right = pill.x - 8.0 * u;
        }
    }

    fn draw_systems(&mut self, canvas: &mut Canvas<'_>, strip: Rect, u: f32, baseline: f32) {
        let c = &self.theme.colours;
        let mut tabs = vec![(format!("All  {}", self.groups.len()), "All".to_owned(), None)];
        for system in self.systems() {
            let count = self.groups.iter().filter(|g| g.system == system).count();
            let label = SYSTEMS[system].label.to_owned();
            tabs.push((format!("{label}  {count}"), label, Some(system)));
        }
        let icon = 22.0 * u;
        let gap = 6.0 * u;
        let width_of = |text: &Text,
                        at: usize,
                        (full, short, system): &(String, String, Option<usize>),
                        compact: bool| {
            let image = system.and_then(|s| self.logos.systems[s].as_ref()).is_some();
            let shown = if compact && at != self.tab {
                if image {
                    return icon + 20.0 * u;
                }
                short.as_str()
            } else {
                full.as_str()
            };
            text.width(shown, 15.0 * u, Face::Bold)
                + 26.0 * u
                + if image { icon + 6.0 * u } else { 0.0 }
        };
        let total = |compact: bool| -> f32 {
            tabs.iter()
                .enumerate()
                .map(|(at, tab)| width_of(&self.text, at, tab, compact) + gap)
                .sum()
        };
        let compact = total(false) > strip.w;
        let widths: Vec<f32> = tabs
            .iter()
            .enumerate()
            .map(|(at, tab)| width_of(&self.text, at, tab, compact))
            .collect();
        let whole: f32 = widths.iter().map(|w| w + gap).sum();
        let starts: Vec<f32> =
            widths.iter().scan(0.0, |x, w| Some(std::mem::replace(x, *x + w + gap))).collect();
        let arrow = 26.0 * u;
        let scrolls = whole > strip.w;
        let view = if scrolls { strip.w - 2.0 * arrow } else { strip.w };
        if scrolls {
            let (start, width) =
                (starts[self.tab.min(starts.len() - 1)], widths[self.tab.min(widths.len() - 1)]);
            if start < self.tabs_moved {
                self.tabs_moved = start;
            } else if start + width > self.tabs_moved + view {
                self.tabs_moved = start + width - view;
            }
            self.tabs_moved = self.tabs_moved.clamp(0.0, (whole - gap - view).max(0.0));
        } else {
            self.tabs_moved = 0.0;
        }
        let left = strip.x + if scrolls { arrow } else { 0.0 };
        let shown = Rect::new(left, strip.y, view, strip.h);
        canvas.clip(shown);
        for (at, (full, short, system)) in tabs.iter().enumerate() {
            let x = left + starts[at] - self.tabs_moved;
            let pill = Rect::new(x, strip.y + 12.0 * u, widths[at], strip.h - 24.0 * u);
            if pill.x + pill.w < shown.x || pill.x > shown.x + shown.w {
                continue;
            }
            if at == self.tab {
                let colour = system.map_or(c.all, |s| c.system(s));
                canvas.rounded(pill, 10.0 * u, colour);
            }
            let image = system.and_then(|s| self.logos.systems[s].as_ref());
            let label = if compact && at != self.tab {
                if image.is_some() { None } else { Some(short) }
            } else {
                Some(full)
            };
            let mut tx = x + if label.is_none() { 10.0 * u } else { 13.0 * u };
            if let Some(image) = image {
                let place = Rect::new(
                    tx - if label.is_none() { 0.0 } else { 3.0 * u },
                    pill.y + (pill.h - icon) / 2.0,
                    icon,
                    icon,
                );
                canvas.image(place, image, 1.0);
                tx += icon + 3.0 * u;
            }
            if let Some(label) = label {
                let ink = if at == self.tab { Rgba::hex(0xffffff) } else { c.dim };
                self.text.draw(canvas, (tx, baseline), label, 15.0 * u, Face::Bold, ink);
            }
            let x0 = pill.x.max(shown.x);
            let x1 = (pill.x + pill.w).min(shown.x + shown.w);
            self.hits.push((Rect::new(x0, pill.y, x1 - x0, pill.h), Hit::Tab(at)));
        }
        canvas.unclip();
        if scrolls {
            let more_left = self.tabs_moved > 0.5;
            let more_right = self.tabs_moved + view < whole - gap - 0.5;
            for (more, x, glyph, hit) in [
                (more_left, strip.x, ui::CARET_LEFT, Hit::TabsBack),
                (more_right, strip.x + strip.w - arrow, ui::CARET_RIGHT, Hit::TabsOn),
            ] {
                let place = Rect::new(x, strip.y + 12.0 * u, arrow, strip.h - 24.0 * u);
                if more {
                    let centre = (place.x + place.w / 2.0, baseline);
                    self.text.draw_centred(canvas, centre, glyph, 18.0 * u, Face::Icons, c.text);
                    self.hits.push((place, hit));
                }
            }
        }
    }

    fn draw_search_bar(&mut self, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
        let c = &self.theme.colours;
        canvas.rounded(bar, 10.0 * u, if self.search.open { c.raised } else { c.panel });
        if self.search.open {
            canvas.outline(bar, 10.0 * u, 2.0 * u, c.accent);
        }
        let baseline = bar.y + bar.h / 2.0 + 6.0 * u;
        let mut x = bar.x + 16.0 * u;
        x += self.text.draw(canvas, (x, baseline), ui::SEARCH, 17.0 * u, Face::Icons, c.dim)
            + 10.0 * u;
        let query = self.search.query.clone();
        x += self.text.draw(canvas, (x, baseline), &query, 18.0 * u, Face::Regular, c.text);
        if self.search.open {
            canvas.fill(
                Rect::new(x + 2.0 * u, bar.y + 11.0 * u, 2.0 * u, bar.h - 22.0 * u),
                c.accent,
            );
        }
        let found = self.visible().len();
        let count = if found == 1 { "1 game".to_owned() } else { format!("{found} games") };
        let width = self.text.width(&count, 15.0 * u, Face::Regular);
        let at = (bar.x + bar.w - width - 16.0 * u, baseline);
        self.text.draw(canvas, at, &count, 15.0 * u, Face::Regular, c.dim);
        self.hits.push((bar, Hit::Search));
    }

    fn draw_keyboard(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = &self.theme.colours;
        canvas.fill(area, c.panel);
        let width = (area.w - 48.0 * u).min(900.0 * u);
        let unit = width / 13.0;
        let left = area.x + (area.w - width) / 2.0;
        let (chosen_row, chosen_unit) = self.search.keys.unwrap_or((0, 0));
        let (chosen_at, _) = Self::key_at(chosen_row, chosen_unit);
        for (row, keys) in keyboard().iter().enumerate() {
            let y = area.y + 12.0 * u + row as f32 * 50.0 * u;
            let mut start = 0;
            for (at, &(key, span)) in keys.iter().enumerate() {
                let x = left + start as f32 * unit + 3.0 * u;
                let place = Rect::new(x, y, span as f32 * unit - 6.0 * u, 44.0 * u);
                let chosen = row == chosen_row && at == chosen_at;
                canvas.rounded(place, 8.0 * u, if chosen { c.accent } else { c.raised });
                let label = match key {
                    Key::Char(ch) => ch.to_string(),
                    Key::Space => "Space".into(),
                    Key::Delete => "Delete".into(),
                    Key::Done => "Done".into(),
                };
                let fg = if chosen { c.on_accent } else { c.text };
                let centre = (place.x + place.w / 2.0, place.y + place.h / 2.0 + 7.0 * u);
                self.text.draw_centred(canvas, centre, &label, 19.0 * u, Face::Bold, fg);
                self.hits.push((place, Hit::Key(row, start)));
                start += span;
            }
        }
    }

    fn draw_bottom(&mut self, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
        let c = &self.theme.colours;
        canvas.fill(bar, c.panel);
        let baseline = bar.y + bar.h / 2.0 + 5.5 * u;
        let size = 14.0 * u;
        if self.said.as_ref().is_some_and(|(_, at)| at.elapsed() >= SAID) {
            self.said = None;
        }
        let mut x = 22.0 * u;
        let max_x = bar.w * 0.74;
        if let Some(playing) = &self.playing {
            let msg = format!("Playing {playing}");
            self.text.draw(canvas, (x, baseline), &msg, size, Face::Regular, c.text);
        } else if let Some((said, _)) = &self.said {
            let fitted = self.text.fit(said, size, Face::Regular, max_x);
            self.text.draw(canvas, (x, baseline), &fitted, size, Face::Bold, c.accent);
        } else if self.touch {
            self.text.draw(
                canvas,
                (x, baseline),
                "Tap a game to play  -  Drag to scroll",
                size,
                Face::Regular,
                c.dim,
            );
        } else {
            let hints: Vec<(&str, String)> = if self.quit_confirm.is_some() {
                vec![
                    (prompt::DPAD, "Choose".into()),
                    (prompt::A, "Confirm".into()),
                    (prompt::B, "Cancel".into()),
                ]
            } else if self.start_menu.is_some() {
                vec![(prompt::A, "Select".into()), (prompt::B, "Close Menu".into())]
            } else if self.info_overlay.is_some() {
                vec![(prompt::A, "Choose Action".into()), (prompt::B, "Back".into())]
            } else if self.versions.is_some() {
                vec![(prompt::A, "Play".into()), (prompt::B, "Back".into())]
            } else if self.edit_modal.is_some() {
                vec![
                    (prompt::KEY_TAB, "Next Field".into()),
                    (prompt::KEY_ENTER, "Save".into()),
                    (prompt::KEY_ESC, "Cancel".into()),
                ]
            } else if matches!(self.focus, FocusZone::TopBar(_)) {
                vec![
                    (prompt::DPAD, "Move".into()),
                    (prompt::A, "Select".into()),
                    (prompt::B, "Back to Games".into()),
                ]
            } else if matches!(self.focus, FocusZone::Details(_)) {
                vec![
                    (prompt::DPAD, "Choose Button".into()),
                    (prompt::A, "Activate".into()),
                    (prompt::B, "Back to List".into()),
                ]
            } else if self.library.games.is_empty() {
                vec![
                    (prompt::A, "Add ROM Folder".into()),
                    (prompt::DPAD, "Up: Toolbar".into()),
                    (prompt::START, "Menu".into()),
                    (prompt::B, "Exit".into()),
                ]
            } else {
                let mut h = vec![
                    (prompt::A, "Play".into()),
                    (prompt::SELECT, "Game Info".into()),
                    (prompt::X, "Actions".into()),
                    (prompt::Y, "Search".into()),
                    (prompt::LB, "Systems".into()),
                    (prompt::START, "Menu".into()),
                ];
                if !self.search.query.is_empty() {
                    h.push((prompt::B, "Clear".into()));
                } else {
                    h.push((prompt::B, "Exit".into()));
                }
                h
            };
            for (glyph, label) in hints {
                let gw = self.text.width(glyph, size * 1.15, Face::Prompts);
                let lw = self.text.width(&label, size, Face::Regular);
                if x + gw + lw + 20.0 * u > max_x {
                    break;
                }
                self.text.draw(
                    canvas,
                    (x, baseline + 1.0 * u),
                    glyph,
                    size * 1.15,
                    Face::Prompts,
                    c.accent,
                );
                x += gw + 6.0 * u;
                self.text.draw(canvas, (x, baseline), &label, size, Face::Regular, c.dim);
                x += lw + 18.0 * u;
            }
        }
        if self.library.is_working() {
            let (all, done) = self.library.working;
            let status = format!("Identifying {done} of {all}");
            let width = self.text.width(&status, size, Face::Regular);
            let at = (bar.w - width - 22.0 * u, baseline);
            self.text.draw(canvas, at, &status, size, Face::Regular, c.dim);
        } else {
            let mut rx = bar.w - 22.0 * u;
            let view_tag = self.layout.label();
            let width = self.text.width(view_tag, 13.0 * u, Face::Bold);
            rx -= width;
            self.text.draw(canvas, (rx, baseline), view_tag, 13.0 * u, Face::Bold, c.dim);

            // Chromium-style automatic core update status & green checkmark
            let core_badge: Option<(Option<&'static str>, String, Rgba)> = match &self.core_phase {
                crate::cores::UpdatePhase::Checking => {
                    Some((Some(ui::REFRESH), "Checking cores...".into(), c.accent))
                }
                crate::cores::UpdatePhase::Updating { current, done, total } => Some((
                    Some(ui::CLOUD_DOWN),
                    format!("Updating {current} ({}/{total})...", done + 1),
                    c.accent,
                )),
                crate::cores::UpdatePhase::UpToDate { count } if *count > 0 => {
                    Some((Some(ui::CHECK_CIRCLE), "Cores up to date".into(), Rgba::hex(0x34c759)))
                }
                crate::cores::UpdatePhase::NeedsAttention { issues, .. } => Some((
                    Some(ui::WARNING),
                    if *issues == 1 {
                        "1 core unavailable".into()
                    } else {
                        format!("{issues} cores unavailable")
                    },
                    Rgba::hex(0xd99b26),
                )),
                _ => None,
            };
            if let Some((icon, label, col)) = core_badge {
                let lw = self.text.width(&label, 12.5 * u, Face::Bold);
                let iw =
                    icon.map_or(0.0, |ic| self.text.width(ic, 14.0 * u, Face::Icons) + 5.0 * u);
                rx -= lw + iw + 18.0 * u;
                if rx > max_x * 0.85 {
                    let mut bx = rx;
                    if let Some(ic) = icon {
                        self.text.draw(canvas, (bx, baseline), ic, 14.0 * u, Face::Icons, col);
                        bx += iw;
                    }
                    self.text.draw(canvas, (bx, baseline), &label, 12.5 * u, Face::Bold, col);
                }
            }
            if self.pending_reports > 0 {
                let lbl = if self.pending_reports == 1 {
                    "1 pending report".into()
                } else {
                    format!("{} pending reports", self.pending_reports)
                };
                let lw = self.text.width(&lbl, 12.5 * u, Face::Bold);
                rx -= lw + 16.0 * u;
                if rx > max_x * 0.75 {
                    self.text.draw(canvas, (rx, baseline), &lbl, 12.5 * u, Face::Bold, c.accent);
                }
            }
        }
    }

    fn draw_empty(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = &self.theme.colours;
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

        // Primary CTA: Add ROM Folder + Secondary: Open Settings
        let add_w = 224.0 * u;
        let set_w = 156.0 * u;
        let gap = 14.0 * u;
        let total_w = add_w + gap + set_w;
        let bx = cx - total_w / 2.0;
        let add_btn = Rect::new(bx, y, add_w, 46.0 * u);
        canvas.rounded(add_btn, 11.0 * u, c.accent);
        let add_label = "Add ROM Folder";
        let iw = self.text.width(ui::PLUS, 17.0 * u, Face::Icons);
        let lw = self.text.width(add_label, 16.0 * u, Face::Bold);
        let ax = add_btn.x + (add_btn.w - (iw + 8.0 * u + lw)) / 2.0;
        let ay = add_btn.y + add_btn.h * 0.64;
        self.text.draw(canvas, (ax, ay), ui::PLUS, 17.0 * u, Face::Icons, c.on_accent);
        self.text.draw(
            canvas,
            (ax + iw + 8.0 * u, ay),
            add_label,
            16.0 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((add_btn, Hit::EmptyAddFolder));

        let set_btn = Rect::new(add_btn.x + add_btn.w + gap, y, set_w, 46.0 * u);
        canvas.rounded(set_btn, 11.0 * u, c.raised);
        let set_label = "Settings";
        let sw = self.text.width(ui::GEAR, 16.0 * u, Face::Icons);
        let slw = self.text.width(set_label, 15.0 * u, Face::Bold);
        let sx = set_btn.x + (set_btn.w - (sw + 7.0 * u + slw)) / 2.0;
        self.text.draw(canvas, (sx, ay), ui::GEAR, 16.0 * u, Face::Icons, c.text);
        self.text.draw(canvas, (sx + sw + 7.0 * u, ay), set_label, 15.0 * u, Face::Bold, c.text);
        self.hits.push((set_btn, Hit::Settings));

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
        let quota_tag = if self.provider == ProviderChoice::RegVault {
            let used = self.meta.as_ref().map_or(0, Meta::regvault_today);
            let limit = self.meta.as_ref().map_or(1000, Meta::regvault_limit);
            format!("REG-Vault {used}/{limit} today")
        } else {
            "IGDB".to_owned()
        };
        let mut items = Vec::new();
        if !self.library.games.is_empty() {
            items.push((
                ui::CLOUD_DOWN,
                format!("Scrape {sys_label} (Missing)"),
                quota_tag.clone(),
                StartAction::ScrapeCurrent,
            ));
            items.push((
                ui::SPARKLE,
                "Scrape Entire Library (Missing)".into(),
                quota_tag,
                StartAction::ScrapeAll,
            ));
        }
        items.push((
            ui::PLUS,
            "Add ROM Folder".into(),
            "ES-DE / No-Intro".into(),
            StartAction::AddRomFolder,
        ));
        items.push((ui::REFRESH, "Rescan ROM Folders".into(), String::new(), StartAction::Rescan));
        items.push((
            self.layout.icon(),
            "Switch View".into(),
            self.layout.label().to_owned(),
            StartAction::SwitchView,
        ));
        items.push((ui::SEARCH, "Search Library".into(), String::new(), StartAction::Search));
        items.push((
            ui::GEAR,
            "Settings".into(),
            if self.provider == ProviderChoice::RegVault {
                "Link IGDB / Controllers".into()
            } else {
                "Controllers / Library".into()
            },
            StartAction::Settings,
        ));
        items.push((
            if self.is_fullscreen { ui::EXIT_FULLSCREEN } else { ui::FULLSCREEN },
            if self.is_fullscreen { "Exit Fullscreen".into() } else { "Enter Fullscreen".into() },
            "F11".into(),
            StartAction::Fullscreen,
        ));
        items.push((ui::CLOSE, "Quit emuforge".into(), String::new(), StartAction::Quit));
        items
    }

    fn run_start_action(&mut self, action: StartAction) -> Flow {
        match action {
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
                self.set_layout(self.layout.step(1));
            }
            StartAction::Search => {
                self.start_menu = None;
                self.open_search(true);
            }
            StartAction::Settings => {
                self.start_menu = None;
                self.wants_settings = true;
            }
            StartAction::Fullscreen => {
                self.start_menu = None;
                self.wants_fullscreen = true;
            }
            StartAction::Quit => {
                self.start_menu = None;
                self.quit_confirm = Some(false);
            }
        }
        self.changed = true;
        Flow::Stay
    }

    fn draw_quit_confirm(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32, yes: bool) {
        let c = &self.theme.colours;
        canvas.fill(area, c.shade);
        self.hits.push((area, Hit::QuitOutside));
        let w = (460.0 * u).min(area.w - 32.0 * u);
        let h = 186.0 * u;
        let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
        canvas.rounded(panel, 16.0 * u, c.panel);
        canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);
        self.hits.push((panel, Hit::QuitPanel));

        let pad = 22.0 * u;
        let q = self.text.fit("Exit emuforge?", 19.0 * u, Face::Bold, w - pad * 2.0);
        self.text.draw(
            canvas,
            (panel.x + pad, panel.y + 42.0 * u),
            &q,
            19.0 * u,
            Face::Bold,
            c.text,
        );
        let d = self.text.fit(
            "Close the application and return to your desktop.",
            14.5 * u,
            Face::Regular,
            w - pad * 2.0,
        );
        self.text.draw(
            canvas,
            (panel.x + pad, panel.y + 74.0 * u),
            &d,
            14.5 * u,
            Face::Regular,
            c.dim,
        );

        let bw = (w - pad * 2.0 - 12.0 * u) / 2.0;
        let by = panel.y + h - 54.0 * u;
        for (i, (label, is_exit, bg)) in [
            ("Cancel", false, if !yes { c.accent } else { c.raised }),
            ("Exit emuforge", true, if yes { c.danger } else { c.raised }),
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

    fn draw_start_menu(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = &self.theme.colours;
        let items = self.start_menu_items();
        let chosen = self.start_menu.unwrap_or(0).min(items.len().saturating_sub(1));
        canvas.fill(area, c.shade);
        self.hits.push((area, Hit::StartOutside));
        let row_h = 44.0 * u;
        let w = (area.w * 0.48).clamp(420.0 * u, 540.0 * u).min(area.w - 32.0 * u);
        let quota_h = if self.provider == ProviderChoice::RegVault { 34.0 * u } else { 0.0 };
        let h = 76.0 * u + quota_h + items.len() as f32 * row_h + 18.0 * u;
        let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
        canvas.rounded(panel, 16.0 * u, c.panel);
        canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);

        self.text.draw(
            canvas,
            (panel.x + 22.0 * u, panel.y + 36.0 * u),
            "Main Menu",
            22.0 * u,
            Face::Bold,
            c.text,
        );
        let mut y = panel.y + 58.0 * u;
        if self.provider == ProviderChoice::RegVault {
            let used = self.meta.as_ref().map_or(0, Meta::regvault_today);
            let limit = self.meta.as_ref().map_or(1000, Meta::regvault_limit);
            let note = format!(
                "Default metadata: REG-Vault ({used}/{limit} calls today) - link IGDB in Settings for higher limits"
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
                Rgba::hex(0xd99b26),
            );
            y += quota_h;
        }
        for (i, (icon, label, badge, _)) in items.iter().enumerate() {
            let r = Rect::new(panel.x + 14.0 * u, y, w - 28.0 * u, row_h - 4.0 * u);
            if i == chosen {
                canvas.rounded(r, 9.0 * u, c.raised);
                canvas.rounded(
                    Rect::new(r.x, r.y + 7.0 * u, 4.0 * u, r.h - 14.0 * u),
                    2.0 * u,
                    c.accent,
                );
            }
            let by = r.y + r.h * 0.65;
            let ic_col = if i == chosen { c.accent } else { c.dim };
            let iw =
                self.text.draw(canvas, (r.x + 16.0 * u, by), icon, 16.0 * u, Face::Icons, ic_col);
            self.text.draw(
                canvas,
                (r.x + 16.0 * u + iw + 12.0 * u, by),
                label,
                15.5 * u,
                if i == chosen { Face::Bold } else { Face::Regular },
                c.text,
            );
            if !badge.is_empty() {
                let bw = self.text.width(badge, 12.5 * u, Face::Regular);
                self.text.draw(
                    canvas,
                    (r.x + r.w - bw - 14.0 * u, by),
                    badge,
                    12.5 * u,
                    Face::Regular,
                    c.dim,
                );
            }
            self.hits.push((r, Hit::StartItem(i)));
            y += row_h;
        }
    }

    fn info_overlay_buttons(&self) -> Vec<(&'static str, &'static str, InfoBtn)> {
        let has_versions = self
            .chosen_group()
            .is_some_and(|g| g.versions.len() > 1 || SYSTEMS[g.system].cores.len() > 1);
        let mut btns = vec![
            (ui::PLAY, "Play", InfoBtn::Play),
            (ui::CLOUD_DOWN, "Scrape", InfoBtn::Scrape),
            (ui::SEARCH, "Re-search", InfoBtn::Research),
            (ui::EDIT, "Edit", InfoBtn::Edit),
        ];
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
            InfoBtn::Scrape => self.scrape_chosen(),
            InfoBtn::Research => self.open_research_modal(),
            InfoBtn::Edit => self.open_edit_modal(),
            InfoBtn::Versions => self.open_versions(),
            InfoBtn::Close => {}
        }
        Flow::Stay
    }

    fn draw_info_overlay(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = &self.theme.colours;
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
        let art_w = (w * 0.34).min(240.0 * u);
        let art_h = h - pad * 2.0 - 58.0 * u;
        let art = Rect::new(panel.x + pad, panel.y + pad, art_w, art_h);
        self.draw_card(canvas, art, &game, u, true);

        let ix = art.x + art.w + 22.0 * u;
        let iw = panel.x + panel.w - pad - ix;
        let sys = &SYSTEMS[game.system];
        let pill_w = self.text.width(sys.name, 13.0 * u, Face::Bold) + 20.0 * u;
        let pill = Rect::new(ix, panel.y + pad, pill_w, 24.0 * u);
        canvas.rounded(pill, 7.0 * u, c.system(game.system));
        self.text.draw_centred(
            canvas,
            (pill.x + pill.w / 2.0, pill.y + 16.5 * u),
            sys.name,
            13.0 * u,
            Face::Bold,
            Rgba::hex(0xffffff),
        );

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
                (iw, panel.y + panel.h - 140.0 * u),
                facts,
                self.theme,
                u,
            );
            if end > y {
                y = end + 12.0 * u;
            }
            for (k, v) in cards::lines(facts, false) {
                if y > panel.y + panel.h - 76.0 * u {
                    break;
                }
                self.text.draw(canvas, (ix, y), k, 13.5 * u, Face::Bold, c.dim);
                let vf = self.text.fit(&v, 13.5 * u, Face::Regular, iw - 105.0 * u);
                self.text.draw(canvas, (ix + 105.0 * u, y), &vf, 13.5 * u, Face::Regular, c.text);
                y += 21.0 * u;
            }
        }
        let file = game.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if y <= panel.y + panel.h - 76.0 * u {
            self.text.draw(canvas, (ix, y), "File", 13.5 * u, Face::Bold, c.dim);
            let ff = self.text.fit(
                &format!("{file} ({})", bytes(game.size)),
                13.5 * u,
                Face::Regular,
                iw - 105.0 * u,
            );
            self.text.draw(canvas, (ix + 105.0 * u, y), &ff, 13.5 * u, Face::Regular, c.text);
        }

        // Bottom controller-navigable action bar
        let btns = self.info_overlay_buttons();
        let chosen = self.info_overlay.unwrap_or(0).min(btns.len().saturating_sub(1));
        let by = panel.y + panel.h - pad - 38.0 * u;
        let mut bx = panel.x + pad;
        for (i, (icon, label, _)) in btns.iter().enumerate() {
            let icw = self.text.width(icon, 15.0 * u, Face::Icons);
            let lbw = self.text.width(label, 14.0 * u, Face::Bold);
            let bw = icw + lbw + 26.0 * u;
            let r = Rect::new(bx, by, bw, 38.0 * u);
            let active = i == chosen;
            canvas.rounded(r, 9.0 * u, if active { c.accent } else { c.raised });
            let fg = if active { c.on_accent } else { c.text };
            let ty = r.y + r.h * 0.65;
            self.text.draw(canvas, (r.x + 11.0 * u, ty), icon, 15.0 * u, Face::Icons, fg);
            self.text.draw(
                canvas,
                (r.x + 11.0 * u + icw + 6.0 * u, ty),
                label,
                14.0 * u,
                Face::Bold,
                fg,
            );
            self.hits.push((r, Hit::InfoAction(i)));
            bx += bw + 10.0 * u;
        }
    }

    fn under(&self, group: &Group) -> String {
        let mut under = SYSTEMS[group.system].label.to_owned();
        let game = self.entry(group.chosen());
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
        under
    }

    /// Loads ONLY locally cached SQLite metadata and local picture files for visible games
    /// (zero automatic online API calls).
    fn want_seen(&mut self) {
        let Some(meta) = &self.meta else { return };
        let shown = self.visible();
        let (rows, columns) = (self.seen.0, self.seen.1.max(1));
        let first = self.top.floor() as usize * columns;
        let mut seen: Vec<usize> = shown.get(self.chosen).copied().into_iter().collect();
        seen.extend(shown.iter().skip(first).take((rows + 1 + rows / 2) * columns));
        let mut games = Vec::new();
        for at in seen {
            let group = &self.groups[at];
            let Some(chosen) = meta::Version::of(&self.library.games[group.chosen()]) else {
                continue;
            };
            if meta.was_asked(&(chosen.system, chosen.identity.id.clone())) {
                continue;
            }
            let mut versions = vec![chosen];
            for &v in group.versions.iter().skip(1) {
                if let Some(ver) = meta::Version::of(&self.library.games[v]) {
                    versions.push(ver);
                }
            }
            games.push(meta::Game { versions });
        }
        if let Some(meta) = &mut self.meta {
            meta.want(games);
            meta.drawn();
        }
    }

    fn draw_list(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = &self.theme.colours;
        let shown = self.visible();
        let list = Rect::new(area.x + 16.0 * u, area.y + 6.0 * u, area.w * 0.41, area.h - 12.0 * u);
        let row_h = 56.0 * u;
        let rows = ((list.h / row_h).floor() as usize).max(1);
        self.seen = (rows, 1);
        self.top = self.top.clamp(0.0, shown.len().saturating_sub(rows) as f32);
        canvas.clip(list);
        let first = self.top.floor() as usize;
        let offset = (self.top - first as f32) * row_h;
        for (line, &at) in shown.iter().enumerate().skip(first).take(rows + 1) {
            let y = list.y + (line - first) as f32 * row_h - offset;
            let row = Rect::new(list.x, y, list.w, row_h - 4.0 * u);
            let group = self.groups[at].clone();
            if line == self.chosen {
                canvas.rounded(row, 10.0 * u, c.raised);
                let bar = Rect::new(row.x, row.y + 9.0 * u, 4.0 * u, row.h - 18.0 * u);
                canvas.rounded(bar, 2.0 * u, c.system(group.system));
            }
            let entry = self.entry(group.chosen()).clone();
            let name = self.display_name(&entry);
            let name = self.text.fit(&name, 19.0 * u, Face::Regular, row.w - 36.0 * u);
            self.text.draw(
                canvas,
                (row.x + 18.0 * u, row.y + 24.0 * u),
                &name,
                19.0 * u,
                Face::Regular,
                c.text,
            );
            let under = self.under(&group);
            let under = self.text.fit(&under, 13.5 * u, Face::Regular, row.w - 36.0 * u);
            self.text.draw(
                canvas,
                (row.x + 18.0 * u, row.y + 43.0 * u),
                &under,
                13.5 * u,
                Face::Regular,
                c.dim,
            );
            self.hits.push((row, Hit::Game(line)));
        }
        canvas.unclip();
        let panel =
            Rect::new(list.x + list.w + 16.0 * u, list.y, area.w - list.w - 48.0 * u, list.h);
        self.draw_details(canvas, panel, u);
    }

    fn facts_of(&mut self, game: &Entry) -> (Option<meta::Facts>, Option<std::sync::Arc<Image>>) {
        let (Some(meta), Some(identity)) = (self.meta.as_mut(), game.identity.as_ref()) else {
            return (None, None);
        };
        let picture = meta.picture(game.system, &identity.id);
        (meta.facts(game.system, &identity.id).cloned(), picture)
    }

    fn draw_card(&mut self, canvas: &mut Canvas<'_>, card: Rect, game: &Entry, u: f32, big: bool) {
        let theme = self.theme;
        let c = &theme.colours;
        let cards = theme.cards;
        let display = self.display_name(game);
        let (facts, picture) = self.facts_of(game);
        let stage = facts.and_then(|f| f.stage).map(|(stage, _)| stage);
        if let Some(image) = picture {
            let mut area = card;
            if !big {
                let kind = cards.tile_name;
                area.h -= kind.size * u * 1.9;
                let name = self.text.fit(&display, kind.size * u, kind.face, card.w - 8.0 * u);
                let at = (card.x + card.w / 2.0, card.y + card.h - kind.size * u * 0.45);
                self.text.draw_centred(canvas, at, &name, kind.size * u, kind.face, c.text);
            }
            cards::picture(canvas, area, &image, theme, u);
            if let Some(stage) = stage {
                cards::stage(canvas, &mut self.text, area, stage, theme, u);
            }
            return;
        }
        let colour = c.system(game.system);
        canvas.rounded(card, cards.radius * u, colour.alpha(cards.tint));
        let band = cards.band * u;
        canvas.rounded(Rect::new(card.x, card.y, card.w, band), band / 2.0, colour);
        let kind = if big { cards.big_name } else { cards.name };
        let size = kind.size * u;
        let most = if big { 3 } else { 4 };
        let lines = self.text.wrap(&display, size, kind.face, card.w - 24.0 * u, most);
        let line_h = size * 1.25;
        let mut y = card.y + card.h / 2.0 - line_h * lines.len() as f32 / 2.0 + size * 0.9;
        for line in lines {
            self.text.draw_centred(
                canvas,
                (card.x + card.w / 2.0, y),
                &line,
                size,
                kind.face,
                c.text,
            );
            y += line_h;
        }
        let icon = if big { cards.icon.1 * u } else { cards.icon.0 * u };
        let place = Rect::new(
            card.x + card.w / 2.0 - icon / 2.0,
            card.y + card.h - icon - 8.0 * u,
            icon,
            icon,
        );
        if let Some(image) = &self.logos.systems[game.system] {
            canvas.image(place, image, 1.0);
        }
        if let Some(stage) = stage {
            let label = if big { card } else { Rect::new(card.x, card.y, card.w, card.h - icon) };
            cards::stage(canvas, &mut self.text, label, stage, theme, u);
        }
    }

    fn draw_details(&mut self, canvas: &mut Canvas<'_>, panel: Rect, u: f32) {
        let theme = self.theme;
        let c = &theme.colours;
        let details = theme.details;
        canvas.rounded(panel, theme.sizes.panel_radius * u, c.panel);
        let Some(group) = self.chosen_group().cloned() else { return };
        let game = self.entry(group.chosen()).clone();
        let display = self.display_name(&game);
        let inner = panel.inset(18.0 * u);
        let card_h = (inner.h * 0.36).min(inner.w * 0.5);
        let card = Rect::new(inner.x, inner.y, inner.w, card_h);
        self.draw_card(canvas, card, &game, u, true);
        let (facts, _) = self.facts_of(&game);
        let mut y = card.y + card.h + 32.0 * u;
        let name_size = 24.0 * u;
        for line in self.text.wrap(&display, name_size, Face::Bold, inner.w, 2) {
            self.text.draw(canvas, (inner.x, y), &line, name_size, Face::Bold, c.text);
            y += name_size * 1.18;
        }

        // Action row: Play, Scrape, Re-search, Edit
        let btn_y = y - 10.0 * u;
        let btn_h = 32.0 * u;
        let mut bx = inner.x;
        let actions = [
            (ui::PLAY, "Play", Hit::DetailPlay, true),
            (ui::CLOUD_DOWN, "Scrape", Hit::DetailScrape, false),
            (ui::SEARCH, "Re-search", Hit::DetailResearch, false),
            (ui::EDIT, "Edit", Hit::DetailEdit, false),
        ];
        for (btn_idx, (icon, label, hit, primary)) in actions.into_iter().enumerate() {
            let iw = self.text.width(icon, 14.0 * u, Face::Icons);
            let lw = self.text.width(label, 13.5 * u, Face::Bold);
            let bw = iw + lw + 24.0 * u;
            if bx + bw > inner.x + inner.w + 1.0 {
                break;
            }
            let r = Rect::new(bx, btn_y, bw, btn_h);
            let focused = self.focus == FocusZone::Details(btn_idx);
            canvas.rounded(r, 8.0 * u, if primary || focused { c.accent } else { c.raised });
            if focused {
                canvas.outline(r, 8.0 * u, 2.0 * u, Rgba::hex(0xffffff));
            }
            let fg = if primary || focused { c.on_accent } else { c.text };
            let by = r.y + r.h / 2.0 + 4.5 * u;
            self.text.draw(canvas, (r.x + 10.0 * u, by), icon, 14.0 * u, Face::Icons, fg);
            self.text.draw(
                canvas,
                (r.x + 10.0 * u + iw + 6.0 * u, by),
                label,
                13.5 * u,
                Face::Bold,
                fg,
            );
            self.hits.push((r, hit));
            bx += bw + 8.0 * u;
        }
        y = btn_y + btn_h + 22.0 * u;

        if let Some(facts) = &facts {
            let bottom = y + (inner.y + inner.h - y) * 0.48;
            let end = cards::description(
                canvas,
                &mut self.text,
                (inner.x, y),
                (inner.w, bottom),
                facts,
                theme,
                u,
            );
            if end > y {
                y = end + 10.0 * u;
            }
        }
        let system = &SYSTEMS[game.system];
        let mut lines: Vec<(&str, String)> =
            vec![("System", format!("{}, in {}", system.name, system.desktop.id))];
        let publisher = game.title.filter(|t| !t.publisher.is_empty()).map(|t| t.publisher);
        if let Some(publisher) = publisher {
            lines.push(("Publisher", publisher.to_owned()));
        }
        if let Some(facts) = &facts {
            lines.extend(cards::lines(facts, publisher.is_some()));
        }
        if group.versions.len() > 1 {
            lines.push(("Versions", format!("{} (click or X to switch)", group.versions.len())));
        }
        if system.cores.len() > 1 {
            let player = crate::games::player_for(game.system, &game.path);
            let note = player.note().map(|n| format!(" ({n})")).unwrap_or_default();
            lines.push(("Core", format!("{}{note}", player.name())));
        }
        let tags = game.tags();
        if !tags.is_empty() {
            lines.push(("Release", tags));
        }
        if game.plays > 0 {
            let when = game.played.map(ago).unwrap_or_default();
            let times =
                if game.plays == 1 { "once".to_owned() } else { format!("{} times", game.plays) };
            lines.push(("Played", format!("{times}, {when}")));
        }
        let file = game.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        lines.push(("File", format!("{file}  ({})", bytes(game.size))));
        let label_w = details.label_width * u;
        let (size, face) = (details.fact.size * u, details.fact.face);
        for (label, value) in lines {
            if y > inner.y + inner.h {
                break;
            }
            self.text.draw(canvas, (inner.x, y), label, size, face, c.dim);
            let value = self.text.fit(&value, size, face, inner.w - label_w);
            let at = (inner.x + label_w, y);
            let width = self.text.draw(canvas, at, &value, size, face, c.text);
            if label == "Versions" {
                let place = Rect::new(inner.x, y - 20.0 * u, label_w + width, 28.0 * u);
                self.hits.push((place, Hit::Versions));
            }
            y += details.line * u;
        }
    }

    fn draw_tiles(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let theme = self.theme;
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
            canvas.rounded(tile, 12.0 * u, c.panel);
            self.draw_card(canvas, tile.inset(6.0 * u), &game, u, false);
            if group.versions.len() > 1 {
                let badge = format!("{}", group.versions.len());
                let w = self.text.width(&badge, 13.0 * u, Face::Bold) + 14.0 * u;
                let place =
                    Rect::new(tile.x + tile.w - w - 12.0 * u, tile.y + 16.0 * u, w, 22.0 * u);
                canvas.rounded(place, 11.0 * u, c.high);
                self.text.draw(
                    canvas,
                    (place.x + 7.0 * u, place.y + 16.0 * u),
                    &badge,
                    13.0 * u,
                    Face::Bold,
                    c.text,
                );
            }
            if at == self.chosen {
                canvas.outline(tile, 12.0 * u, 3.0 * u, c.system(game.system));
            }
            self.hits.push((tile, Hit::Game(at)));
        }
        canvas.unclip();
    }

    /// Showcase preset: hero banner for the focused game on top + horizontal cover carousel below.
    fn draw_showcase(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let theme = self.theme;
        let c = &theme.colours;
        let shown = self.visible();
        let inner = area.inset(16.0 * u);
        let strip_h = (inner.h * 0.38).clamp(150.0 * u, 230.0 * u);
        let hero = Rect::new(inner.x, inner.y, inner.w, inner.h - strip_h - 14.0 * u);
        let strip = Rect::new(inner.x, hero.y + hero.h + 14.0 * u, inner.w, strip_h);

        // Hero card
        canvas.rounded(hero, 16.0 * u, c.panel);
        if let Some(group) = self.chosen_group().cloned() {
            let game = self.entry(group.chosen()).clone();
            let display = self.display_name(&game);
            let pad = 20.0 * u;
            let art_h = hero.h - pad * 2.0;
            let art_w = (art_h * 0.85).min(hero.w * 0.36);
            let art_rect = Rect::new(hero.x + pad, hero.y + pad, art_w, art_h);
            self.draw_card(canvas, art_rect, &game, u, true);

            let info_x = art_rect.x + art_rect.w + 24.0 * u;
            let info_w = (hero.x + hero.w - pad - info_x).max(160.0 * u);
            let (facts, _) = self.facts_of(&game);
            let sys_col = c.system(game.system);
            let pill_txt = SYSTEMS[game.system].name;
            let pw = self.text.width(pill_txt, 13.0 * u, Face::Bold) + 20.0 * u;
            let pill = Rect::new(info_x, hero.y + pad, pw, 24.0 * u);
            canvas.rounded(pill, 7.0 * u, sys_col);
            self.text.draw_centred(
                canvas,
                (pill.x + pill.w / 2.0, pill.y + 16.5 * u),
                pill_txt,
                13.0 * u,
                Face::Bold,
                Rgba::hex(0xffffff),
            );

            let mut y = pill.y + pill.h + 34.0 * u;
            for line in self.text.wrap(&display, 28.0 * u, Face::Bold, info_w, 2) {
                self.text.draw(canvas, (info_x, y), &line, 28.0 * u, Face::Bold, c.text);
                y += 33.0 * u;
            }
            if let Some(facts) = &facts {
                let mut meta_bits = Vec::new();
                if let Some(yr) = &facts.year {
                    meta_bits.push(yr.value.to_string());
                }
                if let Some(dev) = &facts.developer {
                    meta_bits.push(dev.value.clone());
                }
                if let Some(genres) = &facts.genres {
                    meta_bits.push(genres.value.join(", "));
                }
                if !meta_bits.is_empty() {
                    let line =
                        self.text.fit(&meta_bits.join("  ·  "), 15.0 * u, Face::Regular, info_w);
                    self.text.draw(canvas, (info_x, y), &line, 15.0 * u, Face::Regular, c.dim);
                    y += 24.0 * u;
                }
                let end = cards::description(
                    canvas,
                    &mut self.text,
                    (info_x, y),
                    (info_w, hero.y + hero.h - 62.0 * u),
                    facts,
                    theme,
                    u,
                );
                let _ = end;
            }

            // Action bar at bottom of hero
            let by = hero.y + hero.h - pad - 34.0 * u;
            let mut bx = info_x;
            for (btn_idx, (icon, label, hit, primary)) in [
                (ui::PLAY, "Play Now", Hit::DetailPlay, true),
                (ui::CLOUD_DOWN, "Scrape", Hit::DetailScrape, false),
                (ui::SEARCH, "Re-search", Hit::DetailResearch, false),
                (ui::EDIT, "Edit", Hit::DetailEdit, false),
            ]
            .into_iter()
            .enumerate()
            {
                let iw = self.text.width(icon, 15.0 * u, Face::Icons);
                let lw = self.text.width(label, 14.0 * u, Face::Bold);
                let bw = iw + lw + 26.0 * u;
                let r = Rect::new(bx, by, bw, 34.0 * u);
                let focused = self.focus == FocusZone::Details(btn_idx);
                canvas.rounded(r, 9.0 * u, if primary || focused { c.accent } else { c.raised });
                if focused {
                    canvas.outline(r, 9.0 * u, 2.0 * u, Rgba::hex(0xffffff));
                }
                let fg = if primary || focused { c.on_accent } else { c.text };
                let ty = r.y + r.h / 2.0 + 4.8 * u;
                self.text.draw(canvas, (r.x + 11.0 * u, ty), icon, 15.0 * u, Face::Icons, fg);
                self.text.draw(
                    canvas,
                    (r.x + 11.0 * u + iw + 6.0 * u, ty),
                    label,
                    14.0 * u,
                    Face::Bold,
                    fg,
                );
                self.hits.push((r, hit));
                bx += bw + 10.0 * u;
            }
        }

        // Bottom horizontal carousel strip
        let gap = 12.0 * u;
        let card_h = strip.h;
        let card_w = (card_h * 0.78).max(115.0 * u);
        let cols = (((strip.w + gap) / (card_w + gap)).floor() as usize).max(1);
        self.seen = (1, cols);
        self.top = self.top.clamp(0.0, shown.len().saturating_sub(cols) as f32);
        canvas.clip(strip);
        let first = self.top.floor() as usize;
        let offset = (self.top - first as f32) * (card_w + gap);
        for (at, &group_at) in shown.iter().enumerate().skip(first).take(cols + 2) {
            let x = strip.x + (at - first) as f32 * (card_w + gap) - offset;
            let rect = Rect::new(x, strip.y, card_w, card_h);
            let group = self.groups[group_at].clone();
            let game = self.entry(group.chosen()).clone();
            canvas.rounded(rect, 11.0 * u, c.panel);
            self.draw_card(canvas, rect.inset(5.0 * u), &game, u, false);
            if at == self.chosen {
                canvas.outline(rect, 11.0 * u, 3.0 * u, c.system(game.system));
            }
            self.hits.push((rect, Hit::Game(at)));
        }
        canvas.unclip();
    }

    /// Compact desktop table preset: Title, System, Year, Publisher, Stage, Size.
    fn draw_compact(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = &self.theme.colours;
        let shown = self.visible();
        let inner = area.inset(16.0 * u);
        canvas.rounded(inner, 12.0 * u, c.panel);
        let header_h = 36.0 * u;
        let row_h = 36.0 * u;
        let cols = [
            ("Title", 0.36_f32),
            ("System", 0.14),
            ("Year", 0.08),
            ("Developer / Publisher", 0.22),
            ("Status", 0.11),
            ("Size", 0.09),
        ];
        let mut cx = inner.x + 14.0 * u;
        let usable_w = inner.w - 28.0 * u;
        for (name, share) in cols {
            self.text.draw(canvas, (cx, inner.y + 24.0 * u), name, 13.0 * u, Face::Bold, c.dim);
            cx += usable_w * share;
        }
        canvas.fill(
            Rect::new(inner.x + 8.0 * u, inner.y + header_h, inner.w - 16.0 * u, 1.0),
            c.high,
        );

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
                canvas.rounded(row, 8.0 * u, c.raised);
                canvas.rounded(
                    Rect::new(row.x, row.y + 6.0 * u, 4.0 * u, row.h - 12.0 * u),
                    2.0 * u,
                    c.system(game.system),
                );
            } else if line % 2 == 1 {
                canvas.rounded(row, 6.0 * u, c.background.alpha(90));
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
            let stage = facts
                .as_ref()
                .and_then(|f| f.stage.as_ref())
                .map(|(s, _)| s.words().to_owned())
                .unwrap_or_else(|| "-".into());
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
                let fitted = self.text.fit(
                    val,
                    14.0 * u,
                    if idx == 0 { Face::Bold } else { Face::Regular },
                    col_w,
                );
                let ink = if idx == 0 { c.text } else { c.dim };
                self.text.draw(
                    canvas,
                    (tx, by),
                    &fitted,
                    14.0 * u,
                    if idx == 0 { Face::Bold } else { Face::Regular },
                    ink,
                );
                tx += usable_w * *share;
            }
            self.hits.push((row, Hit::Game(line)));
        }
        canvas.unclip();
    }

    fn draw_versions(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let c = &self.theme.colours;
        let Some(group) = self.chosen_group().cloned() else { return };
        let chosen = self.versions.unwrap_or(0);
        canvas.fill(area, c.shade);
        self.hits.push((area, Hit::Outside));
        let row_h = 58.0 * u;
        let room = ((area.h - 140.0 * u) / row_h).floor().max(1.0) as usize;
        let shown = group.versions.len().min(room);
        let first = chosen.saturating_sub(shown - 1);
        let w = (area.w * 0.6).max(480.0 * u).min(area.w - 32.0 * u);
        let h = 84.0 * u + shown as f32 * row_h;
        let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
        canvas.rounded(panel, 16.0 * u, c.panel);
        canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);
        let name = self.entry(group.chosen()).name();
        let title = format!("Versions of {name}");
        let title = self.text.fit(&title, 22.0 * u, Face::Bold, w - 40.0 * u);
        self.text.draw(
            canvas,
            (panel.x + 20.0 * u, panel.y + 42.0 * u),
            &title,
            22.0 * u,
            Face::Bold,
            c.text,
        );
        for (line, &at) in group.versions.iter().enumerate().skip(first).take(shown) {
            let y = panel.y + 64.0 * u + (line - first) as f32 * row_h;
            let row = Rect::new(panel.x + 12.0 * u, y, w - 24.0 * u, row_h - 4.0 * u);
            if line == chosen {
                canvas.rounded(row, 10.0 * u, c.high);
            }
            let game = self.entry(at).clone();
            let tags = game.tags();
            let mut label = if tags.is_empty() { game.name() } else { tags };
            if line == 0 {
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
            let mut under = format!("{file}  ({})", bytes(game.size));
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
    }

    fn press_versions(&mut self, button: Button, chosen: usize) -> Flow {
        let count = self.chosen_group().map_or(0, |g| g.versions.len());
        match button {
            Button::Up | Button::L1 | Button::L2 if count > 0 => {
                self.versions = Some((chosen + count - 1) % count);
            }
            Button::Down | Button::R1 | Button::R2 if count > 0 => {
                self.versions = Some((chosen + 1) % count);
            }
            Button::South | Button::Start => return self.play_version(Some(chosen)),
            Button::Left if SYSTEMS[self.tab_system_of_chosen()].cores.len() > 1 => {
                self.next_core(chosen, -1);
            }
            Button::Right if SYSTEMS[self.tab_system_of_chosen()].cores.len() > 1 => {
                self.next_core(chosen, 1);
            }
            Button::Select if SYSTEMS[self.tab_system_of_chosen()].cores.len() > 1 => {
                self.core_for_system(chosen);
            }
            _ => self.versions = None,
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

fn ago(then: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    match (now - then).max(0) / 86_400 {
        0 => "today".into(),
        1 => "yesterday".into(),
        days => format!("{days} days ago"),
    }
}

fn bytes(size: u64) -> String {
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
        self.library.set_waker(waker);
        self.library.start();
        self.changed = true;
    }

    fn changed(&self) -> bool {
        self.changed || self.said.as_ref().is_some_and(|(_, at)| at.elapsed() >= SAID)
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32)) {
        let mut canvas = Canvas::new(rgba, size);
        self.draw_all(&mut canvas);
        self.changed = false;
        self.want_seen();
    }

    fn press(&mut self, button: Button) -> Flow {
        if self.playing.is_some() {
            return Flow::Stay;
        }
        self.touch = false;

        // 0. Exit application confirmation nag
        if let Some(yes) = self.quit_confirm {
            match button {
                Button::Left | Button::Right | Button::Up | Button::Down => {
                    self.quit_confirm = Some(!yes);
                }
                Button::South => {
                    self.quit_confirm = None;
                    if yes {
                        return Flow::Leave;
                    }
                }
                Button::East | Button::Start => {
                    self.quit_confirm = None;
                }
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }

        // 1. Edit Metadata modal
        if let Some(modal) = &mut self.edit_modal {
            match button {
                Button::Up => {
                    modal.field = (modal.field + EDIT_FIELDS.len() - 1) % EDIT_FIELDS.len();
                }
                Button::Down | Button::Select => {
                    modal.field = (modal.field + 1) % EDIT_FIELDS.len();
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
                    modal.provider = match modal.provider {
                        ProviderChoice::RegVault => ProviderChoice::Igdb,
                        ProviderChoice::Igdb => ProviderChoice::RegVault,
                    };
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
        // Top-right toolbar controller focus: 0=Search, 1=Layout, 2=Settings, 3=Fullscreen.
        if let FocusZone::TopBar(idx) = self.focus {
            let tabs = self.systems().len() + 1;
            match button {
                Button::Left => self.focus = FocusZone::TopBar((idx + 3) % 4),
                Button::Right => self.focus = FocusZone::TopBar((idx + 1) % 4),
                Button::Down | Button::East => self.focus = FocusZone::Games,
                Button::L1 => self.change_tab((self.tab + tabs - 1) % tabs),
                Button::R1 => self.change_tab((self.tab + 1) % tabs),
                Button::South => {
                    self.focus = FocusZone::Games;
                    match idx {
                        0 => self.open_search(true),
                        1 => self.set_layout(self.layout.step(1)),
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

        // Game Info / Details action buttons focus: 0=Play, 1=Scrape, 2=Re-search, 3=Edit.
        if let FocusZone::Details(idx) = self.focus {
            let tabs = self.systems().len() + 1;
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
                    if self.layout == Layout::Showcase {
                        self.focus = FocusZone::Games;
                    } else {
                        self.move_by(-1);
                    }
                }
                Button::Down => {
                    if self.layout == Layout::List {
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
                    match idx {
                        0 => return self.play_version(None),
                        1 => self.scrape_chosen(),
                        2 => self.open_research_modal(),
                        3 => self.open_edit_modal(),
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

        if self.library.games.is_empty() {
            match button {
                Button::Up => self.focus = FocusZone::TopBar(2),
                Button::South => self.wants_add_rom_folder = true,
                Button::Start => self.start_menu = Some(0),
                Button::East => self.quit_confirm = Some(false),
                _ => {}
            }
            self.changed = true;
            return Flow::Stay;
        }
        let (rows, columns) = self.seen;
        let (across, down) = match self.layout {
            Layout::List | Layout::Compact => (0, 1),
            Layout::Tiles => (1, columns as isize),
            Layout::Showcase => (1, 1),
        };
        let tabs = self.systems().len() + 1;
        let at_top_row = match self.layout {
            Layout::Tiles => self.chosen < columns.max(1),
            Layout::List | Layout::Compact | Layout::Showcase => self.chosen == 0,
        };
        match button {
            Button::Up if at_top_row => self.focus = FocusZone::TopBar(0),
            Button::Up => self.move_by(-down),
            Button::Down if self.layout == Layout::Showcase && self.chosen_group().is_some() => {
                self.focus = FocusZone::Details(0);
            }
            Button::Down => self.move_by(down),
            Button::Right if self.layout == Layout::List && self.chosen_group().is_some() => {
                self.focus = FocusZone::Details(0);
            }
            Button::Left if across > 0 => self.move_by(-across),
            Button::Right if across > 0 => self.move_by(across),
            Button::Left | Button::L2 => self.move_by(-(rows as isize * down)),
            Button::Right | Button::R2 => self.move_by(rows as isize * down),
            Button::L1 => self.change_tab((self.tab + tabs - 1) % tabs),
            Button::R1 => self.change_tab((self.tab + 1) % tabs),
            Button::Select => {
                if self.chosen_group().is_some() {
                    self.info_overlay = Some(0);
                }
            }
            Button::North => self.open_search(true),
            Button::West => self.open_game_context((260.0, 220.0)),
            Button::Start => self.start_menu = Some(0),
            Button::South => return self.play_version(None),
            Button::East if self.search.open => self.delete(),
            Button::East if !self.search.query.is_empty() => self.close_search(true),
            Button::East => self.quit_confirm = Some(false),
        }
        self.changed = true;
        Flow::Stay
    }

    fn point(&mut self, at: (f64, f64), how: Point) -> Flow {
        if self.playing.is_some() {
            return Flow::Stay;
        }
        self.touch = how == Point::Touch;
        self.focus = FocusZone::Games;
        let pos = (at.0 as f32, at.1 as f32);
        let Some(&(_, hit)) = self.hits.iter().rev().find(|(rect, _)| rect.contains(pos)) else {
            return Flow::Stay;
        };
        let play = matches!(how, Point::Touch | Point::DoubleClick);
        self.changed = true;

        match hit {
            Hit::QuitOutside => {
                self.quit_confirm = None;
                return Flow::Stay;
            }
            Hit::QuitPanel => return Flow::Stay,
            Hit::QuitConfirm(yes) => {
                self.quit_confirm = None;
                if yes {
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
                        }
                    }
                    EditHit::Save => self.save_edit_modal(),
                    EditHit::Reset => self.reset_player_edits(),
                    EditHit::Cancel | EditHit::Outside => self.edit_modal = None,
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
            Hit::Outside => self.versions = None,
            Hit::Version(line) => {
                if play || self.versions == Some(line) {
                    return self.play_version(Some(line));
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
            Hit::TabsBack => self.change_tab(self.tab.saturating_sub(1)),
            Hit::TabsOn => self.change_tab((self.tab + 1).min(self.systems().len())),
            Hit::Search => self.open_search(how == Point::Touch),
            Hit::ViewCycle => self.set_layout(self.layout.step(1)),
            Hit::FullscreenToggle => self.wants_fullscreen = true,
            Hit::Settings => self.wants_settings = true,
            Hit::EmptyAddFolder => self.wants_add_rom_folder = true,
            Hit::StartOutside => self.start_menu = None,
            Hit::StartItem(i) => {
                let items = self.start_menu_items();
                if let Some(&(_, _, _, act)) = items.get(i) {
                    return self.run_start_action(act);
                }
            }
            Hit::InfoOutside => self.info_overlay = None,
            Hit::InfoAction(i) => {
                let btns = self.info_overlay_buttons();
                if let Some(&(_, _, btn)) = btns.get(i) {
                    return self.run_info_button(btn);
                }
            }
            Hit::DetailPlay => return self.play_version(None),
            Hit::DetailScrape => self.scrape_chosen(),
            Hit::DetailResearch => self.open_research_modal(),
            Hit::DetailEdit => self.open_edit_modal(),
            Hit::Quota(qh) => match qh {
                QuotaBarHit::ScrapeCurrent => {
                    let sys = self.active_tab_system();
                    self.scrape_system(sys, true);
                }
                QuotaBarHit::CancelScrape => {
                    if let Some(meta) = &self.meta {
                        meta.cancel_scrape();
                    }
                }
                QuotaBarHit::OpenMetaSettings => {
                    self.wants_meta_settings = true;
                    self.wants_settings = true;
                }
            },
            Hit::Key(row, unit) => {
                self.search.keys = Some((row, unit));
                self.press_key(Self::key_at(row, unit).1);
            }
            Hit::Versions => self.open_versions(),
            Hit::Game(line) => {
                let again = line == self.chosen;
                self.select(line);
                if how == Point::RightClick {
                    self.open_game_context(pos);
                } else if play || again {
                    return self.play_version(None);
                }
            }
        }
        Flow::Stay
    }

    fn scroll(&mut self, by: f64) -> Flow {
        let row = match self.layout {
            Layout::List => 56.0,
            Layout::Tiles => 250.0,
            Layout::Showcase => 120.0,
            Layout::Compact => 36.0,
        };
        self.top = (self.top + by as f32 / row).max(0.0);
        self.changed = true;
        Flow::Stay
    }

    fn woken(&mut self) -> Flow {
        let path = self.chosen_path();
        let mut regroup = self.library.take_found();
        if let Some(meta) = &mut self.meta {
            let (changed, grouped) = meta.take_found();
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
            if let Some(notice) = meta.take_notice() {
                self.say(notice);
            }
        }
        if regroup {
            self.regroup_keeping(path);
        }
        Flow::Stay
    }

    fn next(&self) -> Option<Instant> {
        self.said.as_ref().map(|(_, at)| *at + SAID).filter(|at| *at > Instant::now())
    }

    fn typing(&self) -> bool {
        if self.playing.is_some() {
            return false;
        }
        if self.edit_modal.is_some() {
            return true;
        }
        if self.research_modal.as_ref().is_some_and(|m| m.typing) {
            return true;
        }
        self.search.open && self.versions.is_none()
    }

    fn text(&mut self, text: &str) -> Flow {
        if text == "\x15" {
            if let Some(modal) = &mut self.edit_modal {
                modal.active_mut().clear();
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
            if let Some(modal) = &mut self.research_modal
                && modal.typing
            {
                modal.query.pop();
                self.changed = true;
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
        self.search.keys = None;
        self.type_text(&text.to_lowercase());
        Flow::Stay
    }

    fn find(&mut self) -> Flow {
        if self.playing.is_none() && self.edit_modal.is_none() && self.research_modal.is_none() {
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
        let mut pixels = vec![0u8; 960 * 720 * 4];
        screen.draw(&mut pixels, (960, 720));

        // Up from top of list enters TopBar -> Right twice reaches Settings -> South opens Settings.
        let _ = screen.press(Button::Up);
        assert_eq!(screen.focus, FocusZone::TopBar(0));
        let _ = screen.press(Button::Right);
        let _ = screen.press(Button::Right);
        assert_eq!(screen.focus, FocusZone::TopBar(2));
        let _ = screen.press(Button::South);
        assert!(screen.wants_settings);
        assert_eq!(screen.focus, FocusZone::Games);

        // Right from List enters Details (Play=0, Scrape=1, Re-search=2, Edit=3) -> Edit opens modal.
        let _ = screen.press(Button::Right);
        assert_eq!(screen.focus, FocusZone::Details(0));
        let _ = screen.press(Button::Right);
        let _ = screen.press(Button::Right);
        let _ = screen.press(Button::Right);
        assert_eq!(screen.focus, FocusZone::Details(3));
        let _ = screen.press(Button::South);
        assert!(screen.edit_modal.is_some());
    }

    #[test]
    fn csd_window_buttons_hidden_in_fullscreen() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = home.path().join("nes");
        std::fs::create_dir_all(&folder).expect("a folder");
        nes(&folder, "Metroid");
        let library = Library::in_memory(&[(0, folder)]).expect("a library");
        let mut screen = Home::new(library, Vec::new(), false, None);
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
}
