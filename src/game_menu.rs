//! **The menu over a game**: the front end's own, in its look, made from what the game's session
//! gives (forge-app's `control::Control`): resume, save and load states with their pictures, the
//! core's settings and the app's, the controls, reset and quit. It does all that it does with the
//! same calls as any program that controls a core, so it can do nothing that they cannot.
//!
//! **What it shows is data** ([`Shown`]: the page, its rows and slots, what it asks and says),
//! and [`draw`] lays that out with a [`Theme`]. Another layout can draw the same [`Shown`].
//!
//! | | Gamepad | Keyboard | Mouse, touch |
//! |---|---|---|---|
//! | Open, close | `guide`, Start to close | F1, Escape | |
//! | Move | D-pad, left stick | arrows, W A S D | the wheel, a drag |
//! | Choose | A | Enter | a tap, a click |
//! | Back | B | Backspace | |
//! | Change a value | left, right | left, right | a tap goes to the next one |

use forge_app::control::{Control, Target};
use forge_app::session::{Owner, SettingNow};
use forge_app::shell::{Button, GameMenu, MenuFlow, Point};
use forge_menu::{SLOTS, Values};

use crate::draw::{Canvas, Image, Rect, Rgba, Text};
use crate::theme::{THEME, Theme};

/// A page of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Resume, states, settings, controls, reset and quit.
    Main,
    /// The slots, to save the state in one.
    Save,
    /// The slots, to go on from one.
    Load,
    /// The settings: the core's own, then the app's.
    Settings,
    /// The controls, with the settings that are about them.
    Controls,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Main => "Paused",
            Self::Save => "Save state",
            Self::Load => "Load state",
            Self::Settings => "Settings",
            Self::Controls => "Controls",
        }
    }

    fn has_slots(self) -> bool {
        matches!(self, Self::Save | Self::Load)
    }
}

/// What is asked before it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Reset the game.
    Reset,
    /// Quit the game, back to the games.
    Quit,
}

impl Ask {
    fn question(self) -> &'static str {
        match self {
            Self::Reset => "Reset the game?",
            Self::Quit => "Quit the game?",
        }
    }
}

/// What a row does when it is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// The game goes on.
    Resume,
    /// Another page opens.
    Open(Page),
    /// It asks first.
    Ask(Ask),
    /// A setting, by its place in the session's list: choosing it goes to its next value.
    Setting(usize),
    /// Every control goes back to its default.
    DefaultControls,
    /// Nothing: it only shows something.
    Nothing,
}

/// A row, as it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// What it is.
    pub label: String,
    /// Its value, on the right.
    pub value: String,
    /// A line under it, or nothing.
    pub detail: String,
    /// What choosing it does.
    pub does: Does,
}

impl Row {
    fn new(label: impl Into<String>, does: Does) -> Self {
        Self { label: label.into(), value: String::new(), detail: String::new(), does }
    }
}

/// A savestate slot, as it is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotShown {
    /// Its number.
    pub slot: usize,
    /// When it was saved, or "Empty".
    pub when: String,
    /// Whether it has a state.
    pub used: bool,
}

/// **Everything that the menu shows now,** as data, for [`draw`] or another layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// The page.
    pub page: Page,
    /// The game's name.
    pub game: String,
    /// What is under it: the emulator, and why the game stopped if it did.
    pub about: String,
    /// Whether the game stopped with an error.
    pub stopped: bool,
    /// The rows of a page that has rows.
    pub rows: Vec<Row>,
    /// The slots of a page that has slots.
    pub slots: Vec<SlotShown>,
    /// The chosen row or slot.
    pub chosen: usize,
    /// What is asked, and whether "Yes" is chosen.
    pub asking: Option<(Ask, bool)>,
    /// What was just done, or went wrong.
    pub said: String,
    /// The buttons that can be pressed.
    pub hint: String,
}

/// The menu over a game.
pub struct InGame {
    page: Page,
    chosen: usize,
    asking: Option<(Ask, bool)>,
    said: String,
    changed: bool,
    /// The slots' pictures, read when a page of slots opens.
    pictures: Vec<Option<Image>>,
    /// What can be pointed at, where it was last drawn.
    hits: Vec<(Rect, usize)>,
    /// How far a drag or the wheel has gone, in pixels, for the next row.
    scrolled: f64,
    text: Text,
}

impl Default for InGame {
    fn default() -> Self {
        Self::new()
    }
}

/// When a state was saved, in few words.
fn ago(saved: std::time::SystemTime) -> String {
    let secs = saved.elapsed().map_or(0, |d| d.as_secs());
    match secs {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86_400),
    }
}

/// The names of keys as a person says them: "X" for `KeyX`, "Up" for `ArrowUp`.
fn key_names(names: &str) -> String {
    let name = |key: &str| -> String {
        let plain = (key.strip_prefix("Key"))
            .or_else(|| key.strip_prefix("Digit"))
            .or_else(|| key.strip_prefix("Arrow"))
            .unwrap_or(key);
        match plain {
            "NumpadEnter" => "Keypad Enter".into(),
            "" => "None".into(),
            other => other.into(),
        }
    };
    let all: Vec<String> = names.split_whitespace().map(name).collect();
    if all.is_empty() { "None".into() } else { all.join(", ") }
}

/// A setting's row.
fn setting_row(setting: &SettingNow) -> Row {
    let mut row = Row::new(setting.name, Does::Setting(setting.index));
    row.value = setting.values.show(setting.value);
    if setting.at_reset {
        row.detail = "Used after a reset".into();
    }
    row
}

impl InGame {
    /// The menu, closed.
    pub fn new() -> Self {
        Self {
            page: Page::Main,
            chosen: 0,
            asking: None,
            said: String::new(),
            changed: true,
            pictures: Vec::new(),
            hits: Vec::new(),
            scrolled: 0.0,
            text: Text::new(),
        }
    }

    /// **The rows of a page,** from the game's data.
    pub fn rows(page: Page, game: &dyn Control) -> Vec<Row> {
        let settings = forge_app::control::settings_of(game);
        match page {
            Page::Main => vec![
                Row::new("Resume", Does::Resume),
                Row::new("Save state", Does::Open(Page::Save)),
                Row::new("Load state", Does::Open(Page::Load)),
                Row::new("Settings", Does::Open(Page::Settings)),
                Row::new("Controls", Does::Open(Page::Controls)),
                Row::new("Reset game", Does::Ask(Ask::Reset)),
                Row::new("Quit game", Does::Ask(Ask::Quit)),
            ],
            Page::Settings => {
                // The console's own first: they are what this game is about.
                let core = settings.iter().filter(|s| s.owner == Owner::Core && !s.on_controls);
                let app = settings.iter().filter(|s| s.owner == Owner::App);
                core.chain(app).map(setting_row).collect()
            }
            Page::Controls => {
                let mut rows: Vec<Row> =
                    settings.iter().filter(|s| s.on_controls).map(setting_row).collect();
                for control in game.session().controls() {
                    let mut row = Row::new(control.name, Does::Nothing);
                    row.value = control.is[0].replace('_', " ");
                    row.detail = format!("Keyboard: {}", key_names(&control.is[1]));
                    rows.push(row);
                }
                rows.push(Row::new("Default controls", Does::DefaultControls));
                rows
            }
            Page::Save | Page::Load => Vec::new(),
        }
    }

    /// **What the menu shows now.**
    pub fn shown(&self, game: &dyn Control) -> Shown {
        let session = game.session();
        let emulator = session.emulator();
        let mut about = format!("{} {}", emulator.name, emulator.version);
        if let Some(why) = session.stopped() {
            about = format!("Stopped: {why}");
        }
        let slots = if self.page.has_slots() {
            (session.slots().iter())
                .map(|s| SlotShown {
                    slot: s.slot,
                    when: s.saved.map_or_else(|| "Empty".into(), ago),
                    used: s.saved.is_some(),
                })
                .collect()
        } else {
            Vec::new()
        };
        let hint = match (self.asking, self.page) {
            (Some(_), _) => "A  Choose      B  No",
            (None, Page::Main) => "A  Choose      B, Start  Resume",
            (None, Page::Save) => "A  Save here      B  Back      Start  Resume",
            (None, Page::Load) => "A  Load      B  Back      Start  Resume",
            (None, Page::Settings) => "Left, Right  Change      A  Next      B  Back",
            (None, Page::Controls) => "B  Back      Start  Resume",
        };
        Shown {
            page: self.page,
            game: session.title().to_owned(),
            about,
            stopped: session.stopped().is_some(),
            rows: Self::rows(self.page, game),
            slots,
            chosen: self.chosen,
            asking: self.asking,
            said: self.said.clone(),
            hint: hint.into(),
        }
    }

    /// How many rows or slots the page has.
    fn count(&self, game: &dyn Control) -> usize {
        if self.page.has_slots() { SLOTS } else { Self::rows(self.page, game).len() }
    }

    fn open_page(&mut self, page: Page, game: &dyn Control) {
        self.page = page;
        self.chosen = if page.has_slots() { game.slot() } else { 0 };
        self.said.clear();
        if page.has_slots() {
            self.read_pictures(game);
        }
    }

    /// Reads the slots' pictures, which are on the disk.
    fn read_pictures(&mut self, game: &dyn Control) {
        self.pictures = (0..SLOTS)
            .map(|slot| {
                let ((w, h), rgba) = game.session().slot_picture(slot)?;
                (w > 0 && h > 0).then(|| Image::new(rgba, (w, h)))
            })
            .collect();
    }

    /// Back: from a page to the first, and from the first to the game.
    fn back(&mut self, game: &dyn Control) -> MenuFlow {
        if self.page == Page::Main {
            return MenuFlow::Resume;
        }
        let from = self.page;
        self.open_page(Page::Main, game);
        let rows = Self::rows(Page::Main, game);
        self.chosen = rows.iter().position(|r| r.does == Does::Open(from)).unwrap_or(0);
        MenuFlow::Stay
    }

    /// Changes a setting by one step.
    fn step(game: &mut dyn Control, index: usize, up: bool, wrap: bool) {
        let settings = game.session().settings();
        let Some(setting) = settings.iter().find(|s| s.index == index) else { return };
        let value = setting.values.step(setting.value, up, wrap);
        if value != setting.value || matches!(setting.values, Values::Toggle) {
            game.set(index, value);
        }
    }

    /// Does what the chosen row or slot does.
    fn choose(&mut self, game: &mut dyn Control) -> MenuFlow {
        if self.page.has_slots() {
            let slot = self.chosen;
            if self.page == Page::Save {
                self.said = match game.save_state(&Target::Slot(slot)) {
                    Ok(()) => format!("Saved to slot {slot}"),
                    Err(why) => format!("Slot {slot} not saved: {why}"),
                };
                self.read_pictures(game);
                return MenuFlow::Stay;
            }
            if !game.session().is_used(slot) {
                self.said = format!("Slot {slot} is empty");
                return MenuFlow::Stay;
            }
            return match game.load_state(&Target::Slot(slot)) {
                Ok(_) => MenuFlow::Resume,
                Err(why) => {
                    self.said = format!("Slot {slot}: {why}");
                    MenuFlow::Stay
                }
            };
        }
        let rows = Self::rows(self.page, game);
        let Some(row) = rows.get(self.chosen) else { return MenuFlow::Stay };
        match row.does {
            Does::Resume => MenuFlow::Resume,
            Does::Open(page) => {
                self.open_page(page, game);
                MenuFlow::Stay
            }
            Does::Ask(ask) => {
                self.asking = Some((ask, false));
                MenuFlow::Stay
            }
            Does::Setting(index) => {
                Self::step(game, index, true, true);
                MenuFlow::Stay
            }
            Does::DefaultControls => {
                game.default_controls();
                self.said = "The controls are the defaults again".into();
                MenuFlow::Stay
            }
            Does::Nothing => MenuFlow::Stay,
        }
    }

    /// What was asked was answered.
    fn answer(&mut self, ask: Ask, yes: bool, game: &mut dyn Control) -> MenuFlow {
        self.asking = None;
        if !yes {
            return MenuFlow::Stay;
        }
        match ask {
            Ask::Reset => match game.reset(false) {
                Ok(_) => MenuFlow::Resume,
                Err(why) => {
                    self.said = format!("Not reset: {why}");
                    MenuFlow::Stay
                }
            },
            Ask::Quit => {
                game.quit();
                MenuFlow::Resume
            }
        }
    }

    fn move_by(&mut self, by: isize, game: &dyn Control) {
        let count = self.count(game);
        if count == 0 {
            return;
        }
        // Pac-Man infinity wrap-around so Up from top goes to bottom and Down from bottom goes to top.
        self.chosen = (self.chosen as isize + by).rem_euclid(count as isize) as usize;
    }
}

impl GameMenu for InGame {
    fn open(&mut self, game: &mut dyn Control) {
        self.page = Page::Main;
        self.chosen = 0;
        self.asking = None;
        self.said.clear();
        self.changed = true;
        let _ = game;
    }

    fn changed(&self) -> bool {
        self.changed
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32), game: &dyn Control) {
        self.changed = false;
        let shown = self.shown(game);
        let mut canvas = Canvas::new(rgba, size);
        self.hits = draw(&mut canvas, THEME, &mut self.text, &shown, &self.pictures);
    }

    fn press(&mut self, button: Button, game: &mut dyn Control) -> MenuFlow {
        self.changed = true;
        if let Some((ask, yes)) = self.asking {
            return match button {
                Button::Left | Button::Right | Button::Up | Button::Down => {
                    self.asking = Some((ask, !yes));
                    MenuFlow::Stay
                }
                Button::South => self.answer(ask, yes, game),
                Button::East | Button::Start => self.answer(ask, false, game),
                _ => MenuFlow::Stay,
            };
        }
        let columns = THEME.places.slots as isize;
        let grid = self.page.has_slots();
        match button {
            Button::Up => self.move_by(if grid { -columns } else { -1 }, game),
            Button::Down => self.move_by(if grid { columns } else { 1 }, game),
            Button::Left | Button::Right if grid => {
                self.move_by(if button == Button::Left { -1 } else { 1 }, game);
            }
            Button::Left | Button::Right => {
                if let Some(Does::Setting(index)) =
                    Self::rows(self.page, game).get(self.chosen).map(|r| r.does)
                {
                    Self::step(game, index, button == Button::Right, false);
                }
            }
            Button::South => return self.choose(game),
            Button::East => return self.back(game),
            Button::Start => return MenuFlow::Resume,
            _ => {}
        }
        MenuFlow::Stay
    }

    fn point(&mut self, at: (f64, f64), _how: Point, game: &mut dyn Control) -> MenuFlow {
        let at = (at.0 as f32, at.1 as f32);
        let Some(&(_, index)) = self.hits.iter().find(|(rect, _)| rect.contains(at)) else {
            return MenuFlow::Stay;
        };
        self.changed = true;
        if let Some((ask, _)) = self.asking {
            // The question's two answers: 0 is No, and 1 is Yes.
            return self.answer(ask, index == 1, game);
        }
        self.chosen = index;
        self.choose(game)
    }

    fn scroll(&mut self, by: f64, game: &mut dyn Control) -> MenuFlow {
        self.scrolled += by;
        let row = f64::from(THEME.sizes.row);
        while self.scrolled.abs() >= row {
            let down = self.scrolled > 0.0;
            self.move_by(if down { 1 } else { -1 }, game);
            self.scrolled -= if down { row } else { -row };
            self.changed = true;
        }
        MenuFlow::Stay
    }
}

/// **Draws what the menu shows** over a game, with a theme, and gives what can be pointed at:
/// each row's or slot's place and number, or a question's two answers (0 is No, 1 is Yes).
pub fn draw(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    pictures: &[Option<Image>],
) -> Vec<(Rect, usize)> {
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let size = canvas.size();
    let u = theme.unit(size);
    let gap = s.gap * u;
    let mut hits = Vec::new();
    // The game is seen behind it, darker.
    canvas.fill(Rect::new(0.0, 0.0, size.0, size.1), c.shade);
    let wide = if shown.page.has_slots() { theme.places.column } else { theme.places.menu };
    let width = (wide * u).min(size.0 - 2.0 * gap);
    let panel = Rect::new((size.0 - width) / 2.0, gap, width, size.1 - 2.0 * gap);
    canvas.rounded(panel, s.panel_radius * u, c.panel);
    let inner = panel.inset(gap);
    // The heading: the page, the game, and what is under it.
    let mut y = inner.y + t.title.size * u;
    text.draw(canvas, (inner.x, y), shown.page.title(), t.title.size * u, t.title.face, c.text);
    let game = text.fit(&shown.game, t.heading.size * u, t.heading.face, inner.w * 0.6);
    let game_w = text.width(&game, t.heading.size * u, t.heading.face);
    let at = (inner.x + inner.w - game_w, y);
    text.draw(canvas, at, &game, t.heading.size * u, t.heading.face, c.dim);
    y += t.detail.size * u + gap * 0.6;
    let about_colour = if shown.stopped { c.danger } else { c.dim };
    let about = text.fit(&shown.about, t.detail.size * u, t.detail.face, inner.w);
    text.draw(canvas, (inner.x, y), &about, t.detail.size * u, t.detail.face, about_colour);
    y += gap;
    let bottom = s.bottom_bar * u;
    let body = Rect::new(inner.x, y, inner.w, inner.y + inner.h - bottom - y);
    if shown.page.has_slots() {
        draw_slots(canvas, theme, text, shown, pictures, body, &mut hits);
    } else {
        draw_rows(canvas, theme, text, shown, body, &mut hits);
    }
    // The bottom: what was just done, or what can be pressed.
    let line = inner.y + inner.h - bottom / 2.0 + t.hint.size * u / 3.0;
    let (words, colour) =
        if shown.said.is_empty() { (&shown.hint, c.dim) } else { (&shown.said, c.text) };
    let words = text.fit(words, t.hint.size * u, t.hint.face, inner.w);
    text.draw(canvas, (inner.x, line), &words, t.hint.size * u, t.hint.face, colour);
    if let Some((ask, yes)) = shown.asking {
        hits = draw_question(canvas, theme, text, ask, yes);
    }
    hits
}

/// The rows of a page, as many as fit around the chosen one.
fn draw_rows(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    area: Rect,
    hits: &mut Vec<(Rect, usize)>,
) {
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let u = theme.unit(canvas.size());
    let row_h = s.row * u;
    let fits = ((area.h / row_h).floor() as usize).max(1);
    let first = shown.chosen.saturating_sub(fits - 1).min(shown.rows.len().saturating_sub(fits));
    canvas.clip(area);
    for (line, row) in shown.rows.iter().enumerate().skip(first).take(fits) {
        let place = Rect::new(area.x, area.y + (line - first) as f32 * row_h, area.w, row_h);
        let r = Rect::new(place.x, place.y, place.w, place.h - 4.0 * u);
        if line == shown.chosen {
            canvas.rounded(r, s.radius * u, c.raised);
            let bar = Rect::new(r.x, r.y + 10.0 * u, 4.0 * u, r.h - 20.0 * u);
            canvas.rounded(bar, 2.0 * u, c.accent);
        }
        let left = r.x + 18.0 * u;
        let value_w = if row.value.is_empty() {
            0.0
        } else {
            text.width(&row.value, t.row.size * u, t.button.face).min(r.w * 0.45)
        };
        let label_w = r.w - 36.0 * u - value_w - 12.0 * u;
        let (label_y, detail_y) = if row.detail.is_empty() {
            (r.y + r.h / 2.0 + t.row.size * u / 3.0, 0.0)
        } else {
            (r.y + r.h * 0.45, r.y + r.h * 0.45 + t.detail.size * u * 1.2)
        };
        let label = text.fit(&row.label, t.row.size * u, t.row.face, label_w);
        text.draw(canvas, (left, label_y), &label, t.row.size * u, t.row.face, c.text);
        if !row.detail.is_empty() {
            let detail = text.fit(&row.detail, t.detail.size * u, t.detail.face, label_w);
            text.draw(canvas, (left, detail_y), &detail, t.detail.size * u, t.detail.face, c.dim);
        }
        if !row.value.is_empty() {
            let value = text.fit(&row.value, t.row.size * u, t.button.face, r.w * 0.45);
            let w = text.width(&value, t.row.size * u, t.button.face);
            let colour = if matches!(row.does, Does::Setting(_)) { c.accent } else { c.dim };
            let at = (r.x + r.w - 18.0 * u - w, label_y);
            text.draw(canvas, at, &value, t.row.size * u, t.button.face, colour);
        }
        hits.push((r, line));
    }
    canvas.unclip();
}

/// The ten slots, each with its picture and when it was saved.
fn draw_slots(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    pictures: &[Option<Image>],
    area: Rect,
    hits: &mut Vec<(Rect, usize)>,
) {
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let u = theme.unit(canvas.size());
    let columns = theme.places.slots.max(1);
    let rows = shown.slots.len().div_ceil(columns).max(1);
    let gap = s.gap * u * 0.75;
    let cell_w = (area.w - gap * (columns - 1) as f32) / columns as f32;
    let label_h = t.detail.size * u * 3.2;
    // A picture is 4:3, unless the cell is too low for it.
    let cell_h = ((area.h - gap * (rows - 1) as f32) / rows as f32).min(cell_w * 0.75 + label_h);
    let picture_h = cell_h - label_h;
    for (n, slot) in shown.slots.iter().enumerate() {
        let (col, row) = (n % columns, n / columns);
        let cell = Rect::new(
            area.x + col as f32 * (cell_w + gap),
            area.y + row as f32 * (cell_h + gap),
            cell_w,
            cell_h,
        );
        let chosen = n == shown.chosen;
        canvas.rounded(cell, s.radius * u, if chosen { c.high } else { c.raised });
        let frame =
            Rect::new(cell.x + 6.0 * u, cell.y + 6.0 * u, cell.w - 12.0 * u, picture_h - 6.0 * u);
        match pictures.get(slot.slot).and_then(Option::as_ref) {
            Some(image) => {
                // In its own shape, in the middle of the frame.
                let shape = image.shape().max(0.1);
                let (w, h) = if frame.w / frame.h > shape {
                    (frame.h * shape, frame.h)
                } else {
                    (frame.w, frame.w / shape)
                };
                let at =
                    Rect::new(frame.x + (frame.w - w) / 2.0, frame.y + (frame.h - h) / 2.0, w, h);
                canvas.image(at, image, 1.0);
            }
            None => {
                canvas.rounded(frame, s.radius * u * 0.6, c.panel);
                let middle =
                    (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0 + t.detail.size * u / 3.0);
                text.draw_centred(canvas, middle, "Empty", t.detail.size * u, t.detail.face, c.dim);
            }
        }
        let name = format!("Slot {}", slot.slot);
        let line = cell.y + picture_h + t.detail.size * u * 1.1;
        let x = cell.x + 10.0 * u;
        text.draw(canvas, (x, line), &name, t.detail.size * u, t.button.face, c.text);
        if slot.used {
            let when = text.fit(&slot.when, t.detail.size * u, t.detail.face, cell.w - 20.0 * u);
            let y = line + t.detail.size * u * 1.25;
            text.draw(canvas, (x, y), &when, t.detail.size * u, t.detail.face, c.dim);
        }
        if chosen {
            canvas.outline(cell, s.radius * u, s.line * u * 1.5, c.accent);
        }
        hits.push((cell, n));
    }
}

/// A question over everything, with No and Yes. No is chosen first.
fn draw_question(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    ask: Ask,
    yes: bool,
) -> Vec<(Rect, usize)> {
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let size = canvas.size();
    let u = theme.unit(size);
    canvas.fill(Rect::new(0.0, 0.0, size.0, size.1), c.shade);
    let w = (theme.places.dialog.0 * size.0).max(theme.places.dialog.1 * u).min(size.0);
    let h = 170.0 * u;
    let dialog = Rect::new((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h);
    canvas.rounded(dialog, s.panel_radius * u, c.panel);
    canvas.outline(dialog, s.panel_radius * u, s.line * u, c.high);
    let middle = dialog.x + w / 2.0;
    let at = (middle, dialog.y + 56.0 * u);
    text.draw_centred(canvas, at, ask.question(), t.heading.size * u, t.heading.face, c.text);
    let button = (120.0 * u, 44.0 * u);
    let mut hits = Vec::new();
    for (n, label) in ["No", "Yes"].into_iter().enumerate() {
        let x = middle + if n == 0 { -button.0 - 12.0 * u } else { 12.0 * u };
        let r = Rect::new(x, dialog.y + h - button.1 - 28.0 * u, button.0, button.1);
        let chosen = (n == 1) == yes;
        let (back, front): (Rgba, Rgba) =
            if chosen { (c.accent, c.on_accent) } else { (c.raised, c.text) };
        canvas.rounded(r, s.radius * u, back);
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0 + t.button.size * u / 3.0);
        text.draw_centred(canvas, at, label, t.button.size * u, t.button.face, front);
        hits.push((r, n));
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_have_the_names_that_a_person_says() {
        assert_eq!(key_names("ArrowUp KeyW"), "Up, W");
        assert_eq!(key_names("Enter NumpadEnter"), "Enter, Keypad Enter");
        assert_eq!(key_names("Digit1"), "1");
        assert_eq!(key_names(""), "None");
    }

    #[test]
    fn a_page_that_is_drawn_points_at_its_rows_and_a_question_at_its_answers() {
        let shown = Shown {
            page: Page::Main,
            game: "A game".into(),
            about: "testemu 1".into(),
            stopped: false,
            rows: vec![Row::new("Resume", Does::Resume), Row::new("Quit", Does::Ask(Ask::Quit))],
            slots: Vec::new(),
            chosen: 1,
            asking: None,
            said: String::new(),
            hint: "A  Choose".into(),
        };
        let size = (960, 720);
        let mut pixels = vec![0u8; 960 * 720 * 4];
        let mut text = Text::new();
        let mut canvas = Canvas::new(&mut pixels, size);
        let hits = draw(&mut canvas, THEME, &mut text, &shown, &[]);
        assert_eq!(hits.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [0, 1]);
        // The corner is the game, seen through the shade; the panel is opaque.
        assert_eq!(pixels[3], THEME.colours.shade.3);
        let middle = (360 * 960 + 480) * 4;
        assert_eq!(pixels[middle + 3], 255);
        let asking = Shown { asking: Some((Ask::Quit, false)), ..shown };
        let mut canvas = Canvas::new(&mut pixels, size);
        let hits = draw(&mut canvas, THEME, &mut text, &asking, &[]);
        assert_eq!(hits.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [0, 1]);
    }
}
