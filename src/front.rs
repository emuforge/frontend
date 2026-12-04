//! **The front end's screen**: the home screen ([`Home`]), and the settings over it
//! ([`crate::setup`]) when the player opens them (Start, or the settings button). A change of a
//! setting is applied at once and kept ([`Settings`]): the folders are looked in again, the view
//! and the order of regions change, and the window goes to fullscreen or back.

use std::path::PathBuf;
use std::time::Instant;

use forge_app::shell::{Button, Ended, Flow, Game, GameMenu, PickedFolder, Point, View};
use forge_app::standalone::Waker;

use crate::draw::{Canvas, Text};
use crate::home::Home;
use crate::settings::{Place, Settings};
use crate::setup::{Effect, Facts, Part, Setup};
use crate::setup_view::{Hit, SetupView};
use crate::theme::THEME;
use crate::{SYSTEMS, places};

/// The home screen, and the settings.
pub struct Front {
    /// The home screen.
    pub home: Home,
    /// The settings, as they are kept.
    pub settings: Settings,
    /// The data folder, where the settings are kept.
    data: PathBuf,
    /// Whether it runs on Android: folders come from the system's picker, and Back closes pages.
    android: bool,
    /// The settings screen, while it is open.
    setup: Option<Setup>,
    view: SetupView,
    text: Text,
    changed: bool,
    /// Fullscreen, or not, to ask the window for.
    fullscreen: Option<bool>,
    /// The system that a folder is to be picked for, until the picker is opened.
    pick: Option<usize>,
    /// The system that the picker is open for.
    picking: Option<usize>,
}

impl Front {
    /// The screen, with the settings of the data folder `data` applied to the home screen.
    pub fn new(mut home: Home, settings: Settings, data: PathBuf, android: bool) -> Self {
        home.set_layout(settings.view);
        home.set_regions(settings.regions.clone());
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
        }
    }

    /// What the settings screen knows: how many games each folder has, now.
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
        Facts { data: self.data.clone(), android: self.android, counts }
    }

    fn open_settings(&mut self) {
        self.home.wants_settings = false;
        self.setup = Some(Setup::new(self.facts()));
        self.view = SetupView::default();
        self.changed = true;
    }

    /// Keeps the settings, or says why it cannot.
    fn keep(&mut self) {
        if let Err(e) = self.settings.write(&self.data) {
            let why = format!("The settings cannot be kept: {e}");
            log::error!(target: "app", "{why}");
            if let Some(setup) = &mut self.setup {
                setup.said = Some(why);
            }
        }
    }

    /// **Does what a change of the settings asks for**, at once, and keeps them.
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
                let facts = self.facts();
                if let Some(setup) = &mut self.setup {
                    setup.facts = facts;
                }
            }
            Effect::View => self.home.set_layout(self.settings.view),
            Effect::Regions => self.home.set_regions(self.settings.regions.clone()),
            Effect::Fullscreen => self.fullscreen = Some(self.settings.fullscreen),
            Effect::Online => self.home.set_online(self.settings.online),
        }
        self.keep();
    }

    /// After the home screen was told something: the settings that it asked for, and a view
    /// that the player changed, which is kept.
    fn after_home(&mut self, flow: Flow) -> Flow {
        if self.home.wants_settings {
            self.open_settings();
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
        self.home.shown(waker);
    }

    fn changed(&self) -> bool {
        self.changed || (self.setup.is_none() && self.home.changed())
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32)) {
        self.changed = false;
        match &self.setup {
            Some(setup) => {
                let mut canvas = Canvas::new(rgba, size);
                self.view.draw(&mut canvas, &mut self.text, THEME, setup, &self.settings);
            }
            None => self.home.draw(rgba, size),
        }
    }

    fn press(&mut self, button: Button) -> Flow {
        let Some(setup) = &mut self.setup else {
            let flow = self.home.press(button);
            return self.after_home(flow);
        };
        let effect = setup.press(button, &mut self.settings);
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
            Hit::Row(row, part) => setup.point(row, part, settings),
            Hit::Back => setup.back_button(settings),
            Hit::Use => setup.browser_button(false, settings),
            Hit::Places => setup.browser_button(true, settings),
            Hit::Answer(yes) => setup.answer(yes, settings),
            Hit::Outside => setup.answer(false, settings),
            Hit::Panel => Effect::None,
        };
        if !matches!(hit, Hit::Row(_, Part::Row)) {
            self.view.follow();
        }
        self.apply(effect);
        self.changed = true;
        Flow::Stay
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
        if self.setup.is_some() {
            let facts = self.facts();
            if let Some(setup) = &mut self.setup {
                setup.facts = facts;
            }
            self.changed = true;
        }
        flow
    }

    fn next(&self) -> Option<Instant> {
        self.home.next()
    }

    fn close(&mut self) -> Flow {
        // Android's Back goes back a page; the desktop's close button closes the app.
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
        self.changed = true;
    }

    fn game_menu(&mut self) -> Option<&mut dyn GameMenu> {
        self.home.game_menu()
    }

    fn fullscreen(&mut self) -> Option<bool> {
        self.fullscreen.take()
    }

    fn fullscreen_changed(&mut self, on: bool) {
        if self.settings.fullscreen != on {
            self.settings.fullscreen = on;
            self.keep();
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::home::Layout;
    use crate::library::Library;

    #[test]
    fn a_folder_added_in_the_settings_is_listed_at_once_and_kept() {
        let data = tempfile::tempdir().expect("a folder");
        let games = tempfile::tempdir().expect("a folder");
        let mut file = b"NES\x1a".to_vec();
        file.resize(16 + 64, 3);
        std::fs::write(games.path().join("Some Game (Japan).nes"), &file).expect("a game");
        let settings = Settings::read(data.path());
        let library =
            Library::in_memory(&places::folders(&settings, data.path())).expect("a library");
        let home = Home::new(library, Vec::new(), false, None);
        let mut front = Front::new(home, settings, data.path().to_owned(), false);
        assert!(front.home.library.games.is_empty());
        front.press(Button::Start);
        assert!(front.setup.is_some(), "Start opens the settings");
        // The NES's folders, and a folder of its games, as the browser would choose it.
        let setup = front.setup.as_mut().expect("open");
        setup.press(Button::South, &mut front.settings);
        let effect = setup.add(0, Place::Path(games.path().to_owned()), &mut front.settings);
        front.apply(effect);
        assert_eq!(front.home.library.games.len(), 1, "listed without a restart");
        let kept = Settings::read(data.path());
        assert_eq!(kept.folders_of("nes"), [&Place::Path(games.path().to_owned())]);
        // Select on the games is kept as the view.
        front.press(Button::Start);
        assert!(front.setup.is_none(), "Start closes them");
        front.press(Button::Select);
        assert_eq!(Settings::read(data.path()).view, Layout::Tiles);
    }
}
