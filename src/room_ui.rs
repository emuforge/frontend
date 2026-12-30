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
use forge_app::ui_gpu::UiFrame;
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
    pub const MIC: &str = "\u{e326}";
    pub const MIC_OFF: &str = "\u{e328}";
    pub const CAMERA: &str = "\u{e4da}";
    pub const CAMERA_OFF: &str = "\u{e4dc}";
}

/// What a font's size here is of its size on a page: here it is the font's whole line, from the top
/// of its ascent to the bottom of its descent.
const EM: f32 = 1.36;
/// How far under the middle of a line its baseline is, as a part of the font's size here.
const BASE: f32 = 0.28;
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
/// How far it moves before a press anywhere else becomes a scroll.
const SWIPE_FROM: f32 = 9.0;
/// How much a press of Up or Down changes the stream's volume.
const VOLUME_STEP: f32 = 0.05;
/// The window's width and height, in points, at which the bar has SealSkin's sizes. In a larger one
/// it grows, up to twice.
const FULL_AT: (f32, f32) = (2100.0, 1180.0);
/// The least of its sizes in a window that is lower, such as a laptop's: it keeps to about a fifth
/// of the height, as far as its text can still be read. A phone's bar has sizes of its own.
const LEAST: f32 = 0.74;

/// How large the bar is drawn in a window of so many points, and whether it has the small layout.
fn sized((w, h): (f32, f32)) -> (f32, bool) {
    let small = w < 768.0 || h < 500.0;
    let high = h / FULL_AT.1;
    let grows = if small { 1.0 } else { high.min((w / FULL_AT.0).max(1.0)).clamp(LEAST, 2.0) };
    (grows, small)
}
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
    /// This person's own tile, which shows its buttons while it is pointed at.
    SelfTile,
    /// This person's microphone on or off.
    MicToggle,
    /// This person's camera on or off.
    CamToggle,
    /// Opens the choice of microphone and camera.
    MediaSettings,
    /// The host names a member the room's speaker, or takes the name back.
    Star(u32),
    /// A member's voice off or on again, for this person.
    MuteVoice(u32),
    /// A member's camera off or on again, for this person.
    HideCam(u32),
    /// Around the choice of devices: closes it.
    SettingsOut,
    SettingsClose,
    /// A microphone by its place in the list, after the system's own choice (0).
    MicPick(usize),
    /// A camera, in the same way.
    CamPick(usize),
    /// The bar's own ground.
    Bar,
    /// Out of a room that is over.
    Leave,
    NameJoin,
    NameInput,
    /// A panel's own place: the UI's, and does nothing.
    Inside,
}

impl Hit {
    /// Whether a controller's focus stops at it.
    fn focusable(self) -> bool {
        !matches!(self, Self::Inside | Self::Bar | Self::SelfTile | Self::SettingsOut)
    }

    /// Whether it is one of the buttons over this person's own picture.
    fn on_self(self) -> bool {
        matches!(self, Self::MicToggle | Self::CamToggle | Self::MediaSettings)
    }

    /// Whether it is drawn round.
    fn round(self) -> bool {
        self.on_self()
            || matches!(
                self,
                Self::Star(_) | Self::MuteVoice(_) | Self::HideCam(_) | Self::InviteFront
            )
    }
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

/// What a finger that moves over the UI scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Swipe {
    Strip,
    Chat,
    People,
    Settings,
}

/// A press that was not let go yet.
#[derive(Clone, Copy, Debug)]
struct Press {
    hit: Hit,
    from: (f32, f32),
    /// What it scrolls once it moves, and where that was.
    swipe: Option<(Swipe, f32)>,
    moved: bool,
}

/// The bar's measures for a window, in its pixels.
#[derive(Clone, Copy, Debug, Default)]
struct Metrics {
    /// The tiles are too low for two rows of anything.
    low: bool,
    pad: f32,
    /// The room under the tiles, which is the handle's.
    foot: f32,
    bar: f32,
    tile_w: f32,
    tile_h: f32,
    /// The width of the games' and the people's buttons.
    narrow: f32,
    /// The width of the volume with its buttons.
    stream: f32,
    /// The width of the box of controllers.
    crate_w: f32,
    /// The width of the chat, and of its tab where there is no room for it.
    dock: f32,
    tab: f32,
    /// The size of a controller's badge on a tile, of a button in a tile's strip and of the strip.
    badge: f32,
    button: f32,
    strip: f32,
}

impl Metrics {
    fn of(h: f32, s: f32, dpr: f32, small: bool) -> Self {
        let pad = if small { 5.0 * s } else { 10.0 * s };
        // The handle stays easy to hit in a window whose bar is drawn smaller.
        let foot = if small { 20.0 * s } else { 26.0 * s.max(dpr) };
        let bar = if small { (h * 0.24).clamp(106.0 * s, 180.0 * s) } else { 216.0 * s };
        let tile_h = bar - pad - foot;
        let low = tile_h < 140.0 * s;
        Self {
            low,
            pad,
            foot,
            bar,
            tile_w: if small { tile_h * 4.0 / 3.0 } else { 240.0 * s },
            tile_h,
            narrow: if small { tile_h.min(72.0 * s) } else { 72.0 * s },
            stream: if low { 58.0 * s } else { 34.0 * s },
            crate_w: if small { tile_h } else { 240.0 * s },
            dock: if small { 200.0 * s } else { 320.0 * s },
            tab: 44.0 * s,
            badge: if low { 22.0 * s } else { 34.0 * s },
            button: if low { 24.0 * s } else { 28.0 * s },
            strip: if low { 24.0 * s } else { 36.0 * s },
        }
    }
}

#[derive(Clone, Debug)]
struct Peek {
    sender: String,
    text: String,
    until: Instant,
}

/// The colour of someone who speaks.
const SUCCESS: Rgba = Rgba(0x6e, 0xe7, 0xb7, 255);
const WHITE: Rgba = Rgba(255, 255, 255, 255);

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
    /// The room's speaker's.
    speaker: Rgba,
    danger: Rgba,
    on_accent: Rgba,
}

impl Palette {
    fn of(c: &Colours) -> Self {
        let light = crate::style::is_light(c.background);
        Self {
            bg: c.background,
            surface: c.panel,
            surface_alt: c.raised,
            hover: c.high,
            text: c.text,
            muted: c.dim,
            accent: c.accent,
            accent_strong: c.accent.lighten(0.12),
            accent_text: if light { c.accent.darken(0.12) } else { c.accent.lighten(0.35) },
            accent_soft: c.accent.alpha(41),
            accent_border: c.accent.alpha(128),
            border_soft: c.dim.alpha(40),
            border_strong: c.dim.alpha(90),
            success: if light { Rgba(0x10, 0xb9, 0x81, 255) } else { SUCCESS },
            speaker: if light { Rgba(0xea, 0xb3, 0x08, 255) } else { Rgba(0xfa, 0xcc, 0x15, 255) },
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
    people_scroll: f32,
    people_max: f32,
    people_at: Rect,
    chat_lines: Vec<Line>,
    peeks: Vec<Peek>,
    knocks: Vec<Knock>,
    knock_nag_at: Option<Instant>,
    unread: bool,
    name: Option<String>,
    input: Option<Input>,
    ended: Option<String>,
    /// Whether a room that is over was left.
    leave: bool,
    /// Whether the room's connection is lost, and is tried again.
    lost: bool,
    drag: Option<Drag>,
    press: Option<Press>,
    pointer: Option<(f32, f32)>,
    /// Whether the last press was a finger's: it came without a move to its place.
    touch: bool,
    strip_scroll: f32,
    /// Whether this person scrolled the strip. Before that, an upright phone shows their own tile.
    strip_moved: bool,
    strip_max: f32,
    /// Where the strip shows, and which of the hits are in it, as it was drawn last.
    strip: Rect,
    strip_hits: std::ops::Range<usize>,
    /// Whether the strip leaves the chat only its tab.
    crowded: bool,
    volume: f32,
    muted: bool,
    sliding: bool,
    hits: Vec<(Rect, Hit)>,
    /// The first of the hits that a dialog over everything leaves to a controller.
    modal: usize,
    /// Places that light up under the pointer and are not chosen.
    lights: Vec<Rect>,
    drops: Vec<(Rect, DropTo)>,
    /// The buttons over this person's own picture, whether they show or not.
    self_controls: Vec<(Rect, Hit)>,
    bar_height: f32,
    /// The top of the bar in the window.
    bar_y: f32,
    /// The slider's groove.
    track: Rect,
    /// The window's pixels for one of its points, and for one of the bar's.
    dpr: f32,
    scale: f32,
    utc_offset_minutes: i32,
    /// Whether a controller moves a focus over it ([`RoomUi::toggle`]).
    keyed: bool,
    focus: Option<Hit>,
    /// The controller that the host picked up with a button, and the drop it is over.
    carry: Option<(usize, usize)>,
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
    faces: HashMap<u32, Camera>,
    /// Whether the GPU draws the bar, and whose camera's picture it has as it was recorded last.
    gpu: bool,
    faces_drawn: Vec<u32>,
    /// Whose cameras are played under the bar's picture ([`RoomUi::set_live`]).
    live: HashSet<u32>,
    /// Where they show, as they were drawn last.
    live_tiles: Vec<LiveTile>,
    /// The microphones and the cameras there are, with the ids of the chosen ones.
    devices: Option<(Vec<Device>, String, Vec<Device>, String)>,
    /// Whether the choice of devices is open, how far it is scrolled, and its rows as drawn.
    settings: bool,
    settings_scroll: f32,
    settings_max: f32,
    settings_body: Rect,
    settings_rows: Vec<(Rect, Hit)>,
    /// Who speaks.
    speaking: HashSet<u32>,
    /// Whose voices, and whose cameras, this person turned off.
    muted_voices: HashSet<u32>,
    hidden_cams: HashSet<u32>,
    /// Who this person is in the room.
    you: u32,
    /// Whether the window has the whole screen.
    fullscreen: bool,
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
            people_scroll: 0.0,
            people_max: 0.0,
            people_at: Rect::default(),
            chat_lines: Vec::new(),
            peeks: Vec::new(),
            knocks: Vec::new(),
            knock_nag_at: None,
            unread: false,
            name: None,
            input: None,
            ended: None,
            leave: false,
            lost: false,
            drag: None,
            press: None,
            pointer: None,
            touch: false,
            strip_scroll: 0.0,
            strip_moved: false,
            strip_max: 0.0,
            strip: Rect::default(),
            strip_hits: 0..0,
            crowded: false,
            volume: 1.0,
            muted: false,
            sliding: false,
            hits: Vec::new(),
            modal: 0,
            lights: Vec::new(),
            drops: Vec::new(),
            self_controls: Vec::new(),
            bar_height: 0.0,
            bar_y: f32::MAX,
            track: Rect::default(),
            dpr: 1.0,
            scale: 1.0,
            utc_offset_minutes: 0,
            keyed: false,
            focus: None,
            carry: None,
            text: None,
            changed: true,
            theme: crate::theme::ThemeSpec::default().resolve(Some(true), None),
            face_r: Face::Regular,
            face_b: Face::Bold,
            art: HashMap::new(),
            picker: None,
            faces: HashMap::new(),
            gpu: false,
            faces_drawn: Vec::new(),
            live: HashSet::new(),
            live_tiles: Vec::new(),
            devices: None,
            settings: false,
            settings_scroll: 0.0,
            settings_max: 0.0,
            settings_body: Rect::default(),
            settings_rows: Vec::new(),
            speaking: HashSet::new(),
            muted_voices: HashSet::new(),
            hidden_cams: HashSet::new(),
            you: 0,
            fullscreen: false,
            local_mic: false,
            local_cam: false,
        }
    }

    /// The window's pixels for one of SealSkin's (the page's device pixel ratio, the window's
    /// scale factor).
    pub fn set_scale(&mut self, scale: f32) {
        let scale = scale.clamp(0.5, 4.0);
        if (scale - self.dpr).abs() > f32::EPSILON {
            self.dpr = scale;
            self.changed = true;
        }
    }

    /// Whether the window has the whole screen, which the button for it shows.
    pub fn set_fullscreen(&mut self, on: bool) {
        if self.fullscreen != on {
            self.fullscreen = on;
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

    /// Sets or clears a member's decoded camera image for their tile. While the GPU draws the bar,
    /// the next picture of a camera that shows is only uploaded ([`RoomUi::pictures`]).
    pub fn set_face(&mut self, member: u32, image: Option<Arc<Image>>) {
        let changed = match image {
            Some(img) => match self.faces.get_mut(&member) {
                Some(face) if self.gpu && face.texture.dimensions() == img.dimensions() => {
                    face.now = img;
                    face.fresh = true;
                    false
                }
                _ => {
                    self.faces.insert(member, Camera::new(img));
                    true
                }
            },
            None => self.faces.remove(&member).is_some(),
        };
        self.changed |= changed && self.shown && !self.hidden_cams.contains(&member);
    }

    /// Whether the bar is recorded for the GPU from now on ([`Canvas::recording`]), and not painted.
    pub fn set_gpu(&mut self, on: bool) {
        self.changed |= self.gpu != on;
        self.gpu = on;
    }

    /// **The cameras' new pictures**, for the tiles that were recorded last: only their uploads.
    /// Whether there are any.
    pub fn pictures(&mut self, frame: &mut UiFrame) -> bool {
        let before = frame.uploads.len();
        for member in &self.faces_drawn {
            if let Some(face) = self.faces.get_mut(member) {
                face.upload(frame);
            }
        }
        frame.uploads.len() != before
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

    /// Whether someone speaks now, which their tile and the handle show.
    pub fn set_speaking(&mut self, member: u32, speaking: bool) {
        let before = (self.talks(member), self.anyone_talks());
        if speaking {
            self.speaking.insert(member);
        } else {
            self.speaking.remove(&member);
        }
        // While the bar is hidden only its handle shows it.
        self.changed |=
            (self.shown && self.talks(member) != before.0) || self.anyone_talks() != before.1;
    }

    /// Whether someone is heard to speak: not someone muted here, nor this person with their
    /// microphone off.
    fn talks(&self, member: u32) -> bool {
        self.speaking.contains(&member)
            && !self.muted_voices.contains(&member)
            && (member != self.you || self.local_mic)
    }

    fn anyone_talks(&self) -> bool {
        self.speaking.iter().any(|&member| self.talks(member))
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
        self.speaking.retain(|id| room.member(*id).is_some());
        self.muted_voices.retain(|id| room.member(*id).is_some());
        self.hidden_cams.retain(|id| room.member(*id).is_some());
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
        self.keyed
            || self.people
            || self.games
            || self.chat_open
            || self.settings
            || self.name.is_some()
    }

    /// Whether typed text is the UI's now.
    #[must_use]
    pub fn typing(&self) -> bool {
        self.input.is_some()
    }

    /// Gives a controller the UI, or the game back (the co-op bar's hotkey). A hidden bar shows, and
    /// the card of someone who asks to come in is what is chosen first.
    pub fn toggle(&mut self) {
        self.keyed = !self.keyed;
        if self.keyed {
            self.shown = true;
            if let Some(first) = self.knocks.first() {
                self.focus = Some(Hit::Admit(0, Some(first.wants)));
            }
        } else {
            self.close_all();
        }
        self.changed = true;
    }

    fn close_all(&mut self) {
        self.people = false;
        self.games = false;
        self.chat_open = false;
        self.settings = false;
        self.carry = None;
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
        self.you = you;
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

    /// What the pointer lights at a point: a place to choose, or a row.
    fn lit_at(&self, at: (f32, f32)) -> (Option<Hit>, Option<usize>) {
        let hit = self.hit_at(at).map(|(_, h)| h).filter(|h| !matches!(h, Hit::Bar | Hit::Inside));
        (hit, self.lights.iter().rposition(|r| r.contains(at)))
    }

    /// Whether the buttons over this person's own picture show.
    fn self_controls_show(&self, tile: Rect) -> bool {
        (self.keyed && self.focus.is_some_and(Hit::on_self))
            || (self.drag.is_none()
                && !self.settings
                && self.pointer.is_some_and(|at| tile.contains(at) && self.strip_shows(at)))
    }

    fn strip_shows(&self, (x, _): (f32, f32)) -> bool {
        x >= self.strip.x && x < self.strip.x + self.strip.w
    }

    fn drop_at(&self, at: (f32, f32)) -> Option<DropTo> {
        if !self.strip_shows(at) {
            return None;
        }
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
                    drag.started |= dx.hypot(dy) > DRAG_FROM * self.scale;
                    self.changed |= drag.started;
                    return (true, Vec::new());
                }
                if self.sliding {
                    return (true, self.slide(at.1));
                }
                if self.swiped(at) {
                    return (true, Vec::new());
                }
                // Drawn again only when something else is lit.
                let was = before.map_or((None, None), |p| self.lit_at(p));
                self.changed |= was != self.lit_at(at);
                (self.hit_at(at).is_some(), Vec::new())
            }
            Pointer::Down => {
                self.keyed = false;
                self.carry = None;
                self.drag = None;
                self.sliding = false;
                self.touch = !before.is_some_and(|b| (b.0 - at.0).hypot(b.1 - at.1) < 1.0);
                let mut hit = self.hit_at(at).map(|(_, h)| h);
                if hit == Some(Hit::SelfTile) && !self.touch {
                    // The pointer was over the tile already: its buttons are there, also when the
                    // bar was not drawn since.
                    hit = (self.self_controls.iter())
                        .find(|(r, _)| r.contains(at))
                        .map_or(hit, |&(_, h)| Some(h));
                }
                self.changed = true;
                let Some(hit) = hit.filter(|h| *h != Hit::Bar) else {
                    let closed = self.people || self.games || self.chat_open || self.invite;
                    if self.name.is_none() {
                        self.close_all();
                    }
                    self.press = hit.map(|hit| self.pressed(hit, at));
                    return (hit.is_some() || closed || self.name.is_some(), Vec::new());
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
                self.press = Some(self.pressed(hit, at));
                (true, Vec::new())
            }
            Pointer::Up => {
                let press = self.press.take();
                if self.sliding {
                    self.sliding = false;
                    self.changed = true;
                    return (true, Vec::new());
                }
                if let Some(drag) = self.drag.take() {
                    self.changed = true;
                    if drag.started {
                        let to = self.drop_at(at);
                        return (true, Self::let_go(drag.seat, to, room));
                    }
                }
                let Some(press) = press else { return (self.hit_at(at).is_some(), Vec::new()) };
                // What is chosen is what was pressed: a tap on this person's tile only shows the
                // button that is then under the finger.
                let there = self.hit_at(at).map(|(_, h)| h) == Some(press.hit)
                    || self.self_controls.iter().any(|(r, h)| *h == press.hit && r.contains(at));
                if press.moved || !there {
                    self.changed = true;
                    return (true, Vec::new());
                }
                (true, self.choose(press.hit, room))
            }
        }
    }

    fn pressed(&self, hit: Hit, at: (f32, f32)) -> Press {
        let swipe = if self.settings && self.settings_body.contains(at) {
            Some((Swipe::Settings, self.settings_scroll))
        } else if self.people && self.people_at.contains(at) {
            Some((Swipe::People, self.people_scroll))
        } else if matches!(hit, Hit::Chat | Hit::Reply(_)) {
            self.chat_open.then_some((Swipe::Chat, self.chat_scroll))
        } else if at.1 > self.bar_y && self.strip_shows(at) && self.strip_max > 0.0 {
            Some((Swipe::Strip, self.strip_scroll))
        } else {
            None
        };
        Press { hit, from: at, swipe, moved: false }
    }

    /// Scrolls what the press that is held is over. Whether it does.
    fn swiped(&mut self, at: (f32, f32)) -> bool {
        let Some(press) = &mut self.press else { return false };
        let Some((what, was)) = press.swipe else { return false };
        let by = match what {
            Swipe::Strip => at.0 - press.from.0,
            Swipe::Chat | Swipe::People | Swipe::Settings => at.1 - press.from.1,
        };
        press.moved |= by.abs() > SWIPE_FROM * self.scale;
        if !press.moved {
            return false;
        }
        match what {
            Swipe::Strip => {
                self.strip_moved = true;
                self.strip_scroll = (was - by).clamp(0.0, self.strip_max);
            }
            Swipe::Chat => self.chat_scroll = (was + by).max(0.0),
            Swipe::People => self.people_scroll = (was - by).clamp(0.0, self.people_max),
            Swipe::Settings => self.settings_scroll = (was - by).clamp(0.0, self.settings_max),
        }
        self.changed = true;
        true
    }

    /// What letting go of a controller over a place asks of the room.
    fn let_go(seat: usize, to: Option<DropTo>, room: &RoomView) -> Vec<UiDoes> {
        let holds = room.state.seats[seat];
        match to {
            Some(DropTo::Member(member)) if holds != Some(member) => {
                vec![UiDoes::Room(ToRoom::Seat { member, seat: Some(seat) })]
            }
            Some(DropTo::Box) if holds.is_some() => {
                vec![UiDoes::Room(ToRoom::Release { seat })]
            }
            _ => Vec::new(),
        }
    }

    fn slide(&mut self, y: f32) -> Vec<UiDoes> {
        self.set_level(1.0 - (y - self.track.y) / self.track.h.max(1.0))
    }

    /// The stream's volume from its slider, which turns the sound on again.
    fn set_level(&mut self, v: f32) -> Vec<UiDoes> {
        let v = v.clamp(0.0, 1.0);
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
    fn choose(&mut self, hit: Hit, room: &RoomView) -> Vec<UiDoes> {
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
                self.people_scroll = 0.0;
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
                does.push(UiDoes::Mic(self.local_mic));
            }
            Hit::CamToggle => {
                self.local_cam = !self.local_cam;
                does.push(UiDoes::Camera(self.local_cam));
            }
            Hit::MediaSettings => {
                self.close_all();
                self.settings = true;
                self.settings_scroll = 0.0;
                self.focus = Some(Hit::MicPick(0));
                does.push(UiDoes::Devices);
            }
            Hit::SettingsClose | Hit::SettingsOut => self.close_settings(),
            Hit::MicPick(at) => {
                if let Some((mics, chosen, ..)) = &mut self.devices {
                    *chosen = picked(mics, at);
                    does.push(UiDoes::MicDevice(chosen.clone()));
                }
            }
            Hit::CamPick(at) => {
                if let Some((_, _, cams, chosen)) = &mut self.devices {
                    *chosen = picked(cams, at);
                    does.push(UiDoes::CameraDevice(chosen.clone()));
                }
            }
            Hit::Star(id) => {
                let member = (room.state.speaker != Some(id)).then_some(id);
                does.push(UiDoes::Room(ToRoom::Speaker { member }));
            }
            Hit::MuteVoice(id) => {
                let off = flip(&mut self.muted_voices, id);
                does.push(UiDoes::MuteMember(id, off));
            }
            Hit::HideCam(id) => {
                let off = flip(&mut self.hidden_cams, id);
                does.push(UiDoes::HideMember(id, off));
            }
            Hit::NameInput => self.input = Some(Input::Name),
            Hit::Leave => self.leave = true,
            Hit::NameJoin => does.extend(self.join()),
            Hit::Pad(_) | Hit::Slider | Hit::Inside | Hit::SelfTile | Hit::Bar => {}
        }
        does
    }

    fn close_settings(&mut self) {
        self.settings = false;
        self.focus = Some(Hit::MediaSettings);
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
            _ if self.settings => {
                self.settings_scroll = (self.settings_scroll + by).clamp(0.0, self.settings_max);
            }
            _ if self.people && self.people_at.contains(at) => {
                self.people_scroll = (self.people_scroll + by).clamp(0.0, self.people_max);
            }
            _ if at.1 > self.bar_y => {
                self.strip_moved = true;
                self.strip_scroll = (self.strip_scroll + by).clamp(0.0, self.strip_max);
            }
            _ => return true,
        }
        self.changed = true;
        true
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

    /// A button of a controller or the keyboard's, while the UI has them. Left and Right move a
    /// focus over what can be chosen, in the bar's order; Up and Down to what is above or below,
    /// or change the volume on its slider. `South` chooses, or picks up a controller of the host's,
    /// which the arrows then take to someone; `East` closes what is open, then gives the game back.
    pub fn press(&mut self, button: Button, room: &RoomView) -> Vec<UiDoes> {
        let modal = self.modal.min(self.hits.len());
        let targets: Vec<(Rect, Hit)> =
            self.hits[modal..].iter().filter(|(_, h)| h.focusable()).copied().collect();
        if targets.is_empty() {
            return Vec::new();
        }
        let was_keyed = std::mem::replace(&mut self.keyed, true);
        self.changed = true;
        // The focus is what is lit from now on, not what the pointer was left over.
        self.pointer = None;
        if let Some((seat, over)) = self.carry {
            let n = self.drops.len().max(1);
            match button {
                Button::Left | Button::Up | Button::L1 => self.carry_to(seat, (over + n - 1) % n),
                Button::Right | Button::Down | Button::R1 => self.carry_to(seat, (over + 1) % n),
                Button::South => {
                    self.carry = None;
                    return Self::let_go(seat, self.drops.get(over).map(|(_, d)| *d), room);
                }
                Button::East => self.carry = None,
                _ => {}
            }
            return Vec::new();
        }
        let n = targets.len();
        let at = self.focus.and_then(|f| targets.iter().position(|&(_, h)| h == f));
        let Some(at) = at else {
            if button != Button::East {
                self.focus_on(targets[0].1);
                return Vec::new();
            }
            return self.back(was_keyed);
        };
        let hit = targets[at].1;
        match button {
            // The list has nothing to choose, and so scrolls.
            Button::Up | Button::Down
                if self.people && self.people_max > 0.0 && hit == Hit::People =>
            {
                let by = if button == Button::Up { -58.0 } else { 58.0 } * self.scale;
                self.people_scroll = (self.people_scroll + by).clamp(0.0, self.people_max);
            }
            Button::Up | Button::Down if hit == Hit::Slider => {
                let step = if button == Button::Up { VOLUME_STEP } else { -VOLUME_STEP };
                let from = if self.muted { 0.0 } else { self.volume };
                return self.set_level(from + step);
            }
            Button::Left | Button::L1 => self.focus_on(targets[(at + n - 1) % n].1),
            Button::Right | Button::R1 => self.focus_on(targets[(at + 1) % n].1),
            Button::Up | Button::Down => {
                let down = button == Button::Down;
                let to = beyond(&targets, at, down, 120.0 * self.scale);
                let next = if down { (at + 1) % n } else { (at + n - 1) % n };
                self.focus_on(targets[to.unwrap_or(next)].1);
            }
            Button::South => {
                self.focus = Some(hit);
                if let Hit::Pad(seat) = hit
                    && room.hosting()
                {
                    let holds = room.state.seats[seat].map_or(DropTo::Box, DropTo::Member);
                    let over = self.drops.iter().position(|(_, d)| *d == holds).unwrap_or(0);
                    self.carry_to(seat, over);
                    return Vec::new();
                }
                return self.choose(hit, room);
            }
            Button::East => return self.back(was_keyed),
            _ => {}
        }
        Vec::new()
    }

    /// Closes what is open, or gives the game back where nothing is.
    fn back(&mut self, was_keyed: bool) -> Vec<UiDoes> {
        if self.settings {
            self.close_settings();
            self.keyed = was_keyed;
        } else if self.people || self.games || self.chat_open || self.invite {
            self.close_all();
            self.keyed = was_keyed;
        } else {
            self.keyed = false;
            self.focus = None;
        }
        Vec::new()
    }

    fn carry_to(&mut self, seat: usize, over: usize) {
        self.carry = Some((seat, over));
        if let Some(&(rect, _)) = self.drops.get(over) {
            self.reveal(rect);
        }
    }

    fn focus_on(&mut self, hit: Hit) {
        self.focus = Some(hit);
        if let Some(&(rect, _)) = self.settings_rows.iter().find(|(_, h)| *h == hit) {
            let body = self.settings_body;
            let up = (body.y - rect.y).max(0.0);
            let down = (rect.y + rect.h - body.y - body.h).max(0.0);
            self.settings_scroll = (self.settings_scroll + down - up).clamp(0.0, self.settings_max);
        } else if let Some(at) = self.hits.iter().position(|(_, h)| *h == hit)
            && self.strip_hits.contains(&at)
        {
            self.reveal(self.hits[at].0);
        }
    }

    /// Scrolls the strip to where a place in it shows.
    fn reveal(&mut self, rect: Rect) {
        let left = (self.strip.x - rect.x).max(0.0);
        let right = (rect.x + rect.w - self.strip.x - self.strip.w).max(0.0);
        let by = if left > 0.0 { -left } else { right };
        self.strip_moved = true;
        self.strip_scroll = (self.strip_scroll + by).clamp(0.0, self.strip_max);
    }

    /// What can be chosen, as it was drawn last, for checks and inspectors, and where the host can
    /// let a controller go (`Tile(id)`, `Box`).
    #[must_use]
    pub fn targets(&self) -> Vec<(Rect, String)> {
        let drops = self.drops.iter().map(|(r, d)| match d {
            DropTo::Member(id) => (*r, format!("Tile({id})")),
            DropTo::Box => (*r, "Box".to_owned()),
        });
        // The buttons on this person's own tile are there for whoever points at them.
        let own = self
            .self_controls
            .iter()
            .filter(|(_, h)| !self.settings && !self.hits.iter().any(|(_, shown)| shown == h));
        self.hits
            .iter()
            .filter(|(_, h)| !matches!(h, Hit::Inside | Hit::Bar))
            .chain(own)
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

    /// Whether the room's connection is lost, and is tried again.
    pub fn set_lost(&mut self, lost: bool) {
        self.changed |= lost != self.lost;
        self.lost = lost;
    }

    /// Whether this person chose to go out of a room that is over, once.
    pub fn leaves(&mut self) -> bool {
        std::mem::take(&mut self.leave)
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
        self.you = room.you;
        self.hits.clear();
        self.modal = 0;
        self.lights.clear();
        self.drops.clear();
        self.live_tiles.clear();
        self.faces_drawn.clear();
        self.self_controls.clear();
        self.settings_rows.clear();
        self.strip_hits = 0..0;
        self.theme = *theme;
        (self.face_r, self.face_b) = match theme.style {
            crate::theme::UiStyle::Forge01 => (Face::Mono, Face::MonoBold),
            crate::theme::UiStyle::Folio => (Face::Serif, Face::SerifBold),
            _ => (theme.types.row.face, theme.types.button.face),
        };
        let mut text = self.text.take().unwrap_or_default();
        let p = Palette::of(&theme.colours);
        let (w, h) = canvas.size();
        let (grows, small) = sized((w / self.dpr, h / self.dpr));
        self.scale = self.dpr * grows;
        let s = self.scale;
        let m = Metrics::of(h, s, self.dpr, small);
        self.bar_height = m.bar;
        self.bar_y = if self.shown { h - m.bar } else { h };

        if let Some(reason) = self.ended.clone() {
            self.bar_y = f32::MAX;
            self.draw_ended(canvas, &mut text, &p, &reason);
            self.text = Some(text);
            return;
        }
        // The handle, over the bar's foot, or low over the game while the bar is hidden.
        let (wide, low) = (180.0 * s.max(self.dpr), 40.0 * s.max(self.dpr));
        let handle = if self.shown {
            Rect::new((w - wide) / 2.0, h - m.foot, wide, m.foot)
        } else {
            Rect::new((w - wide) / 2.0, h - low, wide, low)
        };
        let top = h - m.bar;
        // Who asks to come in is never under a panel: what is open keeps over it.
        let mut free = top;
        if self.shown {
            if self.chat_open {
                free = h - m.foot - self.chat_height(h, &m);
            }
            free = self.draw_knocks(canvas, &mut text, &p, (w, free));
            self.draw_peeks(canvas, &mut text, &p, (w, free));
            let bar = Rect::new(0.0, top, w, m.bar);
            self.draw_bar_back(canvas, bar);
            self.hits.push((bar, Hit::Bar));
            self.draw_strip(canvas, &mut text, &p, theme, room, (w, h), &m);
            self.draw_chat(canvas, &mut text, &p, room, (w, h), &m);
        } else {
            let y = self.draw_knocks(canvas, &mut text, &p, (w, handle.y));
            self.draw_peeks(canvas, &mut text, &p, (w, y));
        }
        if self.lost {
            let words = crate::i18n::t("room.connection_lost");
            self.draw_notice(canvas, &mut text, &p, w, &[words]);
        } else if let Some(format) = room.state.cannot_play(room.you) {
            let whose = match (room.hosting(), forge_stream::caps::format_of(format).1) {
                (true, true) => "Turn full color off in the menu's Streaming settings.",
                (true, false) => "Choose another encoder in the menu's Streaming settings.",
                (false, true) => "The host can turn full color off.",
                (false, false) => "The host can choose another encoder.",
            };
            let words = format!("This device can't decode {format}.");
            self.draw_notice(canvas, &mut text, &p, w, &[&words, whose]);
        }
        self.draw_handle(canvas, &p, handle);
        if self.shown {
            if self.people {
                let aside = w >= 800.0 * s || self.knocks.is_empty();
                let bottom = if aside { top } else { free };
                self.draw_people(canvas, &mut text, &p, theme, room, (w, bottom));
            }
            if self.games {
                self.draw_games(canvas, &mut text, &p, room, (w, free));
            }
        }
        let held = match (self.drag.filter(|d| d.started), self.pointer) {
            (Some(drag), Some(at)) => Some((drag.seat, at)),
            _ => self.carry.and_then(|(seat, over)| {
                let (r, _) = self.drops.get(over)?;
                Some((seat, (r.x + r.w / 2.0, r.y + r.h / 2.0)))
            }),
        };
        if let Some((seat, at)) = held {
            let size = m.badge.max(56.0 * s);
            let r = Rect::new(at.0 - size / 2.0, at.1 - size / 2.0, size, size);
            canvas.shadow(r, 6.0 * s, 9.0 * s, 6.0 * s, Rgba(0, 0, 0, 140));
            self.pad_icon(canvas, &mut text, &p, theme, r, seat, 217);
        }
        if self.settings {
            self.draw_settings(canvas, &mut text, &p, (w, h));
        }
        if let Some(name) = self.name.clone() {
            self.draw_name(canvas, &mut text, &p, &name, (w, h));
        }
        self.draw_focus(canvas, &p);
        self.draw_tip(canvas, &mut text, &p, room, (w, h));
        self.text = Some(text);
    }

    /// The controller's focus, on the first place where what it was on is gone.
    fn draw_focus(&mut self, canvas: &mut Canvas<'_>, p: &Palette) {
        if !self.keyed || self.carry.is_some() || self.turning() {
            return;
        }
        // The invite card has another side to choose from once it is turned.
        self.focus = match self.focus {
            Some(Hit::InviteFront) if self.invite => Some(Hit::InviteLink(true)),
            Some(Hit::InviteLink(_)) if !self.invite => Some(Hit::InviteFront),
            focus => focus,
        };
        let modal = &self.hits[self.modal..];
        let found = self.focus.and_then(|f| modal.iter().find(|(_, h)| *h == f));
        let Some(&(rect, hit)) = found.or_else(|| modal.iter().find(|(_, h)| h.focusable())) else {
            return;
        };
        self.focus = Some(hit);
        let s = self.scale;
        if hit.round() {
            let centre = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0);
            canvas.ring(centre, rect.w / 2.0 + 3.0 * s, 2.5 * s, p.accent);
            canvas.ring(centre, rect.w / 2.0 + 0.5 * s, 1.5 * s, Rgba(0, 0, 0, 200));
            return;
        }
        let radius = self.theme.sizes.radius * s;
        focus_ring(canvas, rect, radius, p.accent, &self.theme, s);
    }

    /// **The handle** that hides the bar and shows it again, which lights up while someone speaks.
    fn draw_handle(&mut self, canvas: &mut Canvas<'_>, p: &Palette, handle: Rect) {
        let s = self.scale.max(self.dpr);
        let lit = self.hovered(handle);
        let (width, height) = if lit { (72.0 * s, 8.0 * s) } else { (64.0 * s, 7.0 * s) };
        let (cx, cy) = (handle.x + handle.w / 2.0, handle.y + handle.h / 2.0);
        let pill = Rect::new(cx - width / 2.0, cy - height / 2.0, width, height);
        let talks = self.anyone_talks();
        if talks {
            // On the game any theme's handle glows in the same green.
            let colour = if self.shown { p.success } else { SUCCESS };
            let spread = (handle.h / 2.0 - height / 2.0).min(11.0 * s);
            glow(canvas, pill, height / 2.0, spread, colour);
            canvas.rounded(pill, height / 2.0, colour);
        } else {
            if !self.shown {
                // Seen on a picture of any colour.
                let edge = pill.inset(-1.5 * s);
                canvas.rounded(edge, edge.h / 2.0, Rgba(0, 0, 0, 110));
            }
            canvas.rounded(pill, height / 2.0, p.accent.alpha(if lit { 255 } else { 217 }));
        }
        self.hits.push((handle, Hit::Handle));
    }

    /// What a button without words does, over it while it is pointed at or has the focus.
    fn draw_tip(
        &self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        room: &RoomView,
        (w, _): (f32, f32),
    ) {
        let panel = self.people || self.games || self.settings || self.chat_open;
        if panel || self.name.is_some() || self.carry.is_some() || self.drag.is_some() {
            return;
        }
        let at = match self.focus.filter(|_| self.keyed) {
            Some(focus) => self.hits.iter().find(|(_, h)| *h == focus).copied(),
            None => self.pointer.filter(|_| !self.touch).and_then(|at| self.hit_at(at)),
        };
        let Some((rect, hit)) = at else { return };
        let words = match hit {
            Hit::Games => crate::i18n::t("common.games"),
            Hit::People => crate::i18n::t("room.people"),
            Hit::Menu => crate::i18n::t("room.tip.game_menu"),
            Hit::Mute if self.muted => crate::i18n::t("room.tip.sound_on"),
            Hit::Mute => crate::i18n::t("room.tip.sound_off"),
            Hit::Reload => crate::i18n::t("room.tip.reload_stream"),
            Hit::Fullscreen if self.fullscreen => crate::i18n::t("room.tip.leave_fullscreen"),
            Hit::Fullscreen => crate::i18n::t("room.tip.fullscreen"),
            Hit::InviteFront => crate::i18n::t("room.tip.invite"),
            Hit::MicToggle if self.local_mic => crate::i18n::t("room.tip.mic_off"),
            Hit::MicToggle => crate::i18n::t("room.tip.mic_on"),
            Hit::CamToggle if self.local_cam => crate::i18n::t("room.tip.cam_off"),
            Hit::CamToggle => crate::i18n::t("room.tip.cam_on"),
            Hit::MediaSettings => crate::i18n::t("room.tip.media_settings"),
            Hit::Star(id) if room.state.speaker == Some(id) => "No longer the speaker",
            Hit::Star(_) => "Make the speaker",
            Hit::MuteVoice(id) if self.muted_voices.contains(&id) => "Hear them again",
            Hit::MuteVoice(_) => "Mute them for you",
            Hit::HideCam(id) if self.hidden_cams.contains(&id) => "Show their webcam again",
            Hit::HideCam(_) => "Hide their webcam for you",
            _ => return,
        };
        let s = self.scale;
        let e = s * EM;
        let size = 13.0 * e;
        let width = text.width(words, size, self.face_r) + 22.0 * s;
        let height = 30.0 * s;
        // Never over the buttons that are beside it: above them all, or aside of a column.
        let (x, y) = if matches!(hit, Hit::Mute | Hit::Reload | Hit::Fullscreen) {
            (rect.x + rect.w + 7.0 * s, rect.y + (rect.h - height) / 2.0)
        } else {
            let own = self.self_controls.iter().filter(|_| hit.on_self()).map(|(r, _)| r.y);
            let top = own.fold(rect.y, f32::min);
            (rect.x + rect.w / 2.0 - width / 2.0, top - height - 7.0 * s)
        };
        let x = x.min(w - width - 6.0 * s).max(6.0 * s);
        let r = Rect::new(x, y.max(4.0 * s), width, height);
        canvas.shadow(r, 7.0 * s, 6.0 * s, 2.0 * s, Rgba(0, 0, 0, 120));
        canvas.rounded(r, 7.0 * s, p.surface_alt);
        canvas.outline(r, 7.0 * s, 1.0 * s, p.border_strong);
        let base = (r.x + 11.0 * s, r.y + r.h / 2.0 + size * BASE);
        text.draw(canvas, base, words, size, self.face_r, p.text);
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

    /// The corners of a tile.
    fn tile_radius(&self) -> f32 {
        self.theme.sizes.panel_radius * self.scale
    }

    /// The strip with a person's name at the foot of their tile, in the style's manner. Over a
    /// picture it has a ground in every style.
    fn name_strip(&self, canvas: &mut Canvas<'_>, tile: Rect, strip: Rect, picture: bool) {
        use crate::theme::UiStyle;
        let c = self.theme.colours;
        let s = self.scale;
        canvas.push_clip(strip);
        match self.theme.style {
            UiStyle::Folio => {
                if picture {
                    canvas.rounded(tile, self.tile_radius(), c.background.alpha(222));
                }
                canvas.hairline_h(strip.x + 8.0 * s, strip.y, strip.w - 16.0 * s, c.high);
            }
            UiStyle::Forge01 => {
                canvas.chamfered(tile, 6.0 * s, c.background.alpha(220));
                canvas.fill(Rect::new(strip.x, strip.y, 3.0 * s, strip.h - 6.0 * s), c.accent);
            }
            _ => canvas.rounded(tile, self.tile_radius(), Rgba(0, 0, 0, 153)),
        }
        canvas.pop_clip();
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
        let dragging = self.drag.is_some_and(|d| d.started) || self.carry.is_some();
        let over = match self.carry {
            // The drops are drawn in their order: this one is the next.
            Some((_, over)) => self.drops.len() == over,
            None => self.pointer.is_some_and(|at| r.contains(at)),
        };
        let (colour, glow) = match drop {
            Some(_) if dragging && over => (p.success, Some(p.success)),
            Some(_) if dragging => (p.accent, Some(p.accent_border)),
            _ => (p.border_soft, None),
        };
        let radius = self.theme.sizes.panel_radius * s;
        if glow.is_some() {
            focus_ring(canvas, r, radius, colour, &self.theme, s);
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
        // The number has the corner, and the controller what is left of it.
        let size = r.h * if small { 0.62 } else { 0.44 };
        let up = if small { 0.08 } else { 0.05 };
        let centre = (r.x + r.w * (0.5 - up), r.y + r.h * (0.5 - up));
        text.draw_icon(canvas, centre, ui::CONTROLLER, size, p.text.alpha(alpha));
        let n = format!("{}", seat + 1);
        let ns = if small { (r.h * 0.56).max(15.0 * s) } else { r.h * 0.32 };
        let nw = text.width(&n, ns, self.face_b);
        let (rx, by) = if small { (2.5 * s, 2.5 * s) } else { (6.0 * s, 6.0 * s) };
        text.draw(
            canvas,
            (r.x + r.w - rx - nw, r.y + r.h - by),
            &n,
            ns,
            self.face_b,
            theme.colours.player(seat),
        );
    }

    /// A button of the strip in the style's surface, lit while it is pointed at or open.
    fn cell(&mut self, canvas: &mut Canvas<'_>, p: &Palette, r: Rect, hit: Hit, open: bool) {
        let s = self.scale;
        let lit = open || self.hovered(r);
        let fill = if lit { p.surface_alt } else { p.surface };
        crate::style::draw_surface(canvas, r, &self.theme, s, fill, lit);
        if lit {
            let radius = self.tile_radius();
            focus_ring(canvas, r, radius, p.accent, &self.theme, s);
        }
        self.hits.push((r, hit));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_strip(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        theme: &Theme,
        room: &RoomView,
        (w, h): (f32, f32),
        m: &Metrics,
    ) {
        let s = self.scale;
        let e = s * EM;
        let gap = m.pad;
        let y = h - m.bar + m.pad;
        let host = room.hosting();
        // This person first, then the others who play.
        let mut people: Vec<Member> =
            room.state.members.iter().filter(|m| m.role != Role::Viewer).cloned().collect();
        people.sort_by_key(|m| m.id != room.you);
        let invites = room.links.is_some();
        // The strip's own width, then the chat's place at its right.
        let mut widths = Vec::with_capacity(people.len() + 5);
        if host {
            widths.push(m.narrow);
        }
        widths.extend([m.narrow, m.stream]);
        if host {
            widths.push(m.crate_w);
        }
        widths.extend(people.iter().map(|_| m.tile_w));
        if invites {
            widths.push(m.tile_w);
        }
        let own = widths.len() - usize::from(invites) - people.len();
        let own = (people.first().is_some_and(|m| m.id == room.you))
            .then(|| widths[..=own].iter().sum::<f32>() + gap * own as f32);
        let content = widths.iter().sum::<f32>() + gap * widths.len() as f32;
        self.crowded = content + m.dock + 3.0 * m.pad > w;
        let slot = if self.crowded { m.tab } else { m.dock };
        self.strip = Rect::new(m.pad, y, w - 3.0 * m.pad - slot, m.tile_h);
        self.strip_max = (content - gap - self.strip.w).max(0.0);
        if let Some(end) = own.filter(|_| w < h && !self.strip_moved) {
            self.strip_scroll = end - self.strip.w;
        }
        self.strip_scroll = self.strip_scroll.min(self.strip_max).max(0.0);
        let from = self.hits.len();
        // Wide enough for the style's focus ring around a tile at the strip's edges.
        canvas.push_clip(self.strip.inset(-m.pad));
        let mut x = self.strip.x - self.strip_scroll;
        let mut widths = widths.into_iter();
        let mut place = || {
            let width = widths.next().unwrap_or_default();
            let r = Rect::new(x, y, width, m.tile_h);
            x += width + gap;
            r
        };

        if host {
            let r = place();
            self.cell(canvas, p, r, Hit::Games, self.games);
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            if m.low {
                text.draw_icon(canvas, (cx, cy), ui::GRID, 30.0 * s, p.accent_text);
            } else {
                text.draw_icon(canvas, (cx, cy - 53.0 * s), ui::GRID, 30.0 * s, p.accent_text);
                for (i, letter) in "GAMES".chars().enumerate() {
                    let base = (cx, cy + (i as f32 * 19.0 - 11.0) * s);
                    let mut one = [0u8; 4];
                    let letter = letter.encode_utf8(&mut one);
                    text.draw_centred(canvas, base, letter, 14.0 * e, self.face_b, p.accent_text);
                }
            }
        }
        self.draw_people_and_menu(canvas, text, p, room, place(), gap);
        self.draw_stream(canvas, text, p, place(), m);
        if host {
            self.draw_box(canvas, text, p, theme, room, place());
        }
        for member in &people {
            self.draw_tile(canvas, text, p, theme, room, m, member, place());
        }
        if invites {
            self.draw_invite(canvas, text, p, place());
        }
        canvas.pop_clip();
        self.strip_hits = from..self.hits.len();
    }

    /// The people, and under them the game's own menu, for someone with a mouse.
    fn draw_people_and_menu(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        room: &RoomView,
        r: Rect,
        gap: f32,
    ) {
        let s = self.scale;
        let e = s * EM;
        let half = (r.h - gap) / 2.0;
        let words = half >= 56.0 * s;
        let people = Rect::new(r.x, r.y, r.w, half);
        self.cell(canvas, p, people, Hit::People, self.people);
        let n = room.state.members.len().to_string();
        let size = 13.0 * e;
        let count_w = text.width(&n, size, self.face_b).max(9.0 * s) + 14.0 * s;
        let count_h = 22.0 * s;
        let (cx, cy) = (people.x + people.w / 2.0, people.y + people.h / 2.0);
        let icon_w = 24.0 * s;
        let (icon, count) = if words {
            ((cx, cy - 13.0 * s), (cx - count_w / 2.0, cy + 6.0 * s))
        } else {
            let left = cx - (icon_w + 4.0 * s + count_w) / 2.0;
            ((left + icon_w / 2.0, cy), (left + icon_w + 4.0 * s, cy - count_h / 2.0))
        };
        text.draw_icon(canvas, icon, icon::USERS, icon_w, p.accent_text);
        let count = Rect::new(count.0, count.1, count_w, count_h);
        canvas.rounded(count, count_h / 2.0, p.accent_soft);
        let base = (count.x + count.w / 2.0, count.y + count.h / 2.0 + size * BASE);
        text.draw_centred(canvas, base, &n, size, self.face_b, p.accent_text);

        let menu = Rect::new(r.x, r.y + half + gap, r.w, half);
        self.cell(canvas, p, menu, Hit::Menu, false);
        let cy = menu.y + menu.h / 2.0;
        let icon = if words { (cx, cy - 11.0 * s) } else { (cx, cy) };
        text.draw_icon(canvas, icon, ui::LIST, 24.0 * s, p.accent_text);
        if words {
            let base = (cx, cy + 20.0 * s);
            let menu_lbl = crate::i18n::t("common.menu").to_uppercase();
            text.draw_centred(canvas, base, &menu_lbl, 13.0 * e, self.face_b, p.accent_text);
        }
    }

    /// The stream's volume: a slider standing up, with its buttons under it, or beside it where the
    /// bar is low.
    fn draw_stream(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        r: Rect,
        m: &Metrics,
    ) {
        let s = self.scale;
        let full = if self.fullscreen { ui::EXIT_FULLSCREEN } else { ui::FULLSCREEN };
        let buttons = [
            (Hit::Mute, if self.muted { icon::SPEAKER_X } else { ui::SPEAKER }),
            (Hit::Reload, ui::REFRESH),
            (Hit::Fullscreen, full),
        ];
        let gap = if m.low { 3.0 * s } else { 4.0 * s };
        let size = if m.low { ((r.h - 2.0 * gap) / 3.0).min(32.0 * s) } else { r.w };
        // An app on a phone has the whole screen as it is.
        let count = if cfg!(any(target_os = "android", target_os = "ios")) { 2 } else { 3 };
        let buttons_h = count as f32 * (size + gap) - gap;
        let (slider, mut at) = if m.low {
            let slider = Rect::new(r.x, r.y, 24.0 * s, r.h);
            (slider, (r.x + r.w - size, r.y + (r.h - buttons_h) / 2.0))
        } else {
            let slider = Rect::new(r.x, r.y, r.w, r.h - buttons_h - 4.0 * s);
            (slider, (r.x, r.y + r.h - buttons_h))
        };
        let cx = slider.x + slider.w / 2.0;
        // The knob stays inside the slider's place at both ends.
        let knob = 8.0 * s;
        let track =
            Rect::new(cx - 4.0 * s, slider.y + knob, 8.0 * s, (slider.h - 2.0 * knob).max(8.0 * s));
        self.track = track;
        canvas.rounded(track, 4.0 * s, p.bg.darken(0.1));
        canvas.outline(track, 4.0 * s, 1.0 * s, p.border_strong);
        let v = if self.muted { 0.0 } else { self.volume };
        let ty = track.y + track.h * (1.0 - v);
        let lit = self.sliding || self.hovered(slider);
        if v > 0.0 {
            let level = Rect::new(track.x, ty, track.w, track.y + track.h - ty);
            canvas.rounded(level, 4.0 * s, p.accent.alpha(150));
        }
        if lit {
            canvas.circle((cx, ty), 13.0 * s, p.accent_soft);
        }
        canvas.circle((cx, ty), 9.5 * s, p.bg);
        canvas.circle((cx, ty), 7.5 * s, if lit { p.accent_strong } else { p.accent });
        self.hits.push((slider, Hit::Slider));
        for (hit, glyph) in buttons.into_iter().take(count) {
            let b = Rect::new(at.0, at.1, size, size);
            let off = hit == Hit::Mute && self.muted;
            let (fill, ink, edge) = if off {
                (p.danger, WHITE, p.danger)
            } else if self.hovered(b) {
                (p.hover, p.text, p.accent)
            } else {
                (p.surface_alt, p.text, p.border_strong)
            };
            let radius = size * 0.28;
            if self.theme.style == crate::theme::UiStyle::Forge01 {
                canvas.chamfered(b, 5.0 * s, fill);
                canvas.chamfered_outline(b, 5.0 * s, 1.0 * s, edge);
            } else {
                canvas.rounded(b, radius, fill);
                canvas.outline(b, radius, 1.0 * s, edge);
            }
            let middle = (b.x + b.w / 2.0, b.y + b.h / 2.0);
            text.draw_icon(canvas, middle, glyph, size * 0.6, ink);
            self.hits.push((b, hit));
            at.1 += size + gap;
        }
    }

    /// The controllers no one holds, which the host takes to someone.
    fn draw_box(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        theme: &Theme,
        room: &RoomView,
        r: Rect,
    ) {
        let s = self.scale;
        crate::style::draw_surface(canvas, r, &self.theme, s, p.bg, false);
        self.tile_frame(canvas, p, r, Some(DropTo::Box), true);
        self.drops.push((r, DropTo::Box));
        let low = r.h < 140.0 * s;
        let inner = r.inset(if low { 6.0 * s } else { 10.0 * s });
        let gap = if low { 5.0 * s } else { 10.0 * s };
        let cell = ((inner.h - gap) / 2.0).min((inner.w - gap) / 2.0);
        for (seat, held) in room.state.seats.iter().enumerate() {
            if held.is_some() || self.away(seat) {
                continue;
            }
            let (col, row) = (seat % 2, seat / 2);
            let cx = inner.x + inner.w * (col as f32 * 2.0 + 1.0) / 4.0;
            let cy = r.y + r.h / 2.0 + (row as f32 - 0.5) * (cell + gap);
            let icon = Rect::new(cx - cell / 2.0, cy - cell / 2.0, cell, cell);
            self.pad_icon(canvas, text, p, theme, icon, seat, 255);
            self.hits.push((icon, Hit::Pad(seat)));
        }
    }

    /// Whether the host has a controller in hand now, away from its place.
    fn away(&self, seat: usize) -> bool {
        self.drag.is_some_and(|d| d.started && d.seat == seat)
            || self.carry.is_some_and(|(carried, _)| carried == seat)
    }

    /// Where the buttons over this person's own picture go: two and one under them, or a row where
    /// the tile is low.
    fn place_self_controls(r: Rect, top: f32, bottom: f32, s: f32) -> [(Rect, Hit); 3] {
        let hits = [Hit::MicToggle, Hit::CamToggle, Hit::MediaSettings];
        let gap = 8.0 * s;
        let (cx, room) = (r.x + r.w / 2.0, bottom - top);
        let two = ((room - gap) / 2.0).min(48.0 * s);
        let at = |x: f32, y: f32, d: f32| Rect::new(x - d / 2.0, y - d / 2.0, d, d);
        let places = if two >= 38.0 * s {
            let y = top + (room - 2.0 * two - gap) / 2.0 + two / 2.0;
            let aside = (r.w * 0.2).max(two / 2.0 + gap / 2.0);
            [at(cx - aside, y, two), at(cx + aside, y, two), at(cx, y + two + gap, two)]
        } else {
            let d = room.min((r.w - 2.0 * gap - 2.0 * gap / 2.0) / 3.0).min(48.0 * s);
            let step = d + gap / 2.0 + ((r.w - 3.0 * d) / 8.0).min(gap);
            let y = top + room / 2.0;
            [at(cx - step, y, d), at(cx, y, d), at(cx + step, y, d)]
        };
        [(places[0], hits[0]), (places[1], hits[1]), (places[2], hits[2])]
    }

    /// A round button over a picture, or over the strip under it.
    fn round_button(
        &self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        r: Rect,
        glyph: &str,
        (fill, ink): (Rgba, Rgba),
    ) {
        let centre = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        let lit = self.hovered(r);
        canvas.circle(centre, r.w / 2.0, if lit { fill.lighten(0.22) } else { fill });
        let edge = if lit { Rgba(255, 255, 255, 190) } else { Rgba(255, 255, 255, 70) };
        canvas.ring(centre, r.w / 2.0, 1.2 * self.scale, edge);
        text.draw_icon(canvas, centre, glyph, r.w * 0.56, ink);
    }

    /// **Someone's tile**: their camera or their initial, their name, the controllers they hold and
    /// the buttons that are this person's there.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn draw_tile(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        theme: &Theme,
        room: &RoomView,
        m: &Metrics,
        member: &Member,
        r: Rect,
    ) {
        // On whole pixels, or a face shows under the edge of the strip with the name.
        let (x, y) = (r.x.round(), r.y.round());
        let r = Rect::new(x, y, (r.x + r.w).round() - x, (r.y + r.h).round() - y);
        let s = self.scale;
        let e = s * EM;
        let id = member.id;
        let mine = id == room.you;
        let host = room.hosting();
        let radius = self.tile_radius();
        let forge = self.theme.style == crate::theme::UiStyle::Forge01;
        let speaker = room.state.speaker == Some(id);
        let talks = self.talks(id);
        let mark = if speaker { p.speaker } else { p.success };
        if speaker || talks {
            let colour = if talks { p.success } else { mark };
            glow(canvas, r, if forge { 3.0 * s } else { radius }, m.pad.min(9.0 * s), colour);
        }
        crate::style::draw_surface(canvas, r, &self.theme, s, p.surface, false);

        let strip = Rect::new(r.x, r.y + r.h - m.strip, r.w, m.strip);
        let hidden = self.hidden_cams.contains(&id);
        let live = !hidden && self.live.contains(&id);
        let face =
            self.faces.get_mut(&id).filter(|_| !hidden).map(|face| match canvas.frame_mut() {
                Some(frame) => {
                    self.faces_drawn.push(id);
                    face.record(frame)
                }
                None => Arc::clone(&face.now),
            });
        let picture = live || face.is_some();
        if live {
            let cut = if forge { 6.0 * s } else { radius };
            let shown = open_tile(canvas, r, cut, forge);
            self.live_tiles.push(LiveTile { member: id, rect: r, shown });
        } else if let Some(face) = &face {
            canvas.image_rounded(r, if forge { 5.0 * s } else { radius }, face, 1.0, true);
        } else {
            let initial: String =
                member.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            let (cx, cy) = (r.x + r.w / 2.0, r.y + (r.h - m.strip) / 2.0);
            let rad = ((r.h - m.strip) * 0.34).min(40.0 * s);
            canvas.circle((cx, cy), rad, p.accent_soft);
            canvas.ring((cx, cy), rad, 1.0 * s, p.accent_border);
            let base = (cx, cy + rad * 0.32);
            text.draw_centred(canvas, base, &initial, rad * 0.9, self.face_b, p.accent_text);
        }

        if mine {
            self.hits.push((r, Hit::SelfTile));
        }
        let open = mine && self.self_controls_show(r);
        if open {
            let dim = Rgba(0, 0, 0, 115);
            if forge {
                canvas.chamfered(r, 6.0 * s, dim);
            } else {
                canvas.rounded(r, radius, dim);
            }
        }
        self.name_strip(canvas, r, strip, picture);

        // The buttons in the strip: the host's star, and for others their voice and camera here.
        let mut controls = Vec::with_capacity(3);
        let plain = (Rgba(36, 40, 48, 235), WHITE);
        let off = (p.danger, WHITE);
        if host {
            let star = if speaker { (p.speaker, Rgba(0x12, 0x16, 0x1d, 255)) } else { plain };
            controls.push((Hit::Star(id), ui::STAR, star));
        }
        if !mine {
            let muted = self.muted_voices.contains(&id);
            controls.push(if muted {
                (Hit::MuteVoice(id), icon::MIC_OFF, off)
            } else {
                (Hit::MuteVoice(id), icon::MIC, plain)
            });
            controls.push(if hidden {
                (Hit::HideCam(id), icon::CAMERA_OFF, off)
            } else {
                (Hit::HideCam(id), icon::CAMERA, plain)
            });
        }
        let (d, gap) = (m.button, 6.0 * s);
        let controls_w = controls.len() as f32 * (d + gap);
        let edge = 9.0 * s;
        // On a narrow tile they have a row of their own over the name.
        let beside = controls.is_empty() || r.w - controls_w - 2.0 * edge >= 44.0 * s;
        let cy = strip.y + strip.h / 2.0;
        let row = if beside { cy - d / 2.0 } else { strip.y - d - 3.0 * s };
        let mut x = r.x + r.w - edge + gap - controls_w;
        for (hit, glyph, colours) in controls {
            let b = Rect::new(x, row, d, d);
            self.round_button(canvas, text, b, glyph, colours);
            self.hits.push((b, hit));
            x += d + gap;
        }

        let label = match (mine, member.role) {
            (true, Role::Host) => crate::i18n::t("room.host"),
            (true, _) => crate::i18n::t("room.you"),
            _ => &member.name,
        };
        let size = if m.low { 13.0 * e } else { 15.0 * e };
        let ink = match self.theme.style {
            crate::theme::UiStyle::Folio | crate::theme::UiStyle::Forge01 => p.text,
            _ => WHITE,
        };
        let name_w = r.w - 2.0 * edge - if beside { controls_w } else { 0.0 };
        let fitted = text.fit(label, size, self.face_r, name_w).into_owned();
        text.draw(canvas, (r.x + edge, cy + size * BASE), &fitted, size, self.face_r, ink);

        let seats = room.state.seats_of(id);
        let badge_y = r.y + if m.low { 3.0 * s } else { 5.0 * s };
        if mine {
            let tag = room.state.cannot_play(id).is_some();
            let top = if seats.is_empty() && !tag { r.y } else { badge_y + m.badge };
            let edge = if m.low { 1.5 * s } else { 5.0 * s };
            let places = Self::place_self_controls(r, top + edge, strip.y - edge, s);
            self.self_controls = places.to_vec();
            for (b, hit) in places {
                let (glyph, on) = match hit {
                    Hit::MicToggle if self.local_mic => (icon::MIC, true),
                    Hit::MicToggle => (icon::MIC_OFF, false),
                    Hit::CamToggle if self.local_cam => (icon::CAMERA, true),
                    Hit::CamToggle => (icon::CAMERA_OFF, false),
                    _ => (ui::GEAR, true),
                };
                if open {
                    self.round_button(canvas, text, b, glyph, if on { plain } else { off });
                }
                if open || self.keyed {
                    self.hits.push((b, hit));
                }
            }
        }
        if let Some(encoder) = room.state.cannot_play(id) {
            let from = r.x + 5.0 * s + seats.len() as f32 * (m.badge + 4.0 * s);
            self.cannot_play_tag(canvas, text, p, r, from, encoder);
        } else if room.state.fell_back_to_ws(id) {
            let from = r.x + 5.0 * s + seats.len() as f32 * (m.badge + 4.0 * s);
            self.ws_fallback_tag(canvas, text, r, from);
        }

        let frame = r.inset(0.5 * s);
        if (speaker || talks) && forge {
            canvas.chamfered_outline(r, 6.0 * s, 2.5 * s, mark);
        } else if speaker || talks {
            canvas.outline(frame, radius, 2.5 * s, mark);
        }
        let drop = host.then_some(DropTo::Member(id));
        self.tile_frame(canvas, p, r, drop, false);
        if let Some(drop) = drop {
            self.drops.push((r, drop));
        }
        for (at, seat) in seats.into_iter().enumerate() {
            if self.away(seat) {
                continue;
            }
            let x = r.x + 5.0 * s + at as f32 * (m.badge + 4.0 * s);
            let badge = Rect::new(x, badge_y, m.badge, m.badge);
            canvas.shadow(badge, 6.0 * s, 3.0 * s, 1.0 * s, Rgba(0, 0, 0, 128));
            self.pad_icon(canvas, text, p, theme, badge, seat, 255);
            if host {
                self.hits.push((badge, Hit::Pad(seat)));
            }
        }
    }

    /// **The tag on someone's tile whose decoder does not take the stream's encoder**: they see
    /// no picture, and the host can choose another encoder in the stream's settings.
    fn cannot_play_tag(
        &self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        tile: Rect,
        from: f32,
        encoder: &str,
    ) {
        let s = self.scale;
        let e = s * EM;
        let size = 12.0 * e;
        let right = tile.x + tile.w - 5.0 * s;
        let room_for = right - from - 18.0 * s;
        let long = format!("Can't decode {encoder}");
        let words = if text.width(&long, size, self.face_b) <= room_for {
            long
        } else if forge_stream::caps::format_of(encoder).1 {
            "No full color".to_owned()
        } else {
            format!("No {encoder}")
        };
        let words = text.fit(&words, size, self.face_b, room_for).into_owned();
        let w = text.width(&words, size, self.face_b) + 18.0 * s;
        let tag = Rect::new(right - w, tile.y + 6.0 * s, w, 24.0 * s);
        canvas.shadow(tag, 6.0 * s, 2.0 * s, 1.0 * s, Rgba(0, 0, 0, 110));
        canvas.rounded(tag, 12.0 * s, p.danger);
        let base = (tag.x + tag.w / 2.0, tag.y + tag.h / 2.0 + size * BASE);
        text.draw_centred(canvas, base, &words, size, self.face_b, WHITE);
    }

    /// **The tag on someone's tile who fell back to WebSockets while the server offers
    /// WebTransport**: their stream still plays, and the host can see they are on TCP.
    fn ws_fallback_tag(&self, canvas: &mut Canvas<'_>, text: &mut Text, tile: Rect, from: f32) {
        let s = self.scale;
        let e = s * EM;
        let size = 12.0 * e;
        let right = tile.x + tile.w - 5.0 * s;
        let room_for = right - from - 18.0 * s;
        let long = crate::i18n::t("room.ws_fallback");
        let short = crate::i18n::t("room.ws_fallback_short");
        let chosen = if text.width(long, size, self.face_b) <= room_for { long } else { short };
        let words = text.fit(chosen, size, self.face_b, room_for).into_owned();
        let w = text.width(&words, size, self.face_b) + 18.0 * s;
        let tag = Rect::new(right - w, tile.y + 6.0 * s, w, 24.0 * s);
        canvas.shadow(tag, 6.0 * s, 2.0 * s, 1.0 * s, Rgba(0, 0, 0, 110));
        canvas.rounded(tag, 12.0 * s, Rgba(0xb4, 0x53, 0x09, 255));
        let base = (tag.x + tag.w / 2.0, tag.y + tag.h / 2.0 + size * BASE);
        text.draw_centred(canvas, base, &words, size, self.face_b, WHITE);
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
            let low = r.h < 140.0 * s;
            let (edge, gap) = if low { (6.0 * s, 6.0 * s) } else { (12.0 * s, 10.0 * s) };
            let inner = Rect::new(face.x + edge, r.y + edge, face.w - 2.0 * edge, r.h - 2.0 * edge);
            let bh = ((inner.h - gap) / 2.0).min(48.0 * s);
            let total = 2.0 * bh + gap;
            let mut by = inner.y + (inner.h - total) / 2.0;
            let labels = [
                (
                    true,
                    [
                        crate::i18n::t("room.invite_player_long"),
                        crate::i18n::t("room.invite_player_short"),
                    ],
                ),
                (
                    false,
                    [
                        crate::i18n::t("room.invite_viewer_long"),
                        crate::i18n::t("room.invite_viewer_short"),
                    ],
                ),
            ];
            for (play, labels) in labels {
                let b = Rect::new(inner.x, by, inner.w, bh);
                let flash = self
                    .flash
                    .as_ref()
                    .filter(|_| self.copied == play)
                    .map(|(words, _)| words.clone());
                // The words that the button has room for, in the face its style has.
                let u = 1.28 * s;
                let label_face = match self.theme.style {
                    crate::theme::UiStyle::Forge01 => Face::MonoBold,
                    _ => Face::Bold,
                };
                let fits = |words: &str| {
                    let size = (bh * 0.41).clamp(12.0 * u, 15.0 * u);
                    text.width(words, size, label_face) + 48.0 * s <= r.w - 2.0 * edge
                };
                let label = labels.into_iter().find(|l| fits(l)).unwrap_or(labels[1]);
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
                    u,
                );
                if self.invite && t >= 1.0 {
                    self.hits.push((b, Hit::InviteLink(play)));
                }
                by += bh + gap;
            }
        } else {
            let (cx, cy) = (face.x + face.w / 2.0, r.y + r.h / 2.0);
            let d = (r.h * 0.5).min(60.0 * s);
            let b = Rect::new(r.x + (r.w - d) / 2.0, cy - d / 2.0, d, d);
            canvas.circle((cx, cy), (d / 2.0 + 2.0 * s) * squash.max(0.2), Rgba(0, 0, 0, 60));
            canvas.circle(
                (cx, cy),
                d / 2.0 * squash.max(0.2),
                if self.hovered(b) { p.accent_strong } else { p.accent },
            );
            text.draw_icon(canvas, (cx, cy), ui::PLUS, d * 0.46, p.on_accent);
            if !self.invite {
                self.hits.push((b, Hit::InviteFront));
            }
        }
        canvas.pop_clip();
    }

    /// How high the chat is while it is written in.
    fn chat_height(&self, h: f32, m: &Metrics) -> f32 {
        (h * 0.5 + m.bar / 2.0 - m.foot).min(h - m.foot - m.pad)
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
        m: &Metrics,
    ) {
        let s = self.scale;
        let e = s * EM;
        let pad = m.pad;
        // Written in, it has the width that a line needs, also where the window is small.
        let width = if self.chat_open { (320.0 * s).min(w - 2.0 * pad) } else { m.dock };
        let tile_room = self.crowded && !self.chat_open;
        let closed_h = m.tile_h;
        let open_h = self.chat_height(h, m);
        let (dw, dh) = if self.chat_open {
            (width, open_h)
        } else if tile_room {
            (m.tab, closed_h)
        } else {
            (width, closed_h)
        };
        let dock = Rect::new(w - pad - dw, h - m.foot - dh, dw, dh);
        if self.chat_open {
            canvas.shadow(dock, 14.0 * s, 8.0 * s, 0.0, Rgba(0, 0, 0, 120));
        }
        crate::style::draw_surface(canvas, dock, &self.theme, s, p.surface, self.chat_open);
        if tile_room {
            // Crowded: only the chat's tab, with a dot for what was not read.
            let middle = (dock.x + dock.w / 2.0, dock.y + dock.h / 2.0);
            text.draw_icon(canvas, middle, icon::CHAT, 24.0 * s, p.accent_text);
            if self.unread {
                canvas.circle((dock.x + dock.w - 11.0 * s, dock.y + 13.0 * s), 5.0 * s, p.danger);
            }
            self.hits.push((dock, Hit::Chat));
            return;
        }
        canvas.push_clip(dock);
        let form_h = if m.low { 38.0 * s } else { 46.0 * s };
        let banner_h = if self.reply_to.is_some() { 34.0 * s } else { 0.0 };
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
                let wrapped = text.wrap(&line.text, 13.0 * e, self.face_r, list.w - 48.0 * s, 4);
                16.0 * s + wrapped.len() as f32 * 21.0 * s
            } else {
                let body = text.wrap(&line.text, 15.0 * e, self.face_r, inner_w, 40);
                let quote = if line.reply_to.is_some() { 33.0 * s } else { 0.0 };
                8.0 * s + 25.0 * s + quote + body.len() as f32 * 24.0 * s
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
                let wrapped = text.wrap(&line.text, 13.0 * e, self.face_r, list.w - 48.0 * s, 4);
                let mid = y + 8.0 * s + 10.5 * s;
                canvas.fill(
                    Rect::new(list.x + 16.0 * s, mid - 0.5 * s, list.w - 32.0 * s, 1.0 * s),
                    p.border_soft,
                );
                for (i, l) in wrapped.iter().enumerate() {
                    let lw = text.width(l, 13.0 * e, self.face_r);
                    let ly = y + 8.0 * s + i as f32 * 21.0 * s;
                    canvas.fill(
                        Rect::new(
                            list.x + (list.w - lw) / 2.0 - 8.0 * s,
                            ly,
                            lw + 16.0 * s,
                            21.0 * s,
                        ),
                        p.surface,
                    );
                    text.draw_centred(
                        canvas,
                        (list.x + list.w / 2.0, ly + 15.5 * s),
                        l,
                        13.0 * e,
                        self.face_r,
                        p.muted,
                    );
                }
                y += height;
                continue;
            }
            let seen = Rect::new(
                r.x,
                r.y.max(list.y),
                r.w,
                (r.y + r.h).min(list.y + list.h) - r.y.max(list.y),
            );
            if self.chat_open {
                self.lights.push(seen);
            }
            let chosen = self.keyed && self.focus == Some(Hit::Reply(line.id));
            let lit = (self.hovered(seen) || chosen) && self.chat_open;
            if lit {
                canvas.fill(r, p.surface_alt);
            }
            let mine = line.from == me;
            let sender = if mine { "You".to_owned() } else { line.name.clone() };
            let mut ly = y + 4.0 * s + 19.0 * s;
            let sw = text.draw(
                canvas,
                (list.x + 16.0 * s, ly),
                &sender,
                15.0 * e,
                self.face_b,
                if mine { p.accent } else { p.text },
            );
            text.draw(
                canvas,
                (list.x + 16.0 * s + sw + 8.0 * s, ly),
                &self.time(line.at),
                12.0 * e,
                self.face_r,
                p.muted,
            );
            ly += 6.0 * s;
            if let Some(answered) = line.reply_to {
                let quoted = lines.iter().find(|l| l.id == answered);
                let q = Rect::new(list.x + 16.0 * s, ly + 1.0 * s, inner_w, 28.0 * s);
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
                let fitted = text.fit(&words, 13.5 * e, self.face_r, q.w - 16.0 * s).into_owned();
                text.draw(
                    canvas,
                    (q.x + 8.0 * s, q.y + 19.2 * s),
                    &fitted,
                    13.5 * e,
                    self.face_r,
                    p.muted,
                );
                ly += 33.0 * s;
            }
            for body in text.wrap(&line.text, 15.0 * e, self.face_r, inner_w, 40) {
                ly += 24.0 * s;
                text.draw(
                    canvas,
                    (list.x + 16.0 * s, ly - 6.5 * s),
                    &body,
                    15.0 * e,
                    self.face_r,
                    p.text,
                );
            }
            if (lit || (self.keyed && self.chat_open)) && line.id != 0 {
                let b = Rect::new(r.x + r.w - 44.0 * s, r.y.max(list.y), 36.0 * s, 30.0 * s);
                if lit {
                    crate::style::draw_surface(canvas, b, &self.theme, s * 0.6, p.surface, false);
                    let middle = (b.x + b.w / 2.0, b.y + b.h / 2.0);
                    let ink = if self.hovered(b) { p.text } else { p.muted };
                    text.draw_icon(canvas, middle, icon::REPLY, 18.0 * s, ink);
                }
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
                (b.x + 24.0 * s, b.y + 22.0 * s),
                lead,
                14.0 * e,
                self.face_r,
                p.muted,
            );
            let fitted = text.fit(&to, 14.0 * e, self.face_b, b.w - 80.0 * s - lw).into_owned();
            text.draw(
                canvas,
                (b.x + 24.0 * s + lw, b.y + 22.0 * s),
                &fitted,
                14.0 * e,
                self.face_b,
                p.text,
            );
            let x = Rect::new(b.x + b.w - 38.0 * s, b.y, 34.0 * s, b.h);
            let middle = (x.x + x.w / 2.0, x.y + x.h / 2.0);
            text.draw_icon(canvas, middle, ui::CLOSE, 17.0 * s, p.muted);
            self.hits.push((x, Hit::CancelReply));
        }

        canvas.fill(form, p.bg);
        canvas.fill(Rect::new(form.x, form.y, form.w, 1.0 * s), p.border_soft);
        let field = Rect::new(form.x + 8.0 * s + 4.8 * s, form.y, form.w - 70.0 * s, form_h);
        let typing = self.input == Some(Input::Chat);
        if self.typed.is_empty() && !typing {
            text.draw(
                canvas,
                (field.x, field.y + form_h / 2.0 + 5.6 * s),
                crate::i18n::t("room.type_message"),
                15.0 * e,
                self.face_r,
                p.muted,
            );
        } else {
            let shown = text.fit_tail(&self.typed, 15.0 * e, self.face_r, field.w).to_owned();
            let tw = text.draw(
                canvas,
                (field.x, field.y + form_h / 2.0 + 5.6 * s),
                &shown,
                15.0 * e,
                self.face_r,
                p.text,
            );
            if typing && crate::draw::caret_visible(Instant::now()) {
                canvas.fill(
                    Rect::new(
                        field.x + tw + 1.0 * s,
                        field.y + form_h / 2.0 - 10.0 * s,
                        1.5 * s,
                        20.0 * s,
                    ),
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
        let middle = (send.x + send.w / 2.0, send.y + send.h / 2.0);
        let ink = if self.hovered(send) { p.accent_text.lighten(0.2) } else { p.accent_text };
        text.draw_icon(canvas, middle, icon::SEND, 22.0 * s, ink);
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
        let e = s * EM;
        // Beside the People panel where there is room, and else over it, as wide.
        let (width, x) = if w >= 800.0 * s {
            (360.0 * s, w - 370.0 * s)
        } else {
            ((400.0 * s).min(w - 40.0 * s), 20.0 * s)
        };
        let mut y = bottom - 10.0 * s;
        let btn_h = 38.0 * s;
        let gap = 6.0 * s;
        let btn_w = (width - 24.0 * s - 2.0 * gap) / 3.0;
        let height = 12.0 * s + 22.0 * s + 8.0 * s + btn_h + 12.0 * s;
        for (i, knock) in self.knocks.clone().iter().enumerate().rev() {
            let r = Rect::new(x, y - height, width, height);
            crate::style::draw_surface(canvas, r, &self.theme, s, p.surface_alt, true);
            let want = match knock.wants {
                Role::Player => crate::i18n::t("room.wants_to_play"),
                _ => crate::i18n::t("room.wants_to_watch"),
            };
            let title = format!("{} {want}", knock.name);
            let fitted = text.fit(&title, 15.0 * e, self.face_b, width - 24.0 * s).into_owned();
            text.draw(
                canvas,
                (r.x + 12.0 * s, r.y + 27.0 * s),
                &fitted,
                15.0 * e,
                self.face_b,
                p.accent_text,
            );
            let by = r.y + r.h - 12.0 * s - btn_h;
            let choices = [
                (crate::i18n::t("common.play"), Some(Role::Player), p.accent),
                (crate::i18n::t("room.watch"), Some(Role::Viewer), p.surface),
                (crate::i18n::t("common.no"), None, p.danger),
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
                    (br.x + br.w / 2.0, br.y + br.h / 2.0 + 5.4 * s),
                    label,
                    14.0 * e,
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
        let e = s * EM;
        let width = (330.0 * s).min(w - 20.0 * s);
        let x = w - 10.0 * s - width;
        let mut y = bottom - 10.0 * s;
        for peek in self.peeks.clone().iter().rev() {
            let body = text.wrap(&peek.text, 15.0 * e, self.face_r, width - 24.0 * s, 4);
            let height = 18.0 * s + 21.0 * s + body.len() as f32 * 24.0 * s;
            let r = Rect::new(x, y - height, width, height);
            crate::style::draw_surface(canvas, r, &self.theme, s, p.surface_alt, true);
            text.draw(
                canvas,
                (r.x + 12.0 * s, r.y + 25.0 * s),
                &peek.sender,
                15.0 * e,
                self.face_b,
                p.accent_text,
            );
            let mut ly = r.y + 25.0 * s;
            for l in body {
                ly += 24.0 * s;
                text.draw(canvas, (r.x + 12.0 * s, ly), &l, 15.0 * e, self.face_r, p.text);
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
        (w, bottom): (f32, f32),
    ) {
        let s = self.scale;
        let e = s * EM;
        let mut people: Vec<&Member> = room.state.members.iter().collect();
        people.sort_by_key(|m| match m.role {
            Role::Host => 0,
            Role::Player => 1,
            Role::Viewer => 2,
        });
        let row_h = 58.0 * s;
        let head = 52.0 * s;
        let width = (400.0 * s).min(w - 40.0 * s);
        let height =
            (head + 12.0 * s + row_h * people.len() as f32).min((500.0 * s).min(bottom - 30.0 * s));
        let r = Rect::new(20.0 * s, bottom - 10.0 * s - height, width, height);
        crate::style::draw_surface(canvas, r, &self.theme, s, p.surface, true);
        canvas.push_clip(r);
        let header = Rect::new(r.x, r.y, r.w, head);
        // The panel's own corners, down to the header's end.
        canvas.push_clip(header);
        crate::style::draw_surface(canvas, r, &self.theme, s, p.surface_alt, false);
        canvas.pop_clip();
        canvas.fill(Rect::new(r.x, r.y + head - 1.0 * s, r.w, 1.0 * s), p.border_soft);
        text.draw(
            canvas,
            (r.x + 14.0 * s, r.y + 33.0 * s),
            crate::i18n::t("room.people"),
            18.0 * e,
            self.face_b,
            p.text,
        );
        let n = people.len().to_string();
        let nw = text.width(&n, 13.5 * e, self.face_b).max(8.0 * s) + 14.0 * s;
        let pill = Rect::new(r.x + r.w - 14.0 * s - nw, r.y + 14.0 * s, nw, 24.0 * s);
        canvas.rounded(pill, 12.0 * s, p.accent_soft);
        canvas.outline(pill, 12.0 * s, 1.0 * s, p.accent_border);
        text.draw_centred(
            canvas,
            (pill.x + pill.w / 2.0, pill.y + 17.2 * s),
            &n,
            13.5 * e,
            self.face_b,
            p.accent_text,
        );
        let list = Rect::new(r.x, r.y + head, r.w, r.h - head);
        self.people_at = r;
        self.people_max = (12.0 * s + row_h * people.len() as f32 - list.h).max(0.0);
        self.people_scroll = self.people_scroll.min(self.people_max);
        canvas.push_clip(list);
        let mut y = list.y + 6.0 * s - self.people_scroll;
        for member in people {
            let row = Rect::new(r.x + 6.0 * s, y, r.w - 12.0 * s, row_h - 4.0 * s);
            if row.y + row.h < list.y {
                y += row_h;
                continue;
            }
            self.lights.push(row);
            if self.hovered(row) {
                canvas.rounded(row, 8.0 * s, p.hover);
            }
            let (cx, cy) = (row.x + 8.0 * s + 19.0 * s, row.y + row.h / 2.0);
            canvas.circle((cx, cy), 19.0 * s, p.accent_soft);
            canvas.ring((cx, cy), 19.0 * s, 1.0 * s, p.accent_border);
            let initial: String =
                member.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            text.draw_centred(
                canvas,
                (cx, cy + 6.0 * s),
                &initial,
                16.0 * e,
                self.face_b,
                p.accent_text,
            );
            let tx = cx + 19.0 * s + 11.0 * s;
            let seats = room.state.seats_of(member.id);
            let chips_w = seats.len() as f32 * 42.0 * s;
            let mine = member.id == room.you;
            let name_w = row.x + row.w - tx - chips_w - 8.0 * s;
            let fitted = text
                .fit(
                    &member.name,
                    16.0 * e,
                    self.face_r,
                    name_w - if mine { 54.0 * s } else { 0.0 },
                )
                .into_owned();
            let nw =
                text.draw(canvas, (tx, row.y + 24.0 * s), &fitted, 16.0 * e, self.face_r, p.text);
            if mine {
                text.draw(
                    canvas,
                    (tx + nw, row.y + 24.0 * s),
                    " (you)",
                    16.0 * e,
                    self.face_r,
                    p.muted,
                );
            }
            let role = match member.role {
                Role::Host => crate::i18n::t("room.host"),
                Role::Player => crate::i18n::t("room.invite_player_short"),
                Role::Viewer => crate::i18n::t("room.invite_viewer_short"),
            };
            let rw =
                text.draw(canvas, (tx, row.y + 44.0 * s), role, 13.0 * e, self.face_r, p.muted);
            if let Some(encoder) = room.state.cannot_play(member.id) {
                let words = format!("  ·  Can't decode {encoder}");
                let fitted = text.fit(&words, 13.0 * e, self.face_b, name_w - rw).into_owned();
                text.draw(
                    canvas,
                    (tx + rw, row.y + 44.0 * s),
                    &fitted,
                    13.0 * e,
                    self.face_b,
                    p.danger,
                );
            } else if room.state.fell_back_to_ws(member.id) {
                let words = format!("  ·  {}", crate::i18n::t("room.ws_fallback"));
                let fitted = text.fit(&words, 13.0 * e, self.face_b, name_w - rw).into_owned();
                text.draw(
                    canvas,
                    (tx + rw, row.y + 44.0 * s),
                    &fitted,
                    13.0 * e,
                    self.face_b,
                    Rgba(0xd9, 0x77, 0x06, 255),
                );
            }
            let mut cx = row.x + row.w - 8.0 * s - chips_w;
            for seat in seats {
                let w0 = text.draw(
                    canvas,
                    (cx, cy + 5.0 * s),
                    ui::CONTROLLER,
                    18.0 * s,
                    Face::Icons,
                    p.accent_text,
                );
                text.draw(
                    canvas,
                    (cx + w0 + 3.0 * s, cy + 5.0 * s),
                    &(seat + 1).to_string(),
                    14.0 * e,
                    self.face_b,
                    theme.colours.player(seat),
                );
                cx += 42.0 * s;
            }
            y += row_h;
            if y > r.y + r.h {
                break;
            }
        }
        canvas.pop_clip();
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
        (w, bottom): (f32, f32),
    ) {
        let s = self.scale;
        let e = s * EM;
        let theme = self.theme;
        let c = theme.colours;
        let width = (w - 40.0 * s).min(1400.0 * s);
        let height = (bottom - 40.0 * s).max(260.0 * s);
        let r = Rect::new(20.0 * s, bottom - 20.0 * s - height, width, height);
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
        let head = Rect::new(r.x, r.y, r.w, 94.0 * s);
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
            let cr = Rect::new(x, top, 48.0 * s, 62.0 * s);
            canvas.fill(cr, c.background);
            canvas.image_contain(cr, cover, 1.0);
            canvas.outline(cr, 0.0, 1.0, c.high);
            x += cr.w + 12.0 * s;
        }
        let (badge, badge_col) = if room.state.changing.is_some() {
            (crate::i18n::t("room.starting_next"), c.accent)
        } else {
            (crate::i18n::t("room.now_playing"), c.accent)
        };
        canvas.fill(Rect::new(x, top + 3.0 * s, 8.0 * s, 8.0 * s), badge_col);
        let bw = text.draw(
            canvas,
            (x + 14.0 * s, top + 13.0 * s),
            badge,
            12.0 * e,
            Face::MonoBold,
            badge_col,
        );
        if let Some(wm) = crate::style::emulator_wordmark_by_folder(sys.folder) {
            crate::style::draw_wordmark_badge(
                canvas,
                &wm,
                x + 14.0 * s + bw + 14.0 * s,
                top - 2.0 * s,
                18.0 * s,
                90.0 * s,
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
            let lh = 28.0 * s;
            let lw = (lh * shape).min(tw.min(320.0 * s));
            canvas.image_contain(Rect::new(x, top + 18.0 * s, lw, lh), logo, 1.0);
        } else {
            let name = text.fit(&art.name, 20.0 * e, theme.types.heading.face, tw).into_owned();
            text.draw(
                canvas,
                (x, top + 42.0 * s),
                &name,
                20.0 * e,
                theme.types.heading.face,
                c.text,
            );
        }
        let sub = text.fit(&sub, 12.0 * e, Face::Mono, tw).into_owned();
        text.draw(canvas, (x, top + 64.5 * s), &sub, 12.0 * e, Face::Mono, c.dim);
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

    /// **The choice of microphone and camera**, SealSkin's settings: over everything, until it is
    /// closed or someone presses beside it.
    fn draw_settings(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        (w, h): (f32, f32),
    ) {
        let s = self.scale;
        let e = s * EM;
        let all = Rect::new(0.0, 0.0, w, h);
        canvas.fill(all, Rgba(0, 0, 0, 153));
        self.modal = self.hits.len();
        self.hits.push((all, Hit::SettingsOut));

        let (label_h, row_h, gap) = (34.0 * s, 48.0 * s, 6.0 * s);
        let (mics, mic, cams, cam) = self.devices.clone().unwrap_or_default();
        let known = self.devices.is_some();
        // Android has one microphone and no list: a headset's when it is plugged in.
        let no_mics = if cfg!(target_os = "android") {
            "The phone's own, or a headset's"
        } else {
            "No microphone was found."
        };
        type Pick = fn(usize) -> Hit;
        let sections: [(&str, &str, Vec<Device>, String, Pick); 2] = [
            (crate::i18n::t("room.microphone"), no_mics, mics, mic, Hit::MicPick),
            (crate::i18n::t("room.camera"), "No webcam was found.", cams, cam, Hit::CamPick),
        ];
        // The system's own choice goes first; a list that is not there has one line in its place.
        let rows = |devices: &[Device]| if devices.is_empty() { 1 } else { devices.len() + 1 };
        let section_h = |n: usize| label_h + n as f32 * (row_h + gap);
        let between = 14.0 * s;
        let content = sections.iter().map(|x| section_h(rows(&x.2))).sum::<f32>() + between;

        let width = (520.0 * s).min(w - 20.0 * s);
        let (head, pad) = (62.0 * s, if width < 400.0 * s { 14.0 * s } else { 24.0 * s });
        let height = (head + content + 2.0 * pad).min(h - 16.0 * s);
        let r = Rect::new((w - width) / 2.0, (h - height) / 2.0, width, height).snapped();
        crate::style::draw_surface(canvas, r, &self.theme, s, p.surface, true);
        self.hits.push((r, Hit::Inside));
        let base = (r.x + pad, r.y + head / 2.0 + 7.5 * s);
        text.draw(
            canvas,
            base,
            crate::i18n::t("common.settings"),
            20.0 * e,
            self.face_b,
            p.accent_text,
        );
        canvas.fill(Rect::new(r.x, r.y + head - 1.0 * s, r.w, 1.0 * s), p.border_soft);
        let x =
            Rect::new(r.x + r.w - pad.min(16.0 * s) - 40.0 * s, r.y + 11.0 * s, 40.0 * s, 40.0 * s);
        if self.hovered(x) {
            canvas.rounded(x, 8.0 * s, p.hover);
        }
        let middle = (x.x + x.w / 2.0, x.y + x.h / 2.0);
        let ink = if self.hovered(x) { p.text } else { p.muted };
        text.draw_icon(canvas, middle, ui::CLOSE, 24.0 * s, ink);

        let body = Rect::new(r.x, r.y + head, r.w, r.h - head - 6.0 * s);
        self.settings_body = body;
        self.settings_max = (content + 2.0 * pad - body.h).max(0.0);
        self.settings_scroll = self.settings_scroll.min(self.settings_max);
        canvas.push_scroll_clip(body);
        let mut y = body.y + pad - self.settings_scroll;
        for (label, none, devices, chosen, pick) in sections {
            let base = (r.x + pad, y + 20.0 * s);
            text.draw(canvas, base, label, 16.0 * e, self.face_b, p.text);
            y += label_h;
            let place = |y: f32| Rect::new(r.x + pad, y, r.w - 2.0 * pad, row_h);
            if devices.is_empty() {
                let row = place(y);
                canvas.rounded(row, 8.0 * s, p.bg);
                let words = if known { none } else { crate::i18n::t("room.looking_for_devices") };
                let base = (row.x + 14.0 * s, row.y + row.h / 2.0 + 5.6 * s);
                let words = text.fit(words, 15.0 * e, self.face_r, row.w - 28.0 * s);
                text.draw(canvas, base, &words, 15.0 * e, self.face_r, p.muted);
                y += row_h + gap + between;
                continue;
            }
            // One that is gone is the system's choice again.
            let chosen = devices.iter().position(|d| d.id == chosen).map_or(0, |at| at + 1);
            for at in 0..=devices.len() {
                let (row, hit) = (place(y), pick(at));
                y += row_h + gap;
                self.settings_rows.push((row, hit));
                let (top, bottom) = (row.y.max(body.y), (row.y + row.h).min(body.y + body.h));
                let seen = Rect::new(row.x, top, row.w, (bottom - top).max(0.0));
                self.hits.push((seen, hit));
                let (here, lit) = (at == chosen, self.hovered(seen));
                canvas.rounded(row, 8.0 * s, if lit { p.hover } else { p.bg });
                let edge = if here { p.accent } else { p.border_strong };
                canvas.outline(row, 8.0 * s, if here { 2.0 * s } else { 1.0 * s }, edge);
                let name = match at.checked_sub(1).map(|at| &devices[at].name) {
                    None => crate::i18n::t("room.system_default").to_owned(),
                    Some(name) if name.is_empty() => format!("{label} {at}"),
                    Some(name) => name.clone(),
                };
                let face = if here { self.face_b } else { self.face_r };
                let name = text.fit(&name, 15.0 * e, face, row.w - 60.0 * s).into_owned();
                let base = (row.x + 14.0 * s, row.y + row.h / 2.0 + 5.6 * s);
                text.draw(canvas, base, &name, 15.0 * e, face, p.text);
                if here {
                    let middle = (row.x + row.w - 24.0 * s, row.y + row.h / 2.0);
                    text.draw_icon(canvas, middle, ui::CHECK, 20.0 * s, p.accent_text);
                }
            }
            y += between;
        }
        canvas.pop_clip();
        self.hits.push((x, Hit::SettingsClose));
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
        let e = s * EM;
        canvas.fill(Rect::new(0.0, 0.0, w, h), Rgba(0, 0, 0, 153));
        self.modal = self.hits.len();
        self.hits.push((Rect::new(0.0, 0.0, w, h), Hit::Inside));
        let width = (460.0 * s).min(w - 16.0 * s);
        let inner_w = width - 48.0 * s;
        let words = crate::i18n::t("room.choose_username");
        let lines = text.wrap(words, 15.5 * e, self.face_r, inner_w, 3);
        let height = 208.0 * s + lines.len() as f32 * 25.0 * s;
        let r = Rect::new((w - width) / 2.0, (h - height) / 2.0, width, height);
        crate::style::draw_surface(canvas, r, &self.theme, s, p.surface, true);
        let x = r.x + 24.0 * s;
        text.draw(
            canvas,
            (x, r.y + 44.0 * s),
            crate::i18n::t("room.welcome_title"),
            22.0 * e,
            self.face_b,
            p.accent_text,
        );
        let mut y = r.y + 54.0 * s;
        for line in lines {
            y += 25.0 * s;
            text.draw(canvas, (x, y), &line, 15.5 * e, self.face_r, p.muted);
        }
        let field = Rect::new(x, y + 18.0 * s, inner_w, 48.0 * s);
        let typing = self.input == Some(Input::Name);
        canvas.rounded(field, 10.0 * s, p.bg);
        canvas.outline(field, 10.0 * s, 1.0 * s, if typing { p.accent } else { p.border_strong });
        let base = (field.x + 12.0 * s, field.y + field.h / 2.0 + 6.2 * s);
        let size = 17.0 * e;
        if name.is_empty() {
            text.draw(canvas, base, crate::i18n::t("room.your_name"), size, self.face_r, p.muted);
        }
        let shown = text.fit_tail(name, size, self.face_r, inner_w - 26.0 * s).to_owned();
        let tw = text.draw(canvas, base, &shown, size, self.face_r, p.text);
        if typing && crate::draw::caret_visible(Instant::now()) {
            let caret = Rect::new(base.0 + tw + 1.0 * s, field.y + 12.0 * s, 1.5 * s, 24.0 * s);
            canvas.fill(caret, p.accent);
        }
        self.hits.push((field, Hit::NameInput));
        let join = Rect::new(x, field.y + field.h + 16.0 * s, inner_w, 48.0 * s);
        crate::style::draw_button(
            canvas,
            text,
            join,
            None,
            crate::i18n::t("room.join"),
            true,
            self.hovered(join),
            &self.theme,
            1.28 * s,
        );
        self.hits.push((join, Hit::NameJoin));
    }

    fn draw_ended(&mut self, canvas: &mut Canvas<'_>, text: &mut Text, p: &Palette, reason: &str) {
        let s = self.scale;
        let e = s * EM;
        let (w, h) = canvas.size();
        canvas.fill(Rect::new(0.0, 0.0, w, h), Rgba(0, 0, 0, 217));
        text.draw_centred(
            canvas,
            (w / 2.0, h / 2.0 - 10.0 * s),
            crate::i18n::t("common.disconnected"),
            31.0 * e,
            self.face_b,
            p.accent_text,
        );
        text.draw_centred(
            canvas,
            (w / 2.0, h / 2.0 + 30.0 * s),
            crate::i18n::t("room.session_ended"),
            19.0 * e,
            self.face_r,
            p.text,
        );
        if !reason.is_empty() {
            text.draw_centred(
                canvas,
                (w / 2.0, h / 2.0 + 62.0 * s),
                reason,
                15.5 * e,
                self.face_r,
                p.muted,
            );
        }
        let leave = Rect::new((w - 200.0 * s) / 2.0, h / 2.0 + 92.0 * s, 200.0 * s, 48.0 * s);
        let lit = self.hovered(leave);
        let theme = self.theme;
        crate::style::draw_button(
            canvas,
            text,
            leave,
            None,
            crate::i18n::t("room.leave"),
            true,
            lit,
            &theme,
            1.28 * s,
        );
        self.hits.push((leave, Hit::Leave));
    }

    /// Says over the game why its picture stands still: the connection is tried again, or this
    /// device cannot decode it.
    fn draw_notice(
        &self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        p: &Palette,
        w: f32,
        lines: &[&str],
    ) {
        let s = self.scale;
        let room = w - 48.0 * s;
        let lines: Vec<_> = (lines.iter().enumerate())
            .map(|(at, line)| {
                let (size, face, ink) = if at == 0 {
                    (16.0 * s * EM, self.face_b, p.accent_text)
                } else {
                    (14.0 * s * EM, self.face_r, p.text)
                };
                (text.fit(line, size, face, room).into_owned(), size, face, ink)
            })
            .collect();
        let wide = (lines.iter())
            .map(|(words, size, face, _)| text.width(words, *size, *face))
            .fold(0.0, f32::max)
            + 32.0 * s;
        let line_high = 24.0 * s;
        let high = line_high * lines.len() as f32 + 20.0 * s;
        let panel = Rect::new((w - wide) / 2.0, self.bar_y / 2.0 - high / 2.0, wide, high);
        crate::style::draw_surface(canvas, panel, &self.theme, s, p.surface, true);
        for (at, (words, size, face, ink)) in lines.into_iter().enumerate() {
            let middle = panel.y + 10.0 * s + line_high * (at as f32 + 0.5);
            text.draw_centred(canvas, (w / 2.0, middle + size * BASE), &words, size, face, ink);
        }
    }
}

/// Someone's camera: its last picture, and the one whose texture shows it on the GPU, which is of
/// the same size. All of a camera's pictures are uploaded to the one texture.
struct Camera {
    now: Arc<Image>,
    texture: Arc<Image>,
    /// Whether the texture does not have the last picture yet.
    fresh: bool,
}

impl Camera {
    fn new(now: Arc<Image>) -> Self {
        Self { texture: Arc::clone(&now), now, fresh: false }
    }

    /// Uploads the last picture, if the texture does not have it yet.
    fn upload(&mut self, frame: &mut UiFrame) {
        if std::mem::take(&mut self.fresh) {
            self.now.upload_over(&self.texture, frame);
        }
    }

    /// The picture to record: its texture has the last one once the frame is drawn.
    fn record(&mut self, frame: &mut UiFrame) -> Arc<Image> {
        if self.texture.is_uploaded(frame.epoch) {
            self.upload(frame);
        } else {
            *self = Self::new(Arc::clone(&self.now));
        }
        Arc::clone(&self.texture)
    }
}

/// Leaves a tile transparent, for the camera that is played under the bar's picture, and gives the
/// part of it that shows. Its corners stay the bar's: `corner` pixels, rounded or cut.
fn open_tile(canvas: &mut Canvas<'_>, r: Rect, corner: f32, cut: bool) -> Rect {
    let c = canvas.clip_rect();
    let (x0, y0) = (r.x.max(c.x).max(0.0), r.y.max(c.y).max(0.0));
    let (x1, y1) = ((r.x + r.w).min(c.x + c.w), (r.y + r.h).min(c.y + c.h));
    let shown = Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0));
    if canvas.is_gpu() || canvas.is_inspecting() {
        return shown;
    }
    let (w, h) = canvas.size();
    let (w, h) = (w as usize, h as usize);
    let rows = shown.y.round() as usize..((shown.y + shown.h).round() as usize).min(h);
    let pixels = canvas.pixels_mut();
    for row in rows {
        let y = row as f32 + 0.5;
        let into = (corner - (y - r.y).min(r.y + r.h - y)).clamp(0.0, corner);
        let aside = if cut { into } else { corner - (corner * corner - into * into).sqrt() };
        let from = (r.x + aside).max(shown.x).round() as usize;
        let to = ((r.x + r.w - aside).min(shown.x + shown.w).round().max(0.0) as usize).min(w);
        if from < to {
            pixels[(row * w + from) * 4..(row * w + to) * 4].fill(0);
        }
    }
    shown
}

/// The style's mark around what is chosen or open. Deck's has its light around it on the GPU as well,
/// where the views' has none.
fn focus_ring(
    canvas: &mut Canvas<'_>,
    r: Rect,
    radius: f32,
    accent: Rgba,
    theme: &crate::theme::Theme,
    u: f32,
) {
    if theme.style == crate::theme::UiStyle::Deck && canvas.is_gpu() {
        for (out, alpha) in [(4.0 * u, 34), (2.0 * u, 76)] {
            canvas.outline(r.inset(-out), radius + out, (2.0 * u).max(1.5), accent.alpha(alpha));
        }
    }
    crate::style::draw_focus_ring(canvas, r, radius, accent, theme, u);
}

/// A soft light around a rectangle, on what is drawn already.
fn glow(canvas: &mut Canvas<'_>, r: Rect, radius: f32, spread: f32, colour: Rgba) {
    let rings = (spread / 1.2).round().max(6.0) as usize;
    let step = spread / rings as f32;
    for ring in 0..rings {
        let out = step * (ring + 1) as f32;
        let fade = 1.0 - ring as f32 / rings as f32;
        let alpha = (150.0 * fade * fade) as u8;
        canvas.outline(r.inset(-out), radius + out, step + 0.5, colour.alpha(alpha));
    }
}

/// The id of a device by its place in the list, after the system's own choice (0, which has none).
fn picked(devices: &[Device], at: usize) -> String {
    at.checked_sub(1).and_then(|at| devices.get(at)).map(|d| d.id.clone()).unwrap_or_default()
}

/// Puts a member into a set, or takes them out of it. Whether they are in it now.
fn flip(of: &mut HashSet<u32>, member: u32) -> bool {
    let into = !of.remove(&member);
    if into {
        of.insert(member);
    }
    into
}

/// The nearest target above or below one, not further aside than `aside`.
fn beyond(targets: &[(Rect, Hit)], from: usize, down: bool, aside: f32) -> Option<usize> {
    let centre = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let (x, y) = centre(targets[from].0);
    let far = |r: Rect| {
        let (tx, ty) = centre(r);
        let dy = if down { ty - y } else { y - ty };
        let dx = (tx - x).abs();
        (dy > 8.0 && dx <= aside.max(r.w / 2.0)).then_some(dy + 2.0 * dx)
    };
    let near = |(at, (r, _)): (usize, &(Rect, Hit))| far(*r).map(|d| (at, d));
    let found = targets.iter().enumerate().filter_map(near).min_by(|a, b| a.1.total_cmp(&b.1));
    found.map(|(at, _)| at)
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
    use forge_app::ui_gpu::{UiCmd, UiTextureFormat, UiTextureUpload};
    use forge_stream::room::{Game, Links, RoomState};

    fn room(you: u32) -> RoomView {
        let member = |id, role| Member {
            id,
            name: format!("m{id}"),
            role,
            client: "web".into(),
            plays: None,
            stuck: None,
            camera: false,
            mic: false,
            transport: None,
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
                webtransport: false,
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
        assert_eq!(ui.inset(), 160, "a bar's least height");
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

        // A controller that is given the bar is on the card, for what they asked.
        let k3 = Knock { id: "k3".into(), name: "Cy".into(), wants: Role::Viewer, since: 3000 };
        assert!(ui.hear(&FromRoom::Knocks { knocks: vec![k3] }, 1));
        assert!(!ui.is_open(), "the game keeps its controls until then");
        ui.toggle();
        drawn(&mut ui, &r);
        assert_eq!(
            ui.press(Button::South, &r),
            [UiDoes::Room(ToRoom::Admit { knock: "k3".into(), role: Some(Role::Viewer) })]
        );
    }

    #[test]
    fn faces_and_speaking_follow_the_room() {
        let mut ui = RoomUi::new();
        let mut r = room(1);
        let img = Arc::new(Image::new(vec![255; 4 * 4 * 4], (4, 4)));
        ui.set_face(2, Some(img));
        ui.set_speaking(2, true);
        assert!(ui.faces.contains_key(&2));
        assert!(ui.talks(2));

        // When member 2 has camera off in a state update, face is cleared.
        r.state.members[1].camera = false;
        ui.hear(&FromRoom::State { room: r.state.clone() }, 1);
        assert!(!ui.faces.contains_key(&2));
        assert!(ui.talks(2));

        // A camera that the page plays leaves its tile open, and the bar tells where.
        r.state.members[1].camera = true;
        ui.set_live(2, true);
        let pixels = drawn(&mut ui, &r);
        let tile = ui.live_tiles()[0];
        let whole =
            (tile.shown.w - tile.rect.w).abs() < 0.1 && (tile.shown.h - tile.rect.h).abs() < 0.1;
        assert!(tile.member == 2 && whole);
        let at = |x: f32, y: f32| (y as usize * 1280 + x as usize) * 4 + 3;
        let middle = at(tile.rect.x + tile.rect.w / 2.0, tile.rect.y + tile.rect.h / 2.0);
        assert_eq!(pixels[middle], 0);

        // Removing member 2 clears speaking too.
        r.state.members.retain(|m| m.id != 2);
        ui.hear(&FromRoom::State { room: r.state.clone() }, 1);
        assert!(!ui.speaking.contains(&2));
    }

    /// The room with its third member a player as well, who so has a tile.
    fn players(you: u32) -> RoomView {
        let mut room = room(you);
        room.state.members[2].role = Role::Player;
        room
    }

    fn named(ui: &RoomUi, want: &str) -> (f32, f32) {
        let (r, _) = ui.targets().into_iter().find(|(_, name)| name == want).expect(want);
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    fn has(ui: &RoomUi, hit: Hit) -> bool {
        ui.hits.iter().any(|(_, h)| *h == hit)
    }

    /// The alpha that the bar has at a point.
    fn alpha(pixels: &[u8], at: (f32, f32)) -> u8 {
        pixels[(at.1 as usize * 1280 + at.0 as usize) * 4 + 3]
    }

    /// How many of the pixels of a place are of a colour, or near it.
    fn count(pixels: &[u8], r: Rect, colour: Rgba) -> usize {
        let near = |a: u8, b: u8| a.abs_diff(b) < 24;
        let rows = r.y.max(0.0) as usize..(r.y + r.h).min(720.0) as usize;
        rows.flat_map(|y| (r.x as usize..(r.x + r.w) as usize).map(move |x| (y * 1280 + x) * 4))
            .filter(|&i| {
                let px = &pixels[i..i + 4];
                near(px[0], colour.0)
                    && near(px[1], colour.1)
                    && near(px[2], colour.2)
                    && px[3] > 200
            })
            .count()
    }

    fn tile(ui: &RoomUi, id: u32) -> Rect {
        ui.targets().into_iter().find(|(_, name)| *name == format!("Tile({id})")).unwrap().0
    }

    #[test]
    fn ones_own_tile_shows_its_buttons_to_a_pointer() {
        let mut ui = RoomUi::new();
        let r = room(1);
        drawn(&mut ui, &r);
        assert!(!has(&ui, Hit::MicToggle), "only while it is pointed at");
        let (mic, cam) = (named(&ui, "MicToggle"), named(&ui, "CamToggle"));
        ui.pointer(mic, Pointer::Move, &r);
        assert!(ui.changed());
        drawn(&mut ui, &r);
        assert_eq!(click(&mut ui, &r, mic), [UiDoes::Mic(true)]);
        ui.pointer(cam, Pointer::Move, &r);
        drawn(&mut ui, &r);
        assert_eq!(click(&mut ui, &r, cam), [UiDoes::Camera(true)]);
        assert!(ui.local_mic && ui.local_cam);
        ui.pointer((-1.0, -1.0), Pointer::Move, &r);
        drawn(&mut ui, &r);
        assert!(!has(&ui, Hit::MicToggle));
    }

    #[test]
    fn a_tap_on_ones_own_tile_only_shows_the_buttons() {
        let mut ui = RoomUi::new();
        let r = room(1);
        drawn(&mut ui, &r);
        let mic = named(&ui, "MicToggle");
        assert_eq!(click(&mut ui, &r, mic), []);
        drawn(&mut ui, &r);
        assert!(has(&ui, Hit::MicToggle));
        assert_eq!(click(&mut ui, &r, mic), [UiDoes::Mic(true)]);
    }

    #[test]
    fn the_devices_are_asked_for_and_chosen() {
        let mut ui = RoomUi::new();
        let r = room(1);
        drawn(&mut ui, &r);
        let cog = named(&ui, "MediaSettings");
        ui.pointer(cog, Pointer::Move, &r);
        drawn(&mut ui, &r);
        assert_eq!(click(&mut ui, &r, cog), [UiDoes::Devices]);
        drawn(&mut ui, &r);
        assert!(!has(&ui, Hit::MicPick(0)), "nothing to choose before the lists come");
        let device = |id: &str| Device { id: id.into(), name: format!("Device {id}") };
        ui.set_devices(vec![device("a"), device("b")], "a", Vec::new(), "");
        drawn(&mut ui, &r);
        assert!(!has(&ui, Hit::CamPick(0)), "no camera, and so no choice of one");
        let at = centre(&ui, Hit::MicPick(2));
        assert_eq!(click(&mut ui, &r, at), [UiDoes::MicDevice("b".into())]);
        let at = centre(&ui, Hit::MicPick(0));
        assert_eq!(click(&mut ui, &r, at), [UiDoes::MicDevice(String::new())]);
        // Nothing of the bar can be chosen around it, and a click there closes it.
        assert!(ui.settings);
        assert_eq!(click(&mut ui, &r, (5.0, 700.0)), []);
        assert!(!ui.settings);
    }

    #[test]
    fn who_speaks_is_green_and_not_the_accent() {
        let mut ui = RoomUi::new();
        let r = players(1);
        let green =
            Palette::of(&crate::theme::ThemeSpec::default().resolve(Some(true), None).colours)
                .success;
        let quiet = drawn(&mut ui, &r);
        let handle = ui.hits.iter().find(|(_, h)| *h == Hit::Handle).unwrap().0;
        assert_eq!(count(&quiet, handle, green), 0);
        ui.set_speaking(2, true);
        assert!(ui.changed());
        let loud = drawn(&mut ui, &r);
        assert!(count(&loud, handle, green) > 200, "the handle");
        assert!(count(&loud, tile(&ui, 2), green) > 400, "the speaker's tile");
        assert_eq!(count(&loud, tile(&ui, 3), green), 0, "nobody else's");

        // The handle has it too while the bar is hidden.
        ui.shown = false;
        let hidden = drawn(&mut ui, &r);
        let handle = ui.hits.iter().find(|(_, h)| *h == Hit::Handle).unwrap().0;
        assert!(count(&hidden, handle, green) > 200);
        ui.set_speaking(2, false);
        assert!(ui.changed());
        assert_eq!(count(&drawn(&mut ui, &r), handle, green), 0);
    }

    #[test]
    fn a_member_is_muted_and_hidden_for_oneself() {
        let mut ui = RoomUi::new();
        // Anyone can, not only the host.
        let mut r = room(2);
        r.state.members[0].camera = true;
        ui.set_live(1, true);
        ui.set_speaking(1, true);
        drawn(&mut ui, &r);
        assert!(ui.talks(1));
        assert_eq!(ui.live_tiles().len(), 1);
        assert!(!has(&ui, Hit::MuteVoice(2)), "not oneself");
        let at = centre(&ui, Hit::MuteVoice(1));
        assert_eq!(click(&mut ui, &r, at), [UiDoes::MuteMember(1, true)]);
        assert!(!ui.anyone_talks(), "who is not heard lights nothing up");
        let at = centre(&ui, Hit::HideCam(1));
        assert_eq!(click(&mut ui, &r, at), [UiDoes::HideMember(1, true)]);
        drawn(&mut ui, &r);
        assert!(ui.live_tiles().is_empty());
        assert_eq!(click(&mut ui, &r, at), [UiDoes::HideMember(1, false)]);
        let at = centre(&ui, Hit::MuteVoice(1));
        assert_eq!(click(&mut ui, &r, at), [UiDoes::MuteMember(1, false)]);
        assert!(ui.talks(1));
    }

    #[test]
    fn the_host_names_the_speaker() {
        let mut ui = RoomUi::new();
        let mut r = room(1);
        drawn(&mut ui, &r);
        assert!(has(&ui, Hit::Star(1)), "also themselves");
        let at = centre(&ui, Hit::Star(2));
        let speaker = |member| [UiDoes::Room(ToRoom::Speaker { member })];
        assert_eq!(click(&mut ui, &r, at), speaker(Some(2)));
        r.state.speaker = Some(2);
        let yellow =
            Palette::of(&crate::theme::ThemeSpec::default().resolve(Some(true), None).colours)
                .speaker;
        let pixels = drawn(&mut ui, &r);
        assert!(count(&pixels, tile(&ui, 2), yellow) > 400);
        assert_eq!(click(&mut ui, &r, at), speaker(None));

        // Everybody sees who it is, and only the host has the button.
        let mut guest = players(3);
        guest.state.speaker = Some(2);
        let mut ui = RoomUi::new();
        let pixels = drawn(&mut ui, &guest);
        assert!(count(&pixels, Rect::new(0.0, 500.0, 1280.0, 220.0), yellow) > 400);
        assert!(!ui.hits.iter().any(|(_, h)| matches!(h, Hit::Star(_))));
    }

    #[test]
    fn the_bar_is_drawn_again_only_when_something_shown_changes() {
        let mut ui = RoomUi::new();
        let r = players(1);
        ui.set_speaking(2, true);
        drawn(&mut ui, &r);
        assert!(!ui.changed());
        ui.set_speaking(2, true);
        assert!(!ui.changed(), "still speaking");
        ui.pointer((300.0, 100.0), Pointer::Move, &r);
        ui.pointer((400.0, 120.0), Pointer::Move, &r);
        assert!(!ui.changed(), "over the game");
        let other = tile(&ui, 3);
        ui.pointer((other.x + 60.0, other.y + 60.0), Pointer::Move, &r);
        for x in 0..20 {
            ui.pointer((other.x + 60.0 + x as f32, other.y + 60.0), Pointer::Move, &r);
        }
        assert!(!ui.changed(), "over someone's tile");
        ui.set_fullscreen(false);
        ui.set_local_media(false, false);
        assert!(!ui.changed());
        // Hidden, neither someone more who speaks nor a picture is seen.
        ui.shown = false;
        drawn(&mut ui, &r);
        ui.set_speaking(3, true);
        ui.set_face(2, Some(Arc::new(Image::new(vec![255; 64], (4, 4)))));
        assert!(!ui.changed());
    }

    fn recorded(ui: &mut RoomUi, room: &RoomView, frame: &mut UiFrame, epoch: u64) {
        frame.begin((1280, 720), epoch);
        let theme = crate::theme::ThemeSpec::default().resolve(Some(true), None);
        ui.draw(&mut Canvas::recording(frame), &theme, room);
    }

    /// The textures that a frame uploads whole, and the first byte of each.
    fn whole(frame: &UiFrame) -> Vec<(u64, u8)> {
        let whole = |up: &UiTextureUpload| match up {
            UiTextureUpload::Full { id, format: UiTextureFormat::Rgba8, pixels, .. } => {
                Some((*id, pixels[0]))
            }
            _ => None,
        };
        frame.uploads.iter().filter_map(whole).collect()
    }

    #[test]
    fn a_new_picture_of_a_camera_is_one_upload_and_no_drawing_on_the_gpu() {
        let face = |shade: u8, side: u32| {
            Some(Arc::new(Image::new(vec![shade; (side * side * 4) as usize], (side, side))))
        };
        let (mut ui, r, mut frame) = (RoomUi::new(), players(1), UiFrame::default());
        ui.set_gpu(true);
        ui.set_face(2, face(1, 8));
        ui.set_face(3, face(2, 8));
        recorded(&mut ui, &r, &mut frame, 1);
        let first = whole(&frame);
        assert_eq!(first.len(), 2);
        let texture = first.iter().find(|(_, shade)| *shade == 1).unwrap().0;
        let shows = |frame: &UiFrame, texture| {
            let is = |cmd: &UiCmd| matches!(cmd, UiCmd::Image { tex_id, .. } if *tex_id == texture);
            frame.commands.iter().any(is)
        };
        assert!(shows(&frame, texture));

        // The next ones go to the same texture, only the last of them, and once.
        for shade in 10..14 {
            ui.set_face(2, face(shade, 8));
        }
        assert!(!ui.changed());
        frame.begin((1280, 720), 1);
        assert!(ui.pictures(&mut frame));
        assert_eq!((whole(&frame), frame.uploads.len()), (vec![(texture, 13)], 1));
        assert!(frame.commands.is_empty() && frame.releases.is_empty());
        frame.begin((1280, 720), 1);
        assert!(!ui.pictures(&mut frame));

        // One that came before something else changed is in the frame of that.
        ui.set_face(2, face(20, 8));
        ui.set_speaking(3, true);
        assert!(ui.changed());
        recorded(&mut ui, &r, &mut frame, 1);
        assert_eq!(whole(&frame), [(texture, 20)]);
        assert!(shows(&frame, texture));

        // A camera whose tile does not show it uploads nothing until it does.
        ui.hidden_cams.insert(2);
        recorded(&mut ui, &r, &mut frame, 1);
        ui.set_face(2, face(30, 8));
        frame.begin((1280, 720), 1);
        assert!(!ui.pictures(&mut frame));
        ui.hidden_cams.clear();
        recorded(&mut ui, &r, &mut frame, 1);
        assert_eq!(whole(&frame), [(texture, 30)]);

        // A context that was lost gets the last pictures, not the first ones.
        ui.set_face(2, face(40, 8));
        recorded(&mut ui, &r, &mut frame, 2);
        let mut shades: Vec<_> = whole(&frame).iter().map(|(_, shade)| *shade).collect();
        shades.sort_unstable();
        assert_eq!(shades, [2, 40]);
        let texture = whole(&frame).iter().find(|(_, shade)| *shade == 40).unwrap().0;

        // A picture of another size is another texture, and the one before is let go.
        ui.set_face(2, face(50, 16));
        assert!(ui.changed());
        recorded(&mut ui, &r, &mut frame, 2);
        assert_eq!(whole(&frame).len(), 1);
        assert!(!shows(&frame, texture));

        // Painted, the bar has the last picture too.
        ui.set_face(2, face(255, 16));
        ui.set_gpu(false);
        assert!(ui.changed());
        let pixels = drawn(&mut ui, &r);
        assert!(count(&pixels, tile(&ui, 2), Rgba(255, 255, 255, 255)) > 1000);
    }

    #[test]
    fn a_recorded_bar_uploads_its_text_once() {
        let (mut ui, r, mut frame) = (RoomUi::new(), players(1), UiFrame::default());
        ui.set_gpu(true);
        recorded(&mut ui, &r, &mut frame, 1);
        assert!(!frame.uploads.is_empty());
        for speaks in [true, false] {
            ui.set_speaking(2, speaks);
            assert!(ui.changed());
            recorded(&mut ui, &r, &mut frame, 1);
            assert!(!frame.commands.is_empty() && frame.uploads.is_empty());
        }
    }

    #[test]
    fn the_bar_keeps_to_a_fifth_of_a_window() {
        for (w, h) in [(1280.0, 720.0), (1280.0, 832.0), (1920.0, 1080.0), (2560.0, 1440.0)] {
            let (grows, small) = sized((w, h));
            let bar = Metrics::of(h, grows, 1.0, small).bar;
            assert!((0.17..0.225).contains(&(bar / h)), "{w}x{h}: {bar}");
        }
        assert_eq!(sized((390.0, 844.0)), (1.0, true), "a phone's");
    }

    #[test]
    fn the_handle_is_easy_to_hit_and_covers_nothing() {
        for (w, h, scale) in [(1920u32, 1080u32, 1.0f32), (1100, 640, 1.0), (1170, 2532, 3.0)] {
            for shown in [true, false] {
                let mut ui = RoomUi::new();
                ui.set_scale(scale);
                if !shown {
                    ui.shown = false;
                }
                let mut pixels = vec![0u8; (w * h * 4) as usize];
                let theme = crate::theme::ThemeSpec::default().resolve(Some(true), None);
                ui.draw(&mut Canvas::new(&mut pixels, (w, h)), &theme, &room(1));
                let (handle, _) =
                    ui.hits.iter().find(|(_, hit)| *hit == Hit::Handle).copied().unwrap();
                assert!(handle.w >= 180.0 * scale && handle.h >= 20.0 * scale);
                for (r, hit) in &ui.hits {
                    let apart = r.y + r.h <= handle.y + 0.5
                        || r.x + r.w <= handle.x
                        || r.x >= handle.x + handle.w;
                    assert!(apart || matches!(hit, Hit::Handle | Hit::Bar), "{hit:?}: {r:?}");
                }
                // Its pill is off the window's edge.
                let edge = (h - 5) * w * 4 + (w / 2) * 4 + 3;
                let bar = pixels[edge as usize - w as usize / 4 * 4];
                assert_eq!(pixels[edge as usize], bar);
            }
        }
    }

    #[test]
    fn a_controller_reaches_everything() {
        let mut ui = RoomUi::new();
        let r = players(1);
        drawn(&mut ui, &r);
        let mut seen = Vec::new();
        for _ in 0..60 {
            ui.press(Button::Right, &r);
            drawn(&mut ui, &r);
            seen.extend(ui.focus);
        }
        let wants = [
            Hit::Games,
            Hit::People,
            Hit::Menu,
            Hit::Slider,
            Hit::Mute,
            Hit::Reload,
            Hit::Fullscreen,
            Hit::Pad(2),
            Hit::Pad(0),
            Hit::MicToggle,
            Hit::CamToggle,
            Hit::MediaSettings,
            Hit::Star(1),
            Hit::Star(2),
            Hit::MuteVoice(2),
            Hit::HideCam(2),
            Hit::InviteFront,
            Hit::Chat,
            Hit::Handle,
        ];
        for want in wants {
            assert!(seen.contains(&want), "{want:?} in {seen:?}");
        }

        // South picks a controller up, the arrows take it to someone, and South gives it.
        ui.focus = Some(Hit::Pad(2));
        assert_eq!(ui.press(Button::South, &r), []);
        let mut does = Vec::new();
        for _ in 0..4 {
            drawn(&mut ui, &r);
            ui.press(Button::Right, &r);
            if ui.drops[ui.carry.expect("held").1].1 == DropTo::Member(3) {
                does = ui.press(Button::South, &r);
                break;
            }
        }
        assert_eq!(does, [UiDoes::Room(ToRoom::Seat { member: 3, seat: Some(2) })]);

        // On the slider, up and down are the volume.
        ui.set_volume(0.5, false);
        ui.focus = Some(Hit::Slider);
        assert_eq!(ui.press(Button::Up, &r), [UiDoes::Volume(0.5 + VOLUME_STEP)]);
    }

    #[test]
    fn a_room_that_is_over_is_left_by_its_button() {
        let mut ui = RoomUi::new();
        let r = room(1);
        let before = drawn(&mut ui, &r);
        ui.set_lost(true);
        assert_ne!(drawn(&mut ui, &r), before, "a lost connection is said");
        ui.set_lost(false);
        ui.hear(&FromRoom::Ended { reason: "over".into() }, 1);
        drawn(&mut ui, &r);
        let at = centre(&ui, Hit::Leave);
        click(&mut ui, &r, at);
        assert!(ui.leaves());
        assert!(!ui.leaves());
    }

    #[test]
    fn an_upright_phone_shows_ones_own_tile_until_the_strip_is_scrolled() {
        let (w, h) = (448u32, 899u32);
        let mut ui = RoomUi::new();
        let r = players(1);
        let draw = |ui: &mut RoomUi| {
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            let mut canvas = Canvas::new(&mut pixels, (w, h));
            let theme = crate::theme::ThemeSpec::default().resolve(Some(true), None);
            ui.draw(&mut canvas, &theme, &r);
        };
        draw(&mut ui);
        let (tile, _) = *ui.hits.iter().find(|(_, hit)| *hit == Hit::Star(1)).expect("own tile");
        assert!(ui.strip_scroll > 0.0);
        assert!(tile.x >= ui.strip.x && tile.x + tile.w <= ui.strip.x + ui.strip.w + 1.0);
        let from = (ui.strip.x + 30.0, tile.y + 2.0);
        ui.pointer(from, Pointer::Down, &r);
        ui.pointer((from.0 + 400.0, from.1), Pointer::Move, &r);
        ui.pointer((from.0 + 400.0, from.1), Pointer::Up, &r);
        draw(&mut ui);
        assert_eq!(ui.strip_scroll, 0.0);
    }

    #[test]
    fn a_finger_scrolls_the_tiles_and_chooses_nothing() {
        let mut ui = RoomUi::new();
        let mut r = players(1);
        for id in 4..12 {
            r.state.members.push(Member { id, name: "x".into(), ..r.state.members[2].clone() });
        }
        drawn(&mut ui, &r);
        assert!(ui.strip_max > 0.0);
        let from = centre(&ui, Hit::Star(2));
        ui.pointer(from, Pointer::Down, &r);
        ui.pointer((from.0 - 150.0, from.1), Pointer::Move, &r);
        assert_eq!(ui.pointer((from.0 - 150.0, from.1), Pointer::Up, &r).1, []);
        assert!((ui.strip_scroll - 150.0).abs() < 1.0);
    }

    #[test]
    fn a_long_list_of_people_scrolls() {
        let mut ui = RoomUi::new();
        let mut r = room(1);
        for id in 4..20 {
            r.state.members.push(Member { id, name: "x".into(), ..r.state.members[2].clone() });
        }
        ui.people = true;
        drawn(&mut ui, &r);
        assert!(ui.people_max > 0.0);
        let at = (100.0, ui.people_at.y + 200.0);
        ui.pointer(at, Pointer::Down, &r);
        ui.pointer((at.0, at.1 - 90.0), Pointer::Move, &r);
        ui.pointer((at.0, at.1 - 90.0), Pointer::Up, &r);
        assert!((ui.people_scroll - 90.0).abs() < 1.0);
        ui.wheel(at, -1.0);
        assert!((ui.people_scroll - 90.0 + 40.0 * ui.scale).abs() < 1.0);
        ui.focus = Some(Hit::People);
        ui.press(Button::Down, &r);
        assert!(ui.people && ui.people_scroll > 100.0);
    }

    #[test]
    fn a_camera_under_the_bar_is_dimmed_and_not_covered() {
        let mut ui = RoomUi::new();
        let mut r = room(1);
        r.state.members[0].camera = true;
        ui.set_local_media(true, true);
        ui.set_live(1, true);
        let open = drawn(&mut ui, &r);
        let own = ui.live_tiles()[0].rect;
        let side = (own.x + 14.0, own.y + own.h * 0.55);
        assert_eq!(alpha(&open, side), 0);
        ui.pointer((own.x + own.w / 2.0, own.y + own.h * 0.6), Pointer::Move, &r);
        let dim = alpha(&drawn(&mut ui, &r), side);
        assert!((80..230).contains(&dim), "{dim}");
        assert_eq!(ui.live_tiles().len(), 1, "it goes on under the buttons");
    }

    /// Where the ink is that differs from the ground in a round or square button: its bounds'
    /// centre, from the button's own.
    fn off_centre(pixels: &[u8], r: Rect) -> (f32, f32) {
        let inner = r.inset(r.w * 0.17);
        let px = |x: usize, y: usize| &pixels[(y * 1280 + x) * 4..][..3];
        let ground = px(inner.x as usize + 1, (r.y + r.h / 2.0) as usize).to_vec();
        let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, 0f32, f32::MAX, 0f32);
        for y in inner.y.ceil() as usize..(inner.y + inner.h) as usize {
            for x in inner.x.ceil() as usize..(inner.x + inner.w) as usize {
                let off: u32 =
                    px(x, y).iter().zip(&ground).map(|(a, b)| a.abs_diff(*b) as u32).sum();
                if off > 150 {
                    (x0, x1) = (x0.min(x as f32), x1.max(x as f32 + 1.0));
                    (y0, y1) = (y0.min(y as f32), y1.max(y as f32 + 1.0));
                }
            }
        }
        assert!(x1 > x0, "nothing is drawn in {r:?}");
        ((x0 + x1) / 2.0 - r.x - r.w / 2.0, (y0 + y1) / 2.0 - r.y - r.h / 2.0)
    }

    /// The icon of every button that is nothing but an icon is in its middle, in every style and
    /// in each of its states.
    #[test]
    fn the_icons_are_in_the_middle_of_their_buttons() {
        use crate::theme::{ThemeSpec, UiStyle};
        for style in [UiStyle::Deck, UiStyle::Kart, UiStyle::Folio, UiStyle::Forge01] {
            let theme = ThemeSpec { style, ..ThemeSpec::default() }.resolve(Some(true), None);
            for state in [false, true] {
                let mut ui = RoomUi::new();
                let r = room(1);
                ui.set_volume(1.0, state);
                ui.set_fullscreen(state);
                ui.set_local_media(state, state);
                if state {
                    ui.muted_voices.insert(2);
                    ui.hidden_cams.insert(2);
                }
                let draw = |ui: &mut RoomUi| {
                    let mut pixels = vec![0u8; 1280 * 720 * 4];
                    ui.draw(&mut Canvas::new(&mut pixels, (1280, 720)), &theme, &r);
                    pixels
                };
                draw(&mut ui);
                // Over the tile, and none of its buttons.
                let own = tile(&ui, 1);
                ui.pointer((own.x + own.w - 8.0, own.y + own.h * 0.45), Pointer::Move, &r);
                let pixels = draw(&mut ui);
                let icons = [
                    Hit::Mute,
                    Hit::Reload,
                    Hit::Fullscreen,
                    Hit::MicToggle,
                    Hit::CamToggle,
                    Hit::MediaSettings,
                    Hit::Star(2),
                    Hit::MuteVoice(2),
                    Hit::HideCam(2),
                    Hit::InviteFront,
                ];
                for hit in icons {
                    let rect = ui.hits.iter().find(|(_, h)| *h == hit).expect("drawn").0;
                    let (dx, dy) = off_centre(&pixels, rect);
                    assert!(
                        dx.abs() <= 1.0 && dy.abs() <= 1.0,
                        "{style:?} {hit:?} ({state}) is off by {dx}, {dy}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_button_shows_whether_the_window_has_the_screen() {
        let mut ui = RoomUi::new();
        let r = room(2);
        let small = drawn(&mut ui, &r);
        let button = ui.hits.iter().find(|(_, h)| *h == Hit::Fullscreen).unwrap().0;
        let at = (button.x + button.w / 2.0, button.y + button.h / 2.0);
        assert_eq!(click(&mut ui, &r, at), [UiDoes::Fullscreen]);
        ui.pointer = None;
        drawn(&mut ui, &r);
        ui.set_fullscreen(true);
        assert!(ui.changed());
        let full = drawn(&mut ui, &r);
        let of = |pixels: &[u8]| -> Vec<u8> {
            (button.y as usize..(button.y + button.h) as usize)
                .flat_map(|y| {
                    let from = (y * 1280 + button.x as usize) * 4;
                    pixels[from..from + button.w as usize * 4].to_vec()
                })
                .collect()
        };
        assert_ne!(of(&small), of(&full));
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
    use crate::theme::UiStyle;
    use forge_stream::room::{Game, Links, RoomState};

    fn camera(tint: [u8; 3]) -> Image {
        let (w, h) = (320u32, 240u32);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for i in 0..w * h {
            let (x, y) = ((i % w) as f32 / w as f32 - 0.5, (i / w) as f32 / h as f32 - 0.5);
            // A face of a sort: a lit oval on a wall.
            let oval = (x * x * 9.0 + y * y * 5.0 < 0.55) as u8;
            let shade = |c: u8| (f32::from(c) * (0.55 + 0.45 * f32::from(oval)) - y * 40.0) as u8;
            rgba.extend([shade(tint[0]), shade(tint[1]), shade(tint[2]), 255]);
        }
        Image::new(rgba, (w, h))
    }

    /// Writes pictures of the room to look at, in every style: `ROOM_UI_PICTURES=folder`, and
    /// `ROOM_UI_STYLE` for one style. A scene is `style-light-size-members-what.png`.
    #[test]
    #[ignore = "writes pictures to look at: ROOM_UI_PICTURES=folder"]
    fn draws_the_room() {
        let Ok(folder) = std::env::var("ROOM_UI_PICTURES") else { return };
        let only = std::env::var("ROOM_UI_STYLE").ok().and_then(|v| UiStyle::parse(&v));
        let names = ["Ryan", "Sam", "Alexandria the Great", "Jo", "Maximilian"];
        let room_of = |n: u32, you: u32| RoomView {
            state: RoomState {
                id: "r".into(),
                game: Game {
                    id: "g1".into(),
                    title: "Lunch Break".into(),
                    system: "nes".into(),
                    generation: 1,
                },
                seats: [Some(1), (n > 1).then_some(2), None, None],
                members: (1..=n)
                    .map(|id| Member {
                        id,
                        name: names[id as usize - 1].into(),
                        role: if id == 1 { Role::Host } else { Role::Player },
                        client: "web".into(),
                        plays: (id == 5).then(|| vec!["H.264".into(), "VP9".into()]),
                        stuck: (id == 2).then(|| "H.265 full color".into()),
                        camera: id == 2 || id == 3,
                        mic: true,
                        transport: None,
                    })
                    .collect(),
                changing: None,
                listed: true,
                theme: None,
                encoder: Some("H.265".into()),
                speaker: (n > 2).then_some(3),
                webtransport: false,
            },
            you,
            links: (you == 1).then(|| Links { play: "P".into(), watch: "W".into() }),
            chat: Vec::new(),
            games: (1..=14).map(|i| (format!("g{i}"), format!("Game number {i}"))).collect(),
        };
        let line = |id, from, name: &str, text: &str, reply_to| Line {
            id,
            at: 1_766_300_000_000 + id * 60_000,
            from,
            name: name.into(),
            text: text.into(),
            reply_to,
        };
        let sizes = [
            ("1080p", (1920u32, 1080u32), 1.0f32),
            ("small", (1100, 640), 1.0),
            ("hidpi", (2560, 1440), 2.0),
            ("laptop", (2560, 1664), 2.0),
            ("phone", (1170, 2532), 3.0),
            ("landscape", (1688, 780), 2.0),
        ];
        let cameras = [camera([200, 150, 120]), camera([90, 140, 200])].map(Arc::new);
        for style in [UiStyle::Deck, UiStyle::Kart, UiStyle::Folio, UiStyle::Forge01] {
            if only.is_some_and(|only| only != style) {
                continue;
            }
            for (dark, (size, (w, h), scale), n) in [true, false]
                .into_iter()
                .flat_map(|dark| sizes.into_iter().map(move |size| (dark, size)))
                .flat_map(|(dark, size)| [1u32, 2, 5].map(|n| (dark, size, n)))
            {
                if !dark && (size != "1080p" || n != 5) {
                    continue;
                }
                let spec = crate::theme::ThemeSpec { style, ..crate::theme::ThemeSpec::default() };
                let theme = spec.resolve(Some(dark), None);
                let room = room_of(n, 1);
                let shoot = |ui: &mut RoomUi, room: &RoomView, what: &str| {
                    let mut bar = vec![0u8; (w * h * 4) as usize];
                    ui.set_scale(scale);
                    ui.draw(&mut Canvas::new(&mut bar, (w, h)), &theme, room);
                    // The page: the game, the cameras that it plays, and the bar over them.
                    let mut page = vec![0u8; (w * h * 4) as usize];
                    for (i, px) in page.chunks_mut(4).enumerate() {
                        let y = (i as u32) / w;
                        px.copy_from_slice(&[30, (40 + y / 12) as u8, 80, 255]);
                    }
                    let mut under = Canvas::new(&mut page, (w, h));
                    for tile in ui.live_tiles() {
                        under.image_cover(tile.rect, &cameras[1], 1.0);
                    }
                    for (to, from) in page.chunks_mut(4).zip(bar.chunks(4)) {
                        let a = u32::from(from[3]);
                        for c in 0..3 {
                            to[c] = ((u32::from(from[c]) * a + u32::from(to[c]) * (255 - a)) / 255)
                                as u8;
                        }
                    }
                    let light = if dark { "dark" } else { "light" };
                    let name = format!("{folder}/{}-{light}-{size}-{n}-{what}.png", style.key());
                    let file = std::io::BufWriter::new(std::fs::File::create(name).unwrap());
                    let mut png = png::Encoder::new(file, w, h);
                    png.set_color(png::ColorType::Rgba);
                    png.write_header().unwrap().write_image_data(&page).unwrap();
                };
                let mut ui = RoomUi::new();
                ui.set_face(2, Some(Arc::clone(&cameras[0])));
                ui.set_live(3, true);
                ui.set_local_media(false, true);
                ui.hear(&FromRoom::Notice { text: "Sam has joined the room.".into() }, 1);
                ui.hear(
                    &FromRoom::Chat(line(
                        1,
                        2,
                        "Sam",
                        "Ready when you are, this one is a long line to see how it wraps",
                        None,
                    )),
                    1,
                );
                ui.hear(&FromRoom::Chat(line(2, 1, "Ryan", "Go!", Some(1))), 1);
                shoot(&mut ui, &room, "bar");
                if n == 1 && size != "1080p" {
                    continue;
                }
                ui.peeks.clear();
                let point = |ui: &mut RoomUi, want: &str| {
                    let (r, _) = ui.targets().into_iter().find(|(_, name)| name == want).unwrap();
                    let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                    ui.pointer(at, Pointer::Move, &room);
                    ui.pointer(at, Pointer::Move, &room);
                };
                ui.set_speaking(2, true);
                ui.local_cam = true;
                point(&mut ui, "MicToggle");
                shoot(&mut ui, &room, "own");
                if n == 5 {
                    ui.set_speaking(3, true);
                    ui.muted_voices.insert(4);
                    ui.hidden_cams.insert(4);
                    ui.strip_scroll = ui.strip_max;
                    ui.pointer = None;
                    shoot(&mut ui, &room, "talk");
                    ui.invite = true;
                    ui.invite_since = Some(Instant::now() - FLIP);
                    shoot(&mut ui, &room_of(n, 1), "invite");
                    ui.invite = false;
                    ui.strip_scroll = 0.0;
                    ui.people = true;
                    let knock = Knock {
                        id: "k".into(),
                        name: "Alex".into(),
                        wants: Role::Player,
                        since: 0,
                    };
                    ui.knocks = vec![knock];
                    shoot(&mut ui, &room, "people");
                    ui.people = false;
                    ui.knocks.clear();
                    ui.games = true;
                    shoot(&mut ui, &room, "games");
                    ui.games = false;
                    ui.chat_open = true;
                    ui.input = Some(Input::Chat);
                    ui.typed = "gg".into();
                    ui.reply_to = Some((1, "Sam".into()));
                    shoot(&mut ui, &room, "chat");
                    ui.chat_open = false;
                    ui.input = None;
                    let device = |id: &str, name: &str| Device { id: id.into(), name: name.into() };
                    ui.settings = true;
                    ui.set_devices(
                        vec![device("a", "Built-in Audio Analog Stereo"), device("b", "")],
                        "a",
                        Vec::new(),
                        "",
                    );
                    shoot(&mut ui, &room, "settings");
                    ui.settings = false;
                    ui.shown = false;
                    shoot(&mut ui, &room, "hidden");
                    ui.shown = true;
                    shoot(&mut ui, &room_of(n, 4), "guest");
                    ui.ask_name("User-1");
                    shoot(&mut ui, &room_of(n, 4), "name");
                }
            }
        }
    }
}
