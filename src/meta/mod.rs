//! **What is known of a game besides what it is**: its description, year, developer, genres and
//! players, its pictures, and how far it gets in our core, from providers that all give
//! [one format](record). What a game *is* comes first and never needs the network
//! ([`crate::identify`], [`crate::titles`]); this is what is shown of it.
//!
//! | Provider | What | Asked |
//! |---|---|---|
//! | `lists`: each lab's `games.tsv` | names, publishers, whether pictures may be shown | built in |
//! | `hasheous` ([`hasheous`]) | a dump's name, regions and year, by its hash | for a cartridge that our lists do not know |
//! | `hub` ([`hub`]) | how far each title gets in our core, pictures of our runs, the docs | one list for each emulator, once a day |
//! | `regvault` ([`regvault`]) | descriptions, box art, years, developers, genres, groups of versions | for each game, once |
//! | `player` | what the player changed, which always wins | never |
//!
//! **Lazy, and kind to the services:** only the games that are about to be seen are looked up,
//! on a thread of their own ([`worker`]), and every answer is kept for good in the library's file
//! ([`store`]), pictures as small copies in the data folder. Each service has a budget a day, a
//! pause between requests, and waits when it says so ([`net`]). **Offline, nothing is missing:**
//! what was had is shown, what never was is not, and nothing says why.

pub mod hasheous;
pub mod hub;
pub mod net;
pub mod pictures;
pub mod record;
pub mod regvault;
pub mod store;
mod worker;

use std::collections::HashMap;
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
pub use record::{Facts, How, Record, Stage};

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
}

impl Version {
    /// A library's entry, once it is known what it is.
    pub fn of(entry: &Entry) -> Option<Self> {
        let identity = entry.identity.clone()?;
        let disc = identity.file.is_none();
        Some(Self {
            system: entry.system,
            identity,
            title: entry.title,
            name: entry.name(),
            tags: entry.tags(),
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
pub struct Ask<'a> {
    /// The network.
    pub net: &'a mut net::Net,
    /// The store.
    pub store: &'a store::Store,
}

/// A record that a provider found, and the version of the game that it is of.
pub type Found = (Record, usize);

/// **A provider**: it turns what is known of a game into a record in [the one format](record).
/// Each is a module here; another one implements this and is added to the worker's list.
pub trait Provider: Send {
    /// Its name, in the table of matches.
    fn name(&self) -> &'static str;

    /// Whether it is asked about this game at all, after what the providers before it said.
    fn wants(&self, _game: &Game, _known: &[Record]) -> bool {
        true
    }

    /// **What it knows of a game**, and of which version; `None` when it knows nothing. The
    /// record says how it was matched to that version; the others are matched through it.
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

/// **The setting for online lookups**: `online` in the front end's `settings.txt`, `on` unless
/// it is `off`. Off, nothing is sent; what was had is still shown.
pub fn online_setting(data: &Path) -> bool {
    let text = std::fs::read_to_string(data.join("settings.txt")).unwrap_or_default();
    let mut online = true;
    for line in text.lines() {
        if let Some((name, value)) = line.split_once('=')
            && name.trim() == "online"
        {
            online = value.trim() != "off";
        }
    }
    online
}

/// What the worker sends back.
enum Back {
    /// What is known of a game, for each of its versions' ids.
    Facts(usize, Vec<String>, Arc<Facts>, Option<String>),
    /// A small copy of a picture, read, or not.
    Image(String, Option<Image>),
}

/// The most small copies of pictures that are kept in memory: about 20 MB.
const IMAGES: usize = 48;

/// **The metadata of the library**, for the home screen: what is known of each game that was
/// asked for, and its pictures, which come as they are found.
pub struct Meta {
    to_worker: Sender<worker::Job>,
    back: Receiver<Back>,
    to_pictures: Sender<(String, PathBuf)>,
    facts: HashMap<(usize, String), Arc<Facts>>,
    /// The small copy of each game's picture, by its system and id.
    picture_files: HashMap<(usize, String), String>,
    /// Groups of versions, by system and id: from the providers' groups.
    groups: HashMap<(usize, String), String>,
    asked: std::collections::HashSet<(usize, String)>,
    images: HashMap<String, (Option<Arc<Image>>, u64)>,
    frame: u64,
    online: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    waker: Arc<Mutex<Waker>>,
    folder: PathBuf,
}

impl Meta {
    /// **Opens the metadata** of the library in `file`, with the data folder `data`: its
    /// pictures are in `data/pictures`, and its setting in `data/settings.txt`.
    ///
    /// # Errors
    /// The library's file cannot be opened.
    pub fn open(data: &Path, file: &Path) -> Result<Self, String> {
        let store = store::Store::open(file)?;
        let mut groups = HashMap::new();
        for (system, game, group) in store.groups() {
            if let Some(at) = crate::system(&system) {
                groups.insert((at, game), group);
            }
        }
        let online = Arc::new(AtomicBool::new(online_setting(data)));
        let paused = Arc::new(AtomicBool::new(false));
        let waker = Arc::new(Mutex::new(Waker::none()));
        let folder = data.join("pictures");
        let (to_worker, jobs) = channel();
        let (send, back) = channel();
        worker::start(
            store,
            jobs,
            send.clone(),
            worker::Shared {
                online: online.clone(),
                paused: paused.clone(),
                waker: waker.clone(),
                folder: folder.clone(),
            },
        );
        let to_pictures = start_pictures(send, waker.clone());
        Ok(Self {
            to_worker,
            back,
            to_pictures,
            facts: HashMap::new(),
            picture_files: HashMap::new(),
            groups,
            asked: Default::default(),
            images: HashMap::new(),
            frame: 0,
            online,
            paused,
            waker,
            folder,
        })
    }

    /// What wakes the app when something was found.
    pub fn set_waker(&mut self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = waker;
    }

    /// Turns online lookups on or off, at once (the settings screen; `settings.txt` keeps it).
    pub fn set_online(&self, on: bool) {
        self.online.store(on, Ordering::Relaxed);
        let _ = self.to_worker.send(worker::Job::Nudge);
    }

    /// Whether online lookups are on.
    pub fn online(&self) -> bool {
        self.online.load(Ordering::Relaxed)
    }

    /// Makes the worker wait, while a game is played, or go on.
    pub fn pause(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
        if !paused {
            let _ = self.to_worker.send(worker::Job::Nudge);
        }
    }

    /// **Asks for what is known of these games**, which are about to be seen, the first first.
    /// A game that was asked for already is not asked again.
    pub fn want(&mut self, games: Vec<Game>) {
        let new: Vec<Game> = games.into_iter().filter(|g| self.asked.insert(g.key())).collect();
        if !new.is_empty() {
            let _ = self.to_worker.send(worker::Job::Want(new));
        }
    }

    /// Whether a game was asked for.
    pub fn was_asked(&self, key: &(usize, String)) -> bool {
        self.asked.contains(key)
    }

    /// Takes what was found, and says whether anything changed, and whether a group did.
    pub fn take_found(&mut self) -> (bool, bool) {
        let (mut changed, mut grouped) = (false, false);
        for back in self.back.try_iter() {
            changed = true;
            match back {
                Back::Facts(system, ids, facts, file) => {
                    for id in ids {
                        if let Some(group) = &facts.group
                            && self.groups.get(&(system, id.clone())) != Some(group)
                        {
                            self.groups.insert((system, id.clone()), group.clone());
                            grouped = true;
                        }
                        if let Some(file) = &file {
                            self.picture_files.insert((system, id.clone()), file.clone());
                        }
                        self.facts.insert((system, id), facts.clone());
                    }
                }
                Back::Image(file, image) => {
                    self.images.insert(file, (image.map(Arc::new), self.frame));
                }
            }
        }
        (changed, grouped)
    }

    /// What is known of a version, by its system and id.
    pub fn facts(&self, system: usize, id: &str) -> Option<&Facts> {
        self.facts.get(&(system, id.to_owned())).map(|f| &**f)
    }

    /// The provider's group of a version, which joins it to others.
    pub fn group(&self, system: usize, id: &str) -> Option<&str> {
        self.groups.get(&(system, id.to_owned())).map(String::as_str)
    }

    /// **The picture of a version**, when its small copy was read; it is read when asked for.
    pub fn picture(&mut self, system: usize, id: &str) -> Option<Arc<Image>> {
        let file = self.picture_files.get(&(system, id.to_owned()))?.clone();
        match self.images.get_mut(&file) {
            Some((image, used)) => {
                *used = self.frame;
                image.clone()
            }
            None => {
                self.images.insert(file.clone(), (None, self.frame));
                let _ = self.to_pictures.send((file.clone(), self.folder.join(&file)));
                None
            }
        }
    }

    /// Notes that a frame was drawn: the pictures that were not used for longest go first when
    /// there are too many.
    pub fn drawn(&mut self) {
        self.frame += 1;
        if self.images.len() > IMAGES {
            let mut ages: Vec<(u64, String)> =
                self.images.iter().map(|(file, (_, used))| (*used, file.clone())).collect();
            ages.sort();
            for (_, file) in ages.into_iter().take(self.images.len() - IMAGES) {
                self.images.remove(&file);
            }
        }
    }
}

/// The thread that reads small copies of pictures from the data folder.
fn start_pictures(send: Sender<Back>, waker: Arc<Mutex<Waker>>) -> Sender<(String, PathBuf)> {
    let (to, files): (Sender<(String, PathBuf)>, _) = channel();
    let spawned = std::thread::Builder::new().name("pictures".into()).spawn(move || {
        for (name, file) in files {
            let image = pictures::load(&file);
            if send.send(Back::Image(name, image)).is_err() {
                return;
            }
            waker.lock().unwrap_or_else(PoisonError::into_inner).wake();
        }
    });
    if let Err(e) = spawned {
        log::error!(target: "meta", "cannot start reading pictures: {e}");
    }
    to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_lookups_are_on_unless_the_settings_say_off() {
        let data = tempfile::tempdir().expect("a folder");
        assert!(online_setting(data.path()));
        std::fs::write(data.path().join("settings.txt"), "view = tiles\nonline = off\n")
            .expect("written");
        assert!(!online_setting(data.path()));
        std::fs::write(data.path().join("settings.txt"), "online = on\n").expect("written");
        assert!(online_setting(data.path()));
    }
}
