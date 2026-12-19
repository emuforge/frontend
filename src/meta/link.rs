//! **The metadata of a library that is on a server**: what a front end asks of the worker there
//! ([`Ask`]), what it is told ([`Tell`]), and the two ends of it.
//!
//! - The front end's end is [`Meta::remote`](super::Meta::remote) with its [`Remote`]. All of its
//!   screens work as with a worker of its own.
//! - The server's end is [`Desk`]: one worker that answers everybody.
//!
//! Both are JSON. A game is named by its system's folder and its versions' ids ([`GameRef`]), and
//! the server looks it up in its own library, so nobody can tell it what a game is.

use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use forge_app::standalone::Waker;
use serde::{Deserialize, Serialize};

use super::record::{
    ArcadeArt, ArtBrowseOutcome, ArtCandidate, ArtChoice, ArtGameMatch, ArtSlot, Candidate, Facts,
    LOCAL_ART_PREFIX, PlayerEdit, SgdbOptions,
};
use super::{Back, Game, Job, PictureFiles, ProviderChoice, ScrapeProgress, pictures};
use crate::SYSTEMS;
use crate::draw::Image;

/// A game, by its system's folder and the ids of its versions, the one that is played first first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameRef {
    /// Its system's folder.
    pub system: String,
    /// Our ids of its versions.
    pub ids: Vec<String>,
}

impl GameRef {
    fn of(game: &Game) -> Self {
        Self {
            system: game.first().folder().to_owned(),
            ids: game.versions.iter().map(|v| v.identity.id.clone()).collect(),
        }
    }
}

/// What the player chose for a slot of a game's artwork. It has no path: a server reads no file
/// that a front end names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// This candidate's picture.
    Url(String),
    /// The player's own picture: the bytes of its file.
    Image(#[serde(with = "base64")] Vec<u8>),
    /// None.
    Hide,
    /// The automatic one again.
    Reset,
}

/// **What a front end asks.**
#[allow(missing_docs, reason = "each variant's line says what its fields are")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// What is known of these games already.
    Cached { games: Vec<GameRef> },
    /// To look these games up online.
    Scrape { games: Vec<GameRef>, provider: ProviderChoice, missing_only: bool, label: String },
    /// To stop that.
    CancelScrape,
    /// What a provider finds by a name.
    Search { game: GameRef, query: String, provider: ProviderChoice },
    /// To take one of them.
    Apply { game: GameRef, candidate: Box<Candidate> },
    /// To keep what the player wrote.
    Edit { game: GameRef, edit: PlayerEdit },
    /// To forget what the player wrote and chose.
    ResetEdit { game: GameRef },
    /// The pictures that there are for a slot.
    Browse { game: GameRef, slot: ArtSlot, sgdb_id: Option<u64>, query: Option<String> },
    /// To take one of them.
    SetArt { game: GameRef, slot: ArtSlot, choice: Choice },
    /// Whether IGDB takes these credentials. They are kept when it does.
    TestIgdb { client_id: String, client_secret: String },
    /// Whether SteamGridDB takes this key. It is kept when it does.
    TestSteamGridDb { api_key: String },
    /// Which of SteamGridDB's artwork is fetched from now on.
    Sgdb { options: SgdbOptions },
    /// Which provider arcade games are asked of, and which pictures stand for one.
    Arcade { provider: ProviderChoice, art: ArcadeArt },
}

impl Ask {
    /// Whether it changes what everybody sees, or spends the server's accounts: anything but to
    /// see what is known.
    pub fn manages(&self) -> bool {
        !matches!(self, Self::Cached { .. })
    }

    /// What a front end is told instead of an answer, so that no screen waits for one.
    pub fn refused(&self, why: &str) -> Option<Tell> {
        match self {
            Self::Cached { .. } | Self::CancelScrape | Self::Sgdb { .. } | Self::Arcade { .. } => {
                None
            }
            Self::Search { query, provider, .. } => Some(Tell::Search {
                query: query.clone(),
                provider: *provider,
                result: Err(why.into()),
            }),
            Self::Browse { game, slot, .. } => Some(Tell::ArtBrowse {
                game: game.clone(),
                slot: *slot,
                sgdb_matches: Vec::new(),
                selected_sgdb_id: None,
                candidates: Vec::new(),
                has_player_override: false,
                is_hidden: false,
                note: Some(why.into()),
            }),
            Self::TestIgdb { .. } => Some(Tell::IgdbTest { result: Err(why.into()) }),
            Self::TestSteamGridDb { .. } => Some(Tell::SgdbTest { result: Err(why.into()) }),
            Self::Scrape { .. }
            | Self::Apply { .. }
            | Self::Edit { .. }
            | Self::ResetEdit { .. }
            | Self::SetArt { .. } => Some(Tell::Notice { text: why.into() }),
        }
    }

    /// A job for the worker, as it goes to a server. `None` is one that is not for a server.
    fn of(job: Job) -> Option<Self> {
        let game = |game: &Game| GameRef::of(game);
        let games = |games: &[Game]| games.iter().map(GameRef::of).collect();
        Some(match job {
            Job::Hello | Job::Leave | Job::ReloadCredentials => return None,
            Job::LoadCached(all) => Self::Cached { games: games(&all) },
            Job::Scrape { games: all, provider, missing_only, label } => {
                Self::Scrape { games: games(&all), provider, missing_only, label }
            }
            Job::CancelScrape => Self::CancelScrape,
            Job::Search { game: g, query, provider } => {
                Self::Search { game: game(&g), query, provider }
            }
            Job::ApplyCandidate { game: g, candidate } => {
                Self::Apply { game: game(&g), candidate }
            }
            Job::SavePlayerEdit { game: g, edit } => Self::Edit { game: game(&g), edit },
            Job::ResetPlayerEdit { game: g } => Self::ResetEdit { game: game(&g) },
            Job::BrowseArtwork { game: g, slot, sgdb_id, query } => {
                Self::Browse { game: game(&g), slot, sgdb_id, query }
            }
            Job::SetPlayerArtwork { game: g, slot, choice } => {
                let choice = match choice {
                    ArtChoice::Url(url) => Choice::Url(url),
                    ArtChoice::Image(bytes) => Choice::Image(bytes),
                    ArtChoice::LocalFile(path) => Choice::Image(std::fs::read(path).ok()?),
                    ArtChoice::Hide => Choice::Hide,
                    ArtChoice::Reset => Choice::Reset,
                };
                Self::SetArt { game: game(&g), slot, choice }
            }
            Job::TestIgdb { client_id, client_secret } => {
                Self::TestIgdb { client_id, client_secret }
            }
            Job::TestSteamGridDb { api_key } => Self::TestSteamGridDb { api_key },
            Job::SetSgdbOptions(options) => Self::Sgdb { options },
            Job::SetArcade(provider, art) => Self::Arcade { provider, art },
        })
    }

    /// The job that it is, with each game as `find` knows it. `None`: it knows none of them.
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    fn job(self, find: &dyn Fn(&GameRef) -> Option<Game>) -> Option<Job> {
        let all = |games: Vec<GameRef>| games.iter().filter_map(find).collect::<Vec<_>>();
        Some(match self {
            Self::Cached { games } => Job::LoadCached(all(games)),
            Self::Scrape { games, provider, missing_only, label } => {
                Job::Scrape { games: all(games), provider, missing_only, label }
            }
            Self::CancelScrape => Job::CancelScrape,
            Self::Search { game, query, provider } => {
                Job::Search { game: find(&game)?, query, provider }
            }
            Self::Apply { game, candidate } => {
                Job::ApplyCandidate { game: find(&game)?, candidate }
            }
            Self::Edit { game, edit } => Job::SavePlayerEdit { game: find(&game)?, edit },
            Self::ResetEdit { game } => Job::ResetPlayerEdit { game: find(&game)? },
            Self::Browse { game, slot, sgdb_id, query } => {
                Job::BrowseArtwork { game: find(&game)?, slot, sgdb_id, query }
            }
            Self::SetArt { game, slot, choice } => {
                let choice = match choice {
                    // A kept picture is a file in the folder of pictures, and nothing else is.
                    Choice::Url(url)
                        if url
                            .strip_prefix(LOCAL_ART_PREFIX)
                            .is_some_and(|file| file.contains(['/', '\\']) || file == "..") =>
                    {
                        return None;
                    }
                    Choice::Url(url) => ArtChoice::Url(url),
                    Choice::Image(bytes) => ArtChoice::Image(bytes),
                    Choice::Hide => ArtChoice::Hide,
                    Choice::Reset => ArtChoice::Reset,
                };
                Job::SetPlayerArtwork { game: find(&game)?, slot, choice }
            }
            Self::TestIgdb { client_id, client_secret } => {
                Job::TestIgdb { client_id, client_secret }
            }
            Self::TestSteamGridDb { api_key } => Job::TestSteamGridDb { api_key },
            Self::Sgdb { options } => Job::SetSgdbOptions(options),
            Self::Arcade { provider, art } => Job::SetArcade(provider, art),
        })
    }
}

/// **What a front end is told.**
#[allow(missing_docs, reason = "each variant's line says what its fields are")]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tell", rename_all = "snake_case")]
pub enum Tell {
    /// What is known of a game, and the files of its pictures on the server.
    Facts { game: GameRef, facts: Box<Facts>, files: PictureFiles },
    /// REG-Vault's requests today, and the most in a day.
    Quota { today: u32, limit: u32 },
    /// How far a scan is.
    Progress { scan: ScrapeProgress },
    /// What a search found.
    Search {
        query: String,
        provider: ProviderChoice,
        result: Result<Vec<Candidate>, String>,
    },
    /// What IGDB said.
    IgdbTest { result: Result<String, String> },
    /// What SteamGridDB said.
    SgdbTest { result: Result<String, String> },
    /// The pictures that there are for a slot.
    ArtBrowse {
        game: GameRef,
        slot: ArtSlot,
        sgdb_matches: Vec<ArtGameMatch>,
        selected_sgdb_id: Option<u64>,
        candidates: Vec<ArtCandidate>,
        has_player_override: bool,
        is_hidden: bool,
        note: Option<String>,
    },
    /// A small copy of one of them.
    ArtThumb {
        url: String,
        #[serde(with = "base64")]
        image: Vec<u8>,
    },
    /// A line for the bottom bar.
    Notice { text: String },
}

impl Tell {
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    fn of(back: Back) -> Option<Self> {
        Some(match back {
            Back::Image(..) | Back::NotNow(..) | Back::Again => return None,
            Back::Facts(system, ids, facts, files) => Self::Facts {
                game: GameRef { system: SYSTEMS[system].folder.into(), ids },
                facts: Box::new(Arc::unwrap_or_clone(facts)),
                files,
            },
            Back::Quota { regvault_today, regvault_limit } => {
                Self::Quota { today: regvault_today, limit: regvault_limit }
            }
            Back::Progress(scan) => Self::Progress { scan },
            Back::SearchResults { query, provider, result } => {
                Self::Search { query, provider, result }
            }
            Back::IgdbTest(result) => Self::IgdbTest { result },
            Back::SgdbTest(result) => Self::SgdbTest { result },
            Back::ArtBrowse(found) => Self::ArtBrowse {
                game: GameRef {
                    system: SYSTEMS[found.game_key.0].folder.into(),
                    ids: vec![found.game_key.1],
                },
                slot: found.slot,
                sgdb_matches: found.sgdb_matches,
                selected_sgdb_id: found.selected_sgdb_id,
                candidates: found.candidates,
                has_player_override: found.has_player_override,
                is_hidden: found.is_hidden,
                note: found.note,
            },
            Back::ArtThumb { url, image } => {
                let (rgba, width, height) = image.pixels();
                let image = pictures::encode_webp(&(rgba.to_vec(), width, height)).ok()?;
                Self::ArtThumb { url, image }
            }
            Back::Notice(text) => Self::Notice { text },
        })
    }

    /// The message that it is here. `None`: this front end does not have the system.
    fn back(self) -> Option<Back> {
        Some(match self {
            Self::Facts { game, facts, files } => {
                Back::Facts(crate::system(&game.system)?, game.ids, Arc::new(*facts), files)
            }
            Self::Quota { today, limit } => {
                Back::Quota { regvault_today: today, regvault_limit: limit }
            }
            Self::Progress { scan } => Back::Progress(scan),
            Self::Search { query, provider, result } => {
                Back::SearchResults { query, provider, result }
            }
            Self::IgdbTest { result } => Back::IgdbTest(result),
            Self::SgdbTest { result } => Back::SgdbTest(result),
            Self::ArtBrowse {
                game,
                slot,
                sgdb_matches,
                selected_sgdb_id,
                candidates,
                has_player_override,
                is_hidden,
                note,
            } => Back::ArtBrowse(ArtBrowseOutcome {
                game_key: (crate::system(&game.system)?, game.ids.into_iter().next()?),
                slot,
                sgdb_matches,
                selected_sgdb_id,
                candidates,
                has_player_override,
                is_hidden,
                note,
            }),
            Self::ArtThumb { url, image } => {
                let (rgba, width, height) = pictures::decode(&image).ok()?;
                Back::ArtThumb { url, image: Image::new(rgba, (width, height)) }
            }
            Self::Notice { text } => Back::Notice(text),
        })
    }
}

/// **The other end of a [`Meta`](super::Meta) whose worker is on a server**: its host takes what is
/// asked from here to the server, and brings what the server says. Each part can be on a thread
/// of its own.
pub struct Remote {
    /// What is asked.
    pub asks: Asks,
    /// The pictures that are to be shown.
    pub pictures: Pictures,
    /// Where pictures and what the server says go.
    pub teller: Teller,
}

impl Remote {
    pub(super) fn new(
        jobs: Receiver<(u64, Job)>,
        files: Receiver<String>,
        back: Sender<(u64, Back)>,
        waker: Arc<Mutex<Waker>>,
    ) -> Self {
        let (asks, pictures) = (Asks(jobs), Pictures::new(files));
        Self { asks, pictures, teller: Teller { back, waker } }
    }
}

/// See [`Remote::asks`].
pub struct Asks(Receiver<(u64, Job)>);

impl Asks {
    /// What was asked since the last time.
    pub fn take(&self) -> Vec<Ask> {
        self.0.try_iter().filter_map(|(_, job)| Ask::of(job)).collect()
    }

    /// The same, after waiting for the first. `None`: nobody asks any more.
    pub fn wait(&self) -> Option<Vec<Ask>> {
        let (_, job) = self.0.recv().ok()?;
        let mut all: Vec<Ask> = Ask::of(job).into_iter().collect();
        all.extend(self.take());
        Some(all)
    }
}

/// See [`Remote::pictures`].
pub struct Pictures {
    asked: Receiver<String>,
    waiting: Vec<String>,
}

/// How many pictures wait at most. What was asked for before those is not on the screen any more.
const WAITING: usize = 64;

impl Pictures {
    pub(super) fn new(asked: Receiver<String>) -> Self {
        Self { asked, waiting: Vec::new() }
    }

    /// The files that were asked for since the last time.
    pub fn take(&self) -> Vec<String> {
        self.asked.try_iter().collect()
    }

    /// **The one to bring next**, after waiting for it: what was asked for last is what the player
    /// looks at now. `left` is told of one that is not brought any more ([`Teller::not_now`]).
    /// `None`: nobody asks any more.
    pub fn wait(&mut self, left: impl Fn(String)) -> Option<String> {
        if self.waiting.is_empty() {
            self.waiting.push(self.asked.recv().ok()?);
        }
        self.waiting.extend(self.asked.try_iter());
        if self.waiting.len() > WAITING {
            self.waiting.drain(..self.waiting.len() - WAITING).for_each(left);
        }
        self.waiting.pop()
    }
}

/// Brings a front end what its server says. See [`Remote::teller`].
#[derive(Clone)]
pub struct Teller {
    back: Sender<(u64, Back)>,
    waker: Arc<Mutex<Waker>>,
}

impl Teller {
    fn send(&self, back: Back) {
        if self.back.send((0, back)).is_ok() {
            self.waker.lock().unwrap_or_else(PoisonError::into_inner).wake();
        }
    }

    /// Makes the front end look at what else its host has for it.
    pub fn wake(&self) {
        self.waker.lock().unwrap_or_else(PoisonError::into_inner).wake();
    }

    /// What the server said.
    pub fn tell(&self, tell: Tell) {
        if let Some(back) = tell.back() {
            self.send(back);
        }
    }

    /// A picture that was unpacked already: four bytes for each dot.
    pub fn pixels(&self, file: String, rgba: Vec<u8>, size: (u32, u32)) {
        let whole = rgba.len() == size.0 as usize * size.1 as usize * 4;
        self.send(Back::Image(file, whole.then(|| Image::new(rgba, size))));
    }

    /// A picture that was asked for is not brought: the player went on before it came.
    pub fn not_now(&self, file: String) {
        self.send(Back::NotNow(file));
    }

    /// A picture, from the bytes of its file; or that there is none.
    pub fn picture(&self, file: String, bytes: Option<&[u8]>) {
        let image = bytes.and_then(|bytes| match pictures::decode(bytes) {
            Ok((rgba, width, height)) => Some(Image::new(rgba, (width, height))),
            Err(why) => {
                log::warn!(target: "meta", "{file}: {why}");
                None
            }
        });
        self.send(Back::Image(file, image));
    }

    /// **The connection to the server is a new one**: what was asked on the one before may never
    /// be answered, so what is on the screen is asked about again.
    pub fn connected(&self) {
        self.send(Back::Again);
    }
}

/// Whom a [`Tell`] is for.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    /// One front end, by the number that it asks with.
    One(u64),
    /// Every one.
    All,
}

/// **The metadata worker of a server**, which every front end asks.
#[cfg(not(target_family = "wasm"))]
pub struct Desk {
    jobs: Sender<(u64, Job)>,
}

#[cfg(not(target_family = "wasm"))]
impl Desk {
    /// Starts the worker, with the data folder `data` and the library in `file`. `tell` is called
    /// with each thing that it says, on a thread of its own.
    ///
    /// # Errors
    /// The library's file cannot be opened.
    pub fn open(
        data: &std::path::Path,
        file: &std::path::Path,
        tell: impl Fn(Audience, Tell) + Send + 'static,
    ) -> Result<Self, String> {
        let (jobs, back) = super::start_worker(data, file)?;
        std::thread::Builder::new()
            .name("meta-desk".into())
            .spawn(move || {
                for (who, back) in back {
                    let to =
                        if who == super::worker::ALL { Audience::All } else { Audience::One(who) };
                    if let Some(said) = Tell::of(back) {
                        tell(to, said);
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self { jobs })
    }

    /// Somebody is there, who asks with `who` from now on. Numbers start at 1.
    pub fn enter(&self, who: u64) {
        let _ = self.jobs.send((who, Job::Hello));
    }

    /// They left.
    pub fn leave(&self, who: u64) {
        let _ = self.jobs.send((who, Job::Leave));
    }

    /// Asks the worker for `who`, with each game as `find` knows it. It says whether there was
    /// anything to ask about.
    pub fn ask(&self, who: u64, ask: Ask, find: &dyn Fn(&GameRef) -> Option<Game>) -> bool {
        ask.job(find).is_some_and(|job| self.jobs.send((who, job)).is_ok())
    }
}

/// Bytes as text, in JSON.
mod base64 {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub(super) fn encode(bytes: &[u8]) -> String {
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let word = chunk.iter().fold(0u32, |w, &b| (w << 8) | u32::from(b))
                << (8 * (3 - chunk.len()));
            for at in 0..4 {
                let digit = DIGITS[(word >> (18 - 6 * at)) as usize & 63];
                out.push(if at <= chunk.len() { char::from(digit) } else { '=' });
            }
        }
        out
    }

    pub(super) fn decode(text: &str) -> Option<Vec<u8>> {
        let text = text.trim_end_matches('=').as_bytes();
        let mut out = Vec::with_capacity(text.len() / 4 * 3 + 2);
        for chunk in text.chunks(4) {
            if chunk.len() == 1 {
                return None;
            }
            let mut word = 0u32;
            for &c in chunk {
                let digit = match c {
                    b'A'..=b'Z' => c - b'A',
                    b'a'..=b'z' => c - b'a' + 26,
                    b'0'..=b'9' => c - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    _ => return None,
                };
                word = (word << 6) | u32::from(digit);
            }
            word <<= 6 * (4 - chunk.len());
            out.extend_from_slice(&word.to_be_bytes()[1..chunk.len()]);
        }
        Some(out)
    }

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
        let text = std::borrow::Cow::<'de, str>::deserialize(from)?;
        decode(&text).ok_or_else(|| D::Error::custom("not base64"))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::identify::{Hashes, Identity};
    use crate::meta::{Meta, Version};

    const NES: &str = "nes";

    fn game(ids: &[&str]) -> Game {
        let version = |id: &&str| Version {
            system: crate::system(NES).expect("the NES"),
            identity: Identity {
                id: (*id).into(),
                file: Some(Hashes::of(id.as_bytes())),
                ..Identity::default()
            },
            title: None,
            name: format!("Game {id}"),
            tags: String::new(),
            disc: false,
            set: None,
        };
        Game { versions: ids.iter().map(version).collect() }
    }

    /// A server with its library, and what it said to each number.
    struct Server {
        desk: Desk,
        said: Receiver<(Audience, String)>,
        clients: HashMap<u64, (Meta, Remote)>,
    }

    impl Server {
        fn new(data: &std::path::Path) -> Self {
            let (send, said) = std::sync::mpsc::channel();
            let desk = Desk::open(data, &data.join("library.sqlite"), move |to, tell| {
                let _ = send.send((to, serde_json::to_string(&tell).expect("JSON")));
            })
            .expect("a worker");
            Self { desk, said, clients: HashMap::new() }
        }

        fn join(&mut self, who: u64) {
            self.clients.insert(who, Meta::remote());
            self.desk.enter(who);
        }

        /// Carries messages both ways, as JSON, until `done` is true for a client.
        fn until(&mut self, who: u64, mut done: impl FnMut(&mut Meta) -> bool) {
            let end = Instant::now() + Duration::from_secs(10);
            let find = |game_ref: &GameRef| {
                let ids: Vec<&str> =
                    game_ref.ids.iter().map(String::as_str).filter(|id| *id != "gone").collect();
                (game_ref.system == NES && !ids.is_empty()).then(|| game(&ids))
            };
            while Instant::now() < end {
                for (&number, (_, remote)) in &self.clients {
                    for ask in remote.asks.take() {
                        let text = serde_json::to_string(&ask).expect("JSON");
                        let ask: Ask = serde_json::from_str(&text).expect("what was written");
                        self.desk.ask(number, ask, &find);
                    }
                }
                if let Ok((to, text)) = self.said.recv_timeout(Duration::from_millis(20)) {
                    for (&number, (_, remote)) in &self.clients {
                        if to == Audience::All || to == Audience::One(number) {
                            let tell: Tell = serde_json::from_str(&text).expect("what was written");
                            remote.teller.tell(tell);
                        }
                    }
                }
                for (meta, _) in self.clients.values_mut() {
                    meta.take_found();
                }
                if done(&mut self.clients.get_mut(&who).expect("a client").0) {
                    return;
                }
            }
            panic!("the server did not say it");
        }

        fn meta(&mut self, who: u64) -> &mut Meta {
            &mut self.clients.get_mut(&who).expect("a client").0
        }
    }

    #[test]
    fn an_edit_is_kept_on_the_server_and_everybody_sees_it() {
        let data = tempfile::tempdir().expect("a folder");
        let nes = crate::system(NES).expect("the NES");
        let mut server = Server::new(data.path());
        server.join(1);
        server.join(2);
        let edit = PlayerEdit {
            title: "My Title".into(),
            year: "1987".into(),
            description: "A \"quoted\" line.".into(),
            ..PlayerEdit::default()
        };
        server.meta(1).save_player_edit(game(&["a", "b"]), edit);
        // The one that did not ask is told too, and of every version.
        server.until(2, |meta| meta.facts(nes, "b").is_some());
        let facts = server.meta(2).facts(nes, "a").cloned().expect("facts");
        assert_eq!(facts.title.map(|t| t.value).as_deref(), Some("My Title"));
        assert_eq!(facts.year.map(|y| y.value), Some(1987));
        assert_eq!(facts.description.map(|d| d.value).as_deref(), Some("A \"quoted\" line."));

        // Somebody who comes later asks for what is known.
        server.join(3);
        assert!(server.meta(3).facts(nes, "a").is_none());
        server.meta(3).want(vec![game(&["a"])]);
        server.until(3, |meta| meta.facts(nes, "a").is_some());
        let facts = server.meta(3).facts(nes, "a").cloned().expect("facts");
        assert_eq!(facts.title.map(|t| t.value).as_deref(), Some("My Title"));
    }

    #[test]
    fn what_one_asks_for_is_not_told_to_others() {
        let data = tempfile::tempdir().expect("a folder");
        let nes = crate::system(NES).expect("the NES");
        let mut server = Server::new(data.path());
        server.join(1);
        server.join(2);
        server.meta(1).want(vec![game(&["a"])]);
        server.until(1, |meta| meta.facts(nes, "a").is_some());
        assert!(server.meta(2).facts(nes, "a").is_none());
        // The second gets the same answer, though the first has had it.
        server.meta(2).want(vec![game(&["a"])]);
        server.until(2, |meta| meta.facts(nes, "a").is_some());
    }

    #[test]
    fn the_players_own_picture_goes_to_the_server() {
        let data = tempfile::tempdir().expect("a folder");
        let nes = crate::system(NES).expect("the NES");
        let mut server = Server::new(data.path());
        server.join(1);
        let picture = (vec![200u8; 60 * 90 * 4], 60, 90);
        let bytes = pictures::encode_webp(&picture).expect("a picture");
        server.meta(1).set_player_artwork(game(&["a"]), ArtSlot::Cover, ArtChoice::Image(bytes));
        server.until(1, |meta| meta.take_notice().is_some_and(|n| n.starts_with("Applied")));
        assert!(server.meta(1).grid(nes, "a").is_none(), "it is asked for first");
        let remote = &server.clients[&1].1;
        let wanted = remote.pictures.take();
        assert!(wanted.len() == 1 && wanted[0].starts_with("local_"), "{wanted:?}");
        let file = std::fs::read(data.path().join("pictures").join(&wanted[0])).expect("a file");
        remote.teller.picture(wanted[0].clone(), Some(&file));
        server.meta(1).take_found();
        let image = server.meta(1).grid(nes, "a").expect("a picture");
        assert_eq!((image.pixels().1, image.pixels().2), (60, 90));
    }

    #[test]
    fn a_new_connection_asks_again() {
        let (mut meta, remote) = Meta::remote();
        let asks = |remote: &Remote| remote.asks.take().len();
        meta.want(vec![game(&["a"])]);
        meta.want(vec![game(&["a"])]);
        assert_eq!(asks(&remote), 1, "a game is asked about once");
        let options = SgdbOptions { heroes: false, logos: true, grids: true };
        meta.set_sgdb_options(options);
        assert_eq!(asks(&remote), 1);
        remote.teller.connected();
        assert_eq!(meta.take_found(), (true, true));
        // What the player wants is told to the new one, which may be another server by now.
        assert_eq!(remote.asks.take(), [Ask::Sgdb { options }]);
        meta.want(vec![game(&["a"])]);
        assert_eq!(asks(&remote), 1);
    }

    #[test]
    fn a_server_reads_no_file_that_it_is_named() {
        let named = |url: &str| {
            let ask = Ask::SetArt {
                game: GameRef { system: NES.into(), ids: vec!["a".into()] },
                slot: ArtSlot::Hero,
                choice: Choice::Url(url.into()),
            };
            ask.job(&|_| Some(game(&["a"]))).is_some()
        };
        assert!(named("local:local_0123.webp"));
        assert!(!named("local:../credentials.toml"));
        assert!(!named("local:.."));
        assert!(!named("local:/etc/passwd"));
        // There is no way to write a path as a choice.
        assert!(serde_json::from_str::<Choice>(r#"{"local_file":"/etc/passwd"}"#).is_err());
    }

    #[test]
    fn a_refusal_ends_every_screen_that_waits() {
        let game = GameRef { system: NES.into(), ids: vec!["a".into()] };
        let provider = ProviderChoice::RegVault;
        let search = Ask::Search { game: game.clone(), query: "x".into(), provider };
        assert!(matches!(search.refused("no"), Some(Tell::Search { result: Err(_), .. })));
        let browse =
            Ask::Browse { game: game.clone(), slot: ArtSlot::Logo, sgdb_id: None, query: None };
        assert!(matches!(
            browse.refused("no"),
            Some(Tell::ArtBrowse { slot: ArtSlot::Logo, note: Some(_), .. })
        ));
        let cached = Ask::Cached { games: vec![game] };
        assert!(!cached.manages() && search.manages() && browse.manages());
    }

    #[test]
    fn bytes_are_text_and_back() {
        assert_eq!(base64::encode(b"Man"), "TWFu");
        assert_eq!(base64::encode(b"Ma"), "TWE=");
        assert_eq!(base64::encode(b"M"), "TQ==");
        for length in 0..70u8 {
            let bytes: Vec<u8> = (0..length).map(|b| b.wrapping_mul(37) ^ 0xa5).collect();
            assert_eq!(base64::decode(&base64::encode(&bytes)), Some(bytes));
        }
        assert_eq!(base64::decode("a"), None);
        assert_eq!(base64::decode("TW-u"), None);
    }
}
