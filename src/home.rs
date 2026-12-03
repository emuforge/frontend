//! **The front end's home**: the player's games, by system, as a list with what is known of the
//! chosen one, or as tiles. It is a [`View`] of forge-app's shell, so it is the same on the
//! desktop and on Android, with a gamepad, the keyboard, the mouse or touch.
//!
//! - L1 and R1 (1 and 2) go through the systems, and `north` (V) changes the view.
//! - `south` (Enter) plays the chosen game. A tap plays the game that was tapped; a click chooses
//!   one, and a double click plays it.
//! - Only what is known is shown. A system without games has no tab, and nothing says what is
//!   missing or not there yet.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use forge_app::shell::{Button, Flow, Point, View};
use forge_app::standalone::Waker;

use crate::SYSTEMS;
use crate::draw::{Canvas, Face, Rect, Rgba, Text};
use crate::library::{Entry, Library};

const BACKGROUND: Rgba = Rgba::hex(0x0f1216);
const PANEL: Rgba = Rgba::hex(0x171c23);
const RAISED: Rgba = Rgba::hex(0x232a34);
const TEXT: Rgba = Rgba::hex(0xe9edf2);
const DIM: Rgba = Rgba::hex(0x8d97a5);

/// Each system's colour, in the order of [`SYSTEMS`].
const COLOURS: [Rgba; 5] = [
    Rgba::hex(0xd8473f),
    Rgba::hex(0x8a6ee0),
    Rgba::hex(0x3584e4),
    Rgba::hex(0x2fae66),
    Rgba::hex(0x7cc33a),
];

/// How the games are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// A list, with what is known of the chosen game beside it.
    List,
    /// Tiles.
    Tiles,
}

/// What a game that was chosen to be played is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Play {
    /// Its system, by its place in [`SYSTEMS`].
    pub system: usize,
    /// Its file.
    pub path: PathBuf,
    /// Its name.
    pub name: String,
}

/// How a game is played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    /// The home screen leaves, with [`Home::play`], and comes back after (Android).
    Leave,
    /// This program is started again for the game (`--play`), and the home screen waits.
    Spawn(PathBuf),
}

/// How long the bottom bar says something.
const SAID: Duration = Duration::from_secs(6);

/// A game that was played by another process, once it ended.
type Ended = Arc<Mutex<Option<(Play, Option<String>)>>>;

/// What can be pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Tab(usize),
    Game(usize),
}

/// The home screen.
pub struct Home {
    /// The library.
    pub library: Library,
    text: Text,
    /// The chosen tab: 0 is every system, and then each system that has games.
    tab: usize,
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
    /// What the bar at the bottom says for a while, such as why a game did not start.
    pub said: Option<(String, Instant)>,
    /// A game that is being played, which nothing else is done in the meantime.
    pub playing: Option<String>,
    /// The game that the player chose to play, until it is taken.
    pub play: Option<Play>,
    /// What to say where there are no games.
    empty: Vec<String>,
    /// Whether a touch screen is used: hints then say less about keys.
    touch: bool,
    launch: Launch,
    waker: Waker,
    ended: Ended,
}

impl Home {
    /// The home screen of a library. `empty` says where games go, when there are none.
    pub fn new(library: Library, empty: Vec<String>, touch: bool, launch: Launch) -> Self {
        Self {
            library,
            text: Text::new(),
            tab: 0,
            layout: Layout::List,
            chosen: 0,
            top: 0.0,
            changed: true,
            hits: Vec::new(),
            seen: (1, 1),
            said: None,
            playing: None,
            play: None,
            empty,
            touch,
            launch,
            waker: Waker::none(),
            ended: Arc::new(Mutex::new(None)),
        }
    }

    /// The systems that have games, by their places in [`SYSTEMS`].
    fn systems(&self) -> Vec<usize> {
        let mut all: Vec<usize> = self.library.games.iter().map(|g| g.system).collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// The games that are shown, by their places in the library.
    fn visible(&self) -> Vec<usize> {
        let systems = self.systems();
        let only = self.tab.checked_sub(1).and_then(|at| systems.get(at).copied());
        (0..self.library.games.len())
            .filter(|&at| only.is_none_or(|s| self.library.games[at].system == s))
            .collect()
    }

    fn chosen_game(&self) -> Option<&Entry> {
        self.visible().get(self.chosen).map(|&at| &self.library.games[at])
    }

    /// Says something in the bottom bar for a few seconds.
    pub fn say(&mut self, what: impl Into<String>) {
        self.said = Some((what.into(), Instant::now()));
        self.changed = true;
    }

    /// Goes back to the library after a game, and keeps that it was played.
    pub fn back_from(&mut self, play: &Play, failed: Option<String>) {
        self.playing = None;
        self.library.pause(false);
        if let Some(why) = failed {
            self.say(format!("{} did not start: {why}", play.name));
        }
        self.changed = true;
    }

    fn select(&mut self, at: usize) {
        let count = self.visible().len();
        if count == 0 {
            return;
        }
        self.chosen = at.min(count - 1);
        // The chosen one is seen.
        let (rows, columns) = self.seen;
        let row = (self.chosen / columns.max(1)) as f32;
        if row < self.top {
            self.top = row;
        } else if row >= self.top + rows as f32 {
            self.top = row + 1.0 - rows as f32;
        }
        self.changed = true;
    }

    fn move_by(&mut self, by: isize) {
        let count = self.visible().len() as isize;
        if count == 0 {
            return;
        }
        let at = (self.chosen as isize + by).clamp(0, count - 1);
        self.select(at as usize);
    }

    fn change_tab(&mut self, forward: bool) {
        let tabs = self.systems().len() + 1;
        // The game that was chosen stays chosen when it is in the new tab.
        let path = self.chosen_game().map(|g| g.path.clone());
        self.tab = if forward { (self.tab + 1) % tabs } else { (self.tab + tabs - 1) % tabs };
        self.top = 0.0;
        let at = path.and_then(|path| {
            self.visible().iter().position(|&at| self.library.games[at].path == path)
        });
        self.chosen = 0;
        self.select(at.unwrap_or(0));
    }

    fn play_chosen(&mut self) -> Flow {
        let Some(game) = self.chosen_game() else { return Flow::Stay };
        let play = Play { system: game.system, path: game.path.clone(), name: game.name() };
        self.library.played(&play.path);
        self.library.pause(true);
        self.playing = Some(play.name.clone());
        self.changed = true;
        match &self.launch {
            Launch::Leave => {
                self.play = Some(play);
                Flow::Leave
            }
            Launch::Spawn(program) => {
                self.spawn(program.clone(), play);
                Flow::Stay
            }
        }
    }

    /// Plays a game in another process of this program, and wakes the home screen when it ends.
    fn spawn(&mut self, program: PathBuf, play: Play) {
        let mut command = std::process::Command::new(program);
        command.arg("--play").arg(SYSTEMS[play.system].folder).arg(&play.path);
        let (ended, waker) = (self.ended.clone(), self.waker.clone());
        let spawned = command.spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(e) => {
                self.back_from(&play, Some(e.to_string()));
                return;
            }
        };
        std::thread::spawn(move || {
            let failed = match child.wait() {
                Ok(status) if status.success() => None,
                Ok(status) => Some(match status.code() {
                    Some(1) => "the game did not start".to_owned(),
                    Some(3) => "the game stopped with an error".to_owned(),
                    _ => format!("it ended with {status}"),
                }),
                Err(e) => Some(e.to_string()),
            };
            *ended.lock().unwrap_or_else(PoisonError::into_inner) = Some((play, failed));
            waker.wake();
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
        let content = Rect::new(0.0, top_bar, size.0, size.1 - top_bar - bottom_bar);
        if self.library.games.is_empty() {
            self.draw_empty(canvas, content, u);
        } else {
            match self.layout {
                Layout::List => self.draw_list(canvas, content, u),
                Layout::Tiles => self.draw_tiles(canvas, content, u),
            }
        }
        self.draw_bottom(canvas, Rect::new(0.0, size.1 - bottom_bar, size.0, bottom_bar), u);
    }

    fn draw_tabs(&mut self, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
        let baseline = bar.y + bar.h / 2.0 + 9.0 * u;
        let mut x = 24.0 * u;
        x += self.text.draw(canvas, (x, baseline), "emuforge", 26.0 * u, Face::Bold, TEXT);
        x += 28.0 * u;
        let systems = self.systems();
        let total = self.library.games.len();
        let mut tabs = vec![(format!("All  {total}"), None)];
        for &system in &systems {
            let count = self.library.games.iter().filter(|g| g.system == system).count();
            tabs.push((format!("{}  {count}", SYSTEMS[system].label), Some(system)));
        }
        for (at, (label, system)) in tabs.into_iter().enumerate() {
            let width = self.text.width(&label, 17.0 * u, Face::Bold) + 28.0 * u;
            let pill = Rect::new(x, bar.y + 14.0 * u, width, bar.h - 28.0 * u);
            let colour = system.map_or(Rgba::hex(0x55606e), |s| COLOURS[s]);
            if at == self.tab {
                canvas.rounded(pill, pill.h / 2.0, colour);
            }
            let ink = if at == self.tab { Rgba::hex(0xffffff) } else { DIM };
            self.text.draw(
                canvas,
                (x + 14.0 * u, baseline - 2.0 * u),
                &label,
                17.0 * u,
                Face::Bold,
                ink,
            );
            self.hits.push((pill, Hit::Tab(at)));
            x += width + 8.0 * u;
        }
    }

    fn draw_bottom(&mut self, canvas: &mut Canvas<'_>, bar: Rect, u: f32) {
        canvas.fill(bar, PANEL);
        let baseline = bar.y + bar.h / 2.0 + 6.0 * u;
        let size = 15.0 * u;
        if self.said.as_ref().is_some_and(|(_, at)| at.elapsed() >= SAID) {
            self.said = None;
        }
        let said = self.said.as_ref().map(|(said, _)| said.clone());
        let left = if let Some(playing) = &self.playing {
            format!("Playing {playing}")
        } else if let Some(said) = said {
            said
        } else if self.touch {
            "Tap a game to play it    Drag to scroll".to_owned()
        } else {
            let view = if self.layout == Layout::List { "Tiles" } else { "List" };
            format!("A  Play      Y  {view}      L1  R1  Systems")
        };
        let fitted = self.text.fit(&left, size, Face::Regular, bar.w * 0.7);
        self.text.draw(canvas, (24.0 * u, baseline), &fitted, size, Face::Regular, DIM);
        if self.library.is_working() {
            let (all, done) = self.library.working;
            let status = format!("Identifying {done} of {all}");
            let width = self.text.width(&status, size, Face::Regular);
            self.text.draw(
                canvas,
                (bar.w - width - 24.0 * u, baseline),
                &status,
                size,
                Face::Regular,
                DIM,
            );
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
            let game = &self.library.games[at];
            let colour = COLOURS[game.system];
            if line == self.chosen {
                canvas.rounded(row, 10.0 * u, RAISED);
                canvas.rounded(
                    Rect::new(row.x, row.y + 10.0 * u, 4.0 * u, row.h - 20.0 * u),
                    2.0 * u,
                    colour,
                );
            }
            let name = self.text.fit(&game.name(), 20.0 * u, Face::Regular, row.w - 36.0 * u);
            self.text.draw(
                canvas,
                (row.x + 18.0 * u, row.y + 25.0 * u),
                &name,
                20.0 * u,
                Face::Regular,
                TEXT,
            );
            let mut under = SYSTEMS[game.system].label.to_owned();
            let tags = game.tags();
            if !tags.is_empty() {
                under = format!("{under}  ·  {tags}");
            }
            let under = self.text.fit(&under, 14.0 * u, Face::Regular, row.w - 36.0 * u);
            self.text.draw(
                canvas,
                (row.x + 18.0 * u, row.y + 45.0 * u),
                &under,
                14.0 * u,
                Face::Regular,
                DIM,
            );
            self.hits.push((row, Hit::Game(line)));
        }
        canvas.unclip();
        let panel =
            Rect::new(list.x + list.w + 16.0 * u, list.y, area.w - list.w - 48.0 * u, list.h);
        self.draw_details(canvas, panel, u);
    }

    /// A card for a game that has no picture: its name on its system's colour.
    fn draw_card(&mut self, canvas: &mut Canvas<'_>, card: Rect, game: &Entry, u: f32, big: bool) {
        let colour = COLOURS[game.system];
        canvas.rounded(card, 12.0 * u, colour.alpha(48));
        canvas.rounded(Rect::new(card.x, card.y, card.w, 6.0 * u), 3.0 * u, colour);
        let size = if big { 34.0 * u } else { 17.0 * u };
        let lines = self.text.wrap(
            &game.name(),
            size,
            Face::Bold,
            card.w - 24.0 * u,
            if big { 3 } else { 4 },
        );
        let line_h = size * 1.25;
        let mut y = card.y + card.h / 2.0 - line_h * lines.len() as f32 / 2.0 + size * 0.9;
        for line in lines {
            self.text.draw_centred(
                canvas,
                (card.x + card.w / 2.0, y),
                &line,
                size,
                Face::Bold,
                TEXT,
            );
            y += line_h;
        }
        let label = SYSTEMS[game.system].label;
        let small = if big { 16.0 * u } else { 12.0 * u };
        self.text.draw_centred(
            canvas,
            (card.x + card.w / 2.0, card.y + card.h - small),
            label,
            small,
            Face::Bold,
            colour,
        );
    }

    fn draw_details(&mut self, canvas: &mut Canvas<'_>, panel: Rect, u: f32) {
        canvas.rounded(panel, 14.0 * u, PANEL);
        let Some(game) = self.chosen_game().cloned() else { return };
        let inner = panel.inset(20.0 * u);
        let card = Rect::new(inner.x, inner.y, inner.w, (inner.h * 0.42).min(inner.w * 0.56));
        self.draw_card(canvas, card, &game, u, true);
        let mut y = card.y + card.h + 40.0 * u;
        for line in self.text.wrap(&game.name(), 28.0 * u, Face::Bold, inner.w, 2) {
            self.text.draw(canvas, (inner.x, y), &line, 28.0 * u, Face::Bold, TEXT);
            y += 34.0 * u;
        }
        y += 6.0 * u;
        let mut facts: Vec<(&str, String)> = vec![("System", SYSTEMS[game.system].name.to_owned())];
        if let Some(title) = game.title.filter(|t| !t.publisher.is_empty()) {
            facts.push(("Publisher", title.publisher.to_owned()));
        }
        let tags = game.tags();
        if !tags.is_empty() {
            facts.push(("Release", tags));
        }
        if let Some(identity) = &game.identity {
            if let Some(label) =
                identity.label.as_ref().filter(|l| !l.eq_ignore_ascii_case(&game.name()))
            {
                facts.push(("It says", label.clone()));
            }
            if let Some(serial) = &identity.serial {
                facts.push(("Serial", serial.clone()));
            }
            if let Some(region) = identity.region.as_ref().filter(|_| game.tags().is_empty()) {
                facts.push(("Regions", region.clone()));
            }
        }
        if game.plays > 0 {
            let when = game.played.map(ago).unwrap_or_default();
            let times =
                if game.plays == 1 { "once".to_owned() } else { format!("{} times", game.plays) };
            facts.push(("Played", format!("{times}, {when}")));
        }
        let file = game.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        facts.push(("File", format!("{file}  ({})", bytes(game.size))));
        if let Some(why) = &game.failed {
            facts.push(("Not read", why.clone()));
        }
        let label_w = 110.0 * u;
        let size = 16.0 * u;
        for (label, value) in facts {
            if y > inner.y + inner.h {
                break;
            }
            self.text.draw(canvas, (inner.x, y), label, size, Face::Regular, DIM);
            let value = self.text.fit(&value, size, Face::Regular, inner.w - label_w);
            self.text.draw(canvas, (inner.x + label_w, y), &value, size, Face::Regular, TEXT);
            y += 26.0 * u;
        }
    }

    fn draw_tiles(&mut self, canvas: &mut Canvas<'_>, area: Rect, u: f32) {
        let shown = self.visible();
        let inner = area.inset(16.0 * u);
        let gap = 14.0 * u;
        let columns = (((inner.w + gap) / (180.0 * u + gap)).floor() as usize).max(1);
        let tile_w = (inner.w - gap * (columns as f32 - 1.0)) / columns as f32;
        let tile_h = tile_w * 1.3;
        let rows = (((inner.h + gap) / (tile_h + gap)).floor() as usize).max(1);
        self.seen = (rows, columns);
        let all_rows = shown.len().div_ceil(columns);
        self.top = self.top.clamp(0.0, all_rows.saturating_sub(rows) as f32);
        canvas.clip(inner);
        let first = self.top.floor() as usize;
        let offset = (self.top - first as f32) * (tile_h + gap);
        for (at, &game_at) in
            shown.iter().enumerate().skip(first * columns).take((rows + 1) * columns)
        {
            let (row, column) = (at / columns - first, at % columns);
            let tile = Rect::new(
                inner.x + column as f32 * (tile_w + gap),
                inner.y + row as f32 * (tile_h + gap) - offset,
                tile_w,
                tile_h,
            );
            let game = self.library.games[game_at].clone();
            canvas.rounded(tile, 12.0 * u, PANEL);
            self.draw_card(canvas, tile.inset(6.0 * u), &game, u, false);
            if at == self.chosen {
                canvas.outline(tile, 12.0 * u, 3.0 * u, COLOURS[game.system]);
            }
            self.hits.push((tile, Hit::Game(at)));
        }
        canvas.unclip();
    }
}

/// How long ago a time was, in words.
fn ago(then: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let days = (now - then).max(0) / 86_400;
    match days {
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
        self.waker = waker.clone();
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
    }

    fn press(&mut self, button: Button) -> Flow {
        if self.playing.is_some() {
            return Flow::Stay;
        }
        self.touch = false;
        let (rows, columns) = self.seen;
        let (across, down) = match self.layout {
            Layout::List => (0, 1),
            Layout::Tiles => (1, columns as isize),
        };
        match button {
            Button::Up => self.move_by(-down),
            Button::Down => self.move_by(down),
            Button::Left if across > 0 => self.move_by(-across),
            Button::Right if across > 0 => self.move_by(across),
            Button::Left | Button::L2 => self.move_by(-(rows as isize * down)),
            Button::Right | Button::R2 => self.move_by(rows as isize * down),
            Button::L1 => self.change_tab(false),
            Button::R1 => self.change_tab(true),
            Button::North | Button::Select => {
                self.layout =
                    if self.layout == Layout::List { Layout::Tiles } else { Layout::List };
                let chosen = self.chosen;
                self.top = 0.0;
                self.changed = true;
                // The rows and columns of the new view are known once it is drawn.
                self.seen = (1, 1);
                self.select(chosen);
            }
            Button::South | Button::Start => return self.play_chosen(),
            // Nothing closes the app by a button that is pressed so often in games.
            Button::East | Button::West => {}
        }
        Flow::Stay
    }

    fn point(&mut self, at: (f64, f64), how: Point) -> Flow {
        if self.playing.is_some() {
            return Flow::Stay;
        }
        self.touch = how == Point::Touch;
        let at = (at.0 as f32, at.1 as f32);
        let Some(&(_, hit)) = self.hits.iter().find(|(rect, _)| rect.contains(at)) else {
            return Flow::Stay;
        };
        match hit {
            Hit::Tab(tab) => {
                self.tab = tab;
                self.top = 0.0;
                self.chosen = 0;
                self.select(0);
            }
            Hit::Game(line) => {
                let again = line == self.chosen;
                self.select(line);
                if how != Point::Click || again {
                    return self.play_chosen();
                }
            }
        }
        self.changed = true;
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
        let ended = self.ended.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some((play, failed)) = ended {
            self.back_from(&play, failed);
        }
        // A game that moved in the list stays chosen.
        let path = self.chosen_game().map(|g| g.path.clone());
        if self.library.take_found() {
            if let Some(path) = path
                && let Some(at) =
                    self.visible().iter().position(|&at| self.library.games[at].path == path)
            {
                self.chosen = at;
            }
            self.changed = true;
        }
        Flow::Stay
    }

    fn next(&self) -> Option<Instant> {
        // The bottom bar's message goes away.
        self.said.as_ref().map(|(_, at)| *at + SAID).filter(|at| *at > Instant::now())
    }
}
