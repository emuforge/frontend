//! **The games it finds**: one folder per system under the data folder (`games/nes` and so
//! on), so that no file's name ends ambiguously, and in the folders in them, one level down,
//! for a disc with its tracks. A track that a `.cue` names is not a game of its own.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use forge_app::standalone::{Core, Opens};

/// A system: its folder under `games`, what the list calls it, and its core.
pub struct System {
    /// The folder of its games, under `games`.
    pub folder: &'static str,
    /// What the list says on a game's right.
    pub label: &'static str,
    /// The core that runs its games. A core can make itself when the app starts (n64emu lists
    /// the GPUs for its settings), so it is asked for.
    pub core: fn() -> Core,
}

/// A game that was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    /// Its system, by its place in the systems.
    pub system: usize,
    /// Its file.
    pub path: PathBuf,
    /// Its name: the file's, without how it ends.
    pub name: String,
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

/// Every game in `games`, by system and then by name.
pub fn find(games: &Path, systems: &[System]) -> Vec<Game> {
    let mut all = Vec::new();
    for (at, system) in systems.iter().enumerate() {
        let kinds = kinds((system.core)());
        let mut found = Vec::new();
        let folder = games.join(system.folder);
        for path in files(&folder) {
            found.push(path);
        }
        // A disc in a folder of its own.
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                found.extend(files(&entry.path()));
            }
        }
        let tracks: HashSet<PathBuf> = found.iter().flat_map(|path| tracks(path)).collect();
        let mut games: Vec<Game> = found
            .into_iter()
            .filter(|path| is_kind(path, &kinds) && !tracks.contains(path))
            .map(|path| {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                Game { system: at, path, name }
            })
            .collect();
        games.sort_by_key(|game| game.name.to_lowercase());
        all.extend(games);
    }
    all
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
    use forge_app::standalone::Emulator;

    static FILES: Emulator = Emulator {
        name: "cart",
        version: "0",
        commit: None,
        files: &["nes"],
        buttons: &[],
        settings: &[],
        help: "",
        load: |_, _| Err("no".into()),
    };
    static DISCS: Emulator = Emulator { name: "disc", files: &["md", "bin"], ..FILES };
    static CART: Core = Core { emulator: &FILES, opens: Opens::Files };
    static DISC: Core = Core { emulator: &DISCS, opens: Opens::Discs(|_, _| Err("no".into())) };

    #[test]
    fn games_are_found_by_system_and_name_and_a_cue_hides_its_tracks() {
        let home = tempfile::tempdir().expect("a folder");
        let games = home.path();
        let put = |path: &str, text: &str| {
            let path = games.join(path);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
            std::fs::write(path, text).expect("a file");
        };
        put("nes/b game.nes", "");
        put("nes/A game.zip", "");
        put("nes/notes.txt", "");
        put("nes/.hidden.nes", "");
        put("md/Cart.bin", "");
        put(
            "md/Disc/Disc.cue",
            "FILE \"Disc (Track 1).bin\" BINARY\nFILE \"Disc (Track 2).bin\" BINARY\n",
        );
        put("md/Disc/Disc (Track 1).bin", "");
        put("md/Disc/Disc (Track 2).bin", "");
        let systems = [
            System { folder: "nes", label: "NES", core: || CART },
            System { folder: "md", label: "MD", core: || DISC },
        ];
        let found: Vec<_> =
            find(games, &systems).into_iter().map(|game| (game.system, game.name)).collect();
        let names = |list: &[(usize, &str)]| {
            list.iter().map(|&(s, n)| (s, n.to_owned())).collect::<Vec<_>>()
        };
        assert_eq!(found, names(&[(0, "A game"), (0, "b game"), (1, "Cart"), (1, "Disc")]));
    }

    #[test]
    fn a_missing_folder_has_no_games() {
        let home = tempfile::tempdir().expect("a folder");
        let systems = [System { folder: "nes", label: "NES", core: || CART }];
        assert!(find(&home.path().join("nothing"), &systems).is_empty());
    }
}
