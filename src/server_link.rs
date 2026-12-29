//! **The app's connection to a server** whose library it shows: what the metadata asks goes there,
//! what happens there comes back ([`crate::meta::link`]), and pictures go into the app's cache.
//! Of the other servers that it is paired with it hears the live rooms ([`RoomsWatch`]).

use std::io::BufRead;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use forge_app::standalone::Waker;

use serde::Deserialize;

use crate::live_rooms::{Line, Room};
use crate::meta::link::{Asks, Pictures, Remote, Teller};
use crate::server_client::ServerClient;
use crate::server_sync;

/// The waits before it connects again, in seconds, the last one again and again.
const AGAIN: [u64; 5] = [1, 2, 5, 10, 30];

/// Server-sent rescan progress or completion event (`event: rescan` on `GET /api/events`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct ServerRescanEvent {
    /// `"scanning"`, `"complete"`, or `"error"`.
    #[serde(default)]
    pub status: String,
    /// Total games on the server after rescanning.
    #[serde(default)]
    pub total: Option<usize>,
    /// Newly added games count.
    #[serde(default)]
    pub added: Option<usize>,
    /// Removed games count.
    #[serde(default)]
    pub removed: Option<usize>,
    /// Server-formatted summary or error message.
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Default)]
struct State {
    /// What the server knows this connection by, while there is one.
    number: Mutex<Option<String>>,
    /// Whether the list of games there is a new one.
    library: AtomicBool,
    /// Latest server rescan SSE status event waiting to be applied by the frontend.
    rescan: Mutex<Option<ServerRescanEvent>>,
    /// The connection, and the live rooms, when they are others than the app knows.
    rooms: Mutex<RoomsNews>,
    closed: AtomicBool,
}

/// What the app was not told yet: whether there is a connection, and the live rooms.
pub type RoomsNews = (Option<Line>, Option<Vec<Room>>);

/// Who is told of what happens on a server.
enum Tells {
    /// The metadata of the library that is shown, and the window.
    All(Teller),
    /// The window alone.
    Window(Waker),
}

impl Tells {
    fn wake(&self) {
        match self {
            Self::All(teller) => teller.wake(),
            Self::Window(waker) => waker.wake(),
        }
    }
}

impl State {
    fn news(&self) -> std::sync::MutexGuard<'_, RoomsNews> {
        self.rooms.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn number(&self) -> std::sync::MutexGuard<'_, Option<String>> {
        self.number.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// See the module. The connection ends when this is dropped.
pub struct ServerLink {
    /// The server's id in the settings.
    pub server: String,
    state: Arc<State>,
}

impl Drop for ServerLink {
    fn drop(&mut self) {
        self.state.closed.store(true, Ordering::Release);
    }
}

impl ServerLink {
    /// Connects to a server, and stays connected. The app's data folder has the cache.
    pub fn open(server: String, client: ServerClient, data: PathBuf, remote: Remote) -> Self {
        let state = Arc::new(State::default());
        let Remote { asks, pictures, teller } = remote;
        let start = |name: &str, run: Box<dyn FnOnce() + Send>| {
            if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(run) {
                log::error!(target: "server", "cannot start {name}: {e}");
            }
        };
        let (with, of, to) = (client.clone(), state.clone(), Tells::All(teller.clone()));
        start("server-events", Box::new(move || listen(&with, &of, &to)));
        let (with, of, to) = (client.clone(), state.clone(), teller.clone());
        start("server-asks", Box::new(move || ask(&with, &of, &asks, &to)));
        let id = server.clone();
        let pictures = Arc::new(Mutex::new(pictures));
        for _ in 0..PICTURES {
            let (with, data, id) = (client.clone(), data.clone(), id.clone());
            let (pictures, to) = (pictures.clone(), teller.clone());
            start("server-art", Box::new(move || fetch(&with, &data, &id, &pictures, &to)));
        }
        Self { server, state }
    }

    /// Whether the list of games on the server is a new one since the last time.
    pub fn library_changed(&self) -> bool {
        self.state.library.swap(false, Ordering::AcqRel)
    }

    /// Takes the latest server rescan SSE status update, if any.
    pub fn take_rescan_event(&self) -> Option<ServerRescanEvent> {
        self.state.rescan.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// What is new of the server's live rooms since the last time.
    pub fn rooms_news(&self) -> RoomsNews {
        std::mem::take(&mut *self.state.news())
    }

    /// Whether it is connected.
    pub fn connected(&self) -> bool {
        self.state.number().is_some()
    }
}

/// **The live rooms of a server whose library is not shown.** It ends when this is dropped.
pub struct RoomsWatch {
    /// The server's id in the settings.
    pub server: String,
    /// Its address and this device's key, as they were.
    pub with: (String, String),
    state: Arc<State>,
}

impl Drop for RoomsWatch {
    fn drop(&mut self) {
        self.state.closed.store(true, Ordering::Release);
    }
}

impl RoomsWatch {
    /// Connects to a server, and stays connected.
    pub fn open(server: String, with: (String, String), waker: Waker) -> Self {
        let state = Arc::new(State::default());
        let client = ServerClient::new(&with.0, &with.1);
        let of = state.clone();
        let run = move || listen(&client, &of, &Tells::Window(waker));
        if let Err(e) = std::thread::Builder::new().name("server-rooms".into()).spawn(run) {
            log::error!(target: "server", "cannot listen: {e}");
        }
        Self { server, with, state }
    }

    /// See [`ServerLink::rooms_news`].
    pub fn rooms_news(&self) -> RoomsNews {
        std::mem::take(&mut *self.state.news())
    }
}

fn listen(client: &ServerClient, state: &State, tells: &Tells) {
    let mut tries = 0;
    while !state.closed.load(Ordering::Acquire) {
        match client.events() {
            Ok(events) => {
                let mut name = String::new();
                for line in events.lines().map_while(Result::ok) {
                    if state.closed.load(Ordering::Acquire) {
                        return;
                    }
                    if let Some(event) = line.strip_prefix("event:") {
                        name = event.trim().into();
                    } else if let Some(data) = line.strip_prefix("data:") {
                        let data = data.strip_prefix(' ').unwrap_or(data);
                        match name.as_str() {
                            "hello" => {
                                tries = 0;
                                *state.number() = Some(data.into());
                                // The list may have changed while nobody was told.
                                state.library.store(true, Ordering::Release);
                                if let Tells::All(teller) = tells {
                                    teller.connected();
                                }
                            }
                            "library" | "kids" => {
                                state.library.store(true, Ordering::Release);
                                tells.wake();
                            }
                            "rescan" => match serde_json::from_str::<ServerRescanEvent>(data) {
                                Ok(ev) => {
                                    if ev.status == "complete" {
                                        state.library.store(true, Ordering::Release);
                                    }
                                    *state.rescan.lock().unwrap_or_else(PoisonError::into_inner) =
                                        Some(ev);
                                    tells.wake();
                                }
                                Err(e) => log::warn!(target: "server", "rescan: {e}"),
                            },
                            "rooms" => match serde_json::from_str(data) {
                                Ok(rooms) => {
                                    *state.news() = (Some(Line::Open), Some(rooms));
                                    tells.wake();
                                }
                                Err(e) => log::warn!(target: "server", "rooms: {e}"),
                            },
                            "meta" => {
                                let Tells::All(teller) = tells else { continue };
                                match serde_json::from_str(data) {
                                    Ok(tell) => teller.tell(tell),
                                    Err(e) => log::warn!(target: "server", "not understood: {e}"),
                                }
                            }
                            _ => {}
                        }
                    }
                }
                log::info!(target: "server", "the connection ended");
            }
            Err(e) => log::info!(target: "server", "{e}"),
        }
        *state.number() = None;
        *state.news() = (Some(Line::Lost), None);
        tells.wake();
        let wait = AGAIN[tries.min(AGAIN.len() - 1)];
        tries += 1;
        for _ in 0..wait * 4 {
            if state.closed.load(Ordering::Acquire) {
                return;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

fn ask(client: &ServerClient, state: &State, asks: &Asks, teller: &Teller) {
    while let Some(asks) = asks.wait() {
        let number = state.number().clone();
        let sent = match number {
            Some(number) => client.ask(&number, &asks),
            None => Err("not connected".into()),
        };
        // What is shown is asked about again when there is a connection.
        if let Err(why) = sent {
            log::info!(target: "server", "asking: {why}");
            for said in asks.iter().filter_map(|a| a.refused("The server cannot be reached now")) {
                teller.tell(said);
            }
        }
    }
}

/// How many pictures come at once.
const PICTURES: usize = 4;

fn fetch(
    client: &ServerClient,
    data: &std::path::Path,
    server: &str,
    files: &Mutex<Pictures>,
    to: &Teller,
) {
    loop {
        let next = {
            let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
            files.wait(|left| to.not_now(left))
        };
        let Some(file) = next else { return };
        let bytes = server_sync::ensure_cached_art(client, data, server, &file)
            .and_then(|path| std::fs::read(path).map_err(|e| e.to_string()));
        if let Err(why) = &bytes {
            log::info!(target: "server", "{file}: {why}");
        }
        to.picture(file, bytes.ok().as_deref());
    }
}
