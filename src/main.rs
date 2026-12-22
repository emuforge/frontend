//! **emuforge**, the front end on the desktop: the home screen in a window, and each game in its
//! core, in the same window. `--play` runs one game alone, as the core's own program does.

use std::process::ExitCode;

#[cfg(not(target_os = "android"))]
const USAGE: &str = "\
usage: emuforge [--roms FOLDER]... [--folder SYSTEM=FOLDER]... [--libretro FOLDER] [--fullscreen] [--mobile] [--mouse-touch] [--size WxH] [--cpu] [--data-dir FOLDER] [--control] [--agent]
       emuforge --play SYSTEM GAME [the core's options]...

The home screen: every game in your ROM folders, auto-discovered by console folder name.

  --roms FOLDER           adds a root ROM folder (auto-discovers ES-DE & No-Intro subfolders)
  --folder SYSTEM=FOLDER  adds an explicit per-system folder override (kept in settings.txt)
  --libretro FOLDER       a folder of libretro cores (*_libretro.so, each with its .info), which
                          is kept: each core plays its system's games too, or is a system of its
                          own. X on a game chooses its core. Nothing is downloaded
  --fullscreen            starts in fullscreen (F11 or Alt+Enter change it, and it is kept)
  --mobile                starts in mobile layout for this run without changing saved settings
  --mouse-touch           translates left mouse presses and drags into single-finger touch events
                          (tap, scroll with kinetic fling, touch-editor drag, and in-game touch
                          controls) for testing mobile/touch UX on desktop
  --size WxH              sets the initial desktop window size in logical pixels (e.g. 412x915)
  --cpu, --software       forces pure-CPU software rendering without OpenGL/GPU UI acceleration
                          (useful for headless/VM testing and benchmarking the CPU path)
  --data-dir FOLDER       where the library and settings.txt are kept
  --control               lets programs control each game through a Unix socket, as the
                          core's own --control does (in $XDG_RUNTIME_DIR/emuforge)
  --agent                 headless NDJSON UI inspection and automation protocol on stdin/stdout
                          (semantic element tree, ASCII real-estate layout, all 4 input methods,
                          real game launch, and PNG capture)
  --test-media            a made picture and tone in place of this device's camera and
                          microphone in a co-op room, for testing
  --play SYSTEM GAME      plays a game in a system's core, as its own program does
  --install-desktop       adds emuforge to the desktop's menu, with its icon, for its window to
                          show it (in ~/.local/share)
  --version               says the version of the front end and of each core

Systems: nes, snes, md, n64, xbox, psx, gb, gba, nds, sms, sg1000, lynx, wonderswan, ngp, neogeo,
         pcengine, vectrex, atari2600, colecovision, intellivision, odyssey2, and libretro cores.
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
        if let Some(data) = forge_app::files::default_data_dir("emuforge") {
            frontend::cores::load_installed(&data);
            #[cfg(not(target_os = "ios"))]
            frontend::libretro::start(&data, Settings::read(&data).libretro.as_deref());
        }
        let Some(at) = args.get(1).and_then(|s| system(&s.to_string_lossy())) else {
            eprintln!(
                "emuforge: --play needs a system: nes, snes, md, n64, xbox or a libretro core's"
            );
            return ExitCode::from(2);
        };
        let game = args.get(2).map(PathBuf::from).unwrap_or_default();
        let player = frontend::games::player_for(at, &game);
        let core = match player.core() {
            Ok(core) => core,
            Err(e) => {
                eprintln!("emuforge: {e}");
                return ExitCode::FAILURE;
            }
        };
        // A game's window is the emulator's own, with its icon.
        forge_app::desktop::set(SYSTEMS[at].desktop);
        let mut rest = args[2..].to_vec();
        let given = rest.iter().any(|a| a.to_string_lossy().starts_with("--data-dir"));
        if let (Some(data), false) = (player.data_dir(), given) {
            rest.extend(["--data-dir".into(), data.into()]);
        }
        return forge_app::standalone::main_core(core, rest);
    }
    forge_app::desktop::set(frontend::DESKTOP);
    let mut fullscreen = false;
    let mut force_mobile = false;
    let mut mouse_touch = false;
    let mut window_size: Option<(u32, u32)> = None;
    let mut control = false;
    let mut agent_mode = false;
    let mut data = forge_app::files::default_data_dir("emuforge");
    let mut rom_roots = Vec::new();
    let mut added = Vec::new();
    let mut libretro = None;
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
                if let Some(ref d) = data {
                    frontend::cores::load_installed(d);
                }
                for line in frontend::versions() {
                    println!("{line}");
                }
                return ExitCode::SUCCESS;
            }
            "--fullscreen" => fullscreen = true,
            "--mobile" => force_mobile = true,
            "--mouse-touch" => mouse_touch = true,
            "--size" => {
                let Some(parsed) = value().and_then(|v| parse_window_size(&v)) else {
                    eprintln!("emuforge: --size needs WxH (e.g. 412x915)\n\n{USAGE}");
                    return ExitCode::from(2);
                };
                window_size = Some(parsed);
            }
            "--cpu" | "--software" => forge_app::ui_gpu::set_software_only(true),
            "--control" => control = true,
            "--agent" => agent_mode = true,
            "--test-media" => frontend::room_capture::use_generated(),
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
            "--roms" => {
                let Some(folder) = value() else {
                    eprintln!("emuforge: --roms needs a FOLDER\n\n{USAGE}");
                    return ExitCode::from(2);
                };
                rom_roots.push(PathBuf::from(folder));
            }
            "--folder" => {
                let Some((name, folder)) = value()
                    .and_then(|v| v.split_once('=').map(|(n, f)| (n.to_owned(), PathBuf::from(f))))
                else {
                    eprintln!("emuforge: --folder needs SYSTEM=FOLDER\n\n{USAGE}");
                    return ExitCode::from(2);
                };
                added.push((name, folder));
            }
            "--libretro" => {
                let Some(folder) = value() else {
                    eprintln!("emuforge: --libretro needs a FOLDER\n\n{USAGE}");
                    return ExitCode::from(2);
                };
                libretro = Some(PathBuf::from(folder));
            }
            _ => {
                eprintln!("emuforge: {arg}: not an option\n\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    #[cfg(not(target_os = "ios"))]
    forge_app::logger::init(log::LevelFilter::Info);
    let Some(data) = data else {
        eprintln!("emuforge: there is no data folder: give one with --data-dir");
        return ExitCode::FAILURE;
    };
    #[cfg(target_os = "ios")]
    {
        let _ = std::fs::create_dir_all(&data);
        if let Ok(log) = std::fs::File::create(data.join("log.txt")) {
            forge_app::logger::init_file(log::LevelFilter::Info, log);
        } else {
            forge_app::logger::init(log::LevelFilter::Info);
        }
    }
    let mut settings = Settings::read(&data);
    #[cfg(target_os = "ios")]
    {
        for system in SYSTEMS.iter() {
            let _ = std::fs::create_dir_all(data.join("games").join(system.folder));
        }
        if !data.join("settings.txt").exists() {
            settings.view = frontend::home::Layout::Tiles;
        }
    }
    let mut new = false;
    if let Some(folder) = libretro {
        let folder = std::fs::canonicalize(&folder).unwrap_or(folder);
        new |= settings.libretro.as_ref() != Some(&folder);
        settings.libretro = Some(folder);
    }
    // Load already-installed dynamic forge-c cores before scanning or adding libretro cores.
    frontend::cores::load_installed(&data);
    // The systems are known once the libretro cores are: a folder can be for one of theirs.
    #[cfg(not(target_os = "ios"))]
    frontend::libretro::start(&data, settings.libretro.as_deref());
    for folder in rom_roots {
        let folder = std::fs::canonicalize(&folder).unwrap_or(folder);
        new |= settings.add_rom_root(Place::Path(folder));
    }
    for (name, folder) in added {
        let Some(at) = system(&name) else {
            eprintln!("emuforge: {name} is not a system\n\n{USAGE}");
            return ExitCode::from(2);
        };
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
    #[cfg(target_os = "ios")]
    let empty = vec![
        "Tap Add ROM Folder below to choose a folder in Files,".to_owned(),
        "or copy games into On My iPad / emuforge / games/<system>/ in the Files app.".to_owned(),
        format!("Folders: {}", SYSTEMS.iter().map(|s| s.folder).collect::<Vec<_>>().join(", ")),
    ];
    #[cfg(not(target_os = "ios"))]
    let empty = vec![
        "Click Add ROM Folder below to point emuforge at your ROMs directory.".to_owned(),
        "Console subfolders (nes, snes, megadrive, n64, mastersystem, sg-1000, xbox, or No-Intro names) are discovered automatically.".to_owned(),
        format!("Or place games directly in {}", data.join("games").join("<system>").display()),
    ];
    let mobile = cfg!(target_os = "ios");
    let mut home = Home::new(library, empty, mobile, mobile.then(|| data.clone()));
    // What providers know of the games: a game is listed and played without it.
    match frontend::meta::Meta::open(&data, &data.join("library.sqlite"), settings.online) {
        Ok(meta) => home = home.with_meta(meta),
        Err(e) => eprintln!("emuforge: what is known of the games: {e}"),
    }
    home.control = control;
    let fullscreen = mobile || fullscreen || settings.fullscreen;
    if mouse_touch {
        forge_app::shell::set_mouse_as_touch(true);
    }
    if window_size.is_some() {
        forge_app::shell::set_initial_window_size(window_size);
    }
    let mut front = Front::new(home, settings, data, mobile);
    if force_mobile {
        front.home.mobile_mode = true;
    }
    if agent_mode {
        let mut host = forge_app::agent::AgentHost::new(&mut front);
        return match host.run_stdio() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("emuforge: agent I/O error: {e}");
                ExitCode::FAILURE
            }
        };
    }
    match forge_app::shell::run("emuforge", fullscreen, &mut front) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("emuforge: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "android"))]
fn parse_window_size(raw: &str) -> Option<(u32, u32)> {
    let (w, h) = raw.split_once(['x', 'X'])?;
    let w: u32 = w.trim().parse().ok()?;
    let h: u32 = h.trim().parse().ok()?;
    if w >= 240 && h >= 240 { Some((w, h)) } else { None }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::parse_window_size;

    #[test]
    fn parse_window_size_handles_valid_and_invalid_inputs() {
        assert_eq!(parse_window_size("412x915"), Some((412, 915)));
        assert_eq!(parse_window_size("1280X720"), Some((1280, 720)));
        assert_eq!(parse_window_size("100x100"), None);
        assert_eq!(parse_window_size("bad"), None);
    }
}
