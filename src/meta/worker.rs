//! **The thread that looks games up**: it takes the games that are about to be seen, the newest
//! wish first, and for each one reads what is kept, asks each provider that has not answered
//! yet, keeps what they say and how each match was made, fetches the picture of its card once,
//! and sends back what is known. A game that a service could not answer for now waits, and is
//! tried again a minute later, or at once when lookups are turned on again.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use forge_app::standalone::Waker;
use sha1::{Digest, Sha1};

use super::net::{self, Answer, HUB, Later, Net, REGVAULT};
use super::record::{self, How, Picture, Record};
use super::store::{ASK_AGAIN, Fetched, Match, Store};
use super::{Ask, Back, Game, Provider, hasheous, hub, lists_record, pictures, regvault};

/// What the home screen asks of the thread.
pub(super) enum Job {
    /// Games that are about to be seen, the first first.
    Want(Vec<Game>),
    /// Something changed (lookups were turned on, a game ended): try what waits.
    Nudge,
}

/// What the thread shares with the home screen.
pub(super) struct Shared {
    pub online: Arc<AtomicBool>,
    pub paused: Arc<AtomicBool>,
    pub waker: Arc<Mutex<Waker>>,
    /// The folder of the pictures' small copies.
    pub folder: PathBuf,
}

/// How long a game that waits for a service waits before it is tried again.
const AGAIN: Duration = Duration::from_secs(60);

/// The providers, in the order that they are asked: each can use what those before it said.
fn providers() -> Vec<Box<dyn Provider>> {
    vec![Box::new(hasheous::Hasheous), Box::new(hub::Hub::default()), Box::new(regvault::RegVault)]
}

pub(super) fn start(store: Store, jobs: Receiver<Job>, send: Sender<Back>, shared: Shared) {
    let spawned = std::thread::Builder::new()
        .name("meta".into())
        .spawn(move || run(&store, &jobs, &send, &shared));
    if let Err(e) = spawned {
        log::error!(target: "meta", "cannot start looking games up: {e}");
    }
}

fn run(store: &Store, jobs: &Receiver<Job>, send: &Sender<Back>, shared: &Shared) {
    let mut net = Net::new(shared.online.clone());
    let mut providers = providers();
    let mut queue: VecDeque<Game> = VecDeque::new();
    let mut waiting: Vec<Game> = Vec::new();
    // What was sent of each game: only a change is sent again, so a game that waits for a
    // service does not wake the screen each time that it is tried.
    let mut sent: HashMap<(usize, String), (record::Facts, Option<String>)> = HashMap::new();
    loop {
        let online = shared.online.load(Ordering::Relaxed);
        let job = if !queue.is_empty() {
            jobs.try_recv().ok()
        } else if online && !waiting.is_empty() {
            match jobs.recv_timeout(AGAIN) {
                Ok(job) => Some(job),
                Err(RecvTimeoutError::Timeout) => Some(Job::Nudge),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match jobs.recv() {
                Ok(job) => Some(job),
                Err(_) => return,
            }
        };
        for job in job.into_iter().chain(jobs.try_iter()) {
            match job {
                // The newest wish is what is seen now: it goes first.
                Job::Want(games) => {
                    for game in games.into_iter().rev() {
                        queue.push_front(game);
                    }
                }
                Job::Nudge => queue.extend(waiting.drain(..)),
            }
        }
        while shared.paused.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(200));
        }
        let Some(game) = queue.pop_front() else { continue };
        let (facts, file, later) = settle(&game, &mut providers, &mut net, store, &shared.folder);
        if later.is_some() {
            waiting.push(game.clone());
        }
        let key = game.key();
        if sent.get(&key).is_some_and(|(f, p)| *f == facts && *p == file) {
            continue;
        }
        sent.insert(key, (facts.clone(), file.clone()));
        let system = game.first().system;
        let ids = game.versions.iter().map(|v| v.identity.id.clone()).collect();
        if send.send(Back::Facts(system, ids, Arc::new(facts), file)).is_err() {
            return;
        }
        shared.waker.lock().unwrap_or_else(PoisonError::into_inner).wake();
    }
}

/// **Settles a game**: what is known of it, the small copy of its card's picture, and whether a
/// service has to be asked again later.
fn settle(
    game: &Game,
    providers: &mut [Box<dyn Provider>],
    net: &mut Net,
    store: &Store,
    folder: &std::path::Path,
) -> (record::Facts, Option<String>, Option<Later>) {
    let first = game.first();
    let (system, id) = (first.folder(), first.identity.id.as_str());
    let today = net::today();
    let mut records: Vec<Record> = Vec::new();
    for version in &game.versions {
        if let Some(title) = version.title
            && !records.iter().any(|r| r.key == title.id)
        {
            records.push(lists_record(&title));
        }
    }
    records.extend(store.player(system, id));
    let mut later = None;
    for provider in providers.iter_mut() {
        let name = provider.name();
        let kept = store.matches(system, id).into_iter().find(|m| m.provider == name);
        match kept {
            Some(Match { key: Some(key), how, .. }) => {
                if let Some(mut record) = store.record(name, &key) {
                    record.how = how;
                    records.push(record);
                    continue;
                }
            }
            Some(Match { key: None, day, .. }) if today - day < ASK_AGAIN => continue,
            _ => {}
        }
        // Once a service has to wait, the rest only read what is kept: the order matters.
        if later.is_some() || !provider.wants(game, &records) {
            continue;
        }
        let mut ask = Ask { net, store };
        match provider.look_up(game, &records, &mut ask) {
            Ok(Some((record, at))) => {
                store.keep_record(&record, today);
                for (version_at, version) in game.versions.iter().enumerate() {
                    // A version's own match stays; the others are matched through this one.
                    let how =
                        if version_at == at { record.how } else { How::Variant.max(record.how) };
                    let own = store.matches(version.folder(), &version.identity.id);
                    if version_at != at && own.iter().any(|m| m.provider == name && m.key.is_some())
                    {
                        continue;
                    }
                    let group = record.group.as_ref().filter(|_| how <= How::Variant);
                    let group = group.map(|g| format!("{name}:{g}"));
                    let found = Match {
                        provider: name.into(),
                        key: Some(record.key.clone()),
                        how,
                        day: today,
                    };
                    store.keep_match(
                        version.folder(),
                        &version.identity.id,
                        &found,
                        group.as_deref(),
                    );
                }
                let how = if at == 0 { record.how } else { How::Variant.max(record.how) };
                records.push(Record { how, ..record });
            }
            Ok(None) => {
                let none = Match { provider: name.into(), key: None, how: How::Name, day: today };
                store.keep_match(system, id, &none, None);
            }
            Err(wait) => later = Some(wait),
        }
    }
    let facts = record::join(&records);
    let file = match &facts.picture {
        Some(picture) => match small_copy(picture, net, store, folder) {
            Ok(file) => file,
            Err(wait) => {
                later = later.or(Some(wait));
                None
            }
        },
        None => None,
    };
    (facts, file, later)
}

/// The small copy of a picture: the one that was kept, or fetched now and kept.
fn small_copy(
    picture: &Picture,
    net: &mut Net,
    store: &Store,
    folder: &std::path::Path,
) -> Result<Option<String>, Later> {
    let url = &picture.url;
    match store.picture(url) {
        Some(Fetched::File(file)) if folder.join(&file).is_file() => return Ok(Some(file)),
        Some(Fetched::Failed(_)) => return Ok(None),
        _ => {}
    }
    // Only the providers' own hosts, each on its own budget.
    let service = if url.starts_with(&format!("{}/", regvault::API)) {
        REGVAULT
    } else if url.starts_with(&format!("{}/", hub::SITE)) {
        HUB
    } else {
        return Ok(None);
    };
    let fetched = match net.get(service, store, url, None, pictures::MOST_BYTES)? {
        Answer::Body(bytes, _) => {
            let name: String =
                Sha1::digest(url.as_bytes()).iter().take(10).map(|b| format!("{b:02x}")).collect();
            match pictures::keep_small(&bytes, folder, &name) {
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
    use crate::meta::{Found, Version};

    /// A provider that knows one hash, and counts how often it was asked.
    struct Fake {
        name: &'static str,
        asked: Arc<std::sync::atomic::AtomicUsize>,
        knows: &'static str,
        wait: bool,
    }

    impl Provider for Fake {
        fn name(&self) -> &'static str {
            self.name
        }

        fn look_up(
            &mut self,
            game: &Game,
            _known: &[Record],
            _ask: &mut Ask<'_>,
        ) -> Result<Option<Found>, Later> {
            self.asked.fetch_add(1, Ordering::Relaxed);
            if self.wait {
                return Err(Later::Waiting);
            }
            Ok(game.versions.iter().position(|v| v.md5s().contains(&self.knows)).map(|at| {
                let record = Record {
                    provider: self.name.into(),
                    key: self.knows.into(),
                    how: How::Hash,
                    year: Some(1990),
                    group: Some("g".into()),
                    ..Record::default()
                };
                (record, at)
            }))
        }
    }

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
    fn an_answer_is_asked_for_once_and_kept_and_the_other_versions_share_it() {
        let store = Store::in_memory().expect("a store");
        let folder = tempfile::tempdir().expect("a folder");
        let mut net = Net::new(Arc::new(AtomicBool::new(false)));
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let fake = Fake { name: "fake", asked: asked.clone(), knows: "b", wait: false };
        let mut providers: Vec<Box<dyn Provider>> = vec![Box::new(fake)];
        let game = Game { versions: vec![version("one", "a"), version("two", "b")] };
        let (facts, _, later) = settle(&game, &mut providers, &mut net, &store, folder.path());
        assert_eq!((facts.year.as_ref().map(|y| y.value), later), (Some(1990), None));
        assert_eq!(facts.matched, [("fake".to_owned(), How::Variant)]);
        assert_eq!(store.matches("nes", "two")[0].how, How::Hash);
        assert_eq!(store.groups().len(), 2, "both versions are in the provider's group");
        let (again, _, _) = settle(&game, &mut providers, &mut net, &store, folder.path());
        assert_eq!(again, facts);
        assert_eq!(asked.load(Ordering::Relaxed), 1, "what was kept is not asked for again");
        // A game that it knows nothing of is not asked for again either.
        let other = Game { versions: vec![version("three", "c")] };
        let _ = settle(&other, &mut providers, &mut net, &store, folder.path());
        let (none, _, _) = settle(&other, &mut providers, &mut net, &store, folder.path());
        assert_eq!((none.year, asked.load(Ordering::Relaxed)), (None, 2));
    }

    #[test]
    fn a_service_that_waits_is_asked_again_later_and_the_player_still_wins() {
        let store = Store::in_memory().expect("a store");
        let folder = tempfile::tempdir().expect("a folder");
        let mut net = Net::new(Arc::new(AtomicBool::new(false)));
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let fake = Fake { name: "fake", asked: asked.clone(), knows: "a", wait: true };
        let mut providers: Vec<Box<dyn Provider>> = vec![Box::new(fake)];
        store.set_player("nes", "one", "year", Some("1999")).expect("kept");
        let game = Game { versions: vec![version("one", "a")] };
        let (facts, _, later) = settle(&game, &mut providers, &mut net, &store, folder.path());
        assert_eq!(later, Some(Later::Waiting));
        assert_eq!(facts.year.map(|y| (y.value, y.how)), Some((1999, How::Player)));
        assert!(store.matches("nes", "one").is_empty(), "nothing is kept of a wait");
    }
}
