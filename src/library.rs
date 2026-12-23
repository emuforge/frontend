//! **The library**: every game in the player's folders, what each one is, and what the player did
//! with it, kept in one SQLite file (`library.sqlite` in the front end's data folder).
//!
//! - **A file is read once.** What was found is kept by its path, size and time of change, so
//!   that opening the library again reads no game. A new or changed file is listed at once, and
//!   can be played, while a thread of its own works out what it is ([`crate::identify`]).
//! - Nothing that was found is ever deleted: a file that is gone is not listed, and what is known
//!   of it comes back with it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
#[cfg(not(target_family = "wasm"))]
use std::time::{SystemTime, UNIX_EPOCH};

use forge_app::clock::Instant;
use forge_app::standalone::Waker;
#[cfg(not(target_family = "wasm"))]
use rusqlite::{Connection, params};

use crate::SYSTEMS;
#[cfg(not(target_family = "wasm"))]
use crate::games;
#[cfg(not(target_family = "wasm"))]
use crate::identify::Hashes;
use crate::identify::{ARCADE_FOLDER, Identity};
use crate::titles::{self, Title};

/// The version of the file's tables.
const SCHEMA: i64 = 1;

type CachedFileRow = (i64, i64, Option<Identity>, Option<String>, bool);

/// A game in the library.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Its system, by its place in [`SYSTEMS`].
    pub system: usize,
    /// Its file.
    pub path: PathBuf,
    /// Its size, in bytes.
    pub size: u64,
    /// When it last changed, in seconds since 1970.
    pub modified: i64,
    /// What it is, once that is known.
    pub identity: Option<Identity>,
    /// Why it could not be known.
    pub failed: Option<String>,
    /// Its title in emuforge's lists, if it is there.
    pub title: Option<Title>,
    /// How many times it was played.
    pub plays: u32,
    /// When it was last played, in seconds since 1970.
    pub played: Option<i64>,
}

impl Entry {
    /// Its name: the title's in emuforge's list, or else its file's, without what is in brackets.
    pub fn name(&self) -> String {
        if let Some(title) = self.title {
            return title.name.to_owned();
        }
        if let Some(label) = self.arcade_label() {
            return name_parts(label).0;
        }
        let (name, _) = file_name_parts(&self.path);
        if !name.is_empty() {
            return name;
        }
        self.identity.as_ref().and_then(|i| i.label.clone()).unwrap_or_default()
    }

    /// What its file's name has in brackets, such as its regions and revision.
    pub fn tags(&self) -> String {
        self.arcade_label()
            .map_or_else(|| file_name_parts(&self.path).1, |label| name_parts(label).1)
    }

    /// Whether it is an arcade set.
    pub fn is_arcade(&self) -> bool {
        SYSTEMS[self.system].folder == ARCADE_FOLDER
    }

    /// The name of a Neo Geo's set, whose file has only its short one ("mslug.zip").
    fn neogeo_label(&self) -> Option<&'static str> {
        self.neogeo_zip().map(|(_, name)| name)
    }

    /// The Neo Geo's set that it is, where it is a ZIP of one.
    fn neogeo_zip(&self) -> Option<(&'static str, &'static str)> {
        let neogeo = SYSTEMS[self.system].folder == crate::identify::NEOGEO_FOLDER;
        crate::identify::neogeo_set(&self.path).filter(|_| neogeo)
    }

    /// Whether it is a ZIP of chips, which has a set's name and no hash that a catalog knows.
    pub fn is_set(&self) -> bool {
        self.is_arcade() || self.neogeo_zip().is_some()
    }

    /// **The name of its set**, which an arcade's catalog has it by: for the Neo Geo, whose games
    /// are in both, also that of the cartridge of a disc's game.
    pub fn set(&self) -> Option<String> {
        if self.is_arcade() {
            return self.identity.as_ref()?.serial.clone();
        }
        if SYSTEMS[self.system].folder != crate::identify::NEOGEO_FOLDER {
            return None;
        }
        let set = self.neogeo_zip().map(|(set, _)| set);
        set.or_else(|| crate::identify::neogeo_set_named(&self.name())).map(str::to_owned)
    }

    /// The name that the core has for an arcade set ("Galaga (Namco rev. B)"), as its file's is
    /// only the set's short one.
    fn arcade_label(&self) -> Option<&str> {
        self.identity
            .as_ref()
            .and_then(|i| i.label.as_deref())
            .filter(|label| !label.is_empty() && self.is_arcade())
            .or_else(|| self.neogeo_label())
    }

    /// Whether an arcade set is to be asked about again, as the core that knows the sets was not
    /// there the last time, or was another build.
    fn arcade_stale(&self) -> bool {
        #[cfg(target_family = "wasm")]
        {
            false
        }
        #[cfg(not(target_family = "wasm"))]
        {
            if !self.is_arcade() {
                // The core's own id takes the place of the one that its name gave it.
                return self.neogeo_zip().is_some()
                    && self.identity.as_ref().is_none_or(|known| known.label.is_none());
            }
            let Some(core) = crate::cores::loaded(SYSTEMS[self.system].desktop.id) else {
                return false;
            };
            match (&self.identity, &self.failed) {
                (Some(identity), _) => identity.label.is_none(),
                (None, Some(why)) => *why != crate::identify::arcade_refusal(core),
                (None, None) => false,
            }
        }
    }
}

/// A file's name without its end, as the name before the first bracket and what is in brackets.
pub fn file_name_parts(path: &Path) -> (String, String) {
    name_parts(&path.file_stem().unwrap_or_default().to_string_lossy())
}

/// A name, as what is before its first bracket and what is in brackets.
fn name_parts(stem: &str) -> (String, String) {
    // A name that starts with what is in brackets ("[b] Name (USA)") has its name after them.
    let mut at = stem.find(['(', '[']).unwrap_or(stem.len());
    if at == 0 {
        let after = stem.find([')', ']']).map_or(stem.len(), |end| end + 1);
        let rest = &stem[after..];
        let end = rest.find(['(', '[']).unwrap_or(rest.len());
        if !rest[..end].trim().is_empty() {
            let tags: Vec<&str> = stem[..after]
                .split(['(', ')', '[', ']'])
                .chain(rest[end..].split(['(', ')', '[', ']']))
                .map(str::trim)
                .filter(|tag| !tag.is_empty())
                .collect();
            return (rest[..end].trim().to_owned(), tags.join(", "));
        }
        at = stem.len();
    }
    let (name, tags) = stem.split_at(at);
    let tags: Vec<&str> =
        tags.split(['(', ')', '[', ']']).map(str::trim).filter(|tag| !tag.is_empty()).collect();
    (name.trim().to_owned(), tags.join(", "))
}

/// Which disc of its game a file is, from what is in its name's brackets ("USA, Disc 2"), and the
/// rest of that: "2" and "USA".
pub(crate) fn disc_of(tags: &str) -> Option<(String, String)> {
    let (disc, rest): (Vec<&str>, Vec<&str>) = tags.split(", ").partition(|tag| {
        let mut words = tag.split_whitespace();
        words
            .next()
            .is_some_and(|w| ["disc", "disk", "cd"].iter().any(|d| w.eq_ignore_ascii_case(d)))
            && words.next().is_some()
    });
    let (_, number) = disc.first()?.split_once(char::is_whitespace)?;
    Some((number.trim().to_ascii_uppercase(), rest.join(", ").to_lowercase()))
}

/// Where the library that is kept in `file` has a system's game whose file has this name.
#[cfg(not(target_family = "wasm"))]
pub fn known_file(file: &Path, system: usize, name: &str) -> Option<PathBuf> {
    let db = Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let mut paths = db.prepare("SELECT path FROM files WHERE system = ?1").ok()?;
    let paths = paths.query_map([SYSTEMS[system].folder], |row| row.get::<_, String>(0)).ok()?;
    let is_it = |path: &PathBuf| path.file_name().is_some_and(|n| n == name) && path.is_file();
    paths.flatten().map(PathBuf::from).find(is_it)
}

/// **The discs of the game that a file is one of**, in their order, by their names ("Disc 1"): the
/// files of the same system whose names differ only by the disc. None, for a game with one disc.
pub fn discs_of(games: &[Entry], path: &Path) -> Vec<(String, PathBuf)> {
    let Some(entry) = games.iter().find(|game| game.path == path) else { return Vec::new() };
    let game_of = |entry: &Entry| {
        let (name, tags) = file_name_parts(&entry.path);
        disc_of(&tags).map(|(disc, rest)| (disc, (entry.system, name.to_lowercase(), rest)))
    };
    let Some((_, game)) = game_of(entry) else { return Vec::new() };
    let mut discs: Vec<(String, PathBuf)> = (games.iter())
        .filter_map(|other| {
            let (disc, its) = game_of(other)?;
            // Each disc once, and this very file where there are two of it.
            (its == game).then(|| (disc, other.path.clone()))
        })
        .collect();
    let number = |disc: &str| disc.split_whitespace().next().and_then(|n| n.parse::<u32>().ok());
    discs.sort_by(|(a, at_a), (b, at_b)| {
        (number(a).unwrap_or(u32::MAX), a, at_a != path, at_a).cmp(&(
            number(b).unwrap_or(u32::MAX),
            b,
            at_b != path,
            at_b,
        ))
    });
    discs.dedup_by(|(b, _), (a, _)| a == b);
    if discs.len() < 2 {
        return Vec::new();
    }
    discs.into_iter().map(|(disc, path)| (format!("Disc {disc}"), path)).collect()
}

/// The discs that a playlist (`.m3u`) names, by their names. Nothing for another file.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn playlist_discs(path: &Path) -> Option<Vec<(String, PathBuf)>> {
    if !path.extension()?.eq_ignore_ascii_case("m3u") {
        return None;
    }
    let discs = forge_disc::playlist(path).ok()?;
    Some((1..).map(|n| format!("Disc {n}")).zip(discs).collect())
}

/// Formats a non-negative integer with thousands separators (e.g. `17850` -> `"17,850"`).
#[must_use]
pub fn format_count(n: usize) -> String {
    let s = n.to_string();
    if s.len() <= 3 {
        return s;
    }
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    let rem = s.len() % 3;
    if rem != 0 {
        out.push_str(&s[..rem]);
    }
    for chunk in s.as_bytes()[rem..].chunks(3) {
        if !out.is_empty() {
            out.push(',');
        }
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
    }
    out
}

/// Live status of the background thread that identifies games in the library.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentifyProgress {
    /// Games identified so far in this pass.
    pub done: usize,
    /// Total games queued for identification in this pass.
    pub total: usize,
    /// Short label of the system currently being scanned (e.g. `"N64"`).
    pub system: &'static str,
    /// Display name of the game currently being identified, if known.
    pub current: String,
}

impl IdentifyProgress {
    /// How far the pass is, from 0 to 1.
    #[must_use]
    pub fn share(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.done as f32 / self.total as f32).clamp(0.0, 1.0) }
    }

    /// What it says of itself, in one line.
    #[must_use]
    pub fn says(&self) -> String {
        let label = if self.system.is_empty() {
            "Identifying games".to_owned()
        } else {
            format!("Identifying {}", self.system)
        };
        if self.total <= 1 {
            return if self.current.is_empty() {
                format!("{label}...")
            } else {
                format!("{label}  \u{00b7}  {}", self.current)
            };
        }
        let at = format!("{label}  {} / {}", format_count(self.done), format_count(self.total));
        if self.current.is_empty() { at } else { format!("{at}  \u{00b7}  {}", self.current) }
    }
}

/// Outcome of draining newly identified games from the background thread.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FoundUpdate {
    /// Whether at least one game finished identification in this drain.
    pub updated: bool,
    /// Whether the library was re-sorted and the caller should regroup its view.
    pub regrouped: bool,
    /// If the entire identification pass just finished, how many games it processed.
    pub finished: Option<usize>,
}

/// What the thread that identifies games found out about one.
struct Found {
    path: PathBuf,
    size: u64,
    modified: i64,
    result: Result<Identity, String>,
    /// Whether its core was there to be asked.
    by_core: bool,
}

/// Short display label for a file currently being identified.
fn identify_label(path: &Path) -> String {
    let (name, _) = file_name_parts(path);
    if !name.is_empty() {
        return name;
    }
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// Whether the core that knows a system's games is there.
#[cfg(not(target_family = "wasm"))]
fn core_is_there(system: usize) -> bool {
    crate::cores::loaded(SYSTEMS[system].desktop.id).is_some()
}

/// Whether a disc was made out without its core, which is there now and knows its own id.
#[cfg(not(target_family = "wasm"))]
fn disc_stale(system: usize, path: &Path, by_core: bool) -> bool {
    !by_core && crate::identify::is_disc_of(SYSTEMS[system].folder, path) && core_is_there(system)
}

/// The library.
pub struct Library {
    #[cfg(not(target_family = "wasm"))]
    db: Connection,
    /// Every game that is there, in the order of [`Library::sort`].
    pub games: Vec<Entry>,
    /// O(1) index from file path to its slot in [`Self::games`], kept in sync with [`Self::sort`].
    path_index: HashMap<PathBuf, usize>,
    /// The games that are still to be identified.
    queue: Vec<(usize, PathBuf, u64, i64)>,
    /// The discs that were made out without their core, which says their own ids.
    #[cfg(not(target_family = "wasm"))]
    unsure: std::collections::HashSet<(usize, PathBuf)>,
    results: Option<Receiver<Found>>,
    /// How many games are being identified, and how many of them are done.
    pub working: (usize, usize),
    /// `(system_index, display_name)` of the file the identify thread is currently working on.
    current: Arc<Mutex<Option<(usize, String)>>>,
    /// Whether any identified game changed its display name or grouping since the last sort.
    dirty_sort: bool,
    /// When the library was last sorted/regrouped during an active identification pass.
    last_sort: Instant,
    /// What wakes the app when a game was identified: it can change, as each screen has its own.
    waker: Arc<Mutex<Waker>>,
    /// Whether the thread waits, while a game is played.
    paused: Arc<AtomicBool>,
}

fn now() -> i64 {
    #[cfg(not(target_family = "wasm"))]
    {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
    }
    #[cfg(target_family = "wasm")]
    {
        forge_app::clock::unix_secs() as i64
    }
}

impl Library {
    /// Creates an in-memory library directly from pre-scanned entries (e.g. from `emuserver`).
    #[must_use]
    pub fn from_entries(games: Vec<Entry>) -> Self {
        let mut lib = Self {
            #[cfg(not(target_family = "wasm"))]
            db: Connection::open_in_memory().expect("in-memory sqlite"),
            games,
            path_index: HashMap::new(),
            queue: Vec::new(),
            #[cfg(not(target_family = "wasm"))]
            unsure: Default::default(),
            results: None,
            working: (0, 0),
            current: Arc::new(Mutex::new(None)),
            dirty_sort: false,
            last_sort: Instant::now(),
            waker: Arc::new(Mutex::new(Waker::none())),
            paused: Arc::new(AtomicBool::new(false)),
        };
        lib.sort();
        lib
    }

    /// Replaces the entries in this library and re-sorts them.
    pub fn set_entries(&mut self, games: Vec<Entry>) {
        self.games = games;
        self.queue.clear();
        self.results = None;
        self.working = (0, 0);
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.dirty_sort = false;
        self.sort();
    }

    /// **Opens the library** in `file`, and lists the games in each system's folders (by the
    /// systems' places in [`SYSTEMS`]). What is known already comes from the file.
    ///
    /// # Errors
    /// The file cannot be opened or made.
    #[cfg(not(target_family = "wasm"))]
    pub fn open(file: &Path, folders: &[(usize, PathBuf)]) -> Result<Self, String> {
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let db = Connection::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
        Self::with(db, folders)
    }

    /// The same, with a library that is only in memory: for tests.
    ///
    /// # Errors
    /// SQLite cannot make it.
    #[cfg(not(target_family = "wasm"))]
    pub fn in_memory(folders: &[(usize, PathBuf)]) -> Result<Self, String> {
        Self::with(Connection::open_in_memory().map_err(|e| e.to_string())?, folders)
    }

    #[cfg(not(target_family = "wasm"))]
    fn with(db: Connection, folders: &[(usize, PathBuf)]) -> Result<Self, String> {
        db.busy_timeout(Duration::from_secs(5)).map_err(|e| e.to_string())?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value);
             CREATE TABLE IF NOT EXISTS files (
                 path TEXT PRIMARY KEY,
                 system TEXT NOT NULL,
                 size INTEGER NOT NULL,
                 modified INTEGER NOT NULL,
                 id TEXT,
                 failed TEXT,
                 crc32 TEXT, md5 TEXT, sha1 TEXT, sha256 TEXT,
                 data_crc32 TEXT, data_md5 TEXT, data_sha1 TEXT, data_sha256 TEXT,
                 label TEXT, serial TEXT, region TEXT, version TEXT,
                 found INTEGER NOT NULL,
                 by_core INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS played (
                 path TEXT PRIMARY KEY,
                 plays INTEGER NOT NULL,
                 last INTEGER NOT NULL
             );",
        )
        .map_err(|e| e.to_string())?;
        // A library from before has no such column.
        let _ = db.execute("ALTER TABLE files ADD COLUMN by_core INTEGER NOT NULL DEFAULT 0", []);
        db.execute("INSERT OR IGNORE INTO meta (key, value) VALUES ('schema', ?1)", [SCHEMA])
            .map_err(|e| e.to_string())?;
        let mut library = Self {
            db,
            games: Vec::new(),
            path_index: HashMap::new(),
            queue: Vec::new(),
            #[cfg(not(target_family = "wasm"))]
            unsure: Default::default(),
            results: None,
            working: (0, 0),
            current: Arc::new(Mutex::new(None)),
            dirty_sort: false,
            last_sort: Instant::now(),
            waker: Arc::new(Mutex::new(Waker::none())),
            paused: Arc::new(AtomicBool::new(false)),
        };
        library.scan(folders)?;
        Ok(library)
    }

    /// **Lists the games in the folders again**, at once, as after a change of the folders: a
    /// game that is new is listed and then identified, and one that is gone is not listed. What
    /// was known of every game stays known.
    ///
    /// # Errors
    /// The library's file cannot be read.
    /// No-op on WebAssembly; the browser refreshes entries from `emuserver`.
    #[cfg(target_family = "wasm")]
    pub fn rescan(&mut self, _folders: &[(usize, PathBuf)]) -> Result<(), String> {
        Ok(())
    }

    /// Lists the games in the folders, updating cached identities and play counts.
    #[cfg(not(target_family = "wasm"))]
    pub fn rescan(&mut self, folders: &[(usize, PathBuf)]) -> Result<(), String> {
        // A thread that is still at work stops at its next game: what it did not finish is
        // listed again.
        self.results = None;
        self.working = (0, 0);
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.dirty_sort = false;
        self.queue.clear();
        self.scan(folders)?;
        self.start();
        Ok(())
    }

    /// Lists the games in the folders, hydrating cached identities and play counts in two bulk
    /// SQLite queries instead of 2N per-file round-trips.
    #[cfg(not(target_family = "wasm"))]
    fn scan(&mut self, folders: &[(usize, PathBuf)]) -> Result<(), String> {
        let mut cached_files = self.load_cached_files().map_err(|e| e.to_string())?;
        let cached_played = self.load_cached_played().map_err(|e| e.to_string())?;
        let mut games = Vec::new();
        let mut seen = std::collections::HashSet::new();
        self.unsure.clear();
        for (system, folder) in folders {
            let kinds = SYSTEMS[*system].kinds();
            for item in games::find_items(folder, &kinds) {
                // A folder in another one that is listed too has its games once.
                if !seen.insert(item.path.clone()) {
                    continue;
                }
                let (path, size, modified) = (item.path, item.size, item.modified);
                let key = path.to_string_lossy();
                let mut entry = Entry {
                    system: *system,
                    path: PathBuf::new(),
                    size,
                    modified,
                    identity: None,
                    failed: None,
                    title: None,
                    plays: 0,
                    played: None,
                };
                let mut again = false;
                if let Some((c_size, c_mod, identity, failed, by_core)) =
                    cached_files.remove(key.as_ref())
                    && c_size as u64 == size
                    && c_mod == modified
                {
                    entry.title = identity
                        .as_ref()
                        .and_then(|i| titles::find(SYSTEMS[*system].folder, &i.id));
                    entry.identity = identity;
                    entry.failed = failed;
                    again = disc_stale(*system, &path, by_core);
                    if !by_core
                        && !again
                        && crate::identify::is_disc_of(SYSTEMS[*system].folder, &path)
                    {
                        self.unsure.insert((*system, path.clone()));
                    }
                }
                if let Some(&(plays, last)) = cached_played.get(key.as_ref()) {
                    entry.plays = plays;
                    entry.played = Some(last);
                }
                drop(key);
                entry.path = path;
                let stale = entry.arcade_stale() || again;
                if stale {
                    entry.failed = None;
                }
                if stale || (entry.identity.is_none() && entry.failed.is_none()) {
                    self.queue.push((*system, entry.path.clone(), size, modified));
                }
                games.push(entry);
            }
        }
        self.games = games;
        self.sort();
        Ok(())
    }

    #[cfg(not(target_family = "wasm"))]
    fn load_cached_files(&self) -> rusqlite::Result<HashMap<String, CachedFileRow>> {
        let mut stmt = self.db.prepare(
            "SELECT path, size, modified, id, failed, crc32, md5, sha1, sha256,
                    data_crc32, data_md5, data_sha1, data_sha256,
                    label, serial, region, version, by_core
             FROM files",
        )?;
        let rows = stmt.query_map([], |row| {
            let hashes = |at: usize| -> rusqlite::Result<Option<Hashes>> {
                let crc32: Option<String> = row.get(at)?;
                Ok(match crc32 {
                    Some(crc32) => Some(Hashes {
                        crc32,
                        md5: row.get(at + 1)?,
                        sha1: row.get(at + 2)?,
                        sha256: row.get(at + 3)?,
                    }),
                    None => None,
                })
            };
            let path: String = row.get(0)?;
            let id: Option<String> = row.get(3)?;
            let identity = match id {
                Some(id) => Some(Identity {
                    id,
                    file: hashes(5)?,
                    data: hashes(9)?,
                    label: row.get(13)?,
                    serial: row.get(14)?,
                    region: row.get(15)?,
                    version: row.get(16)?,
                }),
                None => None,
            };
            let failed: Option<String> = row.get(4)?;
            Ok((path, (row.get(1)?, row.get(2)?, identity, failed, row.get::<_, i64>(17)? != 0)))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (path, value) = row?;
            map.insert(path, value);
        }
        Ok(map)
    }

    #[cfg(not(target_family = "wasm"))]
    fn load_cached_played(&self) -> rusqlite::Result<HashMap<String, (u32, i64)>> {
        let mut stmt = self.db.prepare("SELECT path, plays, last FROM played")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, (row.get::<_, u32>(1)?, row.get::<_, i64>(2)?)))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (path, value) = row?;
            map.insert(path, value);
        }
        Ok(map)
    }

    /// Sorts the games by name, and then by system and file.
    pub fn sort(&mut self) {
        self.games.sort_by_cached_key(|game| {
            (game.name().to_lowercase(), game.system, game.path.clone())
        });
        self.rebuild_path_index();
    }

    fn rebuild_path_index(&mut self) {
        self.path_index.clear();
        self.path_index.reserve(self.games.len());
        for (idx, game) in self.games.iter().enumerate() {
            self.path_index.insert(game.path.clone(), idx);
        }
    }

    /// What wakes the app from now on when a game was identified.
    pub fn set_waker(&mut self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(PoisonError::into_inner) = waker;
    }

    /// Whether games wait for the core that knows them, which is there now: list them again.
    pub fn waits_for_core(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        if self.unsure.iter().any(|(system, _)| core_is_there(*system)) {
            return true;
        }
        crate::system(ARCADE_FOLDER).is_some() && self.games.iter().any(Entry::arcade_stale)
    }

    /// Makes the thread wait after the game that it is on, while a game is played, or go on.
    pub fn pause(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    /// **Starts the thread that identifies the games that are not known yet**, if there are any.
    /// The waker ([`Library::set_waker`]) is called when it found out about one.
    pub fn start(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        let (waker, paused) = (self.waker.clone(), self.paused.clone());
        let queue = std::mem::take(&mut self.queue);
        self.working = (queue.len(), 0);
        self.dirty_sort = false;
        self.last_sort = Instant::now();
        let first = queue.first().map(|(sys, path, _, _)| (*sys, identify_label(path)));
        let current = Arc::new(Mutex::new(first));
        self.current = current.clone();
        let (send, results): (Sender<Found>, _) = channel();
        self.results = Some(results);
        let spawned = std::thread::Builder::new().name("identify".into()).spawn(move || {
            const IMMEDIATE_WAKES: usize = 8;
            const WAKE_BATCH: usize = 32;
            const WAKE_INTERVAL: Duration = Duration::from_millis(150);
            let mut sent = 0usize;
            let mut since_wake = 0usize;
            let mut last_wake = Instant::now();
            for (system, path, size, modified) in queue {
                while paused.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(200));
                }
                *current.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some((system, identify_label(&path)));
                #[cfg(not(target_family = "wasm"))]
                let by_core = core_is_there(system);
                #[cfg(target_family = "wasm")]
                let by_core = true;
                let result = crate::identify::identify(SYSTEMS[system].kind, &path);
                if send.send(Found { path, size, modified, result, by_core }).is_err() {
                    return;
                }
                sent += 1;
                since_wake += 1;
                if sent <= IMMEDIATE_WAKES
                    || since_wake >= WAKE_BATCH
                    || last_wake.elapsed() >= WAKE_INTERVAL
                {
                    waker.lock().unwrap_or_else(PoisonError::into_inner).wake();
                    since_wake = 0;
                    last_wake = Instant::now();
                }
            }
            *current.lock().unwrap_or_else(PoisonError::into_inner) = None;
            if since_wake > 0 {
                waker.lock().unwrap_or_else(PoisonError::into_inner).wake();
            }
        });
        if let Err(e) = spawned {
            log::error!(target: "library", "cannot start identifying games: {e}");
        }
    }

    /// **Takes what the thread found out**, keeps it, and says whether anything changed.
    pub fn take_found(&mut self) -> bool {
        self.take_found_batch().updated
    }

    /// Drains newly identified games in O(batch) time, persisting them to SQLite and throttling
    /// full library re-sorts on large libraries so the UI stays responsive while scanning.
    pub(crate) fn take_found_batch(&mut self) -> FoundUpdate {
        const SMALL_LIBRARY: usize = 500;
        const REGROUP_INTERVAL: Duration = Duration::from_secs(2);

        let Some(results) = &self.results else { return FoundUpdate::default() };
        let found: Vec<Found> = results.try_iter().collect();
        if found.is_empty() {
            return FoundUpdate::default();
        }
        self.working.1 += found.len();
        let finished = (self.working.1 >= self.working.0).then_some(self.working.0);
        if finished.is_some() {
            self.results = None;
            *self.current.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        #[cfg(not(target_family = "wasm"))]
        if let Err(e) = self.keep(&found) {
            log::error!(target: "library", "cannot keep what was found: {e}");
        }
        for found in found {
            let Some(&idx) = self.path_index.get(&found.path) else { continue };
            let entry = &mut self.games[idx];
            let old_title = entry.title.map(|t| t.id);
            let old_label = entry.arcade_label().map(str::to_owned);
            match found.result {
                Ok(identity) => {
                    entry.title = titles::find(SYSTEMS[entry.system].folder, &identity.id);
                    entry.identity = Some(identity);
                }
                Err(why) => entry.failed = Some(why),
            }
            let new_title = entry.title.map(|t| t.id);
            let new_label = entry.arcade_label();
            if old_title != new_title || old_label.as_deref() != new_label || entry.is_arcade() {
                self.dirty_sort = true;
            }
        }
        let should_regroup = finished.is_some()
            || self.games.len() <= SMALL_LIBRARY
            || (self.dirty_sort && self.last_sort.elapsed() >= REGROUP_INTERVAL);
        if should_regroup {
            if self.dirty_sort || self.games.len() <= SMALL_LIBRARY {
                self.sort();
            }
            self.dirty_sort = false;
            self.last_sort = Instant::now();
        }
        FoundUpdate { updated: true, regrouped: should_regroup, finished }
    }

    #[cfg(not(target_family = "wasm"))]
    fn keep(&mut self, found: &[Found]) -> rusqlite::Result<()> {
        let transaction = self.db.transaction()?;
        {
            let mut insert = transaction.prepare(
                "INSERT OR REPLACE INTO files (path, system, size, modified, id, failed,
                     crc32, md5, sha1, sha256, data_crc32, data_md5, data_sha1, data_sha256,
                     label, serial, region, version, found, by_core)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                     ?15, ?16, ?17, ?18, ?19, ?20)",
            )?;
            for found in found {
                let system = self
                    .path_index
                    .get(&found.path)
                    .map_or("", |&i| SYSTEMS[self.games[i].system].folder);
                let (identity, failed) = match &found.result {
                    Ok(identity) => (Some(identity), None),
                    Err(why) => (None, Some(why.as_str())),
                };
                let file = identity.and_then(|i| i.file.as_ref());
                let data = identity.and_then(|i| i.data.as_ref());
                let hash = |hashes: Option<&Hashes>, part: fn(&Hashes) -> &str| {
                    hashes.map(|h| part(h).to_owned())
                };
                insert.execute(params![
                    found.path.to_string_lossy(),
                    system,
                    found.size as i64,
                    found.modified,
                    identity.map(|i| i.id.clone()),
                    failed,
                    hash(file, |h| &h.crc32),
                    hash(file, |h| &h.md5),
                    hash(file, |h| &h.sha1),
                    hash(file, |h| &h.sha256),
                    hash(data, |h| &h.crc32),
                    hash(data, |h| &h.md5),
                    hash(data, |h| &h.sha1),
                    hash(data, |h| &h.sha256),
                    identity.and_then(|i| i.label.clone()),
                    identity.and_then(|i| i.serial.clone()),
                    identity.and_then(|i| i.region.clone()),
                    identity.and_then(|i| i.version.clone()),
                    now(),
                    found.by_core,
                ])?;
                if let (false, Some(at)) = (found.by_core, crate::system(system))
                    && crate::identify::is_disc_of(system, &found.path)
                {
                    self.unsure.insert((at, found.path.clone()));
                }
            }
        }
        transaction.commit()
    }

    /// Notes that a game was played now.
    pub fn played(&mut self, path: &Path) {
        let now = now();
        #[cfg(not(target_family = "wasm"))]
        {
            let kept = self.db.execute(
                "INSERT INTO played (path, plays, last) VALUES (?1, 1, ?2)
                 ON CONFLICT(path) DO UPDATE SET plays = plays + 1, last = ?2",
                params![path.to_string_lossy(), now],
            );
            if let Err(e) = kept {
                log::warn!(target: "library", "cannot keep that a game was played: {e}");
            }
        }
        if let Some(&idx) = self.path_index.get(path) {
            let entry = &mut self.games[idx];
            entry.plays += 1;
            entry.played = Some(now);
        }
    }

    /// Whether games are still being identified.
    pub fn is_working(&self) -> bool {
        self.results.is_some()
    }

    /// Live progress of the background identification pass, while it is running.
    #[must_use]
    pub fn progress(&self) -> Option<IdentifyProgress> {
        if !self.is_working() || self.working.0 == 0 {
            return None;
        }
        let (system, current) = self
            .current
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .map_or(("", String::new()), |(sys, name)| {
                (SYSTEMS.get(sys).map_or("", |s| s.label), name)
            });
        Some(IdentifyProgress {
            done: self.working.1.min(self.working.0),
            total: self.working.0,
            system,
            current,
        })
    }

    #[cfg(test)]
    pub(crate) fn set_working_for_test(
        &mut self,
        done: usize,
        total: usize,
        system: usize,
        current: &str,
    ) {
        let (_send, recv) = channel();
        self.queue.clear();
        self.results = Some(recv);
        self.working = (total, done);
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((system, current.to_owned()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_name_is_split_into_its_name_and_its_tags() {
        let (name, tags) =
            file_name_parts(Path::new("/x/Sonic the Hedgehog 3 (USA) (Rev 1) [!].md"));
        assert_eq!(name, "Sonic the Hedgehog 3");
        assert_eq!(tags, "USA, Rev 1, !");
        let (name, tags) = file_name_parts(Path::new("[b] Some Game (Japan).sfc"));
        assert_eq!((name.as_str(), tags.as_str()), ("Some Game", "b, Japan"));
    }

    #[test]
    fn format_count_and_identify_progress_format_cleanly() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(42), "42");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1000), "1,000");
        assert_eq!(format_count(17_850), "17,850");
        assert_eq!(format_count(1_000_000), "1,000,000");

        let single =
            IdentifyProgress { done: 0, total: 1, system: "N64", current: "Hydro Thunder".into() };
        assert_eq!(single.share(), 0.0);
        assert_eq!(single.says(), "Identifying N64  \u{00b7}  Hydro Thunder");

        let batch = IdentifyProgress {
            done: 480,
            total: 18_500,
            system: "N64",
            current: "Hydro Thunder".into(),
        };
        assert!((batch.share() - (480.0 / 18_500.0)).abs() < 1e-6);
        assert_eq!(batch.says(), "Identifying N64  480 / 18,500  \u{00b7}  Hydro Thunder");
    }

    #[test]
    fn games_are_listed_at_once_then_identified_and_known_the_next_time() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = home.path().join("nes");
        std::fs::create_dir_all(&folder).expect("a folder");
        let mut file = b"NES\x1a".to_vec();
        file.resize(16 + 64, 3);
        std::fs::write(folder.join("Some Game (Japan).nes"), &file).expect("a game");
        std::fs::write(folder.join("broken.nes"), b"NES").expect("a file");
        let db = home.path().join("library.sqlite");
        let folders = [(0, folder.clone())];
        let mut library = Library::open(&db, &folders).expect("a library");
        assert_eq!(library.games.len(), 2);
        assert!(library.games.iter().all(|g| g.identity.is_none()));
        assert!(library.progress().is_none());
        library.start();
        let initial = library.progress().expect("progress is visible right away");
        assert_eq!(initial.total, 2);
        assert_eq!(initial.system, "NES");
        let started = std::time::Instant::now();
        let mut finished = None;
        while library.is_working() && started.elapsed().as_secs() < 10 {
            let update = library.take_found_batch();
            if update.finished.is_some() {
                finished = update.finished;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(finished, Some(2));
        assert!(library.progress().is_none());
        let game = library.games.iter().find(|g| g.name() == "Some Game").expect("the game");
        assert_eq!(game.tags(), "Japan");
        let id = game.identity.clone().expect("known").id;
        assert_eq!(id.len(), 40);
        assert!(library.games.iter().any(|g| g.failed.is_some()));
        library.played(&folder.join("Some Game (Japan).nes"));
        drop(library);
        let again = Library::open(&db, &folders).expect("the library again");
        let game = again.games.iter().find(|g| g.name() == "Some Game").expect("the game");
        assert_eq!(game.identity.as_ref().map(|i| i.id.clone()), Some(id));
        assert_eq!(game.plays, 1);
        assert!(again.queue.is_empty(), "nothing is read again");
    }

    #[test]
    fn a_neo_geo_set_has_its_games_name() {
        let entry = |system: &str, file: &str| Entry {
            system: crate::system(system).expect("a system"),
            path: PathBuf::from("/roms").join(file),
            size: 1,
            modified: 1,
            identity: None,
            failed: None,
            title: None,
            plays: 0,
            played: None,
        };
        let name = |system, file| entry(system, file).name();
        assert_eq!(name("neogeo", "KOF2000.zip"), "The King of Fighters 2000");
        assert_eq!(name("neogeo", "Sonic Wings 3 (Japan).cue"), "Sonic Wings 3");
        assert_eq!(name("snes", "kof2000.zip"), "kof2000");
    }

    #[test]
    fn the_discs_of_a_game_are_found_by_their_names() {
        let ps1 = crate::system("ps1").or_else(|| crate::system("psx")).expect("the PlayStation");
        let entry = |system: usize, name: &str| Entry {
            system,
            path: PathBuf::from("/roms").join(name),
            size: 1,
            modified: 1,
            identity: None,
            failed: None,
            title: None,
            plays: 0,
            played: None,
        };
        let games: Vec<Entry> = [
            "Final Game VII (USA) (disc 2).chd",
            "Final Game VII (USA) (disc 1).chd",
            "Final Game VII (USA) (disc 10).chd",
            "Final Game VII (Europe) (Disc 1).chd",
            "Solid (USA) (Disc 1) (Rev 1).zip",
            "Solid (USA) (Disc 2) (Rev 1).zip",
            "Solid (USA) (Disc 2).zip",
            "Solid (USA) (Disc 2) (Rev 1).chd",
            "Discworld (USA).chd",
            "Alone (USA) (Disc 1).chd",
            "Sides (Japan) (Disc A).chd",
            "Sides (Japan) (Disc B).chd",
        ]
        .map(|name| entry(ps1, name))
        .into_iter()
        .chain([entry(0, "Final Game VII (USA) (disc 3).chd")])
        .collect();
        let of = |name: &str| -> Vec<String> {
            (discs_of(&games, &PathBuf::from("/roms").join(name)).into_iter())
                .map(|(disc, path)| {
                    format!("{disc}: {}", path.file_name().expect("a name").to_string_lossy())
                })
                .collect()
        };
        let seven = [
            "Disc 1: Final Game VII (USA) (disc 1).chd",
            "Disc 2: Final Game VII (USA) (disc 2).chd",
            "Disc 10: Final Game VII (USA) (disc 10).chd",
        ];
        for disc in ["1", "2", "10"] {
            assert_eq!(of(&format!("Final Game VII (USA) (disc {disc}).chd")), seven);
        }
        // Another version's disc is none of this one's, and each disc is there once.
        assert_eq!(
            of("Solid (USA) (Disc 2) (Rev 1).zip"),
            [
                "Disc 1: Solid (USA) (Disc 1) (Rev 1).zip",
                "Disc 2: Solid (USA) (Disc 2) (Rev 1).zip"
            ]
        );
        assert_eq!(of("Sides (Japan) (Disc B).chd").len(), 2);
        for alone in [
            "Solid (USA) (Disc 2).zip",
            "Final Game VII (Europe) (Disc 1).chd",
            "Discworld (USA).chd",
            "Alone (USA) (Disc 1).chd",
            "not there (Disc 1).chd",
        ] {
            assert!(of(alone).is_empty(), "{alone}");
        }
    }
}
