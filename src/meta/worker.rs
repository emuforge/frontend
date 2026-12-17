//! **The metadata worker thread**: handles cached SQLite reads while browsing (zero network
//! requests on scroll) and executes explicit, user-triggered online jobs: per-title and per-system
//! scraping (REG-Vault, IGDB, Hasheous, Hub), interactive candidate search, manual metadata edits,
//! and live IGDB credential tests.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use forge_app::standalone::Waker;
use sha1::{Digest, Sha1};

use super::creds::Credentials;
use super::net::{self, ARCADE, Answer, HUB, IGDB, Later, Net, REGVAULT, STEAMGRIDDB, Service};
use super::record::{
    self, ArcadeArt, ArtBrowseOutcome, ArtCandidate, ArtChoice, ArtGameMatch, ArtSlot, Candidate,
    HIDE_ART_URL, How, Kind, LOCAL_ART_PREFIX, Picture, PlayerEdit, Record,
};
use super::store::{ASK_AGAIN, Fetched, Match, Store};
use super::{
    Ask, Back, Game, PictureFiles, Provider, ProviderChoice, ScrapeProgress, arcade, hasheous, hub,
    igdb, lists_record, pictures, regvault, steamgriddb,
};

/// What the UI asks the metadata thread to do.
pub(super) enum Job {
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
    /// Persist one artwork slot override (`Url`, `LocalFile`, `Hide`, or `Reset`) and refresh.
    SetPlayerArtwork { game: Game, slot: ArtSlot, choice: ArtChoice },
    /// Live-test IGDB Twitch OAuth2 credentials and persist token on success.
    TestIgdb { client_id: String, client_secret: String },
    /// Live-test a personal SteamGridDB API v2 key and persist on success.
    TestSteamGridDb { api_key: String },
    /// Update active SteamGridDB artwork options (Heroes, Logos, Grids).
    SetSgdbOptions(steamgriddb::Options),
    /// Update which provider arcade games are asked of, and which pictures stand for one.
    SetArcade(ProviderChoice, ArcadeArt),
    /// Reload `credentials.toml` after user changes.
    ReloadCredentials,
}

/// Shared state between the UI and the metadata thread.
pub(super) struct Shared {
    pub online: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
    pub cancel: Arc<AtomicBool>,
    pub waker: Arc<Mutex<Waker>>,
    /// The app data folder (for `credentials.toml`).
    pub data: PathBuf,
    /// The folder of resized local pictures (`data/pictures`).
    pub folder: PathBuf,
}

pub(super) fn start(store: Store, jobs: Receiver<Job>, send: Sender<Back>, shared: Shared) {
    let spawned = std::thread::Builder::new()
        .name("meta".into())
        .spawn(move || run(&store, &jobs, &send, &shared));
    if let Err(e) = spawned {
        log::error!(target: "meta", "cannot start metadata worker: {e}");
    }
}

struct ActiveBatch {
    label: String,
    provider: ProviderChoice,
    missing_only: bool,
    queue: VecDeque<Game>,
    total: usize,
    done: usize,
    matched: usize,
    missed: usize,
    unreached: usize,
    /// The provider of the first game of the queue.
    asked: ProviderChoice,
    /// How many times the first game of the queue could not be asked about.
    tries: u32,
    /// When its service may be asked again.
    not_before: Option<Instant>,
}

/// How many times a game is tried whose service drops the connection. Then the next one is.
const TRIES: u32 = 3;

/// The longest wait for a service in a scan. One that is longer ends the scan.
const PATIENCE: Duration = Duration::from_secs(60);

impl ActiveBatch {
    /// How far it is.
    fn progress(&self) -> ScrapeProgress {
        ScrapeProgress {
            label: self.label.clone(),
            done: self.done,
            total: self.total,
            matched: self.matched,
            missed: self.missed,
            unreached: self.unreached,
            now: self.queue.front().map(|g| g.first().name.clone()).unwrap_or_default(),
            provider: self.asked,
            waiting: self.not_before.is_some(),
            active: !self.queue.is_empty(),
            stopped: false,
            note: None,
        }
    }

    /// How long it still waits.
    fn wait(&self) -> Option<Duration> {
        self.not_before?.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())
    }

    /// Its service cannot be asked for `wait`: the game is tried again then, or left out after
    /// [`TRIES`]. It says whether the scan goes on.
    fn put_off(&mut self, wait: Duration) -> bool {
        if wait > PATIENCE {
            return false;
        }
        self.not_before = Some(Instant::now() + wait);
        self.tries += 1;
        if self.tries >= TRIES {
            self.queue.pop_front();
            (self.tries, self.done, self.unreached) = (0, self.done + 1, self.unreached + 1);
        }
        true
    }

    /// What it says at its end.
    fn summary(&self) -> String {
        let mut text =
            format!("Finished {}: {} matched, {} missed", self.label, self.matched, self.missed);
        if self.unreached > 0 {
            text.push_str(&format!(", {} not reached (scan again for them)", self.unreached));
        }
        text
    }
}

fn run(store: &Store, jobs: &Receiver<Job>, send: &Sender<Back>, shared: &Shared) {
    let mut net = Net::new(shared.online.clone());
    let mut creds = Credentials::read(&shared.data);
    let mut hasheous = hasheous::Hasheous;
    let mut hub = hub::Hub::default();
    let mut regvault = regvault::RegVault;
    let mut sgdb_opts = steamgriddb::Options::default();
    let mut art = ArcadeArt::default();
    let mut arcade_provider = ProviderChoice::ArcadeDb;
    let mut cached_queue: VecDeque<Game> = VecDeque::new();
    let mut thumb_queue: VecDeque<(String, ArtSlot)> = VecDeque::new();
    let mut batch: Option<ActiveBatch> = None;
    let mut sent: HashMap<(usize, String), u64> = HashMap::new();

    // Send initial daily quota reading immediately.
    let _ = send.send(Back::Quota {
        regvault_today: store.requests(REGVAULT.name, net::today()),
        regvault_limit: REGVAULT.per_day,
    });
    wake(shared);

    loop {
        let shown_first = !cached_queue.is_empty() || !thumb_queue.is_empty();
        let wait = batch.as_ref().and_then(ActiveBatch::wait);
        let next_job = if shown_first || (batch.is_some() && wait.is_none()) {
            jobs.try_recv().ok()
        } else if let Some(wait) = wait {
            match jobs.recv_timeout(wait) {
                Ok(job) => Some(job),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match jobs.recv() {
                Ok(job) => Some(job),
                Err(_) => return,
            }
        };

        for job in next_job.into_iter().chain(jobs.try_iter()) {
            match job {
                Job::LoadCached(games) => {
                    for game in games.into_iter().rev() {
                        cached_queue.push_front(game);
                    }
                }
                Job::Scrape { games, provider, missing_only, label } => {
                    shared.cancel.store(false, Ordering::Release);
                    let total = games.len();
                    if total == 0 {
                        let _ = send.send(Back::Progress(ScrapeProgress {
                            label,
                            note: Some("Nothing to scrape".into()),
                            ..ScrapeProgress::default()
                        }));
                        wake(shared);
                        continue;
                    }
                    let started = ActiveBatch {
                        label,
                        provider,
                        missing_only,
                        queue: games.into(),
                        total,
                        done: 0,
                        matched: 0,
                        missed: 0,
                        unreached: 0,
                        asked: provider,
                        tries: 0,
                        not_before: None,
                    };
                    let _ = send.send(Back::Progress(started.progress()));
                    batch = Some(started);
                    wake(shared);
                }
                Job::CancelScrape => {
                    shared.cancel.store(true, Ordering::Release);
                    if let Some(b) = batch.take() {
                        let _ = send.send(Back::Progress(ScrapeProgress {
                            active: false,
                            note: Some("Cancelled".into()),
                            ..b.progress()
                        }));
                        wake(shared);
                    }
                }
                Job::Search { game, query, provider } => {
                    let first = game.first();
                    let folder = crate::SYSTEMS[first.system].folder;
                    let result = match provider {
                        ProviderChoice::ArcadeDb => arcade::search(&game, &query, &mut net, store),
                        ProviderChoice::RegVault => {
                            regvault::RegVault::search(folder, first.disc, &query, &mut net, store)
                        }
                        ProviderChoice::Igdb => igdb::search(
                            folder,
                            first.disc,
                            &query,
                            &mut creds,
                            &shared.data,
                            &mut net,
                            store,
                        ),
                    };
                    send_quota(store, send);
                    let _ = send.send(Back::SearchResults { query, provider, result });
                    wake(shared);
                }
                Job::ApplyCandidate { game, candidate } => {
                    let first = game.first();
                    let (system, id) = (first.folder(), first.identity.id.as_str());
                    let record = if let Some(mut rec) = candidate.record {
                        rec.how = How::Player;
                        Ok(Some(rec))
                    } else if candidate.provider == "regvault" {
                        regvault::RegVault::fetch_candidate(
                            &candidate.system_key,
                            &candidate.key,
                            &mut net,
                            store,
                        )
                    } else {
                        Ok(None)
                    };
                    if let Ok(Some(mut rec)) = record {
                        rec.how = How::Player;
                        let today = net::today();
                        store.keep_record(&rec, today);
                        for version in &game.versions {
                            let found = Match {
                                provider: rec.provider.clone(),
                                key: Some(rec.key.clone()),
                                how: How::Player,
                                day: today,
                            };
                            store.keep_match(version.folder(), &version.identity.id, &found, None);
                        }
                        let (facts, file) = load_and_fetch_picture(
                            &game,
                            store,
                            &mut net,
                            &shared.folder,
                            art,
                            true,
                        );
                        send_quota(store, send);
                        emit_facts(&game, facts, file, &mut sent, send, shared, true);
                    } else {
                        let _ = send.send(Back::Notice(format!(
                            "Could not fetch details for {}",
                            candidate.title
                        )));
                        wake(shared);
                    }
                    let _ = (system, id);
                }
                Job::SavePlayerEdit { game, edit } => {
                    let first = game.first();
                    let (system, id) = (first.folder(), first.identity.id.as_str());
                    let pairs = [
                        ("title", edit.title.trim()),
                        ("year", edit.year.trim()),
                        ("developer", edit.developer.trim()),
                        ("publisher", edit.publisher.trim()),
                        ("genre", edit.genres.trim()),
                        ("players", edit.players.trim()),
                        ("description", edit.description.trim()),
                    ];
                    for version in &game.versions {
                        for (field, val) in pairs {
                            let val = (!val.is_empty()).then_some(val);
                            let _ = store.set_player(
                                version.folder(),
                                &version.identity.id,
                                field,
                                val,
                            );
                        }
                    }
                    let _ = (system, id);
                    let (facts, file) =
                        load_and_fetch_picture(&game, store, &mut net, &shared.folder, art, false);
                    emit_facts(&game, facts, file, &mut sent, send, shared, true);
                }
                Job::ResetPlayerEdit { game } => {
                    for version in &game.versions {
                        let _ = store.clear_player(version.folder(), &version.identity.id);
                    }
                    let (facts, file) =
                        load_and_fetch_picture(&game, store, &mut net, &shared.folder, art, false);
                    emit_facts(&game, facts, file, &mut sent, send, shared, true);
                }
                Job::BrowseArtwork { game, slot, sgdb_id, query } => {
                    thumb_queue.clear();
                    let outcome = browse_artwork_candidates(
                        &game,
                        slot,
                        sgdb_id,
                        query.as_deref(),
                        &creds,
                        &mut net,
                        store,
                        art,
                    );
                    for cand in &outcome.candidates {
                        thumb_queue.push_back((cand.thumb_url.clone(), slot));
                    }
                    let _ = send.send(Back::ArtBrowse(outcome));
                    wake(shared);
                }
                Job::SetPlayerArtwork { game, slot, choice } => {
                    thumb_queue.clear();
                    let field = slot.player_field();
                    let mut fetch_now = false;
                    let notice: Option<String> = match choice {
                        ArtChoice::Reset => {
                            for version in &game.versions {
                                let _ = store.set_player(
                                    version.folder(),
                                    &version.identity.id,
                                    field,
                                    None,
                                );
                            }
                            Some(format!("Restored automatic {} artwork", slot.label()))
                        }
                        ArtChoice::Hide => {
                            for version in &game.versions {
                                let _ = store.set_player(
                                    version.folder(),
                                    &version.identity.id,
                                    field,
                                    Some(HIDE_ART_URL),
                                );
                            }
                            Some(format!("Hidden {} for this game", slot.label()))
                        }
                        ArtChoice::Url(url) => {
                            for version in &game.versions {
                                let _ = store.set_player(
                                    version.folder(),
                                    &version.identity.id,
                                    field,
                                    Some(&url),
                                );
                            }
                            fetch_now = !url.starts_with(LOCAL_ART_PREFIX);
                            Some(format!("Updated {} artwork", slot.label()))
                        }
                        ArtChoice::LocalFile(path) => match std::fs::read(&path) {
                            Ok(bytes) => {
                                if bytes.len() as u64 > pictures::MOST_BYTES {
                                    Some("Image file is too large (max 6 MB)".into())
                                } else {
                                    let max_side = match slot {
                                        ArtSlot::Hero => pictures::SMALL_HERO,
                                        ArtSlot::Logo => pictures::SMALL_LOGO,
                                        ArtSlot::Cover => pictures::SMALL_GRID,
                                    };
                                    let hash: String = Sha1::digest(&bytes)
                                        .iter()
                                        .take(10)
                                        .map(|b| format!("{b:02x}"))
                                        .collect();
                                    let name = format!("local_{hash}");
                                    match pictures::keep_sized(
                                        &bytes,
                                        &shared.folder,
                                        &name,
                                        max_side,
                                    ) {
                                        Ok(file) => {
                                            let val = format!("{LOCAL_ART_PREFIX}{file}");
                                            for version in &game.versions {
                                                let _ = store.set_player(
                                                    version.folder(),
                                                    &version.identity.id,
                                                    field,
                                                    Some(&val),
                                                );
                                            }
                                            Some(format!("Applied local {} image", slot.label()))
                                        }
                                        Err(e) => Some(format!("Could not read image: {e}")),
                                    }
                                }
                            }
                            Err(e) => Some(format!("Could not open image file: {e}")),
                        },
                    };
                    let (facts, file) = load_and_fetch_picture(
                        &game,
                        store,
                        &mut net,
                        &shared.folder,
                        art,
                        fetch_now,
                    );
                    emit_facts(&game, facts, file, &mut sent, send, shared, true);
                    if let Some(msg) = notice {
                        let _ = send.send(Back::Notice(msg));
                        wake(shared);
                    }
                }
                Job::TestIgdb { client_id, client_secret } => {
                    // Always allow explicit test even if global online toggle is off? Respect online.
                    let prev_online = shared.online.swap(true, Ordering::Relaxed);
                    let res = igdb::test_connection(
                        &client_id,
                        &client_secret,
                        &shared.data,
                        &mut net,
                        store,
                    );
                    shared.online.store(prev_online, Ordering::Relaxed);
                    let msg = match res {
                        Ok((status, updated)) => {
                            creds = updated;
                            Ok(status)
                        }
                        Err(e) => Err(e),
                    };
                    let _ = send.send(Back::IgdbTest(msg));
                    wake(shared);
                }
                Job::TestSteamGridDb { api_key } => {
                    let prev_online = shared.online.swap(true, Ordering::Relaxed);
                    let res = steamgriddb::test_key(&api_key, &mut net, store);
                    shared.online.store(prev_online, Ordering::Relaxed);
                    let msg = match res {
                        Ok(status) => {
                            creds.steamgriddb_api_key = api_key.trim().to_owned();
                            let _ = creds.write(&shared.data);
                            Ok(status)
                        }
                        Err(e) => Err(e),
                    };
                    let _ = send.send(Back::SgdbTest(msg));
                    wake(shared);
                }
                Job::SetSgdbOptions(opts) => {
                    sgdb_opts = opts;
                }
                Job::SetArcade(provider, chosen) => (arcade_provider, art) = (provider, chosen),
                Job::ReloadCredentials => {
                    creds = Credentials::read(&shared.data);
                }
            }
        }

        while shared.paused.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(200));
        }

        // Priority 1: instant local SQLite/disk reads for visible games (zero network!).
        if let Some(game) = cached_queue.pop_front() {
            let (facts, file) =
                load_and_fetch_picture(&game, store, &mut net, &shared.folder, art, false);
            emit_facts(&game, facts, file, &mut sent, send, shared, false);
            continue;
        }

        // Priority 1b: stream lightweight thumbnails for the open Change Artwork picker one at a
        // time so switching tabs or clicking Apply stays instantaneous.
        if let Some((thumb_url, slot)) = thumb_queue.pop_front() {
            if let Some(img) = load_art_thumb(&thumb_url, slot, &mut net, store, &shared.folder) {
                let _ = send.send(Back::ArtThumb { url: thumb_url, image: img });
                wake(shared);
            }
            continue;
        }

        // Priority 2: active manual scrape batch, one game per loop iteration so UI stays snappy.
        if let Some(mut active) = batch.take() {
            if shared.cancel.load(Ordering::Acquire) {
                let _ = send.send(Back::Progress(ScrapeProgress {
                    active: false,
                    note: Some("Cancelled".into()),
                    ..active.progress()
                }));
                wake(shared);
                continue;
            }
            if active.wait().is_some() {
                batch = Some(active);
                continue;
            }
            active.not_before = None;
            if let Some(game) = active.queue.front().cloned() {
                // IGDB without an account is no provider of arcade games: its own catalog is.
                let provider = match arcade_provider {
                    _ if !arcade::is_arcade(&game) => active.provider,
                    ProviderChoice::Igdb if !creds.has_igdb() => ProviderChoice::ArcadeDb,
                    provider => provider,
                };
                active.asked = provider;
                let _ = send.send(Back::Progress(active.progress()));
                wake(shared);
                let outcome = scrape_one(
                    &game,
                    provider,
                    // What the first try found is kept.
                    active.missing_only || active.tries > 0,
                    sgdb_opts,
                    art,
                    &mut hasheous,
                    &mut hub,
                    &mut regvault,
                    &mut creds,
                    &shared.data,
                    &mut net,
                    store,
                    &shared.folder,
                );
                send_quota(store, send);
                match outcome {
                    ScrapeOutcome::Done { facts, file, matched } => {
                        active.queue.pop_front();
                        (active.tries, active.done) = (0, active.done + 1);
                        if matched {
                            active.matched += 1;
                        } else {
                            active.missed += 1;
                        }
                        emit_facts(&game, *facts, file, &mut sent, send, shared, true);
                    }
                    ScrapeOutcome::PutOff { wait, why, facts, file } => {
                        // What is known of it by now is shown already.
                        emit_facts(&game, *facts, file, &mut sent, send, shared, true);
                        if !active.put_off(wait) {
                            let _ = send.send(Back::Progress(stopped(&active, why)));
                            wake(shared);
                            continue;
                        }
                    }
                    ScrapeOutcome::Stopped(reason) => {
                        let _ = send.send(Back::Progress(stopped(&active, reason)));
                        wake(shared);
                        continue;
                    }
                }
                let more = !active.queue.is_empty();
                let _ = send.send(Back::Progress(ScrapeProgress {
                    note: (!more).then(|| active.summary()),
                    ..active.progress()
                }));
                wake(shared);
                if more {
                    batch = Some(active);
                }
            }
        }
    }
}

/// A scan that ended before its end, and why.
fn stopped(active: &ActiveBatch, why: String) -> ScrapeProgress {
    ScrapeProgress { active: false, stopped: true, note: Some(why), ..active.progress() }
}

fn wake(shared: &Shared) {
    shared.waker.lock().unwrap_or_else(PoisonError::into_inner).wake();
}

fn send_quota(store: &Store, send: &Sender<Back>) {
    let _ = send.send(Back::Quota {
        regvault_today: store.requests(REGVAULT.name, net::today()),
        regvault_limit: REGVAULT.per_day,
    });
}

fn facts_fingerprint(facts: &record::Facts, files: &PictureFiles) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    facts.hash(&mut hasher);
    files.hash(&mut hasher);
    hasher.finish()
}

fn emit_facts(
    game: &Game,
    facts: record::Facts,
    files: PictureFiles,
    sent: &mut HashMap<(usize, String), u64>,
    send: &Sender<Back>,
    shared: &Shared,
    force: bool,
) {
    let key = game.key();
    let fp = facts_fingerprint(&facts, &files);
    if !force && sent.get(&key) == Some(&fp) {
        return;
    }
    sent.insert(key, fp);
    let system = game.first().system;
    let ids = game.versions.iter().map(|v| v.identity.id.clone()).collect();
    if send.send(Back::Facts(system, ids, Arc::new(facts), files)).is_ok() {
        wake(shared);
    }
}

/// Loads all locally cached records for a game (bundled lists, `meta_player`, cached provider
/// matches). Only downloads missing pictures over the network when `fetch_picture` is true.
fn load_and_fetch_picture(
    game: &Game,
    store: &Store,
    net: &mut Net,
    folder: &Path,
    art: ArcadeArt,
    fetch_picture: bool,
) -> (record::Facts, PictureFiles) {
    let first = game.first();
    let (system, id) = (first.folder(), first.identity.id.as_str());
    let mut records = local_records(game, store, system, id);
    for m in store.matches(system, id) {
        if let Some(key) = m.key
            && let Some(mut rec) = store.record(&m.provider, &key)
        {
            rec.how = m.how;
            records.push(rec);
        }
    }
    let facts = join(game, &records, art);
    let resolve = |pic: Option<&Picture>, net: &mut Net| match pic {
        Some(pic) if fetch_picture => small_copy(pic, net, store, folder)
            .ok()
            .flatten()
            .or_else(|| cached_picture_file(pic, store, folder)),
        Some(pic) => cached_picture_file(pic, store, folder),
        None => None,
    };
    let files = PictureFiles {
        box_art: resolve(facts.picture.as_ref(), net),
        hero: resolve(facts.hero.as_ref(), net),
        logo: resolve(facts.logo.as_ref(), net),
        grid: resolve(facts.grid.as_ref(), net),
    };
    (facts, files)
}

fn local_records(game: &Game, store: &Store, system: &str, id: &str) -> Vec<Record> {
    let mut records: Vec<Record> = Vec::new();
    for version in &game.versions {
        if let Some(title) = version.title
            && !records.iter().any(|r| r.provider == "lists" && r.key == title.id)
        {
            records.push(lists_record(&title));
        }
    }
    if arcade::is_arcade(game) && arcade::no_pictures(id) {
        records.push(Record {
            provider: "lists".into(),
            pictures_allowed: Some(false),
            ..Record::default()
        });
    }
    records.extend(store.player(system, id));
    records
}

/// What is shown of a game, from its records.
fn join(game: &Game, records: &[Record], art: ArcadeArt) -> record::Facts {
    if arcade::is_arcade(game) { record::join_arcade(records, art) } else { record::join(records) }
}

/// The service that a picture is asked of, by its address; `None` is one that is never asked.
fn service_of(url: &str) -> Option<Service> {
    let of = |site: &str| url.strip_prefix(site).is_some_and(|rest| rest.starts_with('/'));
    if of(regvault::API) {
        Some(REGVAULT)
    } else if of(hub::SITE) {
        Some(HUB)
    } else if of(igdb::IMAGES_BASE) {
        Some(IGDB)
    } else if of(arcade::SITE) {
        Some(ARCADE)
    } else if steamgriddb::is_cdn_url(url) {
        Some(STEAMGRIDDB)
    } else {
        None
    }
}

const ARCADE_AWAY: &str = "Arcade Italia cannot be reached now; try again later";

/// How long to wait for a picture of Arcade Database's that is shown and was not fetched, as the
/// connection was dropped; `None` when there is none.
fn put_off(
    facts: &record::Facts,
    files: &PictureFiles,
    net: &Net,
    store: &Store,
) -> Option<Duration> {
    let wait = net.wait_of(ARCADE)?;
    [
        (&facts.picture, &files.box_art),
        (&facts.hero, &files.hero),
        (&facts.logo, &files.logo),
        (&facts.grid, &files.grid),
    ]
    .into_iter()
    .any(|(picture, file)| {
        picture.as_ref().is_some_and(|p| {
            file.is_none()
                && service_of(&p.url) == Some(ARCADE)
                && !matches!(store.picture(&p.url), Some(Fetched::Failed(_)))
        })
    })
    .then_some(wait)
}

enum ScrapeOutcome {
    Done {
        facts: Box<record::Facts>,
        file: PictureFiles,
        matched: bool,
    },
    /// Its service dropped the connection, and may be asked again after `wait`.
    PutOff {
        wait: Duration,
        why: String,
        facts: Box<record::Facts>,
        file: PictureFiles,
    },
    Stopped(String),
}

#[allow(clippy::too_many_arguments)]
fn scrape_one(
    game: &Game,
    provider: ProviderChoice,
    missing_only: bool,
    sgdb_opts: steamgriddb::Options,
    art: ArcadeArt,
    hasheous: &mut hasheous::Hasheous,
    hub: &mut hub::Hub,
    regvault: &mut regvault::RegVault,
    creds: &mut Credentials,
    data: &Path,
    net: &mut Net,
    store: &Store,
    folder: &Path,
) -> ScrapeOutcome {
    let first = game.first();
    let (system, id) = (first.folder(), first.identity.id.as_str());
    let today = net::today();

    let is_arcade = arcade::is_arcade(game);
    // If missing_only, skip games that already have metadata, box art, and requested SGDB art.
    if missing_only {
        // An arcade game's record has all of its pictures, and only those that are shown are
        // fetched: another choice of them fetches what it needs.
        let (facts, files) = load_and_fetch_picture(game, store, net, folder, art, is_arcade);
        let need_sgdb = creds.has_steamgriddb()
            && ((sgdb_opts.heroes && files.hero.is_none())
                || (sgdb_opts.logos && files.logo.is_none())
                || (sgdb_opts.grids && files.grid.is_none()));
        // An arcade game that another provider knows is missing for the one that is chosen now.
        let asked = !is_arcade
            || store.matches(system, id).iter().any(|m| {
                m.how == How::Player
                    || (m.provider == provider.name()
                        && (m.key.is_some() || today - m.day < ASK_AGAIN))
            });
        if let Some(wait) = put_off(&facts, &files, net, store) {
            let why = ARCADE_AWAY.into();
            return ScrapeOutcome::PutOff { wait, why, facts: Box::new(facts), file: files };
        }
        if asked && facts.description.is_some() && files.box_art.is_some() && !need_sgdb {
            return ScrapeOutcome::Done { facts: Box::new(facts), file: files, matched: true };
        }
    } else {
        // Explicit re-scrape clears negative/old cache for the selected primary provider and SGDB.
        store.clear_match(system, id, Some(provider.name()));
        if creds.has_steamgriddb() {
            store.clear_match(system, id, Some("steamgriddb"));
        }
    }

    let (service, unavailable) = match provider {
        ProviderChoice::RegVault => (
            REGVAULT,
            "REG-Vault daily limit (1,000 calls/day) reached or service unavailable; resets 00:00 UTC",
        ),
        ProviderChoice::Igdb => (IGDB, "IGDB authentication failed, rate-limited, or unreachable"),
        ProviderChoice::ArcadeDb => (ARCADE, ARCADE_AWAY),
    };
    // The arcade's service is waited for; another one ends the scan.
    let later = |net: &mut Net| match net.wait_of(ARCADE) {
        Some(wait) if service == ARCADE => {
            let (facts, file) = load_and_fetch_picture(game, store, net, folder, art, false);
            let facts = Box::new(facts);
            ScrapeOutcome::PutOff { wait, why: unavailable.into(), facts, file }
        }
        _ => ScrapeOutcome::Stopped(unavailable.into()),
    };
    if !net.can_ask(service, store) {
        return later(net);
    }

    if provider == ProviderChoice::Igdb && !creds.has_igdb() {
        return ScrapeOutcome::Stopped(
            "IGDB credentials not linked (configure in Settings -> Metadata)".into(),
        );
    }

    let mut records = local_records(game, store, system, id);
    // Load existing cached matches first.
    let existing = store.matches(system, id);
    for m in &existing {
        if let Some(key) = &m.key
            && let Some(mut rec) = store.record(&m.provider, key)
        {
            rec.how = m.how;
            records.push(rec);
        }
    }

    // Step 1: Hasheous (identity + IGDB id bridge) & emuforge Hub (compatibility & run shots).
    for helper in [&mut *hasheous as &mut dyn Provider, &mut *hub as &mut dyn Provider] {
        let name = helper.name();
        let kept = existing.iter().find(|m| m.provider == name);
        let skip = match kept {
            Some(Match { key: Some(_), .. }) => true,
            Some(Match { key: None, day, .. }) if missing_only && today - day < ASK_AGAIN => true,
            _ => false,
        };
        if skip || !helper.wants(game, &records) {
            continue;
        }
        let mut ask = Ask { net, store };
        if let Ok(found) = helper.look_up(game, &records, &mut ask) {
            keep_found(store, game, name, found, today, &mut records);
        }
    }

    // Step 2: the metadata provider that the player chose for this system.
    let primary_name = provider.name();
    let already_has_primary =
        existing.iter().any(|m| m.provider == primary_name && m.key.is_some()) && missing_only;
    let mut matched = already_has_primary;

    if !already_has_primary {
        let mut ask = Ask { net, store };
        let res = match provider {
            ProviderChoice::RegVault => regvault.look_up(game, &records, &mut ask),
            ProviderChoice::Igdb => igdb::look_up(game, &records, creds, data, &mut ask),
            ProviderChoice::ArcadeDb => arcade::look_up(game, &mut ask),
        };
        match res {
            Ok(Some((rec, at))) => {
                matched = true;
                if is_arcade {
                    // What the other one said would be surer than it, or as sure, and win.
                    for other in ProviderChoice::ARCADE.iter().filter(|p| **p != provider) {
                        store.clear_match(system, id, Some(other.name()));
                        records.retain(|r| r.provider != other.name());
                    }
                }
                keep_found(store, game, primary_name, Some((rec, at)), today, &mut records);
            }
            Ok(None) => {
                keep_found(store, game, primary_name, None, today, &mut records);
            }
            Err(Later::Off) => {
                return ScrapeOutcome::Stopped("Online lookups are turned off".into());
            }
            Err(Later::Waiting) => return later(net),
        }
    }

    // Step 3: Optional SteamGridDB API v2 Artwork Enhancer (Heroes, transparent Logos, Grids).
    if creds.has_steamgriddb() && sgdb_opts.any() {
        let already_sgdb =
            existing.iter().any(|m| m.provider == "steamgriddb" && m.key.is_some()) && missing_only;
        if !already_sgdb {
            let mut ask = Ask { net, store };
            if let Ok(found) = steamgriddb::look_up(
                game,
                &records,
                &creds.steamgriddb_api_key,
                sgdb_opts,
                &mut ask,
            ) {
                keep_found(store, game, "steamgriddb", found, today, &mut records);
            }
        }
    }

    let facts = join(game, &records, art);
    let fetch_pic = |pic: Option<&Picture>, net: &mut Net| match pic {
        Some(pic) => match small_copy(pic, net, store, folder) {
            Ok(file) => file,
            Err(_) => cached_picture_file(pic, store, folder),
        },
        None => None,
    };
    let files = PictureFiles {
        box_art: fetch_pic(facts.picture.as_ref(), net),
        hero: fetch_pic(facts.hero.as_ref(), net),
        logo: fetch_pic(facts.logo.as_ref(), net),
        grid: fetch_pic(facts.grid.as_ref(), net),
    };
    if let Some(wait) = put_off(&facts, &files, net, store) {
        let why = ARCADE_AWAY.into();
        return ScrapeOutcome::PutOff { wait, why, facts: Box::new(facts), file: files };
    }
    let matched = matched || facts.description.is_some() || files.hero.is_some();
    ScrapeOutcome::Done { facts: Box::new(facts), file: files, matched }
}

fn keep_found(
    store: &Store,
    game: &Game,
    provider: &str,
    found: Option<(Record, usize)>,
    today: i64,
    records: &mut Vec<Record>,
) {
    let first = game.first();
    let (system, id) = (first.folder(), first.identity.id.as_str());
    match found {
        Some((record, at)) => {
            store.keep_record(&record, today);
            for (version_at, version) in game.versions.iter().enumerate() {
                let how = if version_at == at { record.how } else { How::Variant.max(record.how) };
                let own = store.matches(version.folder(), &version.identity.id);
                if version_at != at && own.iter().any(|m| m.provider == provider && m.key.is_some())
                {
                    continue;
                }
                let group = record
                    .group
                    .as_ref()
                    .filter(|_| how <= How::Variant)
                    .map(|g| format!("{provider}:{g}"));
                let m = Match {
                    provider: provider.into(),
                    key: Some(record.key.clone()),
                    how,
                    day: today,
                };
                store.keep_match(version.folder(), &version.identity.id, &m, group.as_deref());
            }
            let how = if at == 0 { record.how } else { How::Variant.max(record.how) };
            records.push(Record { how, ..record });
        }
        None => {
            let none = Match { provider: provider.into(), key: None, how: How::Name, day: today };
            store.keep_match(system, id, &none, None);
        }
    }
}

fn cached_picture_file(picture: &Picture, store: &Store, folder: &Path) -> Option<String> {
    if let Some(file) = picture.url.strip_prefix(LOCAL_ART_PREFIX) {
        return folder.join(file).is_file().then(|| file.to_owned());
    }
    match store.picture(&picture.url) {
        Some(Fetched::File(file)) if folder.join(&file).is_file() => Some(file),
        _ => None,
    }
}

/// The small copy of a picture: the one that was kept, or fetched now and kept.
fn small_copy(
    picture: &Picture,
    net: &mut Net,
    store: &Store,
    folder: &Path,
) -> Result<Option<String>, Later> {
    let url = &picture.url;
    if let Some(file) = url.strip_prefix(LOCAL_ART_PREFIX) {
        return Ok(folder.join(file).is_file().then(|| file.to_owned()));
    }
    match store.picture(url) {
        Some(Fetched::File(file)) if folder.join(&file).is_file() => return Ok(Some(file)),
        Some(Fetched::Failed(_)) => return Ok(None),
        _ => {}
    }
    let Some(service) = service_of(url) else { return Ok(None) };
    let max_side = match picture.kind {
        Kind::Hero | Kind::Fanart | Kind::Marquee => pictures::SMALL_HERO,
        Kind::Logo => pictures::SMALL_LOGO,
        Kind::Grid => pictures::SMALL_GRID,
        _ => pictures::SMALL,
    };
    let fetched = match net.get(service, store, url, None, pictures::MOST_BYTES)? {
        Answer::Body(bytes, _) => {
            let name: String =
                Sha1::digest(url.as_bytes()).iter().take(10).map(|b| format!("{b:02x}")).collect();
            match pictures::keep_sized(&bytes, folder, &name, max_side) {
                Ok(file) => Fetched::File(file),
                Err(why) => Fetched::Failed(why),
            }
        }
        _ => Fetched::Failed("not there".into()),
    };
    store.keep_picture(url, &fetched, net::today());
    Ok(match fetched {
        Fetched::File(file) => Some(file),
        Fetched::Failed(why) => {
            log::info!(target: "meta", "{url}: {why}");
            None
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn browse_artwork_candidates(
    game: &Game,
    slot: ArtSlot,
    explicit_sgdb_id: Option<u64>,
    explicit_query: Option<&str>,
    creds: &Credentials,
    net: &mut Net,
    store: &Store,
    art: ArcadeArt,
) -> ArtBrowseOutcome {
    let first = game.first();
    let (system, id) = (first.folder(), first.identity.id.as_str());
    let mut records = local_records(game, store, system, id);
    let mut existing_sgdb_id: Option<u64> = None;
    for m in store.matches(system, id) {
        if let Some(key) = m.key
            && let Some(mut rec) = store.record(&m.provider, &key)
        {
            if m.provider == "steamgriddb"
                && let Ok(parsed) = key.parse::<u64>()
            {
                existing_sgdb_id = Some(parsed);
            }
            rec.how = m.how;
            records.push(rec);
        }
    }

    let player_rec = records.iter().find(|r| r.how == How::Player);
    let player_slot = player_rec.and_then(|r| r.pictures.iter().find(|p| p.kind == slot.kind()));
    let has_player_override = player_slot.is_some();
    let is_hidden = player_slot.is_some_and(|p| p.url == HIDE_ART_URL);

    if records.iter().any(|r| r.pictures_allowed == Some(false)) {
        return ArtBrowseOutcome {
            game_key: game.key(),
            slot,
            sgdb_matches: Vec::new(),
            selected_sgdb_id: None,
            candidates: Vec::new(),
            has_player_override,
            is_hidden,
            note: Some("Pictures are disabled for this title".into()),
        };
    }

    let facts = join(game, &records, art);
    let active_url: Option<String> = match slot {
        ArtSlot::Cover => facts.grid.as_ref().or(facts.picture.as_ref()).map(|p| p.url.clone()),
        ArtSlot::Hero => facts.hero.as_ref().map(|p| p.url.clone()),
        ArtSlot::Logo => facts.logo.as_ref().map(|p| p.url.clone()),
    };

    let mut seen_urls = std::collections::HashSet::new();
    let mut candidates: Vec<ArtCandidate> = Vec::new();
    let mut push_cand = |cand: ArtCandidate| {
        if cand.url == HIDE_ART_URL || !seen_urls.insert(cand.url.clone()) {
            return;
        }
        let is_current = active_url.as_deref() == Some(cand.url.as_str());
        candidates.push(ArtCandidate { is_current, ..cand });
    };

    // 1. If the player pinned a custom local or external image, keep it first so it stays visible.
    if let Some(p) = player_slot
        && p.url != HIDE_ART_URL
    {
        let (source, label) = if p.url.starts_with(LOCAL_ART_PREFIX) {
            ("Local".into(), "Custom local image".into())
        } else if steamgriddb::is_cdn_url(&p.url) {
            ("SGDB".into(), "Pinned choice".into())
        } else {
            ("Pinned".into(), "Chosen by you".into())
        };
        push_cand(ArtCandidate {
            source,
            label,
            url: p.url.clone(),
            thumb_url: p.url.clone(),
            is_current: true,
        });
    }

    // 2. Collect already-known candidate URLs from cached provider records (offline-safe!).
    let matches_slot = |k: Kind| match slot {
        ArtSlot::Cover => matches!(
            k,
            Kind::Grid
                | Kind::BoxFront
                | Kind::Run
                | Kind::Screenshot
                | Kind::Cabinet
                | Kind::TitleScreen
        ),
        ArtSlot::Hero => matches!(
            k,
            Kind::Hero
                | Kind::Fanart
                | Kind::Screenshot
                | Kind::Run
                | Kind::Marquee
                | Kind::TitleScreen
        ),
        ArtSlot::Logo => matches!(k, Kind::Logo | Kind::Wheel | Kind::Marquee),
    };
    let is_arcade = arcade::is_arcade(game);
    let kind_label = |k: Kind| match k {
        Kind::Grid => "2:3 Grid",
        Kind::BoxFront if is_arcade => "Flyer",
        Kind::BoxFront => "Box Art",
        Kind::Marquee => "Marquee",
        Kind::Cabinet => "Cabinet",
        Kind::TitleScreen => "Title Screen",
        Kind::Hero => "Hero Banner",
        Kind::Fanart => "Fanart",
        Kind::Logo => "Title Logo",
        Kind::Wheel => "Wheel Logo",
        Kind::Run => "emuforge Run",
        Kind::Screenshot => "Screenshot",
        Kind::Bezel => "Bezel",
    };
    fn provider_badge(p: &str) -> &str {
        match p {
            "steamgriddb" => "SGDB",
            "regvault" => "REG-Vault",
            arcade::NAME => "Arcade Italia",
            "igdb" => "IGDB",
            "hub" => "Hub",
            "player" => "Local",
            other => other,
        }
    }
    for rec in &records {
        if rec.how == How::Player {
            continue;
        }
        for pic in &rec.pictures {
            if matches_slot(pic.kind) {
                push_cand(ArtCandidate {
                    source: provider_badge(&rec.provider).to_owned(),
                    label: kind_label(pic.kind).to_owned(),
                    url: pic.url.clone(),
                    thumb_url: pic.url.clone(),
                    is_current: false,
                });
            }
        }
    }

    // 3. Query SteamGridDB multi-option gallery when an API key is configured.
    let mut sgdb_matches: Vec<ArtGameMatch> = Vec::new();
    let mut selected_sgdb_id = explicit_sgdb_id.or(existing_sgdb_id);
    let mut note: Option<String> = None;

    if creds.has_steamgriddb() {
        let query_title = explicit_query
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .map(str::to_owned)
            .or_else(|| facts.title.as_ref().map(|t| t.value.clone()))
            .unwrap_or_else(|| first.name.clone());
        let year = facts.year.as_ref().map(|y| y.value);
        match steamgriddb::search_games(&query_title, year, &creds.steamgriddb_api_key, net, store)
        {
            Ok(matches) => {
                sgdb_matches = matches;
                if selected_sgdb_id.is_none() {
                    selected_sgdb_id = sgdb_matches.first().map(|m| m.id);
                } else if let Some(sel) = selected_sgdb_id
                    && !sgdb_matches.iter().any(|m| m.id == sel)
                {
                    sgdb_matches
                        .insert(0, ArtGameMatch { id: sel, name: query_title.clone(), year });
                }
            }
            Err(e) => {
                note = Some(e);
            }
        }
        if let Some(sgdb_id) = selected_sgdb_id {
            match steamgriddb::list_assets(sgdb_id, slot, &creds.steamgriddb_api_key, net, store) {
                Ok(list) => {
                    for cand in list {
                        push_cand(cand);
                    }
                }
                Err(e) => {
                    note = Some(e);
                }
            }
        } else if note.is_none() {
            note = Some("No SteamGridDB match found for this title".into());
        }
    } else if candidates.is_empty() {
        note = Some(
            "Add a SteamGridDB API key in Settings -> Metadata for gallery choices, or import a local image"
                .into(),
        );
    } else {
        note =
            Some("Showing cached provider art (add a SteamGridDB key in Settings for more)".into());
    }

    ArtBrowseOutcome {
        game_key: game.key(),
        slot,
        sgdb_matches,
        selected_sgdb_id,
        candidates,
        has_player_override,
        is_hidden,
        note,
    }
}

fn load_art_thumb(
    thumb_url: &str,
    slot: ArtSlot,
    net: &mut Net,
    store: &Store,
    folder: &Path,
) -> Option<crate::draw::Image> {
    if let Some(file) = thumb_url.strip_prefix(LOCAL_ART_PREFIX) {
        return pictures::load(&folder.join(file));
    }
    if let Some(Fetched::File(file)) = store.picture(thumb_url)
        && folder.join(&file).is_file()
    {
        return pictures::load(&folder.join(&file));
    }
    let service = service_of(thumb_url)?;
    let bytes = match net.get(service, store, thumb_url, None, pictures::MOST_BYTES) {
        Ok(Answer::Body(bytes, _)) => bytes,
        _ => return None,
    };
    let pixels = pictures::decode(&bytes).ok()?;
    let max_side = match slot {
        ArtSlot::Hero => 380,
        ArtSlot::Logo => 280,
        ArtSlot::Cover => 240,
    };
    let (rgba, w, h) = pictures::shrink(pixels, max_side);
    Some(crate::draw::Image::new(rgba, (w, h)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identify::{Hashes, Identity};
    use crate::meta::Version;

    fn version(id: &str, md5: &str) -> Version {
        let hashes = Hashes { md5: md5.into(), ..Hashes::default() };
        Version {
            system: 0,
            identity: Identity { id: id.into(), file: Some(hashes), ..Identity::default() },
            title: None,
            name: "Game".into(),
            tags: String::new(),
            disc: false,
        }
    }

    #[test]
    fn a_dropped_connection_does_not_end_a_scan() {
        let game = |id: &str| Game { versions: vec![version(id, "a")] };
        let mut scan = ActiveBatch {
            label: "Arcade".into(),
            provider: ProviderChoice::ArcadeDb,
            missing_only: true,
            queue: ["one", "two"].map(game).into(),
            total: 2,
            done: 0,
            matched: 0,
            missed: 0,
            unreached: 0,
            asked: ProviderChoice::ArcadeDb,
            tries: 0,
            not_before: None,
        };
        // It waits and tries the same game again, and then goes on with the next one.
        for _ in 1..TRIES {
            assert!(scan.put_off(Duration::from_secs(3)));
            assert_eq!((scan.queue.len(), scan.done), (2, 0));
            assert!(scan.progress().waiting && scan.progress().active && scan.wait().is_some());
        }
        assert!(scan.put_off(Duration::from_secs(12)));
        assert_eq!((scan.queue.len(), scan.done, scan.unreached, scan.tries), (1, 1, 1, 0));
        assert!(scan.summary().contains("1 not reached"));
        // A service that is away for long ends it, and the reason stays to be read.
        assert!(!scan.put_off(Duration::from_secs(96)));
        let end = stopped(&scan, "away".into());
        assert!(!end.active && end.stopped && end.note.as_deref() == Some("away"));
    }

    #[test]
    fn loading_cached_never_touches_network_and_honors_player_edits() {
        let store = Store::in_memory().expect("a store");
        let folder = tempfile::tempdir().expect("a folder");
        let mut net = Net::new(Arc::new(AtomicBool::new(true)));
        store.set_player("nes", "one", "title", Some("My Custom Title")).expect("kept");
        store.set_player("nes", "one", "year", Some("1999")).expect("kept");
        let game = Game { versions: vec![version("one", "a")] };
        let (facts, files) = load_and_fetch_picture(
            &game,
            &store,
            &mut net,
            folder.path(),
            ArcadeArt::default(),
            false,
        );
        assert_eq!(facts.title.map(|t| t.value).as_deref(), Some("My Custom Title"));
        assert_eq!(facts.year.map(|y| (y.value, y.how)), Some((1999, How::Player)));
        assert!(files.box_art.is_none());
        assert!(files.hero.is_none());
        assert!(store.all_requests().is_empty(), "zero network requests when loading cache");
    }
}
