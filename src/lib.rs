//! **emuforge's front end**: every emuforge core in one app, and the player's games, each known
//! by what is in it ([`identify`], [`titles`]) and kept in a library ([`library`]). The home
//! screen ([`home`]) is the same on the desktop and on Android. A game runs in its core's own app
//! (forge-app), with its saves, states, settings and controls, and the front end's own menu over
//! it ([`game_menu`]), made from what the core's session gives. The menu's Quit comes back.
//!
//! - **Games** are in each system's folders ([`places::folders`]): the app's own folder of each
//!   system (`games/<system>` in its data folder), and those that the player added in the
//!   settings ([`setup`], kept in [`settings`]). On Android, a folder is added with the system's
//!   folder picker, and read through its grant.
//! - **The settings screen** ([`setup`], drawn by [`setup_view`]) opens over the home screen
//!   ([`front`]), and every screen is drawn with a [`theme`].
//! - **Each core's data** is its standalone app's on the desktop, and in a folder named as the
//!   core is in the app's data folder on Android.
#![deny(unsafe_code)]

pub mod browse;
pub mod cards;
pub mod draw;
pub mod front;
pub mod game_menu;
pub mod games;
pub mod groups;
pub mod home;
pub mod identify;
pub mod library;
pub mod meta;
pub mod places;
pub mod settings;
pub mod setup;
pub mod setup_view;
pub mod theme;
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

/// **The folders of games** of the data folder's settings ([`settings::Settings`]), by the
/// systems' places in [`SYSTEMS`]: each system's own folder (`games/<system>`), then those that
/// were added.
pub fn folders(data: &Path) -> Vec<(usize, PathBuf)> {
    places::folders(&settings::Settings::read(data), data)
}

/// Adds a folder of a system's games to the data folder's settings, unless it is there.
///
/// # Errors
/// The settings cannot be written.
pub fn add_folder(data: &Path, system: usize, folder: &Path) -> std::io::Result<()> {
    let mut settings = settings::Settings::read(data);
    if settings.add_folder(SYSTEMS[system].folder, settings::Place::Path(folder.to_owned())) {
        settings.write(data)?;
    }
    Ok(())
}

#[cfg(target_os = "android")]
mod android {
    use forge_app::standalone::{Activity, AndroidApp};

    use crate::SYSTEMS;
    use crate::front::Front;
    use crate::home::Home;
    use crate::library::Library;
    use crate::settings::Settings;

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
        let settings = Settings::read(&home);
        let folders = crate::places::folders(&settings, &home);
        let library = match Library::open(&home.join("library.sqlite"), &folders) {
            Ok(library) => library,
            Err(e) => {
                log::error!(target: "app", "the library: {e}");
                return activity.finish();
            }
        };
        let mut empty =
            vec!["Add a folder of games in the settings (Start, or Settings above),".into()];
        empty.push("or put them in Android/data/org.emuforge.frontend/files/games/,".into());
        empty.push(format!(
            "in a folder for each system: {}",
            SYSTEMS.iter().map(|s| s.folder).collect::<Vec<_>>().join(", ")
        ));
        let mut view = Home::new(library, empty, true, Some(home.clone()));
        match crate::meta::Meta::open(&home, &home.join("library.sqlite"), settings.online) {
            Ok(meta) => view = view.with_meta(meta),
            Err(e) => log::error!(target: "app", "what is known of the games: {e}"),
        }
        let mut view = Front::new(view, settings, home, true);
        // Back on the home screen closes the app; a game is played in the same window.
        if activity.show(&mut view) {
            activity.finish();
        }
        log::info!(target: "app", "the activity ends");
    }
}
