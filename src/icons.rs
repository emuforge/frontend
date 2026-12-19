//! **Built-in UI icons and gamepad prompt glyphs**, rendered directly through `ab_glyph` via
//! [`crate::draw::Face::Icons`] (Phosphor Icons, MIT) and [`crate::draw::Face::Prompts`]
//! (PromptFont by Yukari "Shinmera" Hafner, SIL OFL 1.1).

/// Phosphor Icons Regular codepoints (`Face::Icons`).
pub mod ui {
    /// Folder icon.
    pub const FOLDER: &str = "\u{e24a}";
    /// Open folder icon.
    pub const FOLDER_OPEN: &str = "\u{e256}";
    /// Game controller icon.
    pub const CONTROLLER: &str = "\u{e26e}";
    /// Settings gear icon.
    pub const GEAR: &str = "\u{e270}";
    /// Speaker icon.
    pub const SPEAKER: &str = "\u{e44a}";
    /// Sliders icon.
    pub const SLIDERS: &str = "\u{e434}";
    /// Search magnifying glass icon.
    pub const SEARCH: &str = "\u{e30c}";
    /// Cloud download / scrape icon.
    pub const CLOUD_DOWN: &str = "\u{e1ac}";
    /// Database icon.
    pub const DATABASE: &str = "\u{e1de}";
    /// Disc icon.
    pub const DISC: &str = "\u{e564}";
    /// Globe / region icon.
    pub const GLOBE: &str = "\u{e288}";
    /// Key / credentials icon.
    pub const KEY: &str = "\u{e2d6}";
    /// Palette / appearance icon.
    pub const PALETTE: &str = "\u{e6c8}";
    /// Monitor / display icon.
    pub const MONITOR: &str = "\u{e32e}";
    /// CPU / cores icon.
    pub const CPU: &str = "\u{e610}";
    /// Info icon.
    pub const INFO: &str = "\u{e2ce}";
    /// Pencil / edit icon.
    pub const EDIT: &str = "\u{e3b4}";
    /// Refresh / re-scan icon.
    pub const REFRESH: &str = "\u{e094}";
    /// Trash / remove icon.
    pub const TRASH: &str = "\u{e4a6}";
    /// Checkmark icon.
    pub const CHECK: &str = "\u{e182}";
    /// Checkmark in circle icon.
    pub const CHECK_CIRCLE: &str = "\u{e184}";
    /// Warning triangle icon.
    pub const WARNING: &str = "\u{e4e0}";
    /// Close X icon.
    pub const CLOSE: &str = "\u{e4f6}";
    /// Plus icon.
    pub const PLUS: &str = "\u{e3d4}";
    /// Right caret icon.
    pub const CARET_RIGHT: &str = "\u{e13a}";
    /// Left caret icon.
    pub const CARET_LEFT: &str = "\u{e138}";
    /// List view icon.
    pub const LIST: &str = "\u{e2f0}";
    /// Grid / tiles view icon.
    pub const GRID: &str = "\u{e464}";
    /// Showcase / hero view icon.
    pub const IMAGE: &str = "\u{e2ca}";
    /// Compact table view icon.
    pub const TABLE: &str = "\u{e476}";
    /// Play triangle icon.
    pub const PLAY: &str = "\u{e3d0}";
    /// Plug / connected icon.
    pub const PLUG: &str = "\u{e946}";
    /// Keyboard icon.
    pub const KEYBOARD: &str = "\u{e2d8}";
    /// Eye / reveal secret icon.
    pub const EYE: &str = "\u{e220}";
    /// Eye slash / hide secret icon.
    pub const EYE_SLASH: &str = "\u{e224}";
    /// Back arrow icon.
    pub const ARROW_LEFT: &str = "\u{e058}";
    /// Sparkle / auto-map icon.
    pub const SPARKLE: &str = "\u{e6a2}";
    /// Link / account linked icon.
    pub const LINK: &str = "\u{e2e2}";
    /// Three dots / menu icon.
    pub const DOTS: &str = "\u{e1fe}";
    /// Enter fullscreen icon (corners-out).
    pub const FULLSCREEN: &str = "\u{e1d0}";
    /// Exit fullscreen icon (corners-in).
    pub const EXIT_FULLSCREEN: &str = "\u{e1ce}";
    /// Clipboard paste icon.
    pub const PASTE: &str = "\u{e198}";
    /// Star / favorite icon.
    pub const STAR: &str = "\u{e46a}";
}

/// PromptFont controller, keyboard, and mouse glyphs (`Face::Prompts`).
pub mod prompt {
    /// South face button (A).
    pub const A: &str = "\u{21D3}";
    /// East face button (B).
    pub const B: &str = "\u{21D2}";
    /// West face button (X).
    pub const X: &str = "\u{21D0}";
    /// North face button (Y).
    pub const Y: &str = "\u{21D1}";
    /// Left shoulder (LB / L1).
    pub const LB: &str = "\u{2198}";
    /// Right shoulder (RB / R1).
    pub const RB: &str = "\u{2199}";
    /// Left trigger (LT / L2).
    pub const LT: &str = "\u{2196}";
    /// Right trigger (RT / R2).
    pub const RT: &str = "\u{2197}";
    /// Start / Menu button.
    pub const START: &str = "\u{21F8}";
    /// Select / View button.
    pub const SELECT: &str = "\u{21F7}";
    /// Home / Guide button.
    pub const HOME: &str = "\u{21F9}";
    /// D-Pad glyph.
    pub const DPAD: &str = "\u{21CE}";
    /// Left stick glyph.
    pub const L_STICK: &str = "\u{21EF}";
    /// Right stick glyph.
    pub const R_STICK: &str = "\u{21F0}";
    /// Mouse right click glyph.
    pub const MOUSE_RIGHT: &str = "\u{27F6}";
    /// Keyboard Enter glyph.
    pub const KEY_ENTER: &str = "\u{2424}";
    /// Keyboard Escape glyph.
    pub const KEY_ESC: &str = "\u{242F}";
    /// Keyboard Space glyph.
    pub const KEY_SPACE: &str = "\u{243A}";
    /// Keyboard Tab glyph.
    pub const KEY_TAB: &str = "\u{242B}";
}
