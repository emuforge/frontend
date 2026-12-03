//! **emuforge's front end**: every emuforge core in one app, and the player's games, each known
//! by what is in it ([`identify`], [`titles`]) and kept in a library ([`library`]). The home
//! screen ([`home`]) is the same on the desktop and on Android. A game runs in its core's own app
//! (forge-app): its menu, settings, controls, saves and states. The menu's Quit comes back.
//!
//! - **Games** are in each system's folders ([`folders`]): on Android, in the app's data folder
//!   (`Android/data/org.emuforge.frontend/files/games/<system>`).
//! - **Each core's data** is its standalone app's on the desktop, and in a folder named as the
//!   core is in the app's data folder on Android.
#![deny(unsafe_code)]

pub mod draw;
pub mod games;
pub mod groups;
pub mod home;
pub mod identify;
pub mod library;
pub mod titles;

use std::path::{Path, PathBuf};

use games::System;
use identify::Kind;

/// The systems, in the order of the tabs, each with its folder, its core and how its games are
/// known.
pub static SYSTEMS: [System; 5] = [
    System {
        folder: "nes",
        label: "NES",
        name: "NES",
        core: || nesemu::CORE,
        kind: Kind::Nes,
        desktop: nesemu::DESKTOP,
    },
    System {
        folder: "snes",
        label: "SNES",
        name: "Super NES",
        core: || snesemu::CORE,
        kind: Kind::Snes,
        desktop: snesemu::DESKTOP,
    },
    System {
        folder: "md",
        label: "Mega Drive",
        name: "Mega Drive, Mega CD and 32X",
        core: || mdemu::CORE,
        kind: Kind::MegaDrive,
        desktop: mdemu::DESKTOP,
    },
    System {
        folder: "n64",
        label: "N64",
        name: "Nintendo 64",
        core: n64emu::core,
        kind: Kind::N64,
        desktop: n64emu::DESKTOP,
    },
    System {
        folder: "xbox",
        label: "Xbox",
        name: "Xbox",
        core: || xbemu::CORE,
        kind: Kind::Xbox,
        desktop: xbemu::DESKTOP,
    },
];

/// What the desktop knows the front end by: its id, its icon and its desktop entry.
pub const DESKTOP: forge_app::desktop::App = forge_app::desktop::App {
    id: "emuforge",
    icon: Some(include_bytes!("../packaging/linux/emuforge.png")),
    entry: Some(include_str!("../packaging/linux/emuforge.desktop")),
};

/// emuforge's name, drawn (`tools/logos.sh`), for the top of the home screen.
pub const NAME_LOGO: &[u8] = include_bytes!("../assets/logo/emuforge-text.png");

/// A system's place in [`SYSTEMS`], by its folder's name.
pub fn system(folder: &str) -> Option<usize> {
    SYSTEMS.iter().position(|system| system.folder == folder)
}

/// The version of the front end, and of each core in it.
pub fn versions() -> Vec<String> {
    let mut all = vec![format!("emuforge front end {}", env!("CARGO_PKG_VERSION"))];
    for system in &SYSTEMS {
        let emulator = (system.core)().emulator;
        let commit = emulator.commit.filter(|c| !c.is_empty()).map(|c| format!(" ({c})"));
        all.push(format!("{} {}{}", emulator.name, emulator.version, commit.unwrap_or_default()));
    }
    all
}

/// **The folders of games**, in `folders.txt` in the data folder: a line for each, with the
/// system's folder name, a tab or a space, and the folder (`md /games/Mega Drive`). Every system
/// also has `games/<system>` in the data folder.
pub fn folders(data: &Path) -> Vec<(usize, PathBuf)> {
    let mut all: Vec<(usize, PathBuf)> =
        (0..SYSTEMS.len()).map(|at| (at, data.join("games").join(SYSTEMS[at].folder))).collect();
    let text = std::fs::read_to_string(data.join("folders.txt")).unwrap_or_default();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let Some((name, folder)) = line.split_once(['\t', ' ']) else { continue };
        if let Some(at) = system(name) {
            all.push((at, PathBuf::from(folder.trim())));
        }
    }
    all.dedup();
    all
}

/// Adds a folder of a system's games to `folders.txt`, unless it is there.
///
/// # Errors
/// The file cannot be written.
pub fn add_folder(data: &Path, system: usize, folder: &Path) -> std::io::Result<()> {
    if folders(data).iter().any(|(s, f)| *s == system && f == folder) {
        return Ok(());
    }
    std::fs::create_dir_all(data)?;
    let file = data.join("folders.txt");
    let mut text = std::fs::read_to_string(&file).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("{} {}\n", SYSTEMS[system].folder, folder.display()));
    std::fs::write(file, text)
}

#[cfg(target_os = "android")]
mod android {
    use std::ffi::OsString;

    use forge_app::standalone::{Activity, AndroidApp, Ended};

    use crate::SYSTEMS;
    use crate::home::{Home, Launch};
    use crate::library::Library;

    /// Where Android starts the app.
    #[allow(unsafe_code, reason = "the activity finds the app by this name")]
    #[unsafe(no_mangle)]
    fn android_main(app: AndroidApp) {
        let Some(mut activity) = Activity::new(app, log::LevelFilter::Info) else { return };
        for line in crate::versions() {
            log::info!(target: "app", "{line}");
        }
        let home = activity.home().to_owned();
        for system in &SYSTEMS {
            let _ = std::fs::create_dir_all(home.join("games").join(system.folder));
        }
        let library = match Library::open(&home.join("library.sqlite"), &crate::folders(&home)) {
            Ok(library) => library,
            Err(e) => {
                log::error!(target: "app", "the library: {e}");
                return activity.finish();
            }
        };
        let mut empty = vec!["Put them in Android/data/org.emuforge.frontend/files/games/,".into()];
        empty.push(format!(
            "in a folder for each system: {}",
            SYSTEMS.iter().map(|s| s.folder).collect::<Vec<_>>().join(", ")
        ));
        let mut view = Home::new(library, empty, true, Launch::Leave);
        loop {
            if !activity.show(&mut view) {
                break;
            }
            let Some(play) = view.play.take() else {
                // Back on the home screen closes the app.
                activity.finish();
                break;
            };
            let core = (SYSTEMS[play.system].core)();
            let data = home.join(core.emulator.name);
            let args: [OsString; 3] = [play.path.clone().into(), "--data-dir".into(), data.into()];
            log::info!(target: "app", "{}: {}", core.emulator.name, play.path.display());
            match activity.play(core, args) {
                Ended::Quit => view.back_from(&play, None),
                Ended::Failed(why) => {
                    log::error!(target: "app", "{}: {why}", play.name);
                    view.back_from(&play, Some(why));
                }
                Ended::Destroyed => break,
            }
        }
        log::info!(target: "app", "the activity ends");
    }
}
