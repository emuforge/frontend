//! **Dual-mode Controller Setup & Hotkeys engine**:
//!
//! - **Scope:** Global Override (Standard Pad) + per-console menus for every console the player
//!   has games for (plus an optional toggle to show all installed cores), reading and writing
//!   each core's real `controls.txt` via [`forge_app::standalone::Controls`].
//! - **Two Modes:**
//!   - [`ControlUiMode::Gui`] (Desktop GUI Mode): large interactive rendering of the real console's
//!     controller where clicking any physical button/D-pad/stick/trigger binds it directly, with
//!     live press glow and accurate analog stick/trigger gauges.
//!   - [`ControlUiMode::Gamepad`] (Controller Navigation Mode): spatial Lichii-style control blocks
//!     arranged beside the controller diagram so a gamepad can step through every button cleanly
//!     while watching the focused button highlight on screen.
//! - **Guided "Map All Buttons" Wizard:** available in both modes; highlights each button in
//!   sequence on the controller diagram as the player presses inputs to bind the whole controller.
//! - **Hotkeys & Combos Tab:** backed directly by [`forge_app::hotkeys::Hotkeys`] (`hotkeys.txt`)
//!   with RetroArch-compatible Hotkey Enable, Block Delay, 10 Menu/Quit combos, and per-action
//!   gamepad + keyboard chords.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use forge_app::clock::Instant;

use forge_app::hotkeys::{Combo, HotkeyAction, Hotkeys, PadInput};
use forge_app::shell::{Button, PAD_GUIDE, PAD_L3, PAD_R3, PadSnapshot};
use forge_app::standalone::{Axis, Controls};
use serde::Deserialize;

use crate::SYSTEMS;

/// Standard dual-stick pad render (`800x520`).
pub const STANDARD_PNG: &[u8] = include_bytes!("../assets/controller/standard-controller.png");
/// NES rectangular controller render (`800x520`).
pub const NES_PNG: &[u8] = include_bytes!("../assets/controller/nes-controller.png");
/// Super NES dog-bone controller render (`800x520`).
pub const SNES_PNG: &[u8] = include_bytes!("../assets/controller/snes-controller.png");
/// Mega Drive 6-button controller render (`800x520`).
pub const MD_PNG: &[u8] = include_bytes!("../assets/controller/md-controller.png");
/// Nintendo 64 3-prong controller render (`800x520`).
pub const N64_PNG: &[u8] = include_bytes!("../assets/controller/n64-controller.png");
/// Original Xbox Controller S render (`800x520`).
pub const XBOX_PNG: &[u8] = include_bytes!("../assets/controller/xbox-controller.png");
/// Master System Control Pad render (`800x520`).
pub const SMS_PNG: &[u8] = include_bytes!("../assets/controller/sms-controller.png");
/// SG-1000 Control Pad render (`800x520`).
pub const SG1000_PNG: &[u8] = include_bytes!("../assets/controller/sg1000-controller.png");

/// Interaction mode for Controller Settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlUiMode {
    /// Big clickable console controller rendering + live gauges (Mouse / Touch).
    #[default]
    Gui,
    /// Spatial Lichii-style blocks around the controller diagram (Gamepad navigation).
    Gamepad,
}

/// Which console controller is currently being configured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlScope {
    /// Per-console mapping for `SYSTEMS[idx]`.
    System(usize),
}

impl Default for ControlScope {
    fn default() -> Self {
        Self::System(0)
    }
}

/// Logical grouping of controls on a console controller (used for spatial blocks in Gamepad mode).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlGroup {
    /// Left D-Pad directions.
    Dpad,
    /// Left analog stick directions + thumb click.
    LeftStick,
    /// Right analog stick directions + thumb click.
    RightStick,
    /// Shoulder bumpers & triggers.
    Shoulders,
    /// Center Start / Select / Back / Pause / Mode buttons.
    Center,
    /// Right-side face buttons (and N64 C-buttons).
    Face,
}

impl ControlGroup {
    /// Display heading for spatial cards.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dpad => "D-Pad",
            Self::LeftStick => "Left Stick",
            Self::RightStick => "Right Stick",
            Self::Shoulders => "Shoulders & Triggers",
            Self::Center => "Center",
            Self::Face => "Face Buttons",
        }
    }
}

/// One clickable / highlightable control hotspot on a 400x260 controller diagram.
#[derive(Clone, Copy, Debug)]
pub struct Hotspot {
    /// Exact ID matching `Button::name` or `Axis::names[i]` (or standard pad name for Global).
    pub id: &'static str,
    /// Short player-facing label.
    pub label: &'static str,
    /// Default standard-pad source name (`"south"`, `"east"`, `"left_up"`, ...).
    pub default_pad: &'static str,
    /// Spatial group.
    pub group: ControlGroup,
    /// Normalized center X on the `400x260` controller art (`0.0..=1.0`).
    pub x: f32,
    /// Normalized center Y on the `400x260` controller art (`0.0..=1.0`).
    pub y: f32,
    /// Normalized radius (in units of width `400.0`).
    pub r: f32,
    /// Whether this control is pressure-sensitive / analog trigger.
    pub analog: bool,
}

/// Gate shape for an analog stick gauge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickGate {
    /// Circular outer gate (Standard, Xbox).
    Circle,
    /// Octagonal outer gate (Nintendo 64).
    Octagon,
}

/// Analog stick metadata for rendering live stick gauges & SVG stick deflection.
#[derive(Clone, Copy, Debug)]
pub struct StickSpec {
    /// Display name.
    pub label: &'static str,
    /// Which physical stick of `PadSnapshot::sticks` (`0` = left, `1` = right).
    pub stick_idx: usize,
    /// Normalized center X on the `400x260` art.
    pub x: f32,
    /// Normalized center Y on the `400x260` art.
    pub y: f32,
    /// Normalized radius on the `400x260` art.
    pub r: f32,
    /// Outer gate shape.
    pub gate: StickGate,
}

/// Analog trigger gauge descriptor.
#[derive(Clone, Copy, Debug)]
pub struct TriggerSpec {
    /// Control ID in `hotspots`.
    pub id: &'static str,
    /// Display label.
    pub label: &'static str,
    /// Index in `PadSnapshot::triggers` (`0` = L2, `1` = R2).
    pub trigger_idx: usize,
}

/// Visual + logical layout specification for a console's controller.
#[derive(Clone, Copy, Debug)]
pub struct ControllerSpec {
    /// Short identifier (`"standard"`, `"nes"`, `"snes"`, ...).
    pub key: &'static str,
    /// Display name.
    pub title: &'static str,
    /// Embedded fallback PNG bytes (empty when SVG-only).
    pub png: &'static [u8],
    /// Dynamic or embedded SVG bytes rasterized via `resvg` at 800x520 when present.
    pub svg: Option<&'static [u8]>,
    /// Interactive hotspots in wizard/navigation order.
    pub hotspots: &'static [Hotspot],
    /// Analog sticks (0, 1, or 2).
    pub sticks: &'static [StickSpec],
    /// Analog triggers (0 or 2).
    pub triggers: &'static [TriggerSpec],
    /// Core `Axis` list (for instantiating `forge_app::standalone::Controls` without running a game).
    pub axes: &'static [Axis],
}

#[allow(clippy::too_many_arguments)]
const fn hs(
    id: &'static str,
    label: &'static str,
    default_pad: &'static str,
    group: ControlGroup,
    px: f32,
    py: f32,
    pr: f32,
    analog: bool,
) -> Hotspot {
    Hotspot { id, label, default_pad, group, x: px / 400.0, y: py / 260.0, r: pr / 400.0, analog }
}

static N64_AXES: [Axis; 2] = [
    Axis { names: ["stick_left", "stick_right"], pad: "left_x", keys: i16::MAX },
    Axis { names: ["stick_down", "stick_up"], pad: "left_y", keys: i16::MAX },
];

static XBOX_AXES: [Axis; 4] = [
    Axis { names: ["left_stick_left", "left_stick_right"], pad: "left_x", keys: i16::MAX },
    Axis { names: ["left_stick_down", "left_stick_up"], pad: "left_y", keys: i16::MAX },
    Axis { names: ["right_stick_left", "right_stick_right"], pad: "right_x", keys: i16::MAX },
    Axis { names: ["right_stick_down", "right_stick_up"], pad: "right_y", keys: i16::MAX },
];

static STD_HOTSPOTS: [Hotspot; 24] = [
    hs("up", "D-Up", "up", ControlGroup::Dpad, 156.0, 144.0, 11.0, false),
    hs("down", "D-Down", "down", ControlGroup::Dpad, 156.0, 172.0, 11.0, false),
    hs("left", "D-Left", "left", ControlGroup::Dpad, 142.0, 158.0, 11.0, false),
    hs("right", "D-Right", "right", ControlGroup::Dpad, 170.0, 158.0, 11.0, false),
    hs("south", "South (A)", "south", ControlGroup::Face, 284.0, 132.0, 13.0, false),
    hs("east", "East (B)", "east", ControlGroup::Face, 306.0, 110.0, 13.0, false),
    hs("west", "West (X)", "west", ControlGroup::Face, 262.0, 110.0, 13.0, false),
    hs("north", "North (Y)", "north", ControlGroup::Face, 284.0, 88.0, 13.0, false),
    hs("l1", "L1 / LB", "l1", ControlGroup::Shoulders, 108.0, 56.0, 18.0, false),
    hs("r1", "R1 / RB", "r1", ControlGroup::Shoulders, 292.0, 56.0, 18.0, false),
    hs("l2", "L2 / LT", "l2", ControlGroup::Shoulders, 106.0, 33.0, 20.0, true),
    hs("r2", "R2 / RT", "r2", ControlGroup::Shoulders, 294.0, 33.0, 20.0, true),
    hs("select", "Select", "select", ControlGroup::Center, 173.0, 112.0, 11.0, false),
    hs("start", "Start", "start", ControlGroup::Center, 227.0, 112.0, 11.0, false),
    hs("l3", "L3 Click", "l3", ControlGroup::LeftStick, 118.0, 112.0, 14.0, false),
    hs("r3", "R3 Click", "r3", ControlGroup::RightStick, 244.0, 158.0, 14.0, false),
    hs("left_up", "L-Stick Up", "left_up", ControlGroup::LeftStick, 118.0, 94.0, 10.0, false),
    hs(
        "left_down",
        "L-Stick Down",
        "left_down",
        ControlGroup::LeftStick,
        118.0,
        130.0,
        10.0,
        false,
    ),
    hs(
        "left_left",
        "L-Stick Left",
        "left_left",
        ControlGroup::LeftStick,
        100.0,
        112.0,
        10.0,
        false,
    ),
    hs(
        "left_right",
        "L-Stick Right",
        "left_right",
        ControlGroup::LeftStick,
        136.0,
        112.0,
        10.0,
        false,
    ),
    hs("right_up", "R-Stick Up", "right_up", ControlGroup::RightStick, 244.0, 140.0, 10.0, false),
    hs(
        "right_down",
        "R-Stick Down",
        "right_down",
        ControlGroup::RightStick,
        244.0,
        176.0,
        10.0,
        false,
    ),
    hs(
        "right_left",
        "R-Stick Left",
        "right_left",
        ControlGroup::RightStick,
        226.0,
        158.0,
        10.0,
        false,
    ),
    hs(
        "right_right",
        "R-Stick Right",
        "right_right",
        ControlGroup::RightStick,
        262.0,
        158.0,
        10.0,
        false,
    ),
];

static STD_STICKS: [StickSpec; 2] = [
    StickSpec {
        label: "Left Stick",
        stick_idx: 0,
        x: 118.0 / 400.0,
        y: 112.0 / 260.0,
        r: 23.0 / 400.0,
        gate: StickGate::Circle,
    },
    StickSpec {
        label: "Right Stick",
        stick_idx: 1,
        x: 244.0 / 400.0,
        y: 158.0 / 260.0,
        r: 23.0 / 400.0,
        gate: StickGate::Circle,
    },
];

static STD_TRIGGERS: [TriggerSpec; 2] = [
    TriggerSpec { id: "l2", label: "L2 Trigger", trigger_idx: 0 },
    TriggerSpec { id: "r2", label: "R2 Trigger", trigger_idx: 1 },
];

static NES_HOTSPOTS: [Hotspot; 8] = [
    hs("up", "Up", "up", ControlGroup::Dpad, 96.0, 108.0, 14.0, false),
    hs("down", "Down", "down", ControlGroup::Dpad, 96.0, 156.0, 14.0, false),
    hs("left", "Left", "left", ControlGroup::Dpad, 72.0, 132.0, 14.0, false),
    hs("right", "Right", "right", ControlGroup::Dpad, 120.0, 132.0, 14.0, false),
    hs("select", "Select", "select", ControlGroup::Center, 176.0, 151.0, 16.0, false),
    hs("start", "Start", "start", ControlGroup::Center, 224.0, 151.0, 16.0, false),
    hs("b", "B", "south", ControlGroup::Face, 282.0, 146.0, 17.0, false),
    hs("a", "A", "east", ControlGroup::Face, 326.0, 146.0, 17.0, false),
];

static SNES_HOTSPOTS: [Hotspot; 12] = [
    hs("up", "Up", "up", ControlGroup::Dpad, 106.0, 114.0, 13.0, false),
    hs("down", "Down", "down", ControlGroup::Dpad, 106.0, 158.0, 13.0, false),
    hs("left", "Left", "left", ControlGroup::Dpad, 84.0, 136.0, 13.0, false),
    hs("right", "Right", "right", ControlGroup::Dpad, 128.0, 136.0, 13.0, false),
    hs("l", "L", "l1", ControlGroup::Shoulders, 104.0, 62.0, 22.0, false),
    hs("r", "R", "r1", ControlGroup::Shoulders, 296.0, 62.0, 22.0, false),
    hs("select", "Select", "select", ControlGroup::Center, 175.0, 144.0, 14.0, false),
    hs("start", "Start", "start", ControlGroup::Center, 217.0, 144.0, 14.0, false),
    hs("y", "Y", "west", ControlGroup::Face, 268.0, 136.0, 14.0, false),
    hs("x", "X", "north", ControlGroup::Face, 294.0, 110.0, 14.0, false),
    hs("b", "B", "south", ControlGroup::Face, 294.0, 162.0, 14.0, false),
    hs("a", "A", "east", ControlGroup::Face, 320.0, 136.0, 14.0, false),
];

static MD_HOTSPOTS: [Hotspot; 12] = [
    hs("up", "Up", "up", ControlGroup::Dpad, 108.0, 110.0, 13.0, false),
    hs("down", "Down", "down", ControlGroup::Dpad, 108.0, 154.0, 13.0, false),
    hs("left", "Left", "left", ControlGroup::Dpad, 86.0, 132.0, 13.0, false),
    hs("right", "Right", "right", ControlGroup::Dpad, 130.0, 132.0, 13.0, false),
    hs("mode", "Mode", "select", ControlGroup::Shoulders, 306.0, 64.0, 20.0, false),
    hs("start", "Start", "start", ControlGroup::Center, 200.0, 118.0, 17.0, false),
    hs("a", "A", "west", ControlGroup::Face, 256.0, 150.0, 15.0, false),
    hs("b", "B", "south", ControlGroup::Face, 290.0, 140.0, 15.0, false),
    hs("c", "C", "east", ControlGroup::Face, 324.0, 132.0, 15.0, false),
    hs("x", "X", "l1", ControlGroup::Face, 256.0, 112.0, 12.5, false),
    hs("y", "Y", "north", ControlGroup::Face, 288.0, 102.0, 12.5, false),
    hs("z", "Z", "r1", ControlGroup::Face, 320.0, 96.0, 12.5, false),
];

static N64_HOTSPOTS: [Hotspot; 18] = [
    hs("up", "D-Up", "up", ControlGroup::Dpad, 94.0, 109.0, 11.5, false),
    hs("down", "D-Down", "down", ControlGroup::Dpad, 94.0, 147.0, 11.5, false),
    hs("left", "D-Left", "left", ControlGroup::Dpad, 75.0, 128.0, 11.5, false),
    hs("right", "D-Right", "right", ControlGroup::Dpad, 113.0, 128.0, 11.5, false),
    hs("l", "L", "l1", ControlGroup::Shoulders, 98.0, 60.0, 20.0, false),
    hs("r", "R", "r1", ControlGroup::Shoulders, 302.0, 60.0, 20.0, false),
    hs("z", "Z Trigger", "l2", ControlGroup::Shoulders, 200.0, 24.0, 20.0, false),
    hs("start", "Start", "start", ControlGroup::Center, 200.0, 126.0, 12.5, false),
    hs("a", "A", "south", ControlGroup::Face, 294.0, 166.0, 13.5, false),
    hs("b", "B", "west", ControlGroup::Face, 274.0, 144.0, 13.5, false),
    hs("c_up", "C-Up", "right_up", ControlGroup::Face, 312.0, 96.0, 10.5, false),
    hs("c_down", "C-Down", "right_down", ControlGroup::Face, 312.0, 130.0, 10.5, false),
    hs("c_left", "C-Left", "right_left", ControlGroup::Face, 295.0, 113.0, 10.5, false),
    hs("c_right", "C-Right", "right_right", ControlGroup::Face, 329.0, 113.0, 10.5, false),
    hs("stick_up", "Stick Up", "left_up", ControlGroup::LeftStick, 200.0, 168.0, 10.0, false),
    hs("stick_down", "Stick Down", "left_down", ControlGroup::LeftStick, 200.0, 204.0, 10.0, false),
    hs("stick_left", "Stick Left", "left_left", ControlGroup::LeftStick, 182.0, 186.0, 10.0, false),
    hs(
        "stick_right",
        "Stick Right",
        "left_right",
        ControlGroup::LeftStick,
        218.0,
        186.0,
        10.0,
        false,
    ),
];

static N64_STICKS: [StickSpec; 1] = [StickSpec {
    label: "Control Stick",
    stick_idx: 0,
    x: 200.0 / 400.0,
    y: 186.0 / 260.0,
    r: 25.0 / 400.0,
    gate: StickGate::Octagon,
}];

static XBOX_HOTSPOTS: [Hotspot; 24] = [
    hs("up", "D-Up", "up", ControlGroup::Dpad, 154.0, 147.0, 11.0, false),
    hs("down", "D-Down", "down", ControlGroup::Dpad, 154.0, 177.0, 11.0, false),
    hs("left", "D-Left", "left", ControlGroup::Dpad, 139.0, 162.0, 11.0, false),
    hs("right", "D-Right", "right", ControlGroup::Dpad, 169.0, 162.0, 11.0, false),
    hs("left_trigger", "L Trigger", "l2", ControlGroup::Shoulders, 106.0, 39.0, 22.0, true),
    hs("right_trigger", "R Trigger", "r2", ControlGroup::Shoulders, 294.0, 39.0, 22.0, true),
    hs("back", "Back", "select", ControlGroup::Center, 96.0, 162.0, 12.0, false),
    hs("start", "Start", "start", ControlGroup::Center, 118.0, 186.0, 12.0, false),
    hs("a", "A", "south", ControlGroup::Face, 284.0, 128.0, 12.5, true),
    hs("b", "B", "east", ControlGroup::Face, 306.0, 106.0, 12.5, true),
    hs("x", "X", "west", ControlGroup::Face, 262.0, 106.0, 12.5, true),
    hs("y", "Y", "north", ControlGroup::Face, 284.0, 84.0, 12.5, true),
    hs("white", "White", "l1", ControlGroup::Face, 286.0, 160.0, 12.0, true),
    hs("black", "Black", "r1", ControlGroup::Face, 314.0, 150.0, 12.0, true),
    hs("left_thumb", "L Thumb", "l3", ControlGroup::LeftStick, 116.0, 112.0, 13.0, false),
    hs("right_thumb", "R Thumb", "r3", ControlGroup::RightStick, 238.0, 166.0, 13.0, false),
    hs("left_stick_up", "L-Stick Up", "left_up", ControlGroup::LeftStick, 116.0, 94.0, 10.0, false),
    hs(
        "left_stick_down",
        "L-Stick Down",
        "left_down",
        ControlGroup::LeftStick,
        116.0,
        130.0,
        10.0,
        false,
    ),
    hs(
        "left_stick_left",
        "L-Stick Left",
        "left_left",
        ControlGroup::LeftStick,
        98.0,
        112.0,
        10.0,
        false,
    ),
    hs(
        "left_stick_right",
        "L-Stick Right",
        "left_right",
        ControlGroup::LeftStick,
        134.0,
        112.0,
        10.0,
        false,
    ),
    hs(
        "right_stick_up",
        "R-Stick Up",
        "right_up",
        ControlGroup::RightStick,
        238.0,
        148.0,
        10.0,
        false,
    ),
    hs(
        "right_stick_down",
        "R-Stick Down",
        "right_down",
        ControlGroup::RightStick,
        238.0,
        184.0,
        10.0,
        false,
    ),
    hs(
        "right_stick_left",
        "R-Stick Left",
        "right_left",
        ControlGroup::RightStick,
        220.0,
        166.0,
        10.0,
        false,
    ),
    hs(
        "right_stick_right",
        "R-Stick Right",
        "right_right",
        ControlGroup::RightStick,
        256.0,
        166.0,
        10.0,
        false,
    ),
];

static XBOX_STICKS: [StickSpec; 2] = [
    StickSpec {
        label: "Left Stick",
        stick_idx: 0,
        x: 116.0 / 400.0,
        y: 112.0 / 260.0,
        r: 24.0 / 400.0,
        gate: StickGate::Circle,
    },
    StickSpec {
        label: "Right Stick",
        stick_idx: 1,
        x: 238.0 / 400.0,
        y: 166.0 / 260.0,
        r: 22.0 / 400.0,
        gate: StickGate::Circle,
    },
];

static XBOX_TRIGGERS: [TriggerSpec; 2] = [
    TriggerSpec { id: "left_trigger", label: "L Trigger", trigger_idx: 0 },
    TriggerSpec { id: "right_trigger", label: "R Trigger", trigger_idx: 1 },
];

static SMS_HOTSPOTS: [Hotspot; 8] = [
    hs("up", "Up", "up", ControlGroup::Dpad, 100.0, 116.0, 13.0, false),
    hs("down", "Down", "down", ControlGroup::Dpad, 100.0, 160.0, 13.0, false),
    hs("left", "Left", "left", ControlGroup::Dpad, 78.0, 138.0, 13.0, false),
    hs("right", "Right", "right", ControlGroup::Dpad, 122.0, 138.0, 13.0, false),
    hs("start", "Pause", "start", ControlGroup::Center, 176.0, 122.0, 16.0, false),
    hs("reset", "Reset", "select", ControlGroup::Center, 224.0, 122.0, 16.0, false),
    hs("1", "Button 1", "south", ControlGroup::Face, 270.0, 142.0, 18.0, false),
    hs("2", "Button 2", "east", ControlGroup::Face, 320.0, 142.0, 18.0, false),
];

static SG1000_HOTSPOTS: [Hotspot; 7] = [
    hs("up", "Up", "up", ControlGroup::Dpad, 108.0, 126.0, 13.0, false),
    hs("down", "Down", "down", ControlGroup::Dpad, 108.0, 170.0, 13.0, false),
    hs("left", "Left", "left", ControlGroup::Dpad, 86.0, 148.0, 13.0, false),
    hs("right", "Right", "right", ControlGroup::Dpad, 130.0, 148.0, 13.0, false),
    hs("pause", "Pause", "start", ControlGroup::Center, 198.0, 148.0, 18.0, false),
    hs("1", "Button 1", "south", ControlGroup::Face, 268.0, 148.0, 17.0, false),
    hs("2", "Button 2", "east", ControlGroup::Face, 314.0, 148.0, 17.0, false),
];

/// Standard dual-stick pad layout (Global Override).
pub const SPEC_STANDARD: ControllerSpec = ControllerSpec {
    key: "standard",
    title: "Global Standard Pad",
    png: STANDARD_PNG,
    svg: None,
    hotspots: &STD_HOTSPOTS,
    sticks: &STD_STICKS,
    triggers: &STD_TRIGGERS,
    axes: &[],
};

#[derive(Deserialize)]
struct LayoutFile {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    control: Vec<LayoutControl>,
    #[serde(default)]
    stick: Vec<LayoutStick>,
    #[serde(default)]
    trigger: Vec<LayoutTrigger>,
}

#[derive(Deserialize)]
struct LayoutControl {
    id: String,
    label: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    default_pad: Option<String>,
    x: f32,
    y: f32,
    #[serde(default)]
    r: Option<f32>,
    #[serde(default)]
    w: Option<f32>,
    #[serde(default)]
    h: Option<f32>,
    #[serde(default)]
    analog: bool,
}

#[derive(Deserialize)]
struct LayoutStick {
    id: String,
    label: String,
    #[serde(default)]
    x_axis: Vec<String>,
    #[serde(default)]
    y_axis: Vec<String>,
    x: f32,
    y: f32,
    r: f32,
    #[serde(default)]
    gate: String,
}

#[derive(Deserialize)]
struct LayoutTrigger {
    id: String,
    label: String,
    #[serde(default)]
    trigger_idx: usize,
}

fn leak_str(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn leak_slice<T>(v: Vec<T>) -> &'static [T] {
    Box::leak(v.into_boxed_slice())
}

fn parse_group(raw: &str) -> ControlGroup {
    match raw.trim().to_ascii_lowercase().as_str() {
        "dpad" | "d-pad" => ControlGroup::Dpad,
        "left_stick" | "stick" => ControlGroup::LeftStick,
        "right_stick" => ControlGroup::RightStick,
        "shoulder" | "shoulders" | "trigger" | "triggers" => ControlGroup::Shoulders,
        "center" | "system" | "console" | "keypad" => ControlGroup::Center,
        _ => ControlGroup::Face,
    }
}

fn infer_default_pad(id: &str) -> &'static str {
    match id.trim().to_ascii_lowercase().as_str() {
        "up" | "d_up" | "dpad_up" => "up",
        "down" | "d_down" | "dpad_down" => "down",
        "left" | "d_left" | "dpad_left" => "left",
        "right" | "d_right" | "dpad_right" => "right",
        "a" | "1" | "button 1" | "fire" | "b1" | "i" => "east",
        "b" | "2" | "button 2" | "fire 2" | "b2" | "ii" => "south",
        "x" | "c" | "3" | "button 3" | "b3" => "north",
        "y" | "d" | "4" | "button 4" | "b4" => "west",
        "l" | "l1" | "lb" | "white" | "opt1" => "l1",
        "r" | "r1" | "rb" | "black" | "opt2" => "r1",
        "z" | "l2" | "left_trigger" | "lt" => "l2",
        "r2" | "right_trigger" | "rt" => "r2",
        "start" | "pause" | "run" => "start",
        "select" | "back" | "mode" | "coin" | "reset" | "option" => "select",
        "left_thumb" | "l3" => "l3",
        "right_thumb" | "r3" => "r3",
        "stick_up" | "left_stick_up" => "left_up",
        "stick_down" | "left_stick_down" => "left_down",
        "stick_left" | "left_stick_left" => "left_left",
        "stick_right" | "left_stick_right" => "left_right",
        "c_up" | "right_stick_up" => "right_up",
        "c_down" | "right_stick_down" => "right_down",
        "c_left" | "right_stick_left" => "right_left",
        "c_right" | "right_stick_right" => "right_right",
        _ => "",
    }
}

/// Parses a `forge-c` `<id>-layout.toml` and optional SVG bytes into a cached [`ControllerSpec`].
pub fn parse_dynamic_spec(
    folder: &str,
    default_title: &str,
    layout_toml: &str,
    svg: Option<&[u8]>,
    fallback_png: &'static [u8],
) -> Option<&'static ControllerSpec> {
    let parsed: LayoutFile = toml::from_str(layout_toml).ok()?;
    if parsed.control.is_empty() {
        return None;
    }
    let mut hotspots: Vec<Hotspot> = parsed
        .control
        .into_iter()
        .map(|c| {
            let r = c.r.unwrap_or_else(|| {
                let dim = c.w.unwrap_or(0.05).max(c.h.unwrap_or(0.05));
                (dim * 0.45).clamp(0.02, 0.08)
            });
            let default_pad = match c.default_pad {
                Some(p) if !p.is_empty() => leak_str(p),
                _ => infer_default_pad(&c.id),
            };
            Hotspot {
                id: leak_str(c.id),
                label: leak_str(c.label),
                default_pad,
                group: parse_group(&c.group),
                x: c.x.clamp(0.0, 1.0),
                y: c.y.clamp(0.0, 1.0),
                r: r.clamp(0.015, 0.12),
                analog: c.analog,
            }
        })
        .collect();
    let mut sticks = Vec::new();
    let mut axes = Vec::new();
    for s in parsed.stick {
        let stick_idx = usize::from(s.id.eq_ignore_ascii_case("right"));
        let gate = if s.gate.eq_ignore_ascii_case("octagon") {
            StickGate::Octagon
        } else {
            StickGate::Circle
        };
        if s.x_axis.len() == 2 {
            axes.push(Axis {
                names: [leak_str(s.x_axis[0].clone()), leak_str(s.x_axis[1].clone())],
                pad: if stick_idx == 0 { "left_x" } else { "right_x" },
                keys: i16::MAX,
            });
        }
        if s.y_axis.len() == 2 {
            axes.push(Axis {
                names: [leak_str(s.y_axis[0].clone()), leak_str(s.y_axis[1].clone())],
                pad: if stick_idx == 0 { "left_y" } else { "right_y" },
                keys: i16::MAX,
            });
        }
        // A stick's directions are controls too, also where the layout has only the stick.
        let (side, group, pads) = if stick_idx == 0 {
            let pads = [["left_left", "left_right"], ["left_down", "left_up"]];
            ("L", ControlGroup::LeftStick, pads)
        } else {
            let pads = [["right_left", "right_right"], ["right_down", "right_up"]];
            ("R", ControlGroup::RightStick, pads)
        };
        let ways = [["Left", "Right"], ["Down", "Up"]];
        for (across, names) in [&s.x_axis, &s.y_axis].into_iter().enumerate() {
            for (way, name) in names.iter().enumerate().take(2) {
                if names.len() != 2 || hotspots.iter().any(|h| h.id == name) {
                    continue;
                }
                let off = if way == 0 { -1.0 } else { 1.0 };
                // Outside of the stick, where a D-pad may be drawn. Down is below.
                let (x, y) = if across == 0 {
                    (s.x + off * s.r * 1.75, s.y)
                } else {
                    (s.x, s.y - off * s.r * 2.6)
                };
                hotspots.push(Hotspot {
                    id: leak_str(name.clone()),
                    label: leak_str(format!("{side} Stick {}", ways[across][way])),
                    default_pad: pads[across][way],
                    group,
                    x: x.clamp(0.0, 1.0),
                    y: y.clamp(0.0, 1.0),
                    r: 0.02,
                    analog: true,
                });
            }
        }
        sticks.push(StickSpec {
            label: leak_str(s.label),
            stick_idx,
            x: s.x.clamp(0.0, 1.0),
            y: s.y.clamp(0.0, 1.0),
            r: s.r.clamp(0.03, 0.16),
            gate,
        });
    }
    let triggers: Vec<TriggerSpec> = parsed
        .trigger
        .into_iter()
        .map(|t| TriggerSpec {
            id: leak_str(t.id),
            label: leak_str(t.label),
            trigger_idx: t.trigger_idx.min(1),
        })
        .collect();
    let svg_static = svg.filter(|b| !b.is_empty()).map(|b| leak_slice(b.to_vec()));
    let title = parsed.title.unwrap_or_else(|| format!("{default_title} Controller"));
    let spec = Box::new(ControllerSpec {
        key: leak_str(format!("{folder}-dyn")),
        title: leak_str(title),
        png: fallback_png,
        svg: svg_static,
        hotspots: leak_slice(hotspots),
        sticks: leak_slice(sticks),
        triggers: leak_slice(triggers),
        axes: leak_slice(axes),
    });
    Some(Box::leak(spec))
}

static DYNAMIC_SPECS: Mutex<Option<HashMap<String, &'static ControllerSpec>>> = Mutex::new(None);

/// Clears cached dynamic specs (called when a core is hot-swapped / updated).
pub fn invalidate_dynamic_specs() {
    if let Some(map) = DYNAMIC_SPECS.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        map.clear();
    }
}

/// Returns the authentic controller layout spec for a console folder id (`"nes"`, `"snes"`, ...).
/// Prefers the dynamic SVG + layout TOML embedded in the loaded `forge-c` core when available,
/// falling back to built-in diagrams so the UI works even before cores finish downloading.
pub fn spec_for_system(folder: &str) -> &'static ControllerSpec {
    static NES: ControllerSpec = ControllerSpec {
        key: "nes",
        title: "NES Controller",
        png: NES_PNG,
        svg: None,
        hotspots: &NES_HOTSPOTS,
        sticks: &[],
        triggers: &[],
        axes: &[],
    };
    static SNES: ControllerSpec = ControllerSpec {
        key: "snes",
        title: "Super NES Controller",
        png: SNES_PNG,
        svg: None,
        hotspots: &SNES_HOTSPOTS,
        sticks: &[],
        triggers: &[],
        axes: &[],
    };
    static MD: ControllerSpec = ControllerSpec {
        key: "md",
        title: "Mega Drive 6-Button Pad",
        png: MD_PNG,
        svg: None,
        hotspots: &MD_HOTSPOTS,
        sticks: &[],
        triggers: &[],
        axes: &[],
    };
    static N64: ControllerSpec = ControllerSpec {
        key: "n64",
        title: "Nintendo 64 Controller",
        png: N64_PNG,
        svg: None,
        hotspots: &N64_HOTSPOTS,
        sticks: &N64_STICKS,
        triggers: &[],
        axes: &N64_AXES,
    };
    static XBOX: ControllerSpec = ControllerSpec {
        key: "xbox",
        title: "Xbox Controller S",
        png: XBOX_PNG,
        svg: None,
        hotspots: &XBOX_HOTSPOTS,
        sticks: &XBOX_STICKS,
        triggers: &XBOX_TRIGGERS,
        axes: &XBOX_AXES,
    };
    static SMS: ControllerSpec = ControllerSpec {
        key: "sms",
        title: "Master System Control Pad",
        png: SMS_PNG,
        svg: None,
        hotspots: &SMS_HOTSPOTS,
        sticks: &[],
        triggers: &[],
        axes: &[],
    };
    static SG1000: ControllerSpec = ControllerSpec {
        key: "sg1000",
        title: "SG-1000 Control Pad",
        png: SG1000_PNG,
        svg: None,
        hotspots: &SG1000_HOTSPOTS,
        sticks: &[],
        triggers: &[],
        axes: &[],
    };
    let fallback = match folder {
        "nes" => &NES,
        "snes" => &SNES,
        "md" => &MD,
        "n64" => &N64,
        "xbox" => &XBOX,
        "sms" => &SMS,
        "sg1000" => &SG1000,
        _ => &SPEC_STANDARD,
    };
    if let Some(entry) = crate::cores::by_folder(folder) {
        let mut guard = DYNAMIC_SPECS.lock().unwrap_or_else(PoisonError::into_inner);
        let map = guard.get_or_insert_with(HashMap::new);
        if let Some(&cached) = map.get(folder) {
            return cached;
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(found) = crate::cores::loaded(entry.emulator_id)
            && let Some(layout) = found.controller_layout.as_deref()
            && let Some(spec) = parse_dynamic_spec(
                folder,
                entry.label,
                layout,
                found.controller_svg.as_deref().map(str::as_bytes),
                fallback.png,
            )
        {
            map.insert(folder.to_owned(), spec);
            return spec;
        }
    }
    fallback
}

/// Minimum dominant-axis deflection (`0.0..=1.0`) required to consider a stick fully engaged.
pub const STICK_ENGAGE: f32 = 0.80;
/// Maximum perpendicular-axis ratio (`perp <= dominant * STICK_CARDINAL_RATIO`, ~31 deg) so
/// diagonals never misfire as one of the 4 cardinal directions.
pub const STICK_CARDINAL_RATIO: f32 = 0.60;
/// Neutral center zone (`|x| < STICK_CENTER && |y| < STICK_CENTER`) required to re-arm a stick.
pub const STICK_CENTER: f32 = 0.30;
/// Continuous hold duration required on a cardinal stick direction before committing a mapping.
pub const STICK_HOLD: Duration = Duration::from_millis(400);
/// Time a latched stick must remain settled inside the neutral zone before re-arming (filters
/// spring-back overshoot when the user lets go of the stick).
pub const STICK_CENTER_SETTLE: Duration = Duration::from_millis(80);

/// Minimum analog trigger pull (`0.0..=1.0`) required to bind L2 / R2.
pub const TRIGGER_ENGAGE: f32 = 0.78;
/// Trigger release threshold required to re-arm L2 / R2.
pub const TRIGGER_RELEASE: f32 = 0.25;
/// Continuous pull duration required to bind L2 / R2 (prevents accidental finger grazes).
pub const TRIGGER_HOLD: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AnalogSource {
    Stick(usize),
    Trigger(usize),
}

#[derive(Clone, Copy, Debug)]
struct AnalogHold {
    token: &'static str,
    source: AnalogSource,
    since: Instant,
    duration: Duration,
}

/// Live progress snapshot while the player holds an analog stick direction or trigger to bind it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnalogProgress {
    /// Standard pad token being held (e.g. `"right_up"`, `"left_left"`, `"l2"`).
    pub token: &'static str,
    /// `0.0..=1.0` fill fraction toward locking in the binding.
    pub progress: f32,
}

/// Detects deliberate, fully-engaged 4-direction analog stick holds and analog trigger pulls.
///
/// Prevents accidental hair-trigger mappings from slight touches, diagonals, spring-back bounce,
/// or held sticks cascading across consecutive Guided Setup steps.
#[derive(Clone, Debug, Default)]
pub struct AnalogCapture {
    /// Snapshot currently-deflected sticks/triggers on the first poll after capture begins.
    arm_pending: bool,
    /// Sticks (`0 = Left`, `1 = Right`) latched until they return to center and settle.
    needs_center: [bool; 2],
    /// When each latched stick entered the neutral center zone.
    center_since: [Option<Instant>; 2],
    /// Triggers (`0 = L2`, `1 = R2`) latched until released below [`TRIGGER_RELEASE`].
    needs_release: [bool; 2],
    /// Current sustained hold being timed toward registration.
    holding: Option<AnalogHold>,
}

impl AnalogCapture {
    /// Arms capture so any stick or trigger already engaged when capture starts must return to
    /// neutral before it can register.
    pub fn arm_next(&mut self) {
        self.arm_pending = true;
        self.holding = None;
    }

    /// Clears any in-progress hold timer (e.g. after a digital button or keyboard key binds).
    pub fn reset_hold(&mut self) {
        self.holding = None;
    }

    /// Clears all state when leaving capture mode.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Returns live hold progress (`0.0..=1.0`) if the user is holding a valid cardinal stick
    /// direction or trigger right now.
    pub fn progress(&self, now: Instant) -> Option<AnalogProgress> {
        let h = self.holding?;
        let elapsed = now.saturating_duration_since(h.since).as_secs_f32();
        let total = h.duration.as_secs_f32().max(0.001);
        Some(AnalogProgress { token: h.token, progress: (elapsed / total).clamp(0.0, 1.0) })
    }

    /// Names a stick that is still deflected after committing (or starting capture) and needs to
    /// return to neutral center before the next direction can register.
    pub fn waiting_for_center(&self) -> Option<&'static str> {
        if self.needs_center[0] && self.center_since[0].is_none() {
            Some("Left Stick")
        } else if self.needs_center[1] && self.center_since[1].is_none() {
            Some("Right Stick")
        } else {
            None
        }
    }

    /// Whether the UI should keep repainting at poll rate (animating a hold bar or settling).
    pub fn is_active(&self) -> bool {
        self.holding.is_some()
            || self.needs_center.iter().any(|&b| b)
            || self.needs_release.iter().any(|&b| b)
    }

    /// Polls live gamepad axes/triggers. Returns `Some(pad_token)` once a cardinal stick direction
    /// or analog trigger has been fully engaged for its full register period.
    pub fn poll(
        &mut self,
        pad: &PadSnapshot,
        allow_sticks: bool,
        now: Instant,
    ) -> Option<&'static str> {
        let sticks = [(pad.sticks[0], pad.sticks[1]), (pad.sticks[2], pad.sticks[3])];

        if self.arm_pending {
            self.arm_pending = false;
            for (i, &(x, y)) in sticks.iter().enumerate() {
                if x.abs() >= STICK_CENTER || y.abs() >= STICK_CENTER {
                    self.needs_center[i] = true;
                    self.center_since[i] = None;
                }
            }
            for (i, &p) in pad.triggers.iter().enumerate() {
                if p >= TRIGGER_RELEASE {
                    self.needs_release[i] = true;
                }
            }
        }

        // Update return-to-center settling for latched sticks.
        for (i, &(x, y)) in sticks.iter().enumerate() {
            if self.needs_center[i] {
                if x.abs() < STICK_CENTER && y.abs() < STICK_CENTER {
                    let since = *self.center_since[i].get_or_insert(now);
                    if now.saturating_duration_since(since) >= STICK_CENTER_SETTLE {
                        self.needs_center[i] = false;
                        self.center_since[i] = None;
                    }
                } else {
                    // Still deflected or bouncing back past center; keep waiting.
                    self.center_since[i] = None;
                }
            }
        }

        // Update release re-arming for latched triggers.
        for (i, &p) in pad.triggers.iter().enumerate() {
            if self.needs_release[i] && p < TRIGGER_RELEASE {
                self.needs_release[i] = false;
            }
        }

        // Find the strongest fully-engaged, cleanly-cardinal candidate among armed inputs.
        let mut best: Option<(&'static str, AnalogSource, Duration, f32)> = None;

        if allow_sticks {
            for (i, &(x, y)) in sticks.iter().enumerate() {
                if self.needs_center[i] {
                    continue;
                }
                if let Some((tok, mag)) = detect_stick_cardinal(i, x, y)
                    && best.is_none_or(|b| mag > b.3)
                {
                    best = Some((tok, AnalogSource::Stick(i), STICK_HOLD, mag));
                }
            }
        }

        for (i, &p) in pad.triggers.iter().enumerate() {
            if self.needs_release[i] || p < TRIGGER_ENGAGE {
                continue;
            }
            let tok = if i == 0 { "l2" } else { "r2" };
            if best.is_none_or(|b| p > b.3) {
                best = Some((tok, AnalogSource::Trigger(i), TRIGGER_HOLD, p));
            }
        }

        match best {
            Some((tok, source, duration, _)) => {
                if let Some(hold) = self.holding
                    && hold.token == tok
                {
                    if now.saturating_duration_since(hold.since) >= hold.duration {
                        self.holding = None;
                        match hold.source {
                            AnalogSource::Stick(i) => {
                                self.needs_center[i] = true;
                                self.center_since[i] = None;
                            }
                            AnalogSource::Trigger(i) => {
                                self.needs_release[i] = true;
                            }
                        }
                        return Some(tok);
                    }
                } else {
                    self.holding = Some(AnalogHold { token: tok, source, since: now, duration });
                }
            }
            None => {
                self.holding = None;
            }
        }

        None
    }
}

/// Detects whether stick `(x, y)` is fully engaged (`>= STICK_ENGAGE`) AND cleanly sitting in one
/// of the 4 cardinal directions (rejecting diagonals where the perpendicular axis is too large).
pub fn detect_stick_cardinal(stick_idx: usize, x: f32, y: f32) -> Option<(&'static str, f32)> {
    let ax = x.abs();
    let ay = y.abs();
    if ay >= ax {
        if ay >= STICK_ENGAGE && ax <= ay * STICK_CARDINAL_RATIO {
            let tok = match (stick_idx, y > 0.0) {
                (0, true) => "left_up",
                (0, false) => "left_down",
                (_, true) => "right_up",
                (_, false) => "right_down",
            };
            return Some((tok, ay));
        }
    } else if ax >= STICK_ENGAGE && ay <= ax * STICK_CARDINAL_RATIO {
        let tok = match (stick_idx, x > 0.0) {
            (0, true) => "left_right",
            (0, false) => "left_left",
            (_, true) => "right_right",
            (_, false) => "right_left",
        };
        return Some((tok, ax));
    }
    None
}

/// What the controller/hotkey screen is currently capturing, if anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capture {
    /// Capturing a single button/axis binding (`hotspot_idx`).
    Single(usize),
    /// Guided "Map All Buttons" wizard at `hotspot_idx`.
    Wizard(usize),
    /// Capturing Hotkey Enable button on gamepad.
    HotkeyEnable,
    /// Capturing gamepad chord button for `HotkeyAction`.
    HotkeyPad(HotkeyAction),
    /// Capturing keyboard key for `HotkeyAction`.
    HotkeyKey(HotkeyAction),
}

/// Active state of the Dual-Mode Controller Setup & Hotkeys screen.
#[derive(Clone, Debug)]
pub struct ControllerEditor {
    /// GUI mode (big clickable controller) vs Gamepad mode (spatial Lichii blocks).
    pub mode: ControlUiMode,
    /// Global Standard Pad override vs a specific console.
    pub scope: ControlScope,
    /// Show all installed consoles in the scope bar, or only consoles with games in library.
    pub show_all_systems: bool,
    /// Systems that currently have games in the library.
    pub owned_systems: Vec<usize>,
    /// Currently focused hotspot index (used in Gamepad mode and for hover/wizard feedback).
    pub focused: usize,
    /// Focused analog calibration row (`0 = Deadzone`, `1 = Range`, `2 = Trigger`) when the
    /// controller navigates down into the bottom analog tuning panel.
    pub tuning_focus: Option<u8>,
    /// Active input capture (single bind, guided Map All wizard, or hotkey capture).
    pub capture: Option<Capture>,
    /// Analog stick & trigger hold-to-register + return-to-center capture engine.
    pub analog: AnalogCapture,
    /// Loaded `Controls` for the currently selected console, if applicable.
    pub core_controls: Option<Controls>,
    /// Path to `<core_data_dir>/controls.txt` for standalone file saving (unused in managed
    /// profile mode).
    pub core_controls_path: Option<PathBuf>,
    /// When `true`, button/tuning changes stay in memory (setting `controls_dirty`) instead of
    /// writing `<core_data_dir>/controls.txt`, so the profile store owns persistence.
    pub managed_controls: bool,
    /// Set whenever a managed control binding or tuning value changes.
    pub controls_dirty: bool,
    /// Explicit core metadata when editing a core profile or running game.
    profile_core: Option<(&'static str, &'static [forge_app::standalone::Button])>,
    /// Shared hotkeys configuration (`hotkeys.txt`).
    pub hotkeys: Hotkeys,
    /// Set whenever `hotkeys` is modified (used by `emuserver` browser host to persist remotely).
    pub hotkeys_dirty: bool,
    /// Selected row index inside the Hotkeys tab (0..=16).
    pub hotkey_row: usize,
    /// Status feedback banner inside the controller editor.
    pub note: Option<String>,
    /// App data dir (for `hotkeys.txt` and per-core data folders).
    data_dir: PathBuf,
    /// Whether running on Android (where core data lives under `data_dir/<core>`).
    android: bool,
}

impl ControllerEditor {
    /// Creates a new controller editor loaded with `hotkeys.txt` and the user's owned systems.
    pub fn new(
        data_dir: PathBuf,
        android: bool,
        owned_systems: Vec<usize>,
        mode: ControlUiMode,
    ) -> Self {
        let hotkeys = Hotkeys::read(&data_dir);
        let first = owned_systems.first().copied().unwrap_or(0);
        Self {
            mode,
            scope: ControlScope::System(first),
            show_all_systems: false,
            owned_systems,
            focused: 0,
            tuning_focus: None,
            capture: None,
            analog: AnalogCapture::default(),
            core_controls: None,
            core_controls_path: None,
            managed_controls: false,
            controls_dirty: false,
            profile_core: None,
            hotkeys,
            hotkeys_dirty: false,
            hotkey_row: 0,
            note: None,
            data_dir,
            android,
        }
    }

    /// Creates a profile-managed controller editor locked to a single console and loaded from
    /// `controls_text` (never writes `<core_data>/controls.txt` directly).
    pub fn for_profile(
        data_dir: PathBuf,
        android: bool,
        system_idx: usize,
        core_name: &'static str,
        buttons: &'static [forge_app::standalone::Button],
        controls_text: Option<&str>,
        mode: ControlUiMode,
    ) -> Self {
        let mut ed = Self::new(data_dir, android, vec![system_idx], mode);
        ed.scope = ControlScope::System(system_idx);
        ed.managed_controls = true;
        ed.profile_core = Some((core_name, buttons));
        ed.apply_controls_text(controls_text);
        ed
    }

    /// Creates a controller editor locked to a single console (for the in-game pause menu),
    /// backed by the active game's resolved profile controls (never writes `controls.txt`).
    pub fn for_in_game(
        data_dir: PathBuf,
        android: bool,
        system_idx: usize,
        core_name: &'static str,
        buttons: &'static [forge_app::standalone::Button],
        controls_text: Option<&str>,
        mode: ControlUiMode,
    ) -> Self {
        Self::for_profile(data_dir, android, system_idx, core_name, buttons, controls_text, mode)
    }

    /// Reloads `core_controls` from `controls_text` overlaid onto console defaults without
    /// touching disk.
    pub fn apply_controls_text(&mut self, controls_text: Option<&str>) {
        {
            let ControlScope::System(sys) = self.scope;
            let spec = spec_for_system(SYSTEMS[sys].folder);
            let defaults = if let Some((name, buttons)) = self.profile_core {
                Controls::new(name, buttons, spec.axes)
            } else if let Some(core) =
                SYSTEMS.get(sys).and_then(|s| s.cores.first()).and_then(|p| p.core().ok())
            {
                Controls::new(core.emulator.name, core.emulator.buttons, spec.axes)
            } else {
                return;
            };
            let loaded = controls_text
                .filter(|t| !t.trim().is_empty())
                .and_then(|text| defaults.clone().read(text).ok())
                .unwrap_or(defaults);
            self.core_controls = Some(loaded);
        }
        self.controls_dirty = false;
    }

    /// Serializes the active console controls into `controls.txt` format.
    #[must_use]
    pub fn controls_text(&self) -> Option<String> {
        self.core_controls.as_ref().map(Controls::write)
    }

    /// The controls as [`Self::controls_text`] has them, or nothing when they are the same as
    /// those of `under`: a file of controls, or nothing for the defaults.
    #[must_use]
    pub fn controls_unlike(&self, under: Option<&str>) -> Option<String> {
        let mut same = self.clone();
        same.apply_controls_text(under);
        let under = same.controls_text();
        self.controls_text().filter(|text| Some(text) != under.as_ref())
    }

    /// Active deadzone override, or `default`.
    #[must_use]
    pub fn deadzone_or(&self, default: u8) -> u8 {
        self.core_controls.as_ref().map_or(default, |cc| cc.deadzone())
    }

    /// Active analog range override, or `default`.
    #[must_use]
    pub fn range_or(&self, default: u8) -> u8 {
        self.core_controls.as_ref().map_or(default, |cc| cc.range())
    }

    /// Active trigger threshold override, or `default`.
    #[must_use]
    pub fn trigger_threshold_or(&self, default: u8) -> u8 {
        self.core_controls.as_ref().map_or(default, |cc| cc.trigger_threshold())
    }

    /// Consumes and returns whether managed controls were edited since the last check.
    pub fn take_controls_dirty(&mut self) -> bool {
        std::mem::take(&mut self.controls_dirty)
    }

    /// The console scopes visible in the scope selector strip (real consoles only).
    pub fn visible_scopes(&self) -> Vec<ControlScope> {
        let mut list = Vec::new();
        if self.show_all_systems || self.owned_systems.is_empty() {
            for i in 0..SYSTEMS.len() {
                list.push(ControlScope::System(i));
            }
        } else {
            for &sys in &self.owned_systems {
                list.push(ControlScope::System(sys));
            }
        }
        list
    }

    /// Active [`ControllerSpec`] for the current scope.
    pub fn spec(&self) -> &'static ControllerSpec {
        let ControlScope::System(sys) = self.scope;
        spec_for_system(SYSTEMS[sys].folder)
    }

    /// Switches scope and loads the corresponding core's `controls.txt`.
    pub fn set_scope(&mut self, scope: ControlScope) {
        self.scope = scope;
        self.focused = 0;
        self.tuning_focus = None;
        self.capture = None;
        self.analog.clear();
        self.note = None;
        self.reload_core_controls();
    }

    fn reload_core_controls(&mut self) {
        if self.managed_controls {
            return;
        }
        {
            self.core_controls = None;
            self.core_controls_path = None;
            let ControlScope::System(sys) = self.scope;
            let Some(player) = SYSTEMS.get(sys).and_then(|s| s.cores.first()) else { return };
            let Ok(core) = player.core() else { return };
            let spec = spec_for_system(SYSTEMS[sys].folder);
            let defaults = Controls::new(core.emulator.name, core.emulator.buttons, spec.axes);
            let dir = if self.android {
                Some(self.data_dir.join(core.emulator.name))
            } else {
                player.data_dir().or_else(|| forge_app::files::default_data_dir(core.emulator.name))
            };
            let Some(dir) = dir else {
                self.core_controls = Some(defaults);
                return;
            };
            let path = dir.join("controls.txt");
            let loaded = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| defaults.clone().read(&text).ok())
                .unwrap_or(defaults);
            self.core_controls = Some(loaded);
            self.core_controls_path = Some(path);
        }
    }

    fn save_core_controls(&mut self) {
        if self.managed_controls {
            self.controls_dirty = true;
            return;
        }
        if let (Some(ctrl), Some(path)) = (&self.core_controls, &self.core_controls_path)
            && let Err(e) = forge_app::files::replace(path, ctrl.write().as_bytes())
        {
            self.note = Some(format!("Could not save controls: {e}"));
        }
    }

    /// Saves `hotkeys.txt` into the frontend's data folder (marks dirty for remote hosts on wasm).
    pub fn save_hotkeys(&mut self) {
        self.hotkeys_dirty = true;
        if let Err(e) = self.hotkeys.write(&self.data_dir) {
            self.note = Some(format!("Could not save hotkeys: {e}"));
        }
    }

    /// Current `(pad_label, key_label)` for hotspot `idx` in the active scope.
    pub fn binding_labels(&self, idx: usize) -> (String, String) {
        let spec = self.spec();
        let Some(h) = spec.hotspots.get(idx) else {
            return (String::new(), String::new());
        };
        if let Some(ctrl) = &self.core_controls {
            let names = ctrl.control_names();
            if let Some(ci) = names.iter().position(|&n| n == h.id) {
                let p = pretty_pad(&ctrl.pad_binding(ci));
                let k = pretty_key(&ctrl.key_binding(ci));
                return (p, k);
            }
        }
        (pretty_pad(h.default_pad), default_key_for_pad(h.default_pad).into())
    }

    /// Returns whether hotspot `idx` is physically active right now on `pad`.
    pub fn is_hotspot_pressed(&self, idx: usize, pad: &PadSnapshot) -> bool {
        let spec = self.spec();
        let Some(h) = spec.hotspots.get(idx) else { return false };
        let bound = if let Some(ctrl) = &self.core_controls {
            let names = ctrl.control_names();
            names
                .iter()
                .position(|&n| n == h.id)
                .map(|ci| ctrl.pad_binding(ci))
                .unwrap_or_else(|| h.default_pad.to_owned())
        } else {
            h.default_pad.to_owned()
        };
        bound.split_whitespace().any(|tok| is_pad_token_pressed(tok, pad))
    }

    /// Starts capturing a single hotspot (`idx`).
    pub fn start_bind(&mut self, idx: usize) {
        let spec = self.spec();
        if idx < spec.hotspots.len() {
            self.focused = idx;
            self.capture = Some(Capture::Single(idx));
            self.analog.arm_next();
            self.note = Some(format!(
                "Press a button, hold a stick direction, or press a key for {} (Esc cancels)",
                spec.hotspots[idx].label
            ));
        }
    }

    /// Starts the Guided "Map All Buttons" wizard from button 0.
    pub fn start_wizard(&mut self) {
        let spec = self.spec();
        if !spec.hotspots.is_empty() {
            self.focused = 0;
            self.capture = Some(Capture::Wizard(0));
            self.analog.arm_next();
            self.note = Some(format!(
                "Guided Setup (1/{}): Press or hold stick for {} (Esc skips)",
                spec.hotspots.len(),
                spec.hotspots[0].label
            ));
        }
    }

    /// Cancels any active capture and clears analog latch state.
    pub fn cancel_capture(&mut self, message: Option<&str>) {
        self.capture = None;
        self.analog.clear();
        self.note = message.map(str::to_owned);
    }

    /// Polls live gamepad snapshots for deliberate analog stick / trigger capture.
    /// Returns `true` if a binding committed or the hold progress / center-wait UI changed.
    pub fn poll_analog_capture(
        &mut self,
        pads: &[PadSnapshot],
        active_port: usize,
        now: Instant,
    ) -> bool {
        let Some(cap) = self.capture else {
            return false;
        };
        let Some(pad) = pads.get(active_port).or_else(|| pads.first()) else {
            return false;
        };
        let allow_sticks = matches!(cap, Capture::Single(_) | Capture::Wizard(_));
        let was_active = self.analog.is_active();
        if let Some(tok) = self.analog.poll(pad, allow_sticks, now) {
            self.handle_captured_pad(tok);
            return true;
        }
        was_active || self.analog.is_active()
    }

    /// Resets one hotspot back to its default binding.
    pub fn reset_single(&mut self, idx: usize) {
        let spec = self.spec();
        let Some(h) = spec.hotspots.get(idx) else { return };
        if let Some(ctrl) = &mut self.core_controls {
            let names = ctrl.control_names();
            if let Some(ci) = names.iter().position(|&n| n == h.id) {
                ctrl.set_pad_name(ci, h.default_pad);
                self.save_core_controls();
                self.note =
                    Some(format!("Reset {} to default ({})", h.label, pretty_pad(h.default_pad)));
            }
        }
    }

    /// Resets the entire active console mapping to defaults.
    pub fn reset_console_defaults(&mut self) {
        {
            let ControlScope::System(sys) = self.scope;
            let spec = spec_for_system(SYSTEMS[sys].folder);
            let defaults = if let Some((name, buttons)) = self.profile_core {
                Some(Controls::new(name, buttons, spec.axes))
            } else {
                SYSTEMS
                    .get(sys)
                    .and_then(|s| s.cores.first())
                    .and_then(|player| player.core().ok())
                    .map(|core| Controls::new(core.emulator.name, core.emulator.buttons, spec.axes))
            };
            if let Some(ctrl) = defaults {
                self.core_controls = Some(ctrl);
                self.save_core_controls();
                self.note = Some(format!("{} controls reset to defaults", SYSTEMS[sys].label));
            }
        }
    }

    /// Adjusts deadzone / range / trigger threshold on the active console (or returns `false` if Global).
    pub fn step_tuning(&mut self, which: u8, delta: i8) -> bool {
        {
            let Some(ctrl) = &mut self.core_controls else { return false };
            match which {
                0 => {
                    let next = (i16::from(ctrl.deadzone()) + i16::from(delta)).clamp(0, 45) as u8;
                    ctrl.set_deadzone(next);
                }
                1 => {
                    let next = (i16::from(ctrl.range()) + i16::from(delta)).clamp(60, 140) as u8;
                    ctrl.set_range(next);
                }
                2 => {
                    let next = (i16::from(ctrl.trigger_threshold()) + i16::from(delta))
                        .clamp(15, 90) as u8;
                    ctrl.set_trigger_threshold(next);
                }
                _ => return false,
            }
            self.save_core_controls();
            true
        }
    }

    /// Handles a raw captured keyboard key name while `self.capture.is_some()`.
    pub fn handle_captured_key(&mut self, key_name: &str) {
        let Some(cap) = self.capture else { return };
        self.analog.reset_hold();
        if key_name == "Escape" {
            match cap {
                Capture::Wizard(idx) => {
                    let next = idx + 1;
                    let len = self.spec().hotspots.len();
                    if next < len {
                        self.focused = next;
                        self.capture = Some(Capture::Wizard(next));
                        self.note = Some(format!(
                            "Skipped. Guided Setup ({}/{}): Press or hold stick for {} (Esc skips)",
                            next + 1,
                            len,
                            self.spec().hotspots[next].label
                        ));
                    } else {
                        self.capture = None;
                        self.analog.clear();
                        self.note = Some("Guided setup finished!".into());
                    }
                }
                _ => {
                    self.capture = None;
                    self.analog.clear();
                    self.note = Some("Binding cancelled".into());
                }
            }
            return;
        }
        match cap {
            Capture::Single(idx) => {
                self.apply_binding(idx, None, Some(key_name));
                self.capture = None;
                self.analog.clear();
            }
            Capture::Wizard(idx) => {
                self.apply_binding(idx, None, Some(key_name));
                self.advance_wizard(idx);
            }
            Capture::HotkeyKey(act) => {
                self.hotkeys.set_key(act, key_name);
                self.save_hotkeys();
                self.capture = None;
                self.analog.clear();
                self.note = Some(format!("{} key set to {}", act.label(), pretty_key(key_name)));
            }
            Capture::HotkeyEnable | Capture::HotkeyPad(_) => {
                self.capture = None;
                self.analog.clear();
                self.note = Some("Press a gamepad button for gamepad hotkeys".into());
            }
        }
    }

    /// Handles a raw captured standard-pad input name while `self.capture.is_some()`.
    pub fn handle_captured_pad(&mut self, pad_name: &str) {
        let Some(cap) = self.capture else { return };
        self.analog.reset_hold();
        match cap {
            Capture::Single(idx) => {
                self.apply_binding(idx, Some(pad_name), None);
                self.capture = None;
                self.analog.clear();
            }
            Capture::Wizard(idx) => {
                self.apply_binding(idx, Some(pad_name), None);
                self.advance_wizard(idx);
            }
            Capture::HotkeyEnable => {
                if let Some(p) = PadInput::parse(pad_name) {
                    self.hotkeys.enable = p;
                    self.save_hotkeys();
                    self.note = Some(format!("Hotkey Enable set to {}", p.label()));
                }
                self.capture = None;
                self.analog.clear();
            }
            Capture::HotkeyPad(act) => {
                if let Some(p) = PadInput::parse(pad_name) {
                    self.hotkeys.set_pad(act, p);
                    self.save_hotkeys();
                    self.note = Some(format!("{} set to Hotkey + {}", act.label(), p.short()));
                }
                self.capture = None;
                self.analog.clear();
            }
            Capture::HotkeyKey(_) => {
                self.capture = None;
                self.analog.clear();
                self.note = Some("Press a keyboard key to bind keyboard hotkeys".into());
            }
        }
    }

    fn apply_binding(&mut self, idx: usize, pad_name: Option<&str>, key_name: Option<&str>) {
        let spec = self.spec();
        let Some(h) = spec.hotspots.get(idx) else { return };
        if let Some(ctrl) = &mut self.core_controls {
            let names = ctrl.control_names();
            if let Some(ci) = names.iter().position(|&n| n == h.id) {
                if let Some(p) = pad_name {
                    ctrl.set_pad_name(ci, p);
                    self.save_core_controls();
                    self.note = Some(format!("{} bound to {}", h.label, pretty_pad(p)));
                } else if let Some(k) = key_name {
                    ctrl.set_key_name(ci, k);
                    self.save_core_controls();
                    self.note = Some(format!("{} bound to {}", h.label, pretty_key(k)));
                }
                return;
            }
        }
        // Global scope notice
        if let Some(p) = pad_name {
            self.note = Some(format!(
                "Global {} tested: {} (pick a console tab to customize core mappings)",
                h.label,
                pretty_pad(p)
            ));
        } else if let Some(k) = key_name {
            self.note = Some(format!(
                "Global {} tested: {} (pick a console tab to customize core mappings)",
                h.label,
                pretty_key(k)
            ));
        }
    }

    fn advance_wizard(&mut self, idx: usize) {
        let spec = self.spec();
        // The other players' coins and starts are only for the keyboard, as each has a gamepad.
        let of_others = |id: &str| {
            let number = id.strip_prefix("start").or_else(|| id.strip_prefix("coin"));
            number.is_some_and(|n| n.parse::<u8>().is_ok())
        };
        let left = spec.hotspots.iter().skip(idx + 1);
        let next = idx + 1 + left.take_while(|h| of_others(h.id)).count();
        if next < spec.hotspots.len() {
            self.focused = next;
            self.capture = Some(Capture::Wizard(next));
            self.note = Some(format!(
                "Guided Setup ({}/{}): Press or hold stick for {} (Esc skips)",
                next + 1,
                spec.hotspots.len(),
                spec.hotspots[next].label
            ));
        } else {
            self.capture = None;
            self.analog.clear();
            self.note = Some(format!("All {} controls mapped and saved!", spec.hotspots.len()));
        }
    }

    /// Total rows in the Hotkeys & Combos tab:
    /// 0: Hotkey Enable, 1: Block Delay, 2: Menu Combo, 3: Quit Combo, 4: Guide Opens Menu,
    /// 5..16: 11 HotkeyAction rows, 16: Reset Hotkeys.
    pub const fn hotkey_row_count() -> usize {
        5 + HotkeyAction::ALL.len() + 1
    }

    /// Activates the currently selected Hotkeys row on button press (`A` / Enter).
    pub fn activate_hotkey_row(&mut self, row: usize) {
        self.hotkey_row = row;
        match row {
            0 => {
                self.hotkeys.enable = self.hotkeys.enable.step(1);
                self.save_hotkeys();
            }
            1 => {
                self.hotkeys.block_delay = (self.hotkeys.block_delay + 1) % 16;
                self.save_hotkeys();
            }
            2 => {
                self.hotkeys.menu_combo = self.hotkeys.menu_combo.step(1);
                self.save_hotkeys();
            }
            3 => {
                self.hotkeys.quit_combo = self.hotkeys.quit_combo.step(1);
                self.save_hotkeys();
            }
            4 => {
                self.hotkeys.guide_opens_menu = !self.hotkeys.guide_opens_menu;
                self.save_hotkeys();
            }
            r if r >= 5 && r < 5 + HotkeyAction::ALL.len() => {
                let act = HotkeyAction::ALL[r - 5];
                self.capture = Some(Capture::HotkeyPad(act));
                self.analog.arm_next();
                self.note = Some(format!(
                    "Press a gamepad button for {} (paired with Hotkey Enable; Esc cancels)",
                    act.label()
                ));
            }
            _ => {
                self.hotkeys = Hotkeys::default();
                self.save_hotkeys();
                self.note = Some("Hotkeys & combos reset to defaults".into());
            }
        }
    }

    /// Steps the active console scope (`Global -> NES -> SNES -> ...`) with wrap-around.
    pub fn step_scope(&mut self, delta: isize) {
        let scopes = self.visible_scopes();
        if scopes.is_empty() {
            return;
        }
        let cur = scopes.iter().position(|&s| s == self.scope).unwrap_or(0) as isize;
        let next = scopes[(cur + delta).rem_euclid(scopes.len() as isize) as usize];
        self.set_scope(next);
    }

    /// Returns the exact 3 visual columns rendered in Gamepad (`Pad`) mode:
    /// - `left`: D-Pad, then Left Stick (vertical stack)
    /// - `center`: Shoulders and Center buttons (2-row x up-to-3-col horizontal grid)
    /// - `right`: Face buttons, then Right Stick (vertical stack)
    pub fn spatial_columns(&self) -> (Vec<usize>, Vec<usize>, Vec<usize>) {
        let hs = self.spec().hotspots;
        let mut left = Vec::new();
        let mut center = Vec::new();
        let mut right = Vec::new();
        for grp in [ControlGroup::Dpad, ControlGroup::LeftStick] {
            for (i, h) in hs.iter().enumerate() {
                if h.group == grp {
                    left.push(i);
                }
            }
        }
        for (i, h) in hs.iter().enumerate() {
            if matches!(h.group, ControlGroup::Shoulders | ControlGroup::Center) {
                center.push(i);
            }
        }
        for grp in [ControlGroup::Face, ControlGroup::RightStick] {
            for (i, h) in hs.iter().enumerate() {
                if h.group == grp {
                    right.push(i);
                }
            }
        }
        (left, center, right)
    }

    /// How many analog calibration rows (`Deadzone`, `Range`, optional `Trigger`) are shown for
    /// the active controller (`0` for digital-only pads).
    #[must_use]
    pub fn tuning_count(&self) -> u8 {
        let spec = self.spec();
        if spec.sticks.is_empty() && spec.triggers.is_empty() {
            0
        } else {
            2 + u8::from(!spec.triggers.is_empty())
        }
    }

    /// True 2D spatial movement across the 3 rendered columns in `Pad` mode, plus the bottom
    /// analog tuning rows (Deadzone / Range / Trigger) when the active controller has analog inputs.
    /// Returns `true` ONLY when pressing `Left` from the leftmost column should return focus
    /// to the Settings sidebar.
    fn step_spatial(&mut self, button: Button) -> bool {
        let (left, center, right) = self.spatial_columns();
        let gcols = center.len().clamp(1, 3);
        let tuning = self.tuning_count();

        if let Some(t) = self.tuning_focus {
            match button {
                Button::Up => {
                    if t > 0 {
                        self.tuning_focus = Some(t - 1);
                    } else {
                        self.tuning_focus = None;
                    }
                }
                Button::Down => {
                    if t + 1 < tuning {
                        self.tuning_focus = Some(t + 1);
                    } else {
                        self.tuning_focus = None;
                    }
                }
                Button::Left => {
                    let _ = self.step_tuning(t, -5);
                }
                Button::Right => {
                    let _ = self.step_tuning(t, 5);
                }
                _ => {}
            }
            return false;
        }

        if let Some(row) = left.iter().position(|&i| i == self.focused) {
            match button {
                Button::Up => self.focused = left[(row + left.len() - 1) % left.len()],
                Button::Down => {
                    if row + 1 < left.len() {
                        self.focused = left[row + 1];
                    } else if tuning > 0 {
                        self.tuning_focus = Some(0);
                    } else {
                        self.focused = left[0];
                    }
                }
                Button::Left => return true,
                Button::Right => {
                    if !center.is_empty() {
                        let grow = usize::from(row > 0 && center.len() > gcols);
                        self.focused = center[(grow * gcols).min(center.len() - 1)];
                    } else if !right.is_empty() {
                        self.focused = right[row.min(right.len() - 1)];
                    }
                }
                _ => {}
            }
            return false;
        }

        if let Some(pos) = center.iter().position(|&i| i == self.focused) {
            let (c, r) = (pos % gcols, pos / gcols);
            match button {
                Button::Left => {
                    if c > 0 {
                        self.focused = center[pos - 1];
                    } else if !left.is_empty() {
                        self.focused = left[r.min(left.len() - 1)];
                    } else {
                        return true;
                    }
                }
                Button::Right => {
                    if c + 1 < gcols && pos + 1 < center.len() {
                        self.focused = center[pos + 1];
                    } else if !right.is_empty() {
                        self.focused = right[r.min(right.len() - 1)];
                    }
                }
                Button::Down => {
                    if pos + gcols < center.len() {
                        self.focused = center[pos + gcols];
                    } else if tuning > 0 {
                        self.tuning_focus = Some(0);
                    } else {
                        self.focused = center[c.min(center.len() - 1)];
                    }
                }
                Button::Up => {
                    if pos >= gcols {
                        self.focused = center[pos - gcols];
                    } else if tuning > 0 {
                        self.tuning_focus = Some(tuning - 1);
                    } else {
                        let mut last = c;
                        while last + gcols < center.len() {
                            last += gcols;
                        }
                        self.focused = center[last.min(center.len() - 1)];
                    }
                }
                _ => {}
            }
            return false;
        }

        if let Some(row) = right.iter().position(|&i| i == self.focused) {
            match button {
                Button::Up => self.focused = right[(row + right.len() - 1) % right.len()],
                Button::Down => {
                    if row + 1 < right.len() {
                        self.focused = right[row + 1];
                    } else if tuning > 0 {
                        self.tuning_focus = Some(0);
                    } else {
                        self.focused = right[0];
                    }
                }
                Button::Left => {
                    if !center.is_empty() {
                        let grow = usize::from(row > 0 && center.len() > gcols);
                        let end = ((grow + 1) * gcols).min(center.len()) - 1;
                        self.focused = center[end];
                    } else if !left.is_empty() {
                        self.focused = left[row.min(left.len() - 1)];
                    } else {
                        return true;
                    }
                }
                Button::Right => {}
                _ => {}
            }
            return false;
        }

        // Fallback if focused index wasn't in any column
        if let Some(&first) = left.first().or_else(|| center.first()).or_else(|| right.first()) {
            self.focused = first;
        }
        button == Button::Left
    }

    /// Navigates inside the Controller screen when focused in content (returns `true` if `Left`
    /// should return focus to the Settings sidebar).
    pub fn press_in_content(&mut self, button: Button, is_hotkeys_tab: bool) -> bool {
        if is_hotkeys_tab {
            let n = Self::hotkey_row_count();
            match button {
                Button::Up => self.hotkey_row = (self.hotkey_row + n - 1) % n,
                Button::Down => self.hotkey_row = (self.hotkey_row + 1) % n,
                Button::Left => return true,
                Button::South => self.activate_hotkey_row(self.hotkey_row),
                Button::West
                    if self.hotkey_row >= 5 && self.hotkey_row < 5 + HotkeyAction::ALL.len() =>
                {
                    let act = HotkeyAction::ALL[self.hotkey_row - 5];
                    self.hotkeys.set_pad(act, PadInput::None);
                    self.save_hotkeys();
                    self.note = Some(format!("Cleared gamepad hotkey for {}", act.label()));
                }
                _ => {}
            }
            return false;
        }
        let len = self.spec().hotspots.len();
        if len == 0 {
            return button == Button::Left;
        }
        match button {
            Button::Up | Button::Down | Button::Left | Button::Right => {
                return self.step_spatial(button);
            }
            Button::L1 => self.step_scope(-1),
            Button::R1 => self.step_scope(1),
            Button::South => {
                if let Some(t) = self.tuning_focus {
                    let _ = self.step_tuning(t, 5);
                } else {
                    self.start_bind(self.focused);
                }
            }
            Button::East if self.tuning_focus.is_some() => {
                self.tuning_focus = None;
            }
            Button::West => {
                if self.tuning_focus.is_none() {
                    self.reset_single(self.focused);
                }
            }
            Button::North => self.start_wizard(),
            Button::Select => {
                self.mode = match self.mode {
                    ControlUiMode::Gui => ControlUiMode::Gamepad,
                    ControlUiMode::Gamepad => ControlUiMode::Gui,
                };
            }
            _ => {}
        }
        false
    }

    /// Data dir reference.
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }
}

/// Evaluates whether a standard-pad binding token (`"south"`, `"left_up"`, `"l2"`, ...) is
/// currently held on a live [`PadSnapshot`].
pub fn is_pad_token_pressed(token: &str, pad: &PadSnapshot) -> bool {
    let bit = |b: Button| {
        let idx = match b {
            Button::Up => 0,
            Button::Down => 1,
            Button::Left => 2,
            Button::Right => 3,
            Button::South => 4,
            Button::East => 5,
            Button::West => 6,
            Button::North => 7,
            Button::L1 => 8,
            Button::R1 => 9,
            Button::L2 => 10,
            Button::R2 => 11,
            Button::Start => 12,
            Button::Select => 13,
        };
        pad.buttons & (1u32 << idx) != 0
    };
    match token.to_ascii_lowercase().as_str() {
        "up" => bit(Button::Up),
        "down" => bit(Button::Down),
        "left" => bit(Button::Left),
        "right" => bit(Button::Right),
        "south" => bit(Button::South),
        "east" => bit(Button::East),
        "west" => bit(Button::West),
        "north" => bit(Button::North),
        "l1" => bit(Button::L1),
        "r1" => bit(Button::R1),
        "l2" => bit(Button::L2) || pad.triggers[0] > 0.35,
        "r2" => bit(Button::R2) || pad.triggers[1] > 0.35,
        "l3" => pad.buttons & PAD_L3 != 0,
        "r3" => pad.buttons & PAD_R3 != 0,
        "guide" => pad.buttons & PAD_GUIDE != 0,
        "start" => bit(Button::Start),
        "select" => bit(Button::Select),
        "left_up" => pad.sticks[1] > 0.45,
        "left_down" => pad.sticks[1] < -0.45,
        "left_left" => pad.sticks[0] < -0.45,
        "left_right" => pad.sticks[0] > 0.45,
        "right_up" => pad.sticks[3] > 0.45,
        "right_down" => pad.sticks[3] < -0.45,
        "right_left" => pad.sticks[2] < -0.45,
        "right_right" => pad.sticks[2] > 0.45,
        _ => false,
    }
}

/// Formats a standard-pad binding token cleanly for compact badges.
pub fn pretty_pad(raw: &str) -> String {
    let tok = raw.split_whitespace().next().unwrap_or("");
    match tok.to_ascii_lowercase().as_str() {
        "" | "none" => "Unbound".into(),
        "south" => "South (A)".into(),
        "east" => "East (B)".into(),
        "west" => "West (X)".into(),
        "north" => "North (Y)".into(),
        "up" => "D-Up".into(),
        "down" => "D-Down".into(),
        "left" => "D-Left".into(),
        "right" => "D-Right".into(),
        "l1" => "L1".into(),
        "r1" => "R1".into(),
        "l2" => "L2".into(),
        "r2" => "R2".into(),
        "l3" => "L3".into(),
        "r3" => "R3".into(),
        "start" => "Start".into(),
        "select" => "Select".into(),
        "left_up" => "LS Up".into(),
        "left_down" => "LS Down".into(),
        "left_left" => "LS Left".into(),
        "left_right" => "LS Right".into(),
        "right_up" => "RS Up".into(),
        "right_down" => "RS Down".into(),
        "right_left" => "RS Left".into(),
        "right_right" => "RS Right".into(),
        other => other.to_owned(),
    }
}

/// Formats a `KeyCode` name cleanly for UI display.
pub fn pretty_key(raw: &str) -> String {
    let tok = raw.split_whitespace().next().unwrap_or("");
    if tok.is_empty() || tok.eq_ignore_ascii_case("none") {
        return "None".into();
    }
    let s = tok
        .strip_prefix("Key")
        .or_else(|| tok.strip_prefix("Digit"))
        .or_else(|| tok.strip_prefix("Arrow"))
        .unwrap_or(tok);
    match s {
        "NumpadEnter" => "NumEnter".into(),
        "Backspace" => "Bksp".into(),
        other => other.to_owned(),
    }
}

fn default_key_for_pad(pad: &str) -> &'static str {
    match pad {
        "up" => "Up / W",
        "down" => "Down / S",
        "left" => "Left / A",
        "right" => "Right / D",
        "south" => "Z",
        "east" => "X",
        "west" => "C",
        "north" => "V",
        "l1" => "1",
        "r1" => "2",
        "l2" => "Q",
        "r2" => "E",
        "l3" => "F",
        "r3" => "H",
        "start" => "Enter",
        "select" => "Bksp",
        "left_up" => "W",
        "left_down" => "S",
        "left_left" => "A",
        "left_right" => "D",
        "right_up" => "I",
        "right_down" => "K",
        "right_left" => "J",
        "right_right" => "L",
        _ => "-",
    }
}

/// Available combo presets step helper.
pub fn combo_step_by(combo: Combo, by: isize) -> Combo {
    combo.step(by)
}

/// Formats a compact list of the player's currently configured in-game shortcuts (gamepad + keyboard)
/// for display at the bottom of the Settings and Pause menus.
#[must_use]
pub fn live_shortcut_summary(hk: &Hotkeys) -> Vec<(&'static str, String)> {
    let chord = |act: HotkeyAction| -> Option<String> {
        let p = hk.pad_for(act);
        if p == PadInput::None {
            return None;
        }
        if hk.enable != PadInput::None && hk.enable != p {
            Some(format!("{} + {}", hk.enable.short(), p.short()))
        } else {
            Some(p.short().to_owned())
        }
    };
    let join_pair = |pad: Option<String>, key: Option<&str>| -> Option<String> {
        let key = key.filter(|k| !k.is_empty());
        match (pad, key) {
            (Some(p), Some(k)) => Some(format!("{p} / {k}")),
            (Some(p), None) => Some(p),
            (None, Some(k)) => Some(k.to_owned()),
            (None, None) => None,
        }
    };

    let mut out = Vec::with_capacity(5);

    // Pause / In-Game Menu toggle
    let menu_pad = if hk.menu_combo != Combo::None {
        Some(hk.menu_combo.label().to_owned())
    } else if let Some(c) = chord(HotkeyAction::Menu) {
        Some(c)
    } else if hk.guide_opens_menu {
        Some("Guide".to_owned())
    } else {
        None
    };
    let menu_key = match hk.key_for(HotkeyAction::Menu) {
        "" => "Esc",
        k => k,
    };
    if let Some(v) = join_pair(menu_pad, Some(menu_key)) {
        out.push(("Menu", v));
    }

    // Exit Game combo
    let quit_pad = if hk.quit_combo != Combo::None {
        Some(hk.quit_combo.label().to_owned())
    } else {
        chord(HotkeyAction::Quit)
    };
    if let Some(v) = join_pair(quit_pad, Some(hk.key_for(HotkeyAction::Quit))) {
        out.push(("Exit Game", v));
    }

    // Save State
    if let Some(v) =
        join_pair(chord(HotkeyAction::SaveState), Some(hk.key_for(HotkeyAction::SaveState)))
    {
        out.push(("Save State", v));
    }

    // Load State
    if let Some(v) =
        join_pair(chord(HotkeyAction::LoadState), Some(hk.key_for(HotkeyAction::LoadState)))
    {
        out.push(("Load State", v));
    }

    // Fast-Forward
    if let Some(v) = join_pair(
        chord(HotkeyAction::FastForwardHold).or_else(|| chord(HotkeyAction::FastForwardToggle)),
        Some(hk.key_for(HotkeyAction::FastForwardHold)),
    ) {
        out.push(("Fast-Fwd", v));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_eight_controller_specs_decode_to_valid_png_and_match_core_controls() {
        let specs = [
            &SPEC_STANDARD,
            spec_for_system("nes"),
            spec_for_system("snes"),
            spec_for_system("md"),
            spec_for_system("n64"),
            spec_for_system("xbox"),
            spec_for_system("sms"),
            spec_for_system("sg1000"),
        ];
        for spec in specs {
            let img = crate::draw::Image::png(spec.png);
            assert!(img.is_some(), "PNG decode failed for {}", spec.key);
            assert!(!spec.hotspots.is_empty(), "empty hotspots for {}", spec.key);
            for h in spec.hotspots {
                assert!(
                    (0.0..=1.0).contains(&h.x) && (0.0..=1.0).contains(&h.y),
                    "{} {}",
                    spec.key,
                    h.id
                );
            }
        }
        // Verify loaded dynamic cores (if any) have hotspots matching Controls::control_names()
        for sys in SYSTEMS.iter() {
            let Ok(core) = sys.cores[0].core() else { continue };
            let spec = spec_for_system(sys.folder);
            if spec.key == "standard" {
                continue;
            }
            let ctrl = Controls::new(core.emulator.name, core.emulator.buttons, spec.axes);
            let names = ctrl.control_names();
            for h in spec.hotspots {
                assert!(
                    names.contains(&h.id),
                    "hotspot '{}' missing from {} control_names {:?}",
                    h.id,
                    sys.folder,
                    names
                );
            }
        }
    }

    #[test]
    fn dynamic_toml_layout_parses_hotspots_and_sticks() {
        let toml = r#"
version = 1
emulator = "at00emu"
viewbox = [400, 260]

[[control]]
id = "up"
label = "Up"
group = "dpad"
x = 0.415
y = 0.408
r = 0.036

[[control]]
id = "fire"
label = "Fire"
group = "face"
x = 0.260
y = 0.323
r = 0.042

[[stick]]
id = "left"
label = "5200 Stick"
x_axis = ["stick_left", "stick_right"]
y_axis = ["stick_down", "stick_up"]
x = 0.415
y = 0.569
r = 0.115
gate = "circle"
"#;
        let spec = parse_dynamic_spec("atari2600", "Atari", toml, None, STANDARD_PNG)
            .expect("parsed layout");
        assert_eq!(spec.hotspots[0].id, "up");
        let ids: Vec<_> = spec.hotspots.iter().skip(2).map(|h| (h.id, h.default_pad)).collect();
        let stick = [
            ("stick_left", "left_left"),
            ("stick_right", "left_right"),
            ("stick_down", "left_down"),
            ("stick_up", "left_up"),
        ];
        assert_eq!(ids, stick, "a stick's directions are controls too");
        assert_eq!(spec.hotspots[1].group, ControlGroup::Face);
        assert_eq!(spec.sticks.len(), 1);
        assert_eq!(spec.axes.len(), 2);
    }

    #[test]
    fn guided_wizard_walks_every_button_and_saves_controls_txt() {
        let tmp = tempfile::tempdir().expect("tempdir");
        static NES_BTNS: [forge_app::standalone::Button; 8] = [
            forge_app::standalone::Button { name: "up", pad: "up" },
            forge_app::standalone::Button { name: "down", pad: "down" },
            forge_app::standalone::Button { name: "left", pad: "left" },
            forge_app::standalone::Button { name: "right", pad: "right" },
            forge_app::standalone::Button { name: "select", pad: "select" },
            forge_app::standalone::Button { name: "start", pad: "start" },
            forge_app::standalone::Button { name: "b", pad: "south" },
            forge_app::standalone::Button { name: "a", pad: "east" },
        ];
        let mut ed = ControllerEditor::for_in_game(
            tmp.path().to_owned(),
            true,
            0,
            "nesemu",
            &NES_BTNS,
            None,
            ControlUiMode::Gui,
        );
        ed.start_wizard();
        assert_eq!(ed.capture, Some(Capture::Wizard(0)));
        ed.handle_captured_pad("up");
        assert_eq!(ed.capture, Some(Capture::Wizard(1)));
        ed.handle_captured_key("Escape"); // skips step 1
        assert_eq!(ed.capture, Some(Capture::Wizard(2)));
        // In-game controls stay isolated in profile-managed memory (never clobbering controls.txt)
        assert!(ed.take_controls_dirty(), "managed controls should be marked dirty after bind");
        assert!(ed.controls_text().is_some_and(|t| !t.is_empty()));
        let saved = tmp.path().join("nesemu/controls.txt");
        assert!(!saved.exists(), "profile-managed in-game bind must not write global controls.txt");
    }

    fn pad_with(sticks: [f32; 4], triggers: [f32; 2]) -> PadSnapshot {
        PadSnapshot { name: "Test Pad".into(), buttons: 0, sticks, triggers }
    }

    #[test]
    fn analog_capture_rejects_light_touch_diagonals_and_brief_flicks() {
        let mut cap = AnalogCapture::default();
        cap.arm_next();
        let t0 = Instant::now();
        let neutral = pad_with([0.0; 4], [0.0; 2]);
        assert_eq!(cap.poll(&neutral, true, t0), None);

        // Light touch (0.55) held for 1 second never registers
        let light = pad_with([0.0, 0.0, 0.0, 0.55], [0.0, 0.0]);
        assert_eq!(cap.poll(&light, true, t0 + Duration::from_millis(16)), None);
        assert_eq!(cap.poll(&light, true, t0 + Duration::from_secs(1)), None);
        assert!(cap.progress(t0 + Duration::from_secs(1)).is_none());

        // Diagonal (0.85, 0.85) held for 1 second never registers
        let diag = pad_with([0.0, 0.0, 0.85, 0.85], [0.0, 0.0]);
        assert_eq!(cap.poll(&diag, true, t0 + Duration::from_millis(1100)), None);
        assert_eq!(cap.poll(&diag, true, t0 + Duration::from_millis(2000)), None);

        // Brief flick (0.95 for 200ms then release) never registers
        let up = pad_with([0.0, 0.0, 0.05, 0.95], [0.0, 0.0]);
        assert_eq!(cap.poll(&up, true, t0 + Duration::from_millis(2100)), None);
        assert_eq!(cap.poll(&up, true, t0 + Duration::from_millis(2300)), None);
        assert!(cap.progress(t0 + Duration::from_millis(2300)).is_some());
        assert_eq!(cap.poll(&neutral, true, t0 + Duration::from_millis(2320)), None);
        assert!(cap.progress(t0 + Duration::from_millis(2320)).is_none());
    }

    #[test]
    fn analog_capture_requires_hold_and_center_settle_across_c_buttons() {
        let mut cap = AnalogCapture::default();
        cap.arm_next();
        let t0 = Instant::now();
        let r_up = pad_with([0.0, 0.0, 0.04, 0.96], [0.0, 0.0]);
        let r_down = pad_with([0.0, 0.0, -0.02, -0.94], [0.0, 0.0]);
        let neutral = pad_with([0.0, 0.0, 0.01, -0.02], [0.0, 0.0]);
        // Pad starts at neutral when capture begins
        assert_eq!(cap.poll(&neutral, true, t0), None);

        // Hold Right Stick Up for 400ms -> commits "right_up"
        let t_up = t0 + Duration::from_millis(20);
        assert_eq!(cap.poll(&r_up, true, t_up), None);
        assert_eq!(cap.poll(&r_up, true, t_up + Duration::from_millis(200)), None);
        let prog = cap.progress(t_up + Duration::from_millis(200)).expect("progress");
        assert_eq!(prog.token, "right_up");
        assert!((prog.progress - 0.5).abs() < 0.05);
        assert_eq!(cap.poll(&r_up, true, t_up + STICK_HOLD), Some("right_up"));

        // Staying held on Right Stick Up NEVER double-fires (latched waiting for center)
        assert_eq!(cap.waiting_for_center(), Some("Right Stick"));
        assert_eq!(cap.poll(&r_up, true, t_up + STICK_HOLD + Duration::from_secs(1)), None);
        assert_eq!(cap.waiting_for_center(), Some("Right Stick"));

        // Passing briefly through neutral (20ms) then spring-back bouncing to Down (40ms) never registers
        let t_rel = t_up + Duration::from_millis(1600);
        assert_eq!(cap.poll(&neutral, true, t_rel), None);
        assert_eq!(cap.poll(&r_down, true, t_rel + Duration::from_millis(20)), None);
        assert_eq!(cap.poll(&r_down, true, t_rel + Duration::from_millis(60)), None);

        // Settle cleanly in neutral for 80ms -> re-arms!
        let t_settle = t_rel + Duration::from_millis(100);
        assert_eq!(cap.poll(&neutral, true, t_settle), None);
        assert_eq!(cap.poll(&neutral, true, t_settle + STICK_CENTER_SETTLE), None);
        assert_eq!(cap.waiting_for_center(), None);

        // Now deliberate hold on Right Stick Down for 400ms commits "right_down"!
        let t_down = t_settle + STICK_CENTER_SETTLE + Duration::from_millis(20);
        assert_eq!(cap.poll(&r_down, true, t_down), None);
        assert_eq!(cap.poll(&r_down, true, t_down + STICK_HOLD), Some("right_down"));
    }

    #[test]
    fn analog_capture_latches_already_deflected_stick_on_start() {
        let mut cap = AnalogCapture::default();
        cap.arm_next();
        let t0 = Instant::now();
        let l_left = pad_with([-0.95, 0.02, 0.0, 0.0], [0.0, 0.0]);
        let neutral = pad_with([0.0; 4], [0.0; 2]);

        // Stick was already held Left when capture started -> must NOT register until centered!
        assert_eq!(cap.poll(&l_left, true, t0), None);
        assert_eq!(cap.waiting_for_center(), Some("Left Stick"));
        assert_eq!(cap.poll(&l_left, true, t0 + Duration::from_secs(2)), None);

        // Return to center and settle -> then holding Left registers
        let t1 = t0 + Duration::from_millis(2100);
        assert_eq!(cap.poll(&neutral, true, t1), None);
        assert_eq!(cap.poll(&neutral, true, t1 + STICK_CENTER_SETTLE), None);
        let t2 = t1 + STICK_CENTER_SETTLE + Duration::from_millis(16);
        assert_eq!(cap.poll(&l_left, true, t2), None);
        assert_eq!(cap.poll(&l_left, true, t2 + STICK_HOLD), Some("left_left"));
    }

    #[test]
    fn analog_trigger_ignores_light_graze_and_requires_release() {
        let mut cap = AnalogCapture::default();
        cap.arm_next();
        let t0 = Instant::now();
        let off = pad_with([0.0; 4], [0.05, 0.0]);
        let graze = pad_with([0.0; 4], [0.40, 0.0]);
        let full = pad_with([0.0; 4], [0.92, 0.0]);
        assert_eq!(cap.poll(&off, true, t0), None);

        assert_eq!(cap.poll(&graze, true, t0 + Duration::from_millis(20)), None);
        assert_eq!(cap.poll(&graze, true, t0 + Duration::from_secs(1)), None);

        let t1 = t0 + Duration::from_millis(1100);
        assert_eq!(cap.poll(&full, true, t1), None);
        assert_eq!(cap.poll(&full, true, t1 + TRIGGER_HOLD), Some("l2"));
        // Still held -> does not re-fire
        assert_eq!(cap.poll(&full, true, t1 + Duration::from_secs(1)), None);
        // Release -> re-arms -> full pull again commits
        let t2 = t1 + Duration::from_millis(1200);
        assert_eq!(cap.poll(&off, true, t2), None);
        assert_eq!(cap.poll(&full, true, t2 + Duration::from_millis(20)), None);
        assert_eq!(
            cap.poll(&full, true, t2 + Duration::from_millis(20) + TRIGGER_HOLD),
            Some("l2")
        );
    }

    #[test]
    fn gamepad_mode_navigates_in_true_2d_columns_and_exits_left_only_from_leftmost() {
        let tmp = tempfile::tempdir().expect("tempdir");
        // N64 is system index 3 ("n64")
        let n64_idx = SYSTEMS.iter().position(|s| s.folder == "n64").expect("n64");
        let mut ed = ControllerEditor::new(
            tmp.path().to_owned(),
            true,
            vec![0, n64_idx],
            ControlUiMode::Gamepad,
        );
        ed.set_scope(ControlScope::System(n64_idx));
        let (left, center, right) = ed.spatial_columns();
        assert!(!left.is_empty() && !center.is_empty() && !right.is_empty());

        // Starts in left column (D-Up)
        assert_eq!(ed.focused, left[0]);
        // Down stays strictly inside left column
        assert!(!ed.press_in_content(Button::Down, false));
        assert_eq!(ed.focused, left[1]);
        // Right moves to center grid (never drops out)
        assert!(!ed.press_in_content(Button::Right, false));
        assert!(center.contains(&ed.focused));
        // Move right through center grid until reaching right column
        for _ in 0..4 {
            assert!(!ed.press_in_content(Button::Right, false));
        }
        assert!(right.contains(&ed.focused));
        // Pressing Left from Right column moves to Center column (does NOT exit to sidebar!)
        assert!(!ed.press_in_content(Button::Left, false));
        assert!(center.contains(&ed.focused));
        // Keep pressing Left until we cross back into Left column (still inside content)
        while !left.contains(&ed.focused) {
            assert!(!ed.press_in_content(Button::Left, false));
        }
        // Pressing Left ONLY when already in the Left column returns true (sidebar)
        assert!(ed.press_in_content(Button::Left, false));

        // Down from bottom of left/center enters analog tuning (Deadzone -> Range) and Up exits cleanly
        ed.focused = *left.last().expect("left last");
        assert!(!ed.press_in_content(Button::Down, false));
        assert_eq!(ed.tuning_focus, Some(0));
        assert!(!ed.press_in_content(Button::Down, false));
        assert_eq!(ed.tuning_focus, Some(1));
        assert!(!ed.press_in_content(Button::Up, false));
        assert_eq!(ed.tuning_focus, Some(0));
        assert!(!ed.press_in_content(Button::Up, false));
        assert_eq!(ed.tuning_focus, None);

        // LB/RB cycle console scopes cleanly (real consoles only, no universal Global scope).
        ed.press_in_content(Button::R1, false);
        assert_eq!(ed.scope, ControlScope::System(0));
        ed.press_in_content(Button::R1, false);
        assert_eq!(ed.scope, ControlScope::System(n64_idx));
    }
}
