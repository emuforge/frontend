//! **The front end's screen**: the home screen ([`Home`]), and the categorized settings over it
//! ([`crate::setup`]) when the player opens them. Changes apply immediately and persist to
//! [`Settings`] (and `credentials.toml` for IGDB auth).

use std::path::PathBuf;
use std::time::Instant;

use forge_app::shell::{
    Button, Ended, Flow, Game, GameMenu, InputSource, PadSnapshot, PickedFolder, Point, View,
    WindowCommand,
};
use forge_app::standalone::Waker;

use crate::controllers::ControlUiMode;
use crate::draw::{Canvas, Text};
use crate::home::Home;
use crate::meta::{Meta, creds::Credentials};
use crate::settings::{Place, Settings};
use crate::setup::{Category, Effect, Facts, Part, Setup};
use crate::setup_view::{Hit, SetupView};
use crate::{SYSTEMS, places};

/// The home screen, and the settings.
pub struct Front {
    /// The home screen.
    pub home: Home,
    /// The settings, as they are kept.
    pub settings: Settings,
    data: PathBuf,
    android: bool,
    setup: Option<Setup>,
    view: SetupView,
    text: Text,
    changed: bool,
    fullscreen: Option<bool>,
    pick: Option<usize>,
    picking: Option<usize>,
    last_input: InputSource,
    updater: crate::cores::CoreUpdater,
    last_loaded_cores: usize,
    restart_required: Vec<String>,
    wants_quit_for_restart: bool,
    window_cmd: Option<WindowCommand>,
}

impl Front {
    /// Creates the combined view with persisted settings applied to the home screen.
    pub fn new(mut home: Home, settings: Settings, data: PathBuf, android: bool) -> Self {
        home.set_layout(settings.view);
        home.set_scheme(settings.scheme);
        home.set_provider(settings.provider);
        home.set_regions(settings.regions.clone());
        home.is_fullscreen = settings.fullscreen;
        home.ports = settings.port_tunings();
        home.frontend_data = data.clone();
        home.pending_reports = crate::report::load_pending(&data).len();
        let updater = crate::cores::CoreUpdater::new(data.clone());
        home.core_phase = updater.snapshot().phase;
        let last_loaded_cores = crate::cores::all_loaded().len();
        Self {
            home,
            settings,
            data,
            android,
            setup: None,
            view: SetupView::default(),
            text: Text::new(),
            changed: true,
            fullscreen: None,
            pick: None,
            picking: None,
            last_input: InputSource::MouseKeyboard,
            updater,
            last_loaded_cores,
            restart_required: Vec::new(),
            wants_quit_for_restart: false,
            window_cmd: None,
        }
    }

    fn note_restart_required(&mut self, setting: impl Into<String>) {
        let name = setting.into();
        if !self.restart_required.contains(&name) {
            self.restart_required.push(name);
        }
    }

    fn needed_emulators(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .home
            .library
            .games
            .iter()
            .filter_map(|g| SYSTEMS.get(g.system).and_then(|s| s.emulator_id()))
            .map(str::to_owned)
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn trigger_core_sync(&self) {
        if !self.android {
            self.updater.sync_async(self.needed_emulators(), self.settings.core_channels.clone());
        }
    }

    fn facts(&self) -> Facts {
        let folders = places::folders(&self.settings, &self.data);
        let games = &self.home.library.games;
        let counts = folders
            .iter()
            .map(|(system, root)| {
                let count =
                    games.iter().filter(|g| g.system == *system && g.path.starts_with(root));
                (root.clone(), count.count())
            })
            .collect();
        let mut owned_systems: Vec<usize> = games.iter().map(|g| g.system).collect();
        owned_systems.sort_unstable();
        owned_systems.dedup();
        let regvault_today = self.home.meta.as_ref().map_or(0, Meta::regvault_today);
        let regvault_limit = self.home.meta.as_ref().map_or(1000, Meta::regvault_limit);
        let core_snapshot = self.updater.snapshot();
        let pending_reports = crate::report::load_pending(&self.data);
        Facts {
            data: self.data.clone(),
            android: self.android,
            is_fullscreen: self.home.is_fullscreen,
            is_maximized: self.home.is_maximized,
            counts,
            owned_systems,
            regvault_today,
            regvault_limit,
            core_snapshot,
            pending_reports,
            restart_required: self.restart_required.clone(),
        }
    }

    fn open_settings(&mut self, category: Option<Category>) {
        self.home.wants_settings = false;
        self.home.wants_meta_settings = false;
        self.home.wants_add_rom_folder = false;
        let mode = match self.last_input {
            InputSource::Gamepad => ControlUiMode::Gamepad,
            InputSource::MouseKeyboard => ControlUiMode::Gui,
        };
        let mut setup = Setup::with_mode(self.facts(), mode);
        if let Some(cat) = category {
            setup.set_category(cat, &self.settings);
        }
        self.setup = Some(setup);
        self.view = SetupView::default();
        self.changed = true;
    }

    fn open_add_rom_root(&mut self) {
        self.open_settings(Some(Category::Library));
        if let Some(setup) = &mut self.setup {
            setup.open_browse_root();
        }
    }

    fn keep(&mut self) {
        if let Err(e) = self.settings.write(&self.data) {
            let why = format!("The settings cannot be kept: {e}");
            log::error!(target: "app", "{why}");
            if let Some(setup) = &mut self.setup {
                setup.said = Some(why);
            }
        }
    }

    fn apply(&mut self, effect: Effect) {
        self.changed = true;
        match effect {
            Effect::None => return,
            Effect::Close => {
                self.setup = None;
                return;
            }
            Effect::PickFolder(system) => {
                self.pick = Some(system);
                return;
            }
            Effect::Folders => {
                let folders = places::folders(&self.settings, &self.data);
                self.home.rescan(&folders);
                self.trigger_core_sync();
                let facts = self.facts();
                if let Some(setup) = &mut self.setup {
                    setup.facts = facts;
                }
            }
            Effect::View => self.home.set_layout(self.settings.view),
            Effect::Scheme => self.home.set_scheme(self.settings.scheme),
            Effect::Regions => self.home.set_regions(self.settings.regions.clone()),
            Effect::Fullscreen => {
                self.home.is_fullscreen = self.settings.fullscreen;
                self.fullscreen = Some(self.settings.fullscreen);
            }
            Effect::Online => self.home.set_online(self.settings.online),
            Effect::Provider => self.home.set_provider(self.settings.provider),
            Effect::Ports => {
                self.home.ports = self.settings.port_tunings();
            }
            Effect::SwitchCoreChannel(emu_id) => {
                let next = self.settings.channel_for(&emu_id).toggle();
                self.settings.core_channels.insert(emu_id.clone(), next);
                self.updater.switch_channel_async(emu_id.clone(), next);
                self.note_restart_required(format!("{emu_id} channel ({})", next.label()));
                let facts = self.facts();
                if let Some(setup) = &mut self.setup {
                    setup.facts = facts;
                    setup.said = Some(format!(
                        "Switching {emu_id} to {} channel (restart recommended)...",
                        next.label()
                    ));
                }
            }
            Effect::RestoreGeneralDefaults => {
                self.home.set_layout(self.settings.view);
                self.home.set_scheme(self.settings.scheme);
                self.home.set_regions(self.settings.regions.clone());
                self.home.set_online(self.settings.online);
                self.home.set_provider(self.settings.provider);
                self.home.is_fullscreen = self.settings.fullscreen;
                self.fullscreen = Some(self.settings.fullscreen);
                self.trigger_core_sync();
            }
            Effect::RestoreGamepadDefaults => {
                self.home.ports = self.settings.port_tunings();
            }
            Effect::RestartApp => {
                self.keep();
                #[cfg(not(target_os = "android"))]
                if let Ok(exe) = std::env::current_exe() {
                    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
                    if let Err(e) = std::process::Command::new(exe).args(args).spawn() {
                        if let Some(setup) = &mut self.setup {
                            setup.said = Some(format!("Could not relaunch automatically: {e}"));
                        }
                        return;
                    }
                }
                self.wants_quit_for_restart = true;
                return;
            }
            Effect::CheckCoreUpdates => {
                self.trigger_core_sync();
                if let Some(setup) = &mut self.setup {
                    setup.said = Some("Checking emuforge.org for core updates...".into());
                }
                return;
            }
            Effect::FilePendingReport(idx) => {
                let pending = crate::report::load_pending(&self.data);
                if let Some(rep) = pending.get(idx).cloned() {
                    let _ = crate::report::remove_pending(&self.data, idx);
                    let url = crate::report::github_issue_url(&rep);
                    let msg = match crate::report::open_browser(&url) {
                        Ok(()) => match rep.kind {
                            crate::report::ReportKind::Compatibility => {
                                format!("Opened compatibility report for {}", rep.game_title)
                            }
                            crate::report::ReportKind::Bug => {
                                format!("Opened bug report for {}", rep.game_title)
                            }
                        },
                        Err(e) => format!("Could not open browser: {e}"),
                    };
                    self.home.pending_reports = crate::report::load_pending(&self.data).len();
                    let facts = self.facts();
                    if let Some(setup) = &mut self.setup {
                        setup.facts = facts;
                        setup.said = Some(msg);
                    }
                }
                return;
            }
            Effect::OpenUrl(url) => {
                let msg = match crate::report::open_browser(&url) {
                    Ok(()) => format!("Opened {url}"),
                    Err(e) => format!("Visit {url} ({e})"),
                };
                if let Some(setup) = &mut self.setup {
                    setup.said = Some(msg);
                }
                return;
            }
            Effect::SaveCredentials => {
                if let Some(setup) = &self.setup {
                    let mut creds = Credentials::read(&self.data);
                    creds.igdb_client_id = setup.igdb_client_id.trim().to_owned();
                    creds.igdb_client_secret = setup.igdb_client_secret.trim().to_owned();
                    let _ = creds.write(&self.data);
                    if let Some(meta) = &self.home.meta {
                        meta.reload_credentials();
                    }
                }
                return;
            }
            Effect::TestIgdb { client_id, client_secret } => {
                if let Some(meta) = &mut self.home.meta {
                    meta.test_igdb(client_id, client_secret);
                } else if let Some(setup) = &mut self.setup {
                    setup.apply_igdb_test(Err("Metadata worker is not active".into()));
                }
                return;
            }
            Effect::ScrapeSystem(sys) => {
                self.home.scrape_system(sys, true);
                self.setup = None;
                return;
            }
        }
        self.keep();
    }

    fn after_home(&mut self, flow: Flow) -> Flow {
        if self.home.wants_fullscreen {
            self.home.wants_fullscreen = false;
            self.settings.fullscreen = !self.settings.fullscreen;
            self.home.is_fullscreen = self.settings.fullscreen;
            self.fullscreen = Some(self.settings.fullscreen);
            self.keep();
        }
        if self.home.wants_rescan {
            self.home.wants_rescan = false;
            let folders = places::folders(&self.settings, &self.data);
            self.home.rescan(&folders);
            self.trigger_core_sync();
            self.home.say("Rescanned ROM folders");
        }
        if self.home.wants_add_rom_folder {
            self.open_add_rom_root();
        } else if self.home.wants_settings {
            let cat = self.home.wants_meta_settings.then_some(Category::Metadata);
            self.open_settings(cat);
        }
        if self.home.layout() != self.settings.view {
            self.settings.view = self.home.layout();
            self.keep();
        }
        flow
    }
}

impl View for Front {
    fn shown(&mut self, waker: Waker) {
        self.updater.set_waker(waker.clone());
        self.trigger_core_sync();
        self.home.shown(waker);
    }

    fn changed(&self) -> bool {
        self.changed || (self.setup.is_none() && self.home.changed())
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32)) {
        self.changed = false;
        let theme = self.settings.scheme.theme();
        match &self.setup {
            Some(setup) => {
                let mut canvas = Canvas::new(rgba, size);
                self.view.draw(&mut canvas, &mut self.text, theme, setup, &self.settings);
            }
            None => self.home.draw(rgba, size),
        }
    }

    fn press(&mut self, button: Button) -> Flow {
        let Some(setup) = &mut self.setup else {
            let flow = self.home.press(button);
            return self.after_home(flow);
        };
        let was_sidebar = setup.sidebar_focus;
        let effect = setup.press(button, &mut self.settings);
        if was_sidebar && !setup.sidebar_focus && setup.category == Category::Controllers {
            setup.controller_editor.mode = match self.last_input {
                InputSource::Gamepad => ControlUiMode::Gamepad,
                InputSource::MouseKeyboard => ControlUiMode::Gui,
            };
        }
        self.view.follow();
        self.apply(effect);
        Flow::Stay
    }

    fn point(&mut self, at: (f64, f64), how: Point) -> Flow {
        let Some(setup) = &mut self.setup else {
            let flow = self.home.point(at, how);
            return self.after_home(flow);
        };
        let Some(hit) = self.view.hit((at.0 as f32, at.1 as f32)) else { return Flow::Stay };
        let settings = &mut self.settings;
        let effect = match hit {
            Hit::Category(cat) => {
                setup.set_category(cat, settings);
                if cat == Category::Controllers {
                    setup.sidebar_focus = false;
                    setup.controller_editor.mode = ControlUiMode::Gui;
                }
                Effect::None
            }
            Hit::Row(row, part) => setup.point(row, part, settings),
            Hit::Back => setup.back_button(settings),
            Hit::Use => setup.browser_button(false, settings),
            Hit::Places => setup.browser_button(true, settings),
            Hit::Answer(yes) => setup.answer(yes, settings),
            Hit::Outside => setup.answer(false, settings),
            Hit::Panel => Effect::None,
            Hit::IgdbField(f) => {
                setup.igdb_focus = Some(f);
                Effect::None
            }
            Hit::IgdbPaste(f) => {
                if let Some(clip) = forge_app::shell::read_clipboard() {
                    setup.paste_igdb(f, &clip);
                } else {
                    setup.said = Some("Clipboard is empty or unavailable".into());
                }
                Effect::None
            }
            Hit::IgdbReveal => {
                setup.show_secret = !setup.show_secret;
                Effect::None
            }
            Hit::IgdbTest => setup.trigger_igdb_test(),
            Hit::Ctrl(ch) => setup.apply_ctrl_hit(ch, how == Point::RightClick, settings),
            Hit::PickLayout(layout) => {
                settings.view = layout;
                Effect::View
            }
            Hit::PickScheme(scheme) => {
                settings.scheme = scheme;
                Effect::Scheme
            }
            Hit::SwitchCoreChannel(sys_idx) => SYSTEMS
                .get(sys_idx)
                .and_then(|s| s.emulator_id())
                .map_or(Effect::None, |id| Effect::SwitchCoreChannel(id.to_owned())),
            Hit::CheckCoreUpdates => Effect::CheckCoreUpdates,
            Hit::FilePendingReport(idx) => Effect::FilePendingReport(idx),
            Hit::OpenUrl(url) => Effect::OpenUrl(url.to_owned()),
            Hit::RestartApp => Effect::RestartApp,
            Hit::RestoreGeneralDefaults => {
                setup.ask_restore_general_defaults();
                Effect::None
            }
            Hit::RestoreGamepadDefaults => {
                setup.ask_restore_gamepad_defaults();
                Effect::None
            }
            Hit::TitleBarDrag => {
                if how == Point::DoubleClick {
                    self.window_cmd = Some(WindowCommand::ToggleMaximize);
                } else if how == Point::Click {
                    self.window_cmd = Some(WindowCommand::DragMove);
                }
                return Flow::Stay;
            }
            Hit::WinMinimize => {
                self.window_cmd = Some(WindowCommand::Minimize);
                return Flow::Stay;
            }
            Hit::WinMaximize => {
                self.window_cmd = Some(WindowCommand::ToggleMaximize);
                return Flow::Stay;
            }
            Hit::WinClose => {
                self.window_cmd = Some(WindowCommand::Close);
                return Flow::Stay;
            }
        };
        if !matches!(hit, Hit::Row(_, Part::Row)) {
            self.view.follow();
        }
        self.apply(effect);
        self.changed = true;
        if self.wants_quit_for_restart { Flow::Leave } else { Flow::Stay }
    }

    fn scroll(&mut self, by: f64) -> Flow {
        if self.setup.is_none() {
            return self.home.scroll(by);
        }
        self.view.scroll(by as f32);
        self.changed = true;
        Flow::Stay
    }

    fn woken(&mut self) -> Flow {
        let flow = self.home.woken();
        let snap = self.updater.snapshot();
        if self.home.core_phase != snap.phase {
            self.home.core_phase = snap.phase.clone();
            self.changed = true;
        }
        let loaded_now = crate::cores::all_loaded().len();
        if loaded_now != self.last_loaded_cores {
            self.last_loaded_cores = loaded_now;
            self.home.refresh_system_icons();
            crate::controllers::invalidate_dynamic_specs();
            self.view.clear_art();
            self.changed = true;
        }
        if self.setup.is_some() {
            let igdb_res = self.home.meta.as_mut().and_then(Meta::take_igdb_test);
            let facts = self.facts();
            if let Some(setup) = &mut self.setup {
                setup.facts = facts;
                if let Some(res) = igdb_res {
                    setup.apply_igdb_test(res);
                }
            }
            self.changed = true;
        }
        flow
    }

    fn next(&self) -> Option<Instant> {
        self.home.next()
    }

    fn close(&mut self) -> Flow {
        if self.android
            && let Some(setup) = &mut self.setup
        {
            let effect = setup.back_button(&mut self.settings);
            self.apply(effect);
            return Flow::Stay;
        }
        self.home.close()
    }

    fn typing(&self) -> bool {
        match &self.setup {
            Some(setup) => setup.typing(),
            None => self.home.typing(),
        }
    }

    fn text(&mut self, text: &str) -> Flow {
        match &mut self.setup {
            Some(setup) => {
                setup.text(text);
                self.view.follow();
                self.changed = true;
                Flow::Stay
            }
            None => self.home.text(text),
        }
    }

    fn find(&mut self) -> Flow {
        if self.setup.is_some() {
            return Flow::Stay;
        }
        self.home.find()
    }

    fn game(&mut self) -> Option<Game> {
        if self.setup.is_some() {
            return None;
        }
        self.home.game()
    }

    fn ended(&mut self, ended: Ended) {
        self.home.ended(ended);
        self.home.pending_reports = crate::report::load_pending(&self.data).len();
        self.changed = true;
    }

    fn game_menu(&mut self) -> Option<&mut dyn GameMenu> {
        self.home.game_menu()
    }

    fn fullscreen(&mut self) -> Option<bool> {
        self.fullscreen.take()
    }

    fn fullscreen_changed(&mut self, on: bool) {
        self.home.is_fullscreen = on;
        if let Some(setup) = &mut self.setup {
            setup.facts.is_fullscreen = on;
        }
        if self.settings.fullscreen != on {
            self.settings.fullscreen = on;
            self.keep();
        }
        self.changed = true;
    }

    fn custom_decorations(&self) -> bool {
        !self.android
    }

    fn window_command(&mut self) -> Option<WindowCommand> {
        self.window_cmd.take().or_else(|| self.home.window_cmd.take())
    }

    fn maximized_changed(&mut self, maximized: bool) {
        if self.home.is_maximized != maximized {
            self.home.is_maximized = maximized;
            if let Some(setup) = &mut self.setup {
                setup.facts.is_maximized = maximized;
            }
            self.changed = true;
        }
    }

    fn pick_folder(&mut self) -> bool {
        self.picking = self.pick.take();
        self.picking.is_some()
    }

    fn picked_folder(&mut self, folder: Option<PickedFolder>) {
        let (Some(system), Some(folder)) = (self.picking.take(), folder) else { return };
        log::info!(target: "app", "picked {} ({}) for {}", folder.name, folder.tree, SYSTEMS[system].folder);
        let Some(setup) = &mut self.setup else { return };
        let effect = setup.add(system, Place::Tree(folder.tree), &mut self.settings);
        self.apply(effect);
    }

    fn wants_pads(&self) -> bool {
        self.setup
            .as_ref()
            .is_some_and(|s| s.category == Category::Controllers || s.capturing_input())
    }

    fn pads(&mut self, pads: &[PadSnapshot]) {
        if let Some(setup) = &mut self.setup {
            if setup.live_pads != pads {
                setup.live_pads = pads.to_vec();
                self.changed = true;
            }
            if setup.tick_pad_capture(Instant::now()) {
                self.changed = true;
            }
        }
    }

    fn lock_gamepad_nav(&self) -> bool {
        self.setup.as_ref().is_some_and(|s| {
            s.category == Category::Controllers
                && !s.sidebar_focus
                && s.controller_editor.mode == ControlUiMode::Gui
        })
    }

    fn capturing_input(&self) -> bool {
        self.setup.as_ref().is_some_and(Setup::capturing_input)
    }

    fn captured_key(&mut self, key_name: &str) -> Flow {
        if let Some(setup) = &mut self.setup {
            setup.captured_key(key_name);
            self.changed = true;
        }
        Flow::Stay
    }

    fn captured_pad(&mut self, pad_name: &str) -> Flow {
        if let Some(setup) = &mut self.setup {
            setup.captured_pad(pad_name);
            self.changed = true;
        }
        Flow::Stay
    }

    fn input_source(&mut self, source: InputSource) {
        self.last_input = source;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Library;

    #[test]
    fn a_folder_added_in_the_settings_is_listed_at_once_and_kept() {
        let data = tempfile::tempdir().expect("a folder");
        let root = tempfile::tempdir().expect("a root");
        let nes_dir = root.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        let mut file = b"NES\x1a".to_vec();
        file.resize(16 + 64, 3);
        std::fs::write(nes_dir.join("Some Game (Japan).nes"), &file).expect("a game");
        let settings = Settings::read(data.path());
        let library =
            Library::in_memory(&places::folders(&settings, data.path())).expect("a library");
        let home = Home::new(library, Vec::new(), false, None);
        let mut front = Front::new(home, settings, data.path().to_owned(), false);
        assert!(front.home.library.games.is_empty());
        // Pressing A on empty landing opens the Root ROM folder browser directly
        front.press(Button::South);
        assert!(front.setup.is_some(), "South on empty landing opens Add ROM Folder");
        let setup = front.setup.as_mut().expect("open");
        let effect = setup.add_rom_root(Place::Path(root.path().to_owned()), &mut front.settings);
        front.apply(effect);
        assert_eq!(front.home.library.games.len(), 1, "auto-discovered NES game without restart");
        let kept = Settings::read(data.path());
        assert_eq!(kept.rom_roots, [Place::Path(root.path().to_owned())]);
        front.press(Button::Start);
        assert!(front.setup.is_none(), "Start closes settings");
    }
}
