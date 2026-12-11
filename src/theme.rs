//! **How the front end looks**, as data that its screens read: the colours, the sizes of things
//! and of text, the faces of text, and where things go. A screen draws what it shows with a
//! [`Theme`], and keeps what it shows (games, settings, folders) apart from how it is drawn, so
//! that another layout can draw the same things, and a theme can be chosen later.
//!
//! Sizes are in the pixels of a window 960 by 720 ([`Sizes::design`]): a screen multiplies them by
//! [`Theme::unit`] for the window that it has.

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

/// Built-in color schemes selectable from Appearance settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorScheme {
    /// Balanced slate dark (default).
    #[default]
    Dark,
    /// Deep OLED pitch black with high-contrast panels.
    Oled,
    /// Cool midnight navy with crisp cyan accents.
    Midnight,
    /// Clean daylight light theme.
    Light,
}

impl ColorScheme {
    /// All built-in schemes in cycling order.
    pub const ALL: [Self; 4] = [Self::Dark, Self::Oled, Self::Midnight, Self::Light];

    /// Identifier stored in `settings.txt`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Oled => "oled",
            Self::Midnight => "midnight",
            Self::Light => "light",
        }
    }

    /// Display label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Emuforge Dark",
            Self::Oled => "OLED Pitch",
            Self::Midnight => "Midnight Navy",
            Self::Light => "Slate Light",
        }
    }

    /// Parses from `settings.txt`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dark" => Some(Self::Dark),
            "oled" => Some(Self::Oled),
            "midnight" => Some(Self::Midnight),
            "light" => Some(Self::Light),
            _ => None,
        }
    }

    /// The next or previous scheme.
    pub fn step(self, by: isize) -> Self {
        let at = Self::ALL.iter().position(|&s| s == self).unwrap_or(0) as isize;
        Self::ALL[(at + by).rem_euclid(Self::ALL.len() as isize) as usize]
    }

    /// Returns the static [`Theme`] for this scheme.
    pub fn theme(self) -> &'static Theme {
        match self {
            Self::Dark => &DARK,
            Self::Oled => &OLED,
            Self::Midnight => &MIDNIGHT,
            Self::Light => &LIGHT,
        }
    }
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

/// **The first theme**: dark, for a room with a television as for a desk.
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

/// **OLED Pitch**: true black background with crisp dark-graphite surfaces.
pub const OLED: Theme = Theme {
    name: "oled",
    colours: Colours {
        background: Rgba::hex(0x000000),
        panel: Rgba::hex(0x0e1116),
        raised: Rgba::hex(0x1a2029),
        high: Rgba::hex(0x2a3545),
        text: Rgba::hex(0xf2f5f9),
        dim: Rgba::hex(0x8893a3),
        accent: Rgba::hex(0x4b92ff),
        on_accent: Rgba::hex(0xffffff),
        danger: Rgba::hex(0xe04f47),
        shade: Rgba(0, 0, 0, 175),
        all: Rgba::hex(0x495363),
        systems: &SYSTEM_COLOURS,
        stages: DARK.colours.stages,
    },
    ..DARK
};

/// **Midnight Navy**: deep indigo slate with cool sky accents.
pub const MIDNIGHT: Theme = Theme {
    name: "midnight",
    colours: Colours {
        background: Rgba::hex(0x0b1020),
        panel: Rgba::hex(0x121a30),
        raised: Rgba::hex(0x1b2644),
        high: Rgba::hex(0x2a3a63),
        text: Rgba::hex(0xedf2ff),
        dim: Rgba::hex(0x8c9cc0),
        accent: Rgba::hex(0x38bdf8),
        on_accent: Rgba::hex(0x09111f),
        danger: Rgba::hex(0xe55353),
        shade: Rgba(4, 8, 18, 170),
        all: Rgba::hex(0x4f618a),
        systems: &SYSTEM_COLOURS,
        stages: DARK.colours.stages,
    },
    ..DARK
};

/// **Slate Light**: clean daylight palette for desktop browsing.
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
}
