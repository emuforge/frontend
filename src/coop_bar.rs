//! **The co-op bar**: the bar over a game that several play, in the theme the person chose, the
//! same in the app and the page. It is how a room is run while the game goes on: the control deck
//! (the seats, and who drives which) and the social window (who is there, the chat, the links that
//! let more people in, the next game).
//!
//! Folded, it is a pill at the top of the screen: the seats' colours, the game, and what was said.
//! Opened (a click on it, or [`CoopBar::toggle`] from a key or a button), it is a bar across the
//! top with a chip for each seat and its buttons, and a panel under it for the links, the chat or
//! the games. What happens in the room shows a moment under the pill, open or not.
//!
//! The bar draws itself into a [`Canvas`] of the window's size and hears points, keys, text and
//! buttons; it says nothing to the room itself. What is chosen comes out as [`BarDoes`], which the
//! app or the page carries out: the room's messages on its socket, a link on the clipboard.

use forge_app::clock::Instant;
use forge_app::shell::Button;
use forge_stream::game::PLAYERS;
use forge_stream::room::{FromRoom, Role, ToRoom};

use crate::draw::{Canvas, Face, Rect, Rgba, Text};
use crate::icons::ui;
use crate::room_menu::{PHRASES, RoomView};
use crate::theme::Theme;

/// How long something said shows under the pill.
const SAID_FOR: std::time::Duration = std::time::Duration::from_secs(6);
/// How many such lines show at once.
const SAID_AT_ONCE: usize = 3;
/// How many games the games panel shows at once.
const GAMES_SHOWN: usize = 10;

/// What the bar asks of the app or the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BarDoes {
    /// A message for the room's socket.
    Room(ToRoom),
    /// Text for the clipboard.
    Copy(String),
    /// This person leaves the room (and the game).
    Leave,
}

/// A panel under the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    /// The two links, with their codes.
    Invite,
    /// The people and the chat.
    Social,
    /// The next game, for the host.
    Games,
    /// Who sits in a seat, for the host.
    Seat(usize),
}

/// What a place of the bar does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Pill,
    Fold,
    Seat(usize),
    Open(Panel),
    Copy(bool),
    Say(usize),
    Type,
    Send,
    Game(usize),
    GamesUp,
    GamesDown,
    Put(usize, Option<u32>),
    Leave,
    /// A panel's own place: it is the bar's, and does nothing.
    Inside,
}

/// **The co-op bar** ([module docs](self)).
#[derive(Default)]
pub struct CoopBar {
    open: bool,
    panel: Option<Panel>,
    typing: Option<String>,
    said: Vec<(String, Instant)>,
    unread: usize,
    games_from: usize,
    hits: Vec<(Rect, Hit)>,
    focus: Option<usize>,
    /// Whether keys or a controller move the focus, which is then shown.
    keyed: bool,
    text: Option<Text>,
    changed: bool,
}

impl CoopBar {
    /// A folded bar.
    #[must_use]
    pub fn new() -> Self {
        Self { changed: true, ..Self::default() }
    }

    /// Whether it is opened, and takes the keys and the buttons.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Whether it takes typed text now: the chat's line is being written.
    #[must_use]
    pub fn typing(&self) -> bool {
        self.open && self.typing.is_some()
    }

    /// Opens or folds it.
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if !self.open {
            self.panel = None;
            self.typing = None;
        } else if self.panel == Some(Panel::Social) {
            self.unread = 0;
        }
        self.focus = self.open.then_some(0);
        self.changed = true;
    }

    /// Whether it has to be drawn again: it changed, or a line it shows has gone.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.changed || self.said.first().is_some_and(|(_, at)| at.elapsed() >= SAID_FOR)
    }

    /// When it changes by itself next: a line it shows goes.
    #[must_use]
    pub fn next(&self) -> Option<Instant> {
        self.said.iter().map(|(_, at)| *at + SAID_FOR).min()
    }

    /// What the room said: it shows a moment.
    pub fn hear(&mut self, said: &FromRoom, words: Option<String>) {
        if matches!(said, FromRoom::Chat(_)) && self.panel != Some(Panel::Social) {
            self.unread += 1;
        }
        if let Some(words) = words {
            self.said.push((words, Instant::now()));
            if self.said.len() > SAID_AT_ONCE {
                self.said.remove(0);
            }
        }
        self.changed = true;
    }

    /// What can be chosen on it as it was drawn last: each place, and what it is, for checks and
    /// for an inspector.
    #[must_use]
    pub fn targets(&self) -> Vec<(Rect, String)> {
        self.hits
            .iter()
            .filter(|(_, hit)| *hit != Hit::Inside)
            .map(|(rect, hit)| (*rect, format!("{hit:?}")))
            .collect()
    }

    /// Shows words a moment under the bar, as what the room says shows.
    pub fn say(&mut self, words: impl Into<String>) {
        self.said.push((words.into(), Instant::now()));
        if self.said.len() > SAID_AT_ONCE {
            self.said.remove(0);
        }
        self.changed = true;
    }

    /// It was drawn as nothing, as it does not show.
    pub fn drawn_empty(&mut self) {
        self.changed = false;
    }

    /// The room changed: it is drawn again.
    pub fn room_changed(&mut self) {
        self.changed = true;
    }

    /// A point of the window was chosen. `None` when it is not on the bar, and the game has it.
    pub fn point(&mut self, (x, y): (f32, f32), room: &RoomView) -> Option<Vec<BarDoes>> {
        self.keyed = false;
        let hit = self.hits.iter().rev().find(|(rect, _)| rect.contains((x, y))).map(|&(_, hit)| hit);
        let Some(hit) = hit else {
            if self.panel.is_some() {
                self.panel = None;
                self.typing = None;
                self.changed = true;
                return Some(Vec::new());
            }
            return None;
        };
        Some(self.act(hit, room))
    }

    /// Text typed on a keyboard, while it takes text: Enter sends the line, Escape lets it go.
    pub fn text(&mut self, typed: &str) -> Vec<BarDoes> {
        let Some(line) = self.typing.as_mut() else { return Vec::new() };
        let mut out = Vec::new();
        for c in typed.chars() {
            match c {
                '\r' | '\n' => {
                    let text = std::mem::take(line);
                    if !text.trim().is_empty() {
                        out.push(BarDoes::Room(ToRoom::Chat { text }));
                    }
                }
                '\u{8}' => {
                    line.pop();
                }
                '\u{1b}' => {
                    self.typing = None;
                    break;
                }
                c if !c.is_control() && line.len() < forge_stream::room::MAX_LINE => line.push(c),
                _ => {}
            }
        }
        self.changed = true;
        out
    }

    /// A button of a controller or the keyboard's, while it is open.
    pub fn press(&mut self, button: Button, room: &RoomView) -> Vec<BarDoes> {
        let count = self.hits.len();
        if count == 0 {
            return Vec::new();
        }
        let first = self.hits.iter().position(|(_, h)| *h != Hit::Inside).unwrap_or(0);
        let at = self.focus.unwrap_or(first).clamp(first, count - 1);
        self.keyed = true;
        self.changed = true;
        match button {
            Button::Left | Button::Up | Button::L1 => {
                self.focus = Some(if at <= first { count - 1 } else { at - 1 });
            }
            Button::Right | Button::Down | Button::R1 => {
                self.focus = Some(if at + 1 >= count { first } else { at + 1 });
            }
            Button::South | Button::Start => {
                let hit = self.hits[at].1;
                return self.act(hit, room);
            }
            Button::East | Button::Select => {
                if self.panel.take().is_none() {
                    self.toggle();
                }
                self.typing = None;
                self.focus = Some(0);
            }
            _ => {}
        }
        Vec::new()
    }

    fn act(&mut self, hit: Hit, room: &RoomView) -> Vec<BarDoes> {
        self.changed = true;
        let host = room.hosting();
        match hit {
            Hit::Pill => {
                self.toggle();
                Vec::new()
            }
            Hit::Fold => {
                self.open = true;
                self.toggle();
                Vec::new()
            }
            Hit::Open(panel) => {
                self.panel = if self.panel == Some(panel) { None } else { Some(panel) };
                self.typing = None;
                if self.panel == Some(Panel::Social) {
                    self.unread = 0;
                }
                Vec::new()
            }
            Hit::Seat(seat) if host => {
                self.panel = Some(Panel::Seat(seat));
                Vec::new()
            }
            Hit::Seat(seat) => {
                let mut asks = Vec::new();
                if let Some(said) = room.act(crate::room_menu::RoomDoes::Seat(seat), &mut asks) {
                    self.said.push((said, Instant::now()));
                }
                asks.into_iter().map(BarDoes::Room).collect()
            }
            Hit::Put(seat, member) => {
                self.panel = None;
                let ask = match (member, room.state.seats[seat]) {
                    (Some(member), _) => ToRoom::Seat { member, seat: Some(seat) },
                    (None, Some(held)) => ToRoom::Seat { member: held, seat: None },
                    (None, None) => return Vec::new(),
                };
                vec![BarDoes::Room(ask)]
            }
            Hit::Copy(play) => room.link(play).map(|l| vec![BarDoes::Copy(l.to_owned())]).unwrap_or_default(),
            Hit::Say(at) => PHRASES
                .get(at)
                .map(|t| vec![BarDoes::Room(ToRoom::Chat { text: (*t).to_owned() })])
                .unwrap_or_default(),
            Hit::Type => {
                self.typing = Some(self.typing.take().unwrap_or_default());
                Vec::new()
            }
            Hit::Send => {
                let text = self.typing.as_mut().map(std::mem::take).unwrap_or_default();
                if text.trim().is_empty() {
                    return Vec::new();
                }
                vec![BarDoes::Room(ToRoom::Chat { text })]
            }
            Hit::GamesUp => {
                self.games_from = self.games_from.saturating_sub(GAMES_SHOWN);
                Vec::new()
            }
            Hit::GamesDown => {
                if self.games_from + GAMES_SHOWN < room.games.len() {
                    self.games_from += GAMES_SHOWN;
                }
                Vec::new()
            }
            Hit::Game(at) => {
                self.panel = None;
                self.open = false;
                room.games
                    .get(at)
                    .map(|(id, _)| vec![BarDoes::Room(ToRoom::ChangeGame { game_id: id.clone() })])
                    .unwrap_or_default()
            }
            Hit::Leave if host => vec![BarDoes::Room(ToRoom::End), BarDoes::Leave],
            Hit::Leave => vec![BarDoes::Leave],
            Hit::Inside => Vec::new(),
        }
    }

    /// Draws it over the game, in `theme`, into a canvas of the window's size that starts
    /// transparent.
    pub fn draw(&mut self, canvas: &mut Canvas<'_>, theme: &Theme, room: &RoomView) {
        let now = Instant::now();
        self.said.retain(|(_, at)| now.duration_since(*at) < SAID_FOR);
        self.changed = false;
        self.hits.clear();
        let mut text = self.text.take().unwrap_or_default();
        let (w, h) = canvas.size();
        let u = theme.unit((w, h)).max(0.75);
        let c = &theme.colours;
        let mut y = if self.open {
            let below = self.draw_bar(canvas, &mut text, theme, room, u);
            if let Some(panel) = self.panel {
                self.draw_panel(canvas, &mut text, theme, room, panel, u, below);
            }
            below
        } else {
            self.draw_pill(canvas, &mut text, theme, room, u) + 6.0 * u
        };
        for (said, _) in &self.said {
            let tw = text.width(said, 13.0 * u, Face::Regular).min(w * 0.5) + 32.0 * u;
            // Under the bar on the left, where an open panel on the right leaves room.
            let left = if self.open { 16.0 * u } else { (w - tw) / 2.0 };
            let r = Rect::new(left, y, tw, 28.0 * u);
            canvas.rounded(r, 14.0 * u, c.panel.alpha(225));
            let fitted = text.fit(said, 13.0 * u, Face::Regular, tw - 20.0 * u);
            text.draw(canvas, (r.x + 12.0 * u, r.y + 19.0 * u), &fitted, 13.0 * u, Face::Regular, c.text);
            y += 32.0 * u;
        }
        if let Some(at) = self.focus.filter(|_| self.open && self.keyed)
            && let Some(&(rect, _)) = self.hits.get(at)
        {
            canvas.outline(rect, 8.0 * u, 2.0 * u, c.accent);
        }
        self.text = Some(text);
    }

    fn seat_dots(&self, canvas: &mut Canvas<'_>, theme: &Theme, room: &RoomView, (x, cy): (f32, f32), u: f32) -> f32 {
        let mut x = x;
        for seat in 0..PLAYERS {
            let colour = theme.colours.player(seat);
            if room.state.seats[seat].is_some() {
                canvas.circle((x + 5.0 * u, cy), 5.0 * u, colour);
            } else {
                canvas.ring((x + 5.0 * u, cy), 5.0 * u, 1.5 * u, colour.alpha(170));
            }
            x += 14.0 * u;
        }
        x
    }

    fn draw_pill(&mut self, canvas: &mut Canvas<'_>, text: &mut Text, theme: &Theme, room: &RoomView, u: f32) -> f32 {
        let c = &theme.colours;
        let (w, _) = canvas.size();
        let title = &room.state.game.title;
        let talk = if self.unread > 0 { format!("{}", self.unread) } else { String::new() };
        let tw = text.width(title, 13.0 * u, Face::Bold).min(260.0 * u);
        let pw = 14.0 * u * PLAYERS as f32 + tw + 92.0 * u;
        let r = Rect::new((w - pw) / 2.0, 8.0 * u, pw, 30.0 * u);
        canvas.rounded(r, 15.0 * u, c.panel.alpha(215));
        canvas.outline(r, 15.0 * u, 1.0 * u, c.high.alpha(140));
        let x = self.seat_dots(canvas, theme, room, (r.x + 12.0 * u, r.y + r.h / 2.0), u) + 6.0 * u;
        let fitted = text.fit(title, 13.0 * u, Face::Bold, tw);
        let after = text.draw(canvas, (x, r.y + 20.0 * u), &fitted, 13.0 * u, Face::Bold, c.text);
        let ix = x + after + 10.0 * u;
        text.draw(canvas, (ix, r.y + 20.0 * u), ui::LIST, 14.0 * u, Face::Icons, if talk.is_empty() { c.dim } else { c.accent });
        if !talk.is_empty() {
            text.draw(canvas, (ix + 18.0 * u, r.y + 20.0 * u), &talk, 12.0 * u, Face::Bold, c.accent);
        }
        text.draw(canvas, (r.x + r.w - 22.0 * u, r.y + 20.0 * u), ui::CARET_RIGHT, 13.0 * u, Face::Icons, c.dim);
        self.hits.push((r, Hit::Pill));
        r.y + r.h
    }

    fn button(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        (x, y, h): (f32, f32, f32),
        (icon, label): (&str, &str),
        on: bool,
        hit: Hit,
        u: f32,
    ) -> f32 {
        let c = &theme.colours;
        let lw = text.width(label, 12.5 * u, Face::Bold);
        let r = Rect::new(x, y, lw + 40.0 * u, h);
        canvas.rounded(r, 8.0 * u, if on { c.accent } else { c.raised });
        let ink = if on { c.on_accent } else { c.text };
        text.draw(canvas, (r.x + 10.0 * u, r.y + h / 2.0 + 5.0 * u), icon, 14.0 * u, Face::Icons, ink);
        text.draw(canvas, (r.x + 30.0 * u, r.y + h / 2.0 + 4.5 * u), label, 12.5 * u, Face::Bold, ink);
        self.hits.push((r, hit));
        r.w
    }

    fn draw_bar(&mut self, canvas: &mut Canvas<'_>, text: &mut Text, theme: &Theme, room: &RoomView, u: f32) -> f32 {
        let c = &theme.colours;
        let (w, _) = canvas.size();
        let bar = Rect::new(8.0 * u, 8.0 * u, w - 16.0 * u, 60.0 * u);
        canvas.shadow(bar, 14.0 * u, 10.0 * u, 3.0 * u, Rgba(0, 0, 0, 90));
        canvas.rounded(bar, 14.0 * u, c.panel.alpha(235));
        canvas.outline(bar, 14.0 * u, 1.0 * u, c.high.alpha(150));
        let fold = Rect::new(bar.x + 8.0 * u, bar.y + 12.0 * u, 36.0 * u, 36.0 * u);
        canvas.rounded(fold, 8.0 * u, c.raised);
        text.draw_centred(canvas, (fold.x + fold.w / 2.0, fold.y + 23.0 * u), ui::CLOSE, 14.0 * u, Face::Icons, c.dim);
        self.hits.push((fold, Hit::Fold));
        let tx = fold.x + fold.w + 10.0 * u;
        let title_w = (w * 0.16).clamp(100.0 * u, 220.0 * u);
        let title = text.fit(&room.state.game.title, 14.0 * u, Face::Bold, title_w).into_owned();
        text.draw(canvas, (tx, bar.y + 27.0 * u), &title, 14.0 * u, Face::Bold, c.text);
        let watching = room.viewers().len();
        let sub = match (&room.state.changing, watching) {
            (Some(_), _) => "Starting the next game...".to_owned(),
            (None, 0) => format!("{} in the room", room.state.members.len()),
            (None, n) => format!("{} in the room \u{b7} {n} watching", room.state.members.len()),
        };
        text.draw(canvas, (tx, bar.y + 45.0 * u), &sub, 11.5 * u, Face::Regular, c.dim);
        let mut x = tx + title_w + 12.0 * u;
        let chip_w = ((w - x - 360.0 * u) / PLAYERS as f32).clamp(96.0 * u, 170.0 * u);
        for (seat, who, _) in room.seat_rows() {
            let r = Rect::new(x, bar.y + 10.0 * u, chip_w - 8.0 * u, 40.0 * u);
            let colour = theme.colours.player(seat);
            let mine = room.state.seats[seat] == Some(room.you);
            canvas.rounded(r, 9.0 * u, if mine { colour.alpha(70) } else { c.raised });
            canvas.rounded(Rect::new(r.x, r.y, 6.0 * u, r.h), 3.0 * u, colour);
            let held = room.state.seats[seat].is_some();
            text.draw(canvas, (r.x + 14.0 * u, r.y + 16.0 * u), &format!("P{}", seat + 1), 11.0 * u, Face::Bold, colour);
            let name = text.fit(&who, 12.5 * u, Face::Bold, r.w - 22.0 * u).into_owned();
            text.draw(canvas, (r.x + 14.0 * u, r.y + 32.0 * u), &name, 12.5 * u, Face::Bold, if held { c.text } else { c.dim });
            self.hits.push((r, Hit::Seat(seat)));
            x += chip_w;
        }
        let right = bar.x + bar.w - 8.0 * u;
        let host = room.hosting();
        let leave = if host { "End" } else { "Leave" };
        let talk = if self.unread > 0 { format!("Chat {}", self.unread) } else { "Chat".to_owned() };
        let mut buttons: Vec<(&str, String, Hit)> = Vec::new();
        if host {
            buttons.push((ui::LINK, "Invite".into(), Hit::Open(Panel::Invite)));
        }
        buttons.push((ui::LIST, talk, Hit::Open(Panel::Social)));
        if host {
            buttons.push((ui::PLAY, "Games".into(), Hit::Open(Panel::Games)));
        }
        buttons.push((ui::CLOSE, leave.into(), Hit::Leave));
        let widths: f32 = buttons.iter().map(|(_, l, _)| text.width(l, 12.5 * u, Face::Bold) + 46.0 * u).sum();
        let mut bx = right - widths;
        for (icon, label, hit) in buttons {
            let on = matches!(hit, Hit::Open(p) if self.panel == Some(p));
            bx += self.button(canvas, text, theme, (bx, bar.y + 12.0 * u, 36.0 * u), (icon, &label), on, hit, u) + 6.0 * u;
        }
        bar.y + bar.h + 8.0 * u
    }

    #[expect(clippy::too_many_arguments, reason = "a panel is drawn from all of these")]
    fn draw_panel(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        room: &RoomView,
        panel: Panel,
        u: f32,
        top: f32,
    ) {
        let c = &theme.colours;
        let (w, _) = canvas.size();
        let pw = match panel {
            Panel::Invite => 560.0 * u,
            _ => 380.0 * u,
        }
        .min(w - 16.0 * u);
        let rows = match panel {
            Panel::Invite => 0,
            Panel::Social => 0,
            Panel::Games => room.games.len().saturating_sub(self.games_from).min(GAMES_SHOWN) + 1,
            Panel::Seat(_) => room.state.members.iter().filter(|m| m.role != Role::Viewer).count() + 1,
        };
        let ph = match panel {
            Panel::Invite => 300.0 * u,
            Panel::Social => 430.0 * u,
            _ => 56.0 * u + rows as f32 * 38.0 * u,
        };
        let panel_rect = Rect::new(w - pw - 8.0 * u, top, pw, ph);
        canvas.shadow(panel_rect, 14.0 * u, 10.0 * u, 3.0 * u, Rgba(0, 0, 0, 90));
        canvas.rounded(panel_rect, 14.0 * u, c.panel.alpha(240));
        canvas.outline(panel_rect, 14.0 * u, 1.0 * u, c.high.alpha(150));
        self.hits.insert(0, (panel_rect, Hit::Inside));
        let pad = 14.0 * u;
        let x = panel_rect.x + pad;
        let mut y = panel_rect.y + pad;
        let title = match panel {
            Panel::Invite => "Invite".to_owned(),
            Panel::Social => "People and chat".to_owned(),
            Panel::Games => "Next game".to_owned(),
            Panel::Seat(seat) => format!("Player {}", seat + 1),
        };
        text.draw(canvas, (x, y + 14.0 * u), &title, 15.0 * u, Face::Bold, c.text);
        y += 30.0 * u;
        match panel {
            Panel::Invite => {
                let half = (pw - pad * 3.0) / 2.0;
                for (at, play) in [(0.0, true), (1.0, false)] {
                    let cx = x + at * (half + pad);
                    let label = if play { "To play" } else { "To watch and chat" };
                    text.draw(canvas, (cx, y + 12.0 * u), label, 12.5 * u, Face::Bold, c.text);
                    let link = room.link(play).unwrap_or_default();
                    let side = (half - 20.0 * u).min(170.0 * u);
                    let qr_rect = Rect::new(cx + (half - side) / 2.0, y + 22.0 * u, side, side);
                    if let Some(qr) = crate::qr::QrCode::encode(link, crate::qr::Ecc::M) {
                        crate::qr::draw_qr(canvas, qr_rect, &qr, 2);
                    }
                    let shown = text.fit(link, 10.5 * u, Face::Regular, half).into_owned();
                    text.draw(canvas, (cx, qr_rect.y + side + 16.0 * u), &shown, 10.5 * u, Face::Regular, c.dim);
                    let copy_y = qr_rect.y + side + 26.0 * u;
                    self.button(canvas, text, theme, (cx, copy_y, 32.0 * u), (ui::LINK, "Copy link"), false, Hit::Copy(play), u);
                }
            }
            Panel::Social => {
                let mut people_y = y;
                for member in &room.state.members {
                    let seats = room.state.seats_of(member.id);
                    let colour = seats.first().map_or(c.dim, |&s| theme.colours.player(s));
                    canvas.circle((x + 5.0 * u, people_y + 8.0 * u), 5.0 * u, colour);
                    let role = match (member.role, seats.is_empty()) {
                        (Role::Host, _) => "host",
                        (_, false) => "playing",
                        _ => "watching",
                    };
                    let line = format!("{}  \u{b7}  {role}", member.name);
                    text.draw(canvas, (x + 16.0 * u, people_y + 12.5 * u), &line, 12.0 * u, Face::Regular, c.text);
                    people_y += 20.0 * u;
                    if people_y > y + 80.0 * u {
                        break;
                    }
                }
                y = people_y.max(y + 20.0 * u) + 6.0 * u;
                canvas.hairline_h(x, y, pw - pad * 2.0, c.high.alpha(120));
                y += 8.0 * u;
                let log_bottom = panel_rect.y + ph - 118.0 * u;
                let lines: Vec<String> = room.chat.iter().map(|l| format!("{}: {}", l.name, l.text)).collect();
                let mut wrapped: Vec<String> = Vec::new();
                for line in &lines {
                    wrapped.extend(text.wrap(line, 12.5 * u, Face::Regular, pw - pad * 2.0, 3));
                }
                let fits = ((log_bottom - y) / (18.0 * u)).max(0.0) as usize;
                for line in wrapped.iter().skip(wrapped.len().saturating_sub(fits)) {
                    text.draw(canvas, (x, y + 13.0 * u), line, 12.5 * u, Face::Regular, c.text);
                    y += 18.0 * u;
                }
                let mut px = x;
                let mut py = log_bottom + 6.0 * u;
                for (at, phrase) in PHRASES.iter().enumerate() {
                    let pw_chip = text.width(phrase, 11.5 * u, Face::Bold) + 18.0 * u;
                    if px + pw_chip > panel_rect.x + pw - pad {
                        px = x;
                        py += 30.0 * u;
                    }
                    let r = Rect::new(px, py, pw_chip, 24.0 * u);
                    canvas.rounded(r, 12.0 * u, c.raised);
                    text.draw(canvas, (r.x + 9.0 * u, r.y + 16.5 * u), phrase, 11.5 * u, Face::Bold, c.text);
                    self.hits.push((r, Hit::Say(at)));
                    px += pw_chip + 6.0 * u;
                }
                let field = Rect::new(x, panel_rect.y + ph - 44.0 * u, pw - pad * 2.0 - 70.0 * u, 32.0 * u);
                canvas.rounded(field, 8.0 * u, c.background.alpha(200));
                canvas.outline(field, 8.0 * u, 1.0 * u, if self.typing.is_some() { c.accent } else { c.high });
                let (shown, ink) = match &self.typing {
                    Some(line) => (format!("{line}|"), c.text),
                    None => ("Say something...".to_owned(), c.dim),
                };
                let shown = text.fit_tail(&shown, 12.5 * u, Face::Regular, field.w - 16.0 * u).to_owned();
                text.draw(canvas, (field.x + 8.0 * u, field.y + 21.0 * u), &shown, 12.5 * u, Face::Regular, ink);
                self.hits.push((field, Hit::Type));
                let send = Rect::new(field.x + field.w + 8.0 * u, field.y, 62.0 * u, field.h);
                canvas.rounded(send, 8.0 * u, c.accent);
                text.draw_centred(canvas, (send.x + send.w / 2.0, send.y + 21.0 * u), "Send", 12.5 * u, Face::Bold, c.on_accent);
                self.hits.push((send, Hit::Send));
            }
            Panel::Games => {
                let shown: Vec<(usize, String)> = room
                    .games
                    .iter()
                    .enumerate()
                    .skip(self.games_from)
                    .take(GAMES_SHOWN)
                    .map(|(at, (_, title))| (at, title.clone()))
                    .collect();
                for (at, title) in shown {
                    let r = Rect::new(x, y, pw - pad * 2.0, 32.0 * u);
                    let current = room.games.get(at).is_some_and(|(id, _)| *id == room.state.game.id);
                    canvas.rounded(r, 8.0 * u, if current { c.accent.alpha(60) } else { c.raised });
                    let name = text.fit(&title, 12.5 * u, Face::Bold, r.w - 20.0 * u).into_owned();
                    text.draw(canvas, (r.x + 10.0 * u, r.y + 21.0 * u), &name, 12.5 * u, Face::Bold, c.text);
                    self.hits.push((r, Hit::Game(at)));
                    y += 38.0 * u;
                }
                let half = (pw - pad * 2.0 - 8.0 * u) / 2.0;
                if self.games_from > 0 {
                    self.button(canvas, text, theme, (x, y, 28.0 * u), (ui::CARET_LEFT, "Back"), false, Hit::GamesUp, u);
                }
                if self.games_from + GAMES_SHOWN < room.games.len() {
                    self.button(canvas, text, theme, (x + half + 8.0 * u, y, 28.0 * u), (ui::CARET_RIGHT, "More"), false, Hit::GamesDown, u);
                }
            }
            Panel::Seat(seat) => {
                let mut put = |member: Option<u32>, name: String, colour: Rgba, this: &mut Self, y: &mut f32| {
                    let r = Rect::new(x, *y, pw - pad * 2.0, 32.0 * u);
                    let here = room.state.seats[seat] == member && member.is_some();
                    canvas.rounded(r, 8.0 * u, if here { colour.alpha(70) } else { c.raised });
                    canvas.circle((r.x + 14.0 * u, r.y + r.h / 2.0), 5.0 * u, colour);
                    text.draw(canvas, (r.x + 28.0 * u, r.y + 21.0 * u), &name, 12.5 * u, Face::Bold, c.text);
                    this.hits.push((r, Hit::Put(seat, member)));
                    *y += 38.0 * u;
                };
                let colour = theme.colours.player(seat);
                for member in room.state.members.iter().filter(|m| m.role != Role::Viewer) {
                    put(Some(member.id), member.name.clone(), colour, self, &mut y);
                }
                put(None, "Nobody (open seat)".into(), c.dim, self, &mut y);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_stream::room::{Game, Links, Member, RoomState};

    fn room(you: u32) -> RoomView {
        let member = |id, role| Member { id, name: format!("m{id}"), role, client: String::new() };
        RoomView {
            state: RoomState {
                id: "r".into(),
                game: Game { id: "g1".into(), title: "Battle".into(), system: "md".into(), generation: 1 },
                seats: [Some(1), Some(2), None, None],
                members: vec![member(1, Role::Host), member(2, Role::Player), member(3, Role::Viewer)],
                changing: None,
                listed: true,
            },
            you,
            links: Some(Links { play: "https://s/#play".into(), watch: "https://s/#watch".into() }),
            chat: Vec::new(),
            games: vec![("g1".into(), "Battle".into()), ("g2".into(), "Lunch".into())],
        }
    }

    fn drawn(bar: &mut CoopBar, room: &RoomView) {
        let mut pixels = vec![0u8; 1280 * 720 * 4];
        let mut canvas = Canvas::new(&mut pixels, (1280, 720));
        bar.draw(&mut canvas, &crate::theme::DARK, room);
    }

    fn centre(bar: &CoopBar, hit: Hit) -> (f32, f32) {
        let (r, _) = bar.hits.iter().find(|(_, h)| *h == hit).expect("the bar has it");
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn the_pill_opens_the_bar_and_the_game_keeps_the_rest_of_the_screen() {
        let (mut bar, room) = (CoopBar::new(), room(1));
        drawn(&mut bar, &room);
        assert_eq!(bar.point((5.0, 700.0), &room), None, "the game has a point off the bar");
        assert_eq!(bar.point(centre(&bar, Hit::Pill), &room), Some(Vec::new()));
        assert!(bar.is_open());
    }

    #[test]
    fn the_host_puts_someone_in_a_seat_from_its_chip() {
        let (mut bar, room) = (CoopBar::new(), room(1));
        bar.toggle();
        drawn(&mut bar, &room);
        bar.point(centre(&bar, Hit::Seat(2)), &room);
        drawn(&mut bar, &room);
        let put = bar.point(centre(&bar, Hit::Put(2, Some(2))), &room);
        assert_eq!(put, Some(vec![BarDoes::Room(ToRoom::Seat { member: 2, seat: Some(2) })]));
    }

    #[test]
    fn a_player_sits_in_a_free_seat_and_chats_by_typing() {
        let (mut bar, room) = (CoopBar::new(), room(2));
        bar.toggle();
        drawn(&mut bar, &room);
        let sat = bar.point(centre(&bar, Hit::Seat(3)), &room);
        assert_eq!(sat, Some(vec![BarDoes::Room(ToRoom::Sit { seat: Some(3) })]));
        bar.point(centre(&bar, Hit::Open(Panel::Social)), &room);
        drawn(&mut bar, &room);
        bar.point(centre(&bar, Hit::Type), &room);
        assert!(bar.typing());
        assert_eq!(bar.text("hi\u{8}ey\r"), [BarDoes::Room(ToRoom::Chat { text: "hey".into() })]);
    }

    #[test]
    fn the_host_copies_a_link_and_changes_the_game() {
        let (mut bar, room) = (CoopBar::new(), room(1));
        bar.toggle();
        drawn(&mut bar, &room);
        bar.point(centre(&bar, Hit::Open(Panel::Invite)), &room);
        drawn(&mut bar, &room);
        let copied = bar.point(centre(&bar, Hit::Copy(false)), &room);
        assert_eq!(copied, Some(vec![BarDoes::Copy("https://s/#watch".into())]));
        bar.point(centre(&bar, Hit::Open(Panel::Games)), &room);
        drawn(&mut bar, &room);
        let changed = bar.point(centre(&bar, Hit::Game(1)), &room);
        assert_eq!(changed, Some(vec![BarDoes::Room(ToRoom::ChangeGame { game_id: "g2".into() })]));
        assert!(!bar.is_open(), "the bar folds for the next game");
    }

    #[test]
    fn a_guest_has_no_invite_or_games_and_leaves_without_ending() {
        let (mut bar, room) = (CoopBar::new(), room(2));
        bar.toggle();
        drawn(&mut bar, &room);
        assert!(!bar.hits.iter().any(|(_, h)| matches!(h, Hit::Open(Panel::Invite | Panel::Games))));
        assert_eq!(bar.point(centre(&bar, Hit::Leave), &room), Some(vec![BarDoes::Leave]));
    }
}
