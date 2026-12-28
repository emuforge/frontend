//! **libretro cores, on the desktop.** The player names a folder of cores (`libretro = FOLDER` in
//! the settings, or `--libretro FOLDER`), and each `*_libretro` library there, with the `.info`
//! beside it, plays games like one of ours, through forge's host (`forge-libretro`):
//!
//! - **A core of a system of ours** (by its `.info`'s `systemid`: `nes`, `super_nes`,
//!   `mega_drive`, `nintendo_64` and so on) is a second choice for that system. Ours stays the
//!   default.
//! - **A core of another system** is a system of its own, with a folder of games of its name.
//! - **The choice** is kept for a system or for a game, in `libretro.txt` in the data folder. A
//!   game without one is played by the system's choice, or by the first core that plays its kind
//!   of file.
//! - Each core keeps its data in `libretro/<name>` in the data folder.
//!
//! **Nothing is downloaded, and no core comes with the app.** Android and iOS do not run code that
//! was loaded from storage, so this is not there. A core that names files of the console's maker
//! in its `.info` says so, and nothing more: emuforge neither asks for them nor says where they
//! come from. A core that draws with the GPU (`required_hw_api`) is listed, and says that the host
//! does not give it the GPU yet.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use forge_libretro::host::Found;

use crate::games::{Player, System};
use crate::identify::Kind;

/// The file of choices, in the data folder.
pub const FILE: &str = "libretro.txt";

/// A libretro core that the app can load, and the kinds of file that it plays.
#[derive(Debug)]
pub struct Loadable {
    /// The core's library and `.info`.
    pub found: Found,
    /// The ends of the names of the files that it plays, from its `.info`.
    pub kinds: Vec<&'static str>,
}

impl Loadable {
    fn new(found: Found) -> Self {
        let mut kinds: Vec<&'static str> = found
            .info
            .extensions()
            .into_iter()
            .map(|kind| &*Box::leak(kind.into_boxed_str()))
            .collect();
        // The host reads a game out of a ZIP for a core that takes it from memory.
        if !found.info.needs_path() && !kinds.contains(&"zip") {
            kinds.push("zip");
        }
        Self { found, kinds }
    }

    /// What the player is told about it besides its name, if anything: what it needs.
    pub fn note(&self) -> Option<String> {
        let mut needs = Vec::new();
        if self.found.info.needs_gpu().is_some() {
            needs.push("draws with the GPU, which the app does not give it yet");
        }
        if self.found.info.needs_maker_files() {
            needs.push("names files of the console's maker");
        }
        (!needs.is_empty()).then(|| needs.join(", "))
    }
}

/// A system of ours, by the `systemid` that libretro's `.info` files give it.
const OURS: &[(&str, &str)] = &[
    ("nes", "nes"),
    ("sg_1000", "sg1000"),
    ("master_system", "sms"),
    ("sega_master_system", "sms"),
    ("game_gear", "sms"),
    ("super_nes", "snes"),
    ("snes", "snes"),
    ("mega_drive", "md"),
    ("genesis", "md"),
    ("sega_cd", "md"),
    ("32x", "md"),
    ("nintendo_64", "n64"),
    ("n64", "n64"),
    ("xbox", "xbox"),
    ("playstation", "psx"),
    ("psx", "psx"),
    ("playstation_2", "ps2"),
    ("ps2", "ps2"),
    ("dreamcast", "dc"),
    ("sega_dreamcast", "dc"),
    ("dc", "dc"),
    ("gamecube", "gc"),
    ("nintendo_gamecube", "gc"),
    ("gc", "gc"),
    ("game_boy", "gb"),
    ("game_boy_color", "gb"),
    ("game_boy_advance", "gba"),
    ("nintendo_ds", "nds"),
    ("atari_lynx", "lynx"),
    ("wonderswan", "wonderswan"),
    ("neogeo_pocket", "ngp"),
    ("neo_geo", "neogeo"),
    ("pc_engine", "pcengine"),
    ("supergrafx", "pcengine"),
    ("vectrex", "vectrex"),
    ("atari_2600", "atari2600"),
    ("atari_5200", "atari2600"),
    ("atari_7800", "atari2600"),
    ("colecovision", "colecovision"),
    ("intellivision", "intellivision"),
    ("odyssey2", "odyssey2"),
    ("nintendo_switch_2", "nx2"),
    ("switch2", "nx2"),
    ("nx2", "nx2"),
];

fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// **Joins libretro cores to the systems:** to one of ours by its `.info`, or as a system of its
/// own.
pub fn join(systems: &mut Vec<System>, found: Vec<Found>) {
    for found in found {
        let loadable: &'static Loadable = Box::leak(Box::new(Loadable::new(found)));
        let info = &loadable.found.info;
        // One of our own cores, built for libretro, names itself, and plays its own system.
        let ours = info.get("corename").and_then(|name| {
            let matches_emu = |player: &Player| {
                matches!(player, Player::Dynamic(entry) if entry.emulator_id == name)
            };
            systems.iter().find(|s| s.cores.iter().any(matches_emu)).map(|s| s.folder.to_owned())
        });
        let id = info.get("systemid").map_or_else(|| loadable.found.name(), str::to_owned);
        let folder = ours.or_else(|| {
            OURS.iter().find(|(theirs, _)| *theirs == id).map(|(_, ours)| (*ours).to_owned())
        });
        let folder = folder.unwrap_or_else(|| {
            id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<String>()
        });
        if folder.is_empty() {
            continue;
        }
        if let Some(system) = systems.iter_mut().find(|s| s.folder == folder) {
            system.cores.push(Player::Libretro(loadable));
            continue;
        }
        let name = info.get("systemname").or(info.display_name()).unwrap_or(&folder).to_owned();
        // "Nintendo - Game Boy" is a game's database, and its end is the system's short name.
        let label = info
            .get("database")
            .and_then(|database| database.split('|').next())
            .map(|database| database.rsplit(" - ").next().unwrap_or(database).to_owned())
            .unwrap_or_else(|| name.clone());
        log::info!(target: "app", "libretro: {} is a system of its own ({folder})", loadable.found.name());
        systems.push(System {
            folder: leak(folder),
            label: leak(label),
            name: leak(name),
            cores: vec![Player::Libretro(loadable)],
            kind: Kind::Other,
            desktop: forge_app::desktop::App { id: "emuforge", icon: None, entry: None },
        });
    }
}

/// What was chosen: a core for a system, and for a game.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choices {
    /// A system's folder name, and a core's name.
    pub systems: Vec<(String, String)>,
    /// A game's file, and a core's name.
    pub games: Vec<(PathBuf, String)>,
}

impl Choices {
    /// Reads them from a file's text: `system FOLDER CORE` and `game CORE FILE`.
    pub fn parse(text: &str) -> Self {
        let mut choices = Self::default();
        for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
            let mut words = line.splitn(3, ' ');
            match (words.next(), words.next(), words.next()) {
                (Some("system"), Some(system), Some(core)) => {
                    choices.systems.push((system.to_owned(), core.trim().to_owned()));
                }
                (Some("game"), Some(core), Some(file)) => {
                    choices.games.push((PathBuf::from(file), core.to_owned()));
                }
                _ => {}
            }
        }
        choices
    }

    /// The file's text.
    pub fn text(&self) -> String {
        let mut text = String::from(
            "# The core that plays a system's games, and a game's: the front end writes this file.\n",
        );
        for (system, core) in &self.systems {
            text += &format!("system {system} {core}\n");
        }
        for (game, core) in &self.games {
            text += &format!("game {core} {}\n", game.display());
        }
        text
    }

    /// The core chosen for a game, or for its system.
    pub fn of(&self, system: &str, game: &Path) -> Option<&str> {
        let for_game = self.games.iter().find(|(g, _)| g == game).map(|(_, c)| c.as_str());
        for_game.or_else(|| self.systems.iter().find(|(s, _)| s == system).map(|(_, c)| c.as_str()))
    }

    /// Chooses a core for a game, or none to play it as its system does.
    pub fn choose_game(&mut self, game: &Path, core: Option<&str>) {
        self.games.retain(|(g, _)| g != game);
        if let Some(core) = core {
            self.games.push((game.to_owned(), core.to_owned()));
        }
    }

    /// Chooses a core for a system, or none for its default.
    pub fn choose_system(&mut self, system: &str, core: Option<&str>) {
        self.systems.retain(|(s, _)| s != system);
        if let Some(core) = core {
            self.systems.push((system.to_owned(), core.to_owned()));
        }
    }
}

/// The data folder, and what was chosen in it.
struct Kept {
    data: PathBuf,
    choices: Choices,
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
static STARTED: OnceLock<()> = OnceLock::new();

/// **Finds the libretro cores** in the folder of cores, joins them to the systems, and reads what
/// was chosen in the data folder. It is called once, before the systems are first used.
pub fn start(data: &Path, folder: Option<&Path>) {
    if STARTED.set(()).is_err() {
        return;
    }
    let text = std::fs::read_to_string(data.join(FILE)).unwrap_or_default();
    *KEPT.lock().unwrap_or_else(PoisonError::into_inner) =
        Some(Kept { data: data.to_owned(), choices: Choices::parse(&text) });
    let found = folder.map(Found::find).unwrap_or_default();
    for core in &found {
        log::info!(target: "app", "libretro: {} in {}", core.name(), core.library.display());
    }
    if !crate::SYSTEMS.with_libretro(found) {
        log::warn!(target: "app", "libretro: the systems were known before the cores were found");
    }
}

/// What was chosen.
pub fn choices() -> Choices {
    KEPT.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(|k| k.choices.clone())
        .unwrap_or_default()
}

/// Looks up the chosen libretro core name for `system` / `game` without cloning [`Choices`].
pub fn choice_of(system: &str, game: &Path) -> Option<String> {
    let kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    kept.as_ref()?.choices.of(system, game).map(str::to_owned)
}

/// Changes what was chosen, and keeps it.
pub fn change(how: impl FnOnce(&mut Choices)) {
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(kept) = kept.as_mut() else { return };
    how(&mut kept.choices);
    let file = kept.data.join(FILE);
    if let Err(e) = forge_app::files::replace(&file, kept.choices.text().as_bytes()) {
        log::error!(target: "app", "cannot keep {}: {e}", file.display());
    }
}

/// Where a libretro core keeps its data: `libretro/<name>` in the data folder.
pub fn data_of(name: &str) -> Option<PathBuf> {
    let kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    kept.as_ref().map(|kept| kept.data.join("libretro").join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_kept_for_a_system_and_a_game() {
        let mut choices = Choices::default();
        choices.choose_system("snes", Some("snes9x"));
        choices.choose_game(Path::new("/games/a b.zip"), Some("quicknes"));
        let again = Choices::parse(&choices.text());
        assert_eq!(again, choices);
        assert_eq!(again.of("snes", Path::new("/games/x.sfc")), Some("snes9x"));
        assert_eq!(again.of("nes", Path::new("/games/a b.zip")), Some("quicknes"));
        assert_eq!(again.of("nes", Path::new("/games/c.nes")), None);
        choices.choose_game(Path::new("/games/a b.zip"), None);
        assert!(choices.games.is_empty());
    }

    #[test]
    fn a_core_joins_a_system_of_ours_or_is_one_of_its_own() {
        let folder = tempfile::tempdir().expect("a folder");
        let ext = std::env::consts::DLL_EXTENSION;
        let put = |name: &str, info: &str| {
            std::fs::write(folder.path().join(format!("{name}_libretro.{ext}")), "")
                .expect("a file");
            std::fs::write(folder.path().join(format!("{name}_libretro.info")), info)
                .expect("a file");
        };
        put(
            "onenes",
            "systemid = \"nes\"\nsupported_extensions = \"nes|fds\"\nneeds_fullpath = \"false\"\n",
        );
        put(
            "pocket",
            "systemid = \"panasonic_3do\"\nsystemname = \"3DO\"\ndatabase = \"The 3DO Company - 3DO\"\nsupported_extensions = \"cue|chd|bin\"\nfirmware_count = 1\nfirmware0_desc = \"bios\"\n",
        );
        let nes = crate::cores::by_folder("nes").expect("nes");
        let mut systems = vec![System {
            folder: "nes",
            label: "NES",
            name: "NES",
            cores: vec![],
            kind: Kind::Catalog(nes),
            desktop: forge_app::desktop::App { id: "x", icon: None, entry: None },
        }];
        join(&mut systems, Found::find(folder.path()));
        assert_eq!(systems.len(), 2);
        assert_eq!(systems[0].cores.len(), 1);
        assert_eq!(systems[0].kinds(), ["nes", "fds", "zip"]);
        assert_eq!((systems[1].folder, systems[1].label), ("panasonic_3do", "3DO"));
        assert_eq!(
            systems[1].cores[0].note().as_deref(),
            Some("names files of the console's maker")
        );
    }
}
