//! **The metadata worker thread**: handles cached SQLite reads while browsing (zero network
//! requests on scroll) and executes explicit, user-triggered online jobs: per-title and per-system
//! scraping (REG-Vault, IGDB, Hasheous, Hub), interactive candidate search, manual metadata edits,
//! and live IGDB credential tests.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use forge_app::standalone::Waker;
use sha1::{Digest, Sha1};

use super::creds::Credentials;
use super::net::{self, Answer, HUB, IGDB, Later, Net, REGVAULT, STEAMGRIDDB};
use super::record::{self, Candidate, How, Kind, Picture, PlayerEdit, Record};
use super::store::{ASK_AGAIN, Fetched, Match, Store};
use super::{
    Ask, Back, Game, PictureFiles, Provider, ProviderChoice, ScrapeProgress, hasheous, hub, igdb,
    lists_record, pictures, regvault, steamgriddb,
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
    /// Live-test IGDB Twitch OAuth2 credentials and persist token on success.
    TestIgdb { client_id: String, client_secret: String },
    /// Live-test a personal SteamGridDB API v2 key and persist on success.
    TestSteamGridDb { api_key: String },
    /// Update active SteamGridDB artwork options (Heroes, Logos, Grids).
    SetSgdbOptions(steamgriddb::Options),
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
}

fn run(store: &Store, jobs: &Receiver<Job>, send: &Sender<Back>, shared: &Shared) {
    let mut net = Net::new(shared.online.clone());
    let mut creds = Credentials::read(&shared.data);
    let mut hasheous = hasheous::Hasheous;
    let mut hub = hub::Hub::default();
    let mut regvault = regvault::RegVault;
    let mut sgdb_opts = steamgriddb::Options::default();
    let mut cached_queue: VecDeque<Game> = VecDeque::new();
    let mut batch: Option<ActiveBatch> = None;
    let mut sent: HashMap<(usize, String), (record::Facts, PictureFiles)> = HashMap::new();

    // Send initial daily quota reading immediately.
    let _ = send.send(Back::Quota {
        regvault_today: store.requests(REGVAULT.name, net::today()),
        regvault_limit: REGVAULT.per_day,
    });
    wake(shared);

    loop {
        let has_work = !cached_queue.is_empty() || batch.is_some();
        let next_job = if has_work {
            jobs.try_recv().ok()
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
                            done: 0,
                            total: 0,
                            matched: 0,
                            missed: 0,
                            active: false,
                            note: Some("Nothing to scrape".into()),
                        }));
                        wake(shared);
                        continue;
                    }
                    batch = Some(ActiveBatch {
                        label: label.clone(),
                        provider,
                        missing_only,
                        queue: games.into(),
                        total,
                        done: 0,
                        matched: 0,
                        missed: 0,
                    });
                    let _ = send.send(Back::Progress(ScrapeProgress {
                        label,
                        done: 0,
                        total,
                        matched: 0,
                        missed: 0,
                        active: true,
                        note: None,
                    }));
                    wake(shared);
                }
                Job::CancelScrape => {
                    shared.cancel.store(true, Ordering::Release);
                    if let Some(b) = batch.take() {
                        let _ = send.send(Back::Progress(ScrapeProgress {
                            label: b.label,
                            done: b.done,
                            total: b.total,
                            matched: b.matched,
                            missed: b.missed,
                            active: false,
                            note: Some("Cancelled".into()),
                        }));
                        wake(shared);
                    }
                }
                Job::Search { game, query, provider } => {
                    let first = game.first();
                    let folder = crate::SYSTEMS[first.system].folder;
                    let result = match provider {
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
                        let (facts, file) =
                            load_and_fetch_picture(&game, store, &mut net, &shared.folder, true);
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
                        load_and_fetch_picture(&game, store, &mut net, &shared.folder, false);
                    emit_facts(&game, facts, file, &mut sent, send, shared, true);
                }
                Job::ResetPlayerEdit { game } => {
                    for version in &game.versions {
                        let _ = store.clear_player(version.folder(), &version.identity.id);
                    }
                    let (facts, file) =
                        load_and_fetch_picture(&game, store, &mut net, &shared.folder, false);
                    emit_facts(&game, facts, file, &mut sent, send, shared, true);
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
                load_and_fetch_picture(&game, store, &mut net, &shared.folder, false);
            emit_facts(&game, facts, file, &mut sent, send, shared, false);
            continue;
        }

        // Priority 2: active manual scrape batch, one game per loop iteration so UI stays snappy.
        if let Some(mut active) = batch.take() {
            if shared.cancel.load(Ordering::Acquire) {
                let _ = send.send(Back::Progress(ScrapeProgress {
                    label: active.label,
                    done: active.done,
                    total: active.total,
                    matched: active.matched,
                    missed: active.missed,
                    active: false,
                    note: Some("Cancelled".into()),
                }));
                wake(shared);
                continue;
            }
            if let Some(game) = active.queue.pop_front() {
                let outcome = scrape_one(
                    &game,
                    active.provider,
                    active.missing_only,
                    sgdb_opts,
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
                        active.done += 1;
                        if matched {
                            active.matched += 1;
                        } else {
                            active.missed += 1;
                        }
                        emit_facts(&game, *facts, file, &mut sent, send, shared, true);
                        let more = !active.queue.is_empty();
                        let _ = send.send(Back::Progress(ScrapeProgress {
                            label: active.label.clone(),
                            done: active.done,
                            total: active.total,
                            matched: active.matched,
                            missed: active.missed,
                            active: more,
                            note: (!more).then(|| {
                                format!(
                                    "Finished {}: {} matched, {} missed",
                                    active.label, active.matched, active.missed
                                )
                            }),
                        }));
                        wake(shared);
                        if more {
                            batch = Some(active);
                        }
                    }
                    ScrapeOutcome::Stopped(reason) => {
                        let _ = send.send(Back::Progress(ScrapeProgress {
                            label: active.label,
                            done: active.done,
                            total: active.total,
                            matched: active.matched,
                            missed: active.missed,
                            active: false,
                            note: Some(reason),
                        }));
                        wake(shared);
                    }
                }
            }
        }
    }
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

fn emit_facts(
    game: &Game,
    facts: record::Facts,
    files: PictureFiles,
    sent: &mut HashMap<(usize, String), (record::Facts, PictureFiles)>,
    send: &Sender<Back>,
    shared: &Shared,
    force: bool,
) {
    let key = game.key();
    if !force && sent.get(&key).is_some_and(|(f, p)| *f == facts && *p == files) {
        return;
    }
    sent.insert(key, (facts.clone(), files.clone()));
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
    let facts = record::join(&records);
    let resolve = |pic: Option<&Picture>, net: &mut Net| match pic {
        Some(pic) if fetch_picture => {
            small_copy(pic, net, store, folder).ok().flatten().or_else(|| {
                cached_picture_file(pic, store, folder)
            })
        }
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
    records.extend(store.player(system, id));
    records
}

enum ScrapeOutcome {
    Done { facts: Box<record::Facts>, file: PictureFiles, matched: bool },
    Stopped(String),
}

#[allow(clippy::too_many_arguments)]
fn scrape_one(
    game: &Game,
    provider: ProviderChoice,
    missing_only: bool,
    sgdb_opts: steamgriddb::Options,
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

    // If missing_only, skip games that already have metadata, box art, and requested SGDB art.
    if missing_only {
        let (facts, files) = load_and_fetch_picture(game, store, net, folder, false);
        let need_sgdb = creds.has_steamgriddb()
            && ((sgdb_opts.heroes && files.hero.is_none())
                || (sgdb_opts.logos && files.logo.is_none())
                || (sgdb_opts.grids && files.grid.is_none()));
        if facts.description.is_some() && files.box_art.is_some() && !need_sgdb {
            return ScrapeOutcome::Done { facts: Box::new(facts), file: files, matched: true };
        }
    } else {
        // Explicit re-scrape clears negative/old cache for the selected primary provider and SGDB.
        store.clear_match(system, id, Some(provider.name()));
        if creds.has_steamgriddb() {
            store.clear_match(system, id, Some("steamgriddb"));
        }
    }

    if !net.can_ask(
        match provider {
            ProviderChoice::RegVault => REGVAULT,
            ProviderChoice::Igdb => IGDB,
        },
        store,
    ) {
        let reason = match provider {
            ProviderChoice::RegVault => {
                "REG-Vault daily limit (1,000 calls/day) reached; resets 00:00 UTC".into()
            }
            ProviderChoice::Igdb => "IGDB rate limit reached or offline".into(),
        };
        return ScrapeOutcome::Stopped(reason);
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

    // Step 2: Selected primary metadata provider (REG-Vault or IGDB).
    let primary_name = provider.name();
    let already_has_primary =
        existing.iter().any(|m| m.provider == primary_name && m.key.is_some()) && missing_only;
    let mut matched = already_has_primary;

    if !already_has_primary {
        let mut ask = Ask { net, store };
        let res = match provider {
            ProviderChoice::RegVault => regvault.look_up(game, &records, &mut ask),
            ProviderChoice::Igdb => igdb::look_up(game, &records, creds, data, &mut ask),
        };
        match res {
            Ok(Some((rec, at))) => {
                matched = true;
                keep_found(store, game, primary_name, Some((rec, at)), today, &mut records);
            }
            Ok(None) => {
                keep_found(store, game, primary_name, None, today, &mut records);
            }
            Err(Later::Off) => {
                return ScrapeOutcome::Stopped("Online lookups are turned off".into());
            }
            Err(Later::Waiting) => {
                let reason = match provider {
                    ProviderChoice::RegVault => {
                        "REG-Vault daily limit (1,000 calls/day) reached or service unavailable"
                            .into()
                    }
                    ProviderChoice::Igdb => {
                        "IGDB authentication failed, rate-limited, or unreachable".into()
                    }
                };
                return ScrapeOutcome::Stopped(reason);
            }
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

    let facts = record::join(&records);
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
    match store.picture(url) {
        Some(Fetched::File(file)) if folder.join(&file).is_file() => return Ok(Some(file)),
        Some(Fetched::Failed(_)) => return Ok(None),
        _ => {}
    }
    let service = if url.starts_with(&format!("{}/", regvault::API)) {
        REGVAULT
    } else if url.starts_with(&format!("{}/", hub::SITE)) {
        HUB
    } else if url.starts_with(&format!("{}/", igdb::IMAGES_BASE)) {
        IGDB
    } else if steamgriddb::is_cdn_url(url) {
        STEAMGRIDDB
    } else {
        return Ok(None);
    };
    let max_side = match picture.kind {
        Kind::Hero | Kind::Fanart => pictures::SMALL_HERO,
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
    fn loading_cached_never_touches_network_and_honors_player_edits() {
        let store = Store::in_memory().expect("a store");
        let folder = tempfile::tempdir().expect("a folder");
        let mut net = Net::new(Arc::new(AtomicBool::new(true)));
        store.set_player("nes", "one", "title", Some("My Custom Title")).expect("kept");
        store.set_player("nes", "one", "year", Some("1999")).expect("kept");
        let game = Game { versions: vec![version("one", "a")] };
        let (facts, files) = load_and_fetch_picture(&game, &store, &mut net, folder.path(), false);
        assert_eq!(facts.title.map(|t| t.value).as_deref(), Some("My Custom Title"));
        assert_eq!(facts.year.map(|y| (y.value, y.how)), Some((1999, How::Player)));
        assert!(files.box_art.is_none());
        assert!(files.hero.is_none());
        assert!(store.all_requests().is_empty(), "zero network requests when loading cache");
    }
}
