//! **The front end's home**: the player's games, by system, one entry for each game with its
//! versions in it, as a list with what is known of the chosen one, or as tiles. It is a [`View`]
//! of forge-app's shell, so it is the same on the desktop and on Android, made for a gamepad
//! first, with the keyboard, the mouse and touch as quicker ways where they are.
//!
//! | | Gamepad | Keyboard | Mouse, touch |
//! |---|---|---|---|
//! | Play the usual version | A, Start | Enter | a tap, a double click |
//! | Choose a version | X | C | the "Versions" line |
//! | Search | Y: a keyboard on the screen | Ctrl+F or `/`, and type | the search button |
//! | List or tiles | Select | Tab | |
//! | Systems | L1, R1 | 1, 2 | the tabs |
//! | Settings (`crate::setup`) | Start | Space | the settings button |
//!
//! Only what is known is shown. A system without games has no tab, and nothing says what is
//! missing or not there yet.

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use forge_app::shell::{Button, Ended, Flow, Game, GameMenu, Point, View};
use forge_app::standalone::Waker;

use crate::SYSTEMS;
use crate::cards;
use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::game_menu::InGame;
use crate::groups::{self, Group};
use crate::library::{Entry, Library};
use crate::meta::{self, Meta};
use crate::theme::THEME;

// The theme's colours (`crate::theme`). The home screen's sizes and places move there as it is
// drawn again.
const BACKGROUND: Rgba = THEME.colours.background;
const PANEL: Rgba = THEME.colours.panel;
const RAISED: Rgba = THEME.colours.raised;
const HIGH: Rgba = THEME.colours.high;
const TEXT: Rgba = THEME.colours.text;
const DIM: Rgba = THEME.colours.dim;
const ACCENT: Rgba = THEME.colours.accent;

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

/// How games are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// A list, with what is known of the chosen game beside it.
    List,
    /// Tiles.
    Tiles,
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

/// What can be pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Tab(usize),
    /// The arrows at the ends of the systems' tabs, when they do not all fit.
    TabsBack,
    TabsOn,
    Game(usize),
    Versions,
    Version(usize),
    Key(usize, u32),
    Search,
    Settings,
    Outside,
}

/// A search, while it is open, and what it found after.
#[derive(Default)]
struct Search {
    /// What is looked for. Only games that have it are shown, until it is cleared.
    query: String,
    /// Whether text is being typed.
    open: bool,
    /// Whether the keyboard on the screen is shown, and its chosen key: its row and the unit of
    /// the row that it is over.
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
    /// The chosen tab: 0 is every system, and then each system that has games.
    tab: usize,
    /// How far the systems' tabs are moved to keep the chosen one in sight, in pixels.
    tabs_moved: f32,
    layout: Layout,
    /// The chosen game, by its place in what is shown.
    chosen: usize,
    /// The first row that is seen, of games or of tiles.
    top: f32,
    changed: bool,
    /// What can be pointed at, where it was last drawn.
    hits: Vec<(Rect, Hit)>,
    /// How many rows and columns were seen when it was last drawn.
    seen: (usize, usize),
    search: Search,
    /// The chosen version, while the versions of the chosen game are shown.
    versions: Option<usize>,
    /// What the bottom bar says for a while, such as why a game did not start.
    pub said: Option<(String, Instant)>,
    /// A game that is being played: nothing else is done in the meantime.
    pub playing: Option<String>,
    /// The game that the player chose, until the shell takes it to play it in the window.
    game: Option<Game>,
    /// The front end's own menu over a game, in place of the core's.
    in_game: InGame,
    /// Whether each game gets a socket that programs control it through (`--control`).
    pub control: bool,
    /// The game that is played, until it ends.
    play: Option<Play>,
    /// Where each core keeps its data, in a folder of its name: Android's app folder. Without
    /// it, each core keeps it where its own app does.
    data: Option<PathBuf>,
    /// What to say where there are no games.
    empty: Vec<String>,
    /// Whether touch was used last: hints then say less about buttons.
    touch: bool,
    /// The order of regions for a game's usual version (`crate::settings`).
    regions: Vec<String>,
    /// Whether the player asked for the settings, until the app takes it.
    pub wants_settings: bool,
    /// What providers know of the games, and their pictures, once it is opened.
    meta: Option<Meta>,
}

impl Home {
    /// The home screen of a library. `empty` says where games go, when there are none.
    /// `data` is where each core keeps its data, in a folder of its name; without it, each keeps
    /// it where its own app does.
    pub fn new(library: Library, empty: Vec<String>, touch: bool, data: Option<PathBuf>) -> Self {
        let logos = Logos {
            name: Image::png(crate::NAME_LOGO),
            systems: SYSTEMS.iter().map(|s| s.desktop.icon.and_then(Image::png)).collect(),
        };
        let regions: Vec<String> = groups::USUAL_REGIONS.iter().map(|&r| r.to_owned()).collect();
        let groups = groups::group_by(&library.games, &regions);
        Self {
            library,
            groups,
            text: Text::new(),
            logos,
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
            meta: None,
        }
    }

    /// How games are shown.
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// Shows games as a list or as tiles, and keeps the chosen game chosen.
    pub fn set_layout(&mut self, layout: Layout) {
        if layout == self.layout {
            return;
        }
        self.layout = layout;
        let chosen = self.chosen;
        self.top = 0.0;
        // The rows and columns of the new view are known once it is drawn.
        self.seen = (1, 1);
        self.select(chosen);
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

    /// Turns online lookups on or off at once: off, nothing is sent ([`crate::meta`]).
    pub fn set_online(&self, on: bool) {
        if let Some(meta) = &self.meta {
            meta.set_online(on);
        }
    }

    /// The same, with what providers know of the games ([`crate::meta`]).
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

    /// The games that are shown, by their places in the groups: the tab's that have what is
    /// searched for.
    fn visible(&self) -> Vec<usize> {
        let systems = self.systems();
        let only = self.tab.checked_sub(1).and_then(|at| systems.get(at).copied());
        let mut shown: Vec<usize> = (0..self.groups.len())
            .filter(|&at| only.is_none_or(|s| self.groups[at].system == s))
            .filter(|&at| groups::matches(&self.groups[at].plain, &self.search.query))
            .collect();
        if !self.search.query.is_empty() {
            // The closest come first, and the rest keep their order.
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

    /// The chosen game's file, while the groups still match the library's list.
    fn chosen_path(&self) -> Option<PathBuf> {
        self.chosen_group().map(|g| self.entry(g.chosen()).path.clone())
    }

    /// Makes the groups again, and keeps the chosen game chosen.
    fn regroup(&mut self) {
        let path = self.chosen_path();
        self.regroup_keeping(path);
    }

    /// Makes the groups again after the library's list changed, and chooses the game with this
    /// file. The groups point into the list as it was, so the file is taken before it changes.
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

    /// Goes back to the library after a game.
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

    /// Plays a version of the chosen game: the usual one, or one by its place in its versions.
    fn play_version(&mut self, version: Option<usize>) -> Flow {
        let Some(group) = self.chosen_group() else { return Flow::Stay };
        let at = version.and_then(|v| group.versions.get(v).copied()).unwrap_or(group.chosen());
        let game = self.entry(at);
        let play = Play { system: game.system, path: game.path.clone(), name: game.name() };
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
        self.game = Some(Game { core, args });
        self.play = Some(play);
        Flow::Stay
    }

    fn open_versions(&mut self) {
        let cores = |g: &Group| SYSTEMS[g.system].cores.len();
        if self.chosen_group().is_some_and(|g| g.versions.len() > 1 || cores(g) > 1) {
            self.versions = Some(0);
        }
    }

    /// **Chooses another core** for a version of the chosen game, one before or after the one
    /// that plays it now: the system's choice is kept as no choice for the game.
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

    /// The key under the keyboard's cursor: its place in its row, and the key.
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

    /// Moves the keyboard's cursor.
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

    /// The size of things on a screen of this size: 1 for 720 pixels high.
    fn unit((width, height): (f32, f32)) -> f32 {
        (height / 720.0).min(width / 960.0).max(0.6)
    }

    fn draw_all(&mut self, canvas: &mut Canvas<'_>) {
        let size = canvas.size();
        let u = Self::unit(size);
        canvas.clear(BACKGROUND);
        self.hits.clear();
        let top_bar = 64.0 * u;
        let bottom_bar = 44.0 * u;
        self.draw_tabs(canvas, Rect::new(0.0, 0.0, size.0, top_bar), u);
        let mut content = Rect::new(0.0, top_bar, size.0, size.1 - top_bar - bottom_bar);
        if self.search.open || !self.search.query.is_empty() {
            let bar = Rect::new(16.0 * u, content.y + 4.0 * u, size.0 - 32.0 * u, 48.0 * u);
            self.draw_search_bar(canvas, bar, u);
            content.y += 56.0 * u;
            content.h -= 56.0 * u;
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
            self.text.draw_centred(canvas, (x, y), &words, 20.0 * u, Face::Regular, DIM);
        } else {
            match self.layout {
                Layout::List => self.draw_list(canvas, content, u),
                Layout::Tiles => self.draw_tiles(canvas, content, u),
            }
        }
        if self.versions.is_some() {
            let area = Rect::new(0.0, top_bar, size.0, size.1 - top_bar - bottom_bar);
            self.draw_versions(canvas, area, u);
        }
        self.draw_bottom(canvas, Rect::new(0.0, size.1 - bottom_bar, size.0, bottom_bar), u);
    }

    fn draw_tabs(&mut self, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
        let baseline = bar.y + bar.h / 2.0 + 6.0 * u;
        let mut x = 22.0 * u;
        if let Some(name) = &self.logos.name {
            let h = 30.0 * u;
            canvas.image(Rect::new(x, bar.y + (bar.h - h) / 2.0, h * name.shape(), h), name, 1.0);
            x += h * name.shape() + 26.0 * u;
        } else {
            let at = (x, baseline + 3.0 * u);
            x += self.text.draw(canvas, at, "emuforge", 26.0 * u, Face::Bold, TEXT) + 26.0 * u;
        }
        // The search and settings buttons are at the right, and the systems between.
        let buttons =
            [("Settings", Hit::Settings, false), ("Search", Hit::Search, self.search.open)];
        let buttons_w: f32 = buttons
            .iter()
            .map(|(label, _, _)| self.text.width(label, 16.0 * u, Face::Bold) + 40.0 * u)
            .sum();
        let strip =
            Rect::new(x, bar.y, (bar.w - 20.0 * u - buttons_w - 12.0 * u - x).max(0.0), bar.h);
        self.draw_systems(canvas, strip, u, baseline);
        // The search and settings buttons, at the right, for a mouse or a finger.
        let mut right = bar.w - 20.0 * u;
        for (label, hit, lit) in buttons {
            let width = self.text.width(label, 16.0 * u, Face::Bold) + 32.0 * u;
            let pill = Rect::new(right - width, bar.y + 13.0 * u, width, bar.h - 26.0 * u);
            canvas.rounded(pill, pill.h / 2.0, if lit { ACCENT } else { RAISED });
            let at = (pill.x + 16.0 * u, baseline);
            self.text.draw(canvas, at, label, 16.0 * u, Face::Bold, TEXT);
            self.hits.push((pill, hit));
            right = pill.x - 8.0 * u;
        }
    }

    /// The systems' tabs, in `strip`. When they do not fit, the systems that are not chosen show
    /// only their icons, and when that does not fit either, the strip moves to keep the chosen
    /// one in sight, with arrows at the ends that have more.
    fn draw_systems(&mut self, canvas: &mut Canvas<'_>, strip: Rect, u: f32, baseline: f32) {
        let mut tabs = vec![(format!("All  {}", self.groups.len()), "All".to_owned(), None)];
        for system in self.systems() {
            let count = self.groups.iter().filter(|g| g.system == system).count();
            let label = SYSTEMS[system].label.to_owned();
            tabs.push((format!("{label}  {count}"), label, Some(system)));
        }
        let icon = 24.0 * u;
        let gap = 6.0 * u;
        let width_of = |text: &Text,
                        at: usize,
                        (full, short, system): &(String, String, Option<usize>),
                        compact: bool| {
            let image = system.and_then(|s| self.logos.systems[s].as_ref()).is_some();
            let shown = if compact && at != self.tab {
                // An icon alone, or a short name where there is none.
                if image {
                    return icon + 20.0 * u;
                }
                short.as_str()
            } else {
                full.as_str()
            };
            text.width(shown, 16.0 * u, Face::Bold)
                + 28.0 * u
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
        // Where each tab starts in the strip, and how far the strip is moved.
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
            let pill = Rect::new(x, strip.y + 13.0 * u, widths[at], strip.h - 26.0 * u);
            if pill.x + pill.w < shown.x || pill.x > shown.x + shown.w {
                continue;
            }
            if at == self.tab {
                let colour = system.map_or(THEME.colours.all, |s| THEME.colours.system(s));
                canvas.rounded(pill, pill.h / 2.0, colour);
            }
            let image = system.and_then(|s| self.logos.systems[s].as_ref());
            let label = if compact && at != self.tab {
                if image.is_some() { None } else { Some(short) }
            } else {
                Some(full)
            };
            let mut tx = x + if label.is_none() { 10.0 * u } else { 14.0 * u };
            if let Some(image) = image {
                let place = Rect::new(
                    tx - if label.is_none() { 0.0 } else { 4.0 * u },
                    pill.y + (pill.h - icon) / 2.0,
                    icon,
                    icon,
                );
                canvas.image(place, image, 1.0);
                tx += icon + 2.0 * u;
            }
            if let Some(label) = label {
                let ink = if at == self.tab { Rgba::hex(0xffffff) } else { DIM };
                self.text.draw(canvas, (tx, baseline), label, 16.0 * u, Face::Bold, ink);
            }
            // Only what is in sight can be pointed at.
            let x0 = pill.x.max(shown.x);
            let x1 = (pill.x + pill.w).min(shown.x + shown.w);
            self.hits.push((Rect::new(x0, pill.y, x1 - x0, pill.h), Hit::Tab(at)));
        }
        canvas.unclip();
        if scrolls {
            let more_left = self.tabs_moved > 0.5;
            let more_right = self.tabs_moved + view < whole - gap - 0.5;
            for (more, x, text, hit) in [
                (more_left, strip.x, "‹", Hit::TabsBack),
                (more_right, strip.x + strip.w - arrow, "›", Hit::TabsOn),
            ] {
                let place = Rect::new(x, strip.y + 13.0 * u, arrow, strip.h - 26.0 * u);
                if more {
                    let centre = (place.x + place.w / 2.0, baseline + 2.0 * u);
                    self.text.draw_centred(canvas, centre, text, 24.0 * u, Face::Bold, TEXT);
                    self.hits.push((place, hit));
                }
            }
        }
    }

    fn draw_search_bar(&mut self, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
        canvas.rounded(bar, 12.0 * u, if self.search.open { RAISED } else { PANEL });
        if self.search.open {
            canvas.outline(bar, 12.0 * u, 2.0 * u, ACCENT);
        }
        let baseline = bar.y + bar.h / 2.0 + 7.0 * u;
        let mut x = bar.x + 18.0 * u;
        x += self.text.draw(canvas, (x, baseline), "Search  ", 18.0 * u, Face::Bold, DIM);
        let query = self.search.query.clone();
        x += self.text.draw(canvas, (x, baseline), &query, 20.0 * u, Face::Regular, TEXT);
        if self.search.open {
            canvas
                .fill(Rect::new(x + 2.0 * u, bar.y + 12.0 * u, 2.0 * u, bar.h - 24.0 * u), ACCENT);
        }
        let found = self.visible().len();
        let count = if found == 1 { "1 game".to_owned() } else { format!("{found} games") };
        let width = self.text.width(&count, 16.0 * u, Face::Regular);
        let at = (bar.x + bar.w - width - 18.0 * u, baseline);
        self.text.draw(canvas, at, &count, 16.0 * u, Face::Regular, DIM);
        self.hits.push((bar, Hit::Search));
    }

    fn draw_keyboard(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        canvas.fill(area, PANEL);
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
                canvas.rounded(place, 8.0 * u, if chosen { ACCENT } else { RAISED });
                let label = match key {
                    Key::Char(c) => c.to_string(),
                    Key::Space => "Space".into(),
                    Key::Delete => "Delete".into(),
                    Key::Done => "Done".into(),
                };
                let centre = (place.x + place.w / 2.0, place.y + place.h / 2.0 + 7.0 * u);
                self.text.draw_centred(canvas, centre, &label, 19.0 * u, Face::Bold, TEXT);
                self.hits.push((place, Hit::Key(row, start)));
                start += span;
            }
        }
    }

    fn draw_bottom(&mut self, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
        canvas.fill(bar, PANEL);
        let baseline = bar.y + bar.h / 2.0 + 6.0 * u;
        let size = 15.0 * u;
        if self.said.as_ref().is_some_and(|(_, at)| at.elapsed() >= SAID) {
            self.said = None;
        }
        let left = if let Some(playing) = &self.playing {
            format!("Playing {playing}")
        } else if let Some((said, _)) = &self.said {
            said.clone()
        } else if self.versions.is_some() {
            if self.chosen_group().is_some_and(|g| SYSTEMS[g.system].cores.len() > 1) {
                "A  Play this version      Left Right  Core      Select  Its core for all      B  Back"
                    .to_owned()
            } else {
                "A  Play this version      B  Back".to_owned()
            }
        } else if self.search.keys.is_some() {
            "A  Type      X  Space      B  Delete      Start  Done      Y  Close".to_owned()
        } else if self.search.open {
            "Type to search      Enter  Play      Arrows  Choose      Backspace  Delete".to_owned()
        } else if self.touch {
            "Tap a game to play it      Drag to scroll".to_owned()
        } else {
            let view = if self.layout == Layout::List { "Tiles" } else { "List" };
            let clear = if self.search.query.is_empty() { "" } else { "      B  Clear search" };
            format!(
                "A  Play      X  Versions      Y  Search      Select  {view}      L1 R1  Systems      \
                 Start  Settings{clear}"
            )
        };
        let fitted = self.text.fit(&left, size, Face::Regular, bar.w * 0.72);
        self.text.draw(canvas, (24.0 * u, baseline), &fitted, size, Face::Regular, DIM);
        if self.library.is_working() {
            let (all, done) = self.library.working;
            let status = format!("Identifying {done} of {all}");
            let width = self.text.width(&status, size, Face::Regular);
            let at = (bar.w - width - 24.0 * u, baseline);
            self.text.draw(canvas, at, &status, size, Face::Regular, DIM);
        }
    }

    fn draw_empty(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let x = area.x + area.w / 2.0;
        let mut y = area.y + area.h * 0.35;
        self.text.draw_centred(canvas, (x, y), "No games yet", 30.0 * u, Face::Bold, TEXT);
        y += 44.0 * u;
        for line in self.empty.clone() {
            self.text.draw_centred(canvas, (x, y), &line, 17.0 * u, Face::Regular, DIM);
            y += 26.0 * u;
        }
    }

    /// What the line under a game's name says: its system, its versions or its release, and how
    /// far it gets in our core, where that is known.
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
        if let Some((stage, _)) = facts.and_then(|f| f.stage.as_ref()) {
            under = format!("{under}  ·  {}", stage.words());
        }
        under
    }

    /// **Asks for what providers know of the games that are seen**, and of the next half page:
    /// only those, so that the services are asked for little.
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
            let others = group.versions.iter().skip(1);
            versions.extend(others.filter_map(|&v| meta::Version::of(&self.library.games[v])));
            games.push(meta::Game { versions });
        }
        if let Some(meta) = &mut self.meta {
            meta.want(games);
            meta.drawn();
        }
    }

    fn draw_list(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let shown = self.visible();
        let list = Rect::new(area.x + 16.0 * u, area.y + 8.0 * u, area.w * 0.42, area.h - 16.0 * u);
        let row_h = 58.0 * u;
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
                canvas.rounded(row, 10.0 * u, RAISED);
                let bar = Rect::new(row.x, row.y + 10.0 * u, 4.0 * u, row.h - 20.0 * u);
                canvas.rounded(bar, 2.0 * u, THEME.colours.system(group.system));
            }
            let name = self.entry(group.chosen()).name();
            let name = self.text.fit(&name, 20.0 * u, Face::Regular, row.w - 36.0 * u);
            let at = (row.x + 18.0 * u, row.y + 25.0 * u);
            self.text.draw(canvas, at, &name, 20.0 * u, Face::Regular, TEXT);
            let under = self.under(&group);
            let under = self.text.fit(&under, 14.0 * u, Face::Regular, row.w - 36.0 * u);
            let at = (row.x + 18.0 * u, row.y + 45.0 * u);
            self.text.draw(canvas, at, &under, 14.0 * u, Face::Regular, DIM);
            self.hits.push((row, Hit::Game(line)));
        }
        canvas.unclip();
        let panel =
            Rect::new(list.x + list.w + 16.0 * u, list.y, area.w - list.w - 48.0 * u, list.h);
        self.draw_details(canvas, panel, u);
    }

    /// What providers know of a version, and its picture, where they are known.
    fn facts_of(&mut self, game: &Entry) -> (Option<meta::Facts>, Option<std::sync::Arc<Image>>) {
        let (Some(meta), Some(identity)) = (self.meta.as_mut(), game.identity.as_ref()) else {
            return (None, None);
        };
        let picture = meta.picture(game.system, &identity.id);
        (meta.facts(game.system, &identity.id).cloned(), picture)
    }

    /// A game's card: its picture where it has one, or else its name on its system's colour
    /// and its emulator's icon; and how far it gets in our core, where that is known.
    fn draw_card(&mut self, canvas: &mut Canvas<'_>, card: Rect, game: &Entry, u: f32, big: bool) {
        let cards = THEME.cards;
        let (facts, picture) = self.facts_of(game);
        let stage = facts.and_then(|f| f.stage).map(|(stage, _)| stage);
        if let Some(image) = picture {
            let mut area = card;
            if !big {
                // A tile has its name under its picture.
                let kind = cards.tile_name;
                area.h -= kind.size * u * 1.9;
                let name = self.text.fit(&game.name(), kind.size * u, kind.face, card.w - 8.0 * u);
                let at = (card.x + card.w / 2.0, card.y + card.h - kind.size * u * 0.45);
                self.text.draw_centred(canvas, at, &name, kind.size * u, kind.face, TEXT);
            }
            cards::picture(canvas, area, &image, THEME, u);
            if let Some(stage) = stage {
                cards::stage(canvas, &mut self.text, area, stage, THEME, u);
            }
            return;
        }
        let colour = THEME.colours.system(game.system);
        canvas.rounded(card, cards.radius * u, colour.alpha(cards.tint));
        let band = cards.band * u;
        canvas.rounded(Rect::new(card.x, card.y, card.w, band), band / 2.0, colour);
        let kind = if big { cards.big_name } else { cards.name };
        let size = kind.size * u;
        let most = if big { 3 } else { 4 };
        let lines = self.text.wrap(&game.name(), size, kind.face, card.w - 24.0 * u, most);
        let line_h = size * 1.25;
        let mut y = card.y + card.h / 2.0 - line_h * lines.len() as f32 / 2.0 + size * 0.9;
        for line in lines {
            let at = (card.x + card.w / 2.0, y);
            self.text.draw_centred(canvas, at, &line, size, kind.face, TEXT);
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
            cards::stage(canvas, &mut self.text, label, stage, THEME, u);
        }
    }

    fn draw_details(&mut self, canvas: &mut Canvas<'_>, panel: Rect, u: f32) {
        let details = THEME.details;
        canvas.rounded(panel, THEME.sizes.panel_radius * u, PANEL);
        let Some(group) = self.chosen_group().cloned() else { return };
        let game = self.entry(group.chosen()).clone();
        let inner = panel.inset(20.0 * u);
        let card_h = (inner.h * details.card).min(inner.w * 0.56);
        let card = Rect::new(inner.x, inner.y, inner.w, card_h);
        self.draw_card(canvas, card, &game, u, true);
        let (facts, _) = self.facts_of(&game);
        let mut y = card.y + card.h + 40.0 * u;
        let name_size = details.name.size * u;
        for line in self.text.wrap(&game.name(), name_size, details.name.face, inner.w, 2) {
            self.text.draw(canvas, (inner.x, y), &line, name_size, details.name.face, TEXT);
            y += name_size * 1.2;
        }
        y += 6.0 * u;
        if let Some(facts) = &facts {
            // The description takes at most half of what is left; the facts the rest.
            let bottom = y + (inner.y + inner.h - y) / 2.0;
            let end = cards::description(
                canvas,
                &mut self.text,
                (inner.x, y),
                (inner.w, bottom),
                facts,
                THEME,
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
            lines.push(("Versions", format!("{}: X or a click chooses one", group.versions.len())));
        }
        if system.cores.len() > 1 {
            let player = crate::games::player_for(game.system, &game.path);
            let note = player.note().map(|n| format!(" ({n})")).unwrap_or_default();
            lines.push(("Core", format!("{}{note}: X chooses another", player.name())));
        }
        let tags = game.tags();
        if !tags.is_empty() {
            lines.push(("Release", tags));
        }
        if let Some(identity) = &game.identity {
            if let Some(label) =
                identity.label.as_ref().filter(|l| !l.eq_ignore_ascii_case(&game.name()))
            {
                lines.push(("It says", label.clone()));
            }
            if let Some(serial) = &identity.serial {
                lines.push(("Serial", serial.clone()));
            }
        }
        if game.plays > 0 {
            let when = game.played.map(ago).unwrap_or_default();
            let times =
                if game.plays == 1 { "once".to_owned() } else { format!("{} times", game.plays) };
            lines.push(("Played", format!("{times}, {when}")));
        }
        let file = game.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        lines.push(("File", format!("{file}  ({})", bytes(game.size))));
        if let Some(why) = &game.failed {
            lines.push(("Not read", why.clone()));
        }
        let label_w = details.label_width * u;
        let (size, face) = (details.fact.size * u, details.fact.face);
        for (label, value) in lines {
            if y > inner.y + inner.h {
                break;
            }
            self.text.draw(canvas, (inner.x, y), label, size, face, DIM);
            let value = self.text.fit(&value, size, face, inner.w - label_w);
            let at = (inner.x + label_w, y);
            let width = self.text.draw(canvas, at, &value, size, face, TEXT);
            if label == "Versions" {
                let place = Rect::new(inner.x, y - 20.0 * u, label_w + width, 28.0 * u);
                self.hits.push((place, Hit::Versions));
            }
            y += details.line * u;
        }
    }

    fn draw_tiles(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let shown = self.visible();
        let inner = area.inset(16.0 * u);
        let gap = 14.0 * u;
        let least = THEME.cards.tile_width * u;
        let columns = (((inner.w + gap) / (least + gap)).floor() as usize).max(1);
        let tile_w = (inner.w - gap * (columns as f32 - 1.0)) / columns as f32;
        let tile_h = tile_w * THEME.cards.tile_shape;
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
            canvas.rounded(tile, 12.0 * u, PANEL);
            self.draw_card(canvas, tile.inset(6.0 * u), &game, u, false);
            if group.versions.len() > 1 {
                let badge = format!("{}", group.versions.len());
                let w = self.text.width(&badge, 13.0 * u, Face::Bold) + 14.0 * u;
                let place =
                    Rect::new(tile.x + tile.w - w - 12.0 * u, tile.y + 16.0 * u, w, 22.0 * u);
                canvas.rounded(place, 11.0 * u, HIGH);
                let at = (place.x + 7.0 * u, place.y + 16.0 * u);
                self.text.draw(canvas, at, &badge, 13.0 * u, Face::Bold, TEXT);
            }
            if at == self.chosen {
                canvas.outline(tile, 12.0 * u, 3.0 * u, THEME.colours.system(game.system));
            }
            self.hits.push((tile, Hit::Game(at)));
        }
        canvas.unclip();
    }

    /// The versions of the chosen game, over everything, to choose one.
    fn draw_versions(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let Some(group) = self.chosen_group().cloned() else { return };
        let chosen = self.versions.unwrap_or(0);
        canvas.fill(area, Rgba(0, 0, 0, 150));
        self.hits.push((area, Hit::Outside));
        let row_h = 58.0 * u;
        let room = ((area.h - 140.0 * u) / row_h).floor().max(1.0) as usize;
        let shown = group.versions.len().min(room);
        let first = chosen.saturating_sub(shown - 1);
        let w = (area.w * 0.6).max(480.0 * u).min(area.w - 32.0 * u);
        let h = 84.0 * u + shown as f32 * row_h;
        let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
        canvas.rounded(panel, 16.0 * u, PANEL);
        canvas.outline(panel, 16.0 * u, 1.5 * u, HIGH);
        let name = self.entry(group.chosen()).name();
        let title = format!("Versions of {name}");
        let title = self.text.fit(&title, 22.0 * u, Face::Bold, w - 40.0 * u);
        let at = (panel.x + 20.0 * u, panel.y + 42.0 * u);
        self.text.draw(canvas, at, &title, 22.0 * u, Face::Bold, TEXT);
        for (line, &at) in group.versions.iter().enumerate().skip(first).take(shown) {
            let y = panel.y + 64.0 * u + (line - first) as f32 * row_h;
            let row = Rect::new(panel.x + 12.0 * u, y, w - 24.0 * u, row_h - 4.0 * u);
            if line == chosen {
                canvas.rounded(row, 10.0 * u, HIGH);
            }
            let game = self.entry(at).clone();
            let tags = game.tags();
            let mut label = if tags.is_empty() { game.name() } else { tags };
            if line == 0 {
                label = format!("{label}   (usual)");
            }
            let label = self.text.fit(&label, 19.0 * u, Face::Regular, row.w - 32.0 * u);
            let at = (row.x + 16.0 * u, row.y + 24.0 * u);
            self.text.draw(canvas, at, &label, 19.0 * u, Face::Regular, TEXT);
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
            let at = (row.x + 16.0 * u, row.y + 44.0 * u);
            self.text.draw(canvas, at, &under, 13.0 * u, Face::Regular, DIM);
            self.hits.push((row, Hit::Version(line)));
        }
    }

    fn press_versions(&mut self, button: Button, chosen: usize) -> Flow {
        let count = self.chosen_group().map_or(0, |g| g.versions.len());
        match button {
            Button::Up | Button::L1 | Button::L2 => self.versions = Some(chosen.saturating_sub(1)),
            Button::Down | Button::R1 | Button::R2 => {
                self.versions = Some((chosen + 1).min(count.saturating_sub(1)));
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

    /// The system of the chosen game.
    fn tab_system_of_chosen(&self) -> usize {
        self.chosen_group().map_or(0, |g| g.system)
    }

    /// Makes the core that plays a version of the chosen game the core of all of its system's
    /// games that have none of their own.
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

/// How long ago a time was, in words.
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

/// A size in bytes, in words.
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
        if let Some(chosen) = self.versions {
            return self.press_versions(button, chosen);
        }
        if self.search.keys.is_some() {
            return self.press_keyboard(button);
        }
        let (rows, columns) = self.seen;
        let (across, down) = match self.layout {
            Layout::List => (0, 1),
            Layout::Tiles => (1, columns as isize),
        };
        let tabs = self.systems().len() + 1;
        match button {
            Button::Up => self.move_by(-down),
            Button::Down => self.move_by(down),
            Button::Left if across > 0 => self.move_by(-across),
            Button::Right if across > 0 => self.move_by(across),
            Button::Left | Button::L2 => self.move_by(-(rows as isize * down)),
            Button::Right | Button::R2 => self.move_by(rows as isize * down),
            Button::L1 => self.change_tab((self.tab + tabs - 1) % tabs),
            Button::R1 => self.change_tab((self.tab + 1) % tabs),
            Button::Select => {
                self.set_layout(if self.layout == Layout::List {
                    Layout::Tiles
                } else {
                    Layout::List
                });
            }
            Button::North => self.open_search(true),
            Button::West => self.open_versions(),
            Button::Start => self.wants_settings = true,
            Button::South => return self.play_version(None),
            Button::East if self.search.open => self.delete(),
            Button::East if !self.search.query.is_empty() => self.close_search(true),
            // Nothing closes the app by a button that is pressed so often in games.
            Button::East => {}
        }
        self.changed = true;
        Flow::Stay
    }

    fn point(&mut self, at: (f64, f64), how: Point) -> Flow {
        if self.playing.is_some() {
            return Flow::Stay;
        }
        self.touch = how == Point::Touch;
        let at = (at.0 as f32, at.1 as f32);
        // What was drawn last is over the rest.
        let Some(&(_, hit)) = self.hits.iter().rev().find(|(rect, _)| rect.contains(at)) else {
            return Flow::Stay;
        };
        let play = how != Point::Click;
        self.changed = true;
        match hit {
            Hit::Outside => self.versions = None,
            Hit::Version(line) => {
                if play || self.versions == Some(line) {
                    return self.play_version(Some(line));
                }
                self.versions = Some(line);
            }
            _ if self.versions.is_some() => {}
            Hit::Tab(tab) => self.change_tab(tab),
            Hit::TabsBack => self.change_tab(self.tab.saturating_sub(1)),
            Hit::TabsOn => self.change_tab((self.tab + 1).min(self.systems().len())),
            // A finger gets the keyboard on the screen; a mouse has a keyboard beside it.
            Hit::Search => self.open_search(how == Point::Touch),
            Hit::Settings => self.wants_settings = true,
            Hit::Key(row, unit) => {
                self.search.keys = Some((row, unit));
                self.press_key(Self::key_at(row, unit).1);
            }
            Hit::Versions => self.open_versions(),
            Hit::Game(line) => {
                let again = line == self.chosen;
                self.select(line);
                if play || again {
                    return self.play_version(None);
                }
            }
        }
        Flow::Stay
    }

    fn scroll(&mut self, by: f64) -> Flow {
        let row = match self.layout {
            Layout::List => 58.0,
            Layout::Tiles => 250.0,
        };
        self.top = (self.top + by as f32 / row).max(0.0);
        self.changed = true;
        Flow::Stay
    }

    fn woken(&mut self) -> Flow {
        // Taking what was found sorts the list again: the chosen game is kept by its file.
        let path = self.chosen_path();
        let mut regroup = self.library.take_found();
        if let Some(meta) = &mut self.meta {
            let (changed, grouped) = meta.take_found();
            self.changed |= changed;
            regroup |= grouped;
        }
        if regroup {
            self.regroup_keeping(path);
        }
        Flow::Stay
    }

    fn next(&self) -> Option<Instant> {
        // The bottom bar's message goes away.
        self.said.as_ref().map(|(_, at)| *at + SAID).filter(|at| *at > Instant::now())
    }

    fn typing(&self) -> bool {
        self.search.open && self.versions.is_none() && self.playing.is_none()
    }

    fn text(&mut self, text: &str) -> Flow {
        // A keyboard of the player's own is quicker: the one on the screen goes.
        self.search.keys = None;
        self.type_text(&text.to_lowercase());
        Flow::Stay
    }

    fn find(&mut self) -> Flow {
        if self.playing.is_none() {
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
        // The old folder goes, with the chosen game in it: the list is 3 games long now.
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
        // A narrow window: the tabs must stay between the logo and the buttons.
        let mut pixels = vec![0u8; 480 * 720 * 4];
        screen.draw(&mut pixels, (480, 720));
        let search = screen.hits.iter().find(|(_, hit)| *hit == Hit::Search).expect("search").0;
        for (rect, hit) in &screen.hits {
            if matches!(hit, Hit::Tab(_)) {
                assert!(rect.x + rect.w <= search.x, "a tab under the search button");
            }
        }
    }
}
