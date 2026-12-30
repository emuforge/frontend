//! **A game that runs on the server, played in the app**: Stream and Co-op on a paired server, in
//! the app's own window, with its own menu, as a game of its own library is played.
//!
//! The work that needs the network is done before the game starts, off the window's thread
//! ([`open`]): the room is opened on the server, its socket gives this device its ticket, and with it
//! the game's socket says what the core is (its `hello`) and the stream's socket opens. The game is
//! then a core like the others ([`Playing::core`]): its emulator is made from the `hello`
//! (`forge_app::mirror::emulator`), and its console ([`StreamConsole`]) runs by itself, as a core
//! on its own threads does: forge-stream's threads decode the stream, and the console hands each
//! picture to the window and each controller to the game. The room stays open beside it
//! ([`RoomLink`]): the menu's Room pages are fed what it says, and what is chosen there goes back.
//! When the host changes the game, the room's next game is opened on the same sockets' addresses
//! and the console plays it ([`Playing::swap`]).

use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use forge_app::screen::Screen;
use forge_app::standalone::{
    Console, Core, Input, LoadPaths, Opens, PLAYERS, Pace, SoundFeed, Start, Waker,
};
use forge_stream::game::{FromGame, ToGame};
use forge_stream::native::{Auto, Hooks, MediaLink, READ_TIMEOUT, Socket, Stream};
use forge_stream::room::{FromRoom, Role, ToRoom};
use serde_json::Value;
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;

use crate::room_capture::{Ask as AskDevice, RoomCapture, Said};
use crate::server_client::ServerClient;

/// How long the server has to answer while a game is opened.
pub(crate) const ANSWER: Duration = Duration::from_secs(20);

/// Where the server is, and how this device is known to it.
#[derive(Clone, Debug)]
pub struct Address {
    base: String,
    accepted: Option<String>,
    auth: Option<String>,
}

impl Address {
    /// The server of a client.
    #[must_use]
    pub fn of(client: &ServerClient) -> Self {
        Self {
            base: client.base_url().to_owned(),
            accepted: client.accepted().map(str::to_owned),
            auth: client.has_key().then(|| client.auth_header()),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Shows a picture from the GPU's memory, where the decoder left it. The decoder has its buffer back
/// once the window's GPU is done with it.
#[cfg(any(target_os = "android", target_os = "linux"))]
fn show_on_gpu(
    screen: &mut Screen<'_>,
    picture: &forge_stream::native::Picture,
) -> Result<(), String> {
    let image = Arc::clone(picture.image().ok_or("the picture is not on the GPU")?);
    #[cfg(target_os = "linux")]
    let shown = forge_app::screen::HardwarePicture {
        planes: image.planes().map(|p| forge_app::screen::HardwarePlane {
            fd: std::os::fd::AsRawFd::as_raw_fd(&p.fd),
            format: p.format,
            modifier: p.modifier,
            offset: p.offset,
            pitch: p.pitch,
        }),
        size: (picture.width, picture.height),
        full_range: picture.full_range(),
        holds: Box::new(image),
    };
    #[cfg(target_os = "android")]
    let shown = forge_app::screen::HardwarePicture {
        buffer: image.buffer(),
        size: (picture.width, picture.height),
        corner: image.corner(),
        full_range: picture.full_range(),
        rgba: false,
        ready: image.ready(),
        give_back: Box::new(move |fence| image.drawn(fence)),
    };
    screen.hardware(shown)
}

/// A WebSocket of the server at `path`, over TLS where the server is `https`, with the same trust
/// as the rest of the app (`server_tls`). Its reads time out ([`READ_TIMEOUT`]), as forge-stream's
/// threads need.
///
/// # Errors
/// It could not connect, or the server refused.
pub fn socket(address: &Address, path: &str) -> Result<Socket, NotIn> {
    let url = format!("{}{path}", address.base);
    let secure = url.starts_with("https://");
    let ws_url = url.replacen("https://", "wss://", 1).replacen("http://", "ws://", 1);
    let said = |e: &dyn std::fmt::Display| NotIn::Said(e.to_string());
    let mut request = ws_url.as_str().into_client_request().map_err(|e| said(&e))?;
    let host = request.uri().host().unwrap_or_default().trim_matches(['[', ']']).to_owned();
    let port = request.uri().port_u16().unwrap_or(if secure { 443 } else { 80 });
    let at = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("{host}: {e}"))?
        .next()
        .ok_or_else(|| format!("{host} has no address"))?;
    let tcp = TcpStream::connect_timeout(&at, Duration::from_secs(8))
        .map_err(|_| NotIn::Said(format!("{host} does not answer")))?;
    let _ = tcp.set_nodelay(true);
    let handle = tcp.try_clone().map_err(|e| said(&e))?;
    let _ = handle.set_read_timeout(Some(ANSWER));
    let mut unknown = None;
    let stream: Box<dyn forge_stream::native::Duplex> = if secure {
        let (config, shown) = crate::server_tls::client_config(address.accepted.as_deref())?;
        unknown = Some(shown);
        let name = rustls::pki_types::ServerName::try_from(host).map_err(|e| said(&e))?;
        let conn = rustls::ClientConnection::new(config, name).map_err(|e| said(&e))?;
        Box::new(rustls::StreamOwned::new(conn, tcp))
    } else {
        Box::new(tcp)
    };
    // A guest who comes by a link has no key.
    if let Some(value) = address.auth.as_ref().and_then(|auth| auth.parse().ok()) {
        request.headers_mut().insert("Authorization", value);
    }
    let (socket, _) = tungstenite::client(request, stream).map_err(|e| {
        if let Some(sha256) = unknown.and_then(|shown| lock(&shown).clone()) {
            return NotIn::Certificate(sha256);
        }
        // The path has the ticket or the invitation, and is not shown.
        NotIn::Said(match e {
            tungstenite::HandshakeError::Failure(tungstenite::Error::Http(answer)) => {
                match answer.status().as_u16() {
                    401 => "The server does not know this device".into(),
                    403 => "You may not come into this room".into(),
                    404 => return NotIn::Gone,
                    429 => "You asked many times. Try again in a minute.".into(),
                    status => format!("The server said no (HTTP {status})"),
                }
            }
            tungstenite::HandshakeError::Failure(e) => e.to_string(),
            tungstenite::HandshakeError::Interrupted(_) => "the server did not answer".into(),
        })
    })?;
    let _ = handle.set_read_timeout(Some(READ_TIMEOUT));
    Ok(socket)
}

/// Extracts `(host, default_port, origin)` from an `Address` base URL, returning `None` if it is
/// neither HTTPS nor loopback (browsers and native clients only pin WebTransport certificate hashes
/// retrieved over an authenticated TLS or localhost connection).
fn wt_target(address: &Address) -> Option<(String, u16, String)> {
    let raw = address.base.trim_end_matches('/');
    let (scheme, rest) = raw.split_once("://")?;
    let authority = rest.split('/').next()?;
    let (host, port) = if authority.starts_with('[') {
        let end = authority.find(']')?;
        let h = &authority[1..end];
        let p = authority[end + 1..].strip_prefix(':').and_then(|s| s.parse::<u16>().ok());
        (h.to_owned(), p)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        (h.to_owned(), p.parse::<u16>().ok())
    } else {
        (authority.to_owned(), None)
    };
    let secure = scheme.eq_ignore_ascii_case("https");
    let local = host.eq_ignore_ascii_case("localhost")
        || host.ends_with(".localhost")
        || host == "127.0.0.1"
        || host == "::1";
    if !secure && !local {
        return None;
    }
    let default_port = port.unwrap_or(if secure { 443 } else { 80 });
    Some((host, default_port, format!("{scheme}://{authority}")))
}

fn wt_post_offer(
    address: &Address,
    path: &str,
) -> Result<Option<forge_stream::native::wt::Offer>, String> {
    let config = ureq::Agent::config_builder()
        .user_agent(format!("emuforge-frontend/{}", env!("CARGO_PKG_VERSION")))
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_global(Some(Duration::from_secs(4)))
        .build();
    let (agent, _) = crate::server_tls::agent(config, address.accepted.as_deref())?;
    let url = format!("{}{path}", address.base.trim_end_matches('/'));
    let mut req = agent.post(&url);
    if let Some(auth) = &address.auth {
        req = req.header("Authorization", auth);
    }
    let mut resp = req.send_empty().map_err(|e| format!("WebTransport offer failed: {e}"))?;
    let status = resp.status().as_u16();
    if status == 204 || status == 404 {
        return Ok(None);
    }
    if !(200..300).contains(&status) {
        return Err(format!("WebTransport offer refused (HTTP {status})"));
    }
    let raw = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("reading WebTransport offer failed: {e}"))?;
    let offer = serde_json::from_str::<forge_stream::native::wt::Offer>(&raw)
        .map_err(|e| format!("invalid WebTransport offer: {e}"))?;
    Ok(Some(offer))
}

/// Runs (and caches per server origin) the UDP smoke test against `probe_path`.
fn probe_webtransport_path(address: &Address, probe_path: &str) -> bool {
    static CACHE: std::sync::OnceLock<Mutex<std::collections::HashMap<String, bool>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    if let Some(&known) = lock(cache).get(&address.base) {
        crate::core_settings::set_stream_webtransport_available(known);
        return known;
    }
    let ok = (|| -> bool {
        let Some((host, default_port, origin)) = wt_target(address) else {
            return false;
        };
        let Ok(Some(offer)) = wt_post_offer(address, probe_path) else {
            return false;
        };
        match forge_stream::native::wt::probe(&host, default_port, &origin, &offer) {
            Ok(()) => {
                log::info!(target: "stream", "WebTransport UDP smoke test passed for {}", address.base);
                true
            }
            Err(e) => {
                log::info!(target: "stream", "WebTransport UDP smoke test failed for {}: {e}", address.base);
                false
            }
        }
    })();
    lock(cache).insert(address.base.clone(), ok);
    crate::core_settings::set_stream_webtransport_available(ok);
    ok
}

/// Runs the UDP smoke test for a room (authenticated via its room ticket).
fn probe_webtransport(address: &Address, room: &str, ticket: &str) -> bool {
    let path = format!("/api/webtransport/probe?room={room}&ticket={ticket}");
    probe_webtransport_path(address, &path)
}

/// Runs the UDP smoke test in the background once the app connects to a WebTransport-capable
/// server so the Streaming menu and first game launch already know UDP is available.
pub fn probe_server_async(address: Address) {
    let _ = std::thread::Builder::new().name("stream-wt-probe".into()).spawn(move || {
        probe_webtransport_path(&address, "/api/webtransport/probe");
    });
}

/// Checks whether the player's persisted profile for `(system, title)` prefers WebTransport.
/// Called after the UDP smoke test has succeeded so cold-start launches and Co-op room joins
/// immediately open on WebTransport without an initial WebSockets hop.
fn saved_wants_webtransport(data_dir: &Path, system: &str, title: &str) -> bool {
    let Some(at) = crate::system(system) else { return false };
    let Some(emu) = crate::SYSTEMS[at].emulator_id() else { return false };
    let store = crate::core_settings::CoreProfileStore::load(data_dir, emu);
    let key = crate::report::slugify_title(title);
    let profile = store.resolve_for_game(&key);
    profile.settings.get("stream_transport").is_some_and(|v| v.eq_ignore_ascii_case("webtransport"))
}

fn open_media(
    address: &Address,
    room: &str,
    ticket: &str,
    want_wt: bool,
) -> Result<MediaLink, String> {
    if want_wt
        && crate::core_settings::stream_webtransport_available()
        && let Some((host, default_port, origin)) = wt_target(address)
    {
        let offer_path = format!("/api/rooms/{room}/webtransport?ticket={ticket}");
        match wt_post_offer(address, &offer_path).and_then(|opt| {
            let offer = opt.ok_or_else(|| "server does not offer WebTransport".to_owned())?;
            forge_stream::native::wt::Client::connect(&host, default_port, &origin, &offer)
        }) {
            Ok(wt) => return Ok(MediaLink::WebTransport(wt)),
            Err(e) => {
                log::warn!(target: "stream", "WebTransport failed, falling back to WebSockets: {e}");
            }
        }
    }
    let ws = socket(address, &format!("/api/rooms/{room}/media?ticket={ticket}"))
        .map_err(String::from)?;
    Ok(MediaLink::from(ws))
}

/// Why someone is not in a room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotIn {
    /// In words for them.
    Said(String),
    /// Nobody vouches for the server's certificate, and they were not asked yet: its SHA-256.
    Certificate(String),
    /// The room is not on the server, or its link is not good.
    Gone,
    /// They did not wait.
    Stopped,
}

impl From<String> for NotIn {
    fn from(why: String) -> Self {
        Self::Said(why)
    }
}

impl From<NotIn> for String {
    fn from(why: NotIn) -> Self {
        match why {
            NotIn::Said(why) => why,
            NotIn::Certificate(_) => "nobody vouches for the server's certificate".into(),
            NotIn::Gone => "The room is not there any more, or the link is an old one".into(),
            NotIn::Stopped => "it was stopped".into(),
        }
    }
}

/// **Someone who comes into a room**, while they wait for its host: what they are told, and
/// whether they still want to.
#[derive(Default)]
pub struct Way {
    says: Mutex<Option<String>>,
    stopped: AtomicBool,
}

impl Way {
    /// What the room says while they wait, once each time.
    pub fn says(&self) -> Option<String> {
        lock(&self.says).take()
    }

    /// They do not wait any longer. The host is not asked any more.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
    }

    /// Whether they stopped.
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }
}

pub(crate) fn timed_out(error: &tungstenite::Error) -> bool {
    matches!(error, tungstenite::Error::Io(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
}

/// The first text that a socket says, within [`ANSWER`].
fn first_text(socket: &mut Socket) -> Result<String, String> {
    let until = Instant::now() + ANSWER;
    while Instant::now() < until {
        match socket.read() {
            Ok(Message::Text(text)) => return Ok(text.as_str().to_owned()),
            Ok(Message::Close(_)) => return Err("the server closed it".into()),
            Ok(_) => {}
            Err(e) if timed_out(&e) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("the server did not answer".into())
}

/// **A room as the app has it**: its socket on a thread of its own.
pub struct RoomLink {
    /// The room's id.
    pub id: String,
    /// What lets this person's sockets in: another one after the connection was lost.
    ticket: Arc<Mutex<String>>,
    address: Address,
    asks: Sender<ToRoom>,
    heard: Receiver<FromRoom>,
    /// The others' cameras and voices.
    media: Arc<crate::room_media::RoomMedia>,
    /// This device's, on their way to the socket.
    outbox: Arc<crate::room_capture::Outbox>,
    open: Arc<AtomicBool>,
    /// Whether the connection is lost, and is tried again.
    lost: Arc<AtomicBool>,
}

/// The threads of [`RoomLink`]s that run.
static LINKS: AtomicUsize = AtomicUsize::new(0);

/// One of [`LINKS`].
struct Link;

impl Link {
    fn new() -> Self {
        LINKS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        LINKS.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Lets the goodbyes to the rooms go out, for half a second at most. For an app that ends: without
/// one, its room takes the connection for lost and waits for it.
pub fn say_goodbyes() {
    let end = Instant::now() + Duration::from_millis(500);
    while LINKS.load(Ordering::Acquire) > 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What opens a room's game again, on another thread.
#[derive(Clone)]
struct Opener {
    id: String,
    ticket: String,
    address: Address,
}

impl RoomLink {
    fn opener(&self) -> Opener {
        Opener {
            id: self.id.clone(),
            ticket: lock(&self.ticket).clone(),
            address: self.address.clone(),
        }
    }

    fn start(
        id: String,
        ticket: String,
        address: Address,
        path: String,
        mut socket: Socket,
        wake: Waker,
    ) -> Self {
        let (asks, to_send) = channel::<ToRoom>();
        let (tell, heard) = channel();
        let wakes = wake.clone();
        let media = Arc::new(crate::room_media::RoomMedia::new(move || wakes.wake()));
        let media_rx = Arc::clone(&media);
        let outbox = Arc::<crate::room_capture::Outbox>::default();
        let to_all = Arc::clone(&outbox);
        let open = Arc::new(AtomicBool::new(true));
        let still = Arc::clone(&open);
        let lost = Arc::new(AtomicBool::new(false));
        let is_lost = Arc::clone(&lost);
        let ticket = Arc::new(Mutex::new(ticket));
        let (from, let_in) = (address.clone(), Arc::clone(&ticket));
        let link = Link::new();
        let _ = std::thread::Builder::new().name("room".into()).spawn(move || {
            let mut people = Vec::new();
            let mut meet = |room: &forge_stream::room::RoomState| {
                media_rx.people(room);
                let now: Vec<u32> = room.members.iter().map(|m| m.id).collect();
                if now.iter().any(|id| !people.contains(id)) {
                    to_all.want_key();
                }
                people = now;
            };
            let mut ended = false;
            let mut why = "The room's connection closed".to_owned();
            while still.load(Ordering::Acquire) {
                for ask in to_send.try_iter() {
                    let _ = socket.send(Message::text(ask.to_text()));
                }
                while let Some(frame) = to_all.take() {
                    let _ = socket.send(Message::binary(frame));
                }
                match socket.read() {
                    Ok(Message::Text(text)) => {
                        if let Some(said) = FromRoom::parse(text.as_str()) {
                            if let FromRoom::State { room } = &said {
                                meet(room);
                            }
                            ended |= matches!(said, FromRoom::Ended { .. });
                            let _ = tell.send(said);
                            wake.wake();
                        }
                    }
                    Ok(Message::Binary(bytes)) => {
                        if media_rx.on_binary(&bytes) {
                            wake.wake();
                        }
                    }
                    Err(e) if timed_out(&e) => {}
                    Ok(Message::Close(_)) | Err(_) if !ended => {
                        log::info!(target: "server", "the room's connection was lost");
                        is_lost.store(true, Ordering::Release);
                        wake.wake();
                        let back = crate::room_again::again(&from, &path, &still);
                        is_lost.store(false, Ordering::Release);
                        let (back, welcome) = match back {
                            Ok(back) => back,
                            Err(e) => {
                                why = e;
                                break;
                            }
                        };
                        log::info!(target: "server", "back in the room");
                        if let FromRoom::Welcome { ticket, room, .. } = &welcome {
                            lock(&let_in).clone_from(ticket);
                            meet(room);
                        }
                        socket = back;
                        let _ = tell.send(welcome);
                        wake.wake();
                    }
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            still.store(false, Ordering::Release);
            // What the room itself said about its end stays.
            if !ended {
                let _ = tell.send(FromRoom::Ended { reason: why });
            }
            wake.wake();
            let _ = socket.close(None);
            let _ = socket.flush();
            drop(link);
        });
        Self { id, ticket, address, asks, heard, media, outbox, open, lost }
    }

    /// What the room said since the last call.
    #[must_use]
    pub fn heard(&self) -> Vec<FromRoom> {
        self.heard.try_iter().collect()
    }

    /// Asks something of the room.
    pub fn ask(&self, ask: ToRoom) {
        let _ = self.asks.send(ask);
    }

    /// Opens the room's game as it is now: the game's socket, what it said first, and the stream's.
    ///
    /// # Errors
    /// A socket could not be opened, or the game said nothing.
    pub fn open_game(&self, want_wt: bool) -> Result<Opened, String> {
        self.opener().open_game(want_wt)
    }
}

/// The shape of a streamed game's picture and the controller that it reads, as a game that plays
/// here has them from its core.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    square: f64,
    preferred: Option<f64>,
    controller: Option<String>,
}

impl Look {
    fn of(shape: &forge_stream::game::Shape) -> Self {
        let controller = shape.controller.clone();
        if shape.square > 0.0 {
            return Self { square: shape.square, preferred: shape.preferred, controller };
        }
        // An older server says only how the picture is to be shown.
        let shown = Some(shape.shape).filter(|s| *s > 0.0);
        Self { square: shown.unwrap_or(4.0 / 3.0), preferred: shown, controller }
    }
}

impl Opener {
    fn open_game(&self, want_wt: bool) -> Result<Opened, String> {
        let (room, ticket) = (&self.id, &self.ticket);
        let mut game = socket(&self.address, &format!("/api/rooms/{room}/game?ticket={ticket}"))?;
        let hello = first_text(&mut game)?;
        let Some(FromGame::Hello { hello, info, shape, hardware }) = FromGame::parse(&hello) else {
            return Err("the game did not say what it is".into());
        };
        let media = open_media(&self.address, room, ticket, want_wt)?;
        let encoding =
            Encoding { encoder: shape.encoder.clone(), hardware, zero_copy: shape.zero_copy };
        Ok(Opened { media, game, hello, info, look: Look::of(&shape), encoding })
    }
}

impl Drop for RoomLink {
    fn drop(&mut self) {
        self.open.store(false, Ordering::Release);
    }
}

/// A room's game, opened.
pub struct Opened {
    media: MediaLink,
    game: Socket,
    /// The core's `hello`.
    pub hello: Value,
    /// The game's `info`.
    pub info: Value,
    /// The picture's width for its height.
    pub look: Look,
    /// How the server encodes the stream.
    pub encoding: Encoding,
}

/// How the server encodes a stream, as its game said.
#[derive(Clone, Debug, Default)]
pub struct Encoding {
    /// The encoder.
    pub encoder: String,
    /// Whether it runs on the GPU.
    pub hardware: bool,
    /// Whether frames reach it without a copy.
    pub zero_copy: bool,
}

/// What [`open`] made ready, for the window's thread.
pub struct Prepared {
    /// The room.
    pub link: RoomLink,
    /// What the room said first.
    pub welcome: FromRoom,
    /// The game.
    pub opened: Opened,
    /// The game's name.
    pub title: String,
    /// Its file's name on the server, which says what kind of game it is.
    pub file: String,
}

/// What a player chose to play on the server.
#[derive(Clone, Debug)]
pub struct Ask {
    /// The game's id on the server.
    pub game_id: String,
    /// Its name.
    pub title: String,
    /// Its file's name on the server.
    pub file: String,
    /// Whether every profile of the server sees the room (Co-op).
    pub listed: bool,
    /// The stream's settings, by their ids.
    pub stream_settings: serde_json::Map<String, Value>,
}

/// **Opens a game on the server**, in a room that this device hosts: the room, its socket, and the
/// game's sockets. It is run off the window's thread; `wake` wakes the window when the room says
/// something later.
///
/// # Errors
/// What went wrong, in words for the player.
pub fn open(client: &ServerClient, ask: &Ask, wake: Waker) -> Result<Prepared, String> {
    open_with_data(client, ask, None, wake)
}

/// Like [`open`], also checking persisted per-core/per-game `stream_transport` preferences under
/// `data_dir` once the server's UDP smoke test succeeds.
///
/// # Errors
/// What went wrong, in words for the player.
pub fn open_with_data(
    client: &ServerClient,
    ask: &Ask,
    data_dir: Option<&Path>,
    wake: Waker,
) -> Result<Prepared, String> {
    let want_wt = ask
        .stream_settings
        .get("stream_transport")
        .and_then(Value::as_str)
        .is_some_and(|v| v.eq_ignore_ascii_case("webtransport"));
    let opened = client.open_room(&ask.game_id, ask.listed, &ask.stream_settings)?;
    let room = opened["room"].as_str().ok_or("the server opened no room")?.to_owned();
    let way = Way::default();
    let mut prepared = join_with_transport(
        &Address::of(client),
        &room,
        None,
        None,
        &ask.title,
        data_dir,
        wake,
        &way,
        want_wt,
    )?;
    prepared.file.clone_from(&ask.file);
    Ok(prepared)
}

/// **Comes into a room**: by a link's invitation, or as its host or a profile of the server.
///
/// # Errors
/// They are not in, and why.
pub fn join(
    address: &Address,
    room: &str,
    invite: Option<&str>,
    wants: Option<Role>,
    title: &str,
    wake: Waker,
    way: &Way,
) -> Result<Prepared, NotIn> {
    join_with_data(address, room, invite, wants, title, None, wake, way)
}

/// Like [`join`], honoring the player's saved `stream_transport` preference under `data_dir` once
/// the UDP smoke test passes.
///
/// # Errors
/// They are not in, and why.
#[allow(clippy::too_many_arguments)]
pub fn join_with_data(
    address: &Address,
    room: &str,
    invite: Option<&str>,
    wants: Option<Role>,
    title: &str,
    data_dir: Option<&Path>,
    wake: Waker,
    way: &Way,
) -> Result<Prepared, NotIn> {
    join_with_transport(address, room, invite, wants, title, data_dir, wake, way, false)
}

#[allow(clippy::too_many_arguments)]
fn join_with_transport(
    address: &Address,
    room: &str,
    invite: Option<&str>,
    wants: Option<Role>,
    title: &str,
    data_dir: Option<&Path>,
    wake: Waker,
    way: &Way,
    want_wt: bool,
) -> Result<Prepared, NotIn> {
    let invite = invite.map_or_else(String::new, |token| format!("&invite={token}"));
    let wants = match wants {
        Some(Role::Player) => "&wants=player",
        Some(Role::Viewer) => "&wants=viewer",
        _ => "",
    };
    // Without what they want they come back as what they were let in as, and nobody is asked again.
    let back = format!("/api/rooms/{room}/ws?client=app{invite}");
    let mut socket = socket(address, &format!("{back}{wants}"))?;
    let mut waiting = false;
    let deadline = Instant::now() + ANSWER;
    let said = |why: &str| NotIn::Said(why.to_owned());
    let welcome = loop {
        if way.stopped() {
            // The host's question goes with the socket.
            let _ = socket.close(None);
            let _ = socket.flush();
            return Err(NotIn::Stopped);
        }
        let text = match socket.read() {
            Ok(Message::Text(text)) => text.as_str().to_owned(),
            Ok(Message::Close(_)) => return Err(said("The server closed the connection")),
            Ok(_) => continue,
            Err(e) if timed_out(&e) => {
                if !waiting && Instant::now() >= deadline {
                    return Err(said("The server did not answer"));
                }
                continue;
            }
            Err(e) => {
                log::info!(target: "server", "coming into a room: {e}");
                return Err(said("The connection to the server was lost"));
            }
        };
        match FromRoom::parse(&text) {
            Some(FromRoom::Waiting { text }) => {
                waiting = true;
                *lock(&way.says) = Some(text);
                wake.wake();
            }
            Some(FromRoom::Ended { reason }) => return Err(NotIn::Said(reason)),
            Some(other) => break other,
            None => return Err(said("The room did not let you in")),
        }
    };
    let FromRoom::Welcome { ticket, room: state, .. } = &welcome else {
        return Err(said("The room did not let you in"));
    };
    let title =
        if state.game.title.is_empty() { title.to_owned() } else { state.game.title.clone() };
    if state.webtransport {
        probe_webtransport(address, room, ticket);
    } else {
        crate::core_settings::set_stream_webtransport_available(false);
    }
    let effective_wt = want_wt
        || (crate::core_settings::stream_webtransport_available()
            && data_dir
                .is_some_and(|dir| saved_wants_webtransport(dir, &state.game.system, &title)));
    let link =
        RoomLink::start(room.to_owned(), ticket.clone(), address.clone(), back, socket, wake);
    let opened = link.open_game(effective_wt)?;
    let file = title.clone();
    Ok(Prepared { link, welcome, opened, title, file })
}

/// The encoder of a stream that this device does not decode, and whether it is 4:4:4.
type Refused = Option<(&'static str, bool)>;

/// **The game that plays from the server**, as both the app's library and its console have it.
pub struct Playing {
    stream: Mutex<Option<Stream>>,
    sound: Arc<Mutex<Option<SoundFeed>>>,
    /// The room's chime for a line of chat, mixed into the stream's sound after its volume, so
    /// that a stream turned off still chimes ([`Playing::chime`]).
    chimes: Arc<Mutex<crate::chime::Chimes>>,
    /// The others' cameras and voices, whose sound has an output of its own: a game that is
    /// muted, held by its menu or changed leaves the people audible.
    media: Arc<crate::room_media::RoomMedia>,
    /// This device's camera and voice, on their way to the room.
    outbox: Arc<crate::room_capture::Outbox>,
    waker: Arc<Mutex<Option<Waker>>>,
    /// Whether this device hosts the room.
    pub hosting: bool,
    /// How many people are in the room, for whether the menu holds the game.
    pub people: AtomicUsize,
    /// Why it cannot go on, once that is so.
    ended: Mutex<Option<String>>,
    look: Mutex<Look>,
    title: String,
    id: String,
    /// The room, which the console watches as it runs.
    link: Mutex<Option<RoomLink>>,
    /// What the room said, for the menu.
    told: Mutex<Vec<FromRoom>>,
    /// The room as it is now, and what it said for the bar, with the words to show.
    room: Mutex<Option<crate::room_menu::RoomView>>,
    bar_told: Mutex<Vec<(FromRoom, Option<String>)>>,
    /// The room's game that plays now.
    generation: std::sync::atomic::AtomicU32,
    /// How many streams there were: a game changes, and a connection is lost.
    streams: std::sync::atomic::AtomicU32,
    /// Whether the game is held for this device's menu.
    held: AtomicBool,
    /// Itself, for the threads that open the room's next game.
    me: std::sync::Weak<Playing>,
    /// The emulator of the game, whose settings a setting's place names.
    emulator: Mutex<Option<&'static forge_app::standalone::Emulator>>,
    /// The stream's volume, from 0 to 1, as `f32` bits.
    volume: std::sync::atomic::AtomicU32,
    /// The volume before the sound was turned off, as `f32` bits.
    volume_before: std::sync::atomic::AtomicU32,
    /// The server, for what goes by its API: the room's states.
    server: Mutex<Option<(String, String)>>,
    /// Whether this account permits syncing savestates with the server.
    allow_save_sync: AtomicBool,
    /// What the stats overlay shows, and what the server said of the stream last.
    stats: Mutex<(crate::stream_hud::Mode, Option<forge_stream::game::Stats>, Option<f64>)>,
    /// How the server encodes the stream.
    encoding: Mutex<Encoding>,
    /// What the room was told that this device decodes, and the stream's format where it does not.
    decodes: Mutex<Option<(forge_stream::caps::Decodes, Refused)>>,
    /// The transport last reported to the room (`"webtransport"` or `"websockets"`).
    transport_told: Mutex<Option<&'static str>>,
    /// Whether this device currently prefers WebTransport when reopening a game.
    prefer_wt: AtomicBool,
    /// The sticks the game reads, from its `info`: its controls have their directions.
    axes: Mutex<&'static [forge_app::standalone::Axis]>,
    /// Its buttons that say how far they are pressed.
    analog: Mutex<&'static [usize]>,
    /// Those of the game that this was opened with. A room can go on to another core's.
    first_analog: std::sync::OnceLock<&'static [usize]>,
    /// The times between the last pictures shown, in milliseconds, and when the last came.
    frametimes: Mutex<(std::collections::VecDeque<f32>, Option<Instant>)>,
}

impl Playing {
    /// A game that a room plays, ready to start.
    #[must_use]
    pub fn new(
        prepared: Opened,
        link: RoomLink,
        title: String,
        id: String,
        hosting: bool,
    ) -> Arc<Self> {
        let media = Arc::clone(&link.media);
        let outbox = Arc::clone(&link.outbox);
        let initial_wt = matches!(prepared.media, MediaLink::WebTransport(_));
        let playing = Arc::new_cyclic(|me| Self {
            stream: Mutex::new(None),
            sound: Arc::default(),
            chimes: Arc::new(Mutex::new(crate::chime::Chimes::new(
                forge_stream::native::SOUND_RATE,
            ))),
            media,
            outbox,
            waker: Arc::default(),
            hosting,
            people: AtomicUsize::new(1),
            ended: Mutex::new(None),
            look: Mutex::new(prepared.look.clone()),
            title,
            id,
            link: Mutex::new(Some(link)),
            told: Mutex::new(Vec::new()),
            room: Mutex::new(None),
            bar_told: Mutex::new(Vec::new()),
            generation: std::sync::atomic::AtomicU32::new(1),
            streams: std::sync::atomic::AtomicU32::new(0),
            held: AtomicBool::new(false),
            me: me.clone(),
            emulator: Mutex::new(None),
            volume: std::sync::atomic::AtomicU32::new(1.0f32.to_bits()),
            volume_before: std::sync::atomic::AtomicU32::new(1.0f32.to_bits()),
            server: Mutex::new(None),
            allow_save_sync: AtomicBool::new(true),
            stats: Mutex::new((crate::stream_hud::Mode::Off, None, None)),
            encoding: Mutex::new(Encoding::default()),
            decodes: Mutex::new(None),
            transport_told: Mutex::new(None),
            prefer_wt: AtomicBool::new(initial_wt),
            axes: Mutex::new(&[]),
            analog: Mutex::new(&[]),
            first_analog: std::sync::OnceLock::new(),
            frametimes: Mutex::new((std::collections::VecDeque::new(), None)),
        });
        playing.swap(prepared);
        playing
    }

    /// Plays the room's next game on the same window, in place of the last.
    pub fn swap(&self, opened: Opened) {
        let sound = Arc::clone(&self.sound);
        let chimes = Arc::clone(&self.chimes);
        // Weak: the stream lives in this game, which a strong one would never let go.
        let volume = self.me.clone();
        let mut cushion = Cushion::default();
        let waker = Arc::clone(&self.waker);
        // The system's decoder where there is a good one, with openh264 to take over. It opens on the
        // stream's own thread.
        let decoder = match Auto::for_gpu() {
            Ok(decoder) => decoder,
            Err(e) => return self.end(format!("No video decoder: {e}")),
        };
        let hooks = Hooks {
            picture: Box::new(move || {
                if let Some(waker) = lock(&waker).as_ref() {
                    waker.wake();
                }
            }),
            sound: Box::new(move |pcm| {
                let gain = volume
                    .upgrade()
                    .map_or(1.0, |p| f32::from_bits(p.volume.load(Ordering::Relaxed)));
                let mut chimes = lock(&chimes);
                if let Some(feed) = lock(&sound).as_ref() {
                    if (gain - 1.0).abs() < f32::EPSILON && !chimes.ringing() {
                        // Nothing to mix in, but the chimes hear that the stream's sound goes out.
                        chimes.mix(&mut []);
                        cushion.push(feed, pcm);
                    } else {
                        let mut out: Vec<i16> =
                            pcm.iter().map(|&s| (f32::from(s) * gain) as i16).collect();
                        chimes.mix(&mut out);
                        cushion.push(feed, &out);
                    }
                }
            }),
            decoder: Box::new(decoder),
        };
        *lock(&self.look) = opened.look;
        *lock(&self.encoding) = opened.encoding;
        if let Some(axes) = forge_app::mirror::axes(&opened.info) {
            *lock(&self.axes) = axes;
        }
        *lock(&self.analog) = forge_app::mirror::analog(&opened.hello, &opened.info);
        let stream = Stream::start(opened.media, opened.game, hooks);
        if lock(&self.stats).0 != crate::stream_hud::Mode::Off {
            stream.send(&ToGame::Stats { on: true });
        }
        if self.hosting && self.streams.load(Ordering::Acquire) > 0 {
            // It was not heard while there was no stream.
            stream.send(&pause(self.held.load(Ordering::Acquire)));
        }
        *lock(&self.stream) = Some(stream);
        self.streams.fetch_add(1, Ordering::AcqRel);
    }

    /// Tells the room what this device decodes, so that everyone sees who has no picture, and tells it
    /// again when that changed: it was found out only now, or the stream's format gives no picture
    /// here. The host's own stream goes on in a format that does.
    fn tell_decodes(&self) {
        use forge_stream::caps::{encoder_named, format_named};
        let plays = crate::core_settings::stream_decodes();
        let refused = lock(&self.stream).as_ref().and_then(|stream| stream.measured().refused);
        let refused = refused.map(|(codec, full)| (encoder_named(codec.name()), full));
        let now = (plays, refused);
        if lock(&self.decodes).replace(now) == Some(now) {
            return;
        }
        if let Some((encoder, full_color)) = refused.filter(|_| self.hosting) {
            let left = plays.without(encoder);
            let (id, value) = if full_color {
                ("stream_fullcolor", "0")
            } else {
                ("stream_encoder", left.encoder(encoder))
            };
            crate::room_menu::RoomPort::stream_setting(self, id, value);
        }
        let plays = plays.encoders().into_iter().map(str::to_owned).collect();
        let stuck = refused.map(|(encoder, full_color)| format_named(encoder, full_color));
        crate::room_menu::RoomPort::ask(self, ToRoom::Decodes { plays, stuck });
    }

    /// Tells the room which media transport this device is currently using so the host sees when
    /// a participant fell back to WebSockets.
    fn tell_transport(&self) {
        let active =
            lock(&self.stream).as_ref().map(|s| s.measured().transport).filter(|t| !t.is_empty());
        let Some(active) = active else { return };
        if lock(&self.transport_told).replace(active) == Some(active) {
            return;
        }
        crate::room_menu::RoomPort::ask(self, ToRoom::Transport { transport: active.to_owned() });
    }

    /// What the room said since the last look: the people, a new game to open in place of this one,
    /// or its end. All of it goes on to the menu ([`crate::room_menu::RoomPort`]).
    fn watch_room(&self) {
        self.tell_decodes();
        self.tell_transport();
        let heard = match lock(&self.link).as_ref() {
            Some(link) => link.heard(),
            None => return,
        };
        for message in heard {
            match &message {
                FromRoom::State { room } => {
                    self.people.store(room.members.len(), Ordering::Relaxed);
                    let now = room.game.generation;
                    if self.generation.swap(now, Ordering::AcqRel) != now
                        && let Some(opener) = lock(&self.link).as_ref().map(RoomLink::opener)
                    {
                        let Some(playing) = self.me.upgrade() else { continue };
                        let title = room.game.title.clone();
                        let want_wt = self.prefer_wt.load(Ordering::Acquire);
                        let _ = std::thread::Builder::new().name("room-game".into()).spawn(move || {
                            match opener.open_game(want_wt) {
                                Ok(opened) => {
                                    log::info!(target: "server", "the room plays {title} (game {now})");
                                    playing.swap(opened);
                                }
                                Err(e) => playing.end(format!("The next game did not open: {e}")),
                            }
                        });
                    }
                }
                // Only after the connection was lost: the first one is read before the game opens.
                FromRoom::Welcome { room, .. } => {
                    self.people.store(room.members.len(), Ordering::Relaxed);
                    // It knows nothing of this device any more.
                    *lock(&self.decodes) = None;
                    *lock(&self.transport_told) = None;
                    self.generation.store(room.game.generation, Ordering::Release);
                    self.reload();
                }
                FromRoom::Ended { reason } => self.end(reason.clone()),
                FromRoom::Chat(_)
                | FromRoom::Notice { .. }
                | FromRoom::Waiting { .. }
                | FromRoom::Links { .. }
                | FromRoom::Knocks { .. } => {}
            }
            let words = lock(&self.room).as_mut().and_then(|room| room.hear(message.clone()));
            lock(&self.bar_told).push((message.clone(), words));
            lock(&self.told).push(message);
        }
    }

    /// Opens the room's game again, in place of the stream that plays.
    pub fn reload(&self) {
        let Some(opener) = lock(&self.link).as_ref().map(RoomLink::opener) else { return };
        let Some(playing) = self.me.upgrade() else { return };
        let want_wt = self.prefer_wt.load(Ordering::Acquire);
        let _ = std::thread::Builder::new().name("room-game".into()).spawn(move || {
            match opener.open_game(want_wt) {
                Ok(opened) => playing.swap(opened),
                Err(e) => log::warn!(target: "server", "the stream did not open again: {e}"),
            }
        });
    }

    /// **Rings the room's chime** (a line of chat from someone else): it is mixed into the
    /// stream's sound as that goes out, or, when no sound comes from the stream, played alone.
    /// With no sound output open it is not heard.
    pub fn chime(&self) {
        let mut chimes = lock(&self.chimes);
        chimes.ring();
        if chimes.quiet(forge_app::clock::Instant::now()) {
            let rest = chimes.take();
            if let Some(feed) = lock(&self.sound).as_ref() {
                feed.push(&rest);
            }
        }
    }

    /// The room as its welcome had it.
    pub fn set_room(&self, room: Option<crate::room_menu::RoomView>) {
        *lock(&self.room) = room;
    }

    /// The room as it is now.
    #[must_use]
    pub fn room(&self) -> Option<crate::room_menu::RoomView> {
        lock(&self.room).clone()
    }

    /// The server that the room is on, by its address and this device's key, for its states.
    pub fn set_server(&self, url: &str, key: &str) {
        *lock(&self.server) = Some((url.to_owned(), key.to_owned()));
    }

    /// Whether the active server account permits syncing savestates with the server.
    pub fn set_save_sync(&self, allow: bool) {
        self.allow_save_sync.store(allow, Ordering::Release);
    }

    fn client(&self) -> Result<ServerClient, String> {
        let (url, key) = lock(&self.server).clone().ok_or("no server")?;
        Ok(ServerClient::new(&url, &key))
    }

    fn room_id(&self) -> Option<String> {
        lock(&self.link).as_ref().map(|link| link.id.clone())
    }

    /// The stream's figures for an overlay, once a second: the server's, and this device's.
    #[must_use]
    pub fn figures(&self) -> Option<Figures> {
        let (mode, server, rtt) = lock(&self.stats).clone();
        if mode == crate::stream_hud::Mode::Off {
            return None;
        }
        let measured = lock(&self.stream).as_ref().map(Stream::measured).unwrap_or_default();
        let encoding = lock(&self.encoding).clone();
        Some(Figures { mode, server, rtt_ms: rtt, measured, encoding })
    }

    /// The game cannot go on, and why: the menu says so.
    pub fn end(&self, why: impl Into<String>) {
        lock(&self.ended).get_or_insert_with(|| why.into());
    }

    fn send(&self, message: &ToGame) {
        if let Some(stream) = lock(&self.stream).as_ref() {
            stream.send(message);
        }
    }

    /// The core that plays it, from the `hello` of its game.
    ///
    /// # Errors
    /// The `hello` is not a core's.
    pub fn core(self: &Arc<Self>, hello: &Value) -> Result<Core, String> {
        let emulator = forge_app::mirror::emulator(hello)?;
        *lock(&self.emulator) = Some(emulator);
        // A core is kept for as long as the program runs; its game is not.
        let loader: &'static Loader = Box::leak(Box::new(Loader(Arc::downgrade(self))));
        Ok(Core { emulator, opens: Opens::Loaded(loader) })
    }
}

/// What an overlay shows of a stream.
#[derive(Clone, Debug, Default)]
pub struct Figures {
    /// How much the overlay shows.
    pub mode: crate::stream_hud::Mode,
    /// How the server encodes the stream.
    pub encoding: Encoding,
    /// What the server said of it last.
    pub server: Option<forge_stream::game::Stats>,
    /// The round trip to the game, in milliseconds.
    pub rtt_ms: Option<f64>,
    /// What this device measured.
    pub measured: forge_stream::native::Measured,
}

impl crate::room_menu::RoomPort for Playing {
    fn heard(&self) -> Vec<FromRoom> {
        // The game is held while the menu is open, and its console does not look then.
        self.watch_room();
        std::mem::take(&mut *lock(&self.told))
    }

    fn ask(&self, ask: ToRoom) {
        if let Some(link) = lock(&self.link).as_ref() {
            link.ask(ask);
        }
    }

    fn copy(&self, text: &str) -> bool {
        forge_app::shell::write_clipboard(text)
    }

    fn stream_setting(&self, id: &str, value: &str) {
        let message = match id {
            "stream_scale" => ToGame::Scale { value: value.to_owned() },
            "stream_bitrate" => ToGame::Bitrate { value: value.to_owned() },
            "stream_volume" => {
                let percent = value.trim_end_matches('%').trim().parse::<f32>().unwrap_or(100.0);
                self.volume.store((percent / 100.0).clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
                return;
            }
            "stream_stats_overlay" => {
                let mode = crate::stream_hud::Mode::parse(value);
                lock(&self.stats).0 = mode;
                ToGame::Stats { on: mode != crate::stream_hud::Mode::Off }
            }
            "stream_transport" => {
                let want_wt = value.eq_ignore_ascii_case("webtransport");
                self.prefer_wt.store(want_wt, Ordering::Release);
                let Some(opener) = lock(&self.link).as_ref().map(RoomLink::opener) else { return };
                let Some(playing) = self.me.upgrade() else { return };
                let _ = std::thread::Builder::new().name("stream-swap-transport".into()).spawn(
                    move || match open_media(&opener.address, &opener.id, &opener.ticket, want_wt) {
                        Ok(next) => {
                            let active = next.name();
                            if let Some(stream) = lock(&playing.stream).as_ref() {
                                stream.swap_media(next);
                                *lock(&playing.transport_told) = Some(active);
                                crate::room_menu::RoomPort::ask(
                                    &*playing,
                                    ToRoom::Transport { transport: active.to_owned() },
                                );
                            }
                        }
                        Err(e) => {
                            log::warn!(target: "stream", "transport switch failed: {e}");
                        }
                    },
                );
                return;
            }
            "stream_antialiasing" => return,
            _ => ToGame::Stream { id: id.to_owned(), value: value.to_owned() },
        };
        self.send(&message);
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        if self.hosting {
            self.send(&ToGame::Quit);
        }
    }
}

struct Loader(std::sync::Weak<Playing>);

impl LoadPaths for Loader {
    fn elsewhere(&self) -> bool {
        true
    }

    fn load(&self, _path: &Path, start: &Start) -> Result<Box<dyn Console>, String> {
        let playing = self.0.upgrade().ok_or("the game on the server ended")?;
        *lock(&playing.waker) = Some(start.waker());
        let analog = *playing.first_analog.get_or_init(|| *lock(&playing.analog));
        Ok(Box::new(StreamConsole {
            playing,
            analog,
            held: [None; PLAYERS],
            view: None,
            stream: 0,
            pinged: Instant::now(),
        }))
    }
}

/// **The console of a game that plays from the server.** It runs by itself: its pictures come
/// from the stream, and what each player holds goes to the game.
struct StreamConsole {
    playing: Arc<Playing>,
    held: [Option<Input>; PLAYERS],
    view: Option<(u32, u32)>,
    /// Which stream was told what is held and how large the picture is shown.
    stream: u32,
    /// When the last ping went.
    pinged: Instant,
    /// Its buttons that say how far they are pressed ([`Playing::first_analog`]).
    analog: &'static [usize],
}

impl Console for StreamConsole {
    fn data(&self) -> Vec<u8> {
        Vec::new()
    }

    fn game_id(&self) -> Option<String> {
        Some(self.playing.id.clone())
    }

    fn about(&self) -> (&'static str, String) {
        ("STREAM", format!("{}, from the server", self.playing.title))
    }

    fn title(&self) -> Option<String> {
        Some(self.playing.title.clone())
    }

    fn pace(&self) -> Pace {
        Pace::Own
    }

    fn step(&mut self, input: &[Input; PLAYERS]) -> Result<(), String> {
        self.playing.watch_room();
        if let Some(why) = lock(&self.playing.ended).clone() {
            return Err(why);
        }
        // Another stream knows nothing of what this device held, nor of its screen.
        let stream = self.playing.streams.load(Ordering::Acquire);
        if self.stream != stream {
            (self.stream, self.held, self.view) = (stream, [None; PLAYERS], None);
        }
        if let Some(stream) = lock(&self.playing.stream).as_ref() {
            for event in stream.events() {
                match event {
                    FromGame::Shape(shape) => {
                        *lock(&self.playing.look) = Look::of(&shape);
                        let mut encoding = lock(&self.playing.encoding);
                        if !shape.encoder.is_empty() {
                            encoding.encoder = shape.encoder;
                        }
                        encoding.zero_copy = shape.zero_copy;
                    }
                    FromGame::Stats(stats) => lock(&self.playing.stats).1 = Some(stats),
                    FromGame::Pong { .. } => {
                        lock(&self.playing.stats).2 = stream.measured().rtt_ms;
                    }
                    _ => {}
                }
            }
            if lock(&self.playing.stats).0 != crate::stream_hud::Mode::Off
                && self.pinged.elapsed() >= Duration::from_secs(1)
            {
                self.pinged = Instant::now();
                stream.send(&ToGame::Ping { at: forge_stream::native::ping_now() });
            }
            let same = *lock(&self.playing.analog) == self.analog;
            for (player, now) in input.iter().enumerate() {
                if self.held[player].is_some_and(|before| before == *now) {
                    continue;
                }
                self.held[player] = Some(*now);
                stream.send(&ToGame::Input {
                    player,
                    buttons: now.buttons,
                    axes: now.axes,
                    pressure: if same { now.pressure.to_vec() } else { Vec::new() },
                    triggers: None,
                });
            }
        }
        Ok(())
    }

    fn run(&mut self, running: bool) {
        if running && let Some(waker) = lock(&self.playing.waker).as_ref() {
            waker.wake();
        }
        let alone = self.playing.people.load(Ordering::Relaxed) <= 1;
        let held = self.playing.held.load(Ordering::Acquire);
        if !self.playing.hosting || (!running && !alone) || (running && !held) {
            return;
        }
        self.playing.held.store(!running, Ordering::Release);
        self.playing.send(&pause(!running));
    }

    fn sound_feed(&mut self, feed: SoundFeed) {
        self.playing.media.set_audible();
        *lock(&self.playing.sound) = Some(feed);
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        if let Some(view) = screen.viewport()
            && self.view != Some(view)
            && self.playing.hosting
        {
            self.view = Some(view);
            self.playing.send(&ToGame::View { width: view.0, height: view.1, pixel_ratio: 1.0 });
        }
        // It stays with the stream until the system gives a window ([`Self::run`] wakes for it then).
        #[cfg(target_os = "android")]
        if !screen.has_window() {
            return Ok(());
        }
        let picture = lock(&self.playing.stream).as_ref().and_then(Stream::picture);
        if let Some(picture) = picture {
            let now = Instant::now();
            let mut frametimes = lock(&self.playing.frametimes);
            if let Some(last) = frametimes.1.replace(now) {
                let ms = now.duration_since(last).as_secs_f32() * 1000.0;
                if ms > 0.5 && ms < 250.0 {
                    frametimes.0.push_back(ms);
                    if frametimes.0.len() > crate::stream_hud::SAMPLES {
                        frametimes.0.pop_front();
                    }
                }
            }
            drop(frametimes);
            #[cfg(any(target_os = "android", target_os = "linux"))]
            if picture.image().is_some() {
                if let Err(why) = show_on_gpu(screen, &picture) {
                    log::warn!(target: "stream", "pictures go through memory: {why}");
                    if let Some(stream) = lock(&self.playing.stream).as_ref() {
                        stream.in_memory();
                    }
                }
                return Ok(());
            }
            let into = screen.pixels(picture.width, picture.height);
            picture.to_rgba(into);
        }
        Ok(())
    }

    fn square(&self) -> f64 {
        lock(&self.playing.look).square
    }

    fn preferred_shape(&self) -> Option<f64> {
        lock(&self.playing.look).preferred
    }

    fn controller(&self) -> Option<String> {
        lock(&self.playing.look).controller.clone()
    }

    fn axes(&self) -> &'static [forge_app::standalone::Axis] {
        *lock(&self.playing.axes)
    }

    fn analog(&self) -> &'static [usize] {
        self.analog
    }

    fn sound(&self) -> &[i16] {
        &[]
    }

    fn sound_rate(&self) -> f64 {
        f64::from(forge_stream::native::SOUND_RATE)
    }

    fn frame_rate(&self) -> f64 {
        60.0
    }

    fn set(&mut self, setting: usize, value: i32) {
        let Some(emulator) = *lock(&self.playing.emulator) else { return };
        let Some(id) = emulator.settings.get(setting).map(|s| s.name) else { return };
        let call = serde_json::json!({ "call": "set", "setting": id, "value": value });
        self.playing.send(&ToGame::Control { id: Value::from(setting), call });
    }

    fn save(&mut self) -> Result<Vec<u8>, String> {
        if !self.playing.hosting {
            return Err("The host keeps the game's states".into());
        }
        if !self.playing.allow_save_sync.load(Ordering::Acquire) {
            return Err("Save sync is disabled for this account".into());
        }
        let room = self.playing.room_id().ok_or("the room is gone")?;
        self.playing.client()?.room_state(&room)
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        if !self.playing.hosting {
            return Err("The host keeps the game's states".into());
        }
        if !self.playing.allow_save_sync.load(Ordering::Acquire) {
            return Err("Save sync is disabled for this account".into());
        }
        let room = self.playing.room_id().ok_or("the room is gone")?;
        self.playing.client()?.load_room_state(&room, state)
    }

    fn battery(&self) -> Option<&[u8]> {
        None
    }
}

/// Holds the game, or lets it go on.
fn pause(on: bool) -> ToGame {
    let call = serde_json::json!({ "call": if on { "pause" } else { "resume" } });
    ToGame::Control { id: Value::from(0), call }
}

/// Whether someone is the host in a room's welcome.
#[must_use]
pub fn hosting(welcome: &FromRoom) -> bool {
    matches!(welcome, FromRoom::Welcome { links: Some(_), .. })
        || matches!(welcome, FromRoom::Welcome { you, room, .. } if room.member(*you).is_some_and(|m| m.role == Role::Host))
}

/// **The stream's sound cushion**, as Selkies' player keeps one: packets come from the server in
/// lumps (behind the video they share the socket with), and the device takes sound at a steady
/// rate. After the device ran dry, what comes is held until the target depth is there and then
/// given at once; each time it ran dry on a late packet the target deepens a step, and a long clean
/// stretch takes a step back. Depths are in frames of sound at the stream's 48 kHz.
struct Cushion {
    held: Vec<i16>,
    priming: bool,
    target: usize,
    clean_since: Instant,
}

impl Cushion {
    /// Two packets of 20 ms, as Selkies' floor.
    const LEAST: usize = 1920;
    /// 80 ms at most.
    const MOST: usize = 3840;
    /// 5 ms.
    const STEP: usize = 240;
    /// How long without running dry before the target takes a step back.
    const CLEAN: Duration = Duration::from_secs(20);

    fn push(&mut self, feed: &SoundFeed, pcm: &[i16]) {
        let queued = feed.queued();
        if !self.priming && queued == 0 {
            self.priming = true;
            self.target = (self.target + Self::STEP).min(Self::MOST);
            self.clean_since = Instant::now();
        }
        if self.priming {
            self.held.extend_from_slice(pcm);
            if self.held.len() / 2 + queued >= self.target + feed.period() {
                feed.push(&self.held);
                self.held.clear();
                self.priming = false;
            }
            return;
        }
        feed.push(pcm);
        if self.target > Self::LEAST && self.clean_since.elapsed() >= Self::CLEAN {
            self.target -= Self::STEP;
            self.clean_since = Instant::now();
        }
    }
}

impl Default for Cushion {
    fn default() -> Self {
        Self { held: Vec::new(), priming: true, target: Self::LEAST, clean_since: Instant::now() }
    }
}

/// How often the Compact overlay's figures are drawn again.
const FIGURES_EVERY: Duration = Duration::from_millis(500);
/// How often the Detailed overlay is, with its frame time graph.
const GRAPH_EVERY: Duration = Duration::from_millis(250);

/// **The room in the app**: [`crate::room_ui::RoomUi`] over a game that plays from the server, as
/// forge-app's shell draws a view's bar ([`forge_app::shell::GameBar`]).
pub struct NativeBar {
    bar: crate::room_ui::RoomUi,
    playing: Arc<Playing>,
    theme: crate::theme::Theme,
    welcomed: bool,
    /// Whether the UI asked for the whole screen.
    fullscreen: bool,
    /// Whether the UI asked for the game's own menu.
    menu: bool,
    /// When the games' art was given last.
    art_at: Option<Instant>,
    /// The room's game that the UI last said was swapped in.
    swapped: u32,
    /// The stats overlay's figures, made once a second, and what they were made from.
    readings: Option<(crate::stream_hud::Mode, crate::stream_hud::Readings)>,
    counted: Option<(Instant, u64, u64)>,
    fps: Option<f64>,
    mbps: Option<f64>,
    stats_changed: bool,
    /// When the overlay's figures were taken last.
    read_at: Instant,
    /// The overlay's text, with its glyphs.
    text: crate::draw::Text,
    /// This device's camera and microphone.
    capture: RoomCapture,
    /// The chosen microphone and camera, and whether they were chosen since they were taken.
    devices: (String, String),
    chosen: bool,
    /// Whether this device's camera and microphone run.
    runs: (bool, bool),
}

impl NativeBar {
    /// The bar of a game that plays from the server, in a theme.
    #[must_use]
    pub fn new(
        playing: Arc<Playing>,
        theme: crate::theme::Theme,
        devices: (String, String),
    ) -> Self {
        let waker = Arc::clone(&playing.waker);
        let wake = move || {
            if let Some(waker) = lock(&waker).as_ref() {
                waker.wake();
            }
        };
        Self {
            capture: RoomCapture::new(Arc::clone(&playing.outbox), devices.clone(), wake),
            devices,
            chosen: false,
            runs: (false, false),
            bar: {
                let mut bar = crate::room_ui::RoomUi::new();
                bar.set_utc_offset(utc_offset_minutes());
                bar
            },
            playing,
            theme,
            welcomed: false,
            fullscreen: false,
            menu: false,
            art_at: None,
            swapped: 1,
            readings: None,
            counted: None,
            fps: None,
            mbps: None,
            stats_changed: false,
            read_at: Instant::now(),
            text: crate::draw::Text::new(),
        }
    }

    /// The chosen microphone and camera, when others were chosen since the last call.
    pub fn take_devices(&mut self) -> Option<(String, String)> {
        std::mem::take(&mut self.chosen).then(|| self.devices.clone())
    }

    /// Tells the room whether this device's camera and microphone run.
    fn say_media(&self) {
        use crate::room_menu::RoomPort;
        let (camera, mic) = self.runs;
        self.playing.ask(ToRoom::Media { camera, mic });
        // Whoever was not told yet may have thrown its first pictures away.
        self.playing.outbox.want_key();
    }

    /// What the devices' threads said, and everyone's pictures and speech, into the bar.
    fn hear_media(&mut self) {
        for said in self.capture.said() {
            match said {
                Said::Media { camera, mic } => {
                    self.bar.set_local_media(camera, mic);
                    if self.runs != (camera, mic) {
                        self.runs = (camera, mic);
                        self.say_media();
                    }
                }
                Said::Devices { mics, mic, cameras, camera } => {
                    self.bar.set_devices(mics, &mic, cameras, &camera);
                }
                Said::Words(words) => self.bar.say(words),
            }
        }
        let Some(room) = self.playing.room() else { return };
        if !self.runs.0 {
            self.bar.set_face(room.you, None);
        } else if let Some(face) = self.capture.take_face() {
            self.bar.set_face(room.you, Some(face));
        }
        for (id, face) in self.playing.media.take_faces() {
            self.bar.set_face(id, face);
        }
        let speaking = self.playing.media.speaking();
        for member in &room.state.members {
            let mine = member.id == room.you;
            let speaks = if mine { self.capture.speaking() } else { speaking.contains(&member.id) };
            self.bar.set_speaking(member.id, speaks);
        }
    }

    fn coop(&self) -> bool {
        self.playing.room().is_some_and(|room| room.state.listed || room.state.members.len() > 1)
    }

    /// The stats overlay's figures: what the server says of the stream and what this device
    /// measured of it, rates once a second as the page counts them.
    fn count(&mut self) {
        let Some(figures) = self.playing.figures() else {
            if self.readings.take().is_some() {
                self.stats_changed = true;
            }
            self.counted = None;
            return;
        };
        let now = Instant::now();
        let (pictures, bytes) = (figures.measured.pictures, figures.measured.client.received_bytes);
        match self.counted {
            Some((at, before_pictures, before_bytes))
                if now.duration_since(at).as_secs_f64() >= 1.0 =>
            {
                let seconds = now.duration_since(at).as_secs_f64();
                self.fps = Some((pictures - before_pictures) as f64 / seconds);
                self.mbps = Some((bytes - before_bytes) as f64 * 8.0 / seconds / 1e6);
                self.counted = Some((now, pictures, bytes));
            }
            Some(_) => {}
            None => self.counted = Some((now, pictures, bytes)),
        }
        let server = figures.server.as_ref();
        let readings = crate::stream_hud::Readings {
            fps: self.fps.filter(|&f| f > 0.0).or_else(|| server.map(|s| s.encoded_fps)),
            mbps: self.mbps,
            rtt_ms: figures.rtt_ms,
            decode_ms: (figures.measured.pictures > 0).then_some(figures.measured.decode_ms),
            decoder: figures.measured.decoder,
            gpu: server.and_then(|s| s.gpu_percent),
            cpu: server.map(|s| s.cpu_percent),
            mem_used: server.map(|s| s.mem_used),
            codec: (figures.measured.codec)
                .map_or("", |c| forge_stream::caps::encoder_named(c.name())),
            encoder: figures.encoding.encoder,
            hardware: figures.encoding.hardware,
            zero_copy: figures.encoding.zero_copy,
            transport: figures.measured.transport,
        };
        // Some of them are others with each picture, and the overlay is drawn over all of the
        // window: it follows them only as often as they can be read.
        let detailed = figures.mode == crate::stream_hud::Mode::Detailed;
        let every = if detailed { GRAPH_EVERY } else { FIGURES_EVERY };
        let same_mode = self.readings.as_ref().is_some_and(|(mode, _)| *mode == figures.mode);
        if same_mode && self.read_at.elapsed() < every {
            return;
        }
        let next = Some((figures.mode, readings));
        if detailed || self.readings != next {
            self.readings = next;
            self.read_at = now;
            self.stats_changed = true;
        }
    }

    /// The room's bar, where there is a room, and the stats overlay.
    fn paint(&mut self, canvas: &mut crate::draw::Canvas<'_>) {
        let u = self.theme.unit(canvas.size()).max(0.75);
        if self.coop()
            && let Some(room) = self.playing.room()
        {
            self.bar.draw(canvas, &self.theme, &room);
        }
        self.draw_figures(canvas, 10.0 * u);
    }

    /// The stats overlay, at the top left, under the bar where there is one.
    fn draw_figures(&mut self, canvas: &mut crate::draw::Canvas<'_>, top: f32) {
        let Some((mode, readings)) = &self.readings else { return };
        let u = self.theme.unit(canvas.size()).max(0.75);
        let frametimes = lock(&self.playing.frametimes).0.clone();
        crate::stream_hud::draw(
            canvas,
            &mut self.text,
            *mode,
            readings,
            &frametimes,
            (10.0 * u, top),
            u,
        );
    }

    /// Where the games menu has the library, while it is open ([`crate::room_ui::RoomUi::picker`]).
    #[must_use]
    pub fn picker(&self) -> Option<crate::draw::Rect> {
        if self.coop() { self.bar.picker() } else { None }
    }

    /// The server's games of the room, for the library in its games menu.
    #[must_use]
    pub fn room_games(&self) -> Vec<String> {
        self.playing
            .room()
            .map(|room| room.games.iter().map(|(id, _)| id.clone()).collect())
            .unwrap_or_default()
    }

    /// Whether the games menu is open.
    #[must_use]
    pub fn games_open(&self) -> bool {
        self.coop() && self.bar.wants_art()
    }

    /// A game was chosen in the games menu: the room changes to it, and the menu closes. The
    /// game that plays already is not started again.
    pub fn change_game(&mut self, game_id: String) {
        use crate::room_menu::RoomPort;
        if self.playing.room().is_some_and(|room| room.state.game.id == game_id) {
            return;
        }
        self.playing.ask(forge_stream::room::ToRoom::ChangeGame { game_id });
        self.bar.close_games();
    }

    /// The room's games whose art the games menu wants now, at most a few times a second: the
    /// providers' pictures come in while it is open.
    #[must_use]
    pub fn art_wanted(&self) -> Option<Vec<String>> {
        if !self.bar.wants_art()
            || self.art_at.is_some_and(|at| at.elapsed() < Duration::from_millis(400))
        {
            return None;
        }
        let room = self.playing.room()?;
        Some(vec![room.state.game.id.clone()])
    }

    /// The art of the room's games ([`crate::home::Home::room_art`]).
    pub fn set_art(&mut self, art: std::collections::HashMap<String, crate::room_ui::GameArt>) {
        self.art_at = Some(Instant::now());
        self.bar.set_art(art);
    }

    fn run(&mut self, does: Vec<crate::room_ui::UiDoes>) {
        use crate::room_menu::RoomPort;
        use crate::room_ui::UiDoes;
        for does in does {
            match does {
                UiDoes::Room(ask) => self.playing.ask(ask),
                UiDoes::Copy(text) => {
                    let copied = forge_app::shell::write_clipboard(&text);
                    self.bar.say(if copied { "Link copied" } else { "Could not copy the link" });
                }
                UiDoes::Volume(v) => {
                    self.playing.stream_setting("stream_volume", &format!("{:.0}%", v * 100.0));
                }
                UiDoes::Mute(off) => {
                    let v = if off {
                        0.0
                    } else {
                        f32::from_bits(self.playing.volume_before.load(Ordering::Relaxed))
                    };
                    if off {
                        self.playing
                            .volume_before
                            .store(self.playing.volume.load(Ordering::Relaxed), Ordering::Relaxed);
                    }
                    self.playing.volume.store(v.to_bits(), Ordering::Relaxed);
                }
                UiDoes::Reload => self.playing.reload(),
                UiDoes::Fullscreen => self.fullscreen = true,
                UiDoes::Menu => self.menu = true,
                UiDoes::Mic(on) => self.capture.ask(AskDevice::Mic(on)),
                UiDoes::Camera(on) => self.capture.ask(AskDevice::Camera(on)),
                UiDoes::MuteMember(id, off) => self.playing.media.mute(id, off),
                UiDoes::HideMember(id, off) => self.playing.media.hide(id, off),
                UiDoes::Devices => self.capture.ask(AskDevice::Devices),
                UiDoes::MicDevice(id) => {
                    self.devices.0.clone_from(&id);
                    self.chosen = true;
                    self.capture.ask(AskDevice::MicDevice(id));
                }
                UiDoes::CameraDevice(id) => {
                    self.devices.1.clone_from(&id);
                    self.chosen = true;
                    self.capture.ask(AskDevice::CameraDevice(id));
                }
            }
        }
    }
}

impl forge_app::shell::GameBar for NativeBar {
    fn stream(&self) -> Option<forge_app::shell::StreamFigures> {
        let measured = lock(&self.playing.stream).as_ref().map(Stream::measured)?;
        Some(forge_app::shell::StreamFigures {
            came: measured.client.frames,
            pictures: measured.pictures,
            decoder: measured.decoder,
            decode_ms: measured.decode_ms,
        })
    }

    fn leaves(&mut self) -> bool {
        self.bar.leaves()
    }

    fn shows(&self) -> bool {
        self.coop() || lock(&self.playing.stats).0 != crate::stream_hud::Mode::Off
    }

    fn changed(&mut self) -> bool {
        self.playing.watch_room();
        if !self.welcomed
            && let Some(room) = self.playing.room()
        {
            self.welcomed = true;
            self.bar.welcome(&room);
        }
        let you = self.playing.room().map_or(0, |room| room.you);
        for (said, _) in std::mem::take(&mut *lock(&self.playing.bar_told)) {
            if let FromRoom::State { room } = &said
                && room.changing.is_none()
                && room.game.generation > 1
                && self.swapped != room.game.generation
            {
                self.swapped = room.game.generation;
                self.bar.swapped(&room.game.title);
            }
            // The connection was lost: the room took this device in as someone new.
            if matches!(said, FromRoom::Welcome { .. }) && self.runs != (false, false) {
                self.say_media();
            }
            if self.bar.hear(&said, you) {
                self.playing.chime();
            }
        }
        if self.bar.take_nag() {
            self.playing.chime();
        }
        let link = lock(&self.playing.link);
        self.bar.set_lost(link.as_ref().is_some_and(|link| link.lost.load(Ordering::Acquire)));
        drop(link);
        self.hear_media();
        self.count();
        std::mem::take(&mut self.stats_changed) | self.bar.changed()
    }

    fn next(&self) -> Option<forge_app::clock::Instant> {
        let every = match lock(&self.playing.stats).0 {
            crate::stream_hud::Mode::Off => None,
            crate::stream_hud::Mode::Compact => Some(FIGURES_EVERY),
            crate::stream_hud::Mode::Detailed => Some(GRAPH_EVERY),
        };
        let figures = every.map(|every| forge_app::clock::Instant::now() + every);
        [self.bar.next(), figures].into_iter().flatten().min()
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32)) {
        self.paint(&mut crate::draw::Canvas::new(rgba, size));
    }

    fn draw_gpu(&mut self, frame: &mut forge_app::ui_gpu::UiFrame) -> bool {
        self.paint(&mut crate::draw::Canvas::recording(frame));
        true
    }

    fn pictures(&mut self, frame: &mut forge_app::ui_gpu::UiFrame) -> bool {
        self.coop() && self.bar.pictures(frame)
    }

    fn set_gpu(&mut self, on: bool) {
        self.bar.set_gpu(on);
    }

    fn pointer(&mut self, (x, y): (f64, f64), what: forge_app::shell::Pointer) -> bool {
        if !self.coop() {
            return false;
        }
        let Some(room) = self.playing.room() else { return false };
        let (taken, does) = self.bar.pointer((x as f32, y as f32), what, &room);
        self.run(does);
        taken
    }

    fn wheel(&mut self, (x, y): (f64, f64), lines: f32) -> bool {
        self.coop() && self.bar.wheel((x as f32, y as f32), lines)
    }

    fn inset(&self) -> u32 {
        if self.coop() { self.bar.inset() } else { 0 }
    }

    fn set_scale(&mut self, scale: f32) {
        self.bar.set_scale(scale);
    }

    fn is_open(&self) -> bool {
        self.bar.is_open()
    }

    fn typing(&self) -> bool {
        self.bar.typing()
    }

    fn text(&mut self, text: &str) {
        let does = self.bar.text(text);
        self.run(does);
    }

    fn press(&mut self, button: forge_app::shell::Button) {
        let Some(room) = self.playing.room() else { return };
        let does = self.bar.press(button, &room);
        self.run(does);
    }

    fn toggle(&mut self) {
        self.bar.toggle();
    }

    fn hotkey(&mut self, action: forge_app::hotkeys::HotkeyAction) {
        use crate::room_menu::RoomPort;
        match action {
            forge_app::hotkeys::HotkeyAction::CoopBar if self.coop() => self.bar.toggle(),
            forge_app::hotkeys::HotkeyAction::StatsOverlay => {
                let next = lock(&self.playing.stats).0.next();
                self.playing.stream_setting("stream_stats_overlay", next.name());
                self.stats_changed = true;
            }
            _ => {}
        }
    }

    fn away(&mut self, away: bool) {
        self.capture.ask(AskDevice::Away(away));
        // Now, as a system may stop the app soon after.
        if away && self.runs != (false, false) {
            self.runs = (false, false);
            self.say_media();
        }
    }

    fn wants_fullscreen(&mut self) -> bool {
        std::mem::take(&mut self.fullscreen)
    }

    fn set_fullscreen(&mut self, on: bool) {
        self.bar.set_fullscreen(on);
    }

    fn wants_menu(&mut self) -> bool {
        std::mem::take(&mut self.menu)
    }

    fn targets(&self) -> Vec<([f32; 4], String)> {
        self.bar.targets().into_iter().map(|(r, name)| ([r.x, r.y, r.w, r.h], name)).collect()
    }
}

/// The local time's distance from UTC, in minutes, for the chat's times.
fn utc_offset_minutes() -> i32 {
    #[cfg(unix)]
    if let Ok(out) = std::process::Command::new("date").arg("+%z").output() {
        let z = String::from_utf8_lossy(&out.stdout);
        let z = z.trim();
        if z.len() == 5 {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            let (h, m) = (z[1..3].parse::<i32>().unwrap_or(0), z[3..5].parse::<i32>().unwrap_or(0));
            return sign * (h * 60 + m);
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_streamed_game_has_the_shape_and_controls_that_its_core_says() {
        let look = |said: &str| {
            let text = format!(r#"{{"type":"shape","width":672,"height":768,{said}}}"#);
            let Some(FromGame::Shape(shape)) = FromGame::parse(&text) else { panic!("{text}") };
            Look::of(&shape)
        };
        // An arcade game on an upright monitor, with two buttons.
        let upright = look(r#""shape":0.75,"square":0.875,"preferred":0.75,"controller":"2""#);
        assert_eq!(
            upright,
            Look { square: 0.875, preferred: Some(0.75), controller: Some("2".into()) }
        );
        // A console on a television: the player's Aspect setting decides.
        let console = look(r#""shape":1.3333,"square":1.1428,"preferred":null,"controller":null"#);
        assert_eq!(console, Look { square: 1.1428, preferred: None, controller: None });
        // A server that only says how the picture is to be shown.
        let older = look(r#""shape":0.75"#);
        assert_eq!(older, Look { square: 0.75, preferred: Some(0.75), controller: None });
    }

    #[test]
    fn saved_transport_preference_resolves_per_game_and_core_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert!(!saved_wants_webtransport(dir.path(), "nes", "Super Mario Bros"));

        let mut store = crate::core_settings::CoreProfileStore::load(dir.path(), "nesemu");
        store.set_game_setting_override(
            &crate::report::slugify_title("Super Mario Bros"),
            "Super Mario Bros",
            "stream_transport",
            "WebTransport",
        );
        store.save(dir.path(), "nesemu").expect("save store");
        assert!(saved_wants_webtransport(dir.path(), "nes", "Super Mario Bros"));
        assert!(!saved_wants_webtransport(dir.path(), "nes", "Other Game"));
    }
}
