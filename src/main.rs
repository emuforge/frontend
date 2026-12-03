//! **emuforge**, the front end on the desktop: the home screen in a window, and each game in its
//! core, which this same program runs when it is started again with `--play`.

use std::process::ExitCode;

#[cfg(not(target_os = "android"))]
const USAGE: &str = "\
usage: emuforge [--folder SYSTEM=FOLDER]... [--fullscreen] [--data-dir FOLDER]
       emuforge --play SYSTEM GAME [the core's options]...

The home screen: every game in the folders of each system, and each one runs in its core.

  --folder SYSTEM=FOLDER  adds a folder of a system's games, which is kept (folders.txt)
  --fullscreen            starts in fullscreen (F11 or Alt+Enter change it)
  --data-dir FOLDER       where the library and folders.txt are kept
  --play SYSTEM GAME      plays a game in a system's core, as its own program does
  --install-desktop       adds emuforge to the desktop's menu, with its icon, for its window to
                          show it (in ~/.local/share)
  --version               says the version of the front end and of each core

Systems: nes, snes, md (Mega Drive, Mega CD and 32X), n64, xbox.
On the home screen: arrows or W A S D move, Enter plays, C chooses a version, Ctrl+F or / searches,
Tab changes the view, 1 and 2 go through the systems, Page Up and Page Down go a page. A gamepad
works as well, by position: A plays, X chooses a version, Y searches, Select changes the view.
";

#[cfg(target_os = "android")]
fn main() -> ExitCode {
    // On Android, the activity starts the app (lib.rs).
    ExitCode::SUCCESS
}

#[cfg(not(target_os = "android"))]
fn main() -> ExitCode {
    use std::path::PathBuf;

    use frontend::home::{Home, Launch};
    use frontend::library::Library;
    use frontend::{SYSTEMS, system};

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
    for (at, folder) in added {
        let folder = std::fs::canonicalize(&folder).unwrap_or(folder);
        if let Err(e) = frontend::add_folder(&data, at, &folder) {
            eprintln!("emuforge: cannot keep the folder: {e}");
        }
    }
    let library = match Library::open(&data.join("library.sqlite"), &frontend::folders(&data)) {
        Ok(library) => library,
        Err(e) => {
            eprintln!("emuforge: the library: {e}");
            return ExitCode::FAILURE;
        }
    };
    let program = match std::env::current_exe() {
        Ok(program) => program,
        Err(e) => {
            eprintln!("emuforge: cannot find this program: {e}");
            return ExitCode::FAILURE;
        }
    };
    let empty = vec![
        "Start emuforge with a folder of a system's games:".to_owned(),
        "emuforge --folder nes=FOLDER   (nes, snes, md, n64, xbox)".to_owned(),
        format!("or put them in {}", data.join("games").join("<system>").display()),
    ];
    let mut home = Home::new(library, empty, false, Launch::Spawn(program));
    match forge_app::shell::run("emuforge", fullscreen, &mut home) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("emuforge: {e}");
            ExitCode::FAILURE
        }
    }
}
