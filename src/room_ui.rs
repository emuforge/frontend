//! **The room over a game that several play**, laid out as SealSkin's collaboration room, in the
//! theme the person chose, the same in the app and the page.
//!
//! A bar along the bottom of the window takes its height from the game, which is fitted above it
//! ([`RoomUi::inset`]). Its strip has, in order: the games (the host's start menu), the people, the
//! stream's volume with its buttons, the box of controllers that the host drags onto people (the
//! host's), this person's own tile, a tile for each other player, and the card that turns over to
//! the two invite links. The chat is docked at its right and grows when it is written in; what is
//! said while it is closed peeks above it. A handle at the bottom hides and shows the bar.
//!
//! It draws itself into a [`Canvas`] of the window's size that starts transparent, and hears the
//! pointer, the wheel, typed text and a controller's buttons; it says nothing to the room itself.
//! What is chosen comes out as [`UiDoes`], which the app or the page carries out.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use forge_app::clock::Instant;
use forge_app::shell::{Button, Pointer};
use forge_stream::room::{FromRoom, Knock, Line, Member, Role, ToRoom};

use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::icons::ui;
use crate::meta::Stage;
use crate::room_menu::RoomView;
use crate::theme::{Colours, Theme};

/// Icons of the room that the shared set has not.
mod icon {
    pub const USERS: &str = "\u{e4d6}";
    pub const CHAT: &str = "\u{e168}";
    pub const SEND: &str = "\u{e396}";
    pub const REPLY: &str = "\u{e024}";
    pub const SPEAKER_X: &str = "\u{e45c}";
    pub const CROSSHAIR: &str = "\u{e1d6}";
}

/// How long a line peeks over the game while the chat is closed.
const PEEK_FOR: Duration = Duration::from_secs(6);
/// How often the host is reminded while someone is waiting to join.
const KNOCK_NAG_EVERY: Duration = Duration::from_secs(15);
/// How many lines peek at once.
const PEEKS: usize = 3;
/// How many lines of chat a reply quotes.
const QUOTE_CHARS: usize = 70;
/// How long the invite card takes to turn over.
const FLIP: Duration = Duration::from_millis(450);
/// How long "Link copied" shows.
const FLASH: Duration = Duration::from_millis(1200);
/// How far the pointer moves before a press on a controller becomes a drag.
const DRAG_FROM: f32 = 5.0;
/// The longest name.
const NAME_MAX: usize = 25;

/// **What the games menu shows of a game**: its name and art, from the library's providers, as
/// the main window's cards have them ([`crate::home::Home::room_art`]).
#[derive(Clone, Default)]
pub struct GameArt {
    /// Its name.
    pub name: String,
    /// Its system, by its place in [`crate::SYSTEMS`].
    pub system: usize,
    /// Its cover or grid picture.
    pub cover: Option<Arc<Image>>,
    /// Its wide banner.
    pub hero: Option<Arc<Image>>,
    /// Its title logo.
    pub logo: Option<Arc<Image>>,
    /// Its banner or cover, blurred, for a backdrop.
    pub blur: Option<Arc<Image>>,
    /// The year it came out.
    pub year: Option<u16>,
    /// How far it gets in our core.
    pub stage: Option<Stage>,
}

impl GameArt {
    fn same(&self, other: &Self) -> bool {
        let same = |a: &Option<Arc<Image>>, b: &Option<Arc<Image>>| match (a, b) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        self.name == other.name
            && self.system == other.system
            && same(&self.cover, &other.cover)
            && same(&self.hero, &other.hero)
            && same(&self.logo, &other.logo)
            && same(&self.blur, &other.blur)
    }
}

/// A system's place in [`crate::SYSTEMS`] by its folder's name.
fn system_at(folder: &str) -> Option<usize> {
    crate::SYSTEMS.iter().position(|s| s.folder == folder)
}

/// What the room's UI asks of the app or the page.
#[derive(Clone, Debug, PartialEq)]
pub enum UiDoes {
    /// A message for the room's socket.
    Room(ToRoom),
    /// Text for the clipboard; the UI says "Link copied" itself.
    Copy(String),
    /// The stream's volume, from 0 to 1.
    Volume(f32),
    /// The stream's sound off or on again.
    Mute(bool),
    /// The stream is opened again.
    Reload,
    /// The window to the whole screen and back.
    Fullscreen,
    /// The game's own menu, for someone with a mouse.
    Menu,
    /// Toggle local microphone capture (`true` = on, `false` = muted).
    Mic(bool),
    /// Toggle local camera capture (`true` = on, `false` = off).
    Camera(bool),
    /// Someone's voice off or on again, for this person only.
    MuteMember(u32, bool),
    /// Someone's camera off or on again, for this person only.
    HideMember(u32, bool),
    /// The choice of microphone and camera was opened: the devices are wanted
    /// ([`RoomUi::set_devices`]).
    Devices,
    /// A microphone was chosen, by its [`Device::id`].
    MicDevice(String),
    /// A camera was chosen, by its [`Device::id`].
    CameraDevice(String),
}

/// A microphone or a camera of this device.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    /// What the app or the page knows it by.
    pub id: String,
    /// Its name.
    pub name: String,
}

/// **Where someone's camera shows** while the page plays it itself ([`RoomUi::set_live`]): the
/// bar's picture is transparent there but for what lies over it (the name, the buttons).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveTile {
    /// Whose.
    pub member: u32,
    /// The whole tile, which the camera's picture covers.
    pub rect: Rect,
    /// The part of it that is not scrolled away.
    pub shown: Rect,
}

/// What a place of the UI is, as it was drawn last.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hit {
    Handle,
    Games,
    People,
    Menu,
    Slider,
    Mute,
    Reload,
    Fullscreen,
    Pad(usize),
    InviteFront,
    InviteLink(bool),
    Chat,
    ChatSend,
    Reply(u64),
    CancelReply,
    Peek,
    /// Host answers a pending join request (`knocks` index, role or `None` to deny).
    Admit(usize, Option<Role>),
    /// Local member tile mic toggle.
    MicToggle,
    /// Local member tile camera toggle.
    CamToggle,

    NameJoin,
    NameInput,
    /// A panel's own place: the UI's, and does nothing.
    Inside,
}

/// Where a controller dragged by the host can be let go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropTo {
    /// On someone's tile: they hold it.
    Member(u32),
    /// Back in the box: no one holds it.
    Box,
}

/// What typed text goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Input {
    Chat,
    Search,
    Name,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    seat: usize,
    from: (f32, f32),
    started: bool,
}

#[derive(Clone, Debug)]
struct Peek {
    sender: String,
    text: String,
    until: Instant,
}

/// SealSkin's colours, from the theme's.
struct Palette {
    bg: Rgba,
    surface: Rgba,
    surface_alt: Rgba,
    hover: Rgba,
    text: Rgba,
    muted: Rgba,
    accent: Rgba,
    accent_strong: Rgba,
    accent_text: Rgba,
    accent_soft: Rgba,
    accent_border: Rgba,
    border_soft: Rgba,
    border_strong: Rgba,
    success: Rgba,
    danger: Rgba,
    on_accent: Rgba,
}

impl Palette {
    fn of(c: &Colours) -> Self {
        Self {
            bg: c.background,
            surface: c.panel,
            surface_alt: c.raised,
            hover: c.high,
            text: c.text,
            muted: c.dim,
            accent: c.accent,
            accent_strong: c.accent.lighten(0.12),
            accent_text: c.accent.lighten(0.35),
            accent_soft: c.accent.alpha(41),
            accent_border: c.accent.alpha(128),
            border_soft: c.dim.alpha(40),
            border_strong: c.dim.alpha(90),
            success: Rgba(0x6e, 0xe7, 0xb7, 255),
            danger: c.danger,
            on_accent: c.on_accent,
        }
    }
}

/// **The room's UI** ([module docs](self)).
pub struct RoomUi {
    shown: bool,
    people: bool,
    games: bool,
    search: String,
    games_scroll: f32,
    invite: bool,
    invite_since: Option<Instant>,
    /// Whether the invite card was drawn turned all the way.
    turned: bool,
    flash: Option<(String, Instant)>,
    /// Which invite link was copied last: to play, or to watch.
    copied: bool,
    chat_open: bool,
    typed: String,
    reply_to: Option<(u64, String)>,
    chat_scroll: f32,
    chat_lines: Vec<Line>,
    peeks: Vec<Peek>,
    knocks: Vec<Knock>,
    knock_nag_at: Option<Instant>,
    unread: bool,
    name: Option<String>,
    input: Option<Input>,
    ended: Option<String>,
    drag: Option<Drag>,
    pointer: Option<(f32, f32)>,
    strip_scroll: f32,
    strip_max: f32,
    /// Whether the strip leaves the chat only its tab.
    crowded: bool,
    volume: f32,
    muted: bool,
    sliding: bool,
    hits: Vec<(Rect, Hit)>,
    drops: Vec<(Rect, DropTo)>,
    bar_height: f32,
    scale: f32,
    utc_offset_minutes: i32,
    /// Whether a controller moves a focus over it ([`RoomUi::toggle`]).
    keyed: bool,
    focus: Option<usize>,
    text: Option<Text>,
    changed: bool,
    /// The theme it was drawn in last, and its faces of text.
    theme: Theme,
    face_r: Face,
    face_b: Face,
    /// The games' art, by their ids on the server.
    art: HashMap<String, GameArt>,
    /// Where the games menu has the library drawn, as it was drawn last ([`RoomUi::picker`]).
    picker: Option<Rect>,
    /// Live decoded camera frames per member id.
    faces: HashMap<u32, Arc<Image>>,
    /// Whose cameras are played under the bar's picture ([`RoomUi::set_live`]).
    live: HashSet<u32>,
    /// Where they show, as they were drawn last.
    live_tiles: Vec<LiveTile>,
    /// The microphones and the cameras there are, with the ids of the chosen ones.
    devices: Option<(Vec<Device>, String, Vec<Device>, String)>,
    /// Speaking indicator per member id.
    speaking: HashMap<u32, bool>,
    /// Local desired mic state.
    local_mic: bool,
    /// Local desired camera state.
    local_cam: bool,
}

impl Default for RoomUi {
    fn default() -> Self {
        Self::new()
    }
}

impl RoomUi {
    /// The UI with its bar shown and everything closed.
    #[must_use]
    pub fn new() -> Self {
        Self {
            shown: true,
            people: false,
            games: false,
            search: String::new(),
            games_scroll: 0.0,
            invite: false,
            invite_since: None,
            turned: true,
            flash: None,
            copied: true,
            chat_open: false,
            typed: String::new(),
            reply_to: None,
            chat_scroll: 0.0,
            chat_lines: Vec::new(),
            peeks: Vec::new(),
            knocks: Vec::new(),
            knock_nag_at: None,
            unread: false,
            name: None,
            input: None,
            ended: None,
            drag: None,
            pointer: None,
            strip_scroll: 0.0,
            strip_max: 0.0,
            crowded: false,
            volume: 1.0,
            muted: false,
            sliding: false,
            hits: Vec::new(),
            drops: Vec::new(),
            bar_height: 0.0,
            scale: 1.0,
            utc_offset_minutes: 0,
            keyed: false,
            focus: None,
            text: None,
            changed: true,
            theme: crate::theme::ThemeSpec::default().resolve(Some(true), None),
            face_r: Face::Regular,
            face_b: Face::Bold,
            art: HashMap::new(),
            picker: None,
            faces: HashMap::new(),
            live: HashSet::new(),
            live_tiles: Vec::new(),
            devices: None,
            speaking: HashMap::new(),
            local_mic: false,
            local_cam: false,
        }
    }

    /// The window's pixels for one of SealSkin's (the page's device pixel ratio, the window's
    /// scale factor).
    pub fn set_scale(&mut self, scale: f32) {
        let scale = scale.clamp(0.5, 4.0);
        if (scale - self.scale).abs() > f32::EPSILON {
            self.scale = scale;
            self.changed = true;
        }
    }

    /// The local time's distance from UTC, for the chat's times.
    pub fn set_utc_offset(&mut self, minutes: i32) {
        self.utc_offset_minutes = minutes;
    }

    /// The stream's volume as it is, from 0 to 1, and whether it is off.
    pub fn set_volume(&mut self, volume: f32, muted: bool) {
        self.volume = volume.clamp(0.0, 1.0);
        self.muted = muted;
        self.changed = true;
    }

    /// Asks this device's person for their name before they join in (someone who came by a link).
    pub fn ask_name(&mut self, suggested: &str) {
        self.name = Some(suggested.chars().take(NAME_MAX).collect());
        self.input = Some(Input::Name);
        self.changed = true;
    }

    /// **Where the games menu has the library**, as it was drawn last: the front end draws its
    /// own landing there, which takes the pointer, the wheel and the keys there
    /// ([`crate::home::Home::draw_picker`]). `None` while the menu is closed.
    #[must_use]
    pub fn picker(&self) -> Option<Rect> {
        self.picker.filter(|_| self.games && self.shown && self.ended.is_none())
    }

    /// Whether a point is the library's in the games menu.
    #[must_use]
    pub fn in_picker(&self, at: (f32, f32)) -> bool {
        self.picker().is_some_and(|r| r.contains(at))
    }

    /// Closes the games menu: a game was chosen there.
    pub fn close_games(&mut self) {
        if self.games {
            self.games = false;
            self.changed = true;
        }
    }

    /// Whether the games menu is open, and so wants the games' art ([`RoomUi::set_art`]).
    #[must_use]
    pub fn wants_art(&self) -> bool {
        self.games
    }

    /// Sets or clears a member's decoded camera image for their tile.
    pub fn set_face(&mut self, member: u32, image: Option<Arc<Image>>) {
        match image {
            Some(img) => {
                self.faces.insert(member, img);
            }
            None => {
                self.faces.remove(&member);
            }
        }
        self.changed = true;
    }

    /// **Someone's camera is played by the page itself**, under the bar's picture, which leaves
    /// their tile open for it ([`RoomUi::live_tiles`]): its frames never draw the bar again.
    pub fn set_live(&mut self, member: u32, live: bool) {
        let changed = if live { self.live.insert(member) } else { self.live.remove(&member) };
        self.changed |= changed;
    }

    /// Where the cameras of [`RoomUi::set_live`] show, as the bar was drawn last.
    #[must_use]
    pub fn live_tiles(&self) -> &[LiveTile] {
        &self.live_tiles
    }

    /// The microphones and the cameras to choose from, each with the id of the chosen one
    /// (empty: the system's own choice).
    pub fn set_devices(&mut self, mics: Vec<Device>, mic: &str, cams: Vec<Device>, cam: &str) {
        self.devices = Some((mics, mic.to_owned(), cams, cam.to_owned()));
        self.changed = true;
    }

    /// Updates whether a member is currently speaking (highlights their tile).
    pub fn set_speaking(&mut self, member: u32, speaking: bool) {
        let prev = self.speaking.get(&member).copied().unwrap_or(false);
        if prev != speaking {
            if speaking {
                self.speaking.insert(member, true);
            } else {
                self.speaking.remove(&member);
            }
            self.changed = true;
        }
    }

    /// Sets the local mic/camera toggle states shown on this player's tile.
    pub fn set_local_media(&mut self, camera: bool, mic: bool) {
        if self.local_cam != camera || self.local_mic != mic {
            self.local_cam = camera;
            self.local_mic = mic;
            self.changed = true;
        }
    }

    /// Removes faces and speaking indicators for members who left or turned off their camera.
    pub fn retain_members(&mut self, room: &forge_stream::room::RoomState) {
        let before = self.faces.len() + self.speaking.len();
        self.faces.retain(|id, _| room.member(*id).is_some_and(|m| m.camera));
        self.live.retain(|id| room.member(*id).is_some_and(|m| m.camera));
        self.speaking.retain(|id, _| room.member(*id).is_some());
        if self.faces.len() + self.speaking.len() != before {
            self.changed = true;
        }
    }

    /// The games' art, by their ids on the server. Pictures that came since are drawn.
    pub fn set_art(&mut self, art: HashMap<String, GameArt>) {
        let same = art.len() == self.art.len()
            && art.iter().all(|(id, a)| self.art.get(id).is_some_and(|b| a.same(b)));
        if !same {
            self.art = art;
            self.changed = true;
        }
    }

    /// Whether it has to be drawn again: something changed, or the time came for an animation's
    /// next step, a peek to go or the caret to blink.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.changed || self.turning() || self.next().is_some_and(|at| at <= Instant::now())
    }

    /// Whether the invite card is turning over, and is to be drawn at its next step.
    fn turning(&self) -> bool {
        self.invite_since.is_some() && !self.turned
    }

    /// When it changes by itself next: an animation, or a line that stops peeking.
    #[must_use]
    pub fn next(&self) -> Option<Instant> {
        let now = Instant::now();
        let animating = self.turning().then(|| now + Duration::from_millis(16));
        let peek = self.peeks.iter().map(|p| p.until).min();
        let nag = self.knock_nag_at.filter(|_| !self.knocks.is_empty());
        let flash = self.flash.as_ref().map(|(_, at)| *at + FLASH);
        let caret = self.input.is_some().then(|| crate::draw::next_caret_blink(now));
        [animating, peek, nag, flash, caret].into_iter().flatten().min()
    }

    /// Returns `true` when the repeat nag interval elapsed while at least one knock is pending,
    /// and schedules the next reminder.
    pub fn take_nag(&mut self) -> bool {
        if self.knocks.is_empty() {
            self.knock_nag_at = None;
            return false;
        }
        let now = Instant::now();
        if self.knock_nag_at.is_some_and(|at| now >= at) {
            self.knock_nag_at = Some(now + KNOCK_NAG_EVERY);
            return true;
        }
        false
    }

    /// Whether the bar shows (it can be hidden by its handle).
    #[must_use]
    pub fn shown(&self) -> bool {
        self.shown
    }

    /// How many of the window's pixels at its bottom the bar takes from the game.
    #[must_use]
    pub fn inset(&self) -> u32 {
        if self.shown && self.ended.is_none() { self.bar_height.round() as u32 } else { 0 }
    }

    /// Whether a controller's buttons and the keys are the UI's now.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.keyed || self.people || self.games || self.chat_open || self.name.is_some()
    }

    /// Whether typed text is the UI's now.
    #[must_use]
    pub fn typing(&self) -> bool {
        self.input.is_some()
    }

    /// Gives a controller the UI, or the game back (the co-op bar's hotkey). A hidden bar shows.
    pub fn toggle(&mut self) {
        self.keyed = !self.keyed;
        if self.keyed {
            self.shown = true;
        } else {
            self.close_all();
        }
        self.changed = true;
    }

    fn close_all(&mut self) {
        self.people = false;
        self.games = false;
        self.chat_open = false;
        self.invite_turn(false);
        if self.input != Some(Input::Name) {
            self.input = None;
        }
    }

    fn invite_turn(&mut self, open: bool) {
        if self.invite != open {
            self.invite = open;
            self.invite_since = Some(Instant::now());
            self.turned = false;
        }
    }

    /// The chat that came with the welcome.
    pub fn welcome(&mut self, room: &RoomView) {
        self.chat_lines = room.chat.clone();
        self.chat_scroll = 0.0;
        self.changed = true;
    }

    /// What the room said. Whether a sound is due (a line from someone else).
    pub fn hear(&mut self, said: &FromRoom, you: u32) -> bool {
        self.changed = true;
        match said {
            FromRoom::Chat(line) => {
                self.chat_lines.push(line.clone());
                if self.chat_lines.len() > 200 {
                    self.chat_lines.remove(0);
                }
                let theirs = line.from != you;
                if theirs && !self.chat_open {
                    self.peek(&line.name, &line.text);
                    self.unread = true;
                }
                theirs
            }
            FromRoom::Notice { text } => {
                self.chat_lines.push(Line {
                    id: 0,
                    at: 0,
                    from: u32::MAX,
                    name: String::new(),
                    text: text.clone(),
                    reply_to: None,
                });
                false
            }
            FromRoom::State { room } => {
                self.retain_members(room);
                if room.changing.is_none() && self.games && room.game.generation > 1 {
                    self.games = false;
                }
                false
            }
            FromRoom::Ended { reason } => {
                self.ended = Some(reason.clone());
                self.knocks.clear();
                self.knock_nag_at = None;
                self.close_all();
                false
            }
            FromRoom::Welcome { chat, .. } => {
                self.chat_lines = chat.clone();
                false
            }
            FromRoom::Knocks { knocks } => {
                let has_new = knocks.iter().any(|k| !self.knocks.iter().any(|old| old.id == k.id));
                self.knocks = knocks.clone();
                if self.knocks.is_empty() {
                    self.knock_nag_at = None;
                    false
                } else if has_new || self.knock_nag_at.is_none() {
                    self.knock_nag_at = Some(Instant::now() + KNOCK_NAG_EVERY);
                    true
                } else {
                    false
                }
            }
            FromRoom::Waiting { .. } | FromRoom::Links { .. } => false,
        }
    }

    /// The room changed its game: the peek says so, as SealSkin's swap does.
    pub fn swapped(&mut self, title: &str) {
        self.peek("System", &format!("Swapped to game: {title}"));
    }

    fn peek(&mut self, sender: &str, text: &str) {
        self.peeks.push(Peek {
            sender: sender.to_owned(),
            text: text.to_owned(),
            until: Instant::now() + PEEK_FOR,
        });
        while self.peeks.len() > PEEKS {
            self.peeks.remove(0);
        }
        self.changed = true;
    }

    fn hit_at(&self, (x, y): (f32, f32)) -> Option<(Rect, Hit)> {
        self.hits.iter().rev().find(|(r, _)| r.contains((x, y))).copied()
    }

    fn drop_at(&self, at: (f32, f32)) -> Option<DropTo> {
        self.drops.iter().rev().find(|(r, _)| r.contains(at)).map(|(_, d)| *d)
    }

    /// The pointer, in the window's pixels: pressed, moved or let go. Whether it was the UI's,
    /// and what it chose.
    pub fn pointer(
        &mut self,
        at: (f32, f32),
        what: Pointer,
        room: &RoomView,
    ) -> (bool, Vec<UiDoes>) {
        let before = self.pointer.replace(at);
        match what {
            Pointer::Move => {
                if let Some(drag) = &mut self.drag {
                    let (dx, dy) = (at.0 - drag.from.0, at.1 - drag.from.1);
                    if !drag.started && dx.hypot(dy) > DRAG_FROM * self.scale {
                        drag.started = true;
                    }
                    self.changed = true;
                    return (true, Vec::new());
                }
                if self.sliding {
                    return (true, self.slide(at.1));
                }
                // Hover changes what is lit only where the UI is.
                let was = before.and_then(|p| self.hit_at(p)).map(|(_, h)| h);
                let now = self.hit_at(at).map(|(_, h)| h);
                if was != now || matches!(now, Some(Hit::Chat)) {
                    self.changed = true;
                }
                (now.is_some(), Vec::new())
            }
            Pointer::Down => {
                self.keyed = false;
                let Some((_, hit)) = self.hit_at(at) else {
                    let closed = self.people || self.games || self.chat_open || self.invite;
                    if self.name.is_none() {
                        self.close_all();
                    }
                    self.changed |= closed;
                    return (closed || self.name.is_some(), Vec::new());
                };
                match hit {
                    Hit::Pad(seat) if room.hosting() => {
                        self.drag = Some(Drag { seat, from: at, started: false });
                    }
                    Hit::Slider => {
                        self.sliding = true;
                        return (true, self.slide(at.1));
                    }
                    _ => {}
                }
                (true, Vec::new())
            }
            Pointer::Up => {
                if self.sliding {
                    self.sliding = false;
                    return (true, Vec::new());
                }
                if let Some(drag) = self.drag.take() {
                    self.changed = true;
                    if drag.started {
                        let does = match self.drop_at(at) {
                            Some(DropTo::Member(member))
                                if room.state.seats[drag.seat] != Some(member) =>
                            {
                                vec![UiDoes::Room(ToRoom::Seat { member, seat: Some(drag.seat) })]
                            }
                            Some(DropTo::Box) if room.state.seats[drag.seat].is_some() => {
                                vec![UiDoes::Room(ToRoom::Release { seat: drag.seat })]
                            }
                            _ => Vec::new(),
                        };
                        return (true, does);
                    }
                }
                let Some((rect, hit)) = self.hit_at(at) else { return (false, Vec::new()) };
                let does = self.choose(hit, rect, at, room);
                (true, does)
            }
        }
    }

    fn slide(&mut self, y: f32) -> Vec<UiDoes> {
        let Some((rect, _)) = self.hits.iter().find(|(_, h)| *h == Hit::Slider).copied() else {
            return Vec::new();
        };
        let v = (1.0 - (y - rect.y) / rect.h.max(1.0)).clamp(0.0, 1.0);
        self.volume = v;
        self.changed = true;
        let mut does = vec![UiDoes::Volume(v)];
        if self.muted != (v == 0.0) {
            self.muted = v == 0.0;
            does.push(UiDoes::Mute(self.muted));
        }
        does
    }

    /// What a chosen place does.
    fn choose(&mut self, hit: Hit, _rect: Rect, _at: (f32, f32), room: &RoomView) -> Vec<UiDoes> {
        self.changed = true;
        let mut does = Vec::new();
        if !matches!(
            hit,
            Hit::Chat | Hit::ChatSend | Hit::Reply(_) | Hit::CancelReply | Hit::Inside
        ) {
            self.chat_open = false;
            if self.input == Some(Input::Chat) {
                self.input = None;
            }
        }
        if !matches!(hit, Hit::InviteFront | Hit::InviteLink(_)) {
            self.invite_turn(false);
        }
        match hit {
            Hit::Handle => {
                self.shown = !self.shown;
                self.close_all();
            }
            Hit::Games => {
                self.games = !self.games;
                self.people = false;
                self.input = None;
            }
            Hit::Menu => does.push(UiDoes::Menu),
            Hit::People => {
                self.people = !self.people;
                self.games = false;
                self.input = None;
            }
            Hit::Mute => {
                self.muted = !self.muted;
                does.push(UiDoes::Mute(self.muted));
            }
            Hit::Reload => does.push(UiDoes::Reload),
            Hit::Fullscreen => does.push(UiDoes::Fullscreen),
            Hit::InviteFront => self.invite_turn(true),
            Hit::InviteLink(play) => {
                if let Some(links) = &room.links {
                    does.push(UiDoes::Copy(if play {
                        links.play.clone()
                    } else {
                        links.watch.clone()
                    }));
                }
                self.copied = play;
            }
            Hit::Chat | Hit::Peek => {
                self.chat_open = true;
                self.unread = false;
                self.peeks.clear();
                self.people = false;
                self.games = false;
                self.input = Some(Input::Chat);
            }
            Hit::ChatSend => does.extend(self.send()),
            Hit::Reply(id) => {
                if let Some(line) = self.chat_lines.iter().find(|l| l.id == id) {
                    self.reply_to = Some((id, line.name.clone()));
                }
                self.input = Some(Input::Chat);
            }
            Hit::CancelReply => self.reply_to = None,
            Hit::Admit(index, role) => {
                if let Some(knock) = self.knocks.get(index).cloned() {
                    does.push(UiDoes::Room(ToRoom::Admit { knock: knock.id, role }));
                    self.knocks.remove(index);
                    if self.knocks.is_empty() {
                        self.knock_nag_at = None;
                    }
                    self.changed = true;
                }
            }
            Hit::MicToggle => {
                self.local_mic = !self.local_mic;
                self.changed = true;
                does.push(UiDoes::Mic(self.local_mic));
            }
            Hit::CamToggle => {
                self.local_cam = !self.local_cam;
                self.changed = true;
                does.push(UiDoes::Camera(self.local_cam));
            }

            Hit::NameInput => self.input = Some(Input::Name),
            Hit::NameJoin => does.extend(self.join()),
            Hit::Pad(_) | Hit::Slider | Hit::Inside => {}
        }
        does
    }

    fn send(&mut self) -> Vec<UiDoes> {
        let text = self.typed.trim().to_owned();
        if text.is_empty() {
            return Vec::new();
        }
        self.typed.clear();
        self.chat_scroll = 0.0;
        let reply_to = self.reply_to.take().map(|(id, _)| id);
        vec![UiDoes::Room(ToRoom::Chat { text, reply_to })]
    }

    fn join(&mut self) -> Vec<UiDoes> {
        let Some(name) = self.name.as_ref().map(|n| n.trim().to_owned()).filter(|n| !n.is_empty())
        else {
            return Vec::new();
        };
        self.name = None;
        self.input = None;
        self.changed = true;
        vec![UiDoes::Room(ToRoom::Name { name })]
    }

    /// The wheel turned at a point, by lines (down is positive): whether the UI took it.
    pub fn wheel(&mut self, at: (f32, f32), lines: f32) -> bool {
        let Some((_, hit)) = self.hit_at(at) else { return false };
        let by = lines * 40.0 * self.scale;
        match hit {
            Hit::Chat | Hit::Reply(_) => self.chat_scroll = (self.chat_scroll - by).max(0.0),
            _ if at.1 > self.bar_top() => {
                self.strip_scroll = (self.strip_scroll + by).clamp(0.0, self.strip_max);
            }
            _ => return true,
        }
        self.changed = true;
        true
    }

    fn bar_top(&self) -> f32 {
        f32::MAX
            .min(self.hits.iter().find(|(_, h)| *h == Hit::Handle).map_or(f32::MAX, |(r, _)| r.y))
            - self.bar_height
    }

    /// Text that was typed (Enter as `\r`, Backspace as `\u{8}`, Escape as `\u{1b}`).
    pub fn text(&mut self, typed: &str) -> Vec<UiDoes> {
        let Some(input) = self.input else { return Vec::new() };
        let mut does = Vec::new();
        for c in typed.chars() {
            match c {
                '\r' | '\n' => match input {
                    Input::Chat => does.extend(self.send()),
                    Input::Name => does.extend(self.join()),
                    Input::Search => {}
                },
                '\u{1b}' => {
                    if input != Input::Name {
                        self.close_all();
                    }
                    break;
                }
                '\u{8}' => {
                    self.field(input).map(String::pop);
                }
                c if !c.is_control() => {
                    let most =
                        if input == Input::Name { NAME_MAX } else { forge_stream::room::MAX_LINE };
                    if let Some(field) = self.field(input)
                        && field.chars().count() < most
                    {
                        field.push(c);
                    }
                }
                _ => {}
            }
        }
        if input == Input::Search {
            self.games_scroll = 0.0;
        }
        self.changed = true;
        does
    }

    fn field(&mut self, input: Input) -> Option<&mut String> {
        match input {
            Input::Chat => Some(&mut self.typed),
            Input::Search => Some(&mut self.search),
            Input::Name => self.name.as_mut(),
        }
    }

    /// A button of a controller or the keyboard's, while the UI has them: the arrows move a focus
    /// over what can be chosen, `South` chooses it, `East` closes what is open, then gives the
    /// game back.
    pub fn press(&mut self, button: Button, room: &RoomView) -> Vec<UiDoes> {
        let targets: Vec<usize> = self
            .hits
            .iter()
            .enumerate()
            .filter(|(_, (_, h))| *h != Hit::Inside)
            .map(|(i, _)| i)
            .collect();
        if targets.is_empty() {
            return Vec::new();
        }
        self.keyed = true;
        self.changed = true;
        let at = self.focus.and_then(|f| targets.iter().position(|&t| t == f)).unwrap_or(0);
        match button {
            Button::Left | Button::Up | Button::L1 => {
                self.focus = Some(targets[(at + targets.len() - 1) % targets.len()]);
            }
            Button::Right | Button::Down | Button::R1 => {
                self.focus = Some(targets[(at + 1) % targets.len()]);
            }
            Button::South => {
                let (rect, hit) = self.hits[targets[at]];
                let centre = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
                self.focus = Some(targets[at]);
                return self.choose(hit, rect, centre, room);
            }
            Button::East => {
                if self.people || self.games || self.chat_open || self.invite {
                    self.close_all();
                } else {
                    self.keyed = false;
                    self.focus = None;
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// What can be chosen, as it was drawn last, for checks and inspectors, and where the host can
    /// let a controller go (`Tile(id)`, `Box`).
    #[must_use]
    pub fn targets(&self) -> Vec<(Rect, String)> {
        let drops = self.drops.iter().map(|(r, d)| match d {
            DropTo::Member(id) => (*r, format!("Tile({id})")),
            DropTo::Box => (*r, "Box".to_owned()),
        });
        self.hits
            .iter()
            .filter(|(_, h)| *h != Hit::Inside)
            .map(|(r, h)| (*r, format!("{h:?}")))
            .chain(drops)
            .collect()
    }

    /// Says a few words over the game: the chat's peek, from the system.
    pub fn say(&mut self, words: impl Into<String>) {
        let words = words.into();
        if words == "Link copied" || words == "Could not copy the link" {
            self.flash = Some((words, Instant::now()));
            self.invite_turn(true);
            self.changed = true;
        } else {
            self.peek("System", &words);
        }
    }

    /// Draws it, in `theme`, into a canvas of the window's size that starts transparent.
    pub fn draw(&mut self, canvas: &mut Canvas<'_>, theme: &Theme, room: &RoomView) {
        let now = Instant::now();
        self.peeks.retain(|p| p.until > now);
        if self.flash.as_ref().is_some_and(|(_, at)| now.duration_since(*at) >= FLASH) {
            self.flash = None;
            self.invite_turn(false);
        }
        self.changed = false;
        self.hits.clear();
        self.drops.clear();
        self.live_tiles.clear();
        self.theme = *theme;
        (self.face_r, self.face_b) = match theme.style {
            crate::theme::UiStyle::Forge01 => (Face::Mono, Face::MonoBold),
            crate::theme::UiStyle::Folio => (Face::Serif, Face::SerifBold),
            _ => (theme.types.row.face, theme.types.button.face),
        };
        let mut text = self.text.take().unwrap_or_default();
        let p = Palette::of(&theme.colours);
        let (w, h) = canvas.size();
        let s = self.scale;
        let small = w < 768.0 * s || h < 500.0 * s;
        self.bar_height = if small { (h * 0.2).clamp(80.0 * s, 160.0 * s) } else { 200.0 * s };
        let bar = self.bar_height;

        if let Some(reason) = self.ended.clone() {
            self.draw_ended(canvas, &mut text, &p, &reason);
            self.text = Some(text);
            return;
        }
        let top = h - bar;
        if self.shown {
            let y = self.draw_knocks(canvas, &mut text, &p, (w, top));
            self.draw_peeks(canvas, &mut text, &p, (w, y));
            self.draw_bar_back(canvas, Rect::new(0.0, top, w, bar));
            self.draw_strip(canvas, &mut text, &p, theme, room, (w, h), small);
            self.draw_chat(canvas, &mut text, &p, room, (w, h), small);
        } else {
            let y = self.draw_knocks(canvas, &mut text, &p, (w, h));
            self.draw_peeks(canvas, &mut text, &p, (w, y));
        }
        // The handle at the bottom, over everything of the bar.
        let handle = Rect::new(w / 2.0 - 30.0 * s, h - 15.0 * s, 60.0 * s, 15.0 * s);
        let lit = self.pointer.is_some_and(|at| handle.contains(at));
        canvas.rounded(
            Rect::new(w / 2.0 - 20.0 * s, handle.y + 5.0 * s, 40.0 * s, 5.0 * s),
            2.5 * s,
            p.accent.alpha(if lit { 255 } else { 217 }),
        );
        self.hits.push((handle, Hit::Handle));
        if self.shown {
            if self.people {
                self.draw_people(canvas, &mut text, &p, theme, room, (w, h));
            }
            if self.games {
                self.draw_games(canvas, &mut text, &p, room, (w, h));
            }
        }
        if let Some(drag) = self.drag.filter(|d| d.started)
            && let Some(at) = self.pointer
        {
            let size = 75.0 * s;
            let r = Rect::new(at.0 - size / 2.0, at.1 - size / 2.0, size, size);
            canvas.shadow(r, 6.0 * s, 9.0 * s, 6.0 * s, Rgba(0, 0, 0, 140));
            self.pad_icon(canvas, &mut text, &p, theme, r, drag.seat, 217);
        }
        if let Some(name) = self.name.clone() {
            self.draw_name(canvas, &mut text, &p, &name, (w, h));
        }
        if self.keyed
            && let Some(&(rect, _)) = self.focus.and_then(|f| self.hits.get(f))
        {
            crate::style::draw_focus_ring(
                canvas,
                rect,
                self.theme.sizes.radius * s,
                p.accent,
                &self.theme,
                s,
            );
        }
        self.text = Some(text);
    }

    /// **The bar's own ground, as its style's shell draws its bars**: Deck's floating glass,
    /// Kart's lit cabinet marquee, Folio's paper with a hairline rule, and Forge-01's flat
    /// hardware panel.
    fn draw_bar_back(&self, canvas: &mut Canvas<'_>, bar: Rect) {
        use crate::theme::UiStyle;
        let theme = &self.theme;
        let c = theme.colours;
        let s = self.scale;
        let light = crate::style::is_light(c.background);
        match theme.style {
            UiStyle::Deck => {
                let glass = if light { Rgba(255, 255, 255, 232) } else { Rgba(13, 20, 34, 224) };
                let border = if light { c.high } else { Rgba(255, 255, 255, 36) };
                canvas.fill(bar, c.background.alpha(235));
                let dock =
                    Rect::new(bar.x + 4.0 * s, bar.y + 4.0 * s, bar.w - 8.0 * s, bar.h - 8.0 * s);
                if canvas.is_gpu() {
                    canvas.shadow(dock, 18.0 * s, 10.0 * s, 4.0 * s, Rgba(0, 0, 0, 70));
                }
                canvas.rounded(dock, 18.0 * s, glass);
                canvas.outline(dock, 18.0 * s, 1.0, border);
            }
            UiStyle::Kart => {
                let gold = crate::style::kart_gold(c.background);
                canvas.fill_grad_v(bar, c.raised, c.panel);
                canvas.hairline_h(bar.x, bar.y, bar.w, c.high);
                canvas.hairline_h(
                    bar.x,
                    bar.y + 1.0,
                    bar.w,
                    if light { Rgba(255, 255, 255, 200) } else { Rgba(255, 250, 240, 24) },
                );
                canvas.fill_grad_h(
                    Rect::new(bar.x + bar.w * 0.15, bar.y, bar.w * 0.7, 2.0),
                    c.accent.alpha(140),
                    gold.alpha(140),
                );
            }
            UiStyle::Folio => {
                canvas.fill(bar, c.background);
                canvas.hairline_h(bar.x, bar.y, bar.w, c.high.alpha(150));
                canvas.hairline_h(
                    bar.x + 24.0 * s,
                    bar.y + 3.0 * s,
                    bar.w - 48.0 * s,
                    c.high.alpha(70),
                );
            }
            UiStyle::Forge01 => {
                let pal = crate::shells::forge01::Pal::of(theme);
                canvas.fill(bar, pal.s1);
                canvas.fill(Rect::new(bar.x, bar.y, bar.w, 1.0), pal.border);
                canvas.fill(Rect::new(bar.x, bar.y, 96.0 * s, 2.0 * s), pal.accent);
            }
        }
    }

    /// The strip with a person's name at the foot of their tile, in the style's manner.
    fn name_strip(&self, canvas: &mut Canvas<'_>, strip: Rect) {
        use crate::theme::UiStyle;
        let c = self.theme.colours;
        match self.theme.style {
            UiStyle::Folio => canvas.hairline_h(
                strip.x + 8.0 * self.scale,
                strip.y,
                strip.w - 16.0 * self.scale,
                c.high,
            ),
            UiStyle::Forge01 => {
                canvas.fill(strip, c.background.alpha(220));
                canvas.fill(Rect::new(strip.x, strip.y, 3.0 * self.scale, strip.h), c.accent);
            }
            _ => canvas.fill(strip, Rgba(0, 0, 0, 153)),
        }
    }

    fn hovered(&self, rect: Rect) -> bool {
        self.pointer.is_some_and(|at| rect.contains(at)) && self.drag.is_none()
    }

    /// A tile's border: soft, or lit while a controller is dragged over it.
    fn tile_frame(
        &self,
        canvas: &mut Canvas<'_>,
        p: &Palette,
        r: Rect,
        drop: Option<DropTo>,
        dashed: bool,
    ) {
        let s = self.scale;
        let dragging = self.drag.is_some_and(|d| d.started);
        let (colour, glow) = match drop {
            Some(_) if dragging && self.pointer.is_some_and(|at| r.contains(at)) => {
                (p.success, Some(p.success))
            }
            Some(_) if dragging => (p.accent, Some(p.accent_border)),
            _ => (p.border_soft, None),
        };
        let radius = self.theme.sizes.panel_radius * s;
        if glow.is_some() {
            crate::style::draw_focus_ring(canvas, r, radius, colour, &self.theme, s);
        } else if dashed {
            dashes(canvas, r, radius, 2.0 * s, p.border_strong);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pad_icon(
        &self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        theme: &Theme,
        r: Rect,
        seat: usize,
        alpha: u8,
    ) {
        let s = self.scale;
        let small = r.w < 50.0 * s;
        crate::style::draw_surface(
            canvas,
            r,
            &self.theme,
            s * if small { 0.5 } else { 1.0 },
            p.surface.alpha(alpha),
            false,
        );
        let size = if small { 16.0 * s } else { 24.0 * s };
        text.draw_centred(
            canvas,
            (r.x + r.w / 2.0, r.y + r.h / 2.0 + size * 0.35),
            ui::CONTROLLER,
            size,
            Face::Icons,
            p.text.alpha(alpha),
        );
        let n = format!("{}", seat + 1);
        let ns = if small { 9.6 * s } else { 16.0 * s };
        let nw = text.width(&n, ns, self.face_b);
        let (rx, by) = if small { (2.0 * s, 1.0 * s) } else { (6.0 * s, 4.0 * s) };
        text.draw(
            canvas,
            (r.x + r.w - rx - nw, r.y + r.h - by - ns * 0.15),
            &n,
            ns,
            self.face_b,
            theme.colours.player(seat),
        );
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn draw_strip(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        theme: &Theme,
        room: &RoomView,
        (w, h): (f32, f32),
        small: bool,
    ) {
        let s = self.scale;
        let bar = self.bar_height;
        let pad = if small { 5.0 * s } else { 10.0 * s };
        let gap = pad;
        let tile_h = bar - 2.0 * pad;
        let tile_w = if small { tile_h * 4.0 / 3.0 } else { 240.0 * s };
        let narrow = if small { tile_h } else { 60.0 * s };
        let top = h - bar + pad;
        let host = room.hosting();
        let me = room.me().cloned();
        let viewer = me.as_ref().is_some_and(|m| m.role == Role::Viewer);
        let others: Vec<Member> = room
            .state
            .members
            .iter()
            .filter(|m| m.id != room.you && m.role != Role::Viewer)
            .cloned()
            .collect();
        let invites = room.links.is_some();
        // The strip's own width, then the chat's place at its right.
        let mut content = 0.0;
        let mut add = |width: f32| content += width + gap;
        if host {
            add(narrow);
        }
        add(narrow);
        add(28.0 * s);
        if host {
            add(tile_w);
        }
        if !viewer {
            add(tile_w);
        }
        for _ in &others {
            add(tile_w);
        }
        if invites {
            add(tile_w);
        }
        let dock = if small { 170.0 * s } else { 300.0 * s };
        let crowded = content + dock + 3.0 * pad > w;
        self.crowded = crowded;
        let slot = if crowded { 36.0 * s } else { dock };
        let strip = Rect::new(pad, top, w - 3.0 * pad - slot, tile_h);
        self.strip_max = (content - gap - strip.w).max(0.0);
        self.strip_scroll = self.strip_scroll.min(self.strip_max);
        // Wide enough for the style's focus ring around a tile at the strip's edges.
        canvas.push_clip(Rect::new(
            strip.x - pad,
            strip.y - pad,
            strip.w + 2.0 * pad,
            strip.h + 2.0 * pad,
        ));
        let mut x = strip.x - self.strip_scroll;
        let y = top;

        if host {
            let r = Rect::new(x, y, narrow, tile_h);
            let lit = self.hovered(r) || self.games;
            crate::style::draw_surface(
                canvas,
                r,
                &self.theme,
                s,
                if lit { p.surface_alt } else { p.surface },
                lit,
            );
            if lit {
                crate::style::draw_focus_ring(
                    canvas,
                    r,
                    self.theme.sizes.panel_radius * s,
                    p.accent,
                    &self.theme,
                    s,
                );
            }
            let cy = r.y + r.h / 2.0;
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, cy - if small { -8.0 * s } else { 22.0 * s }),
                ui::GRID,
                24.0 * s,
                Face::Icons,
                p.accent_text,
            );
            if !small {
                let mut ly = cy + 2.0 * s;
                for letter in "GAMES".chars() {
                    let l = letter.to_string();
                    text.draw_centred(
                        canvas,
                        (r.x + r.w / 2.0, ly + 9.0 * s),
                        &l,
                        11.2 * s,
                        self.face_b,
                        p.accent_text,
                    );
                    ly += 12.0 * s;
                }
            }
            self.hits.push((r, Hit::Games));
            x += narrow + gap;
        }

        {
            // The people, and under them the game's own menu, for someone with a mouse.
            let half = (tile_h - gap) / 2.0;
            let r = Rect::new(x, y, narrow, half);
            let lit = self.hovered(r) || self.people;
            crate::style::draw_surface(
                canvas,
                r,
                &self.theme,
                s,
                if lit { p.surface_alt } else { p.surface },
                lit,
            );
            if lit {
                crate::style::draw_focus_ring(
                    canvas,
                    r,
                    self.theme.sizes.panel_radius * s,
                    p.accent,
                    &self.theme,
                    s,
                );
            }
            let cy = r.y + r.h / 2.0;
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, cy - 2.0 * s),
                icon::USERS,
                20.0 * s,
                Face::Icons,
                p.accent_text,
            );
            let n = room.state.members.len().to_string();
            let nw = text.width(&n, 11.0 * s, self.face_b).max(8.0 * s) + 12.0 * s;
            let pill = Rect::new(r.x + (r.w - nw) / 2.0, cy + 8.0 * s, nw, 16.0 * s);
            canvas.rounded(pill, 8.0 * s, p.accent_soft);
            text.draw_centred(
                canvas,
                (pill.x + pill.w / 2.0, pill.y + 12.0 * s),
                &n,
                11.0 * s,
                self.face_b,
                p.accent_text,
            );
            self.hits.push((r, Hit::People));
            let m = Rect::new(x, y + half + gap, narrow, half);
            let lit = self.hovered(m);
            crate::style::draw_surface(
                canvas,
                m,
                &self.theme,
                s,
                if lit { p.surface_alt } else { p.surface },
                lit,
            );
            if lit {
                crate::style::draw_focus_ring(
                    canvas,
                    m,
                    self.theme.sizes.panel_radius * s,
                    p.accent,
                    &self.theme,
                    s,
                );
            }
            let cy = m.y + m.h / 2.0;
            text.draw_centred(
                canvas,
                (m.x + m.w / 2.0, cy + 2.0 * s),
                ui::LIST,
                20.0 * s,
                Face::Icons,
                p.accent_text,
            );
            text.draw_centred(
                canvas,
                (m.x + m.w / 2.0, cy + 20.0 * s),
                "MENU",
                9.5 * s,
                self.face_b,
                p.muted,
            );
            self.hits.push((m, Hit::Menu));
            x += narrow + gap;
        }

        {
            // The stream's volume: a slider standing up, and its buttons under it.
            let col = Rect::new(x, y + 4.0 * s, 28.0 * s, tile_h - 8.0 * s);
            let buttons = [
                (Hit::Mute, if self.muted { icon::SPEAKER_X } else { ui::SPEAKER }),
                (Hit::Reload, ui::REFRESH),
                (Hit::Fullscreen, icon::CROSSHAIR),
            ];
            let buttons_h = buttons.len() as f32 * 28.0 * s + (buttons.len() - 1) as f32 * 4.0 * s;
            let track = Rect::new(
                col.x + 10.0 * s,
                col.y + 4.0 * s,
                8.0 * s,
                (col.h - buttons_h - 6.0 * s - 8.0 * s).max(24.0 * s),
            );
            canvas.rounded(track, 4.0 * s, p.bg.darken(0.1));
            canvas.outline(track, 4.0 * s, 1.0 * s, p.border_strong);
            let v = if self.muted { 0.0 } else { self.volume };
            let ty = track.y + track.h * (1.0 - v);
            let lit = self.sliding || self.hovered(track.inset(-8.0 * s));
            if lit {
                canvas.circle((track.x + 4.0 * s, ty), 13.0 * s, p.accent_soft);
            }
            canvas.circle((track.x + 4.0 * s, ty), 9.0 * s, p.bg);
            canvas.circle(
                (track.x + 4.0 * s, ty),
                7.0 * s,
                if lit { p.accent_strong } else { p.accent },
            );
            self.hits
                .push((Rect::new(col.x, track.y - 4.0 * s, col.w, track.h + 8.0 * s), Hit::Slider));
            let mut by = track.y + track.h + 6.0 * s + 4.0 * s;
            for (hit, glyph) in buttons {
                let r = Rect::new(col.x, by, 28.0 * s, 28.0 * s);
                let off = hit == Hit::Mute && self.muted;
                let (bg, ink, edge) = if off {
                    (p.danger, Rgba(255, 255, 255, 255), p.danger)
                } else if self.hovered(r) {
                    (p.hover, p.text, p.accent_border)
                } else {
                    (p.surface_alt, p.muted, p.border_soft)
                };
                let _ = (bg, ink, edge);
                crate::style::draw_button(
                    canvas,
                    text,
                    r,
                    Some(glyph),
                    "",
                    off,
                    self.hovered(r),
                    &self.theme,
                    s,
                );
                self.hits.push((r, hit));
                by += 32.0 * s;
            }
            x += 28.0 * s + gap;
        }

        if host {
            // The controllers no one holds, which the host drags onto someone.
            let r = Rect::new(x, y, tile_w, tile_h);
            crate::style::draw_surface(canvas, r, &self.theme, s, p.bg, false);
            self.tile_frame(canvas, p, r, Some(DropTo::Box), true);
            self.drops.push((r, DropTo::Box));
            let inner = r.inset(10.0 * s);
            let cell_h = (inner.h - 10.0 * s) / 2.0;
            for (seat, held) in room.state.seats.iter().enumerate() {
                if held.is_some() || self.drag.is_some_and(|d| d.started && d.seat == seat) {
                    continue;
                }
                let (col, row) = (seat % 2, seat / 2);
                let cx = inner.x + inner.w * (col as f32 * 2.0 + 1.0) / 4.0;
                let cy = inner.y + cell_h / 2.0 + row as f32 * (cell_h + 10.0 * s);
                let icon = Rect::new(cx - cell_h / 2.0, cy - cell_h / 2.0, cell_h, cell_h);
                self.pad_icon(canvas, text, p, theme, icon, seat, 255);
                self.hits.push((icon, Hit::Pad(seat)));
            }
            x += tile_w + gap;
        }

        let tile = |ui: &mut Self,
                    canvas: &mut Canvas<'_>,
                    text: &mut Text,
                    member: &Member,
                    mine: bool,
                    x: f32| {
            let r = Rect::new(x, y, tile_w, tile_h);
            crate::style::draw_surface(canvas, r, &ui.theme, s, p.surface, false);
            if ui.live.contains(&member.id) {
                let shown = open_tile(canvas, r);
                ui.live_tiles.push(LiveTile { member: member.id, rect: r, shown });
            } else if let Some(face) = ui.faces.get(&member.id) {
                canvas.push_clip(r);
                canvas.image_cover(r, face, 1.0);
                canvas.pop_clip();
            } else {
                let initial: String = member
                    .name
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().collect())
                    .unwrap_or_default();
                let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0 - 6.0 * s);
                let rad = if small { 22.0 * s } else { 32.0 * s };
                canvas.circle((cx, cy), rad, p.accent_soft);
                canvas.ring((cx, cy), rad, 1.0 * s, p.accent_border);
                text.draw_centred(
                    canvas,
                    (cx, cy + rad * 0.3),
                    &initial,
                    rad * 0.8,
                    ui.face_b,
                    p.accent_text,
                );
            }
            let speaking = ui.speaking.get(&member.id).copied().unwrap_or(false);
            if speaking {
                canvas.outline(r, 10.0 * s, 2.5 * s, p.accent);
            }
            if !member.mic {
                let badge = Rect::new(r.x + r.w - 22.0 * s, r.y + 6.0 * s, 16.0 * s, 16.0 * s);
                canvas.rounded(badge, 8.0 * s, Rgba(0, 0, 0, 170));
                canvas.circle(
                    (badge.x + badge.w * 0.5, badge.y + badge.h * 0.5),
                    3.5 * s,
                    p.danger,
                );
            }
            let label = if mine {
                if member.role == Role::Host { "Host".to_owned() } else { "You".to_owned() }
            } else {
                member.name.clone()
            };
            let name_bar = Rect::new(r.x, r.y + r.h - 24.0 * s, r.w, 24.0 * s);
            canvas.push_clip(r);
            ui.name_strip(canvas, name_bar);
            canvas.pop_clip();
            let text_max = if mine { r.w - 76.0 * s } else { r.w - 16.0 * s };
            let fitted = text.fit(&label, 12.8 * s, ui.face_r, text_max.max(24.0 * s)).into_owned();
            let ink = match ui.theme.style {
                crate::theme::UiStyle::Folio | crate::theme::UiStyle::Forge01 => p.text,
                _ => Rgba(255, 255, 255, 255),
            };
            text.draw(
                canvas,
                (r.x + 8.0 * s, name_bar.y + 16.5 * s),
                &fitted,
                12.8 * s,
                ui.face_r,
                ink,
            );
            if mine {
                let bw = 28.0 * s;
                let bh = 18.0 * s;
                let by = name_bar.y + 3.0 * s;
                let cam_r = Rect::new(r.x + r.w - 6.0 * s - bw, by, bw, bh);
                let mic_r = Rect::new(cam_r.x - 4.0 * s - bw, by, bw, bh);
                for (br, lbl, on, hit) in [
                    (mic_r, "Mic", ui.local_mic, Hit::MicToggle),
                    (cam_r, "Cam", ui.local_cam, Hit::CamToggle),
                ] {
                    canvas.rounded(br, 4.0 * s, if on { p.accent } else { Rgba(0, 0, 0, 150) });
                    text.draw_centred(
                        canvas,
                        (br.x + br.w * 0.5, br.y + br.h * 0.5 + 3.5 * s),
                        lbl,
                        9.5 * s,
                        ui.face_b,
                        if on { p.on_accent } else { Rgba(255, 255, 255, 230) },
                    );
                    ui.hits.push((br, hit));
                }
            }
            if let Some(encoder) = room.state.cannot_play(member.id) {
                ui.cannot_play_tag(canvas, text, p, r, encoder);
            }
            let drop = (host).then_some(DropTo::Member(member.id));
            ui.tile_frame(canvas, p, r, drop, false);
            if let Some(drop) = drop {
                ui.drops.push((r, drop));
            }
            for (at, seat) in room.state.seats_of(member.id).into_iter().enumerate() {
                if ui.drag.is_some_and(|d| d.started && d.seat == seat) {
                    continue;
                }
                let icon = Rect::new(
                    r.x + 5.0 * s + at as f32 * 36.0 * s,
                    r.y + 5.0 * s,
                    32.0 * s,
                    32.0 * s,
                );
                canvas.shadow(icon, 6.0 * s, 3.0 * s, 1.0 * s, Rgba(0, 0, 0, 128));
                ui.pad_icon(canvas, text, p, theme, icon, seat, 255);
                if host {
                    ui.hits.push((icon, Hit::Pad(seat)));
                }
            }
        };

        if let Some(me) = me.as_ref().filter(|_| !viewer) {
            tile(self, canvas, text, me, true, x);
            x += tile_w + gap;
        }
        for member in &others {
            tile(self, canvas, text, member, false, x);
            x += tile_w + gap;
        }

        if invites {
            self.draw_invite(canvas, text, p, Rect::new(x, y, tile_w, tile_h));
        }
        canvas.pop_clip();
        // The chat's place on the bar's right, behind its dock.
        let _ = slot;
    }

    /// **The tag on someone's tile whose decoder does not take the stream's encoder**: they see
    /// no picture, and the host can choose another encoder in the stream's settings.
    fn cannot_play_tag(
        &self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        tile: Rect,
        encoder: &str,
    ) {
        let s = self.scale;
        let size = 10.5 * s;
        let room_for = tile.w - 2.0 * 5.0 * s - 16.0 * s;
        let long = format!("Can't decode {encoder}");
        let words = if text.width(&long, size, self.face_b) <= room_for {
            long
        } else {
            format!("No {encoder}")
        };
        let w = text.width(&words, size, self.face_b) + 16.0 * s;
        let tag = Rect::new(tile.x + tile.w - 5.0 * s - w, tile.y + 5.0 * s, w, 20.0 * s);
        canvas.shadow(tag, 6.0 * s, 2.0 * s, 1.0 * s, Rgba(0, 0, 0, 110));
        canvas.rounded(tag, 10.0 * s, p.danger);
        text.draw_centred(
            canvas,
            (tag.x + tag.w / 2.0, tag.y + 14.0 * s),
            &words,
            size,
            self.face_b,
            Rgba(255, 255, 255, 255),
        );
    }

    fn draw_invite(&mut self, canvas: &mut Canvas<'_>, text: &mut Text, p: &Palette, r: Rect) {
        let s = self.scale;
        dashes(canvas, r, 10.0 * s, 2.0 * s, p.border_soft);
        // The card turns over: narrower to its middle, then the other side widens.
        let t = self.invite_since.map_or(1.0, |since| {
            (Instant::now().duration_since(since).as_secs_f32() / FLIP.as_secs_f32()).min(1.0)
        });
        if t >= 1.0 {
            self.turned = true;
        }
        let eased = 1.0 - (1.0 - t).powi(3);
        let (back, squash) = if self.invite {
            (eased >= 0.5, (std::f32::consts::PI * eased).cos().abs())
        } else {
            (eased < 0.5, (std::f32::consts::PI * eased).cos().abs())
        };
        let face = Rect::new(r.x + r.w * (1.0 - squash) / 2.0, r.y, r.w * squash, r.h);
        if face.w < 2.0 {
            return;
        }
        canvas.push_clip(face);
        if back {
            self.hits.push((r, Hit::Inside));
            let inner =
                Rect::new(face.x + 12.0 * s, r.y + 12.0 * s, face.w - 24.0 * s, r.h - 24.0 * s);
            let bh = 40.0 * s;
            let total = 2.0 * bh + 8.0 * s;
            let mut by = inner.y + (inner.h - total) / 2.0;
            for (play, label) in [(true, "Player Invite Link"), (false, "Viewer Invite Link")] {
                let b = Rect::new(inner.x, by, inner.w, bh);
                let flash = self
                    .flash
                    .as_ref()
                    .filter(|_| self.copied == play)
                    .map(|(words, _)| words.clone());
                let words = flash.unwrap_or_else(|| label.to_owned());
                crate::style::draw_button(
                    canvas,
                    text,
                    b,
                    Some(ui::LINK),
                    &words,
                    true,
                    self.hovered(b),
                    &self.theme,
                    s,
                );
                if self.invite && t >= 1.0 {
                    self.hits.push((b, Hit::InviteLink(play)));
                }
                by += bh + 8.0 * s;
            }
        } else {
            let (cx, cy) = (face.x + face.w / 2.0, r.y + r.h / 2.0);
            let b = Rect::new(r.x + r.w / 2.0 - 28.0 * s, cy - 28.0 * s, 56.0 * s, 56.0 * s);
            canvas.circle((cx, cy), 30.0 * s * squash.max(0.2), Rgba(0, 0, 0, 60));
            canvas.circle(
                (cx, cy),
                28.0 * s * squash.max(0.2),
                if self.hovered(b) { p.accent_strong } else { p.accent },
            );
            text.draw_centred(
                canvas,
                (cx, cy + 8.5 * s),
                ui::PLUS,
                24.0 * s,
                Face::Icons,
                p.on_accent,
            );
            if !self.invite {
                self.hits.push((b, Hit::InviteFront));
            }
        }
        canvas.pop_clip();
    }

    fn time(&self, at: u64) -> String {
        if at == 0 {
            return String::new();
        }
        let minutes = (at / 60_000) as i64 + i64::from(self.utc_offset_minutes);
        let day = minutes.rem_euclid(24 * 60);
        format!("{:02}:{:02}", day / 60, day % 60)
    }

    #[allow(clippy::too_many_lines)]
    fn draw_chat(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        room: &RoomView,
        (w, h): (f32, f32),
        small: bool,
    ) {
        let s = self.scale;
        let bar = self.bar_height;
        let pad = if small { 5.0 * s } else { 10.0 * s };
        let width = if small { 170.0 * s } else { 300.0 * s };
        let tile_room = self.crowded && !self.chat_open;
        let closed_h = bar - 2.0 * pad;
        let open_h = (h * 0.5 + bar / 2.0 - pad).min(h - 2.0 * pad);
        let (dw, dh) = if self.chat_open {
            (width, open_h)
        } else if tile_room {
            (36.0 * s, closed_h)
        } else {
            (width, closed_h)
        };
        let dock = Rect::new(w - pad - dw, h - pad - dh, dw, dh);
        if self.chat_open {
            canvas.shadow(dock, 14.0 * s, 16.0 * s, -4.0 * s, Rgba(0, 0, 0, 140));
        }
        crate::style::draw_surface(canvas, dock, &self.theme, s, p.surface, self.chat_open);
        if tile_room {
            // Crowded: only the chat's tab, with a dot for what was not read.
            text.draw_centred(
                canvas,
                (dock.x + dock.w / 2.0, dock.y + dock.h / 2.0 + 6.0 * s),
                icon::CHAT,
                17.6 * s,
                Face::Icons,
                p.accent_text,
            );
            if self.unread {
                canvas.circle((dock.x + dock.w - 10.0 * s, dock.y + 12.0 * s), 4.0 * s, p.danger);
            }
            self.hits.push((dock, Hit::Chat));
            return;
        }
        canvas.push_clip(dock);
        let form_h = 40.0 * s;
        let banner_h = if self.reply_to.is_some() { 30.0 * s } else { 0.0 };
        let form = Rect::new(dock.x, dock.y + dock.h - form_h, dock.w, form_h);
        let list = Rect::new(dock.x, dock.y, dock.w, dock.h - form_h - banner_h);
        self.hits.push((dock, Hit::Chat));

        // The messages, newest at the bottom.
        canvas.push_clip(list);
        let lines = self.chat_lines.clone();
        let inner_w = list.w - 32.0 * s;
        let mut blocks: Vec<(f32, usize)> = Vec::with_capacity(lines.len());
        for (at, line) in lines.iter().enumerate() {
            let height = if line.from == u32::MAX {
                let wrapped = text.wrap(&line.text, 12.8 * s, self.face_r, list.w - 48.0 * s, 4);
                16.0 * s + wrapped.len() as f32 * 16.0 * s
            } else {
                let body = text.wrap(&line.text, 14.0 * s, self.face_r, inner_w, 40);
                let quote = if line.reply_to.is_some() { 26.0 * s } else { 0.0 };
                8.0 * s + 20.0 * s + quote + body.len() as f32 * 19.6 * s
            };
            blocks.push((height, at));
        }
        let total: f32 = blocks.iter().map(|(h, _)| h).sum::<f32>() + 16.0 * s;
        let max_scroll = (total - list.h).max(0.0);
        self.chat_scroll = self.chat_scroll.min(max_scroll);
        let mut y = list.y + list.h - total + self.chat_scroll + 8.0 * s;
        let me = room.you;
        for (height, at) in blocks {
            let line = &lines[at];
            let r = Rect::new(list.x, y, list.w, height);
            if r.y + r.h < list.y || r.y > list.y + list.h {
                y += height;
                continue;
            }
            if line.from == u32::MAX {
                let wrapped = text.wrap(&line.text, 12.8 * s, self.face_r, list.w - 48.0 * s, 4);
                let mid = y + 8.0 * s + 8.0 * s;
                canvas.fill(
                    Rect::new(list.x + 16.0 * s, mid - 0.5 * s, list.w - 32.0 * s, 1.0 * s),
                    p.border_soft,
                );
                for (i, l) in wrapped.iter().enumerate() {
                    let lw = text.width(l, 12.8 * s, self.face_r);
                    let ly = y + 8.0 * s + i as f32 * 16.0 * s;
                    canvas.fill(
                        Rect::new(
                            list.x + (list.w - lw) / 2.0 - 8.0 * s,
                            ly,
                            lw + 16.0 * s,
                            16.0 * s,
                        ),
                        p.surface,
                    );
                    text.draw_centred(
                        canvas,
                        (list.x + list.w / 2.0, ly + 12.0 * s),
                        l,
                        12.8 * s,
                        self.face_r,
                        p.muted,
                    );
                }
                y += height;
                continue;
            }
            let lit = self.hovered(r) && self.chat_open;
            if lit {
                canvas.fill(r, p.surface_alt);
            }
            let mine = line.from == me;
            let sender = if mine { "You".to_owned() } else { line.name.clone() };
            let mut ly = y + 4.0 * s + 15.0 * s;
            let sw = text.draw(
                canvas,
                (list.x + 16.0 * s, ly),
                &sender,
                14.4 * s,
                self.face_b,
                if mine { p.accent } else { p.text },
            );
            text.draw(
                canvas,
                (list.x + 16.0 * s + sw + 8.0 * s, ly),
                &self.time(line.at),
                11.2 * s,
                self.face_r,
                p.muted,
            );
            ly += 5.0 * s;
            if let Some(answered) = line.reply_to {
                let quoted = lines.iter().find(|l| l.id == answered);
                let q = Rect::new(list.x + 16.0 * s, ly, inner_w, 22.0 * s);
                canvas.rounded(q, 4.0 * s, p.surface_alt);
                canvas.fill(Rect::new(q.x, q.y, 3.0 * s, q.h), p.accent_border);
                let words = quoted.map_or_else(
                    || "...".to_owned(),
                    |l| {
                        let cut: String = l.text.chars().take(QUOTE_CHARS).collect();
                        let more = if l.text.chars().count() > QUOTE_CHARS { "..." } else { "" };
                        format!("{}  {cut}{more}", l.name)
                    },
                );
                let fitted = text.fit(&words, 13.6 * s, self.face_r, q.w - 16.0 * s).into_owned();
                text.draw(
                    canvas,
                    (q.x + 8.0 * s, q.y + 15.5 * s),
                    &fitted,
                    13.6 * s,
                    self.face_r,
                    p.muted,
                );
                ly += 26.0 * s;
            }
            for body in text.wrap(&line.text, 14.0 * s, self.face_r, inner_w, 40) {
                ly += 19.6 * s;
                text.draw(
                    canvas,
                    (list.x + 16.0 * s, ly - 5.0 * s),
                    &body,
                    14.0 * s,
                    self.face_r,
                    p.text,
                );
            }
            if lit && line.id != 0 {
                let b = Rect::new(r.x + r.w - 40.0 * s, r.y - 2.0 * s, 32.0 * s, 28.0 * s);
                crate::style::draw_surface(canvas, b, &self.theme, s * 0.6, p.surface, false);
                text.draw_centred(
                    canvas,
                    (b.x + b.w / 2.0, b.y + 19.0 * s),
                    icon::REPLY,
                    14.4 * s,
                    Face::Icons,
                    if self.hovered(b) { p.text } else { p.muted },
                );
                self.hits.push((b, Hit::Reply(line.id)));
            }
            y += height;
        }
        canvas.pop_clip();

        if let Some((_, to)) = self.reply_to.clone() {
            let b = Rect::new(dock.x, form.y - banner_h, dock.w, banner_h);
            canvas.fill(b, p.surface_alt);
            canvas.fill(Rect::new(b.x, b.y, b.w, 1.0 * s), p.border_soft);
            let lead = "Replying to ";
            let lw = text.draw(
                canvas,
                (b.x + 24.0 * s, b.y + 19.5 * s),
                lead,
                12.8 * s,
                self.face_r,
                p.muted,
            );
            let fitted = text.fit(&to, 12.8 * s, self.face_b, b.w - 80.0 * s - lw).into_owned();
            text.draw(
                canvas,
                (b.x + 24.0 * s + lw, b.y + 19.5 * s),
                &fitted,
                12.8 * s,
                self.face_b,
                p.text,
            );
            let x = Rect::new(b.x + b.w - 34.0 * s, b.y, 30.0 * s, b.h);
            text.draw_centred(
                canvas,
                (x.x + x.w / 2.0, b.y + 20.0 * s),
                ui::CLOSE,
                14.0 * s,
                Face::Icons,
                p.muted,
            );
            self.hits.push((x, Hit::CancelReply));
        }

        canvas.fill(form, p.bg);
        canvas.fill(Rect::new(form.x, form.y, form.w, 1.0 * s), p.border_soft);
        let field = Rect::new(form.x + 8.0 * s + 4.8 * s, form.y, form.w - 70.0 * s, form_h);
        let typing = self.input == Some(Input::Chat);
        if self.typed.is_empty() && !typing {
            text.draw(
                canvas,
                (field.x, field.y + 25.0 * s),
                "Type a message...",
                14.4 * s,
                self.face_r,
                p.muted,
            );
        } else {
            let shown = text.fit_tail(&self.typed, 14.4 * s, self.face_r, field.w).to_owned();
            let tw = text.draw(
                canvas,
                (field.x, field.y + 25.0 * s),
                &shown,
                14.4 * s,
                self.face_r,
                p.text,
            );
            if typing && crate::draw::caret_visible(Instant::now()) {
                canvas.fill(
                    Rect::new(field.x + tw + 1.0 * s, field.y + 12.0 * s, 1.5 * s, 17.0 * s),
                    p.accent,
                );
            }
        }
        let send = Rect::new(
            form.x + form.w - 8.0 * s - 44.0 * s,
            form.y + 4.0 * s,
            44.0 * s,
            form_h - 8.0 * s,
        );
        if self.hovered(send) {
            canvas.rounded(send, 8.0 * s, p.accent_soft);
        }
        text.draw_centred(
            canvas,
            (send.x + send.w / 2.0, send.y + 23.0 * s),
            icon::SEND,
            19.2 * s,
            Face::Icons,
            if self.hovered(send) { p.accent_text.lighten(0.2) } else { p.accent_text },
        );
        self.hits.push((send, Hit::ChatSend));
        canvas.pop_clip();
    }

    fn draw_knocks(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        (w, bottom): (f32, f32),
    ) -> f32 {
        if self.knocks.is_empty() {
            return bottom;
        }
        let s = self.scale;
        let width = (320.0 * s).min(w - 20.0 * s);
        let x = w - 10.0 * s - width;
        let mut y = bottom - 10.0 * s;
        let btn_h = 28.0 * s;
        let gap = 6.0 * s;
        let btn_w = (width - 24.0 * s - 2.0 * gap) / 3.0;
        let height = 12.0 * s + 20.0 * s + 8.0 * s + btn_h + 12.0 * s;
        for (i, knock) in self.knocks.clone().iter().enumerate().rev() {
            let r = Rect::new(x, y - height, width, height);
            crate::style::draw_surface(canvas, r, &self.theme, s, p.surface_alt, true);
            let want = match knock.wants {
                Role::Player => "wants to play",
                _ => "wants to watch",
            };
            let title = format!("{} {want}", knock.name);
            let fitted = text.fit(&title, 13.6 * s, self.face_b, width - 24.0 * s).into_owned();
            text.draw(
                canvas,
                (r.x + 12.0 * s, r.y + 24.0 * s),
                &fitted,
                13.6 * s,
                self.face_b,
                p.accent_text,
            );
            let by = r.y + r.h - 12.0 * s - btn_h;
            let choices = [
                ("Play", Some(Role::Player), p.accent),
                ("Watch", Some(Role::Viewer), p.surface),
                ("Deny", None, p.danger),
            ];
            for (c, (label, role, fill)) in choices.into_iter().enumerate() {
                let br = Rect::new(r.x + 12.0 * s + c as f32 * (btn_w + gap), by, btn_w, btn_h);
                let hit = Hit::Admit(i, role);
                let lit = self.pointer.is_some_and(|at| br.contains(at));
                crate::style::draw_surface(
                    canvas,
                    br,
                    &self.theme,
                    s,
                    if lit { fill.alpha(220) } else { fill },
                    false,
                );
                let ink =
                    if role == Some(Role::Viewer) { p.text } else { Rgba(255, 255, 255, 255) };
                text.draw_centred(
                    canvas,
                    (br.x + br.w / 2.0, br.y + br.h / 2.0 + 4.5 * s),
                    label,
                    12.4 * s,
                    self.face_b,
                    ink,
                );
                self.hits.push((br, hit));
            }
            y -= height + 8.0 * s;
        }
        y + 10.0 * s
    }

    fn draw_peeks(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        (w, bottom): (f32, f32),
    ) {
        if self.chat_open || self.peeks.is_empty() {
            return;
        }
        let s = self.scale;
        let width = 300.0 * s;
        let x = w - 10.0 * s - width;
        let mut y = bottom - 10.0 * s;
        for peek in self.peeks.clone().iter().rev() {
            let body = text.wrap(&peek.text, 13.6 * s, self.face_r, width - 24.0 * s, 4);
            let height = 16.0 * s + 17.0 * s + body.len() as f32 * 18.0 * s;
            let r = Rect::new(x, y - height, width, height);
            crate::style::draw_surface(canvas, r, &self.theme, s, p.surface_alt, true);
            text.draw(
                canvas,
                (r.x + 12.0 * s, r.y + 20.0 * s),
                &peek.sender,
                13.6 * s,
                self.face_b,
                p.accent_text,
            );
            let mut ly = r.y + 20.0 * s;
            for l in body {
                ly += 18.0 * s;
                text.draw(canvas, (r.x + 12.0 * s, ly), &l, 13.6 * s, self.face_r, p.text);
            }
            self.hits.push((r, Hit::Peek));
            y -= height + 8.0 * s;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_people(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        theme: &Theme,
        room: &RoomView,
        (w, h): (f32, f32),
    ) {
        let s = self.scale;
        let mut people: Vec<&Member> = room.state.members.iter().collect();
        people.sort_by_key(|m| match m.role {
            Role::Host => 0,
            Role::Player => 1,
            Role::Viewer => 2,
        });
        let row_h = 48.0 * s;
        let head = 44.0 * s;
        let width = (340.0 * s).min(w - 40.0 * s);
        let height = (head + 12.0 * s + row_h * people.len() as f32)
            .min((420.0 * s).min(h - self.bar_height - 30.0 * s));
        let r = Rect::new(20.0 * s, h - self.bar_height - 10.0 * s - height, width, height);
        crate::style::draw_surface(canvas, r, &self.theme, s, p.surface, true);
        canvas.push_clip(r);
        let header = Rect::new(r.x, r.y, r.w, head);
        canvas.fill(header, p.surface_alt);
        canvas.fill(Rect::new(r.x, r.y + head - 1.0 * s, r.w, 1.0 * s), p.border_soft);
        text.draw(
            canvas,
            (r.x + 14.0 * s, r.y + 27.0 * s),
            "People",
            15.0 * s,
            self.face_b,
            p.text,
        );
        let n = people.len().to_string();
        let nw = text.width(&n, 12.0 * s, self.face_b).max(8.0 * s) + 14.0 * s;
        let pill = Rect::new(r.x + r.w - 14.0 * s - nw, r.y + 13.0 * s, nw, 18.0 * s);
        canvas.rounded(pill, 9.0 * s, p.accent_soft);
        canvas.outline(pill, 9.0 * s, 1.0 * s, p.accent_border);
        text.draw_centred(
            canvas,
            (pill.x + pill.w / 2.0, pill.y + 13.5 * s),
            &n,
            12.0 * s,
            self.face_b,
            p.accent_text,
        );
        let mut y = r.y + head + 6.0 * s;
        for member in people {
            let row = Rect::new(r.x + 6.0 * s, y, r.w - 12.0 * s, row_h - 4.0 * s);
            if self.hovered(row) {
                canvas.rounded(row, 8.0 * s, p.hover);
            }
            let (cx, cy) = (row.x + 8.0 * s + 16.0 * s, row.y + row.h / 2.0);
            canvas.circle((cx, cy), 16.0 * s, p.accent_soft);
            canvas.ring((cx, cy), 16.0 * s, 1.0 * s, p.accent_border);
            let initial: String =
                member.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            text.draw_centred(
                canvas,
                (cx, cy + 5.0 * s),
                &initial,
                14.0 * s,
                self.face_b,
                p.accent_text,
            );
            let tx = cx + 16.0 * s + 10.0 * s;
            let seats = room.state.seats_of(member.id);
            let chips_w = seats.len() as f32 * 34.0 * s;
            let mine = member.id == room.you;
            let name_w = row.x + row.w - tx - chips_w - 8.0 * s;
            let fitted = text
                .fit(
                    &member.name,
                    14.4 * s,
                    self.face_r,
                    name_w - if mine { 40.0 * s } else { 0.0 },
                )
                .into_owned();
            let nw =
                text.draw(canvas, (tx, row.y + 19.0 * s), &fitted, 14.4 * s, self.face_r, p.text);
            if mine {
                text.draw(
                    canvas,
                    (tx + nw, row.y + 19.0 * s),
                    " (you)",
                    14.4 * s,
                    self.face_r,
                    p.muted,
                );
            }
            let role = match member.role {
                Role::Host => "Runs the session",
                Role::Player => "Player",
                Role::Viewer => "Viewer",
            };
            let rw =
                text.draw(canvas, (tx, row.y + 35.0 * s), role, 12.0 * s, self.face_r, p.muted);
            if let Some(encoder) = room.state.cannot_play(member.id) {
                let words = format!("  ·  Can't decode {encoder}");
                let fitted = text.fit(&words, 12.0 * s, self.face_b, name_w - rw).into_owned();
                text.draw(
                    canvas,
                    (tx + rw, row.y + 35.0 * s),
                    &fitted,
                    12.0 * s,
                    self.face_b,
                    p.danger,
                );
            }
            let mut cx = row.x + row.w - 8.0 * s - chips_w;
            for seat in seats {
                let w0 = text.draw(
                    canvas,
                    (cx, cy + 5.0 * s),
                    ui::CONTROLLER,
                    13.0 * s,
                    Face::Icons,
                    p.accent_text,
                );
                text.draw(
                    canvas,
                    (cx + w0 + 3.0 * s, cy + 5.0 * s),
                    &(seat + 1).to_string(),
                    12.0 * s,
                    self.face_b,
                    theme.colours.player(seat),
                );
                cx += 34.0 * s;
            }
            y += row_h;
            if y > r.y + r.h {
                break;
            }
        }
        canvas.pop_clip();
        self.hits.push((r, Hit::Inside));
    }

    /// **The games menu**, the host's start menu: the game that plays in a header as the pause
    /// menu shows it (its banner feathered behind, a status badge, its emulator's wordmark, its
    /// cover with its logo or name, and what it is), and under it the front end's own landing
    /// ([`RoomUi::picker`]), which the front end draws there.
    fn draw_games(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        room: &RoomView,
        (w, h): (f32, f32),
    ) {
        let s = self.scale;
        let theme = self.theme;
        let c = theme.colours;
        let width = (w - 40.0 * s).min(1400.0 * s);
        let height = (h - self.bar_height - 40.0 * s).max(260.0 * s);
        let r = Rect::new(20.0 * s, h - self.bar_height - 20.0 * s - height, width, height);
        crate::style::draw_surface(canvas, r, &theme, s, c.panel, true);
        self.hits.push((r, Hit::Inside));
        canvas.push_clip(r);
        let playing = &room.state.game;
        let art = self.art.get(&playing.id).cloned().unwrap_or_else(|| GameArt {
            name: playing.title.clone(),
            system: system_at(&playing.system).unwrap_or(0),
            ..GameArt::default()
        });
        let sys = &crate::SYSTEMS[art.system.min(crate::SYSTEMS.len() - 1)];
        let head = Rect::new(r.x, r.y, r.w, 78.0 * s);
        if let Some(hero) = art.hero.as_deref().or(art.blur.as_deref()) {
            let light = crate::style::is_light(c.background);
            canvas.image_feathered(
                head,
                0.0,
                hero,
                if light { 0.22 } else { 0.4 },
                true,
                [0.0, 0.0, 0.0, 0.85],
            );
        }
        canvas.fill(Rect::new(head.x, head.y, head.w, 3.0 * s), c.system(art.system));
        canvas.fill(Rect::new(head.x, head.y + head.h - 1.0, head.w, 1.0), c.high);
        let mut x = head.x + 16.0 * s;
        let top = head.y + 14.0 * s;
        if let Some(cover) = art.cover.as_deref() {
            let cr = Rect::new(x, top, 40.0 * s, 52.0 * s);
            canvas.fill(cr, c.background);
            canvas.image_contain(cr, cover, 1.0);
            canvas.outline(cr, 0.0, 1.0, c.high);
            x += cr.w + 12.0 * s;
        }
        let (badge, badge_col) = if room.state.changing.is_some() {
            ("STARTING THE NEXT GAME", c.accent)
        } else {
            ("NOW PLAYING", c.accent)
        };
        canvas.fill(Rect::new(x, top + 2.0 * s, 7.0 * s, 7.0 * s), badge_col);
        let bw = text.draw(
            canvas,
            (x + 12.0 * s, top + 9.5 * s),
            badge,
            10.0 * s,
            Face::MonoBold,
            badge_col,
        );
        if let Some(wm) = crate::style::emulator_wordmark_by_folder(sys.folder) {
            crate::style::draw_wordmark_badge(
                canvas,
                &wm,
                x + 12.0 * s + bw + 12.0 * s,
                top - 2.0 * s,
                16.0 * s,
                80.0 * s,
            );
        }
        let mut details = vec![sys.label.to_owned()];
        if let Some(year) = art.year {
            details.push(year.to_string());
        }
        if let Some(stage) = art.stage {
            details.push(stage.words().to_owned());
        }
        details.push(format!("{} in the room", room.state.members.len()));
        let sub = details.join("  \u{b7}  ");
        let tw = head.x + head.w - 16.0 * s - x;
        if let Some(logo) = art.logo.as_deref() {
            let shape = logo.shape().max(0.2);
            let lh = 26.0 * s;
            let lw = (lh * shape).min(tw.min(320.0 * s));
            canvas.image_contain(Rect::new(x, top + 16.0 * s, lw, lh), logo, 1.0);
        } else {
            let name = text.fit(&art.name, 17.0 * s, theme.types.heading.face, tw).into_owned();
            text.draw(
                canvas,
                (x, top + 36.0 * s),
                &name,
                17.0 * s,
                theme.types.heading.face,
                c.text,
            );
        }
        let sub = text.fit(&sub, 10.5 * s, Face::Mono, tw).into_owned();
        text.draw(canvas, (x, top + 56.0 * s), &sub, 10.5 * s, Face::Mono, c.dim);
        canvas.pop_clip();
        // The front end's landing, under the header, with an edge of the panel around it.
        let inset = 4.0 * s;
        self.picker = Some(
            Rect::new(
                r.x + inset,
                head.y + head.h,
                r.w - 2.0 * inset,
                r.y + r.h - inset - (head.y + head.h),
            )
            .snapped(),
        );
        let _ = (p, text);
    }

    fn draw_name(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        name: &str,
        (w, h): (f32, f32),
    ) {
        let s = self.scale;
        canvas.fill(Rect::new(0.0, 0.0, w, h), Rgba(0, 0, 0, 153));
        self.hits.push((Rect::new(0.0, 0.0, w, h), Hit::Inside));
        let r = Rect::new((w - 400.0 * s) / 2.0, (h - 230.0 * s) / 2.0, 400.0 * s, 230.0 * s);
        crate::style::draw_surface(canvas, r, &self.theme, s, p.surface, true);
        let x = r.x + 24.0 * s;
        text.draw(canvas, (x, r.y + 44.0 * s), "Welcome!", 18.7 * s, self.face_b, p.accent_text);
        text.draw(
            canvas,
            (x, r.y + 76.0 * s),
            "Please choose a username to join the session.",
            14.4 * s,
            self.face_r,
            p.muted,
        );
        let field = Rect::new(x, r.y + 96.0 * s, r.w - 48.0 * s, 44.0 * s);
        let typing = self.input == Some(Input::Name);
        canvas.rounded(field, 10.0 * s, p.bg);
        canvas.outline(field, 10.0 * s, 1.0 * s, if typing { p.accent } else { p.border_strong });
        if name.is_empty() {
            text.draw(
                canvas,
                (field.x + 12.0 * s, field.y + 28.0 * s),
                "Your Name",
                16.0 * s,
                self.face_r,
                p.muted,
            );
        } else {
            let tw = text.draw(
                canvas,
                (field.x + 12.0 * s, field.y + 28.0 * s),
                name,
                16.0 * s,
                self.face_r,
                p.text,
            );
            if typing && crate::draw::caret_visible(Instant::now()) {
                canvas.fill(
                    Rect::new(field.x + 13.0 * s + tw, field.y + 12.0 * s, 1.5 * s, 20.0 * s),
                    p.accent,
                );
            }
        }
        self.hits.push((field, Hit::NameInput));
        let join = Rect::new(x, field.y + field.h + 16.0 * s, r.w - 48.0 * s, 44.0 * s);
        crate::style::draw_button(
            canvas,
            text,
            join,
            None,
            "Join",
            true,
            self.hovered(join),
            &self.theme,
            s,
        );
        self.hits.push((join, Hit::NameJoin));
    }

    fn draw_ended(&mut self, canvas: &mut Canvas<'_>, text: &mut Text, p: &Palette, reason: &str) {
        let s = self.scale;
        let (w, h) = canvas.size();
        canvas.fill(Rect::new(0.0, 0.0, w, h), Rgba(0, 0, 0, 217));
        text.draw_centred(
            canvas,
            (w / 2.0, h / 2.0 - 10.0 * s),
            "Disconnected",
            32.0 * s,
            self.face_b,
            p.accent_text,
        );
        text.draw_centred(
            canvas,
            (w / 2.0, h / 2.0 + 30.0 * s),
            "The session has ended.",
            17.6 * s,
            self.face_r,
            p.text,
        );
        if !reason.is_empty() {
            text.draw_centred(
                canvas,
                (w / 2.0, h / 2.0 + 58.0 * s),
                reason,
                14.0 * s,
                self.face_r,
                p.muted,
            );
        }
    }
}

/// Leaves a tile transparent, for the camera that is played under the bar's picture, and gives the
/// part of it that shows.
fn open_tile(canvas: &mut Canvas<'_>, r: Rect) -> Rect {
    let c = canvas.clip_rect();
    let (x0, y0) = (r.x.max(c.x).max(0.0), r.y.max(c.y).max(0.0));
    let (x1, y1) = ((r.x + r.w).min(c.x + c.w), (r.y + r.h).min(c.y + c.h));
    let shown = Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0));
    let (w, h) = canvas.size();
    let (w, h) = (w as usize, h as usize);
    let span = |a: f32, len: f32, most: usize| {
        let from = (a.round() as usize).min(most);
        from..((a + len).round() as usize).min(most).max(from)
    };
    let columns = span(shown.x, shown.w, w);
    let rows = span(shown.y, shown.h, h);
    if canvas.is_gpu() || canvas.is_inspecting() {
        return shown;
    }
    let pixels = canvas.pixels_mut();
    for row in rows {
        pixels[(row * w + columns.start) * 4..(row * w + columns.end) * 4].fill(0);
    }
    shown
}

/// A dashed border around a rectangle, its corners left out.
fn dashes(canvas: &mut Canvas<'_>, r: Rect, radius: f32, width: f32, colour: Rgba) {
    let dash = width * 3.0;
    let gap = width * 2.5;
    let mut x = r.x + radius;
    while x < r.x + r.w - radius {
        let len = dash.min(r.x + r.w - radius - x);
        canvas.fill(Rect::new(x, r.y, len, width), colour);
        canvas.fill(Rect::new(x, r.y + r.h - width, len, width), colour);
        x += dash + gap;
    }
    let mut y = r.y + radius;
    while y < r.y + r.h - radius {
        let len = dash.min(r.y + r.h - radius - y);
        canvas.fill(Rect::new(r.x, y, width, len), colour);
        canvas.fill(Rect::new(r.x + r.w - width, y, width, len), colour);
        y += dash + gap;
    }
    for (cx, cy, sx, sy) in [
        (r.x + radius, r.y + radius, -1.0f32, -1.0f32),
        (r.x + r.w - radius, r.y + radius, 1.0, -1.0),
        (r.x + radius, r.y + r.h - radius, -1.0, 1.0),
        (r.x + r.w - radius, r.y + r.h - radius, 1.0, 1.0),
    ] {
        let steps = 5;
        for i in 0..=steps {
            if i % 2 == 1 {
                continue;
            }
            let a = std::f32::consts::FRAC_PI_2 * i as f32 / steps as f32;
            let (px, py) = (
                cx + sx * (radius - width / 2.0) * a.cos(),
                cy + sy * (radius - width / 2.0) * a.sin(),
            );
            canvas.circle((px, py), width / 2.0, colour);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_stream::room::{Game, Links, RoomState};

    fn room(you: u32) -> RoomView {
        let member = |id, role| Member {
            id,
            name: format!("m{id}"),
            role,
            client: "web".into(),
            plays: None,
            camera: false,
            mic: false,
        };
        RoomView {
            state: RoomState {
                id: "r".into(),
                game: Game {
                    id: "g1".into(),
                    title: "One".into(),
                    system: "md".into(),
                    generation: 1,
                },
                seats: [Some(1), Some(2), None, None],
                members: vec![
                    member(1, Role::Host),
                    member(2, Role::Player),
                    member(3, Role::Viewer),
                ],
                changing: None,
                listed: true,
                theme: None,
                encoder: None,
                speaker: None,
            },
            you,
            links: (you == 1).then(|| Links { play: "P".into(), watch: "W".into() }),
            chat: Vec::new(),
            games: vec![("g1".into(), "One".into()), ("g2".into(), "Two".into())],
        }
    }

    fn drawn(ui: &mut RoomUi, room: &RoomView) -> Vec<u8> {
        let (w, h) = (1280u32, 720u32);
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let mut canvas = Canvas::new(&mut pixels, (w, h));
        ui.draw(&mut canvas, &crate::theme::ThemeSpec::default().resolve(Some(true), None), room);
        pixels
    }

    fn centre(ui: &RoomUi, hit: Hit) -> (f32, f32) {
        let (r, _) = ui.hits.iter().find(|(_, h)| *h == hit).copied().expect("drawn");
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    fn click(ui: &mut RoomUi, room: &RoomView, at: (f32, f32)) -> Vec<UiDoes> {
        ui.pointer(at, Pointer::Down, room);
        ui.pointer(at, Pointer::Up, room).1
    }

    #[test]
    fn the_bar_takes_its_height_from_the_game() {
        let mut ui = RoomUi::new();
        let r = room(1);
        drawn(&mut ui, &r);
        assert_eq!(ui.inset(), 200);
        let handle = centre(&ui, Hit::Handle);
        click(&mut ui, &r, handle);
        assert_eq!(ui.inset(), 0);
    }

    #[test]
    fn the_host_drags_a_controller_onto_a_tile_and_back() {
        let mut ui = RoomUi::new();
        let r = room(1);
        drawn(&mut ui, &r);
        let pad = centre(&ui, Hit::Pad(2));
        let tile = ui
            .drops
            .iter()
            .find(|(_, d)| *d == DropTo::Member(2))
            .map(|(r, _)| (r.x + r.w / 2.0, r.y + r.h - 40.0))
            .unwrap();
        ui.pointer(pad, Pointer::Down, &r);
        ui.pointer(tile, Pointer::Move, &r);
        let (_, does) = ui.pointer(tile, Pointer::Up, &r);
        assert_eq!(does, [UiDoes::Room(ToRoom::Seat { member: 2, seat: Some(2) })]);
        drawn(&mut ui, &r);
        let held = centre(&ui, Hit::Pad(1));
        let into = ui
            .drops
            .iter()
            .find(|(_, d)| *d == DropTo::Box)
            .map(|(r, _)| (r.x + r.w / 2.0, r.y + r.h / 2.0))
            .unwrap();
        ui.pointer(held, Pointer::Down, &r);
        ui.pointer(into, Pointer::Move, &r);
        assert_eq!(
            ui.pointer(into, Pointer::Up, &r).1,
            [UiDoes::Room(ToRoom::Release { seat: 1 })]
        );
    }

    #[test]
    fn a_player_cannot_drag_controllers_and_has_no_box() {
        let mut ui = RoomUi::new();
        let r = room(2);
        drawn(&mut ui, &r);
        assert!(!ui.drops.iter().any(|(_, d)| *d == DropTo::Box));
        assert!(
            !ui.hits.iter().any(|(_, h)| matches!(h, Hit::Pad(_) | Hit::Games | Hit::InviteFront))
        );
    }

    #[test]
    fn the_invite_card_turns_over_to_its_two_links() {
        let mut ui = RoomUi::new();
        let r = room(1);
        drawn(&mut ui, &r);
        let front = centre(&ui, Hit::InviteFront);
        click(&mut ui, &r, front);
        ui.invite_since = Some(Instant::now() - FLIP);
        drawn(&mut ui, &r);
        let watch = centre(&ui, Hit::InviteLink(false));
        assert_eq!(click(&mut ui, &r, watch), [UiDoes::Copy("W".into())]);
    }

    #[test]
    fn knocks_show_approval_buttons_and_repeat_nag() {
        let mut ui = RoomUi::new();
        let r = room(1);
        let knock =
            Knock { id: "k1".into(), name: "Alex".into(), wants: Role::Player, since: 1000 };
        assert!(ui.hear(&FromRoom::Knocks { knocks: vec![knock.clone()] }, 1));
        assert!(
            !ui.hear(&FromRoom::Knocks { knocks: vec![knock] }, 1),
            "same knock does not re-ring"
        );
        assert!(ui.next().is_some());
        assert!(!ui.take_nag(), "not due yet");
        ui.knock_nag_at = Some(Instant::now() - Duration::from_secs(1));
        assert!(ui.take_nag(), "repeat nag fires once elapsed");
        assert!(!ui.take_nag(), "rescheduled after firing");

        drawn(&mut ui, &r);
        let play = centre(&ui, Hit::Admit(0, Some(Role::Player)));
        let watch = centre(&ui, Hit::Admit(0, Some(Role::Viewer)));
        let deny = centre(&ui, Hit::Admit(0, None));
        assert!(watch.0 > play.0 && deny.0 > watch.0);

        let does = click(&mut ui, &r, play);
        assert_eq!(
            does,
            [UiDoes::Room(ToRoom::Admit { knock: "k1".into(), role: Some(Role::Player) })]
        );
        assert!(ui.knocks.is_empty());
        assert!(ui.knock_nag_at.is_none());

        // Also check Watch and Deny paths.
        let k2 = Knock { id: "k2".into(), name: "Bo".into(), wants: Role::Viewer, since: 2000 };
        assert!(ui.hear(&FromRoom::Knocks { knocks: vec![k2] }, 1));
        drawn(&mut ui, &r);
        let deny = centre(&ui, Hit::Admit(0, None));
        assert_eq!(
            click(&mut ui, &r, deny),
            [UiDoes::Room(ToRoom::Admit { knock: "k2".into(), role: None })]
        );
        assert!(ui.knocks.is_empty());
    }

    #[test]
    fn faces_speaking_and_local_media_toggles_work() {
        let mut ui = RoomUi::new();
        let mut r = room(1);
        let img = Arc::new(Image::new(vec![255; 4 * 4 * 4], (4, 4)));
        ui.set_face(2, Some(img));
        ui.set_speaking(2, true);
        assert!(ui.faces.contains_key(&2));
        assert_eq!(ui.speaking.get(&2).copied(), Some(true));

        // When member 2 has camera off in a state update, face is cleared.
        r.state.members[1].camera = false;
        ui.hear(&FromRoom::State { room: r.state.clone() }, 1);
        assert!(!ui.faces.contains_key(&2));
        assert_eq!(ui.speaking.get(&2).copied(), Some(true));

        // Local tile Mic and Cam toggle buttons emit UiDoes::Mic / Camera.
        drawn(&mut ui, &r);
        let mic = centre(&ui, Hit::MicToggle);
        assert_eq!(click(&mut ui, &r, mic), [UiDoes::Mic(true)]);
        assert!(ui.local_mic);
        let cam = centre(&ui, Hit::CamToggle);
        assert_eq!(click(&mut ui, &r, cam), [UiDoes::Camera(true)]);
        assert!(ui.local_cam);

        // A camera that the page plays leaves its tile open, and the bar tells where.
        r.state.members[1].camera = true;
        ui.set_live(2, true);
        let pixels = drawn(&mut ui, &r);
        let tile = ui.live_tiles()[0];
        assert_eq!((tile.member, tile.shown), (2, tile.rect));
        let at = |x: f32, y: f32| (y as usize * 1280 + x as usize) * 4 + 3;
        let middle = at(tile.rect.x + tile.rect.w / 2.0, tile.rect.y + tile.rect.h / 2.0);
        assert_eq!(pixels[middle], 0);

        // Removing member 2 clears speaking too.
        r.state.members.retain(|m| m.id != 2);
        ui.hear(&FromRoom::State { room: r.state.clone() }, 1);
        assert!(!ui.speaking.contains_key(&2));
    }

    #[test]
    fn the_chat_sends_a_reply_and_peeks_while_closed() {
        let mut ui = RoomUi::new();
        let r = room(1);
        let line =
            Line { id: 7, at: 0, from: 2, name: "m2".into(), text: "hi".into(), reply_to: None };
        assert!(ui.hear(&FromRoom::Chat(line), 1));
        assert_eq!(ui.peeks.len(), 1);
        drawn(&mut ui, &r);
        let dock = centre(&ui, Hit::Chat);
        click(&mut ui, &r, dock);
        assert!(ui.peeks.is_empty() && ui.typing());
        drawn(&mut ui, &r);
        ui.reply_to = Some((7, "m2".into()));
        assert_eq!(
            ui.text("yo\r"),
            [UiDoes::Room(ToRoom::Chat { text: "yo".into(), reply_to: Some(7) })]
        );
    }

    #[test]
    fn the_games_menu_leaves_the_library_its_place() {
        let mut ui = RoomUi::new();
        let r = room(1);
        drawn(&mut ui, &r);
        assert!(ui.picker().is_none());
        let games = centre(&ui, Hit::Games);
        click(&mut ui, &r, games);
        drawn(&mut ui, &r);
        let place = ui.picker().expect("the library's place");
        assert!(ui.in_picker((place.x + place.w / 2.0, place.y + place.h / 2.0)));
        ui.close_games();
        assert!(ui.picker().is_none());
    }

    #[test]
    fn a_guest_is_asked_their_name() {
        let mut ui = RoomUi::new();
        ui.ask_name("User-1");
        assert!(ui.typing());
        for _ in 0..6 {
            ui.text("\u{8}");
        }
        assert_eq!(ui.text("Sam\r"), [UiDoes::Room(ToRoom::Name { name: "Sam".into() })]);
        assert!(!ui.typing());
    }
}

#[cfg(test)]
mod pictures {
    use super::*;
    use forge_stream::room::{Game, Links, RoomState};

    /// Writes pictures of the room to look at: `ROOM_UI_PICTURES=folder`.
    #[test]
    #[ignore = "writes pictures to look at: ROOM_UI_PICTURES=folder"]
    fn draws_the_room() {
        let Ok(folder) = std::env::var("ROOM_UI_PICTURES") else { return };
        let member = |id, name: &str, role| Member {
            id,
            name: name.into(),
            role,
            client: "web".into(),
            plays: None,
            camera: false,
            mic: false,
        };
        let room = RoomView {
            state: RoomState {
                id: "r".into(),
                game: Game {
                    id: "g1".into(),
                    title: "Lunch Break".into(),
                    system: "nes".into(),
                    generation: 1,
                },
                seats: [Some(1), Some(2), None, None],
                members: vec![
                    member(1, "Ryan", Role::Host),
                    member(2, "Sam", Role::Player),
                    member(3, "Alex", Role::Viewer),
                ]
                .into_iter()
                .map(|m| Member {
                    plays: (m.id != 1).then(|| vec!["H.264".into(), "VP9".into()]),
                    ..m
                })
                .collect(),
                changing: None,
                listed: true,
                theme: None,
                encoder: Some("H.265".into()),
                speaker: None,
            },
            you: 1,
            links: Some(Links { play: "P".into(), watch: "W".into() }),
            chat: Vec::new(),
            games: (1..=14).map(|i| (format!("g{i}"), format!("Game number {i}"))).collect(),
        };
        let style = std::env::var("ROOM_UI_STYLE")
            .ok()
            .and_then(|v| crate::theme::UiStyle::parse(&v))
            .unwrap_or_default();
        let spec = crate::theme::ThemeSpec { style, ..crate::theme::ThemeSpec::default() };
        let theme = spec.resolve(Some(std::env::var("ROOM_UI_LIGHT").is_err()), None);
        let (w, h) = (1600u32, 900u32);
        let shoot = |ui: &mut RoomUi, name: &str| {
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            for (i, px) in pixels.chunks_mut(4).enumerate() {
                let y = (i as u32) / w;
                px.copy_from_slice(&[30, (40 + y / 8) as u8, 80, 255]);
            }
            let mut canvas = Canvas::new(&mut pixels, (w, h));
            ui.draw(&mut canvas, &theme, &room);
            std::fs::write(format!("{folder}/{name}.rgba"), &pixels).unwrap();
        };
        let mut ui = RoomUi::new();
        let line = |id, from, name: &str, text: &str, reply_to| Line {
            id,
            at: 1_766_300_000_000 + id * 60_000,
            from,
            name: name.into(),
            text: text.into(),
            reply_to,
        };
        ui.hear(&FromRoom::Notice { text: "Sam has joined the room.".into() }, 1);
        ui.hear(&FromRoom::Notice { text: "Gamepad 2 was assigned to Sam.".into() }, 1);
        ui.hear(
            &FromRoom::Chat(line(
                1,
                2,
                "Sam",
                "Ready when you are, this one is a long line to see how it wraps in the dock",
                None,
            )),
            1,
        );
        ui.hear(&FromRoom::Chat(line(2, 1, "Ryan", "Go!", Some(1))), 1);
        shoot(&mut ui, "room-bar");
        ui.chat_open = true;
        ui.input = Some(Input::Chat);
        ui.typed = "gg".into();
        shoot(&mut ui, "room-chat");
        ui.chat_open = false;
        ui.people = true;
        shoot(&mut ui, "room-people");
        ui.people = false;
        ui.games = true;
        shoot(&mut ui, "room-games");
        ui.games = false;
        ui.invite = true;
        shoot(&mut ui, "room-invite");
    }
}
