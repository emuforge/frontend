//! **A room in the menu over its game**: who is there and in which seat, the two links, the chat,
//! and the next game, as pages of the in-game menu ([`crate::game_menu`]). The app and the page
//! show the same pages, in the theme the person chose; each seat has a colour of that theme
//! ([`crate::theme::Colours::player`]).
//!
//! The menu does not talk to the room itself: what is chosen here is queued as the room's own
//! messages ([`ToRoom`]), which the app or the page sends on the room's socket, and what the room
//! says is given back to [`RoomView::hear`].

use forge_stream::game::PLAYERS;
use forge_stream::room::{FromRoom, Line, Links, Member, Role, RoomState, ToRoom};

/// What can be said in the chat with a controller alone.
pub const PHRASES: [&str; 6] =
    ["Ready!", "GG", "One more?", "Nice!", "Be right back", "Pass the controller"];

/// How many lines of chat the menu keeps.
const KEPT: usize = 100;

/// **Where the menu reaches its room**, in an app whose menu sends and hears on its own: what is
/// chosen goes there, and what the room said comes from there, each time the menu turns. A page
/// that has the room's socket itself has none, and takes the asks out ([`crate::game_menu::InGame::take_room_asks`]).
pub trait RoomPort: Send + Sync {
    /// What the room said since the last call.
    fn heard(&self) -> Vec<FromRoom>;
    /// Asks something of the room.
    fn ask(&self, ask: ToRoom);
    /// One of the stream's settings changed in the menu: by its id, and its value as shown.
    fn stream_setting(&self, id: &str, value: &str) {
        let _ = (id, value);
    }
    /// Puts text on the clipboard, and says whether it could.
    fn copy(&self, text: &str) -> bool {
        let _ = text;
        false
    }
}

/// A page of the room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomPage {
    /// The seats, the people, and what leads to the other pages.
    People,
    /// A link: to play (`true`) or to watch.
    Link(bool),
    /// The chat.
    Chat,
    /// The next game, for the host.
    Games,
}

impl RoomPage {
    /// Its title.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::People => "Room",
            Self::Link(true) => "Invite Players",
            Self::Link(false) => "Invite Viewers",
            Self::Chat => "Chat",
            Self::Games => "Change Game",
        }
    }
}

/// What a row of the room does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomDoes {
    /// A seat: the host puts the next person in it; anyone else sits in it when it is free, or
    /// leaves it when it is theirs.
    Seat(usize),
    /// Says one of the [`PHRASES`].
    Say(usize),
    /// Copies a link: to play (`true`) or to watch.
    Copy(bool),
    /// The host changes to the game at this place of [`RoomView::games`].
    Change(usize),
}

/// The room as the menu shows it.
#[derive(Clone, Debug, Default)]
pub struct RoomView {
    /// The room.
    pub state: RoomState,
    /// Who this device's person is in it.
    pub you: u32,
    /// Its links as whole addresses, for its host.
    pub links: Option<Links>,
    /// The chat, oldest first.
    pub chat: Vec<Line>,
    /// The games that the host can change to: their ids and names.
    pub games: Vec<(String, String)>,
}

impl RoomView {
    /// The room as its welcome has it. `address` makes a whole address of a link's token.
    #[must_use]
    pub fn welcome(message: FromRoom, address: impl Fn(&str) -> String) -> Option<(Self, String)> {
        let FromRoom::Welcome { you, ticket, room, links, chat } = message else { return None };
        let links = links.map(|l| Links { play: address(&l.play), watch: address(&l.watch) });
        Some((Self { state: room, you, links, chat, games: Vec::new() }, ticket))
    }

    /// This device's person.
    #[must_use]
    pub fn me(&self) -> Option<&Member> {
        self.state.member(self.you)
    }

    /// Whether this device's person is its host.
    #[must_use]
    pub fn hosting(&self) -> bool {
        self.me().is_some_and(|m| m.role == Role::Host)
    }

    /// What the room said: the room as it is now, and words to show over the game, if any.
    pub fn hear(&mut self, message: FromRoom) -> Option<String> {
        match message {
            FromRoom::State { room } => {
                self.state = room;
                None
            }
            FromRoom::Chat(line) => {
                let words = format!("{}: {}", line.name, line.text);
                self.chat.push(line);
                if self.chat.len() > KEPT {
                    self.chat.remove(0);
                }
                Some(words)
            }
            FromRoom::Notice { text } => Some(text),
            FromRoom::Ended { reason } => Some(reason),
            FromRoom::Welcome { .. } => None,
        }
    }

    /// The seat of a controller of this device, if it has one: the player colour it shows.
    #[must_use]
    pub fn my_seats(&self) -> Vec<usize> {
        self.state.seats_of(self.you)
    }

    fn name_of(&self, id: u32) -> String {
        self.state.member(id).map_or_else(|| "Someone".to_owned(), |m| m.name.clone())
    }

    /// Who the host puts in a seat next: the people who play, in turn, then nobody.
    fn next_in(&self, seat: usize) -> Option<u32> {
        let players: Vec<u32> =
            self.state.members.iter().filter(|m| m.role != Role::Viewer).map(|m| m.id).collect();
        match self.state.seats[seat] {
            None => players.first().copied(),
            Some(held) => {
                let at = players.iter().position(|&p| p == held)?;
                players.get(at + 1).copied()
            }
        }
    }

    /// What a row asks of the room; words for the menu, if any.
    pub fn act(&self, does: RoomDoes, asks: &mut Vec<ToRoom>) -> Option<String> {
        match does {
            RoomDoes::Seat(seat) if self.hosting() => {
                let member = self.next_in(seat);
                match member {
                    Some(member) => asks.push(ToRoom::Seat { member, seat: Some(seat) }),
                    None => {
                        if let Some(held) = self.state.seats[seat] {
                            asks.push(ToRoom::Seat { member: held, seat: None });
                        }
                    }
                }
                None
            }
            RoomDoes::Seat(seat) => match self.state.seats[seat] {
                _ if self.me().is_none_or(|m| m.role == Role::Viewer) => {
                    Some("Viewers watch: ask the host for a seat".into())
                }
                None => {
                    asks.push(ToRoom::Sit { seat: Some(seat) });
                    None
                }
                Some(held) if held == self.you => {
                    asks.push(ToRoom::Sit { seat: None });
                    None
                }
                Some(held) => Some(format!("{} is in that seat", self.name_of(held))),
            },
            RoomDoes::Say(at) => {
                let text = PHRASES.get(at)?;
                asks.push(ToRoom::Chat { text: (*text).to_owned() });
                None
            }
            RoomDoes::Change(at) => {
                let (id, title) = self.games.get(at)?;
                asks.push(ToRoom::ChangeGame { game_id: id.clone() });
                Some(format!("Starting {title}..."))
            }
            RoomDoes::Copy(_) => None,
        }
    }

    /// A link to copy: to play (`true`) or to watch.
    #[must_use]
    pub fn link(&self, play: bool) -> Option<&str> {
        self.links.as_ref().map(|l| if play { l.play.as_str() } else { l.watch.as_str() })
    }

    /// The seats as they are shown: for each, who is in it.
    #[must_use]
    pub fn seat_rows(&self) -> Vec<(usize, String, String)> {
        (0..PLAYERS)
            .map(|seat| {
                let (who, detail) = match self.state.seats[seat] {
                    None => ("Open".to_owned(), self.open_detail()),
                    Some(id) => {
                        let member = self.state.member(id);
                        let mut detail = match member.map(|m| m.role) {
                            Some(Role::Host) => "Host".to_owned(),
                            _ => "Player".to_owned(),
                        };
                        if id == self.you {
                            detail.push_str(" \u{b7} you");
                        }
                        if let Some(client) = member.map(|m| m.client.as_str()).filter(|c| !c.is_empty()) {
                            detail.push_str(&format!(" \u{b7} {client}"));
                        }
                        (self.name_of(id), detail)
                    }
                };
                (seat, who, detail)
            })
            .collect()
    }

    fn open_detail(&self) -> String {
        if self.hosting() {
            "Choose to put someone in this seat".into()
        } else if self.me().is_some_and(|m| m.role == Role::Viewer) {
            "Viewers watch and chat".into()
        } else {
            "Choose to sit here".into()
        }
    }

    /// Those who watch.
    #[must_use]
    pub fn viewers(&self) -> Vec<&Member> {
        self.state.members.iter().filter(|m| self.state.seats_of(m.id).is_empty()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_stream::room::Game;

    fn view(you: u32) -> RoomView {
        let member = |id, role| Member { id, name: format!("m{id}"), role, client: String::new() };
        RoomView {
            state: RoomState {
                id: "r".into(),
                game: Game::default(),
                seats: [Some(1), None, Some(2), None],
                members: vec![member(1, Role::Host), member(2, Role::Player), member(3, Role::Viewer)],
                changing: None,
                listed: true,
            },
            you,
            links: None,
            chat: Vec::new(),
            games: vec![("g2".into(), "Lunch Break".into())],
        }
    }

    #[test]
    fn the_host_cycles_who_is_in_a_seat() {
        let host = view(1);
        let mut asks = Vec::new();
        host.act(RoomDoes::Seat(1), &mut asks);
        assert_eq!(asks, [ToRoom::Seat { member: 1, seat: Some(1) }]);
        asks.clear();
        host.act(RoomDoes::Seat(2), &mut asks);
        assert_eq!(asks, [ToRoom::Seat { member: 2, seat: None }], "after the last, nobody");
        asks.clear();
        host.act(RoomDoes::Change(0), &mut asks);
        assert_eq!(asks, [ToRoom::ChangeGame { game_id: "g2".into() }]);
    }

    #[test]
    fn a_player_sits_where_it_is_free_and_a_viewer_does_not() {
        let mut asks = Vec::new();
        let player = view(2);
        assert!(player.act(RoomDoes::Seat(0), &mut asks).is_some(), "the host's seat is taken");
        player.act(RoomDoes::Seat(3), &mut asks);
        player.act(RoomDoes::Seat(2), &mut asks);
        assert_eq!(asks, [ToRoom::Sit { seat: Some(3) }, ToRoom::Sit { seat: None }]);
        asks.clear();
        assert!(view(3).act(RoomDoes::Seat(3), &mut asks).is_some());
        assert!(asks.is_empty());
    }

    #[test]
    fn the_chat_is_kept_and_shown_over_the_game() {
        let mut view = view(3);
        let line = Line { from: 2, name: "m2".into(), text: "hi".into() };
        assert_eq!(view.hear(FromRoom::Chat(line)).as_deref(), Some("m2: hi"));
        assert_eq!(view.chat.len(), 1);
        assert_eq!(view.viewers().len(), 1);
    }
}
