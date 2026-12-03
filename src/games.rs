//! **The games it finds**: each system has its own folders, so that no file's name ends
//! ambiguously (a `.bin` is a Mega Drive game in one and a track in another). Games are looked
//! for in the folders in them too, a few levels down, for a disc with its tracks. A track that a
//! `.cue` names is not a game of its own.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use forge_app::standalone::{Core, Opens};

use crate::identify::Kind;

/// A system: its folder under `games` on Android, what the list calls it, its core, and how its
/// games are known.
pub struct System {
    /// The folder of its games, under `games`, and its name in settings.
    pub folder: &'static str,
    /// Its short name, on a game's row and its tab.
    pub label: &'static str,
    /// Its whole name.
    pub name: &'static str,
    /// The core that runs its games. A core can make itself when the app starts (n64emu lists
    /// the GPUs for its settings), so it is asked for.
    pub core: fn() -> Core,
    /// How its games are known.
    pub kind: Kind,
    /// What the desktop knows its emulator by: its name and its icon, which the home screen shows.
    pub desktop: forge_app::desktop::App,
}

/// The ends of the names of the files that a core opens.
pub fn kinds(core: Core) -> Vec<&'static str> {
    let mut kinds = core.emulator.files.to_vec();
    match core.opens {
        Opens::Files => kinds.push("zip"),
        Opens::Discs(_) => kinds.extend(["cue", "chd", "zip"]),
        Opens::Paths(_) => {}
    }
    kinds
}

/// How deep in a folder games are looked for: a disc's own folder, in a folder of a series or a
/// region.
const DEPTH: usize = 3;

/// **The games in a folder** and the folders in it, sorted: the files whose names end as `kinds`
/// says, without the tracks that a `.cue` names, hidden ones, or a console's own files. emuforge's
/// cores need no BIOS or boot ROM, so those are no games (No-Intro and Redump name them
/// `[BIOS] ...`).
pub fn find(folder: &Path, kinds: &[&str]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(folder, 0, &mut found);
    let tracks: HashSet<PathBuf> = found.iter().flat_map(|path| tracks(path)).collect();
    let mut games: Vec<PathBuf> = found
        .into_iter()
        .filter(|path| is_kind(path, kinds) && !tracks.contains(path) && !is_bios(path))
        .collect();
    games.sort();
    games
}

fn walk(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    found.extend(files(folder));
    if depth >= DEPTH {
        return;
    }
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        if !hidden && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            walk(&entry.path(), depth + 1, found);
        }
    }
}

/// The files in a folder, without the hidden ones.
fn files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .collect()
}

fn is_bios(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.get(..6).is_some_and(|start| start.eq_ignore_ascii_case("[BIOS]"))
}

fn is_kind(path: &Path, kinds: &[&str]) -> bool {
    let end = path.extension().unwrap_or_default();
    kinds.iter().any(|kind| end.eq_ignore_ascii_case(kind))
}

/// The files that a `.cue` names, beside it; nothing for another file.
fn tracks(path: &Path) -> Vec<PathBuf> {
    if !is_kind(path, &["cue"]) {
        return Vec::new();
    }
    let Ok(text) = std::fs::read(path) else { return Vec::new() };
    let text = String::from_utf8_lossy(&text);
    let folder = path.parent().unwrap_or(Path::new(""));
    text.lines()
        .filter_map(|line| {
            let line = line.trim();
            let rest = line.get(..5).filter(|head| head.eq_ignore_ascii_case("FILE "))?;
            let rest = &line[rest.len()..];
            let name = match rest.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next()?,
                None => rest.rsplit_once(' ').map_or(rest, |(name, _)| name),
            };
            Some(folder.join(name))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_found_in_folders_and_a_cue_hides_its_tracks() {
        let home = tempfile::tempdir().expect("a folder");
        let games = home.path();
        let put = |path: &str, text: &str| {
            let path = games.join(path);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
            std::fs::write(path, text).expect("a file");
        };
        put("b game.bin", "");
        put("A game.zip", "");
        put("notes.txt", "");
        put(".hidden.bin", "");
        put("USA/Sonic/Sonic.md", "");
        put(
            "Disc/Disc.cue",
            "FILE \"Disc (Track 1).bin\" BINARY\nFILE \"Disc (Track 2).bin\" BINARY\n",
        );
        put("Disc/Disc (Track 1).bin", "");
        put("Disc/Disc (Track 2).bin", "");
        put("a/b/c/d/too deep.md", "");
        put("[BIOS] 32X M68000 (USA).zip", "");
        let found: Vec<String> = find(games, &["md", "bin", "cue", "zip"])
            .iter()
            .map(|path| path.strip_prefix(games).expect("in it").to_string_lossy().into_owned())
            .collect();
        assert_eq!(found, ["A game.zip", "Disc/Disc.cue", "USA/Sonic/Sonic.md", "b game.bin"]);
    }

    #[test]
    fn a_missing_folder_has_no_games() {
        let home = tempfile::tempdir().expect("a folder");
        assert!(find(&home.path().join("nothing"), &["nes"]).is_empty());
    }
}
