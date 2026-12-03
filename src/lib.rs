//! **emuforge's combined front end**: every emuforge core in one app, and a list of the games
//! it finds. Pick one with a gamepad or a tap, and it runs in its core; the menu's Quit comes
//! back to the list. Everything else is the core's own app (forge-app): its menu, settings,
//! controls, saves and states, in the same folder as its standalone app has them.
//!
//! - **Games** are in one folder per system under the app's data folder
//!   (`Android/data/org.emuforge.frontend/files/games/<system>`), as [`SYSTEMS`] says.
//! - **Each core's data** is in its own folder there, named as the core is (`nesemu`, ...).
#![deny(unsafe_code)]

pub mod games;

use games::System;

/// The systems, in the order of the list, each with its folder and its core.
pub static SYSTEMS: [System; 5] = [
    System { folder: "nes", label: "NES", core: || nesemu::CORE },
    System { folder: "snes", label: "SNES", core: || snesemu::CORE },
    System { folder: "md", label: "Mega Drive", core: || mdemu::CORE },
    System { folder: "n64", label: "N64", core: n64emu::core },
    System { folder: "xbox", label: "Xbox", core: || xbemu::CORE },
];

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

#[cfg(target_os = "android")]
mod android {
    use std::ffi::OsString;

    use forge_app::standalone::{Activity, AndroidApp, Ended};
    use forge_menu::List;

    use crate::SYSTEMS;
    use crate::games::{self, Game};

    /// Where Android starts the app.
    #[allow(unsafe_code, reason = "the activity finds the app by this name")]
    #[unsafe(no_mangle)]
    fn android_main(app: AndroidApp) {
        let Some(mut activity) = Activity::new(app, log::LevelFilter::Info) else { return };
        for line in crate::versions() {
            log::info!(target: "app", "{line}");
        }
        let home = activity.home().to_owned();
        let folder = home.join("games");
        for system in &SYSTEMS {
            let _ = std::fs::create_dir_all(folder.join(system.folder));
        }
        let (mut chosen, mut said) = (0, None::<String>);
        loop {
            let found = games::find(&folder, &SYSTEMS);
            let rows = found
                .iter()
                .map(|game| (game.name.clone(), SYSTEMS[game.system].label.to_owned()))
                .collect();
            let mut list = List::new("emuforge", rows);
            list.set_hints("A play   Back closes the app");
            list.set_note(note(&found, said.take()));
            list.select(chosen);
            let Some(row) = activity.pick(&mut list) else { break };
            chosen = row;
            let game = &found[row];
            let core = (SYSTEMS[game.system].core)();
            let data = home.join(core.emulator.name);
            let args: [OsString; 3] = [game.path.clone().into(), "--data-dir".into(), data.into()];
            log::info!(target: "app", "{}: {}", core.emulator.name, game.path.display());
            match activity.play(core, args) {
                Ended::Quit => {}
                Ended::Failed(why) => {
                    log::error!(target: "app", "{}: {why}", game.name);
                    said = Some(format!("{}: {why}", game.name));
                }
                Ended::Destroyed => break,
            }
        }
        log::info!(target: "app", "the activity ends");
    }

    /// What the list says under its rows, or in their place when there are none.
    fn note(found: &[Game], said: Option<String>) -> Vec<String> {
        if let Some(said) = said {
            return vec!["Could not play it:".into(), said];
        }
        if !found.is_empty() {
            return vec![format!("{} games", found.len())];
        }
        let mut lines = vec![
            "No games yet. Put them in".into(),
            "Android/data/org.emuforge.frontend/".into(),
            "  files/games/<system>:".into(),
        ];
        for system in &SYSTEMS {
            let kinds = games::kinds((system.core)()).join(" .");
            lines.push(format!("  {:5} {} (.{kinds})", system.folder, system.label));
        }
        lines
    }
}
