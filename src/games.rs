//! **The games it finds**: each system has its own folders, so that no file's name ends
//! ambiguously (a `.bin` is a Mega Drive game in one and a track in another). Games are looked
//! for in the folders in them too, a few levels down, for a disc with its tracks. A track that a
//! `.cue` names is not a game of its own.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use forge_app::standalone::{Core, Opens};

use crate::identify::Kind;
use crate::places::Item;

/// A system: its folder under `games`, what the list calls it, the cores that play it, and how
/// its games are known.
pub struct System {
    /// The folder of its games, under `games`, and its name in settings.
    pub folder: &'static str,
    /// Its short name, on a game's row and its tab.
    pub label: &'static str,
    /// Its whole name.
    pub name: &'static str,
    /// **The cores that play its games:** our dynamic `forge-c` core first, and then libretro
    /// cores from the player's folder of cores (desktop only). The first is the default.
    pub cores: Vec<Player>,
    /// How its games are known.
    pub kind: Kind,
    /// What the desktop knows its emulator by: its id (used for hub compatibility lookups) and
    /// optional static icon. Dynamic cores also supply their PNG icon via `forge-c`.
    pub desktop: forge_app::desktop::App,
}

/// A core that plays a system's games.
#[derive(Clone, Copy, Debug)]
pub enum Player {
    /// One of our dynamic `forge-c` cores, loaded from `<data_dir>/cores/` (desktop) or
    /// `nativeLibraryDir` (Android) and updated automatically from the hub manifest.
    Dynamic(&'static crate::cores::CatalogEntry),
    /// A libretro core from the player's folder of cores, loaded when a game is played.
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    Libretro(&'static crate::libretro::Loadable),
}

impl Player {
    /// Its name: the emulator's (`nesemu`), or the libretro core's library's (`snes9x_libretro`).
    pub fn name(&self) -> String {
        match self {
            Self::Dynamic(entry) => entry.emulator_id.to_owned(),
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            Self::Libretro(loadable) => format!("{}_libretro", loadable.found.name()),
        }
    }

    /// Official emuforge emulator id if this is a dynamic `forge-c` core.
    pub fn emulator_id(&self) -> Option<&'static str> {
        match self {
            Self::Dynamic(entry) => Some(entry.emulator_id),
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            Self::Libretro(_) => None,
        }
    }

    /// Whether this core is currently loaded and ready to play on this machine.
    pub fn is_installed(&self) -> bool {
        match self {
            Self::Dynamic(entry) => crate::cores::loaded(entry.emulator_id).is_some(),
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            Self::Libretro(_) => true,
        }
    }

    /// The ends of the names of the files that it plays.
    pub fn kinds(&self) -> Vec<&'static str> {
        match self {
            Self::Dynamic(entry) => entry.extensions.to_vec(),
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            Self::Libretro(loadable) => loadable.kinds.clone(),
        }
    }

    /// The core, as forge-app plays it.
    ///
    /// # Errors
    /// A dynamic core is not installed yet or cannot be loaded, in words for the player.
    pub fn core(&self) -> Result<Core, String> {
        match self {
            Self::Dynamic(entry) => {
                let found = crate::cores::loaded(entry.emulator_id)
                    .ok_or_else(|| crate::cores::unavailable_reason(entry.emulator_id))?;
                found.core()
            }
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            Self::Libretro(loadable) => loadable.found.core(),
        }
    }

    /// What the player is told about it, besides its name, if anything.
    pub fn note(&self) -> Option<String> {
        match self {
            Self::Dynamic(entry) => {
                (!self.is_installed()).then(|| crate::cores::unavailable_reason(entry.emulator_id))
            }
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            Self::Libretro(loadable) => loadable.note(),
        }
    }
}

impl Player {
    /// Where it keeps its data, when that is not where its own app keeps it: a libretro core's
    /// is in the front end's data folder; an emuforge dynamic core shares its standalone app's
    /// data folder on desktop (and `<frontend_data>/<emu>` on mobile).
    pub fn data_dir(&self) -> Option<std::path::PathBuf> {
        match self {
            Self::Dynamic(_) => None,
            #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
            Self::Libretro(_) => crate::libretro::data_of(&self.name()),
        }
    }
}

/// **The core that plays a game:** the one chosen for it or for its system, or else the first of
/// the system's cores that plays its kind of file, ours first.
pub fn player_for(system: usize, game: &Path) -> Player {
    let system = &crate::SYSTEMS[system];
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    if let Some(name) = crate::libretro::choice_of(system.folder, game)
        && let Some(player) = system.cores.iter().find(|core| core.name() == name)
    {
        return *player;
    }
    let end = game.extension().unwrap_or_default();
    let plays = |core: &&Player| core.kinds().iter().any(|kind| end.eq_ignore_ascii_case(kind));
    *system.cores.iter().find(plays).unwrap_or(&system.cores[0])
}

/// **Chooses a core** for a game, or for all of its system's games (and then none for the game
/// itself). It is kept. On mobile there is only one core for each system.
pub fn choose(system: usize, game: &Path, core: Option<&str>, for_system: bool) {
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    crate::libretro::change(|choices| {
        if for_system {
            choices.choose_system(crate::SYSTEMS[system].folder, core);
            choices.choose_game(game, None);
        } else {
            choices.choose_game(game, core);
        }
    });
    #[cfg(any(target_os = "android", target_os = "ios", target_family = "wasm"))]
    let _ = (system, game, core, for_system);
}

impl System {
    /// The ends of the names of the files that its cores play.
    pub fn kinds(&self) -> Vec<&'static str> {
        let mut all: Vec<&'static str> = Vec::new();
        for kind in self.cores.iter().flat_map(Player::kinds) {
            if !all.iter().any(|k| k.eq_ignore_ascii_case(kind)) {
                all.push(kind);
            }
        }
        all
    }

    /// Official emuforge emulator id if this system has a dynamic `forge-c` core.
    pub fn emulator_id(&self) -> Option<&'static str> {
        self.cores.iter().find_map(Player::emulator_id)
    }

    /// PNG icon bytes from the dynamically loaded `forge-c` core, or the static fallback.
    pub fn icon_png(&self) -> Option<Vec<u8>> {
        #[cfg(not(target_family = "wasm"))]
        if let Some(id) = self.emulator_id()
            && let Some(found) = crate::cores::loaded(id)
            && let Some(bytes) = found.icon_png.as_deref()
        {
            return Some(bytes.to_vec());
        }
        self.desktop.icon.map(|b| b.to_vec())
    }
}

/// The ends of the names of the files that a core opens.
pub fn kinds(core: Core) -> Vec<&'static str> {
    let mut kinds = core.emulator.files.to_vec();
    match core.opens {
        Opens::Files => kinds.push("zip"),
        Opens::Discs(_) => kinds.extend(["cue", "chd", "zip"]),
        Opens::Paths(_) | Opens::Loaded(_) => {}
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
    find_items(folder, kinds).into_iter().map(|item| item.path).collect()
}

/// The same, with each game's size and time of change, as the folder lists them
/// ([`crate::places::list`]): a folder that Android's picker gave is not read by its paths.
pub fn find_items(folder: &Path, kinds: &[&str]) -> Vec<Item> {
    let mut found = Vec::new();
    walk(folder, kinds, 0, &mut found);
    // A sheet that was made on Windows can have other capitals than its files.
    let key = |path: &Path| path.to_string_lossy().to_lowercase();
    let named = found.iter().flat_map(|item| [tracks(&item.path), m3u_discs(&item.path)]);
    let hidden: HashSet<String> = named.flatten().map(|path| key(&path)).collect();
    let mut games: Vec<Item> = found
        .into_iter()
        .filter(|item| {
            is_kind(&item.path, kinds) && !hidden.contains(&key(&item.path)) && !is_bios(&item.path)
        })
        .collect();
    games.sort_by(|a, b| a.path.cmp(&b.path));
    games
}

fn walk(folder: &Path, kinds: &[&str], depth: usize, found: &mut Vec<Item>) {
    let items = crate::places::list_for_games(folder, kinds);
    // ES-DE convention: a subfolder containing `noload.txt` is skipped entirely.
    if depth > 0
        && items.iter().any(|item| {
            !item.folder
                && item
                    .path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("noload.txt"))
        })
    {
        return;
    }
    let (folders, files): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|item| item.folder);
    found.extend(files);
    if depth >= DEPTH {
        return;
    }
    for inner in folders {
        // RomM can have a console's files beside its games: `snes/roms` and `snes/bios`.
        let name = inner.path.file_name().unwrap_or_default().to_string_lossy();
        if crate::folder_names::is_for_bios(&name) {
            continue;
        }
        drop(name);
        walk(&inner.path, kinds, depth + 1, found);
    }
}

fn is_bios(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.get(..6).is_some_and(|start| start.eq_ignore_ascii_case("[BIOS]"))
}

fn is_kind(path: &Path, kinds: &[&str]) -> bool {
    let end = path.extension().unwrap_or_default();
    kinds.iter().any(|kind| end.eq_ignore_ascii_case(kind))
}

/// **The files that a game is in**, with its own first: a `.cue`'s tracks, a playlist's discs with
/// theirs, and the `.sbi` beside a disc. Each is where it is on the disk.
pub fn files_of(game: &Path) -> Vec<PathBuf> {
    let there = |path: &Path| {
        let (folder, name) = (path.parent()?, path.file_name()?.to_str()?);
        Some(forge_disc::opened::beside(folder, name)).filter(|path| path.is_file())
    };
    let mut all = vec![game.to_owned()];
    let mut next = 0;
    while let Some(path) = all.get(next).cloned() {
        next += 1;
        let sbi = is_kind(&path, &["cue", "chd"]).then(|| path.with_extension("sbi"));
        for other in tracks(&path).into_iter().chain(m3u_discs(&path)).chain(sbi) {
            if let Some(other) = there(&other).filter(|other| !all.contains(other)) {
                all.push(other);
            }
        }
    }
    all
}

/// The disc files referenced by an ES-DE `.m3u` playlist, so individual discs stay hidden.
fn m3u_discs(path: &Path) -> Vec<PathBuf> {
    if !is_kind(path, &["m3u"]) {
        return Vec::new();
    }
    let mut text = Vec::new();
    let read = forge_disc::opened::open(path).and_then(|mut file| {
        use std::io::Read;
        file.by_ref().take(1 << 18).read_to_end(&mut text)
    });
    if read.is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&text);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let folder = path.parent().unwrap_or(Path::new(""));
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|rel| folder.join(if cfg!(windows) { rel.into() } else { rel.replace('\\', "/") }))
        .collect()
}

/// The files that a `.cue` names, beside it; nothing for another file.
fn tracks(path: &Path) -> Vec<PathBuf> {
    if !is_kind(path, &["cue"]) {
        return Vec::new();
    }
    let mut text = Vec::new();
    let read = forge_disc::opened::open(path).and_then(|mut file| {
        use std::io::Read;
        file.by_ref().take(1 << 20).read_to_end(&mut text)
    });
    if read.is_err() {
        return Vec::new();
    }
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
            // Only its name counts: a sheet can have a path of the computer that made it.
            Some(folder.join(name.rsplit(['/', '\\']).next()?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_system_has_touch_controls_of_its_own() {
        use forge_app::touch_controls::canonical_system;
        for system in crate::SYSTEMS.iter() {
            assert_eq!(canonical_system(system.folder), system.folder);
            if let Some(emulator) = system.emulator_id() {
                assert_eq!(canonical_system(emulator), system.folder, "{emulator}");
            }
        }
    }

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
        put("segacd/Other (USA)/Other.cue", "FILE \"C:\\rips\\OTHER.BIN\" BINARY\n");
        put("segacd/Other (USA)/Other.bin", "");
        put("bios/boot.bin", "");
        put("[BIOS] 32X M68000 (USA).zip", "");
        let found: Vec<String> = find(games, &["md", "bin", "cue", "zip"])
            .iter()
            .map(|path| path.strip_prefix(games).expect("in it").to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            found,
            [
                "A game.zip",
                "Disc/Disc.cue",
                "USA/Sonic/Sonic.md",
                "b game.bin",
                "segacd/Other (USA)/Other.cue"
            ]
        );
    }

    #[test]
    fn a_games_files_are_its_tracks_and_discs() {
        let home = tempfile::tempdir().expect("a folder");
        let put = |path: &str, text: &str| {
            let path = home.path().join(path);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
            std::fs::write(path, text).expect("a file");
        };
        put("a.m3u", "discs/1.cue\ndiscs/2.chd\n../secret.txt\n");
        put("discs/1.cue", "FILE \"C:\\x\\ONE.BIN\" BINARY\nFILE \"none.bin\" BINARY\n");
        put("discs/one.bin", "");
        put("discs/2.chd", "");
        put("discs/2.sbi", "");
        put("discs/other.bin", "");
        let of = |game: &str| -> Vec<String> {
            (files_of(&home.path().join(game)).iter())
                .map(|p| p.strip_prefix(home.path()).expect("in it").to_string_lossy().into_owned())
                .collect()
        };
        // A disk that takes a name in any case gives the track as the sheet writes it.
        let track = if home.path().join("discs/ONE.BIN").exists() { "ONE.BIN" } else { "one.bin" };
        let track = format!("discs/{track}");
        assert_eq!(of("a.m3u"), ["a.m3u", "discs/1.cue", "discs/2.chd", &track, "discs/2.sbi"]);
        assert_eq!(of("discs/other.bin"), ["discs/other.bin"]);
    }

    #[test]
    fn a_missing_folder_has_no_games() {
        let home = tempfile::tempdir().expect("a folder");
        assert!(find(&home.path().join("nothing"), &["nes"]).is_empty());
    }
}
