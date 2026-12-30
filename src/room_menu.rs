//! **A room as a front end has it**: who is there and in which seat, the two links, the chat, and
//! the games the host can change to. The room's UI ([`crate::room_ui`]) draws it, and the in-game
//! menu reads who is host from it. Nothing here talks to the room: what the room says is given to
//! [`RoomView::hear`], and what is asked of it goes out as its own messages ([`ToRoom`]) on the
//! room's socket, which the app or the page holds.

use forge_stream::room::{FromRoom, Line, Links, Member, Role, RoomState, ToRoom};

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
            FromRoom::Links { links } => {
                // The addresses stay, with the new tokens in them.
                if let Some(old) = &mut self.links {
                    for (address, token) in
                        [(&mut old.play, links.play), (&mut old.watch, links.watch)]
                    {
                        let end = address.rfind('=').map_or(0, |at| at + 1);
                        address.replace_range(end.., &token);
                    }
                }
                None
            }
            FromRoom::Notice { text } => Some(text),
            FromRoom::Ended { reason } => Some(reason),
            // The cards to answer them are in the room's bar, which the menu covers.
            FromRoom::Knocks { knocks } => Some(match &knocks[..] {
                [] => String::new(),
                [one] => {
                    let wants = if one.wants == Role::Player { "play" } else { "watch" };
                    format!("{} asks to {wants}: close the menu to answer", one.name)
                }
                [first, others @ ..] => {
                    let others = others.len();
                    format!(
                        "{} and {others} more ask to come in: close the menu to answer",
                        first.name
                    )
                }
            }),
            // Back after the connection was lost, as somebody new to the server.
            FromRoom::Welcome { you, room, chat, .. } => {
                (self.you, self.state, self.chat) = (you, room, chat);
                None
            }
            FromRoom::Waiting { .. } => None,
        }
    }

    /// The seat of a controller of this device, if it has one: the player colour it shows.
    #[must_use]
    pub fn my_seats(&self) -> Vec<usize> {
        self.state.seats_of(self.you)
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

    #[test]
    fn new_links_keep_their_address() {
        let address = |token: &str| format!("https://home:8443/#room=r1&invite={token}");
        let links = |play: &str, watch: &str| Links { play: play.into(), watch: watch.into() };
        let mut room =
            RoomView { links: Some(links(&address("a"), &address("b"))), ..RoomView::default() };
        assert_eq!(room.hear(FromRoom::Links { links: links("c", "d") }), None);
        assert_eq!(room.links, Some(links(&address("c"), &address("d"))));
    }

    fn view(you: u32) -> RoomView {
        let member = |id, role| Member {
            id,
            name: format!("m{id}"),
            role,
            client: String::new(),
            plays: None,
            stuck: None,
            camera: false,
            mic: false,
            transport: None,
        };
        RoomView {
            state: RoomState {
                id: "r".into(),
                game: Game::default(),
                seats: [Some(1), None, Some(2), None],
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
            links: None,
            chat: Vec::new(),
            games: vec![("g2".into(), "Lunch Break".into())],
        }
    }

    #[test]
    fn the_chat_is_kept_and_shown_over_the_game() {
        let mut view = view(3);
        let line =
            Line { id: 1, at: 0, from: 2, name: "m2".into(), text: "hi".into(), reply_to: None };
        assert_eq!(view.hear(FromRoom::Chat(line)).as_deref(), Some("m2: hi"));
        assert_eq!(view.chat.len(), 1);
        assert_eq!(view.viewers().len(), 1);
    }
}
