//! **The settings screen**: its pages, their rows, and what each choice does, for a gamepad first,
//! with the keyboard, the mouse and touch as quicker ways. It draws nothing: it is what is shown,
//! and `crate::setup_view` draws it with the theme, so that another layout can draw the same
//! rows. What a choice changes is in [`Settings`], and what the app has to do after is an
//! [`Effect`].
//!
//! | | Gamepad | Keyboard | Mouse, touch |
//! |---|---|---|---|
//! | Move | D-pad, left stick | arrows | the wheel, a drag |
//! | In the folder browser: up a folder, open one | left, right | left, right | a click or a tap |
//! | Choose, or change a value | A; left and right | Enter; left and right | a click or a tap |
//! | Back | B | Escape, Backspace | "Back" |
//! | Remove a folder | X | C | "Remove" |
//! | Use the folder that is open | X, Start | C, Space | "Use this folder" |
//! | Places | Y | V | "Places" |
//! | Close | Start | Space | "Back" on the first page |
//!
//! In the folder browser, text that is typed is a path (from `/` or `~`) or the start of a
//! folder's name.

use std::path::{Path, PathBuf};

use forge_app::shell::Button;

use crate::SYSTEMS;
use crate::browse::{self, Browser, Chosen};
use crate::home::Layout;
use crate::settings::{Place, Settings, region_name};

/// A page of the screen.
#[derive(Clone, Debug)]
pub enum Page {
    /// Every setting, with a row for each system's folders.
    Main,
    /// A system's folders, by its place in [`SYSTEMS`].
    Folders(usize),
    /// Choosing a folder for a system.
    Browse(usize, Box<Browser>),
    /// The order of regions for a game's usual version.
    Regions,
}

/// What a row is, which says how it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The heading of the rows under it: it cannot be chosen.
    Heading,
    /// It opens a page, or a folder.
    Opens,
    /// A switch, on or off: left and right change it.
    Switch(bool),
    /// One of a few values, which left and right go through.
    Choice,
    /// It does something.
    Action,
    /// A folder of games, which X removes.
    Folder,
    /// A folder that is always looked in: it cannot be removed.
    Fixed,
    /// A region, with its place in the order (from 1), and whether it is held to be moved.
    Region(usize, bool),
}

/// What choosing a row does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Act {
    None,
    System(usize),
    LookAgain,
    View,
    Regions,
    Fullscreen,
    Online,
    Folder(Place),
    AddFolder,
    Region(String),
    Browse(usize),
}

/// A row of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What it is called.
    pub label: String,
    /// Its value, on its right, or what it leads to.
    pub value: String,
    /// What it is.
    pub kind: Kind,
    /// A line about it, shown while it is chosen.
    pub detail: String,
    act: Act,
}

impl Row {
    fn new(label: impl Into<String>, kind: Kind, act: Act) -> Self {
        Self { label: label.into(), value: String::new(), kind, detail: String::new(), act }
    }

    fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    fn heading(label: &str) -> Self {
        Self::new(label, Kind::Heading, Act::None)
    }

    /// Whether it can be chosen.
    pub fn choosable(&self) -> bool {
        self.kind != Kind::Heading
    }
}

/// A question before something is removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    /// The question.
    pub question: String,
    /// What it means.
    pub detail: String,
    /// Whether "Remove" is chosen, and not "Keep" (the first).
    pub yes: bool,
    system: usize,
    place: Place,
}

/// What the app does after a choice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Nothing more.
    None,
    /// The screen closes.
    Close,
    /// The folders changed, or are to be looked in again.
    Folders,
    /// The view of the games changed.
    View,
    /// The order of regions changed.
    Regions,
    /// Fullscreen changed.
    Fullscreen,
    /// The switch for online lookups changed.
    Online,
    /// The system's folder picker is to ask for a folder of this system's games (Android).
    PickFolder(usize),
}

/// A part of a row that a click or a tap can be on, besides the row itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The row: it is chosen, and does what it does.
    Row,
    /// Its "Remove" button.
    Remove,
    /// A region's "up" or "down".
    Up,
    /// See [`Part::Up`].
    Down,
}

/// What the screen knows of the app.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// The app's data folder, where each system's own folder is.
    pub data: PathBuf,
    /// Whether folders come from the system's picker (Android), and the window is always the
    /// whole screen.
    pub android: bool,
    /// How many games each folder that the library lists has.
    pub counts: Vec<(PathBuf, usize)>,
}

/// **The settings screen.**
#[derive(Clone, Debug)]
pub struct Setup {
    /// The page that is shown.
    pub page: Page,
    /// The chosen row of the page.
    pub chosen: usize,
    /// A question that is asked, over the page.
    pub confirm: Option<Confirm>,
    /// Something that it says for a while, such as why a file could not be written.
    pub said: Option<String>,
    /// What it knows of the app.
    pub facts: Facts,
    /// The chosen row of the main page, to come back to.
    main_chosen: usize,
    /// The region that is held, to be moved.
    holding: Option<String>,
}

fn count_text(count: usize) -> String {
    match count {
        0 => "no games".into(),
        1 => "1 game".into(),
        n => format!("{n} games"),
    }
}

impl Setup {
    /// The screen, on its first page.
    pub fn new(facts: Facts) -> Self {
        let mut setup = Self {
            page: Page::Main,
            chosen: 0,
            confirm: None,
            said: None,
            facts,
            main_chosen: 0,
            holding: None,
        };
        setup.chosen = 1;
        setup
    }

    /// How many games the library has in a folder.
    fn count(&self, root: Option<&Path>) -> usize {
        let Some(root) = root else { return 0 };
        self.facts.counts.iter().find(|(r, _)| r == root).map_or(0, |(_, c)| *c)
    }

    /// The page's title.
    pub fn title(&self) -> String {
        match &self.page {
            Page::Main => "Settings".into(),
            Page::Folders(system) => format!("{}: game folders", SYSTEMS[*system].label),
            Page::Browse(system, _) => format!("A folder of {} games", SYSTEMS[*system].label),
            Page::Regions => "Usual version".into(),
        }
    }

    /// A line under the title about the page, or nothing.
    pub fn about(&self) -> String {
        match &self.page {
            Page::Main => String::new(),
            Page::Folders(system) => format!(
                "Games are looked for in these folders and in the folders in them, three levels \
                 down: {}.",
                SYSTEMS[*system].name
            ),
            Page::Browse(..) => String::new(),
            Page::Regions => "A game is played in the version of the first region here that it \
                              has, unless you played another version last, or choose one."
                .into(),
        }
    }

    /// The browser, while it is shown.
    pub fn browser(&self) -> Option<&Browser> {
        match &self.page {
            Page::Browse(_, browser) => Some(browser),
            _ => None,
        }
    }

    /// **The page's rows.**
    pub fn rows(&self, settings: &Settings) -> Vec<Row> {
        match &self.page {
            Page::Main => self.main_rows(settings),
            Page::Folders(system) => self.folder_rows(*system, settings),
            Page::Browse(_, browser) => browser_rows(browser),
            Page::Regions => {
                let all = settings.all_regions();
                all.iter()
                    .enumerate()
                    .map(|(at, region)| {
                        let held = self.holding.as_deref() == Some(region.as_str());
                        Row::new(
                            region_name(region),
                            Kind::Region(at + 1, held),
                            Act::Region(region.clone()),
                        )
                    })
                    .collect()
            }
        }
    }

    fn main_rows(&self, settings: &Settings) -> Vec<Row> {
        let mut rows = vec![Row::heading("Game folders")];
        for (at, system) in SYSTEMS.iter().enumerate() {
            let mine = settings.folders_of(system.folder);
            let mut roots: Vec<Option<PathBuf>> =
                mine.iter().map(|p| crate::places::root(p)).collect();
            roots.push(Some(crate::places::own_folder(&self.facts.data, at)));
            let games: usize = roots.iter().map(|r| self.count(r.as_deref())).sum();
            let folders = match mine.len() {
                0 => "the app's own folder".to_owned(),
                1 => "1 folder".to_owned(),
                n => format!("{n} folders"),
            };
            rows.push(
                Row::new(system.name, Kind::Opens, Act::System(at))
                    .value(format!("{folders}, {}", count_text(games))),
            );
        }
        rows.push(Row::new("Look for games again", Kind::Action, Act::LookAgain).detail(
            "Finds games that were added to the folders, and leaves out those that are gone.",
        ));
        rows.push(Row::heading("Games"));
        let view = if settings.view == Layout::Tiles { "Tiles" } else { "List" };
        rows.push(Row::new("View", Kind::Choice, Act::View).value(view).detail(
            "How games are shown when the app starts. Select changes it on the games too.",
        ));
        let regions: Vec<String> =
            settings.regions.iter().take(4).map(|r| region_name(r)).collect();
        rows.push(
            Row::new("Usual version", Kind::Opens, Act::Regions)
                .value(regions.join(", "))
                .detail("Which region's version of a game is played, when it has several."),
        );
        if !self.facts.android {
            rows.push(Row::heading("Screen"));
            rows.push(
                Row::new("Fullscreen", Kind::Switch(settings.fullscreen), Act::Fullscreen)
                    .detail("F11 or Alt+Enter changes it too, and it is kept."),
            );
        }
        rows.push(Row::heading("Online"));
        rows.push(
            Row::new("Look up games online", Kind::Switch(settings.online), Act::Online).detail(
                "Names, pictures and facts about games, from the network. When it is off, \
                 nothing is looked up.",
            ),
        );
        rows
    }

    fn folder_rows(&self, system: usize, settings: &Settings) -> Vec<Row> {
        let mut rows = Vec::new();
        for place in settings.folders_of(SYSTEMS[system].folder) {
            let root = crate::places::root(place);
            let mut row =
                Row::new(crate::places::name(place), Kind::Folder, Act::Folder(place.clone()))
                    .value(count_text(self.count(root.as_deref())));
            if root.is_none() {
                row = row.value("not on this device");
            }
            rows.push(row);
        }
        let own = crate::places::own_folder(&self.facts.data, system);
        rows.push(
            Row::new(own.display().to_string(), Kind::Fixed, Act::None)
                .value(count_text(self.count(Some(&own))))
                .detail("The app's own folder: it is always looked in."),
        );
        let how = if self.facts.android {
            "The system's folder picker asks for one. The app can then read it, and nothing else."
        } else {
            "Choose a folder on this computer or on a drive."
        };
        rows.push(Row::new("Add a folder", Kind::Opens, Act::AddFolder).detail(how));
        rows.push(
            Row::new("Look again", Kind::Action, Act::LookAgain)
                .detail("Finds games that were added, and leaves out those that are gone."),
        );
        rows
    }

    /// Chooses the first row that can be chosen from `at` on, going by `step`.
    fn choose_from(&mut self, rows: &[Row], at: isize, step: isize) {
        let mut at = at;
        while at >= 0 && (at as usize) < rows.len() {
            if rows[at as usize].choosable() {
                self.chosen = at as usize;
                return;
            }
            at += step;
        }
    }

    /// Moves the choice by `by` rows, over headings, and stops at the ends.
    fn move_by(&mut self, settings: &mut Settings, by: isize) -> Effect {
        if let Page::Browse(_, browser) = &mut self.page {
            browser.move_by(by);
            return Effect::None;
        }
        if let Some(region) = self.holding.clone() {
            settings.move_region(&region, by.signum());
            self.chosen = settings.all_regions().iter().position(|r| *r == region).unwrap_or(0);
            return Effect::Regions;
        }
        let rows = self.rows(settings);
        let target = (self.chosen as isize + by).clamp(0, rows.len() as isize - 1);
        let before = self.chosen;
        self.choose_from(&rows, target, by.signum());
        if self.chosen == before && !rows.get(target as usize).is_some_and(Row::choosable) {
            // At the top or the bottom, past a heading: it stays.
            self.choose_from(&rows, target, -by.signum());
            if !rows[self.chosen].choosable() {
                self.chosen = before;
            }
        }
        Effect::None
    }

    /// Goes to a page, on its first row that can be chosen.
    fn go(&mut self, page: Page, settings: &Settings) {
        if matches!(self.page, Page::Main) {
            self.main_chosen = self.chosen;
        }
        self.page = page;
        self.confirm = None;
        self.holding = None;
        self.chosen = 0;
        let rows = self.rows(settings);
        self.choose_from(&rows, 0, 1);
    }

    /// Goes back a page, and says whether the screen closes.
    fn back(&mut self, settings: &Settings) -> Effect {
        if self.holding.take().is_some() {
            return Effect::None;
        }
        match &self.page {
            Page::Main => return Effect::Close,
            Page::Browse(system, _) => {
                let system = *system;
                self.go(Page::Folders(system), settings);
                // The row that opened it.
                self.chosen =
                    self.rows(settings).iter().position(|r| r.act == Act::AddFolder).unwrap_or(0);
            }
            Page::Folders(_) | Page::Regions => {
                self.go(Page::Main, settings);
                self.chosen = self.main_chosen;
            }
        }
        Effect::None
    }

    /// **A button was pressed.**
    pub fn press(&mut self, button: Button, settings: &mut Settings) -> Effect {
        self.said = None;
        if let Some(confirm) = &mut self.confirm {
            return match button {
                Button::Left | Button::Right | Button::Up | Button::Down => {
                    confirm.yes = !confirm.yes;
                    Effect::None
                }
                Button::South | Button::Start => {
                    let confirm = self.confirm.take().expect("asked");
                    if confirm.yes {
                        self.remove(confirm.system, &confirm.place, settings)
                    } else {
                        Effect::None
                    }
                }
                _ => {
                    self.confirm = None;
                    Effect::None
                }
            };
        }
        if let Page::Browse(system, browser) = &mut self.page {
            let system = *system;
            return match button {
                Button::East if browser.delete() => Effect::None,
                Button::East if browser.at.is_none() => self.back(settings),
                Button::East => {
                    browser.up();
                    Effect::None
                }
                Button::North => {
                    browser.go(None);
                    Effect::None
                }
                Button::West | Button::Start => {
                    let chosen = browser.use_this();
                    self.browsed(system, chosen, settings)
                }
                Button::South => {
                    let chosen = browser.choose();
                    self.browsed(system, chosen, settings)
                }
                Button::Left if browser.at.is_none() => self.back(settings),
                Button::Left => {
                    browser.up();
                    Effect::None
                }
                Button::Right => {
                    if matches!(browser.rows.get(browser.chosen), Some(browse::Row::Folder { .. }))
                    {
                        browser.choose();
                    }
                    Effect::None
                }
                Button::Up => self.move_by(settings, -1),
                Button::Down => self.move_by(settings, 1),
                Button::L2 => self.move_by(settings, -8),
                Button::R2 => self.move_by(settings, 8),
                _ => Effect::None,
            };
        }
        match button {
            Button::Up => self.move_by(settings, -1),
            Button::Down => self.move_by(settings, 1),
            Button::L2 => self.move_by(settings, -8),
            Button::R2 => self.move_by(settings, 8),
            Button::Left | Button::Right => {
                let by = if button == Button::Left { -1 } else { 1 };
                self.change(settings, by)
            }
            Button::L1 | Button::R1 => {
                // The folders of the system before or after.
                if let Page::Folders(system) = self.page {
                    let count = SYSTEMS.len();
                    let to = if button == Button::L1 {
                        (system + count - 1) % count
                    } else {
                        (system + 1) % count
                    };
                    self.go(Page::Folders(to), settings);
                }
                Effect::None
            }
            Button::South => self.activate(settings),
            Button::East => self.back(settings),
            Button::West => self.ask_remove(settings),
            Button::Start => Effect::Close,
            Button::North | Button::Select => Effect::None,
        }
    }

    /// Left or right on the chosen row.
    fn change(&mut self, settings: &mut Settings, by: isize) -> Effect {
        let rows = self.rows(settings);
        let Some(row) = rows.get(self.chosen) else { return Effect::None };
        match (&row.act, &row.kind) {
            (Act::View, _) => {
                settings.view =
                    if settings.view == Layout::List { Layout::Tiles } else { Layout::List };
                Effect::View
            }
            (Act::Fullscreen, Kind::Switch(on)) if (by > 0) != *on => {
                settings.fullscreen = by > 0;
                Effect::Fullscreen
            }
            (Act::Online, Kind::Switch(on)) if (by > 0) != *on => {
                settings.online = by > 0;
                Effect::Online
            }
            (Act::Region(_), _) if self.holding.is_some() => Effect::None,
            _ => Effect::None,
        }
    }

    /// A on the chosen row.
    fn activate(&mut self, settings: &mut Settings) -> Effect {
        let rows = self.rows(settings);
        let Some(row) = rows.get(self.chosen).cloned() else { return Effect::None };
        match row.act {
            Act::None => Effect::None,
            Act::System(system) => {
                self.go(Page::Folders(system), settings);
                Effect::None
            }
            Act::LookAgain => {
                self.said = Some("Looking for games again".into());
                Effect::Folders
            }
            Act::View => self.change(settings, 1),
            Act::Regions => {
                self.go(Page::Regions, settings);
                Effect::None
            }
            Act::Fullscreen => {
                settings.fullscreen = !settings.fullscreen;
                Effect::Fullscreen
            }
            Act::Online => {
                settings.online = !settings.online;
                Effect::Online
            }
            Act::Folder(_) => self.ask_remove(settings),
            Act::AddFolder => {
                let Page::Folders(system) = self.page else { return Effect::None };
                if self.facts.android {
                    return Effect::PickFolder(system);
                }
                let kinds = SYSTEMS[system].kinds();
                // It starts where the last folder of the system is, or at home.
                let last =
                    settings.folders_of(SYSTEMS[system].folder).into_iter().rev().find_map(|p| {
                        match p {
                            Place::Path(path) => path.parent().map(Path::to_owned),
                            Place::Tree(_) => None,
                        }
                    });
                let browser = Browser::new(last.as_deref(), &kinds);
                self.go(Page::Browse(system, Box::new(browser)), settings);
                Effect::None
            }
            Act::Region(region) => {
                if self.holding.take().is_none() {
                    // Every region has its place from now on, so that moving one moves only it.
                    settings.regions = settings.all_regions();
                    self.holding = Some(region);
                    return Effect::Regions;
                }
                Effect::None
            }
            Act::Browse(_) => Effect::None,
        }
    }

    /// What the browser's choice did.
    fn browsed(&mut self, system: usize, chosen: Chosen, settings: &mut Settings) -> Effect {
        let Chosen::Use(folder) = chosen else { return Effect::None };
        self.add(system, Place::Path(folder), settings)
    }

    /// **Adds a folder of a system's games**, and goes back to the system's folders.
    pub fn add(&mut self, system: usize, place: Place, settings: &mut Settings) -> Effect {
        let name = crate::places::name(&place);
        let added = settings.add_folder(SYSTEMS[system].folder, place);
        self.go(Page::Folders(system), settings);
        self.said =
            Some(if added { format!("Added {name}") } else { format!("{name} is there already") });
        if added { Effect::Folders } else { Effect::None }
    }

    /// X: asks whether the chosen folder is to be removed.
    fn ask_remove(&mut self, settings: &Settings) -> Effect {
        let Page::Folders(system) = self.page else { return Effect::None };
        let rows = self.rows(settings);
        let Some(Act::Folder(place)) = rows.get(self.chosen).map(|r| r.act.clone()) else {
            return Effect::None;
        };
        self.confirm = Some(Confirm {
            question: format!("Remove {}?", crate::places::name(&place)),
            detail:
                "Its games are not listed any more. The folder and its files stay where they are."
                    .into(),
            yes: false,
            system,
            place,
        });
        Effect::None
    }

    fn remove(&mut self, system: usize, place: &Place, settings: &mut Settings) -> Effect {
        if !settings.remove_folder(SYSTEMS[system].folder, place) {
            return Effect::None;
        }
        crate::places::forget(place, settings);
        let rows = self.rows(settings);
        self.chosen = self.chosen.min(rows.len().saturating_sub(1));
        self.said = Some(format!("Removed {}", crate::places::name(place)));
        Effect::Folders
    }

    /// **A click or a tap on a row**, or on a part of it: it is chosen, and does what it does.
    pub fn point(&mut self, row: usize, part: Part, settings: &mut Settings) -> Effect {
        self.said = None;
        if self.confirm.is_some() {
            return Effect::None;
        }
        if let Page::Browse(..) = self.page {
            if let Page::Browse(_, browser) = &mut self.page {
                browser.select(row);
            }
            return self.press(Button::South, settings);
        }
        let rows = self.rows(settings);
        if !rows.get(row).is_some_and(Row::choosable) {
            return Effect::None;
        }
        self.chosen = row;
        match (part, &rows[row].kind) {
            (Part::Remove, Kind::Folder) => self.ask_remove(settings),
            (Part::Up | Part::Down, Kind::Region(..)) => {
                let Act::Region(region) = rows[row].act.clone() else { return Effect::None };
                settings.regions = settings.all_regions();
                settings.move_region(&region, if part == Part::Up { -1 } else { 1 });
                self.chosen =
                    settings.all_regions().iter().position(|r| *r == region).unwrap_or(row);
                Effect::Regions
            }
            (_, Kind::Switch(_) | Kind::Choice) => self.activate(settings),
            (_, Kind::Region(..)) if self.holding.is_some() => {
                self.holding = None;
                Effect::None
            }
            _ => self.activate(settings),
        }
    }

    /// A click or a tap on the confirmation's answer: `true` removes.
    pub fn answer(&mut self, yes: bool, settings: &mut Settings) -> Effect {
        let Some(confirm) = self.confirm.take() else { return Effect::None };
        if yes { self.remove(confirm.system, &confirm.place, settings) } else { Effect::None }
    }

    /// "Back" at the top, for a mouse or a finger.
    pub fn back_button(&mut self, settings: &mut Settings) -> Effect {
        self.said = None;
        self.confirm = None;
        self.back(settings)
    }

    /// "Use this folder" or "Places" in the browser, for a mouse or a finger.
    pub fn browser_button(&mut self, places: bool, settings: &mut Settings) -> Effect {
        self.press(if places { Button::North } else { Button::West }, settings)
    }

    /// Whether what is typed on a keyboard is text now: in the browser, a path or a name.
    pub fn typing(&self) -> bool {
        self.confirm.is_none() && matches!(self.page, Page::Browse(..))
    }

    /// Text that was typed.
    pub fn text(&mut self, text: &str) {
        if let Page::Browse(_, browser) = &mut self.page {
            browser.type_text(text);
        }
    }

    /// The chosen row, as it is shown: the browser has its own.
    pub fn shown_chosen(&self) -> usize {
        self.browser().map_or(self.chosen, |b| b.chosen)
    }

    /// What the buttons do now, for the bottom bar: a button's name and what it does.
    pub fn hints(&self, settings: &Settings) -> Vec<(&'static str, &'static str)> {
        if self.confirm.is_some() {
            return vec![("A", "Answer"), ("B", "Keep it")];
        }
        match &self.page {
            Page::Browse(_, browser) => {
                let mut hints =
                    vec![("A", "Open"), ("X", "Use this folder"), ("B", "Up"), ("Y", "Places")];
                if browser.at.is_none() {
                    hints[2] = ("B", "Back");
                }
                hints
            }
            Page::Regions if self.holding.is_some() => {
                vec![("Up Down", "Move it"), ("A", "Put it here")]
            }
            Page::Regions => vec![("A", "Pick up to move"), ("B", "Back")],
            Page::Folders(_) => {
                let on_folder =
                    self.rows(settings).get(self.chosen).is_some_and(|r| r.kind == Kind::Folder);
                let mut hints = vec![("A", "Choose")];
                if on_folder {
                    hints.push(("X", "Remove"));
                }
                hints.extend([("B", "Back"), ("L1 R1", "Systems")]);
                hints
            }
            Page::Main => {
                vec![("A", "Choose"), ("Left Right", "Change"), ("B", "Back to the games")]
            }
        }
    }
}

/// The browser's rows, as the settings screen shows them.
fn browser_rows(browser: &Browser) -> Vec<Row> {
    browser
        .rows
        .iter()
        .enumerate()
        .map(|(at, row)| match row {
            browse::Row::Use => Row::new("Use this folder", Kind::Action, Act::Browse(at))
                .value(count_text(browser.games_here) + " right here"),
            browse::Row::Up => {
                let label = if browser.at.as_ref().is_some_and(|a| a.parent().is_some()) {
                    "Up a folder"
                } else {
                    "Places"
                };
                Row::new(label, Kind::Opens, Act::Browse(at))
            }
            browse::Row::Folder { name, .. } => {
                Row::new(name.clone(), Kind::Opens, Act::Browse(at))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts { data: PathBuf::from("/data"), android: false, counts: Vec::new() }
    }

    #[test]
    fn the_first_page_has_each_system_and_its_settings_change_with_left_and_right() {
        let mut settings = Settings::default();
        let mut setup = Setup::new(facts());
        let rows = setup.rows(&settings);
        assert_eq!(rows[0].kind, Kind::Heading);
        assert_eq!(setup.chosen, 1, "the first row that can be chosen");
        assert_eq!(rows.iter().filter(|r| matches!(r.act, Act::System(_))).count(), SYSTEMS.len());
        // Down over the heading to the view, and change it.
        let view = rows.iter().position(|r| r.act == Act::View).expect("the view");
        while setup.chosen != view {
            setup.press(Button::Down, &mut settings);
        }
        assert_eq!(setup.press(Button::Right, &mut settings), Effect::View);
        assert_eq!(settings.view, Layout::Tiles);
        let online = rows.iter().position(|r| r.act == Act::Online).expect("online");
        while setup.chosen != online {
            setup.press(Button::Down, &mut settings);
        }
        assert_eq!(setup.press(Button::Left, &mut settings), Effect::Online);
        assert!(!settings.online);
        assert_eq!(setup.press(Button::Left, &mut settings), Effect::None, "it stops at off");
        assert_eq!(setup.press(Button::East, &mut settings), Effect::Close);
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
        assert!(matches!(setup.page, Page::Folders(at) if at == snes));
        setup.chosen = 0;
        setup.press(Button::West, &mut settings);
        assert!(setup.confirm.is_some());
        assert_eq!(setup.press(Button::South, &mut settings), Effect::None, "Keep is first");
        assert_eq!(settings.folders_of("snes").len(), 1);
        setup.press(Button::West, &mut settings);
        setup.press(Button::Right, &mut settings);
        assert_eq!(setup.press(Button::South, &mut settings), Effect::Folders);
        assert!(settings.folders_of("snes").is_empty());
        assert_eq!(settings.folders_of("nes").len(), 1, "another system's stay");
    }

    #[test]
    fn a_region_is_picked_up_and_moved() {
        let mut settings = Settings::default();
        let mut setup = Setup::new(facts());
        setup.go(Page::Regions, &settings);
        setup.chosen = 3;
        assert_eq!(setup.press(Button::South, &mut settings), Effect::Regions);
        setup.press(Button::Up, &mut settings);
        setup.press(Button::Up, &mut settings);
        setup.press(Button::South, &mut settings);
        assert_eq!(&settings.regions[..4], ["world", "japan", "usa", "europe"]);
        assert_eq!(setup.chosen, 1);
        let up = setup.point(5, Part::Up, &mut settings);
        assert_eq!(up, Effect::Regions);
        assert_eq!(settings.all_regions()[4], "canada");
    }

    #[test]
    fn on_android_adding_a_folder_asks_the_system_s_picker() {
        let mut settings = Settings::default();
        let mut setup = Setup::new(Facts { android: true, ..facts() });
        assert!(!setup.rows(&settings).iter().any(|r| r.act == Act::Fullscreen));
        let md = crate::system("md").expect("md");
        setup.go(Page::Folders(md), &settings);
        setup.chosen =
            setup.rows(&settings).iter().position(|r| r.act == Act::AddFolder).expect("add");
        assert_eq!(setup.press(Button::South, &mut settings), Effect::PickFolder(md));
        let place = Place::Tree("content://x/tree/primary%3AGames".into());
        assert_eq!(setup.add(md, place.clone(), &mut settings), Effect::Folders);
        assert_eq!(settings.folders_of("md"), [&place]);
    }
}
