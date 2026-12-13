//! **How the front end looks**, as data that its screens read: the colours, the sizes of things
//! and of text, the faces of text, and where things go.
//!
//! Supports:
//! - Automatic OS dark/light detection on initial launch with explicit user override (`Dark`,
//!   `Light`, or `Custom` hard override).
//! - All 20 official emuforge emulator color schemes derived from their website logo palettes,
//!   automatically adapted to the active `Dark` or `Light` mode with WCAG AA contrast.
//! - Optional live dynamic theming ("Use emulator theme when selected", off by default) that
//!   adapts the UI to the currently selected console tab on the Home screen.
//! - Full user-editable `CustomTheme` with HSV color-wheel helpers for every UI color slot.

use crate::draw::{Face, Rgba};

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
    /// How wide a dialog is, as a share of the window, and at least how wide, in the design's
    /// pixels.
    pub dialog: (f32, f32),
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

/// **A theme**: everything that says how the front end looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Its name, as a setting would have it.
    pub name: &'static str,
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
/// - `Dark` and `Light` set the base polarity for both the default emuforge theme and all 20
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
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Custom => "Custom",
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
    pub const fn label(self) -> &'static str {
        match self {
            Self::Background => "Background",
            Self::Panel => "Panels",
            Self::Raised => "Buttons",
            Self::High => "Borders",
            Self::Text => "Text",
            Self::Dim => "Muted Text",
            Self::Accent => "Accent",
            Self::OnAccent => "Accent Text",
            Self::Danger => "Danger",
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThemeSpec {
    /// Explicit base mode override (`None` = automatically follow OS dark/light on landing).
    pub mode: Option<ThemeMode>,
    /// Optional static emulator theme id (`"nesemu"`, `"xbemu"`, etc.).
    pub emulator: Option<String>,
    /// When `true` (default `false`), selecting a system tab on Home switches to its theme live.
    pub dynamic_emulator: bool,
    /// User-defined colors applied when [`ThemeMode::Custom`] is selected (hard override).
    pub custom: CustomTheme,
}

impl ThemeSpec {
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
        if mode == ThemeMode::Custom {
            return self.custom.to_theme();
        }
        let dark = mode == ThemeMode::Dark;
        // Dynamic per-system theme takes precedence when enabled and a specific console tab is active.
        if self.dynamic_emulator
            && let Some(folder) = active_system_folder
            && let Some(pal) = emulator_theme_by_folder(folder)
        {
            return pal.theme(dark);
        }
        if let Some(id) = self.emulator.as_deref()
            && let Some(pal) = emulator_theme_by_id(id)
        {
            return pal.theme(dark);
        }
        if dark { DARK } else { LIGHT }
    }
}

/// Website-matched color palette for one official emuforge emulator (from its `<id>-text.svg` logo).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmulatorPalette {
    /// Official emulator id (`"nesemu"`, `"snesemu"`, ...).
    pub id: &'static str,
    /// Canonical system folder (`"nes"`, `"snes"`, ...).
    pub folder: &'static str,
    /// Short display label shown in Appearance settings.
    pub label: &'static str,
    /// Dark logo panel color (`--bg` on emuforge.org).
    pub ground: Rgba,
    /// Logo `emu` ink color (`--ink` on emuforge.org).
    pub ink: Rgba,
    /// Primary console letter color.
    pub main: Rgba,
    /// Secondary trim/panel color.
    pub edge: Rgba,
    /// Most saturated highlight / LED / button accent color.
    pub hot: Rgba,
}

impl EmulatorPalette {
    /// Builds either the Dark or Light [`Theme`] for this emulator with WCAG AA text readability.
    #[must_use]
    pub fn theme(self, dark: bool) -> Theme {
        if dark { self.dark_theme() } else { self.light_theme() }
    }

    fn dark_theme(self) -> Theme {
        let bg = self.ground;
        let ink = self.ink;
        let panel = mix(mix(bg, ink, 0.06), self.edge, 0.08);
        let raised = mix(mix(bg, ink, 0.12), self.edge, 0.14);
        let raw_high = mix(bg, self.edge, 0.44);
        let high = if contrast(raw_high, panel) < 1.35 { mix(panel, ink, 0.22) } else { raw_high };
        let dim = ensure_readable(mix(bg, ink, 0.65), panel, ink, 4.5);
        // Pick the strongest vibrant console accent (matching website's `--hot` / `--main`).
        let base_accent =
            if strength(self.hot) >= strength(self.main) { self.hot } else { self.main };
        let accent = ensure_readable(base_accent, panel, ink, 3.8);
        let on_accent = best_ink_on(accent);
        let all = mix(panel, ink, 0.34);
        Theme {
            name: self.id,
            colours: Colours {
                background: bg,
                panel,
                raised,
                high,
                text: ink,
                dim,
                accent,
                on_accent,
                danger: Rgba::hex(0xe04f47),
                shade: Rgba(0, 0, 0, 165),
                all,
                systems: &SYSTEM_COLOURS,
                stages: DARK.colours.stages,
            },
            ..DARK
        }
    }

    fn light_theme(self) -> Theme {
        let base_accent =
            if strength(self.hot) >= strength(self.main) { self.hot } else { self.main };
        // Subtly tint daylight surfaces with the emulator's signature color so each console feels
        // distinct while keeping clean daylight contrast.
        let bg = mix(Rgba::hex(0xf2f4f8), base_accent, 0.06);
        let panel = mix(Rgba::hex(0xffffff), base_accent, 0.02);
        let raised = mix(Rgba::hex(0xe4e9f0), base_accent, 0.10);
        let high = mix(Rgba::hex(0xc6d0de), base_accent, 0.22);
        let dark_ink = mix(Rgba::hex(0x141923), self.ground, 0.35);
        let dim =
            ensure_readable(mix(Rgba::hex(0x525e70), self.ground, 0.20), panel, dark_ink, 4.6);
        let accent = ensure_readable(base_accent, panel, dark_ink, 4.5);
        let on_accent = best_ink_on(accent);
        let all = mix(Rgba::hex(0x526072), accent, 0.16);
        Theme {
            name: self.id,
            colours: Colours {
                background: bg,
                panel,
                raised,
                high,
                text: dark_ink,
                dim,
                accent,
                on_accent,
                danger: Rgba::hex(0xc83737),
                shade: Rgba(15, 20, 30, 115),
                all,
                systems: &SYSTEM_COLOURS,
                stages: DARK.colours.stages,
            },
            ..DARK
        }
    }
}

/// All 20 official emuforge emulator color palettes (matching `emuforge.org` logo stylesheets).
pub const EMULATOR_THEMES: &[EmulatorPalette] = &[
    EmulatorPalette {
        id: "nesemu",
        folder: "nes",
        label: "NES",
        ground: Rgba::hex(0x08080a),
        ink: Rgba::hex(0xf3f1ec),
        main: Rgba::hex(0xd2d0cb),
        edge: Rgba::hex(0x7c7a86),
        hot: Rgba::hex(0xff2a36),
    },
    EmulatorPalette {
        id: "snesemu",
        folder: "snes",
        label: "SNES",
        ground: Rgba::hex(0x08080c),
        ink: Rgba::hex(0xf3f1f6),
        main: Rgba::hex(0xcdc8dc),
        edge: Rgba::hex(0x8b86a3),
        hot: Rgba::hex(0x7347e6),
    },
    EmulatorPalette {
        id: "mdemu",
        folder: "md",
        label: "Mega Drive",
        ground: Rgba::hex(0x050708),
        ink: Rgba::hex(0xf6f0ea),
        main: Rgba::hex(0x9aa3b4),
        edge: Rgba::hex(0x41606f),
        hot: Rgba::hex(0x4a82b5),
    },
    EmulatorPalette {
        id: "n64emu",
        folder: "n64",
        label: "N64",
        ground: Rgba::hex(0x08090b),
        ink: Rgba::hex(0xf1f2f4),
        main: Rgba::hex(0x5c606c),
        edge: Rgba::hex(0xdadde2),
        hot: Rgba::hex(0xf0303a),
    },
    EmulatorPalette {
        id: "xbemu",
        folder: "xbox",
        label: "Xbox",
        ground: Rgba::hex(0x050705),
        ink: Rgba::hex(0xeef5e8),
        main: Rgba::hex(0x8ce61c),
        edge: Rgba::hex(0x3a6e18),
        hot: Rgba::hex(0x8ce61c),
    },
    EmulatorPalette {
        id: "gbemu",
        folder: "gb",
        label: "Game Boy",
        ground: Rgba::hex(0x0c0c0e),
        ink: Rgba::hex(0xf1f0f2),
        main: Rgba::hex(0xcbc6cb),
        edge: Rgba::hex(0x2c3618),
        hot: Rgba::hex(0x9ca04c),
    },
    EmulatorPalette {
        id: "gbaemu",
        folder: "gba",
        label: "GBA",
        ground: Rgba::hex(0x090913),
        ink: Rgba::hex(0xf0eff8),
        main: Rgba::hex(0x5950b8),
        edge: Rgba::hex(0xd4d5e3),
        hot: Rgba::hex(0x6d63d6),
    },
    EmulatorPalette {
        id: "dsemu",
        folder: "nds",
        label: "Nintendo DS",
        ground: Rgba::hex(0x090b0e),
        ink: Rgba::hex(0xf0f4f8),
        main: Rgba::hex(0xc6e2f7),
        edge: Rgba::hex(0x6b8da8),
        hot: Rgba::hex(0x2fd45b),
    },
    EmulatorPalette {
        id: "msemu",
        folder: "sms",
        label: "Master System",
        ground: Rgba::hex(0x0c0a0a),
        ink: Rgba::hex(0xf3efec),
        main: Rgba::hex(0xb04533),
        edge: Rgba::hex(0x6c2f24),
        hot: Rgba::hex(0xd4523b),
    },
    EmulatorPalette {
        id: "sgemu",
        folder: "sg1000",
        label: "SG-1000",
        ground: Rgba::hex(0x08090d),
        ink: Rgba::hex(0xf1f2f5),
        main: Rgba::hex(0x0a52b6),
        edge: Rgba::hex(0xd5d8df),
        hot: Rgba::hex(0xf0441e),
    },
    EmulatorPalette {
        id: "pcemu",
        folder: "pcengine",
        label: "PC Engine",
        ground: Rgba::hex(0x0b0b0c),
        ink: Rgba::hex(0xf2f2f0),
        main: Rgba::hex(0xd9262b),
        edge: Rgba::hex(0x5d5d60),
        hot: Rgba::hex(0xd9262b),
    },
    EmulatorPalette {
        id: "ngemu",
        folder: "neogeo",
        label: "Neo Geo",
        ground: Rgba::hex(0x08090c),
        ink: Rgba::hex(0xf4f1ea),
        main: Rgba::hex(0xecc044),
        edge: Rgba::hex(0x484f63),
        hot: Rgba::hex(0xecc044),
    },
    EmulatorPalette {
        id: "ngpemu",
        folder: "ngp",
        label: "Neo Geo Pocket",
        ground: Rgba::hex(0x080b10),
        ink: Rgba::hex(0xeef3f8),
        main: Rgba::hex(0x6b98c4),
        edge: Rgba::hex(0x171f2a),
        hot: Rgba::hex(0xe84a3c),
    },
    EmulatorPalette {
        id: "wsemu",
        folder: "wonderswan",
        label: "WonderSwan",
        ground: Rgba::hex(0x070b0f),
        ink: Rgba::hex(0xedf4f7),
        main: Rgba::hex(0x30b2d8),
        edge: Rgba::hex(0x15212c),
        hot: Rgba::hex(0x75eaff),
    },
    EmulatorPalette {
        id: "lynxemu",
        folder: "lynx",
        label: "Atari Lynx",
        ground: Rgba::hex(0x090a0c),
        ink: Rgba::hex(0xf2efea),
        main: Rgba::hex(0x727a85),
        edge: Rgba::hex(0x262b32),
        hot: Rgba::hex(0xf7941d),
    },
    EmulatorPalette {
        id: "at00emu",
        folder: "atari2600",
        label: "Atari 2600",
        ground: Rgba::hex(0x0b0a09),
        ink: Rgba::hex(0xf3f0ec),
        main: Rgba::hex(0xeb7a23),
        edge: Rgba::hex(0x262422),
        hot: Rgba::hex(0xe8441b),
    },
    EmulatorPalette {
        id: "cvemu",
        folder: "colecovision",
        label: "ColecoVision",
        ground: Rgba::hex(0x0a0a0b),
        ink: Rgba::hex(0xf1f1f3),
        main: Rgba::hex(0x7e8288),
        edge: Rgba::hex(0xd6d8db),
        hot: Rgba::hex(0xe53935),
    },
    EmulatorPalette {
        id: "ivemu",
        folder: "intellivision",
        label: "Intellivision",
        ground: Rgba::hex(0x0d0b09),
        ink: Rgba::hex(0xf3f0ea),
        main: Rgba::hex(0xc9b07e),
        edge: Rgba::hex(0x3b2b23),
        hot: Rgba::hex(0xc9b07e),
    },
    EmulatorPalette {
        id: "odemu",
        folder: "odyssey2",
        label: "Odyssey 2",
        ground: Rgba::hex(0x0a0a0b),
        ink: Rgba::hex(0xf1f1f3),
        main: Rgba::hex(0xd8332b),
        edge: Rgba::hex(0x242327),
        hot: Rgba::hex(0xd8332b),
    },
    EmulatorPalette {
        id: "vexemu",
        folder: "vectrex",
        label: "Vectrex",
        ground: Rgba::hex(0x080b12),
        ink: Rgba::hex(0xedf4fb),
        main: Rgba::hex(0x1e66cf),
        edge: Rgba::hex(0x364052),
        hot: Rgba::hex(0x3b8dff),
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
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

/// Parses `#RRGGBB` or `RRGGBB` into an opaque [`Rgba`].
#[must_use]
pub fn parse_hex(text: &str) -> Option<Rgba> {
    let hex = text.trim().strip_prefix('#').unwrap_or(text.trim());
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let val = u32::from_str_radix(hex, 16).ok()?;
    Some(Rgba::hex(val))
}

/// Converts RGB (`0..=255`) to HSV `(hue 0..360, sat 0..=1, val 0..=1)`.
#[must_use]
pub fn rgb_to_hsv(c: Rgba) -> (f32, f32, f32) {
    let r = f32::from(c.0) / 255.0;
    let g = f32::from(c.1) / 255.0;
    let b = f32::from(c.2) / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= 1e-6 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    (h, s, max)
}

/// Converts HSV `(hue 0..360, sat 0..=1, val 0..=1)` to an opaque [`Rgba`].
#[must_use]
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> Rgba {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    Rgba(
        ((r + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        255,
    )
}

fn mix(a: Rgba, b: Rgba, part: f64) -> Rgba {
    let lerp = |x: u8, y: u8| {
        f64::from(x).mul_add(1.0 - part, f64::from(y) * part).round().clamp(0.0, 255.0) as u8
    };
    Rgba(lerp(a.0, b.0), lerp(a.1, b.1), lerp(a.2, b.2), 255)
}

fn luminance(c: Rgba) -> f64 {
    let ch = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(c.0) + 0.7152 * ch(c.1) + 0.0722 * ch(c.2)
}

fn contrast(a: Rgba, b: Rgba) -> f64 {
    let (la, lb) = (luminance(a) + 0.05, luminance(b) + 0.05);
    la.max(lb) / la.min(lb)
}

fn strength(c: Rgba) -> u8 {
    c.0.max(c.1).max(c.2) - c.0.min(c.1).min(c.2)
}

fn ensure_readable(c: Rgba, ground: Rgba, toward: Rgba, min_ratio: f64) -> Rgba {
    for step in 0..=16 {
        let cand = mix(c, toward, f64::from(step) / 16.0);
        if contrast(cand, ground) >= min_ratio {
            return cand;
        }
    }
    toward
}

fn best_ink_on(bg: Rgba) -> Rgba {
    let dark = Rgba::hex(0x05070a);
    let light = Rgba::hex(0xffffff);
    if contrast(light, bg) >= contrast(dark, bg) { light } else { dark }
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
            Rgba::hex(0xa8742a),
            Rgba::hex(0xb58f1c),
            Rgba::hex(0x2f8f50),
            Rgba::hex(0x2a7fc4),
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
    places: Places { list: 0.42, dialog: (0.6, 480.0), column: 900.0, slots: 5, menu: 560.0 },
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
    fn all_twenty_emulator_themes_stay_readable_in_dark_and_light() {
        assert_eq!(EMULATOR_THEMES.len(), 20);
        for pal in EMULATOR_THEMES {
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
