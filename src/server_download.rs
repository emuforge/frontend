//! **A server's game, for the player's own library.** All of its files come under other names first,
//! and take their places together at the end, so one that is stopped leaves the library as it was.

use std::fs::File;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crate::places;
use crate::remote::RemoteGame;
use crate::server_client::ServerClient;
use crate::settings::Settings;

/// How much is asked for at once. What was asked for is all that a broken connection costs.
const PART: u64 = 4 << 20;

/// How often a part is asked for before the download is given up.
const TRIES: u32 = 6;

/// The names of files that are not whole yet, so that the app can clean up when it was ended.
const LEFT: &str = "downloading.txt";

/// A file that comes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted {
    game: String,
    name: String,
    size: u64,
    dest: PathBuf,
}

impl Wanted {
    fn part(&self) -> PathBuf {
        let mut name = self.dest.file_name().unwrap_or_default().to_owned();
        name.push(".part");
        self.dest.with_file_name(name)
    }
}

/// What a download writes, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    files: Vec<Wanted>,
    /// The folder of the system that the game goes to.
    pub folder: PathBuf,
    /// All of it, in bytes.
    pub size: u64,
    /// The files that are there already, and that it would overwrite.
    pub there: Vec<PathBuf>,
}

/// A name that a server gave, as a path in a folder: never one that leads out of it.
fn inside(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(name);
    let plain = |part| matches!(part, Component::Normal(_));
    (path.components().next().is_some() && path.components().all(plain)).then_some(path)
}

/// Whether files can be put into a folder, which is made if need be.
fn can_write(folder: &Path) -> bool {
    let probe = folder.join(".emuforge-probe");
    let can = std::fs::create_dir_all(folder).is_ok() && File::create(&probe).is_ok();
    let _ = std::fs::remove_file(probe);
    can
}

/// **The folder that a system's new games go to**: the player's own one for it, or one that is made
/// in their folder of games, and else the app's own, which is all that can be written on Android.
fn folder_for(system: usize, settings: &Settings, data: &Path) -> PathBuf {
    let own = places::own_folder(data, system);
    let theirs = places::folders(settings, data)
        .into_iter()
        .filter(|(at, folder)| *at == system && *folder != own)
        .map(|(_, folder)| folder);
    let made = (settings.rom_roots.iter())
        .filter_map(places::root)
        .filter(|root| root.is_dir())
        .map(|root| root.join(crate::SYSTEMS[system].folder));
    theirs.filter(|folder| folder.is_dir()).chain(made).find(|f| can_write(f)).unwrap_or(own)
}

/// **Looks up what a game is of**, and where it goes. `games` are its files as the server lists them:
/// several for a game of several discs. `beside` are the sets that an arcade set can need, which are
/// left as they are where they are there. `known` says where the library has a file of this name.
///
/// # Errors
/// The server does not answer, or does not have the game any more.
pub fn plan(
    client: &ServerClient,
    (games, beside): (&[RemoteGame], &[RemoteGame]),
    (settings, data): (&Settings, &Path),
    known: &dyn Fn(usize, &str) -> Option<PathBuf>,
) -> Result<Plan, String> {
    let first = games.first().ok_or("the server does not have this game any more")?;
    let system = crate::system(&first.system).ok_or("this app does not have its system")?;
    let folder = folder_for(system, settings, data);
    let mut files: Vec<Wanted> = Vec::new();
    for (game, needed) in
        games.iter().map(|game| (game, true)).chain(beside.iter().map(|game| (game, false)))
    {
        let parts = client.game_files(&game.id)?;
        let stem = Path::new(&game.file).file_stem().unwrap_or_default();
        // A disc of several files has a folder of its own.
        let place = match known(system, &game.file).and_then(|p| p.parent().map(Path::to_owned)) {
            Some(place) if can_write(&place) => place,
            _ if parts.len() > 1 => folder.join(stem),
            _ => folder.clone(),
        };
        for part in parts {
            let name = inside(&part.name).ok_or_else(|| format!("{} is no name", part.name))?;
            let dest = place.join(name);
            let twice = files.iter().any(|file| file.dest == dest);
            if !twice && (needed || !dest.exists()) {
                files.push(Wanted {
                    game: game.id.clone(),
                    name: part.name,
                    size: part.size,
                    dest,
                });
            }
        }
    }
    let size = files.iter().map(|file| file.size).sum();
    let there = files.iter().map(|f| f.dest.clone()).filter(|dest| dest.exists()).collect();
    Ok(Plan { files, folder, size, there })
}

/// **Gets all of a plan.** `there` counts the bytes that came, and `stop` ends it.
///
/// # Errors
/// It was stopped, the server went away, or a file cannot be written: nothing is left of it then.
pub fn run(
    client: &ServerClient,
    plan: &Plan,
    data: &Path,
    there: &AtomicU64,
    stop: &AtomicBool,
) -> Result<(), String> {
    let parts: Vec<PathBuf> = plan.files.iter().map(Wanted::part).collect();
    let list: Vec<String> = parts.iter().map(|part| part.display().to_string()).collect();
    let _ = std::fs::write(data.join(LEFT), list.join("\n"));
    let folders: Vec<PathBuf> = (plan.files.iter())
        .filter_map(|file| file.dest.parent())
        .filter(|folder| !folder.exists())
        .map(Path::to_owned)
        .collect();
    let got =
        plan.files.iter().try_for_each(|file| get(client, file, there, stop)).and_then(|()| {
            plan.files.iter().try_for_each(|file| {
                std::fs::rename(file.part(), &file.dest)
                    .map_err(|e| format!("{}: {e}", file.dest.display()))
            })
        });
    if got.is_err() {
        parts.iter().for_each(|part| drop(std::fs::remove_file(part)));
        // Only those that it made, and only while nothing is in them.
        folders.iter().for_each(|folder| drop(std::fs::remove_dir(folder)));
    }
    let _ = std::fs::remove_file(data.join(LEFT));
    got
}

fn get(
    client: &ServerClient,
    file: &Wanted,
    there: &AtomicU64,
    stop: &AtomicBool,
) -> Result<(), String> {
    let part = file.part();
    let says = |e: std::io::Error| format!("{}: {e}", part.display());
    if let Some(folder) = part.parent() {
        std::fs::create_dir_all(folder).map_err(says)?;
    }
    let mut out = File::create(&part).map_err(says)?;
    let mut at = 0;
    while at < file.size {
        let length = PART.min(file.size - at);
        let mut tries = 0;
        let bytes = loop {
            if stop.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            match client.file_part(&file.game, &file.name, at, length) {
                Ok(bytes) if bytes.len() as u64 == length => break bytes,
                Ok(_) => return Err(format!("{} is another file now", file.name)),
                Err(e) if tries + 1 == TRIES => return Err(e),
                Err(e) => log::info!(target: "server", "{} at {at}: {e}", file.name),
            }
            tries += 1;
            for _ in 0..tries * 10 {
                if !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        };
        out.write_all(&bytes).map_err(says)?;
        at += length;
        there.fetch_add(length, Ordering::Relaxed);
    }
    out.flush().map_err(says)
}

/// Takes away what a download left when the app was ended.
pub fn clean(data: &Path) {
    let list = data.join(LEFT);
    let Ok(text) = std::fs::read_to_string(&list) else { return };
    for part in text.lines().filter(|line| line.ends_with(".part")) {
        let _ = std::fs::remove_file(part);
    }
    let _ = std::fs::remove_file(list);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_servers_name_never_leads_out_of_the_folder() {
        assert_eq!(inside("Track 01.bin"), Some("Track 01.bin".into()));
        assert_eq!(inside("sub/Track 01.bin"), Some("sub/Track 01.bin".into()));
        for name in ["", "../x", "/etc/x", "a/../../x", "."] {
            assert_eq!(inside(name), None, "{name}");
        }
    }

    #[test]
    fn games_go_to_the_players_own_folders() {
        let (data, root) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (nes, md) = (
            crate::system("nes").unwrap(),
            crate::system("genesis").or(crate::system("md")).unwrap(),
        );
        let mut settings = Settings::default();
        assert_eq!(folder_for(nes, &settings, data.path()), places::own_folder(data.path(), nes));
        std::fs::create_dir(root.path().join("Genesis")).unwrap();
        settings.add_rom_root(crate::settings::Place::Path(root.path().into()));
        assert_eq!(folder_for(md, &settings, data.path()), root.path().join("Genesis"));
        assert_eq!(folder_for(nes, &settings, data.path()), root.path().join("nes"));
    }
}
