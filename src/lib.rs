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
//! - **libretro cores** ([`libretro`], on the desktop only) from the player's folder of cores
//!   are a second choice for a system of ours, or a system of their own, chosen for a system or
//!   for a game.
#![deny(unsafe_code)]

pub mod access;
pub mod anim;
pub mod browse;
#[cfg(not(target_family = "wasm"))]
pub mod camera;
pub mod cards;
pub mod chime;
pub mod controllers;
pub mod controllers_view;
pub mod core_settings;
pub mod core_settings_view;
pub mod cores;
pub mod docs_viewer;
pub mod draw;
pub mod folder_names;
pub mod front;
pub mod game_menu;
pub mod games;
pub mod groups;
pub mod home;
pub mod i18n;
pub mod icons;
pub mod identify;
pub mod inspect;
pub mod library;
#[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
pub mod libretro;
pub mod live_rooms;
pub mod meta;
pub mod meta_ui;
pub mod mobile;
pub mod places;
pub mod qr;
pub mod range_reader;
pub mod remote;
pub mod report;
#[cfg(not(target_family = "wasm"))]
mod room_again;
#[cfg(not(target_family = "wasm"))]
pub mod room_capture;
#[cfg(not(target_family = "wasm"))]
pub mod room_media;
pub mod room_menu;
pub mod room_ui;
pub mod save_picker;
pub mod saves;
pub mod saves_view;
#[cfg(not(target_family = "wasm"))]
pub mod server_client;
#[cfg(not(target_family = "wasm"))]
pub mod server_download;
#[cfg(not(target_family = "wasm"))]
pub mod server_files;
#[cfg(not(target_family = "wasm"))]
pub mod server_link;
#[cfg(not(target_family = "wasm"))]
pub mod server_saves;
#[cfg(not(target_family = "wasm"))]
pub mod server_sync;
#[cfg(not(target_family = "wasm"))]
pub mod server_tls;
pub mod settings;
pub mod setup;
pub mod setup_view;
pub mod shells;
pub mod signin;
#[cfg(not(target_arch = "wasm32"))]
pub mod stream_hud;
#[cfg(not(target_family = "wasm"))]
pub mod stream_play;
pub mod style;
pub mod subsystems;
pub mod theme;
pub mod titles;
#[cfg(not(target_family = "wasm"))]
pub mod voice;

use std::path::{Path, PathBuf};

use std::sync::OnceLock;

use games::{Player, System};
use identify::Kind;

/// **The systems,** in the order of the tabs, each with its folder, its cores and how its games
/// are known: ours, and on the desktop those that only libretro cores play
/// ([`Systems::with_libretro`]), after them. The list is made once, when it is first used.
pub static SYSTEMS: Systems = Systems(OnceLock::new());

/// The systems ([`SYSTEMS`]): a list that is made once.
pub struct Systems(OnceLock<Vec<System>>);

impl std::ops::Deref for Systems {
    type Target = [System];

    fn deref(&self) -> &[System] {
        self.0.get_or_init(linked)
    }
}

impl Systems {
    /// **Adds the libretro cores** that a folder has, before the systems are first used: each is a
    /// second choice for a system of ours ([`System::cores`]), or a system of its own. It says
    /// whether it was in time.
    #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
    pub fn with_libretro(&self, found: Vec<forge_libretro::host::Found>) -> bool {
        let mut added = false;
        self.0.get_or_init(|| {
            added = true;
            let mut systems = linked();
            libretro::join(&mut systems, found);
            systems
        });
        added
    }
}

/// The systems supported by emuforge's dynamic `forge-c` cores (zero static emulator crates).
fn linked() -> Vec<System> {
    crate::cores::CATALOG
        .iter()
        .map(|entry| System {
            folder: entry.folder,
            label: entry.label,
            name: entry.name,
            cores: vec![Player::Dynamic(entry)],
            kind: Kind::Catalog(entry),
            desktop: forge_app::desktop::App {
                id: entry.emulator_id,
                icon: crate::cores::bundled_icon(entry.emulator_id),
                entry: None,
            },
        })
        .collect()
}

/// What the desktop knows the front end by: its id, its icon and its desktop entry.
pub const DESKTOP: forge_app::desktop::App = forge_app::desktop::App {
    id: "emuforge",
    icon: Some(include_bytes!("../packaging/linux/emuforge.png")),
    entry: Some(include_str!("../packaging/linux/emuforge.desktop")),
};

/// emuforge's name, drawn (`tools/logos.sh`), for the top of the home screen.
pub const NAME_LOGO: &[u8] = include_bytes!("../assets/logo/emuforge-text.png");

/// Whether the app has a window that it can close and size: not in a browser or on Android.
pub(crate) const OWN_WINDOW: bool = !cfg!(any(target_os = "android", target_family = "wasm"));

/// A system's place in [`SYSTEMS`], by its folder's name.
pub fn system(folder: &str) -> Option<usize> {
    SYSTEMS.iter().position(|system| system.folder == folder)
}

/// The version of the front end, and of each installed dynamic core.
pub fn versions() -> Vec<String> {
    let commit = option_env!("EMUFORGE_BUILD_COMMIT").filter(|c| !c.is_empty());
    let mut all = vec![format!(
        "emuforge front end {}{}",
        env!("CARGO_PKG_VERSION"),
        commit.map(|c| format!(" ({c})")).unwrap_or_default()
    )];
    #[cfg(not(target_family = "wasm"))]
    for system in SYSTEMS.iter() {
        for player in &system.cores {
            match player {
                Player::Dynamic(entry) => {
                    if let Some(found) = cores::loaded(entry.emulator_id) {
                        let commit = found
                            .commit
                            .as_deref()
                            .filter(|c| !c.is_empty())
                            .map(|c| format!(" ({c})"))
                            .unwrap_or_default();
                        all.push(format!("{} {}{}", found.name, found.version, commit));
                    }
                }
                #[cfg(not(any(target_os = "android", target_os = "ios", target_family = "wasm")))]
                Player::Libretro(_) => {
                    all.push(format!("{} (libretro, {})", player.name(), system.folder));
                }
            }
        }
    }
    #[cfg(target_family = "wasm")]
    for core in SYSTEMS.iter().filter_map(|s| s.emulator_id()).filter_map(cores::loaded) {
        let line = format!("{} {}", core.name, core.version);
        if !all.contains(&line) {
            all.push(line);
        }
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
        let home = activity.home().to_owned();
        // Load bundled arm64-v8a forge-c cores from the APK's nativeLibraryDir.
        crate::cores::load_installed(&home);
        for line in crate::versions() {
            log::info!(target: "app", "{line}");
        }
        for system in SYSTEMS.iter() {
            let _ = std::fs::create_dir_all(home.join("games").join(system.folder));
        }
        let mut settings = Settings::read(&home);
        // On first Android launch (no saved settings yet), default to Box Art Grid for touch.
        if !home.join("settings.txt").exists() {
            settings.view = crate::home::Layout::Tiles;
        }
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
        // The folder that a file manager shows on the phone and on a computer beside it.
        let app = home.iter().rev().nth(1).unwrap_or_default().to_string_lossy();
        empty.push(format!("or put them in Android/data/{app}/files/games/,"));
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
