//! **The live co-op rooms of the servers that this device knows**: the red light on the home screen
//! that says there are some, and the screen that it opens, where a person asks to come in. The app
//! and the page in a browser share it: they tell it what the servers say ([`Rooms::came`]) and do
//! what is chosen ([`Rooms::take_asks`]).

use std::time::Duration;

use forge_app::clock::Instant;
use forge_app::shell::Button;
use serde::{Deserialize, Serialize};

use crate::SYSTEMS;
use crate::draw::{Canvas, Face, Rect, Rgba};
use crate::home::{Hit, Home};
use crate::icons::ui;
use crate::library::Entry;
use crate::mobile::FrameMetrics;
use crate::style::{draw_button, draw_focus_ring, flow};
use crate::theme::UiStyle;

/// How long the light is bright, and then dark.
const BLINK: Duration = Duration::from_millis(900);
/// How often the screen says again how long the rooms run.
const MINUTES: Duration = Duration::from_secs(30);
/// The light's red, bright and dark. White is read on both.
const RED: Rgba = Rgba(0xd4, 0x1f, 0x30, 255);
const RED_DARK: Rgba = Rgba(0x84, 0x12, 0x1e, 255);
const WHITE: Rgba = Rgba(255, 255, 255, 255);

/// A live room, as a server lists it for this person (`GET /api/rooms`, and its `rooms` event).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Room {
    /// The room.
    pub id: String,
    /// Its game's id on the server.
    pub game_id: String,
    /// Its game.
    pub title: String,
    /// The game's system, by its folder.
    pub system: String,
    /// Its host's name.
    pub host: String,
    /// How many seats are held.
    pub players: usize,
    /// How many seats there are.
    pub seats: usize,
    /// How many people are in it.
    pub people: usize,
    /// How many of them only watch.
    pub viewers: usize,
    /// Whether it holds no more people.
    pub full: bool,
    /// What this person already is in it (`host`, `player` or `viewer`): they come back to it
    /// without asking.
    pub yours: Option<String>,
    /// For how many seconds it ran when it was listed.
    pub running_for: u64,
    /// Whether everyone who is signed in sees it.
    pub listed: bool,
    /// Whether they come in without asking.
    pub open: bool,
    /// Whether its game waits for its host, whose connection was lost.
    pub paused: bool,
}

/// Whether there is a connection to a server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    /// Not yet.
    #[default]
    Connecting,
    /// Yes.
    Open,
    /// It ended, or could not be made. It is tried again.
    Lost,
}

/// A server, and its rooms.
#[derive(Clone, Debug)]
struct Source {
    id: String,
    name: String,
    line: Line,
    rooms: Vec<Room>,
    came: Instant,
}

/// What someone asked of a room, and how that goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asking {
    /// There is no answer yet: what is shown meanwhile.
    Waiting(String),
    /// They are not in, and why.
    Said(String),
    /// The server of an invitation shows a certificate that nobody vouches for.
    Certificate {
        /// The server's address.
        server: String,
        /// The certificate's SHA-256, in hex.
        sha256: String,
    },
}

/// What the person chose, for the app or the page to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "action")]
pub enum Ask {
    /// To come into a room.
    #[serde(rename = "rooms_join")]
    Join {
        /// The server's id in the settings. Empty in the page.
        server: String,
        /// The room.
        room: String,
        /// Its game's name.
        title: String,
        /// `player` or `viewer`; nothing to come back.
        wants: Option<&'static str>,
    },
    /// To come in by a link that they have.
    #[serde(rename = "rooms_link")]
    Link,
    /// Not to wait any longer.
    #[serde(rename = "rooms_cancel")]
    Cancel,
    /// To trust the certificate that was asked about.
    #[serde(rename = "rooms_trust")]
    Trust,
}

/// What can be pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomsHit {
    /// The light, which opens the screen.
    Light,
    /// Ask to play in a room, by its place in the list.
    Play(usize),
    /// Ask to watch it.
    Watch(usize),
    /// Go back into it.
    Return(usize),
    /// Come in by a link.
    Link,
    /// Pair with a server.
    Pair,
    /// Trust the certificate.
    Trust,
    /// Stop waiting, or put away what was said.
    Dismiss,
    /// Close the screen.
    Close,
    /// Beside the screen.
    Outside,
    /// The screen itself.
    Panel,
}

/// The screen while it is open.
#[derive(Clone, Copy, Debug, Default)]
struct Screen {
    /// What is chosen: a line of [`Rooms::stops`], and a place in it.
    at: (usize, usize),
    /// How far the list is scrolled, and can be.
    scroll: f32,
    most: f32,
    /// Whether the list is to show what is chosen.
    follow: bool,
}

/// See the module.
#[derive(Debug)]
pub struct Rooms {
    sources: Vec<Source>,
    screen: Option<Screen>,
    asking: Option<Asking>,
    asks: Vec<Ask>,
    /// Whether the light is bright now, and when it turns.
    bright: bool,
    turns: Instant,
    /// When the screen was drawn for its times last.
    minute: Instant,
    /// Something else is over the home screen: the light does not blink under it.
    pub still: bool,
    /// Whether the light was drawn in the last frame.
    pub(crate) lit: bool,
    /// Where it is a strip of its own, as on a phone held upright.
    strip: Option<Rect>,
    /// Where a room's game is in the library, with how many games that had when it was looked for.
    found: std::collections::HashMap<String, (usize, Option<usize>)>,
}

impl Default for Rooms {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            sources: Vec::new(),
            screen: None,
            asking: None,
            asks: Vec::new(),
            bright: true,
            turns: now,
            minute: now,
            still: false,
            lit: false,
            strip: None,
            found: std::collections::HashMap::new(),
        }
    }
}

impl Rooms {
    fn source(&mut self, id: &str, name: &str) -> &mut Source {
        let at = self.sources.iter().position(|s| s.id == id).unwrap_or_else(|| {
            self.sources.push(Source {
                id: id.to_owned(),
                name: name.to_owned(),
                line: Line::default(),
                rooms: Vec::new(),
                came: Instant::now(),
            });
            self.sources.len() - 1
        });
        name.clone_into(&mut self.sources[at].name);
        &mut self.sources[at]
    }

    /// This device knows a server, of which nothing was heard yet. Whether that is new.
    pub fn known(&mut self, server: &str, name: &str) -> bool {
        let before = self.sources.len();
        self.source(server, name);
        self.sources.len() != before
    }

    /// **A server's list of rooms came**, which is all of them. Whether something is another now.
    pub fn came(&mut self, server: &str, name: &str, rooms: Vec<Room>) -> bool {
        let chosen = self.chosen_room();
        let source = self.source(server, name);
        source.came = Instant::now();
        let new = source.rooms != rooms || source.line != Line::Open;
        source.line = Line::Open;
        source.rooms = rooms;
        if new {
            self.keep_chosen(chosen);
        }
        new
    }

    /// Whether there is a connection to a server. Its rooms are not known without one.
    pub fn connected(&mut self, server: &str, name: &str, line: Line) -> bool {
        let chosen = self.chosen_room();
        let source = self.source(server, name);
        // The list is what says that a new connection works.
        if source.line == line || (line == Line::Connecting && source.line == Line::Lost) {
            return false;
        }
        source.line = line;
        if line != Line::Open {
            source.rooms.clear();
        }
        self.keep_chosen(chosen);
        true
    }

    /// Only these servers are known from now on, and a page's own, which has no id.
    pub fn only(&mut self, servers: &[String]) -> bool {
        let before = self.sources.len();
        let chosen = self.chosen_room();
        self.sources.retain(|s| s.id.is_empty() || servers.contains(&s.id));
        let changed = self.sources.len() != before;
        if changed {
            self.keep_chosen(chosen);
        }
        changed
    }

    /// The rooms, with their servers: those that this person comes back to first.
    fn list(&self) -> Vec<(&Source, &Room)> {
        let all = || self.sources.iter().flat_map(|s| s.rooms.iter().map(move |r| (s, r)));
        let (mut yours, others): (Vec<_>, Vec<_>) = all().partition(|(_, r)| r.yours.is_some());
        yours.extend(others);
        yours
    }

    /// How many rooms are live.
    pub fn live(&self) -> usize {
        self.sources.iter().map(|s| s.rooms.len()).sum()
    }

    /// Whether the screen is open.
    pub fn open(&self) -> bool {
        self.screen.is_some()
    }

    /// Opens the screen.
    pub fn show(&mut self) {
        self.minute = Instant::now();
        self.screen.get_or_insert(Screen { follow: true, ..Screen::default() });
    }

    /// How what was asked goes. The screen opens for it.
    pub fn told(&mut self, asking: Option<Asking>) {
        if asking.is_some() {
            self.show();
        }
        self.asking = asking;
        self.start_at_top();
    }

    /// Whether an answer is waited for.
    pub fn waits(&self) -> bool {
        matches!(self.asking, Some(Asking::Waiting(_)))
    }

    /// They are in a room, or something else is played: the screen goes.
    pub fn left(&mut self) {
        self.screen = None;
        self.asking = None;
    }

    /// What was chosen since the last call.
    pub fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// Whether something was chosen that nobody took yet.
    pub fn asks(&self) -> bool {
        !self.asks.is_empty()
    }

    fn start_at_top(&mut self) {
        if let Some(screen) = &mut self.screen {
            screen.at = (0, 0);
            screen.follow = true;
        }
    }

    fn chosen_room(&self) -> Option<String> {
        let screen = self.screen?;
        let (RoomsHit::Play(at) | RoomsHit::Watch(at) | RoomsHit::Return(at)) =
            *self.stops().get(screen.at.0)?.first()?
        else {
            return None;
        };
        self.list().get(at).map(|(_, room)| room.id.clone())
    }

    /// The list is another one: the same room stays chosen, if it is still there.
    fn keep_chosen(&mut self, room: Option<String>) {
        let Some(mut screen) = self.screen else { return };
        let stops = self.stops();
        let list = self.list();
        let same = room.and_then(|id| {
            stops.iter().position(|line| {
                matches!(line.first(), Some(RoomsHit::Play(at) | RoomsHit::Watch(at) | RoomsHit::Return(at))
                    if list.get(*at).is_some_and(|(_, room)| room.id == id))
            })
        });
        screen.at.0 = same.unwrap_or(screen.at.0).min(stops.len().saturating_sub(1));
        screen.at.1 = screen.at.1.min(stops[screen.at.0].len().saturating_sub(1));
        self.screen = Some(screen);
    }

    /// What can be chosen, line by line. The last line is always there.
    fn stops(&self) -> Vec<Vec<RoomsHit>> {
        let mut lines = Vec::new();
        match &self.asking {
            Some(Asking::Certificate { .. }) => {
                lines.push(vec![RoomsHit::Trust, RoomsHit::Dismiss]);
            }
            Some(_) => lines.push(vec![RoomsHit::Dismiss]),
            None => {}
        }
        // One at a time: the others are only looked at while an answer is waited for.
        if !matches!(self.asking, Some(Asking::Waiting(_) | Asking::Certificate { .. })) {
            for (at, (_, room)) in self.list().into_iter().enumerate() {
                let line = Self::offers(at, room);
                if !line.is_empty() {
                    lines.push(line);
                }
            }
        }
        let mut foot = vec![RoomsHit::Link, RoomsHit::Close];
        if self.sources.is_empty() {
            foot.insert(0, RoomsHit::Pair);
        }
        lines.push(foot);
        lines
    }

    fn offers(at: usize, room: &Room) -> Vec<RoomsHit> {
        if room.yours.is_some() {
            vec![RoomsHit::Return(at)]
        } else if room.full {
            Vec::new()
        } else if room.seats > 0 && room.players >= room.seats {
            vec![RoomsHit::Watch(at)]
        } else {
            vec![RoomsHit::Play(at), RoomsHit::Watch(at)]
        }
    }

    fn chosen(&self) -> Option<RoomsHit> {
        let (line, place) = self.screen?.at;
        self.stops().get(line)?.get(place).copied()
    }

    /// A button of a gamepad, or its key. Whether a server is to be paired with.
    pub fn press(&mut self, button: Button) -> bool {
        let stops = self.stops();
        let Some(screen) = &mut self.screen else { return false };
        let (line, place) = &mut screen.at;
        *line = (*line).min(stops.len() - 1);
        match button {
            Button::Up => *line = line.saturating_sub(1),
            Button::Down => *line = (*line + 1).min(stops.len() - 1),
            Button::Left => *place = place.saturating_sub(1),
            Button::Right => *place += 1,
            Button::South => {
                return self.chosen().is_some_and(|hit| self.hit(hit));
            }
            // Back takes one step: from waiting to the list, and from the list home.
            Button::East if self.asking.is_some() => return self.hit(RoomsHit::Dismiss),
            Button::East | Button::Start => return self.hit(RoomsHit::Close),
            _ => {}
        }
        *place = (*place).min(stops[*line].len() - 1);
        screen.follow = true;
        false
    }

    /// Something was pressed. Whether a server is to be paired with.
    pub fn hit(&mut self, hit: RoomsHit) -> bool {
        match hit {
            RoomsHit::Light => self.show(),
            RoomsHit::Play(at) | RoomsHit::Watch(at) | RoomsHit::Return(at) => {
                let Some((source, room)) = self.list().get(at).copied() else { return false };
                let wants = match hit {
                    RoomsHit::Play(_) => Some("player"),
                    RoomsHit::Watch(_) => Some("viewer"),
                    _ => None,
                };
                let ask = Ask::Join {
                    server: source.id.clone(),
                    room: room.id.clone(),
                    title: room.title.clone(),
                    wants,
                };
                let says = if wants.is_none() || room.open {
                    crate::i18n::t("room.coming_in").to_owned()
                } else {
                    format!("Asking {}...", room.host)
                };
                self.asks.push(ask);
                self.told(Some(Asking::Waiting(says)));
            }
            RoomsHit::Link => self.asks.push(Ask::Link),
            RoomsHit::Trust => {
                self.asks.push(Ask::Trust);
                self.told(Some(Asking::Waiting(crate::i18n::t("room.coming_in").into())));
            }
            RoomsHit::Dismiss => {
                if self.waits() {
                    self.asks.push(Ask::Cancel);
                }
                self.told(None);
            }
            RoomsHit::Pair => {
                self.left();
                return true;
            }
            // A click beside the screen is no answer to what is asked there.
            RoomsHit::Outside if self.asking.is_some() => {}
            RoomsHit::Close | RoomsHit::Outside => {
                if self.waits() {
                    self.asks.push(Ask::Cancel);
                }
                self.left();
            }
            RoomsHit::Panel => {}
        }
        false
    }

    /// Scrolls the list.
    pub fn scroll(&mut self, by: f32) {
        if let Some(screen) = &mut self.screen {
            screen.scroll = (screen.scroll + by).clamp(0.0, screen.most);
            screen.follow = false;
        }
    }

    /// Whether the light blinks: it is seen, and nothing is over it.
    fn blinks(&self) -> bool {
        self.lit && !self.still && self.screen.is_none()
    }

    /// The time went on. Whether something looks different now.
    pub fn turn(&mut self, now: Instant) -> bool {
        if self.blinks() && now >= self.turns {
            self.bright = !self.bright;
            self.turns = now + BLINK;
            return true;
        }
        if self.screen.is_some() && self.live() > 0 && now >= self.minute + MINUTES {
            self.minute = now;
            return true;
        }
        false
    }

    /// When [`Rooms::turn`] has something to do. Never while no room is live.
    pub fn next(&self) -> Option<Instant> {
        if self.blinks() {
            Some(self.turns)
        } else {
            (self.screen.is_some() && self.live() > 0).then(|| self.minute + MINUTES)
        }
    }

    /// What the screen says while there is no room to show: a line, and a smaller one.
    fn nothing(&self) -> (String, String) {
        let names = |line: Line| {
            let of: Vec<&str> = (self.sources.iter())
                .filter(|s| s.line == line && !s.name.is_empty())
                .map(|s| s.name.as_str())
                .collect();
            if of.is_empty() { "The server".to_owned() } else { of.join(" and ") }
        };
        if self.sources.is_empty() {
            let (one, more) = (
                "Rooms are on a server",
                "Pair with one to see who plays there, or come in by a link that someone gave you.",
            );
            (one.into(), more.into())
        } else if self.sources.iter().any(|s| s.line == Line::Open) {
            let (one, more) = (
                "Nobody is playing together right now",
                "Start a game with Co-op, and the others see your room here.",
            );
            (one.into(), more.into())
        } else if self.sources.iter().any(|s| s.line == Line::Lost) {
            let one = format!("{} cannot be reached", names(Line::Lost));
            (one, "It is tried again by itself. Rooms show here once it answers.".into())
        } else {
            (format!("Connecting to {}...", names(Line::Connecting)), String::new())
        }
    }
}

/// How long a room runs, in words.
fn runs_for(seconds: u64) -> String {
    match seconds / 60 {
        0 => crate::i18n::t("room.just_started").into(),
        minutes @ 1..60 => format!("{minutes} min"),
        minutes => format!("{} h {} min", minutes / 60, minutes % 60),
    }
}

/// Who is in a room, in words.
fn who_is_in(room: &Room) -> String {
    if room.paused && room.people == 0 {
        return "Paused where you left it, for five minutes".into();
    }
    let watching = match room.viewers {
        0 => String::new(),
        n => format!("  ·  {n} watching"),
    };
    let free = room.seats.saturating_sub(room.players);
    let free = match (room.full, free) {
        (true, _) => "the room is full".to_owned(),
        (_, 0) => "every seat is taken".to_owned(),
        (_, 1) => "1 seat free".to_owned(),
        (_, n) => format!("{n} seats free"),
    };
    format!("{} playing{watching}  ·  {free}", room.players)
}

/// The server, the room and the token of **a room's link** (`<server>/#room=<id>&invite=<token>`).
pub fn parse_link(text: &str) -> Option<(String, String, String)> {
    let text = text.trim();
    let (server, rest) = text.split_once('#')?;
    let server = server.split('?').next()?.trim_end_matches('/');
    if !(server.starts_with("https://") || server.starts_with("http://")) || server.len() > 512 {
        return None;
    }
    let value = |name: &str| {
        let found = rest.split('&').find_map(|part| part.strip_prefix(name)?.strip_prefix('='))?;
        // Both go into an address as they are.
        let plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        (!found.is_empty() && found.len() <= 128 && found.chars().all(plain))
            .then(|| found.to_owned())
    };
    Some((server.to_owned(), value("room")?, value("invite")?))
}

/// The word and the number of the light.
fn light_says(rooms: &Rooms) -> String {
    format!("LIVE {}", rooms.live())
}

/// Whether the home screen shows the light: there are live rooms, multiplayer is allowed, and nothing is played.
fn shows(home: &Home) -> bool {
    home.allows_multiplayer()
        && home.rooms.live() > 0
        && home.playing.is_none()
        && !home.picker_open()
}

/// A record button: a dot in a ring, which is empty while the light is dark.
fn draw_dot(canvas: &mut Canvas<'_>, (x, y): (f32, f32), radius: f32, bright: bool) {
    canvas.ring((x, y), radius, (radius * 0.24).max(1.5), WHITE);
    if bright {
        canvas.circle((x, y), radius * 0.52, WHITE);
    }
}

/// **The light in a header**: what is left of `right` when it is drawn, in the middle of a bar at
/// `middle`, `h` high. Draws nothing where no room is live, or where it is a strip of its own.
pub(crate) fn draw_light(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    right: f32,
    middle: f32,
    h: f32,
    u: f32,
) -> f32 {
    if !shows(home) || home.rooms.strip.is_some() {
        return right;
    }
    let says = light_says(&home.rooms);
    let size = (h * 0.38).max(12.0 * u);
    let dot = h * 0.24;
    let width = home.text.width(&says, size, Face::Bold) + dot * 2.0 + 27.0 * u;
    let place = Rect::new(right - width, middle - h * 0.5, width, h);
    draw_pill(home, canvas, place, &says, size, dot, u);
    home.hits.push((place, Hit::Rooms(RoomsHit::Light)));
    home.rooms.lit = true;
    place.x - 8.0 * u
}

fn draw_pill(
    home: &mut Home,
    canvas: &mut Canvas<'_>,
    place: Rect,
    says: &str,
    size: f32,
    dot: f32,
    u: f32,
) {
    let theme = home.theme;
    let radius = match theme.style {
        UiStyle::Deck => place.h * 0.5,
        UiStyle::Kart => 6.0 * u,
        UiStyle::Folio => 7.0 * u,
        UiStyle::Forge01 => 0.0,
    };
    let bright = home.rooms.bright;
    canvas.rounded(place, radius, if bright { RED } else { RED_DARK });
    if home.focus == crate::home::FocusZone::Live {
        draw_focus_ring(canvas, place, radius, theme.colours.text, &theme, u);
    }
    let y = place.y + place.h * 0.5;
    draw_dot(canvas, (place.x + 10.0 * u + dot, y), dot, bright);
    let at = (place.x + 17.0 * u + dot * 2.0, y + size * 0.36);
    home.text.draw(canvas, at, says, size, Face::Bold, WHITE);
}

/// On a phone held upright the headers have no room for the light: it is a strip above them, as
/// wide as the screen. Gives what is left for the home screen.
pub(crate) fn reserve_strip(home: &mut Home, mut fm: FrameMetrics) -> FrameMetrics {
    home.rooms.lit = false;
    home.rooms.strip = None;
    if fm.mobile && fm.portrait && shows(home) {
        let h = 48.0 * fm.u;
        home.rooms.strip = Some(Rect::new(fm.safe.x, fm.safe.y, fm.safe.w, h));
        fm.safe.y += h;
        fm.safe.h -= h;
    }
    fm
}

/// Draws the strip of [`reserve_strip`], under what else is opened over the home screen.
pub(crate) fn draw_strip(home: &mut Home, canvas: &mut Canvas<'_>, u: f32) {
    let Some(strip) = home.rooms.strip else { return };
    let c = home.theme.colours;
    let band = Rect::new(0.0, strip.y, canvas.size().0, strip.h);
    canvas.fill(band, c.panel);
    canvas.fill(Rect::new(band.x, band.y + band.h - 2.0 * u, band.w, 2.0 * u), RED);
    let says = light_says(&home.rooms);
    let (size, dot, h) = (13.5 * u, 7.5 * u, 32.0 * u);
    let width = home.text.width(&says, size, Face::Bold) + dot * 2.0 + 27.0 * u;
    let top = strip.y + (strip.h - 2.0 * u - h) * 0.5;
    draw_pill(home, canvas, Rect::new(strip.x + 8.0 * u, top, width, h), &says, size, dot, u);
    let line = match home.rooms.list().first() {
        Some((_, room)) if room.yours.as_deref() == Some("host") => {
            crate::i18n::tf("room.your_room_game", &[("game", &room.title)])
        }
        Some((_, room)) => {
            crate::i18n::tf("room.host_plays_game", &[("host", &room.host), ("game", &room.title)])
        }
        None => String::new(),
    };
    let from = strip.x + width + 18.0 * u;
    let end = strip.x + strip.w - 26.0 * u;
    let base = top + h * 0.5 + 4.8 * u;
    let line = home.text.fit(&line, 13.5 * u, Face::Bold, end - from).into_owned();
    home.text.draw(canvas, (from, base), &line, 13.5 * u, Face::Bold, c.text);
    home.text.draw(canvas, (end + 4.0 * u, base), ui::CARET_RIGHT, 14.0 * u, Face::Icons, c.dim);
    home.hits.push((strip, Hit::Rooms(RoomsHit::Light)));
    home.rooms.lit = true;
}

/// The library's entry of a room's game, when it is a game of the server that is shown.
fn entry_of(home: &mut Home, game_id: &str) -> Option<Entry> {
    let is_it = |game: &Entry| crate::remote::id_of(&game.path) == Some(game_id);
    let games = &home.library.games;
    if let Some(&(count, at)) = home.rooms.found.get(game_id)
        && count == games.len()
        && at.is_none_or(|at| is_it(&games[at]))
    {
        return at.map(|at| games[at].clone());
    }
    let at = games.iter().position(is_it);
    home.rooms.found.insert(game_id.to_owned(), (games.len(), at));
    at.map(|at| home.library.games[at].clone())
}

/// Its cover, or its system's sign.
fn draw_art(home: &mut Home, canvas: &mut Canvas<'_>, place: Rect, room: &Room, u: f32) {
    if let Some(entry) = entry_of(home, &room.game_id) {
        return crate::shells::draw_mini_thumb(home, canvas, place, &entry, 7.0 * u, u);
    }
    let c = home.theme.colours;
    let system = crate::system(&room.system);
    let colour = system.map_or(c.accent, |at| c.system(at));
    canvas.rounded(place, 7.0 * u, c.background.lerp(colour, 0.22));
    if let Some(logo) = system.and_then(|at| home.logos.systems[at].as_ref()) {
        let side = place.w.min(place.h) * 0.58;
        let (x, y) = (place.x + (place.w - side) * 0.5, place.y + (place.h - side) * 0.5);
        canvas.image(Rect::new(x, y, side, side), logo, 0.95);
    } else {
        let at = (place.x + place.w * 0.5, place.y + place.h * 0.5 + 7.0 * u);
        home.text.draw_centred(canvas, at, ui::CONTROLLER, 20.0 * u, Face::Icons, c.text);
    }
}

/// A line of a button in the screen.
fn label(hit: RoomsHit, open: bool, asking: Option<&Asking>) -> &'static str {
    match hit {
        RoomsHit::Play(_) => {
            if open {
                crate::i18n::t("common.play")
            } else {
                crate::i18n::t("room.ask_to_play")
            }
        }
        RoomsHit::Watch(_) => {
            if open {
                crate::i18n::t("room.watch")
            } else {
                crate::i18n::t("room.ask_to_watch")
            }
        }
        RoomsHit::Return(_) => crate::i18n::t("room.return"),
        RoomsHit::Link => crate::i18n::t("room.join_by_link"),
        RoomsHit::Pair => crate::i18n::t("room.pair_server"),
        RoomsHit::Trust => crate::i18n::t("room.trust_come_in"),
        RoomsHit::Dismiss if matches!(asking, Some(Asking::Said(_))) => crate::i18n::t("common.ok"),
        RoomsHit::Dismiss => crate::i18n::t("common.cancel"),
        _ => crate::i18n::t("common.close"),
    }
}

/// What a hit is, for whoever reads the screen ([`crate::inspect`]).
pub(crate) fn describe(rooms: &Rooms, hit: RoomsHit) -> String {
    let list = rooms.list();
    let of = |at: usize| list.get(at).map_or(String::new(), |(_, r)| format!(": {}", r.title));
    let open = |at: usize| list.get(at).is_some_and(|(_, r)| r.open);
    let says = |at: usize| format!("{}{}", label(hit, open(at), rooms.asking.as_ref()), of(at));
    match hit {
        RoomsHit::Light => light_says(rooms),
        RoomsHit::Play(at) | RoomsHit::Watch(at) | RoomsHit::Return(at) => says(at),
        RoomsHit::Panel => "Live Rooms".into(),
        RoomsHit::Outside => "Backdrop".into(),
        hit => label(hit, false, rooms.asking.as_ref()).into(),
    }
}

/// Whether the gamepad has this one chosen.
pub(crate) fn is_chosen(rooms: &Rooms, hit: RoomsHit) -> bool {
    rooms.chosen() == Some(hit)
}

/// **The screen of the live rooms**, over the home screen. `full` is the window, and `area` what is
/// safe to draw on.
pub(crate) fn draw(home: &mut Home, canvas: &mut Canvas<'_>, full: Rect, area: Rect, u: f32) {
    let Some(mut screen) = home.rooms.screen else { return };
    let theme = home.theme;
    let c = theme.colours;
    canvas.fill(full, c.shade);
    home.hits.push((full, Hit::Rooms(RoomsHit::Outside)));

    let touch = home.is_mobile_mode();
    let button_h = if touch { 44.0 * u } else { 36.0 * u };
    let w = (area.w - 16.0 * u).min(780.0 * u);
    let narrow = w < 600.0 * u;
    let pad = if narrow { 14.0 * u } else { 22.0 * u };
    let inner = w - pad * 2.0;
    let chosen = home.rooms.chosen();
    let asking = home.rooms.asking.clone();
    let rooms: Vec<(String, u64, Room)> = (home.rooms.list().into_iter())
        .map(|(s, r)| (s.name.clone(), r.running_for + s.came.elapsed().as_secs(), r.clone()))
        .collect();
    let several = home.rooms.sources.len() > 1;

    // What was asked, and the answer.
    let notice = asking.as_ref().map(|asking| {
        let (head, says) = match asking {
            Asking::Waiting(says) => (says.clone(), String::new()),
            Asking::Said(why) => (why.clone(), String::new()),
            Asking::Certificate { server, sha256 } => (
                format!("{server} is not known to this device"),
                format!(
                    "Nobody vouches for its certificate, as with most servers at home. Trust it if \
                     you know who sent the link. SHA-256: {}...",
                    sha256.chars().take(16).collect::<String>()
                ),
            ),
        };
        let head = home.text.wrap(&head, 15.0 * u, Face::Bold, inner - 28.0 * u, 3);
        let says = home.text.wrap(&says, 12.5 * u, Face::Regular, inner - 28.0 * u, 5);
        (head, says)
    });
    let button_w = |home: &Home, says: &str| {
        let face = if theme.style == UiStyle::Forge01 { Face::MonoBold } else { Face::Bold };
        home.text.width(says, (button_h * 0.41).clamp(12.0 * u, 15.0 * u), face) + 30.0 * u
    };
    let notice_h = notice.as_ref().map_or(0.0, |(head, says)| {
        let lines = head.len() as f32 * 21.0 + says.len() as f32 * 17.0;
        (30.0 + lines) * u + button_h + 12.0 * u
    });

    let art_h = 64.0 * u;
    let row_h = if narrow { art_h + 26.0 * u + button_h } else { art_h + 20.0 * u };
    let gap = 8.0 * u;
    let head_h = 58.0 * u;
    let foot_h = button_h + 26.0 * u;
    // What was asked stands alone where there is no room to list.
    let (wanted, least) = match (rooms.is_empty(), notice.is_some()) {
        (true, true) => (0.0, 0.0),
        (true, false) => (118.0 * u, 56.0 * u),
        (false, _) => (rooms.len() as f32 * (row_h + gap), 56.0 * u),
    };
    let most_h = (area.h - 16.0 * u).min(640.0 * u);
    let body_h = wanted.min(most_h - head_h - foot_h - notice_h).max(least);
    let h = head_h + notice_h + body_h + foot_h;
    let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
    canvas.rounded(panel, 16.0 * u, c.panel);
    canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);
    home.hits.push((panel, Hit::Rooms(RoomsHit::Panel)));

    let x = panel.x + pad;
    let head_y = panel.y + head_h * 0.5;
    canvas.circle((x + 9.0 * u, head_y), 9.0 * u, RED);
    draw_dot(canvas, (x + 9.0 * u, head_y), 5.5 * u, true);
    let at = (x + 28.0 * u, head_y + 6.8 * u);
    home.text.draw(canvas, at, crate::i18n::t("room.live_rooms"), 19.0 * u, Face::Bold, c.text);

    let mut top = panel.y + head_h;
    if let Some((head, says)) = notice {
        let card = Rect::new(x, top, inner, notice_h - 12.0 * u);
        canvas.rounded(card, 10.0 * u, c.raised);
        canvas.outline(card, 10.0 * u, 1.5 * u, c.accent);
        let mut y = card.y + 25.0 * u;
        for line in &head {
            home.text.draw(canvas, (card.x + 14.0 * u, y), line, 15.0 * u, Face::Bold, c.text);
            y += 21.0 * u;
        }
        for line in &says {
            home.text.draw(canvas, (card.x + 14.0 * u, y), line, 12.5 * u, Face::Regular, c.dim);
            y += 17.0 * u;
        }
        let mut right = card.x + card.w - 10.0 * u;
        let stops = home.rooms.stops();
        for &hit in stops[0].iter().rev() {
            let says = label(hit, false, asking.as_ref());
            let width = button_w(home, says);
            let y = card.y + card.h - button_h - 9.0 * u;
            let place = Rect::new(right - width, y, width, button_h);
            let (first, on) = (hit == RoomsHit::Trust, chosen == Some(hit));
            draw_button(canvas, &mut home.text, place, None, says, first, on, &theme, u);
            home.hits.push((place, Hit::Rooms(hit)));
            right = place.x - 10.0 * u;
        }
        top += notice_h;
    }

    let body = Rect::new(x, top, inner, body_h);
    if body_h == 0.0 {
        // Only what was asked.
    } else if rooms.is_empty() {
        let (one, more) = home.rooms.nothing();
        let middle = body.x + body.w * 0.5;
        let mut y = body.y + 40.0 * u;
        for line in home.text.wrap(&one, 16.0 * u, Face::Bold, inner, 2) {
            home.text.draw_centred(canvas, (middle, y), &line, 16.0 * u, Face::Bold, c.text);
            y += 23.0 * u;
        }
        for line in home.text.wrap(&more, 13.5 * u, Face::Regular, inner - 12.0 * u, 3) {
            home.text.draw_centred(canvas, (middle, y), &line, 13.5 * u, Face::Regular, c.dim);
            y += 19.0 * u;
        }
    } else {
        screen.most = (wanted - gap - body.h).max(0.0);
        let room_at = match chosen {
            Some(RoomsHit::Play(at) | RoomsHit::Watch(at) | RoomsHit::Return(at)) => Some(at),
            _ => None,
        };
        if let Some(at) = room_at.filter(|_| screen.follow) {
            let from = at as f32 * (row_h + gap);
            screen.scroll = screen.scroll.clamp((from + row_h - body.h).min(from), from);
        }
        screen.scroll = screen.scroll.clamp(0.0, screen.most);
        canvas.push_scroll_clip(body);
        let buttons = home.rooms.stops();
        for (at, (server, seconds, room)) in rooms.iter().enumerate() {
            let y = body.y + at as f32 * (row_h + gap) - screen.scroll;
            let row = Rect::new(body.x, y, body.w, row_h);
            if row.y + row.h < body.y || row.y > body.y + body.h {
                continue;
            }
            canvas.rounded(row, 10.0 * u, c.background);
            let art = Rect::new(row.x + 10.0 * u, row.y + 10.0 * u, art_h * 0.78, art_h);
            draw_art(home, canvas, art, room, u);

            let offers: Vec<RoomsHit> = Rooms::offers(at, room);
            // The buttons are there, but only when they can be pressed.
            let can = buttons.iter().any(|line| line.first() == offers.first() && !line.is_empty());
            let offers = if can { offers } else { Vec::new() };
            let widths: Vec<f32> =
                offers.iter().map(|&hit| button_w(home, label(hit, room.open, None))).collect();
            let from = art.x + art.w + 12.0 * u;
            let total = widths.iter().map(|w| w + 8.0 * u).sum::<f32>();
            let line_w = row.x + row.w - from - 10.0 * u - if narrow { 0.0 } else { total };

            let entry = entry_of(home, &room.game_id);
            let title = entry.map_or_else(|| room.title.clone(), |e| home.display_name(&e));
            let system = crate::system(&room.system).map_or("", |at| SYSTEMS[at].label);
            let whose = match room.yours.as_deref() {
                Some("host") => crate::i18n::t("room.your_room").to_owned(),
                _ => crate::i18n::tf("room.hosts_label", &[("host", &room.host)]),
            };
            let mut facts = format!("{whose}  ·  {}", runs_for(*seconds));
            if !system.is_empty() {
                facts = format!("{system}  ·  {facts}");
            }
            if several && !server.is_empty() {
                facts = format!("{facts}  ·  {server}");
            }
            let lines = [
                (title, 16.0, Face::Bold, c.text, 24.0),
                (facts, 13.0, Face::Regular, c.dim, 45.0),
                (who_is_in(room), 13.0, Face::Regular, c.dim, 64.0),
            ];
            for (says, size, face, colour, down) in lines {
                let says = home.text.fit(&says, size * u, face, line_w).into_owned();
                home.text.draw(canvas, (from, row.y + down * u), &says, size * u, face, colour);
            }

            let places = if narrow {
                let y = row.y + art_h + 16.0 * u;
                let each = (row.w - 20.0 * u - 8.0 * u * (offers.len().max(1) - 1) as f32)
                    / offers.len().max(1) as f32;
                let even = vec![each; offers.len()];
                flow(&even, (row.x + 10.0 * u, y), row.w - 20.0 * u, button_h, 8.0 * u).0
            } else {
                let y = row.y + (row.h - button_h) * 0.5;
                let x = row.x + row.w - 10.0 * u - (total - 8.0 * u).max(0.0);
                flow(&widths, (x, y), total + 1.0, button_h, 8.0 * u).0
            };
            for (&hit, place) in offers.iter().zip(places) {
                let says = label(hit, room.open, None);
                let first = !matches!(hit, RoomsHit::Watch(_));
                let on = chosen == Some(hit);
                draw_button(canvas, &mut home.text, place, None, says, first, on, &theme, u);
                let (y0, y1) = (place.y.max(body.y), (place.y + place.h).min(body.y + body.h));
                if y1 > y0 {
                    let seen = Rect::new(place.x, y0, place.w, y1 - y0);
                    home.hits.push((seen, Hit::Rooms(hit)));
                }
            }
        }
        canvas.pop_clip();
    }

    let foot: Vec<RoomsHit> = home.rooms.stops().pop().unwrap_or_default();
    let y = panel.y + panel.h - button_h - 13.0 * u;
    let widths: Vec<f32> =
        foot.iter().map(|&hit| button_w(home, label(hit, false, None))).collect();
    let whole = widths.iter().sum::<f32>() + 8.0 * u * (foot.len() - 1) as f32;
    // Three buttons may be more than a small phone is wide.
    let shrink = (inner / whole).min(1.0);
    let widths: Vec<f32> = widths.iter().map(|w| w * shrink).collect();
    let mut left = x;
    for (at, (&hit, width)) in foot.iter().zip(&widths).enumerate() {
        let last = at + 1 == foot.len();
        let from = if last { x + inner - width } else { left };
        let place = Rect::new(from, y, *width, button_h);
        let (first, on) = (hit == RoomsHit::Pair, chosen == Some(hit));
        draw_button(
            canvas,
            &mut home.text,
            place,
            None,
            label(hit, false, None),
            first,
            on,
            &theme,
            u,
        );
        home.hits.push((place, Hit::Rooms(hit)));
        left = place.x + width + 8.0 * u * shrink;
    }
    home.rooms.screen = Some(screen);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(id: &str, host: &str) -> Room {
        Room {
            id: id.into(),
            title: format!("Game {id}"),
            host: host.into(),
            players: 1,
            seats: 4,
            people: 1,
            ..Room::default()
        }
    }

    fn rooms(list: Vec<Room>) -> Rooms {
        let mut rooms = Rooms::default();
        rooms.came("srv-1", "Home", list);
        rooms.show();
        rooms
    }

    #[test]
    fn someone_asks_and_stops_waiting() {
        let mut rooms = rooms(vec![room("a", "Ann"), room("b", "Ben")]);
        rooms.press(Button::Down);
        rooms.press(Button::Right);
        rooms.press(Button::South);
        let ask = Ask::Join {
            server: "srv-1".into(),
            room: "b".into(),
            title: "Game b".into(),
            wants: Some("viewer"),
        };
        assert_eq!(rooms.take_asks(), [ask]);
        assert_eq!(rooms.asking, Some(Asking::Waiting("Asking Ben...".into())));
        assert_eq!(rooms.stops().len(), 2, "nothing else is asked meanwhile");
        rooms.hit(RoomsHit::Outside);
        assert!(rooms.waits(), "a click beside the screen is no answer");
        rooms.press(Button::East);
        assert_eq!(rooms.take_asks(), [Ask::Cancel]);
        assert!(rooms.open() && !rooms.waits());
        rooms.press(Button::East);
        assert!(!rooms.open() && rooms.take_asks().is_empty());
    }

    #[test]
    fn a_room_offers_only_what_is_possible() {
        let full = Room { full: true, ..room("f", "Ann") };
        let taken = Room { players: 4, ..room("t", "Ann") };
        let mine = Room { yours: Some("host".into()), full: true, ..room("m", "Me") };
        assert_eq!(Rooms::offers(0, &full), []);
        assert_eq!(Rooms::offers(0, &taken), [RoomsHit::Watch(0)]);
        assert_eq!(Rooms::offers(0, &mine), [RoomsHit::Return(0)]);
        assert!(who_is_in(&full).ends_with("the room is full"));
        assert!(who_is_in(&taken).ends_with("every seat is taken"));
        let rooms = rooms(vec![full, taken, mine]);
        assert_eq!(rooms.list()[0].1.id, "m", "what one can go back to is first");
    }

    #[test]
    fn a_server_without_news_keeps_its_rooms() {
        let mut rooms = rooms(vec![room("a", "Ann")]);
        assert!(!rooms.known("srv-1", "Home"));
        assert_eq!(rooms.live(), 1);
        assert!(rooms.connected("srv-1", "Home", Line::Lost));
        assert_eq!(rooms.live(), 0);
    }

    #[test]
    fn the_same_room_stays_chosen_when_others_come_and_go() {
        let mut rooms = rooms(vec![room("a", "Ann"), room("b", "Ben")]);
        rooms.press(Button::Down);
        assert_eq!(rooms.chosen(), Some(RoomsHit::Play(1)));
        rooms.came("srv-1", "Home", vec![room("c", "Cy"), room("a", "Ann"), room("b", "Ben")]);
        assert_eq!(rooms.chosen(), Some(RoomsHit::Play(2)));
        rooms.came("srv-1", "Home", Vec::new());
        assert_eq!(rooms.chosen(), Some(RoomsHit::Link));
        assert!(rooms.nothing().0.starts_with("Nobody"));
        rooms.connected("srv-1", "Home", Line::Lost);
        assert_eq!(rooms.nothing().0, "Home cannot be reached");
        rooms.only(&[]);
        assert_eq!(rooms.chosen(), Some(RoomsHit::Pair));
    }

    #[test]
    fn the_light_wakes_nobody_while_no_room_is_live() {
        let mut rooms = Rooms::default();
        rooms.came("srv-1", "Home", Vec::new());
        assert_eq!(rooms.next(), None);
        rooms.came("srv-1", "Home", vec![room("a", "Ann")]);
        assert_eq!(rooms.next(), None, "nor before it is drawn");
        rooms.lit = true;
        let now = Instant::now();
        assert!(rooms.turn(now), "it turns");
        assert!(!rooms.turn(now), "once");
        assert!(rooms.next().is_some_and(|at| at >= now + BLINK));
        rooms.still = true;
        assert_eq!(rooms.next(), None, "nor under something else");
    }

    #[test]
    fn a_rooms_link_is_read() {
        let link = parse_link(" https://play.example/#room=r1-x&invite=ab_C9 ");
        let want = ("https://play.example".to_owned(), "r1-x".to_owned(), "ab_C9".to_owned());
        assert_eq!(link, Some(want));
        assert!(parse_link("http://10.0.0.2:8000/emu/#invite=t&room=r").is_some());
        for bad in [
            "",
            "https://play.example/#room=r1",
            "https://play.example/#key=efk_1",
            "efk_1@https://play.example",
            "https://play.example/#room=../x&invite=t",
            "https://play.example/#room=r&invite=a%26b",
            "file:///etc/#room=r&invite=t",
        ] {
            assert_eq!(parse_link(bad), None, "{bad}");
        }
    }
}
