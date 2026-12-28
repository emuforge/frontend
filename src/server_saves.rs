//! **What games keep by themselves, on every device**: before a server's game starts, the save in
//! use there comes to this device, and when it ends, what it kept goes back. A core finds it where
//! it keeps its saves.
//!
//! Nothing is lost: a save of this device that the server has not seen is brought there before
//! another one takes its place. Of the two, the one that was used last is in use.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[path = "server_states.rs"]
mod states;

use sha2::{Digest, Sha256};

use crate::server_client::{NewSave, ServerClient};

/// What this device last had in common with a server, in the app's data folder.
const KNOWN: &str = "server_saves.json";

/// One of the things that a game keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Place {
    kind: &'static str,
    /// Which memory card, from 1.
    slot: usize,
    at: At,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum At {
    File(PathBuf),
    /// These folders in a folder, which go as one.
    Folders(PathBuf, Vec<PathBuf>),
}

/// Where the core of a system keeps what a game saves: its folder, and what the game is.
fn places(system: &str, core: &Path, game: &str) -> Vec<Place> {
    let battery =
        || Place { kind: "battery", slot: 1, at: At::File(core.join(format!("saves/{game}.sav"))) };
    let card = |slot: usize| Place {
        kind: "memcard",
        slot,
        at: At::File(core.join(format!("cards/port{slot}.sav"))),
    };
    match system {
        "psx" | "ps2" | "dc" | "gc" => vec![card(1), card(2)],
        "n64" => vec![battery(), card(1), card(2)],
        // Its hard disk has a folder for each title, by its id, for saved games and for the rest.
        "xbox" if game.len() == 8 && game.bytes().all(|b| b.is_ascii_hexdigit()) => {
            let parts = ["UDATA", "TDATA"].map(|part| Path::new(part).join(game)).to_vec();
            vec![Place {
                kind: "files",
                slot: 1,
                at: At::Folders(core.join("hdd/Partition1"), parts),
            }]
        }
        "xbox" => Vec::new(),
        _ => vec![battery()],
    }
}

/// What is to be done with a save that is on both sides, or on one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Do {
    Nothing,
    /// The server's comes here.
    Take,
    /// This device's goes there, and is in use.
    Bring,
    /// This device's goes there to be kept, and then the server's comes here.
    BringAndTake,
}

/// `here` and `there` are each side's save and when it was written, and `known` is what both last
/// had.
fn decide(here: Option<(&str, i64)>, known: Option<&str>, there: Option<(&str, i64)>) -> Do {
    match (here, there) {
        (None, None) => Do::Nothing,
        (None, Some(_)) => Do::Take,
        (Some(_), None) => Do::Bring,
        (Some((here, _)), Some((there, _))) if here == there => Do::Nothing,
        (Some((here, _)), Some(_)) if known == Some(here) => Do::Take,
        (Some(_), Some((there, _))) if known == Some(there) => Do::Bring,
        (Some((_, here)), Some((_, there))) if here >= there => Do::Bring,
        _ => Do::BringAndTake,
    }
}

/// What one game of a server keeps, on this device and there.
#[derive(Clone)]
pub struct GameSaves {
    client: ServerClient,
    /// The app's data folder, and the server in its settings.
    data: PathBuf,
    server: String,
    /// The game's file on the server, its system's folder, and what it is.
    file: String,
    system: String,
    game: String,
    /// The core that plays it, its build, and its data folder.
    core: String,
    build: String,
    folder: PathBuf,
    /// The time of play.
    session: String,
}

impl GameSaves {
    /// Those of a game that is started now.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        client: ServerClient,
        data: PathBuf,
        server: String,
        (file, system, game): (String, String, String),
        (core, build, folder): (String, String, PathBuf),
    ) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        // A clock can say the same twice.
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let session = format!("{:x}-{:x}-{count:x}", now.as_nanos(), std::process::id());
        Self { client, data, server, file, system, game, core, build, folder, session }
    }

    /// Before the game starts.
    ///
    /// # Errors
    /// The server cannot be reached, or a file cannot be read or written. The game can be played
    /// with what is here: it goes to the server the next time.
    pub fn before(&self) -> Result<(), String> {
        for place in places(&self.system, &self.folder, &self.game) {
            let here = read(&place.at).map_err(|e| e.to_string())?;
            let there = self.client.save_in_use(&self.file, place.kind, place.slot)?;
            let key = self.key(&place);
            let known = known(&self.data, &key);
            let sha = here.as_ref().map(|(bytes, at)| (sha256(bytes), *at));
            let step = decide(
                sha.as_ref().map(|(sha, at)| (sha.as_str(), *at)),
                known.as_deref(),
                there.as_ref().map(|(save, _)| (save.sha256.as_str(), save.at)),
            );
            log::info!(target: "server", "{} {}: {step:?}", self.file, place.kind);
            if let (Do::Bring | Do::BringAndTake, Some((bytes, at))) = (step, &here) {
                // It is from a time of play before this one, which does not write over it.
                let session = format!("{}-before", self.session);
                self.bring(&place, (bytes, *at), &session, step == Do::Bring)?;
            }
            match (step, there) {
                (Do::Take | Do::BringAndTake, Some((save, bytes))) => {
                    if sha256(&bytes) != save.sha256 {
                        return Err("the save did not come whole".into());
                    }
                    write(&place.at, &bytes, save.at).map_err(|e| e.to_string())?;
                    note(&self.data, &key, &save.sha256);
                }
                _ => {
                    if let Some((sha, _)) = sha {
                        note(&self.data, &key, &sha);
                    }
                }
            }
        }
        Ok(())
    }

    /// After the game ended.
    ///
    /// # Errors
    /// As [`GameSaves::before`].
    pub fn after(&self) -> Result<(), String> {
        for place in places(&self.system, &self.folder, &self.game) {
            let Some((bytes, at)) = read(&place.at).map_err(|e| e.to_string())? else { continue };
            let (key, sha) = (self.key(&place), sha256(&bytes));
            if known(&self.data, &key).as_deref() != Some(&sha) {
                self.bring(&place, (&bytes, at), &self.session, true)?;
                note(&self.data, &key, &sha);
            }
        }
        Ok(())
    }

    fn bring(
        &self,
        place: &Place,
        (bytes, at): (&[u8], i64),
        session: &str,
        use_it: bool,
    ) -> Result<(), String> {
        let device = device();
        let new = NewSave {
            kind: place.kind,
            slot: place.slot,
            note: "",
            device: &device,
            core: &self.core,
            build: &self.build,
            session,
            at,
            use_it,
            replaces: None,
        };
        self.client.bring_save(&self.file, &new, bytes).map(|_| ())
    }

    fn key(&self, place: &Place) -> String {
        let of = if place.kind == "memcard" { "" } else { &self.game };
        format!("{}/{}/{}/{}{}", self.server, self.system, of, place.kind, place.slot)
    }
}

/// This device's name, as its owner gave it.
pub fn device() -> String {
    let named = std::fs::read_to_string("/proc/sys/kernel/hostname").ok();
    named
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty() && name != "localhost")
        .unwrap_or_else(|| std::env::consts::OS.into())
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// What a savestate's slot had in common with a server is not known any more.
fn forget(data: &Path, key: &str) {
    let _one = KNOWING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = all_known(data);
    if all.remove(key).is_some() {
        let text = serde_json::to_vec_pretty(&all).unwrap_or_default();
        if let Err(e) = put(&data.join(KNOWN), &text) {
            log::warn!(target: "server", "{KNOWN}: {e}");
        }
    }
}

/// Only one thread at a time changes what is known.
static KNOWING: Mutex<()> = Mutex::new(());

fn all_known(data: &Path) -> BTreeMap<String, String> {
    let text = std::fs::read(data.join(KNOWN)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn known(data: &Path, key: &str) -> Option<String> {
    let _one = KNOWING.lock().unwrap_or_else(PoisonError::into_inner);
    all_known(data).remove(key)
}

fn note(data: &Path, key: &str, sha: &str) {
    let _one = KNOWING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = all_known(data);
    if all.insert(key.into(), sha.into()).as_deref() == Some(sha) {
        return;
    }
    let text = serde_json::to_vec_pretty(&all).unwrap_or_default();
    if let Err(e) = put(&data.join(KNOWN), &text) {
        log::warn!(target: "server", "{KNOWN}: {e}");
    }
}

/// Writes a file whole, or not at all.
fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    std::fs::write(&new, bytes)?;
    std::fs::rename(&new, path)
}

fn seconds(time: io::Result<SystemTime>) -> i64 {
    time.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

fn time(seconds: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds.max(0) as u64)
}

/// What is there, and when it was written; `None` when there is nothing.
fn read(at: &At) -> io::Result<Option<(Vec<u8>, i64)>> {
    match at {
        At::File(path) => match std::fs::read(path) {
            Ok(bytes) => Ok(Some((bytes, seconds(path.metadata().and_then(|m| m.modified()))))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        },
        At::Folders(root, parts) => {
            let mut files = Vec::new();
            for part in parts {
                walk(root, part, &mut files)?;
            }
            if files.is_empty() {
                return Ok(None);
            }
            files.sort();
            let last = files.iter().map(|(_, at)| *at).max().unwrap_or(0);
            let mut all = Vec::new();
            for (path, at) in files {
                tar::put(&mut all, &path, at, &std::fs::read(root.join(&path))?)?;
            }
            all.resize(all.len() + 1024, 0);
            Ok(Some((all, last)))
        }
    }
}

fn walk(root: &Path, folder: &Path, files: &mut Vec<(String, i64)>) -> io::Result<()> {
    let entries = match std::fs::read_dir(root.join(folder)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        let path = folder.join(entry.file_name());
        let meta = entry.metadata()?;
        if meta.is_dir() {
            walk(root, &path, files)?;
        } else if meta.is_file() {
            files.push((path.to_string_lossy().replace('\\', "/"), seconds(meta.modified())));
        }
    }
    Ok(())
}

/// Puts a save in its place, written at the time that it was.
fn write(place: &At, bytes: &[u8], at: i64) -> io::Result<()> {
    match place {
        At::File(path) => {
            put(path, bytes)?;
            std::fs::File::options().write(true).open(path)?.set_modified(time(at))
        }
        At::Folders(root, parts) => {
            // All of it is there before anything is replaced.
            let new = root.join(".from-server");
            let _ = std::fs::remove_dir_all(&new);
            for (path, at, bytes) in tar::read(bytes)? {
                let path = Path::new(&path);
                if !parts.iter().any(|part| path.starts_with(part)) {
                    return Err(io::Error::other("the save has a file that is not the game's"));
                }
                let to = new.join(path);
                std::fs::create_dir_all(to.parent().unwrap_or(&new))?;
                std::fs::write(&to, bytes)?;
                std::fs::File::options().write(true).open(&to)?.set_modified(time(at))?;
            }
            let old = root.join(".before-server");
            let _ = std::fs::remove_dir_all(&old);
            for part in parts {
                let (here, came) = (root.join(part), new.join(part));
                if here.exists() {
                    let away = old.join(part);
                    std::fs::create_dir_all(away.parent().unwrap_or(&old))?;
                    std::fs::rename(&here, &away)?;
                }
                if came.exists() {
                    std::fs::create_dir_all(here.parent().unwrap_or(root))?;
                    std::fs::rename(&came, &here)?;
                }
            }
            let _ = std::fs::remove_dir_all(&new);
            let _ = std::fs::remove_dir_all(&old);
            Ok(())
        }
    }
}

/// A folder's files as one, in the format of `tar`, so that a person can open it as well.
mod tar {
    use std::io;

    const BLOCK: usize = 512;

    pub(super) fn put(all: &mut Vec<u8>, path: &str, at: i64, bytes: &[u8]) -> io::Result<()> {
        let mut head = [0; BLOCK];
        // A long path is in two parts, which a slash is between.
        let split = if path.len() <= 100 {
            0
        } else {
            let long = || io::Error::other(format!("{path}: its path is too long"));
            let from = path.len() - 101;
            from + path[from..].find('/').filter(|at| from + at <= 155).ok_or_else(long)?
        };
        let name = if split == 0 { path } else { &path[split + 1..] };
        let mut field = |at: usize, text: &[u8]| head[at..at + text.len()].copy_from_slice(text);
        field(0, name.as_bytes());
        field(100, b"0000644\0");
        field(108, b"0000000\0");
        field(116, b"0000000\0");
        field(124, format!("{:011o}\0", bytes.len()).as_bytes());
        field(136, format!("{:011o}\0", at.max(0)).as_bytes());
        field(148, b"        ");
        field(156, b"0");
        field(257, b"ustar\x0000");
        field(345, &path.as_bytes()[..split]);
        let sum: u32 = head.iter().map(|&b| u32::from(b)).sum();
        head[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        all.extend(head);
        all.extend(bytes);
        all.resize(all.len().next_multiple_of(BLOCK), 0);
        Ok(())
    }

    /// Each file's path, when it was written, and its bytes. No path leads out of the folder.
    pub(super) fn read(mut all: &[u8]) -> io::Result<Vec<(String, i64, &[u8])>> {
        let wrong = || io::Error::new(io::ErrorKind::InvalidData, "the save is damaged");
        let mut files = Vec::new();
        while let Some((head, rest)) = all.split_at_checked(BLOCK) {
            if head.iter().all(|&b| b == 0) {
                return Ok(files);
            }
            let text = |from: usize, to: usize| {
                let field = head[from..to].split(|&b| b == 0).next().unwrap_or_default();
                std::str::from_utf8(field).map(str::trim).map_err(|_| wrong())
            };
            let number = |from, to| i64::from_str_radix(text(from, to)?, 8).map_err(|_| wrong());
            let (name, before) = (text(0, 100)?, text(345, 500)?);
            let path = if before.is_empty() { name.into() } else { format!("{before}/{name}") };
            let safe = !path.is_empty()
                && !path.contains('\\')
                && path.split('/').all(|part| !["", ".", ".."].contains(&part));
            let size = usize::try_from(number(124, 135)?).map_err(|_| wrong())?;
            if !safe || head[156] != b'0' || size > rest.len() {
                return Err(wrong());
            }
            files.push((path, number(136, 147)?, &rest[..size]));
            all = rest.get(size.next_multiple_of(BLOCK)..).unwrap_or_default();
        }
        // It ends with an empty block, and this one does not end.
        Err(wrong())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_save_that_was_used_last_is_in_use_and_none_is_lost() {
        let (a, b, c) = (Some(("a", 10)), Some(("b", 20)), Some(("c", 5)));
        assert_eq!(decide(None, None, None), Do::Nothing);
        assert_eq!(decide(None, None, b), Do::Take);
        assert_eq!(decide(a, None, None), Do::Bring);
        assert_eq!(decide(a, Some("x"), Some(("a", 99))), Do::Nothing);
        // Only one side went on, whatever its clock says.
        assert_eq!(decide(a, Some("a"), c), Do::Take);
        assert_eq!(decide(c, Some("b"), b), Do::Bring);
        // Both did: the later one is in use, and the other one is kept.
        assert_eq!(decide(b, Some("x"), a), Do::Bring);
        assert_eq!(decide(a, Some("x"), b), Do::BringAndTake);
        assert_eq!(decide(a, None, b), Do::BringAndTake);
    }

    #[test]
    fn each_system_keeps_its_saves_where_its_core_does() {
        let of = |system, game| {
            let all = places(system, Path::new("/core"), game);
            all.into_iter().map(|p| (p.kind, p.slot, p.at)).collect::<Vec<_>>()
        };
        let file = |path: &str| At::File(path.into());
        assert_eq!(of("nes", "ab"), [("battery", 1, file("/core/saves/ab.sav"))]);
        assert_eq!(
            of("psx", "ab"),
            [
                ("memcard", 1, file("/core/cards/port1.sav")),
                ("memcard", 2, file("/core/cards/port2.sav"))
            ]
        );
        assert_eq!(of("xbox", "4d530002")[0].0, "files");
        assert!(of("xbox", "a disc that is not known").is_empty());
    }

    #[test]
    fn the_folders_of_a_title_go_as_one_and_replace_what_is_there() {
        let (from, to) = (tempfile::tempdir().expect("a"), tempfile::tempdir().expect("b"));
        let parts = vec![PathBuf::from("UDATA/4d530002"), PathBuf::from("TDATA/4d530002")];
        let at = |root: &Path| At::Folders(root.into(), parts.clone());
        let file = |root: &Path, path: &str, bytes: &[u8], when: i64| {
            put(&root.join(path), bytes).expect("a file");
            let file = std::fs::File::options().write(true).open(root.join(path)).expect("a file");
            file.set_modified(time(when)).expect("a time");
        };
        assert!(read(&at(from.path())).expect("read").is_none());
        let long = format!("UDATA/4d530002/{}/{}.xbx", "f".repeat(60), "s".repeat(70));
        file(from.path(), "UDATA/4d530002/0001/save.bin", &[7; 1000], 1000);
        file(from.path(), &long, b"", 2000);
        file(from.path(), "TDATA/4d530002/$u/x", b"x", 1500);
        file(from.path(), "UDATA/other/y", b"another title's", 9000);
        let (bytes, when) = read(&at(from.path())).expect("read").expect("a save");
        assert_eq!(when, 2000);
        assert_eq!(read(&at(from.path())).expect("read").expect("a save").0, bytes);

        file(to.path(), "UDATA/4d530002/0002/old.bin", b"old", 1);
        file(to.path(), "UDATA/other/y", b"stays", 1);
        write(&at(to.path()), &bytes, when).expect("written");
        assert_eq!(read(&at(to.path())).expect("read").expect("a save").0, bytes);
        assert!(!to.path().join("UDATA/4d530002/0002").exists());
        assert_eq!(std::fs::read(to.path().join("UDATA/other/y")).expect("a file"), b"stays");
        assert_eq!(std::fs::read_dir(to.path()).expect("a folder").count(), 2);

        // One that is damaged, or that leads elsewhere, changes nothing.
        let mut other = Vec::new();
        tar::put(&mut other, "UDATA/other/y", 1, b"no").expect("a file");
        assert!(write(&at(to.path()), &other, 1).is_err());
        assert!(write(&at(to.path()), &bytes[..900], 1).is_err());
        for path in ["UDATA/4d530002/../../x", "/etc/passwd", "UDATA//x"] {
            let mut bad = Vec::new();
            tar::put(&mut bad, path, 1, b"no").expect("a file");
            assert!(tar::read(&bad).is_err(), "{path}");
        }
        assert_eq!(read(&at(to.path())).expect("read").expect("a save").0, bytes);
    }
}
