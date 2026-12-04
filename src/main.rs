//! **emuforge**, the front end on the desktop: the home screen in a window, and each game in its
//! core, in the same window. `--play` runs one game alone, as the core's own program does.

use std::process::ExitCode;

#[cfg(not(target_os = "android"))]
const USAGE: &str = "\
usage: emuforge [--folder SYSTEM=FOLDER]... [--fullscreen] [--data-dir FOLDER] [--control]
       emuforge --play SYSTEM GAME [the core's options]...

The home screen: every game in the folders of each system, and each one runs in its core.

  --folder SYSTEM=FOLDER  adds a folder of a system's games, which is kept (settings.txt)
  --fullscreen            starts in fullscreen (F11 or Alt+Enter change it, and it is kept)
  --data-dir FOLDER       where the library and settings.txt are kept
  --control               lets programs control each game through a Unix socket, as the
                          core's own --control does (in $XDG_RUNTIME_DIR/emuforge)
  --play SYSTEM GAME      plays a game in a system's core, as its own program does
  --install-desktop       adds emuforge to the desktop's menu, with its icon, for its window to
                          show it (in ~/.local/share)
  --version               says the version of the front end and of each core

Systems: nes, snes, md (Mega Drive, Mega CD and 32X), n64, xbox.
On the home screen: arrows or W A S D move, Enter plays, C chooses a version, Ctrl+F or / searches,
Tab changes the view, 1 and 2 go through the systems, Page Up and Page Down go a page, Space opens
the settings (the folders of games, the view, the usual version's region, fullscreen and online
lookups). A gamepad works as well, by position: A plays, X chooses a version, Y searches, Select
changes the view, Start opens the settings.
";

#[cfg(target_os = "android")]
fn main() -> ExitCode {
    // On Android, the activity starts the app (lib.rs).
    ExitCode::SUCCESS
}

#[cfg(not(target_os = "android"))]
fn main() -> ExitCode {
    use std::path::PathBuf;

    use frontend::front::Front;
    use frontend::home::Home;
    use frontend::library::Library;
    use frontend::settings::{Place, Settings};
    use frontend::{SYSTEMS, places, system};

    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--play") {
        // A game's window is the emulator's own, with its icon.
        let Some(at) = args.get(1).and_then(|s| system(&s.to_string_lossy())) else {
            eprintln!("emuforge: --play needs a system: nes, snes, md, n64 or xbox");
            return ExitCode::from(2);
        };
        forge_app::desktop::set(SYSTEMS[at].desktop);
        return forge_app::standalone::main_core((SYSTEMS[at].core)(), args[2..].to_vec());
    }
    forge_app::desktop::set(frontend::DESKTOP);
    let mut fullscreen = false;
    let mut control = false;
    let mut data = forge_app::files::default_data_dir("emuforge");
    let mut added = Vec::new();
    let mut args = args.into_iter().map(|a| a.to_string_lossy().into_owned());
    while let Some(arg) = args.next() {
        let (name, value) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => {
                (name.to_owned(), Some(value.to_owned()))
            }
            _ => (arg.clone(), None),
        };
        let mut value = || value.clone().or_else(|| args.next());
        match name.as_str() {
            "--help" | "-h" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--version" => {
                for line in frontend::versions() {
                    println!("{line}");
                }
                return ExitCode::SUCCESS;
            }
            "--fullscreen" => fullscreen = true,
            "--control" => control = true,
            "--install-desktop" => {
                return match forge_app::desktop::install() {
                    Ok(written) => {
                        for path in written {
                            println!("{}", path.display());
                        }
                        ExitCode::SUCCESS
                    }
                    Err(e) => {
                        eprintln!("emuforge: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--data-dir" => data = value().map(PathBuf::from),
            "--folder" => {
                let Some((name, folder)) = value()
                    .and_then(|v| v.split_once('=').map(|(n, f)| (n.to_owned(), PathBuf::from(f))))
                else {
                    eprintln!("emuforge: --folder needs SYSTEM=FOLDER\n\n{USAGE}");
                    return ExitCode::from(2);
                };
                let Some(at) = system(&name) else {
                    eprintln!("emuforge: {name} is not a system\n\n{USAGE}");
                    return ExitCode::from(2);
                };
                added.push((at, folder));
            }
            _ => {
                eprintln!("emuforge: {arg}: not an option\n\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    forge_app::logger::init(log::LevelFilter::Info);
    let Some(data) = data else {
        eprintln!("emuforge: there is no data folder: give one with --data-dir");
        return ExitCode::FAILURE;
    };
    let mut settings = Settings::read(&data);
    let mut new = false;
    for (at, folder) in added {
        let folder = std::fs::canonicalize(&folder).unwrap_or(folder);
        new |= settings.add_folder(SYSTEMS[at].folder, Place::Path(folder));
    }
    if new && let Err(e) = settings.write(&data) {
        eprintln!("emuforge: cannot keep the folder: {e}");
    }
    let folders = places::folders(&settings, &data);
    let library = match Library::open(&data.join("library.sqlite"), &folders) {
        Ok(library) => library,
        Err(e) => {
            eprintln!("emuforge: the library: {e}");
            return ExitCode::FAILURE;
        }
    };
    let empty = vec![
        "Add a folder of games in the settings: Start, Space or the settings button,".to_owned(),
        "or start emuforge with one: emuforge --folder nes=FOLDER   (nes, snes, md, n64, xbox)"
            .to_owned(),
        format!("or put them in {}", data.join("games").join("<system>").display()),
    ];
    let mut home = Home::new(library, empty, false, None);
    // What providers know of the games: a game is listed and played without it.
    match frontend::meta::Meta::open(&data, &data.join("library.sqlite"), settings.online) {
        Ok(meta) => home = home.with_meta(meta),
        Err(e) => eprintln!("emuforge: what is known of the games: {e}"),
    }
    home.control = control;
    let fullscreen = fullscreen || settings.fullscreen;
    let mut front = Front::new(home, settings, data, false);
    match forge_app::shell::run("emuforge", fullscreen, &mut front) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("emuforge: {e}");
            ExitCode::FAILURE
        }
    }
}
