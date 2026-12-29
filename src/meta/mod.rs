//! **What is known of a game besides what it is**: its description, year, developer, genres and
//! players, its pictures, and how far it gets in our core, from providers that all give
//! [one format](record). What a game *is* comes first and never needs the network
//! ([`crate::identify`], [`crate::titles`]); this is what is shown of it.
//!
//! **Manual-only online scraping:** browsing and scrolling only read cached records and local
//! pictures from SQLite (`library.sqlite`) and `pictures/`. Network lookups only fire when the
//! player triggers a per-title scrape, per-system scrape, interactive re-search, or credential
//! test.

#[cfg(not(target_family = "wasm"))]
pub mod arcade;
pub mod creds;
#[cfg(not(target_family = "wasm"))]
pub mod hasheous;
#[cfg(not(target_family = "wasm"))]
pub mod hub;
#[cfg(not(target_family = "wasm"))]
pub mod igdb;
pub mod link;
#[cfg(not(target_family = "wasm"))]
pub mod net;
pub mod pictures;
pub mod record;
#[cfg(not(target_family = "wasm"))]
pub mod regvault;
#[cfg(not(target_family = "wasm"))]
pub mod steamgriddb;
#[cfg(not(target_family = "wasm"))]
pub mod store;
#[cfg(not(target_family = "wasm"))]
mod worker;

use std::collections::HashMap;
#[cfg(not(target_family = "wasm"))]
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};

use forge_app::standalone::Waker;

use crate::SYSTEMS;
use crate::draw::Image;
use crate::identify::Identity;
use crate::library::Entry;
use crate::titles::Title;
pub use record::{
    ArcadeArt, ArcadeBanner, ArcadeCover, ArtBrowseOutcome, ArtCandidate, ArtChoice, ArtGameMatch,
    ArtSlot, Candidate, Facts, HIDE_ART_URL, How, LOCAL_ART_PREFIX, PlayerEdit, Record,
    SgdbOptions, Stage,
};

/// Which online provider is used when the player manually scrapes or searches metadata.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderChoice {
    /// REG-Vault: free default, no account needed, limited to 1,000 API calls per day.
    #[default]
    RegVault,
    /// IGDB: powered by the player's own Twitch Developer application credentials.
    Igdb,
    /// Arcade Database (Arcade Italia): arcade games only, no account needed.
    ArcadeDb,
}

impl ProviderChoice {
    /// The providers of every system but the arcade.
    pub const CONSOLES: &[Self] = &[Self::RegVault, Self::Igdb];

    /// The providers of the arcade, its default first.
    pub const ARCADE: &[Self] = &[Self::ArcadeDb, Self::Igdb];

    /// The providers of a Neo Geo's cartridge, and of its discs. REG-Vault has none of them.
    pub const NEOGEO: &[Self] = &[Self::ArcadeDb, Self::Igdb];

    /// Systems not on REG-Vault and without standard ROM hashes (e.g. Switch 2): IGDB name match.
    pub const IGDB_ONLY: &[Self] = &[Self::Igdb];

    /// The providers that can be searched for a game, its own first.
    pub fn of_game(entry: &Entry) -> &'static [Self] {
        match SYSTEMS[entry.system].folder {
            crate::identify::ARCADE_FOLDER => Self::ARCADE,
            crate::identify::NEOGEO_FOLDER => Self::NEOGEO,
            crate::identify::NX2_FOLDER => Self::IGDB_ONLY,
            _ => Self::CONSOLES,
        }
    }

    /// The one after it in `among` (`by` 1) or before it (-1), and round again.
    #[must_use]
    pub fn step(self, among: &[Self], by: isize) -> Self {
        let at = among.iter().position(|p| *p == self).unwrap_or(0) as isize;
        among[(at + by).rem_euclid(among.len() as isize) as usize]
    }

    /// Short identifier stored in `settings.txt` and `meta_matches`.
    pub fn name(self) -> &'static str {
        match self {
            Self::RegVault => "regvault",
            Self::Igdb => "igdb",
            #[cfg(not(target_family = "wasm"))]
            Self::ArcadeDb => arcade::NAME,
            #[cfg(target_family = "wasm")]
            Self::ArcadeDb => "arcadedb",
        }
    }

    /// Human-readable label shown in the UI.
    pub fn label(self) -> &'static str {
        match self {
            Self::RegVault => crate::i18n::t("settings.metadata.regvault_default"),
            Self::Igdb => crate::i18n::t("settings.metadata.igdb_twitch"),
            Self::ArcadeDb => "Arcade Italia",
        }
    }

    /// Its name alone.
    pub fn short(self) -> &'static str {
        match self {
            Self::RegVault => "REG-Vault",
            Self::Igdb => "IGDB",
            Self::ArcadeDb => "Arcade Italia",
        }
    }

    /// **The provider that a scan asks**, in words: `system`'s, or for the whole library (`None`)
    /// the consoles' and, where there are arcade games, theirs.
    pub fn named(consoles: Self, arcade: Self, system: Option<usize>, has_arcade: bool) -> String {
        let folder = system.map(|at| SYSTEMS[at].folder);
        match folder {
            Some(crate::identify::ARCADE_FOLDER) => arcade.short().into(),
            Some(crate::identify::NX2_FOLDER) => Self::Igdb.short().into(),
            None if has_arcade && arcade != consoles => {
                format!("{} + {}", consoles.short(), arcade.short())
            }
            _ => consoles.short().into(),
        }
    }

    /// Parses from `settings.txt`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "regvault" => Some(Self::RegVault),
            "igdb" => Some(Self::Igdb),
            #[cfg(not(target_family = "wasm"))]
            arcade::NAME => Some(Self::ArcadeDb),
            #[cfg(target_family = "wasm")]
            "arcadedb" => Some(Self::ArcadeDb),
            _ => None,
        }
    }
}

/// Live status of a user-triggered scrape batch.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScrapeProgress {
    /// What is being scraped (e.g. a title name or `"SNES"`).
    pub label: String,
    /// Games processed so far.
    pub done: usize,
    /// Total games queued.
    pub total: usize,
    /// Games matched with metadata.
    pub matched: usize,
    /// Games with no match found.
    pub missed: usize,
    /// Games that their service could not be asked about.
    pub unreached: usize,
    /// The game that is being scraped, and the provider that is asked about it.
    pub now: String,
    /// See `now`.
    pub provider: ProviderChoice,
    /// Whether it waits to ask the service again.
    pub waiting: bool,
    /// Whether scraping is still actively running.
    pub active: bool,
    /// Whether it stopped before its end for a reason that the player has to know.
    pub stopped: bool,
    /// Final or stop note (e.g. finished summary, cancelled, or daily limit reached).
    pub note: Option<String>,
}

impl ScrapeProgress {
    /// Whether it is on the screen: while it runs, and after a scan of several games stopped
    /// before its end, until the player has read why.
    pub fn shown(&self) -> bool {
        self.active || (self.stopped && self.total > 1)
    }

    /// How far it is, from 0 to 1.
    pub fn share(&self) -> f32 {
        if self.total == 0 { 0.0 } else { self.done as f32 / self.total as f32 }
    }

    /// What it says of itself, in a line.
    pub fn says(&self) -> String {
        let at = format!("{}  {} / {}", self.label, self.done, self.total);
        match &self.note {
            Some(why) if self.stopped => format!("{at}  ·  {why}"),
            _ if self.waiting => format!("{at}  ·  connection dropped, trying again..."),
            _ if self.total > 1 => format!("{at}  ·  {}", self.now),
            _ => format!("Scraping {}...", self.label),
        }
    }
}

/// Result of an interactive metadata search.
#[derive(Clone, Debug)]
pub struct SearchOutcome {
    /// Query that was searched.
    pub query: String,
    /// Provider queried.
    pub provider: ProviderChoice,
    /// Returned candidates, or error text.
    pub result: Result<Vec<Candidate>, String>,
}

/// One version of a game, as the providers are asked about it.
#[derive(Clone, Debug)]
pub struct Version {
    /// Its system, by its place in `SYSTEMS`.
    pub system: usize,
    /// What it is.
    pub identity: Identity,
    /// Its title in emuforge's lists.
    pub title: Option<Title>,
    /// Its name: the list's, or its file's.
    pub name: String,
    /// What its file's name has in brackets.
    pub tags: String,
    /// Whether it is a disc.
    pub disc: bool,
    /// The name of its set, where an arcade's catalog has it ([`Entry::set`]).
    pub set: Option<String>,
}

impl Version {
    /// A library's entry, once it is known what it is.
    pub fn of(entry: &Entry) -> Option<Self> {
        let identity = entry.identity.clone()?;
        let disc = entry.is_disc();
        Some(Self {
            system: entry.system,
            identity,
            title: entry.title,
            name: entry.name(),
            tags: entry.tags(),
            set: entry.set(),
            disc,
        })
    }

    /// Its system's folder, which the store knows it by with its id.
    pub fn folder(&self) -> &'static str {
        SYSTEMS[self.system].folder
    }

    /// The MD5s that catalogs may key it by: of the whole file, then of its data.
    pub fn md5s(&self) -> Vec<&str> {
        let mut all: Vec<&str> = Vec::new();
        for hashes in [&self.identity.file, &self.identity.data].into_iter().flatten() {
            if !all.contains(&hashes.md5.as_str()) {
                all.push(&hashes.md5);
            }
        }
        all
    }
}

/// A game as it is shown: its versions, the one that is played first first.
#[derive(Clone, Debug)]
pub struct Game {
    /// Its versions.
    pub versions: Vec<Version>,
}

impl Game {
    /// The version that it is known by.
    pub fn first(&self) -> &Version {
        &self.versions[0]
    }

    /// Its key: the system and our id of its first version.
    pub fn key(&self) -> (usize, String) {
        (self.first().system, self.first().identity.id.clone())
    }

    /// Its title in our lists, from any version.
    pub fn title(&self) -> Option<Title> {
        self.versions.iter().find_map(|v| v.title)
    }
}

/// What a provider is asked with: the network and the store.
#[cfg(not(target_family = "wasm"))]
pub struct Ask<'a> {
    /// The network.
    pub net: &'a mut net::Net,
    /// The store.
    pub store: &'a store::Store,
}

/// A record that a provider found, and the version of the game that it is of.
#[cfg(not(target_family = "wasm"))]
pub type Found = (Record, usize);

/// **A provider**: it turns what is known of a game into a record in [the one format](record).
#[cfg(not(target_family = "wasm"))]
pub trait Provider: Send {
    /// Its name, in the table of matches.
    fn name(&self) -> &'static str;

    /// Whether it is asked about this game at all, after what the providers before it said.
    fn wants(&self, _game: &Game, _known: &[Record]) -> bool {
        true
    }

    /// **What it knows of a game**, and of which version; `None` when it knows nothing.
    ///
    /// # Errors
    /// [`net::Later`]: it could not be asked now; it is asked again later.
    fn look_up(
        &mut self,
        game: &Game,
        known: &[Record],
        ask: &mut Ask<'_>,
    ) -> Result<Option<Found>, net::Later>;
}

/// The record of emuforge's own lists, which needs no network.
pub fn lists_record(title: &Title) -> Record {
    let mut record = Record {
        provider: "lists".into(),
        key: title.id.into(),
        how: How::Hash,
        credit: record::Credit {
            name: "emuforge".into(),
            link: "https://emuforge.org".into(),
            terms: "the lab's list".into(),
        },
        pictures_allowed: Some(title.pictures),
        ..Record::default()
    };
    record.titles.insert("en".into(), title.name.into());
    if !title.publisher.is_empty() {
        record.publisher = Some(title.publisher.into());
    }
    record
}

/// Local cached WebP filenames for a game's artwork classes (`data/pictures/<file>`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PictureFiles {
    /// Primary card cover (box front, hub run, or screenshot).
    pub box_art: Option<String>,
    /// Widescreen hero banner (SteamGridDB hero / fanart).
    pub hero: Option<String>,
    /// Transparent cut-out title wordmark logo (SteamGridDB logo).
    pub logo: Option<String>,
    /// Uniform 2:3 vertical grid poster (SteamGridDB grid).
    pub grid: Option<String>,
}

/// What the worker is asked to do: the app's own, or a server's ([`link`]).
enum Job {
    /// Somebody is there to be told things.
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    Hello,
    /// They left.
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    Leave,
    /// Load only what is already cached locally in SQLite and `pictures/` (never touches network).
    LoadCached(Vec<Game>),
    /// Explicitly scrape one or more games using the selected primary provider.
    Scrape { games: Vec<Game>, provider: ProviderChoice, missing_only: bool, label: String },
    /// Cancel any running batch scrape.
    CancelScrape,
    /// Interactive search returning candidate matches for one game.
    Search { game: Game, query: String, provider: ProviderChoice },
    /// Apply a user-selected candidate match to a game and fetch its artwork.
    ApplyCandidate { game: Game, candidate: Box<Candidate> },
    /// Persist manual metadata edits into `meta_player` and refresh facts immediately.
    SavePlayerEdit { game: Game, edit: PlayerEdit },
    /// Clear manual `meta_player` edits for a game and refresh facts immediately.
    ResetPlayerEdit { game: Game },
    /// Collect cached + SteamGridDB artwork candidates for one slot and stream thumbnails.
    BrowseArtwork { game: Game, slot: ArtSlot, sgdb_id: Option<u64>, query: Option<String> },
    /// Persist one artwork slot override and refresh.
    SetPlayerArtwork { game: Game, slot: ArtSlot, choice: ArtChoice },
    /// Live-test IGDB Twitch OAuth2 credentials and persist token on success.
    TestIgdb { client_id: String, client_secret: String },
    /// Live-test a personal SteamGridDB API v2 key and persist on success.
    TestSteamGridDb { api_key: String },
    /// Update active SteamGridDB artwork options (Heroes, Logos, Grids).
    SetSgdbOptions(SgdbOptions),
    /// Update which provider arcade games are asked of, and which pictures stand for one.
    SetArcade(ProviderChoice, ArcadeArt),
    /// Reload `credentials.toml` after user changes.
    ReloadCredentials,
}

/// What the worker sends back.
enum Back {
    /// What is known of a game, for each of its versions' ids.
    Facts(usize, Vec<String>, Arc<Facts>, PictureFiles),
    /// A small copy of a picture, read, or not.
    Image(String, Option<Image>),
    /// A picture that was asked for is not brought, as the player went on: it is asked for again
    /// when it is shown again.
    NotNow(String),
    /// Updated daily REG-Vault quota counter.
    Quota { regvault_today: u32, regvault_limit: u32 },
    /// Progress of a manual scrape batch.
    Progress(ScrapeProgress),
    /// Interactive search results.
    SearchResults {
        query: String,
        provider: ProviderChoice,
        result: Result<Vec<Candidate>, String>,
    },
    /// Result of live IGDB credential check.
    IgdbTest(Result<String, String>),
    /// Result of live SteamGridDB API key check.
    SgdbTest(Result<String, String>),
    /// Candidate gallery returned for the Change Artwork picker.
    ArtBrowse(ArtBrowseOutcome),
    /// Decoded lightweight thumbnail for a candidate URL in the Change Artwork picker.
    ArtThumb { url: String, image: Image },
    /// One-off notice string for the bottom bar.
    Notice(String),
    /// What was asked may never be answered: what is shown is asked about again.
    Again,
}

/// How much the small copies of pictures in memory take at most, in bytes of their pixels.
///
/// What is on the screen is never among those that go.
const IMAGE_BYTES: usize = if cfg!(target_family = "wasm") { 128 << 20 } else { 192 << 20 };

/// Maximum cached 64x36 smooth-blurred ambient backdrops kept in memory.
const BLURS: usize = 24;

/// **The metadata of the library**, for the home screen and settings screen.
pub struct Meta {
    to_worker: Sender<(u64, Job)>,
    back: Receiver<(u64, Back)>,
    to_pictures: Sender<String>,
    /// Whether the worker is on a server ([`link`]).
    remote: bool,
    /// What the player wants of the worker, which a server is told again on each connection.
    sgdb: Option<SgdbOptions>,
    arcade: Option<(ProviderChoice, ArcadeArt)>,
    facts: HashMap<usize, HashMap<String, Arc<Facts>>>,
    /// The small copy of each game's artwork files, by its system and id.
    picture_files: HashMap<usize, HashMap<String, PictureFiles>>,
    /// Groups of versions, by system and id: from the providers' groups.
    groups: HashMap<usize, HashMap<String, String>>,
    asked: HashMap<usize, std::collections::HashSet<String>>,
    images: HashMap<String, (Option<Arc<Image>>, u64)>,
    /// Cached 64x36 smooth-blurred ambient backdrops keyed by source picture filename with LRU frame.
    blurs: HashMap<String, (Arc<Image>, u64)>,
    frame: u64,
    online: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    waker: Arc<Mutex<Waker>>,
    regvault_today: u32,
    regvault_limit: u32,
    progress: Option<ScrapeProgress>,
    last_search: Option<SearchOutcome>,
    last_igdb_test: Option<Result<String, String>>,
    last_sgdb_test: Option<Result<String, String>>,
    last_art_browse: Option<ArtBrowseOutcome>,
    art_thumbs: Vec<(String, Arc<Image>)>,
    last_notice: Option<String>,
}

impl Meta {
    /// **Opens the metadata** of the library in `file`, with the data folder `data`.
    ///
    /// # Errors
    /// The library's file cannot be opened.
    #[cfg(not(target_family = "wasm"))]
    pub fn open(data: &Path, file: &Path, online: bool) -> Result<Self, String> {
        let store = store::Store::open(file)?;
        let mut groups: HashMap<usize, HashMap<String, String>> = HashMap::new();
        for (system, game, group) in store.groups() {
            if let Some(at) = crate::system(&system) {
                groups.entry(at).or_default().insert(game, group);
            }
        }
        let folder = data.join("pictures");
        let (to_worker, jobs) = channel();
        let (send, back) = channel();
        let (to_pictures, files) = channel();
        let mut meta = Self::with(to_worker, back, to_pictures, false);
        meta.groups = groups;
        meta.regvault_today = store.requests(net::REGVAULT.name, net::today());
        meta.regvault_limit = net::REGVAULT.per_day;
        meta.set_online(online);
        start_pictures(files, folder.clone(), send.clone(), meta.waker.clone());
        worker::start(
            store,
            jobs,
            send,
            worker::Shared {
                online: meta.online.clone(),
                paused: meta.paused.clone(),
                cancel: meta.cancel.clone(),
                waker: meta.waker.clone(),
                data: data.to_owned(),
                folder,
            },
        );
        Ok(meta)
    }

    /// **The metadata of a library that is on a server** ([`link`]), and the other end of it,
    /// which takes what is asked there.
    pub fn remote() -> (Self, link::Remote) {
        let (to_worker, jobs) = channel();
        let (send, back) = channel();
        let (to_pictures, pictures) = channel();
        let meta = Self::with(to_worker, back, to_pictures, true);
        let remote = link::Remote::new(jobs, pictures, send, meta.waker.clone());
        (meta, remote)
    }

    fn with(
        to_worker: Sender<(u64, Job)>,
        back: Receiver<(u64, Back)>,
        to_pictures: Sender<String>,
        remote: bool,
    ) -> Self {
        Self {
            to_worker,
            back,
            to_pictures,
            remote,
            sgdb: None,
            arcade: None,
            facts: HashMap::new(),
            picture_files: HashMap::new(),
            groups: HashMap::new(),
            asked: HashMap::new(),
            images: HashMap::new(),
            blurs: HashMap::new(),
            frame: 0,
            online: Arc::new(AtomicBool::new(true)),
            paused: Arc::new(AtomicBool::new(false)),
            cancel: Arc::new(AtomicBool::new(false)),
            waker: Arc::new(Mutex::new(Waker::none())),
            regvault_today: 0,
            regvault_limit: 1000,
            progress: None,
            last_search: None,
            last_igdb_test: None,
            last_sgdb_test: None,
            last_art_browse: None,
            art_thumbs: Vec::new(),
            last_notice: None,
        }
    }

    /// Whether the worker is on a server, with its accounts and its files.
    pub fn is_remote(&self) -> bool {
        self.remote
    }

    fn ask(&self, job: Job) {
        // An app's own worker has one who asks, and a server numbers them itself.
        let _ = self.to_worker.send((0, job));
    }

    /// What wakes the app when something was found.
    pub fn set_waker(&mut self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = waker;
    }

    /// Turns online lookups on or off, at once.
    pub fn set_online(&self, on: bool) {
        self.online.store(on, Ordering::Relaxed);
    }

    /// Whether online lookups are allowed.
    pub fn online(&self) -> bool {
        self.online.load(Ordering::Relaxed)
    }

    /// Makes the worker pause while a game runs.
    pub fn pause(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    /// Loads only locally cached metadata and local pictures for these games (zero network calls).
    pub fn want(&mut self, games: Vec<Game>) {
        let new: Vec<Game> = games
            .into_iter()
            .filter(|g| {
                let (sys, id) = g.key();
                self.asked.entry(sys).or_default().insert(id)
            })
            .collect();
        if !new.is_empty() {
            self.ask(Job::LoadCached(new));
        }
    }

    /// Explicitly scrapes one or more games online using `provider`.
    pub fn scrape(
        &mut self,
        games: Vec<Game>,
        provider: ProviderChoice,
        missing_only: bool,
        label: impl Into<String>,
    ) {
        self.cancel.store(false, Ordering::Release);
        self.ask(Job::Scrape { games, provider, missing_only, label: label.into() });
    }

    /// Cancels an in-progress batch scrape.
    pub fn cancel_scrape(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.progress = None;
        self.ask(Job::CancelScrape);
    }

    /// Runs an interactive metadata search for a game.
    pub fn search(&mut self, game: Game, query: String, provider: ProviderChoice) {
        self.last_search = None;
        self.ask(Job::Search { game, query, provider });
    }

    /// Applies a chosen candidate match from interactive search.
    pub fn apply_candidate(&mut self, game: Game, candidate: Candidate) {
        self.ask(Job::ApplyCandidate { game, candidate: Box::new(candidate) });
    }

    /// Saves manual metadata edits for a game into `meta_player`.
    pub fn save_player_edit(&mut self, game: Game, edit: PlayerEdit) {
        self.ask(Job::SavePlayerEdit { game, edit });
    }

    /// Resets manual metadata edits for a game.
    pub fn reset_player_edit(&mut self, game: Game) {
        self.ask(Job::ResetPlayerEdit { game });
    }

    /// Queries available artwork candidates (local cached providers + SteamGridDB) for one slot.
    pub fn browse_artwork(
        &mut self,
        game: Game,
        slot: ArtSlot,
        sgdb_id: Option<u64>,
        query: Option<String>,
    ) {
        self.last_art_browse = None;
        self.art_thumbs.clear();
        self.ask(Job::BrowseArtwork { game, slot, sgdb_id, query });
    }

    /// Pins, imports, hides, or resets a single artwork slot in `meta_player` and refreshes live.
    pub fn set_player_artwork(&mut self, game: Game, slot: ArtSlot, choice: ArtChoice) {
        self.ask(Job::SetPlayerArtwork { game, slot, choice });
    }

    /// Runs a live IGDB credential verification test.
    pub fn test_igdb(&mut self, client_id: String, client_secret: String) {
        self.last_igdb_test = None;
        self.ask(Job::TestIgdb { client_id, client_secret });
    }

    /// Runs a live SteamGridDB API v2 personal key verification test and persists on success.
    pub fn test_steamgriddb(&mut self, api_key: String) {
        self.last_sgdb_test = None;
        self.ask(Job::TestSteamGridDb { api_key });
    }

    /// Updates which SteamGridDB artwork classes (Heroes, Logos, Grids) are fetched on scrape.
    pub fn set_sgdb_options(&mut self, options: SgdbOptions) {
        self.sgdb = Some(options);
        self.ask(Job::SetSgdbOptions(options));
    }

    /// Which provider arcade games are asked of from now on, whatever the other systems' is, and
    /// which pictures stand for one: the games of `system` are shown again.
    pub fn set_arcade(&mut self, system: Option<usize>, provider: ProviderChoice, art: ArcadeArt) {
        self.arcade = Some((provider, art));
        self.ask(Job::SetArcade(provider, art));
        if let Some(system) = system {
            self.asked.remove(&system);
        }
    }

    /// Reloads `credentials.toml` in the worker thread.
    pub fn reload_credentials(&self) {
        self.ask(Job::ReloadCredentials);
    }

    /// REG-Vault requests made today (UTC).
    pub fn regvault_today(&self) -> u32 {
        self.regvault_today
    }

    /// REG-Vault daily API request ceiling (1,000).
    pub fn regvault_limit(&self) -> u32 {
        self.regvault_limit
    }

    /// Active or most recent scrape progress.
    pub fn progress(&self) -> Option<&ScrapeProgress> {
        self.progress.as_ref()
    }

    /// Dismisses a finished scrape progress banner.
    pub fn clear_progress(&mut self) {
        if self.progress.as_ref().is_some_and(|p| !p.active) {
            self.progress = None;
        }
    }

    /// Takes the latest interactive search outcome if arrived.
    pub fn take_search(&mut self) -> Option<SearchOutcome> {
        self.last_search.take()
    }

    /// Takes the latest IGDB test connection result if arrived.
    pub fn take_igdb_test(&mut self) -> Option<Result<String, String>> {
        self.last_igdb_test.take()
    }

    /// Takes the latest SteamGridDB key test result if arrived.
    pub fn take_sgdb_test(&mut self) -> Option<Result<String, String>> {
        self.last_sgdb_test.take()
    }

    /// Takes the latest Change Artwork candidate list if arrived.
    pub fn take_art_browse(&mut self) -> Option<ArtBrowseOutcome> {
        self.last_art_browse.take()
    }

    /// Drains any newly decoded artwork candidate thumbnails.
    pub fn take_art_thumbs(&mut self) -> Vec<(String, Arc<Image>)> {
        std::mem::take(&mut self.art_thumbs)
    }

    /// Takes any one-off worker notice.
    pub fn take_notice(&mut self) -> Option<String> {
        self.last_notice.take()
    }

    /// Whether any provider-supplied cross-region version groups are stored.
    pub fn has_groups(&self) -> bool {
        self.groups.values().any(|m| !m.is_empty())
    }

    /// Whether a game's cached metadata was loaded (zero-allocation borrowed lookup).
    pub fn was_asked_id(&self, system: usize, id: &str) -> bool {
        self.asked.get(&system).is_some_and(|set| set.contains(id))
    }

    /// Whether a game's cached metadata was loaded.
    pub fn was_asked(&self, key: &(usize, String)) -> bool {
        self.was_asked_id(key.0, &key.1)
    }

    /// Takes what was found, and says whether anything changed, and whether a group did.
    pub fn take_found(&mut self) -> (bool, bool) {
        let (mut changed, mut grouped) = (false, false);
        let mut again = false;
        for (_, back) in self.back.try_iter() {
            changed = true;
            match back {
                Back::Facts(system, ids, facts, files) => {
                    let sys_groups = self.groups.entry(system).or_default();
                    let sys_files = self.picture_files.entry(system).or_default();
                    let sys_facts = self.facts.entry(system).or_default();
                    for id in ids {
                        if let Some(group) = &facts.group
                            && sys_groups.get(&id) != Some(group)
                        {
                            sys_groups.insert(id.clone(), group.clone());
                            grouped = true;
                        }
                        sys_files.insert(id.clone(), files.clone());
                        sys_facts.insert(id, facts.clone());
                    }
                }
                Back::NotNow(file) => {
                    if self.images.get(&file).is_some_and(|(image, _)| image.is_none()) {
                        self.images.remove(&file);
                    }
                }
                Back::Image(file, image) => {
                    self.images.insert(file, (image.map(Arc::new), self.frame));
                }
                Back::Quota { regvault_today, regvault_limit } => {
                    self.regvault_today = regvault_today;
                    self.regvault_limit = regvault_limit;
                }
                Back::Progress(p) => {
                    self.progress = Some(p);
                }
                Back::SearchResults { query, provider, result } => {
                    self.last_search = Some(SearchOutcome { query, provider, result });
                }
                Back::IgdbTest(res) => {
                    self.last_igdb_test = Some(res);
                }
                Back::SgdbTest(res) => {
                    self.last_sgdb_test = Some(res);
                }
                Back::ArtBrowse(outcome) => {
                    self.last_art_browse = Some(outcome);
                }
                Back::ArtThumb { url, image } => {
                    self.art_thumbs.push((url, Arc::new(image)));
                }
                Back::Notice(msg) => {
                    self.last_notice = Some(msg);
                }
                Back::Again => {
                    again = true;
                    self.asked.clear();
                    // A picture that was asked for and did not come has no image yet.
                    self.images.retain(|_, (image, _)| image.is_some());
                    self.progress = None;
                    grouped = true;
                }
            }
        }
        if again {
            if let Some(options) = self.sgdb {
                self.ask(Job::SetSgdbOptions(options));
            }
            if let Some((provider, art)) = self.arcade {
                self.ask(Job::SetArcade(provider, art));
            }
        }
        (changed, grouped)
    }

    /// What is known of a version, by its system and id.
    pub fn facts(&self, system: usize, id: &str) -> Option<&Facts> {
        self.facts.get(&system)?.get(id).map(|f| &**f)
    }

    /// Shared handle to what is known of a version without cloning [`Facts`].
    pub fn facts_arc(&self, system: usize, id: &str) -> Option<Arc<Facts>> {
        self.facts.get(&system)?.get(id).cloned()
    }

    /// The provider's group of a version, which joins it to others.
    pub fn group(&self, system: usize, id: &str) -> Option<&str> {
        self.groups.get(&system)?.get(id).map(String::as_str)
    }

    fn load_image_file(&mut self, file: &str) -> Option<Arc<Image>> {
        if let Some((image, used)) = self.images.get_mut(file) {
            *used = self.frame;
            return image.clone();
        }
        let owned = file.to_owned();
        self.images.insert(owned.clone(), (None, self.frame));
        let _ = self.to_pictures.send(owned);
        None
    }

    /// **The picture of a version**, when its small copy was read; it is read when asked for.
    pub fn picture(&mut self, system: usize, id: &str) -> Option<Arc<Image>> {
        let file = self.picture_files.get(&system)?.get(id)?.box_art.as_deref()?;
        if let Some((image, used)) = self.images.get_mut(file) {
            *used = self.frame;
            return image.clone();
        }
        let file = file.to_owned();
        self.load_image_file(&file)
    }

    /// Uniform 2:3 SteamGridDB grid cover of a version, when cached.
    pub fn grid(&mut self, system: usize, id: &str) -> Option<Arc<Image>> {
        let file = self.picture_files.get(&system)?.get(id)?.grid.as_deref()?;
        if let Some((image, used)) = self.images.get_mut(file) {
            *used = self.frame;
            return image.clone();
        }
        let file = file.to_owned();
        self.load_image_file(&file)
    }

    /// Widescreen Hero banner of a version (SteamGridDB Hero or fanart), when cached.
    pub fn hero(&mut self, system: usize, id: &str) -> Option<Arc<Image>> {
        let file = self.picture_files.get(&system)?.get(id)?.hero.as_deref()?;
        if let Some((image, used)) = self.images.get_mut(file) {
            *used = self.frame;
            return image.clone();
        }
        let file = file.to_owned();
        self.load_image_file(&file)
    }

    /// Transparent game title wordmark logo of a version (SteamGridDB Logo), when cached.
    pub fn logo(&mut self, system: usize, id: &str) -> Option<Arc<Image>> {
        let file = self.picture_files.get(&system)?.get(id)?.logo.as_deref()?;
        if let Some((image, used)) = self.images.get_mut(file) {
            *used = self.frame;
            return image.clone();
        }
        let file = file.to_owned();
        self.load_image_file(&file)
    }

    /// Cached 64x36 smooth-blurred ambient backdrop for a version (derived from its Hero banner
    /// when available, otherwise from its box art). Computed once per cached image file.
    pub fn hero_blur(&mut self, system: usize, id: &str) -> Option<Arc<Image>> {
        let files = self.picture_files.get(&system)?.get(id)?;
        let file = files.hero.as_deref().or(files.grid.as_deref()).or(files.box_art.as_deref())?;
        if let Some((blur, used)) = self.blurs.get_mut(file) {
            *used = self.frame;
            return Some(blur.clone());
        }
        let file_owned = file.to_owned();
        let img = self.load_image_file(&file_owned)?;
        let blurred = Arc::new(img.blur_small(64, 36));
        if self.blurs.len() >= BLURS
            && let Some(oldest) =
                self.blurs.iter().min_by_key(|(_, (_, u))| *u).map(|(k, _)| k.clone())
        {
            self.blurs.remove(&oldest);
        }
        self.blurs.insert(file_owned, (blurred.clone(), self.frame));
        Some(blurred)
    }

    /// Notes that a frame was drawn: the pictures that were not used for longest go first when
    /// there are too many.
    pub fn drawn(&mut self) {
        self.frame += 1;
        let bytes = |image: &Option<Arc<Image>>| image.as_ref().map_or(0, |image| image.bytes());
        let mut all: usize = self.images.values().map(|(image, _)| bytes(image)).sum();
        if all > IMAGE_BYTES {
            let mut ages: Vec<(u64, usize, String)> = (self.images.iter())
                .filter(|(_, (image, used))| image.is_some() && *used + 2 < self.frame)
                .map(|(file, (image, used))| (*used, bytes(image), file.clone()))
                .collect();
            ages.sort();
            for (_, size, file) in ages {
                if all <= IMAGE_BYTES {
                    break;
                }
                all -= size;
                self.images.remove(&file);
                self.blurs.remove(&file);
            }
        }
    }

    /// **Has the pictures of a game read that is not shown yet**, but near what is: its cover, and
    /// with `whole` its banner and logo too. Asked for before what is shown, they come after it.
    pub fn read_ahead(&mut self, system: usize, id: &str, whole: bool) {
        if self.grid(system, id).is_none() {
            let _ = self.picture(system, id);
        }
        if whole {
            let _ = (self.hero(system, id), self.logo(system, id));
        }
    }
}

/// What [`start_worker`] gives: where it is asked, and where it answers.
#[cfg(not(target_family = "wasm"))]
type Line = (Sender<(u64, Job)>, Receiver<(u64, Back)>);

/// A worker without a [`Meta`], for a server.
#[cfg(not(target_family = "wasm"))]
fn start_worker(data: &Path, file: &Path) -> Result<Line, String> {
    let store = store::Store::open(file)?;
    let (to_worker, jobs) = channel();
    let (send, back) = channel();
    worker::start(
        store,
        jobs,
        send,
        worker::Shared {
            online: Arc::new(AtomicBool::new(true)),
            paused: Arc::default(),
            cancel: Arc::default(),
            waker: Arc::new(Mutex::new(Waker::none())),
            data: data.to_owned(),
            folder: data.join("pictures"),
        },
    );
    Ok((to_worker, back))
}

/// The thread that reads small copies of pictures from `folder`.
#[cfg(not(target_family = "wasm"))]
fn start_pictures(
    files: Receiver<String>,
    folder: PathBuf,
    send: Sender<(u64, Back)>,
    waker: Arc<Mutex<Waker>>,
) {
    let spawned = std::thread::Builder::new().name("pictures".into()).spawn(move || {
        let mut files = link::Pictures::new(files);
        while let Some(name) = files.wait(|_| {}) {
            let image = pictures::load(&folder.join(&name));
            if send.send((0, Back::Image(name, image))).is_err() {
                return;
            }
            waker.lock().unwrap_or_else(PoisonError::into_inner).wake();
        }
    });
    if let Err(e) = spawned {
        log::error!(target: "meta", "cannot start reading pictures: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_names_the_provider_that_it_asks() {
        let (igdb, adb) = (ProviderChoice::Igdb, ProviderChoice::ArcadeDb);
        assert_eq!(ProviderChoice::named(igdb, adb, None, false), "IGDB");
        assert_eq!(ProviderChoice::named(igdb, adb, None, true), "IGDB + Arcade Italia");
        assert_eq!(ProviderChoice::named(igdb, igdb, None, true), "IGDB");
        assert_eq!(ProviderChoice::named(igdb, adb, crate::system("nes"), true), "IGDB");
        if let Some(arcade) = crate::system(crate::identify::ARCADE_FOLDER) {
            assert_eq!(ProviderChoice::named(igdb, adb, Some(arcade), true), "Arcade Italia");
        }
        if let Some(nx2) = crate::system(crate::identify::NX2_FOLDER) {
            assert_eq!(
                ProviderChoice::named(ProviderChoice::RegVault, adb, Some(nx2), true),
                "IGDB"
            );
        }
    }

    #[test]
    fn a_scan_that_stopped_stays_with_its_reason() {
        let mut scan = ScrapeProgress {
            label: "Arcade".into(),
            done: 3,
            total: 16,
            now: "Galaga".into(),
            active: true,
            ..ScrapeProgress::default()
        };
        assert!(scan.shown() && scan.says().contains("3 / 16") && scan.says().contains("Galaga"));
        scan.waiting = true;
        assert!(scan.says().contains("trying again"));
        (scan.active, scan.stopped, scan.note) = (false, true, Some("Away".into()));
        assert!(scan.shown() && scan.says().contains("Away"));
        // One that came to its end, and one game alone, only say so once.
        assert!(!ScrapeProgress { stopped: false, ..scan.clone() }.shown());
        assert!(!ScrapeProgress { total: 1, ..scan }.shown());
    }
}
