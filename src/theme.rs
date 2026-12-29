//! **How the front end looks**, as data that its screens read: the colours, the sizes of things
//! and of text, the faces of text, and where things go.
//!
//! Supports:
//! - Automatic OS dark/light detection on initial launch with explicit user override (`Dark`,
//!   `Light`, or `Custom` hard override).
//! - All 21 official emuforge emulator color schemes derived from their website logo palettes,
//!   automatically adapted to the active `Dark` or `Light` mode with WCAG AA contrast.
//! - Optional live dynamic theming ("Use emulator theme when selected", off by default) that
//!   adapts the UI to the currently selected console tab on the Home screen.
//! - Full user-editable `CustomTheme` with HSV color-wheel helpers for every UI color slot.

use std::sync::OnceLock;

use forge_theme::{Colour, Look, Palette};

use crate::draw::{Face, Rgba};

#[inline]
const fn to_rgba(c: Colour) -> Rgba {
    Rgba(c.0[0], c.0[1], c.0[2], 255)
}

#[inline]
const fn to_colour(c: Rgba) -> Colour {
    Colour([c.0, c.1, c.2])
}

/// The colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    /// Behind everything.
    pub background: Rgba,
    /// A panel or a bar on the background.
    pub panel: Rgba,
    /// Something raised on a panel: a button, a key, the chosen row.
    pub raised: Rgba,
    /// What is chosen on a raised thing, and lines around panels.
    pub high: Rgba,
    /// Text.
    pub text: Rgba,
    /// Text that says less: hints, labels, counts.
    pub dim: Rgba,
    /// What is active: the chosen key, a switch that is on, a cursor.
    pub accent: Rgba,
    /// Text on the accent, and on a system's colour.
    pub on_accent: Rgba,
    /// What would remove something, such as a folder from the library.
    pub danger: Rgba,
    /// Over what is behind a dialog.
    pub shade: Rgba,
    /// The "All" tab, which is no system's.
    pub all: Rgba,
    /// Each system's colour, in the order of the systems; more systems than colours take them
    /// again from the start.
    pub systems: &'static [Rgba],
    /// The label of how far a game gets in our core, for each stage from nothing to playable.
    pub stages: [Rgba; 5],
}

impl Colours {
    /// A system's colour, by its place in the systems.
    pub fn system(&self, at: usize) -> Rgba {
        if self.systems.is_empty() { self.accent } else { self.systems[at % self.systems.len()] }
    }

    /// **A player's colour, by their seat**, from the theme's own: the first player has its
    /// accent, and the others the colours of its systems that are furthest from it and from each
    /// other, so that a custom theme gives its own players' colours.
    pub fn player(&self, seat: usize) -> Rgba {
        let mut chosen = vec![self.accent];
        let far = |a: Rgba, b: Rgba| {
            let d = |x: u8, y: u8| (i32::from(x) - i32::from(y)).pow(2);
            d(a.0, b.0) + d(a.1, b.1) + d(a.2, b.2)
        };
        while chosen.len() <= seat {
            let next = self
                .systems
                .iter()
                .copied()
                .filter(|c| !chosen.contains(c))
                .max_by_key(|&c| chosen.iter().map(|&o| far(c, o)).min().unwrap_or(0));
            match next {
                Some(colour) => chosen.push(colour),
                None => return self.accent,
            }
        }
        chosen[seat]
    }
}

/// The size and face of a kind of text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    /// Its size, in the design's pixels.
    pub size: f32,
    /// Its face.
    pub face: Face,
}

/// The kinds of text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Types {
    /// A screen's title.
    pub title: Type,
    /// The heading of a part of a screen, or of a dialog.
    pub heading: Type,
    /// A row's text.
    pub row: Type,
    /// The line under a row's text, and a row's value.
    pub detail: Type,
    /// A button's or a tab's label.
    pub button: Type,
    /// The bottom bar's hints.
    pub hint: Type,
}

/// The sizes of things, in the design's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// The window that the sizes are for: on a larger one, things are larger.
    pub design: (f32, f32),
    /// The smallest that things get, as a share of their size.
    pub smallest: f32,
    /// The bar at the top, with the tabs and buttons.
    pub top_bar: f32,
    /// The bar at the bottom, with the hints.
    pub bottom_bar: f32,
    /// A row of a list.
    pub row: f32,
    /// Space between things, and at the edges.
    pub gap: f32,
    /// The corners of a panel.
    pub panel_radius: f32,
    /// The corners of a row or a button.
    pub radius: f32,
    /// The width of a line around something, such as the chosen field.
    pub line: f32,
}

/// Where things go: shares of the space that a screen has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Places {
    /// How much of the width a list takes, with what is known of the chosen thing beside it.
    pub list: f32,
    /// The widest that a screen's column of rows gets, in the design's pixels: on a wide window,
    /// rows are not stretched over all of it.
    pub column: f32,
    /// How many savestate slots are side by side in the menu over a game.
    pub slots: usize,
    /// How wide the menu over a game is, in the design's pixels, but for its slots, which take
    /// the column: the game is seen beside it.
    pub menu: f32,
}

/// A game's card: its picture, or its name on its system's colour where it has none; on a tile
/// and on the details panel. Sizes are in the design's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cards {
    /// The corners of a card.
    pub radius: f32,
    /// The band of the system's colour at the top of a card without a picture.
    pub band: f32,
    /// How opaque the system's colour is behind a card without a picture (0 to 255).
    pub tint: u8,
    /// The name on a tile's card without a picture.
    pub name: Type,
    /// The name on the details panel's card without a picture.
    pub big_name: Type,
    /// The emulator's icon on a tile's card and on the details panel's.
    pub icon: (f32, f32),
    /// The least width of a tile.
    pub tile_width: f32,
    /// A tile's height for its width.
    pub tile_shape: f32,
    /// The name under a tile's picture.
    pub tile_name: Type,
    /// The label of how far a game gets, over the corner of its card.
    pub label: Type,
}

/// The panel with what is known of the chosen game, beside the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Details {
    /// The most of the panel's height that its card takes.
    pub card: f32,
    /// The game's name.
    pub name: Type,
    /// A fact's label and value.
    pub fact: Type,
    /// The width of the facts' labels.
    pub label_width: f32,
    /// From one fact to the next.
    pub line: f32,
    /// A description.
    pub description: Type,
    /// The most lines of a description.
    pub description_lines: usize,
    /// Whom a description is from, under it.
    pub credit: Type,
}

/// **An interface shell / visual style**: controls layout choreography, chrome geometry,
/// typography pairing, no-art card rendering, and pause menu presentation while sharing one
/// underlying library, metadata, controller, and saves engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UiStyle {
    /// **DECK** (default): 10-foot couch and handheld flow with full-bleed ambient hero stage,
    /// lower cover carousel/grid, high-visibility focus rings, and right-docked pause blade.
    #[default]
    Deck,
    /// **KART**: Golden-age cartridge rack & arcade cabinet OS with 4-color Super Famicom racing
    /// stripe, illuminated physical shelves, Sony PVM monitor bay, bottom console switch deck, and
    /// console-accurate molded Game Pak & optical jewel-case no-art shells.
    Kart,
    /// **FOLIO**: Editorial museum archive with left Atelier Rail, serif display titles, archival
    /// warm paper light mode, and Swiss-typographic no-art sleeves.
    Folio,
    /// **FORGE-01**: Neo-retro command deck with sharp 3px chamfered corners, subtle dot-matrix
    /// surface, 5-LED compatibility meters, and ROM PCB blueprint no-art cards.
    Forge01,
}

impl UiStyle {
    /// All four interface styles in switcher order.
    pub const ALL: [Self; 4] = [Self::Deck, Self::Kart, Self::Folio, Self::Forge01];

    /// Identifier stored in `settings.txt` (`style = <key>`).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Deck => "deck",
            Self::Kart => "kart",
            Self::Folio => "folio",
            Self::Forge01 => "forge01",
        }
    }

    /// Short display name.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Deck => "DECK",
            Self::Kart => "KART",
            Self::Folio => "FOLIO",
            Self::Forge01 => "FORGE-01",
        }
    }

    /// Concise subtitle shown in Settings -> Appearance.
    #[must_use]
    pub fn tagline(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Deck => t("shells.deck_tagline"),
            Self::Kart => t("shells.kart_tagline"),
            Self::Folio => t("shells.folio_tagline"),
            Self::Forge01 => t("shells.forge01_tagline"),
        }
    }

    /// Signature preview accent colour for the Appearance switcher badge.
    #[must_use]
    pub const fn swatch(self) -> Rgba {
        match self {
            Self::Deck => Rgba::hex(0x38bdf8),
            Self::Kart => Rgba::hex(0xe63946),
            Self::Folio => Rgba::hex(0xd4a359),
            Self::Forge01 => Rgba::hex(0xff9f1c),
        }
    }

    /// Parses a style key from `settings.txt`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "deck" => Some(Self::Deck),
            "kart" => Some(Self::Kart),
            "folio" => Some(Self::Folio),
            "forge01" | "forge-01" | "forge" => Some(Self::Forge01),
            _ => None,
        }
    }

    /// Cycles forward or backward through all four interface styles.
    #[must_use]
    pub fn step(self, by: isize) -> Self {
        let at = Self::ALL.iter().position(|&s| s == self).unwrap_or(0) as isize;
        Self::ALL[(at + by).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// **A theme**: everything that says how the front end looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Its name, as a setting would have it.
    pub name: &'static str,
    /// Active UI layout & craft style (`DECK`, `KART`, `FOLIO`, `FORGE-01`).
    pub style: UiStyle,
    /// Whether to wash the background / details header with the focused game's Hero artwork.
    pub ambient_hero: bool,
    /// Its colours.
    pub colours: Colours,
    /// Its kinds of text.
    pub types: Types,
    /// Its sizes.
    pub sizes: Sizes,
    /// Where things go.
    pub places: Places,
    /// A game's card.
    pub cards: Cards,
    /// The details panel.
    pub details: Details,
}

impl Theme {
    /// The size of things on a window of this size: 1 for the design's size, never less than
    /// [`Sizes::smallest`].
    pub fn unit(&self, (width, height): (f32, f32)) -> f32 {
        let (w, h) = self.sizes.design;
        (height / h).min(width / w).max(self.sizes.smallest)
    }
}

/// Top-level theme mode override. Exactly one of the three is always active.
///
/// - `Dark` and `Light` set the base polarity for both the default emuforge theme and all 21
///   emulator themes.
/// - `Custom` is a hard override that always applies the user's [`CustomTheme`] palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    /// Dark surfaces and light ink (default fallback when OS preference is unavailable).
    #[default]
    Dark,
    /// Daylight light surfaces and dark ink.
    Light,
    /// User-defined custom palette (hard override over emulator themes).
    Custom,
}

impl ThemeMode {
    /// All three base modes in UI box order.
    pub const ALL: [Self; 3] = [Self::Dark, Self::Light, Self::Custom];

    /// Identifier stored in `settings.txt`.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
            Self::Custom => "custom",
        }
    }

    /// Display label.
    #[must_use]
    pub fn label(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Dark => t("settings.appearance.dark"),
            Self::Light => t("settings.appearance.light"),
            Self::Custom => t("settings.appearance.custom"),
        }
    }

    /// Parses `"dark"`, `"light"`, `"custom"` (plus legacy `"oled"` / `"midnight"` as `Dark`).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" | "oled" | "midnight" => Some(Self::Dark),
            "light" => Some(Self::Light),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    /// Cycles forward or backward across `Dark`, `Light`, `Custom`.
    #[must_use]
    pub fn step(self, by: isize) -> Self {
        let at = Self::ALL.iter().position(|&m| m == self).unwrap_or(0) as isize;
        Self::ALL[(at + by).rem_euclid(Self::ALL.len() as isize) as usize]
    }
}

/// One customizable element inside [`CustomTheme`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CustomSlot {
    /// Window background behind everything.
    #[default]
    Background,
    /// Sidebars, top bars, and cards.
    Panel,
    /// Interactive buttons and elevated controls.
    Raised,
    /// Borders, dividers, and subtle highlights.
    High,
    /// Primary readable text.
    Text,
    /// Secondary labels and hints.
    Dim,
    /// Primary brand/selection accent color.
    Accent,
    /// Text drawn on top of the accent color.
    OnAccent,
    /// Destructive action / reset / warning color.
    Danger,
}

impl CustomSlot {
    /// Every customizable slot in UI editor order.
    pub const ALL: [Self; 9] = [
        Self::Background,
        Self::Panel,
        Self::Raised,
        Self::High,
        Self::Text,
        Self::Dim,
        Self::Accent,
        Self::OnAccent,
        Self::Danger,
    ];

    /// Key written to `settings.txt` (`custom_theme.<key>`).
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Panel => "panel",
            Self::Raised => "raised",
            Self::High => "high",
            Self::Text => "text",
            Self::Dim => "dim",
            Self::Accent => "accent",
            Self::OnAccent => "on_accent",
            Self::Danger => "danger",
        }
    }

    /// Human-readable label shown in the custom theme editor.
    #[must_use]
    pub fn label(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Background => t("settings.appearance.slot_background"),
            Self::Panel => t("settings.appearance.slot_panel"),
            Self::Raised => t("settings.appearance.slot_raised"),
            Self::High => t("settings.appearance.slot_high"),
            Self::Text => t("settings.appearance.slot_text"),
            Self::Dim => t("settings.appearance.slot_dim"),
            Self::Accent => t("settings.appearance.slot_accent"),
            Self::OnAccent => t("settings.appearance.slot_on_accent"),
            Self::Danger => t("settings.appearance.slot_danger"),
        }
    }

    /// Parses a slot key from `settings.txt`.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|slot| slot.key() == s.trim())
    }
}

/// User-defined custom theme colors (used when [`ThemeMode::Custom`] is active).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CustomTheme {
    /// Behind everything.
    pub background: Rgba,
    /// Panels, bars, and card bodies.
    pub panel: Rgba,
    /// Buttons and raised surfaces.
    pub raised: Rgba,
    /// Borders and dividers.
    pub high: Rgba,
    /// Primary text.
    pub text: Rgba,
    /// Muted/secondary text.
    pub dim: Rgba,
    /// Active selection and CTA accent.
    pub accent: Rgba,
    /// Text drawn on top of `accent`.
    pub on_accent: Rgba,
    /// Destructive action color.
    pub danger: Rgba,
}

impl Default for CustomTheme {
    fn default() -> Self {
        Self::from_theme(&DARK)
    }
}

impl CustomTheme {
    /// Seeds a custom palette from any existing [`Theme`].
    #[must_use]
    pub const fn from_theme(theme: &Theme) -> Self {
        let c = theme.colours;
        Self {
            background: c.background,
            panel: c.panel,
            raised: c.raised,
            high: c.high,
            text: c.text,
            dim: c.dim,
            accent: c.accent,
            on_accent: c.on_accent,
            danger: c.danger,
        }
    }

    /// Reads the color of `slot`.
    #[must_use]
    pub const fn get(&self, slot: CustomSlot) -> Rgba {
        match slot {
            CustomSlot::Background => self.background,
            CustomSlot::Panel => self.panel,
            CustomSlot::Raised => self.raised,
            CustomSlot::High => self.high,
            CustomSlot::Text => self.text,
            CustomSlot::Dim => self.dim,
            CustomSlot::Accent => self.accent,
            CustomSlot::OnAccent => self.on_accent,
            CustomSlot::Danger => self.danger,
        }
    }

    /// Updates the color of `slot`. Changing `Accent` keeps `OnAccent` readable automatically.
    pub fn set(&mut self, slot: CustomSlot, color: Rgba) {
        let opaque = Rgba(color.0, color.1, color.2, 255);
        match slot {
            CustomSlot::Background => self.background = opaque,
            CustomSlot::Panel => self.panel = opaque,
            CustomSlot::Raised => self.raised = opaque,
            CustomSlot::High => self.high = opaque,
            CustomSlot::Text => self.text = opaque,
            CustomSlot::Dim => self.dim = opaque,
            CustomSlot::Accent => {
                self.accent = opaque;
                self.on_accent = best_ink_on(opaque);
            }
            CustomSlot::OnAccent => self.on_accent = opaque,
            CustomSlot::Danger => self.danger = opaque,
        }
    }

    /// Sets `slot` verbatim without auto-adjusting `OnAccent` (used when loading saved settings).
    pub fn set_raw(&mut self, slot: CustomSlot, color: Rgba) {
        let opaque = Rgba(color.0, color.1, color.2, 255);
        match slot {
            CustomSlot::Background => self.background = opaque,
            CustomSlot::Panel => self.panel = opaque,
            CustomSlot::Raised => self.raised = opaque,
            CustomSlot::High => self.high = opaque,
            CustomSlot::Text => self.text = opaque,
            CustomSlot::Dim => self.dim = opaque,
            CustomSlot::Accent => self.accent = opaque,
            CustomSlot::OnAccent => self.on_accent = opaque,
            CustomSlot::Danger => self.danger = opaque,
        }
    }

    /// Builds a full [`Theme`] from these custom colors.
    #[must_use]
    pub fn to_theme(&self) -> Theme {
        let dark_bg = luminance(self.background) < 0.25;
        let shade = if dark_bg { Rgba(0, 0, 0, 165) } else { Rgba(15, 20, 30, 115) };
        let all = mix(self.panel, self.text, 0.35);
        Theme {
            name: "custom",
            colours: Colours {
                background: self.background,
                panel: self.panel,
                raised: self.raised,
                high: self.high,
                text: self.text,
                dim: self.dim,
                accent: self.accent,
                on_accent: self.on_accent,
                danger: self.danger,
                shade,
                all,
                systems: &SYSTEM_COLOURS,
                stages: DARK.colours.stages,
            },
            ..DARK
        }
    }
}

/// Complete theme preferences persisted in settings and resolved live across screens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeSpec {
    /// Active interface shell style (`Deck` by default).
    pub style: UiStyle,
    /// Use the focused game's Hero artwork (or blurred cover) as an ambient backdrop / header.
    pub ambient_hero: bool,
    /// Explicit base mode override (`None` = automatically follow OS dark/light on landing).
    pub mode: Option<ThemeMode>,
    /// Optional static emulator theme id (`"nesemu"`, `"xbemu"`, etc.).
    pub emulator: Option<String>,
    /// When `true` (default `false`), selecting a system tab on Home switches to its theme live.
    pub dynamic_emulator: bool,
    /// User-defined colors applied when [`ThemeMode::Custom`] is selected (hard override).
    pub custom: CustomTheme,
}

impl Default for ThemeSpec {
    fn default() -> Self {
        Self {
            style: UiStyle::Deck,
            ambient_hero: true,
            mode: None,
            emulator: None,
            dynamic_emulator: false,
            custom: CustomTheme::default(),
        }
    }
}

impl ThemeSpec {
    /// **Its lines, as `settings.txt` has them**: the mode, the emulator's theme, the custom
    /// colours, the style and the ambient hero.
    #[must_use]
    pub fn lines(&self) -> String {
        let on_off = |on: bool| if on { "on" } else { "off" };
        let mut text = String::new();
        if let Some(mode) = self.mode {
            text.push_str(&format!("theme_mode = {}\n", mode.key()));
        }
        if let Some(emu) = &self.emulator {
            text.push_str(&format!("emulator_theme = {emu}\n"));
        }
        if self.dynamic_emulator {
            text.push_str("dynamic_emulator_theme = on\n");
        }
        if self.custom != CustomTheme::default() || self.mode == Some(ThemeMode::Custom) {
            for slot in CustomSlot::ALL {
                text.push_str(&format!(
                    "custom_theme.{} = {}\n",
                    slot.key(),
                    format_hex(self.custom.get(slot))
                ));
            }
        }
        text.push_str(&format!("style = {}\n", self.style.key()));
        text.push_str(&format!("ambient_hero = {}\n", on_off(self.ambient_hero)));
        text
    }

    /// One of its lines, by its key and value: `None` for a key that is not the theme's, and
    /// `Some(false)` for a value it does not take.
    pub fn read_line(&mut self, key: &str, value: &str) -> Option<bool> {
        let ok = match key {
            "style" => UiStyle::parse(value).map(|style| self.style = style).is_some(),
            "ambient_hero" => {
                self.ambient_hero = value != "off" && value != "false";
                true
            }
            "scheme" | "theme_mode" => {
                ThemeMode::parse(value).map(|mode| self.mode = Some(mode)).is_some()
            }
            "emulator_theme" => {
                if value.is_empty() || value.eq_ignore_ascii_case("none") {
                    self.emulator = None;
                    true
                } else if let Some(pal) = emulator_theme_by_id(value) {
                    self.emulator = Some(pal.id.to_owned());
                    true
                } else {
                    false
                }
            }
            "dynamic_emulator_theme" => {
                self.dynamic_emulator = value == "on" || value == "true";
                true
            }
            k if k.starts_with("custom_theme.") => {
                match (CustomSlot::parse(&k["custom_theme.".len()..]), parse_hex(value)) {
                    (Some(slot), Some(color)) => {
                        self.custom.set_raw(slot, color);
                        true
                    }
                    _ => false,
                }
            }
            _ => return None,
        };
        Some(ok)
    }

    /// A theme from its lines ([`ThemeSpec::lines`]); what it does not know is left as the
    /// default's.
    #[must_use]
    pub fn from_lines(text: &str) -> Self {
        let mut spec = Self::default();
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let _ = spec.read_line(key.trim(), value.trim());
        }
        spec
    }

    /// Resolves the active base mode (`Dark`, `Light`, or `Custom`), falling back to OS dark/light
    /// preference when the user has not explicitly overridden it.
    #[must_use]
    pub fn effective_mode(&self, os_dark: Option<bool>) -> ThemeMode {
        match self.mode {
            Some(m) => m,
            None => match os_dark {
                Some(false) => ThemeMode::Light,
                _ => ThemeMode::Dark,
            },
        }
    }

    /// Resolves the active [`Theme`] given the host's OS dark/light preference and the currently
    /// selected system folder on the Home screen (if any).
    #[must_use]
    pub fn resolve(&self, os_dark: Option<bool>, active_system_folder: Option<&str>) -> Theme {
        let mode = self.effective_mode(os_dark);
        let mut resolved = if mode == ThemeMode::Custom {
            self.custom.to_theme()
        } else {
            let dark = mode == ThemeMode::Dark;
            // Dynamic per-system theme takes precedence when enabled and a console tab is active.
            if self.dynamic_emulator
                && let Some(folder) = active_system_folder
                && let Some(pal) = emulator_theme_by_folder(folder)
            {
                pal.theme(dark)
            } else if let Some(id) = self.emulator.as_deref()
                && let Some(pal) = emulator_theme_by_id(id)
            {
                pal.theme(dark)
            } else {
                style_base_theme(self.style, dark)
            }
        };
        resolved.style = self.style;
        resolved.ambient_hero = self.ambient_hero;
        apply_style_geometry(&mut resolved);
        resolved
    }
}

/// Applies signature corner radii and typography faces for `theme.style` without altering the
/// resolved colour palette (so Dark, Light, Custom, and all 21 Emulator themes work with every
/// interface style).
fn apply_style_geometry(theme: &mut Theme) {
    match theme.style {
        UiStyle::Deck => {
            theme.sizes.panel_radius = 16.0;
            theme.sizes.radius = 12.0;
            theme.cards.radius = 14.0;
        }
        UiStyle::Kart => {
            theme.sizes.panel_radius = 9.0;
            theme.sizes.radius = 6.0;
            theme.cards.radius = 6.0;
        }
        UiStyle::Folio => {
            theme.sizes.panel_radius = 10.0;
            theme.sizes.radius = 8.0;
            theme.cards.radius = 6.0;
            theme.types.title.face = Face::SerifBold;
            theme.details.name.face = Face::SerifBold;
            theme.cards.big_name.face = Face::SerifBold;
        }
        UiStyle::Forge01 => {
            theme.sizes.panel_radius = 3.0;
            theme.sizes.radius = 3.0;
            theme.cards.radius = 3.0;
            theme.types.hint.face = Face::Mono;
            theme.cards.label.face = Face::MonoBold;
        }
    }
}

/// Returns the signature Dark or Light base palette for each UI style when no static/dynamic
/// emulator theme overrides it.
#[must_use]
fn style_base_theme(style: UiStyle, dark: bool) -> Theme {
    match (style, dark) {
        (UiStyle::Deck, true) => Theme {
            colours: Colours {
                background: Rgba::hex(0x0a0e1a),
                panel: Rgba::hex(0x111728),
                raised: Rgba::hex(0x1b243b),
                high: Rgba::hex(0x2d3b59),
                text: Rgba::hex(0xf1f5fc),
                dim: Rgba::hex(0x94a3bf),
                accent: Rgba::hex(0x38bdf8),
                on_accent: Rgba::hex(0x06121e),
                danger: Rgba::hex(0xf43f5e),
                ..DARK.colours
            },
            ..DARK
        },
        (UiStyle::Deck, false) => Theme {
            colours: Colours {
                background: Rgba::hex(0xeef2f8),
                panel: Rgba::hex(0xffffff),
                raised: Rgba::hex(0xe3eaf5),
                high: Rgba::hex(0xc5d2e6),
                text: Rgba::hex(0x101828),
                dim: Rgba::hex(0x52607a),
                accent: Rgba::hex(0x0284c7),
                on_accent: Rgba::hex(0xffffff),
                danger: Rgba::hex(0xdc2626),
                ..LIGHT.colours
            },
            ..LIGHT
        },
        (UiStyle::Kart, true) => Theme {
            colours: Colours {
                background: Rgba::hex(0x141117),
                panel: Rgba::hex(0x1d1923),
                raised: Rgba::hex(0x272230),
                high: Rgba::hex(0x3d3745),
                text: Rgba::hex(0xf5efe0),
                dim: Rgba::hex(0xb5ad9e),
                accent: Rgba::hex(0xe63946),
                on_accent: Rgba::hex(0xfffaf0),
                danger: Rgba::hex(0xe64545),
                ..DARK.colours
            },
            ..DARK
        },
        (UiStyle::Kart, false) => Theme {
            colours: Colours {
                background: Rgba::hex(0xeae3d2),
                panel: Rgba::hex(0xf6f2e7),
                raised: Rgba::hex(0xe2dac7),
                high: Rgba::hex(0xbfb6a1),
                text: Rgba::hex(0x1b1815),
                dim: Rgba::hex(0x564f45),
                accent: Rgba::hex(0xcf2734),
                on_accent: Rgba::hex(0xffffff),
                danger: Rgba::hex(0xc62828),
                ..LIGHT.colours
            },
            ..LIGHT
        },
        (UiStyle::Folio, true) => Theme {
            colours: Colours {
                background: Rgba::hex(0x0e0f12),
                panel: Rgba::hex(0x15171c),
                raised: Rgba::hex(0x1c1f26),
                high: Rgba::hex(0x31343e),
                text: Rgba::hex(0xefede8),
                dim: Rgba::hex(0xa5a197),
                accent: Rgba::hex(0xd4a359),
                on_accent: Rgba::hex(0x11100d),
                danger: Rgba::hex(0xd4574a),
                ..DARK.colours
            },
            ..DARK
        },
        (UiStyle::Folio, false) => Theme {
            colours: Colours {
                background: Rgba::hex(0xf6f4ef),
                panel: Rgba::hex(0xfbfaf7),
                raised: Rgba::hex(0xece8df),
                high: Rgba::hex(0xd2cbc0),
                text: Rgba::hex(0x191816),
                dim: Rgba::hex(0x5a554c),
                accent: Rgba::hex(0x9f6d24),
                on_accent: Rgba::hex(0xfbfaf7),
                danger: Rgba::hex(0xb53d32),
                ..LIGHT.colours
            },
            ..LIGHT
        },
        (UiStyle::Forge01, true) => Theme {
            colours: Colours {
                background: Rgba::hex(0x0e1014),
                panel: Rgba::hex(0x15181f),
                raised: Rgba::hex(0x1f242e),
                high: Rgba::hex(0x333c4d),
                text: Rgba::hex(0xf0f2f7),
                dim: Rgba::hex(0x8c96ab),
                accent: Rgba::hex(0xff9f1c),
                on_accent: Rgba::hex(0x140e04),
                danger: Rgba::hex(0xf43f5e),
                ..DARK.colours
            },
            ..DARK
        },
        (UiStyle::Forge01, false) => Theme {
            colours: Colours {
                background: Rgba::hex(0xeceae2),
                panel: Rgba::hex(0xf7f5ef),
                raised: Rgba::hex(0xdfdcd2),
                high: Rgba::hex(0xbfbbb0),
                text: Rgba::hex(0x141518),
                dim: Rgba::hex(0x575b66),
                accent: Rgba::hex(0xc96f00),
                on_accent: Rgba::hex(0xffffff),
                danger: Rgba::hex(0xc83737),
                ..LIGHT.colours
            },
            ..LIGHT
        },
    }
}

/// Website-matched emulator theme descriptor keyed directly off the emulator's `<id>-text.svg`
/// logo via [`forge_theme::Look`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmulatorPalette {
    /// Official emulator id (`"nesemu"`, `"snesemu"`, ...).
    pub id: &'static str,
    /// Canonical system folder (`"nes"`, `"snes"`, ...).
    pub folder: &'static str,
    /// Short display label shown in Appearance settings.
    pub label: &'static str,
    /// Bundled copy of `assets/logo/<id>-text.svg` (the single source of truth for colours).
    pub svg: &'static str,
}

impl EmulatorPalette {
    /// Builds either the Dark or Light [`Theme`] for this emulator directly from its `-text.svg`
    /// logo using [`forge_theme::Look`] (parsed once and cached).
    #[must_use]
    pub fn theme(self, dark: bool) -> Theme {
        let Some(look) = cached_look(self.id, self.svg) else {
            return if dark { DARK } else { LIGHT };
        };
        theme_from_palette(self.id, look.palette(dark), dark)
    }
}

fn theme_from_palette(name: &'static str, p: Palette, dark: bool) -> Theme {
    Theme {
        name,
        colours: Colours {
            background: to_rgba(p.background),
            panel: to_rgba(p.panel),
            raised: to_rgba(p.raised),
            high: to_rgba(p.high),
            text: to_rgba(p.text),
            dim: to_rgba(p.dim),
            accent: to_rgba(p.accent),
            on_accent: to_rgba(p.on_accent),
            danger: to_rgba(p.danger),
            shade: if dark { Rgba(0, 0, 0, 165) } else { Rgba(15, 20, 30, 115) },
            all: to_rgba(p.all),
            systems: &SYSTEM_COLOURS,
            stages: DARK.colours.stages,
        },
        ..DARK
    }
}

fn cached_look(id: &str, svg: &str) -> Option<&'static Look> {
    static CACHE: OnceLock<Vec<(&'static str, Option<Look>)>> = OnceLock::new();
    let table =
        CACHE.get_or_init(|| EMULATOR_THEMES.iter().map(|e| (e.id, Look::of(e.svg))).collect());
    if let Some((_, look)) = table.iter().find(|(k, _)| *k == id) {
        return look.as_ref();
    }
    let _ = svg;
    None
}

/// All official emuforge emulators of this build, keyed solely off their `<id>-text.svg` logos via
/// [`forge_theme`].
pub const EMULATOR_THEMES: &[EmulatorPalette] = &[
    EmulatorPalette {
        id: "nesemu",
        folder: "nes",
        label: "NES",
        svg: include_str!("../assets/systems/nesemu-text.svg"),
    },
    EmulatorPalette {
        id: "snesemu",
        folder: "snes",
        label: "SNES",
        svg: include_str!("../assets/systems/snesemu-text.svg"),
    },
    EmulatorPalette {
        id: "mdemu",
        folder: "md",
        label: "Mega Drive",
        svg: include_str!("../assets/systems/mdemu-text.svg"),
    },
    EmulatorPalette {
        id: "n64emu",
        folder: "n64",
        label: "N64",
        svg: include_str!("../assets/systems/n64emu-text.svg"),
    },
    EmulatorPalette {
        id: "xbemu",
        folder: "xbox",
        label: "Xbox",
        svg: include_str!("../assets/systems/xbemu-text.svg"),
    },
    EmulatorPalette {
        id: "ps1emu",
        folder: "psx",
        label: "PlayStation",
        svg: include_str!("../assets/systems/ps1emu-text.svg"),
    },
    EmulatorPalette {
        id: "ps2emu",
        folder: "ps2",
        label: "PlayStation 2",
        svg: include_str!("../assets/systems/ps2emu-text.svg"),
    },
    EmulatorPalette {
        id: "dcemu",
        folder: "dc",
        label: "Dreamcast",
        svg: include_str!("../assets/systems/dcemu-text.svg"),
    },
    EmulatorPalette {
        id: "gcemu",
        folder: "gc",
        label: "GameCube",
        svg: include_str!("../assets/systems/gcemu-text.svg"),
    },
    EmulatorPalette {
        id: "gbemu",
        folder: "gb",
        label: "Game Boy",
        svg: include_str!("../assets/systems/gbemu-text.svg"),
    },
    EmulatorPalette {
        id: "gbaemu",
        folder: "gba",
        label: "GBA",
        svg: include_str!("../assets/systems/gbaemu-text.svg"),
    },
    EmulatorPalette {
        id: "dsemu",
        folder: "nds",
        label: "Nintendo DS",
        svg: include_str!("../assets/systems/dsemu-text.svg"),
    },
    EmulatorPalette {
        id: "msemu",
        folder: "sms",
        label: "Master System",
        svg: include_str!("../assets/systems/msemu-text.svg"),
    },
    EmulatorPalette {
        id: "sgemu",
        folder: "sg1000",
        label: "SG-1000",
        svg: include_str!("../assets/systems/sgemu-text.svg"),
    },
    EmulatorPalette {
        id: "pcemu",
        folder: "pcengine",
        label: "PC Engine",
        svg: include_str!("../assets/systems/pcemu-text.svg"),
    },
    EmulatorPalette {
        id: "ngemu",
        folder: "neogeo",
        label: "Neo Geo",
        svg: include_str!("../assets/systems/ngemu-text.svg"),
    },
    EmulatorPalette {
        id: "ngpemu",
        folder: "ngp",
        label: "Neo Geo Pocket",
        svg: include_str!("../assets/systems/ngpemu-text.svg"),
    },
    EmulatorPalette {
        id: "wsemu",
        folder: "wonderswan",
        label: "WonderSwan",
        svg: include_str!("../assets/systems/wsemu-text.svg"),
    },
    EmulatorPalette {
        id: "lynxemu",
        folder: "lynx",
        label: "Atari Lynx",
        svg: include_str!("../assets/systems/lynxemu-text.svg"),
    },
    EmulatorPalette {
        id: "at00emu",
        folder: "atari2600",
        label: "Atari 2600",
        svg: include_str!("../assets/systems/at00emu-text.svg"),
    },
    EmulatorPalette {
        id: "cvemu",
        folder: "colecovision",
        label: "ColecoVision",
        svg: include_str!("../assets/systems/cvemu-text.svg"),
    },
    EmulatorPalette {
        id: "ivemu",
        folder: "intellivision",
        label: "Intellivision",
        svg: include_str!("../assets/systems/ivemu-text.svg"),
    },
    EmulatorPalette {
        id: "odemu",
        folder: "odyssey2",
        label: "Odyssey 2",
        svg: include_str!("../assets/systems/odemu-text.svg"),
    },
    EmulatorPalette {
        id: "vexemu",
        folder: "vectrex",
        label: "Vectrex",
        svg: include_str!("../assets/systems/vexemu-text.svg"),
    },
    EmulatorPalette {
        id: "cabemu",
        folder: "arcade",
        label: "Arcade",
        svg: include_str!("../assets/systems/cabemu-text.svg"),
    },
    EmulatorPalette {
        id: "nx2emu",
        folder: "nx2",
        label: "Switch 2",
        svg: include_str!("../assets/systems/nx2emu-text.svg"),
    },
];

/// Looks up an emulator palette by emulator id (`"nesemu"`, `"xbemu"`, etc.).
#[must_use]
pub fn emulator_theme_by_id(id: &str) -> Option<&'static EmulatorPalette> {
    let key = id.trim().to_ascii_lowercase();
    EMULATOR_THEMES.iter().find(|p| p.id == key || p.folder == key)
}

/// Looks up an emulator palette by canonical system folder (`"nes"`, `"xbox"`, etc.).
#[must_use]
pub fn emulator_theme_by_folder(folder: &str) -> Option<&'static EmulatorPalette> {
    let key = folder.trim().to_ascii_lowercase();
    EMULATOR_THEMES.iter().find(|p| p.folder == key || p.id == key)
}

/// Formats `Rgba` as `#RRGGBB`.
#[must_use]
pub fn format_hex(c: Rgba) -> String {
    to_colour(c).format_hex()
}

/// Parses `#RRGGBB` or `RRGGBB` into an opaque [`Rgba`].
#[must_use]
pub fn parse_hex(text: &str) -> Option<Rgba> {
    Colour::parse_hex(text).map(to_rgba)
}

/// Converts RGB (`0..=255`) to HSV `(hue 0..360, sat 0..=1, val 0..=1)`.
#[must_use]
pub fn rgb_to_hsv(c: Rgba) -> (f32, f32, f32) {
    to_colour(c).to_hsv()
}

/// Converts HSV `(hue 0..360, sat 0..=1, val 0..=1)` to an opaque [`Rgba`].
#[must_use]
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Rgba {
    to_rgba(Colour::from_hsv(h, s, v))
}

fn mix(a: Rgba, b: Rgba, part: f64) -> Rgba {
    to_rgba(to_colour(a).mix(to_colour(b), part))
}

fn luminance(c: Rgba) -> f64 {
    to_colour(c).luminance()
}

#[cfg(test)]
fn contrast(a: Rgba, b: Rgba) -> f64 {
    to_colour(a).contrast(to_colour(b))
}

fn best_ink_on(bg: Rgba) -> Rgba {
    to_rgba(to_colour(bg).best_ink_on())
}

/// The systems' colours of [`DARK`].
const SYSTEM_COLOURS: [Rgba; 7] = [
    Rgba::hex(0xd8473f),
    Rgba::hex(0xdf8234),
    Rgba::hex(0x3096c8),
    Rgba::hex(0x8a6ee0),
    Rgba::hex(0x3584e4),
    Rgba::hex(0x2fae66),
    Rgba::hex(0x7cc33a),
];

/// **Emuforge Dark**: default dark slate theme.
pub const DARK: Theme = Theme {
    name: "dark",
    style: UiStyle::Deck,
    ambient_hero: true,
    colours: Colours {
        background: Rgba::hex(0x0f1216),
        panel: Rgba::hex(0x171c23),
        raised: Rgba::hex(0x232a34),
        high: Rgba::hex(0x33404f),
        text: Rgba::hex(0xe9edf2),
        dim: Rgba::hex(0x8d97a5),
        accent: Rgba::hex(0x3f86ff),
        on_accent: Rgba::hex(0xffffff),
        danger: Rgba::hex(0xd8473f),
        shade: Rgba(0, 0, 0, 150),
        all: Rgba::hex(0x55606e),
        systems: &SYSTEM_COLOURS,
        stages: [
            Rgba::hex(0x6b7380),
            Rgba::hex(0xf97316),
            Rgba::hex(0xf59e0b),
            Rgba::hex(0x38bdf8),
            Rgba::hex(0x22c55e),
        ],
    },
    types: Types {
        title: Type { size: 28.0, face: Face::Bold },
        heading: Type { size: 22.0, face: Face::Bold },
        row: Type { size: 20.0, face: Face::Regular },
        detail: Type { size: 15.0, face: Face::Regular },
        button: Type { size: 16.0, face: Face::Bold },
        hint: Type { size: 15.0, face: Face::Regular },
    },
    sizes: Sizes {
        design: (960.0, 720.0),
        smallest: 0.6,
        top_bar: 64.0,
        bottom_bar: 44.0,
        row: 58.0,
        gap: 16.0,
        panel_radius: 14.0,
        radius: 10.0,
        line: 2.0,
    },
    places: Places { list: 0.42, column: 900.0, slots: 5, menu: 560.0 },
    cards: Cards {
        radius: 12.0,
        band: 6.0,
        tint: 48,
        name: Type { size: 17.0, face: Face::Bold },
        big_name: Type { size: 34.0, face: Face::Bold },
        icon: (26.0, 40.0),
        tile_width: 180.0,
        tile_shape: 1.3,
        tile_name: Type { size: 14.0, face: Face::Bold },
        label: Type { size: 12.0, face: Face::Bold },
    },
    details: Details {
        card: 0.42,
        name: Type { size: 28.0, face: Face::Bold },
        fact: Type { size: 16.0, face: Face::Regular },
        label_width: 110.0,
        line: 26.0,
        description: Type { size: 15.0, face: Face::Regular },
        description_lines: 5,
        credit: Type { size: 12.0, face: Face::Regular },
    },
};

/// **Emuforge Light**: clean daylight palette.
pub const LIGHT: Theme = Theme {
    name: "light",
    colours: Colours {
        background: Rgba::hex(0xeef1f5),
        panel: Rgba::hex(0xffffff),
        raised: Rgba::hex(0xe2e7ee),
        high: Rgba::hex(0xc9d3e0),
        text: Rgba::hex(0x161b24),
        dim: Rgba::hex(0x5b6677),
        accent: Rgba::hex(0x2563eb),
        on_accent: Rgba::hex(0xffffff),
        danger: Rgba::hex(0xc83737),
        shade: Rgba(15, 20, 30, 115),
        all: Rgba::hex(0x526072),
        systems: &SYSTEM_COLOURS,
        stages: DARK.colours.stages,
    },
    ..DARK
};

/// The default theme.
pub const THEME: &Theme = &DARK;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_are_their_size_at_the_design_and_never_too_small() {
        assert_eq!(DARK.unit((960.0, 720.0)), 1.0);
        assert_eq!(DARK.unit((1920.0, 1080.0)), 1.5);
        assert_eq!(DARK.unit((100.0, 100.0)), DARK.sizes.smallest);
        assert_eq!(DARK.colours.system(7), DARK.colours.system(0));
    }

    #[test]
    fn all_emulator_themes_stay_readable_in_dark_and_light() {
        assert_eq!(EMULATOR_THEMES.len(), crate::cores::CATALOG.len());
        for pal in EMULATOR_THEMES {
            assert!(
                Look::of(pal.svg).is_some(),
                "{}: bundled -text.svg must parse via forge_theme::Look::of",
                pal.id
            );
            for dark in [true, false] {
                let t = pal.theme(dark);
                let c = t.colours;
                assert!(
                    contrast(c.text, c.panel) >= 7.0,
                    "{} dark={dark}: text contrast too low",
                    pal.id
                );
                assert!(
                    contrast(c.dim, c.panel) >= 4.5,
                    "{} dark={dark}: dim contrast too low",
                    pal.id
                );
                assert!(
                    contrast(c.on_accent, c.accent) >= 4.5,
                    "{} dark={dark}: on_accent contrast too low",
                    pal.id
                );
            }
        }
    }

    #[test]
    fn mode_resolution_honors_os_default_and_custom_hard_override() {
        let mut spec = ThemeSpec::default();
        assert_eq!(spec.effective_mode(Some(false)), ThemeMode::Light);
        assert_eq!(spec.effective_mode(Some(true)), ThemeMode::Dark);
        assert_eq!(spec.resolve(Some(false), None).name, "light");

        // Dynamic emulator theme switches live when enabled and not in Custom mode.
        spec.dynamic_emulator = true;
        assert_eq!(spec.resolve(Some(true), Some("xbox")).name, "xbemu");
        assert_eq!(spec.resolve(Some(false), Some("nes")).name, "nesemu");

        // Custom mode is a hard override over both static and dynamic emulator themes.
        spec.mode = Some(ThemeMode::Custom);
        spec.emulator = Some("snesemu".into());
        assert_eq!(spec.resolve(Some(true), Some("xbox")).name, "custom");
    }

    #[test]
    fn hsv_and_hex_round_trip() {
        for hex in ["#ff2a36", "#8ce61c", "#3f86ff", "#171c23", "#ffffff", "#000000"] {
            let rgb = parse_hex(hex).unwrap();
            assert_eq!(format_hex(rgb), hex);
            let (h, s, v) = rgb_to_hsv(rgb);
            let back = hsv_to_rgb(h, s, v);
            assert!((i16::from(rgb.0) - i16::from(back.0)).abs() <= 1);
            assert!((i16::from(rgb.1) - i16::from(back.1)).abs() <= 1);
            assert!((i16::from(rgb.2) - i16::from(back.2)).abs() <= 1);
        }
    }
}
