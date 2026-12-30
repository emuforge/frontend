//! **The menu over a game**: the front end's own, in its look, made from what the game's session
//! gives (forge-app's `control::Control`):
//! - **Save States** right at the top: a visual 2x5 thumbnail grid with Save/Load mode toggle,
//!   timestamps, and slot deletion (`Control::delete_slot`).
//! - **Game Saves (SRM / Memory)**: multi-save backup profiles, restore, export, and import
//!   (including RetroArch RTC trailer normalization).
//! - **Scoped Controls**: interactive console controller SVG diagram with live gamepad highlights,
//!   Guided "Map All Buttons" wizard, and instant live reload (`Control::reload_controls`).
//! - **Categorized Settings**: frontend-grouped `Video`, `Audio`, `System`, `Enhancements`, and
//!   `Input` pages (cores still expose one flat list per Commandment 5) with descriptions and
//!   3-tier Core Default vs Per-Game overrides.
//! - **Report Compatibility / Bug**: checks the game's current hub status, lets the player pick a
//!   new stage or report a bug, and either saves the report to file later or opens a pre-filled
//!   GitHub issue URL immediately.
//!
//! The FORGE-01 shell draws all of this as a tactical retro-BIOS HUD over the frozen frame: a rail
//! (Resume, the pages, Screenshot, Quit) beside a detail pane, with a prompt bar under them, on
//! desktop and on mobile (stacked in portrait). The other shells keep their own layouts.

use forge_app::clock::Instant;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};

use forge_app::control::{Control, Itself, Target};
use forge_app::session::SettingNow;
use forge_app::shell::{
    Button, DisplayMetrics, DragPhase, GameMenu, InputSource, MenuFlow, PadSnapshot, Point,
};
use forge_app::touch_controls::{
    ScreenPlacement, TouchLayout, TouchMode, TouchOrientation, ViewportLayout, canonical_system,
    compute_viewport_for, console_theme, render_rgba,
};
use forge_menu::{SLOTS, Values};

use crate::controllers::{Capture, ControlUiMode, ControllerEditor};
use crate::controllers_view::{self, ControllerArt, CtrlHit};
use crate::core_settings::{self, SettingCategory};
use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::icons::{prompt, ui};
use crate::mobile::{FrameMetrics, Overscroll};
use crate::report::{self, CompatStage, PendingReport, ReportKind};
use crate::room_menu::RoomView;
use crate::saves::{self, SaveBackup};
use crate::setup::MobileCtrlTab;
use crate::theme::{DARK, THEME, Theme};
use forge_stream::room::ToRoom;

/// A page of the in-game pause menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Resume, Save States, Game Saves, Controls, settings categories, Report, Reset, Quit.
    Main,
    /// Save and load save states across all 10 slots.
    SaveStates,
    /// Battery / memory card save backup, restore, export, and import.
    GameSaves,
    /// The discs of the game, to put another one in.
    Discs,
    /// Controller and keyboard button mapping for this console.
    Controls,
    /// Settings for one category (Video, Audio, System, Enhancements, Input).
    Settings(SettingCategory),
    /// Compatibility and bug reporting.
    Report,
}

impl Page {
    fn title(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Main => t("game_menu.paused"),
            Self::SaveStates => t("game_menu.save_states"),
            Self::GameSaves => t("game_menu.game_saves"),
            Self::Discs => t("game_menu.swap_disc"),
            Self::Controls => t("game_menu.controls"),
            Self::Settings(cat) => cat.label(),
            Self::Report => t("game_menu.report"),
        }
    }

    fn has_slots(self) -> bool {
        self == Self::SaveStates
    }
}

/// What is asked before it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Soft reset the game.
    SoftReset,
    /// Hard power cycle the console.
    HardReset,
    /// Quit the game, back to the library.
    Quit,
    /// Delete a save state slot.
    DeleteSlot(usize),
    /// Restore all game overrides back to the core's Default profile.
    RestoreAllSettings,
    /// Restore this game's controller bindings back to the active profile/Default.
    RestoreControls,
    /// Save compatibility/bug report for later vs file now on GitHub.
    ReportAction(ReportKind, CompatStage),
}

impl Ask {
    fn question(self) -> String {
        use crate::i18n::{t, tf};
        match self {
            Self::SoftReset => t("game_menu.ask_soft_reset").into(),
            Self::HardReset => t("game_menu.ask_power_cycle").into(),
            Self::Quit => t("game_menu.ask_quit").into(),
            Self::DeleteSlot(slot) => {
                tf("game_menu.ask_delete_slot", &[("slot", &slot.to_string())])
            }
            Self::RestoreAllSettings => t("game_menu.ask_restore_settings").into(),
            Self::RestoreControls => t("game_menu.ask_restore_controls").into(),
            Self::ReportAction(ReportKind::Compatibility, stage) => {
                tf("game_menu.ask_report_compat", &[("stage", stage.label())])
            }
            Self::ReportAction(ReportKind::Bug, _) => t("game_menu.ask_report_bug").into(),
        }
    }

    fn buttons(self) -> (&'static str, &'static str) {
        use crate::i18n::t;
        match self {
            Self::ReportAction(_, _) => {
                (t("game_menu.save_keep_playing"), t("game_menu.file_now_github"))
            }
            Self::RestoreAllSettings | Self::RestoreControls => {
                (t("common.cancel"), t("game_menu.restore_defaults"))
            }
            _ => (t("common.no"), t("common.yes")),
        }
    }
}

/// What a row does when it is chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    /// The game goes on.
    Resume,
    /// Restart the game immediately to apply pending at-reset settings.
    ApplyRestart,
    /// Another page opens.
    Open(Page),
    /// It asks first.
    Ask(Ask),
    /// A setting, by its place in the session's list: choosing it goes to its next value.
    Setting(usize),
    /// A streaming setting, by its index in [`core_settings::STREAM_SETTINGS`].
    StreamSetting(usize),
    /// Cycle the active core profile for this game (`Default` or any named profile).
    CycleProfile(isize),
    /// Puts the disc at this place of [`MenuContext::discs`] in.
    Disc(usize),
    /// Take a screenshot right now.
    Screenshot,
    /// Create a named SRM backup snapshot.
    CreateSaveBackup,
    /// Restore SRM backup `idx`.
    RestoreSaveBackup(usize),
    /// Export current live SRM to `exports/`.
    ExportSave,
    /// Import an external save file `idx` from `exports/` or `imports/`.
    ImportSave(usize),
    /// Select a compatibility stage to report.
    ReportStage(CompatStage),
    /// File a general bug report for this game.
    ReportBug,
    /// Open the emuforge GitHub help guide in the browser.
    OpenHelp,
    /// Open selkies.io, the project a streamed game is carried by.
    OpenSelkies,
    /// Nothing: informational row.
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
    /// Where it is between its ends, for a setting that is a slider.
    pub slide: Option<Slide>,
    /// A colour of its own, such as a seat's player colour.
    pub colour: Option<crate::draw::Rgba>,
}

/// A setting that is a slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slide {
    value: i32,
    ends: (i32, i32),
    /// What a pointer can choose: each `by` from the first.
    by: i32,
}

impl Slide {
    /// Where it is, from 0 to 1.
    fn at(self) -> f32 {
        let (first, last) = self.ends;
        (self.value - first) as f32 / (last - first).max(1) as f32
    }

    /// The value where `x` is on `track`.
    fn value_at(self, track: Rect, x: f32) -> i32 {
        let (first, last) = self.ends;
        let at = ((x - track.x) / track.w.max(1.0)).clamp(0.0, 1.0);
        let steps = (last - first) as f32 / self.by as f32;
        (first + (at * steps).round() as i32 * self.by).min(last)
    }
}

impl Row {
    fn new(label: impl Into<String>, does: Does) -> Self {
        Self {
            label: label.into(),
            value: String::new(),
            detail: String::new(),
            does,
            slide: None,
            colour: None,
        }
    }

    fn value(mut self, value: impl Into<String>) -> Self {
        self.value = value.into();
        self
    }

    fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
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
    /// What is asked, and whether the right button ("Yes" / "File Now") is chosen.
    pub asking: Option<(Ask, bool)>,
    /// What was just done, or went wrong.
    pub said: String,
    /// The buttons that can be pressed.
    pub hint: String,
    /// Whether to use a lighter translucent backdrop so live video changes are visible.
    pub see_through: bool,
    /// Names of changed settings that require a game restart to take effect.
    pub pending_reset: Vec<String>,
    /// Live active hotkey combos (`("Menu", "L3 + R3 / F1")`, ...) shown at bottom of Main page.
    pub shortcuts: Vec<(&'static str, String)>,
}

/// Brings a disc here that is elsewhere: hears how far it is (in percent) and whether to stop, and
/// gives where it is then.
pub type FetchDisc = Arc<dyn Fn(&AtomicU32, &AtomicBool) -> Result<PathBuf, String> + Send + Sync>;

/// One of the discs of the game that is played.
#[derive(Clone)]
pub struct DiscChoice {
    /// What it is called ("Disc 2").
    pub name: String,
    /// Its file in the library.
    pub path: PathBuf,
    /// How it comes here, when it is on a server.
    pub fetch: Option<FetchDisc>,
}

/// A disc on its way into the drive.
struct ComingDisc {
    /// Its place in [`MenuContext::discs`].
    at: usize,
    there: Arc<AtomicU32>,
    shown: u32,
    stop: Arc<AtomicBool>,
    done: mpsc::Receiver<Result<PathBuf, String>>,
}

impl Drop for ComingDisc {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Context passed from [`crate::home::Home`] when a game launches so the pause menu knows the
/// system index, frontend data dir, canonical game identity, cached artwork, and session start time.
#[derive(Clone, Default)]
pub struct MenuContext {
    /// System index in [`crate::SYSTEMS`], if known.
    pub system_idx: Option<usize>,
    /// Frontend data directory (for `pending_reports.json`, `hotkeys.txt`, Android core dirs).
    pub frontend_data: PathBuf,
    /// Running on Android.
    pub android: bool,
    /// User-enabled Mobile Mode override (from Settings -> Appearance).
    pub mobile_mode: bool,
    /// Canonical emuforge title id (`golden-axe`, etc.), if available.
    pub title_id: Option<String>,
    /// Clean display title without region tags (e.g. `"Golden Axe"`).
    pub game_name: Option<String>,
    /// Canonical release tag (`world-564e51f6`, etc.), if available.
    pub release: Option<String>,
    /// How far the game is known to get, where that cannot be asked while it runs.
    pub stage: Option<CompatStage>,
    /// Timestamp when the running game session started.
    pub started_at: Option<Instant>,
    /// Cached game Hero artwork from the frontend library, if available.
    pub hero: Option<Arc<Image>>,
    /// Cached transparent game Logo artwork from the frontend library, if available.
    pub logo: Option<Arc<Image>>,
    /// Cached game Cover / Box artwork from the frontend library, if available.
    pub cover: Option<Arc<Image>>,
    /// The game's discs, if it has more than one.
    pub discs: Vec<DiscChoice>,
    /// The place of the one in the drive.
    pub disc: usize,
    /// Whether this game runs as a live server-side video stream (enables the Streaming settings
    /// tab and stream volume slider inside the InGame menu).
    pub streamed: bool,
}

/// Resolves the lazily rasterized emulator text wordmark (`<id>-text.svg`) for the active session.
fn resolve_pause_wordmark(ctx: &MenuContext, about: &str) -> Option<Arc<Image>> {
    ctx.system_idx
        .and_then(|s| crate::SYSTEMS.get(s))
        .and_then(|s| crate::style::emulator_wordmark_by_folder(s.folder))
        .or_else(|| {
            about.split_whitespace().next().and_then(crate::style::emulator_wordmark_by_folder)
        })
}

/// Draws a transparent game logo (left-aligned, aspect-fitted) inside `rect`.
fn draw_pause_logo(canvas: &mut Canvas<'_>, rect: Rect, logo: &Image) {
    let shape = logo.shape().max(0.2);
    let mut h = rect.h;
    let mut w = h * shape;
    if w > rect.w {
        w = rect.w;
        h = (w / shape).min(rect.h);
    }
    let place = Rect::new(rect.x, rect.y + (rect.h - h) * 0.5, w, h);
    canvas.image(place, logo, 1.0);
}

/// Hit targets inside the in-game pause menu.
#[derive(Clone, Copy, Debug)]
enum MenuHit {
    Item(usize),
    /// The slider of a row.
    Slide(usize),
    /// The volume's slider on FORGE-01's rail.
    RailSlide,
    SlotSave(usize),
    SlotLoad(usize),
    SlotDelete(usize),
    Ctrl(CtrlHit),
    Back,
    Resume,
    OpenPage(Page),
    Screenshot,
    Ask(Ask),
    MobileCtrlTab(MobileCtrlTab),
    TouchEnabled,
    TouchPad(crate::mobile::TouchChoice),
    TouchMode(TouchMode),
    TouchOpacity(i32),
    TouchScale(i32),
    TouchFullscreen(bool),
    TouchReset,
    MobileGamepadBind(usize),
    MobileGamepadWizard,
    MobileGamepadCancelCapture,
    MobileGamepadResetAll,
    ModalBackdrop,
    /// An entry of FORGE-01's rail, by its place in [`InGame::forge_rail`].
    Rail(usize),
}

/// One entry of FORGE-01's pause rail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RailItem {
    Resume,
    /// The volume's slider.
    Volume,
    Page(Page),
    Screenshot,
    Quit,
}

/// Whether two pages share one entry of FORGE-01's rail: all settings categories are one entry,
/// "Core Settings", with the categories as tabs.
fn same_rail_page(a: Page, b: Page) -> bool {
    matches!((a, b), (Page::Settings(_), Page::Settings(_))) || a == b
}

/// How many entries of FORGE-01's rail have a whole row each when the others flow in columns: Quit,
/// and the volume over it.
fn whole_rows(rail: &[RailItem]) -> usize {
    let over = rail.len().checked_sub(2).and_then(|at| rail.get(at));
    if over == Some(&RailItem::Volume) { 2 } else { 1 }
}

/// How many rows at the head of a page are its pinned button group: Resume and Quit (End Room or
/// Leave Room in a room), which the first page keeps above its list so that neither is ever
/// scrolled away. They are the first two rows, Resume on the left and Quit on the right.
fn pinned(page: Page, rows: &[Row]) -> usize {
    let pair = matches!(
        rows,
        [resume, quit, ..] if resume.does == Does::Resume && quit.does == Does::Ask(Ask::Quit)
    );
    if page == Page::Main && pair { 2 } else { 0 }
}

/// Where a page is on FORGE-01's rail.
fn rail_index_of(rail: &[RailItem], page: Page) -> Option<usize> {
    rail.iter().position(|it| matches!(it, RailItem::Page(p) if same_rail_page(*p, page)))
}

#[derive(Clone, Copy, Debug)]
enum InGameBezelEdge {
    PortraitDeck,
    LandscapeLeft,
    LandscapeRight,
}

#[derive(Clone, Copy, Debug)]
enum InGameTouchDrag {
    Control { idx: usize, ox: f32, oy: f32 },
    Screen { ox: f32, oy: f32 },
    ScreenResize { corner: crate::mobile::ScreenCorner, anchor: (f32, f32) },
    Bezel { edge: InGameBezelEdge, grab_offset: f32 },
}

#[derive(Clone, Copy, Debug)]
enum SlideTarget {
    Core(usize),
    Stream(usize),
}

/// The menu over a game.
pub struct InGame {
    ctx: MenuContext,
    theme: Theme,
    display: DisplayMetrics,
    last_fm: Option<FrameMetrics>,
    page: Page,
    chosen: usize,
    /// The slider that a pointer holds: its setting, its track and where it was.
    sliding: Option<(SlideTarget, Rect, Slide)>,
    sidebar_focus: bool,
    asking: Option<(Ask, bool)>,
    said: String,
    changed: bool,
    /// The slots' pictures, read when a page of slots opens.
    pictures: Vec<Option<Image>>,
    /// Clickable targets from the last draw.
    hits: Vec<(Rect, MenuHit)>,
    /// How far a drag or the wheel has gone, in pixels, for desktop row stepping.
    scrolled: f64,
    /// Smooth pixel scroll position for mobile pause menu views.
    mobile_scroll: f32,
    mobile_max_scroll: f32,
    mobile_follow: bool,
    /// The list of pages at the side of a phone on its side, as it was drawn last: its place, how
    /// far it is scrolled and can be, and the page while which a finger scrolled it.
    side_list: Rect,
    side_scroll: f32,
    side_max: f32,
    side_moved: Option<Page>,
    /// Whether the finger that is down came down on it.
    side_held: bool,
    scroll_over: Overscroll,
    /// Active sub-tab on mobile in-game Controls page (Touch Controls vs Gamepad).
    mobile_ctrl_tab: MobileCtrlTab,
    /// Whether the player explicitly picked `mobile_ctrl_tab` during this menu visit.
    mobile_ctrl_tab_pinned: bool,
    /// Loaded touch layout for the running console (edited in-place on mobile).
    touch_layout: Option<TouchLayout>,
    touch_rgba: Vec<u8>,
    touch_preview_rect: Rect,
    touch_preview_vp: Option<ViewportLayout>,
    touch_dragging: Option<InGameTouchDrag>,
    touch_selected: Option<String>,
    touch_fullscreen: bool,
    text: Text,
    /// Scoped interactive controller editor (created lazily when Controls opens).
    ctrl_editor: Option<ControllerEditor>,
    ctrl_art: ControllerArt,
    live_pads: Vec<PadSnapshot>,
    last_input: InputSource,
    /// Cached SRM backups and importable files when GameSaves opens.
    backups: Vec<SaveBackup>,
    imports: Vec<SaveBackup>,
    /// Current compatibility status fetched asynchronously from the hub API.
    current_compat: Option<CompatStage>,
    compat_rx: Option<mpsc::Receiver<CompatStage>>,
    coming_disc: Option<ComingDisc>,
    put_in: Option<PathBuf>,
    /// Set when analog capture completes during `pads()` so controls sync cleanly.
    needs_reload_controls: bool,
    /// Set when touch drag finishes so the next turn pushes the updated layout live to `game`.
    needs_sync_touch: bool,
    /// Cached active emulator id for drag-end touch persistence when `&mut dyn Control` is absent.
    active_emulator: String,
    /// Cached canonical game id for drag-end touch persistence.
    active_game_id: String,
    /// Cached display game title for drag-end touch persistence.
    active_game_title: String,
    /// Setting names changed during this session that require a restart to apply.
    pending_reset: Vec<String>,
    /// Cached live shortcut combos read from `hotkeys.txt` when the pause menu opens.
    shortcuts: Vec<(&'static str, String)>,
    /// FORGE-01: the chosen entry of the rail (Resume, pages, Screenshot, Quit).
    rail: usize,
    /// FORGE-01: the engine line of the prompt bar (`CORE: NESEMU 0.1 · 60.10 FPS · 256x240`).
    engine: String,
    /// FORGE-01: the keyboard keys for Save State, Load State and Screenshot, from `hotkeys.txt`.
    hot_keys: [String; 3],
    /// Cached `CoreProfileStore` for the active emulator so `rows()` / `draw()` do not re-read
    /// TOML from disk on every redraw.
    cached_store: std::cell::RefCell<Option<(String, core_settings::CoreProfileStore)>>,
    /// Live streaming setting updates waiting to be forwarded to `selkies-web-core` / server.
    pending_stream_changes: Vec<(String, String)>,
    /// What the stream runs at, in words, as the session last reported it.
    stream_note: String,
    /// The room of the game, when several play it.
    room: Option<RoomView>,
    /// What was asked of the room and is not sent yet.
    room_asks: Vec<ToRoom>,
    /// Text to put on the clipboard, which the app or the page does.
    copy: Option<String>,
    /// Where the room is reached, in an app whose menu talks to it itself.
    room_port: Option<Arc<dyn crate::room_menu::RoomPort>>,
}

impl Default for InGame {
    fn default() -> Self {
        Self::new()
    }
}

/// When a state was saved, in few words.
fn ago(saved: std::time::SystemTime) -> String {
    let saved = saved.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let secs = forge_app::clock::unix_secs().saturating_sub(saved);
    match secs {
        0..60 => crate::i18n::t("game_menu.just_now").into(),
        60..3600 => crate::i18n::tf("game_menu.min_ago", &[("n", &(secs / 60).to_string())]),
        3600..86_400 => {
            crate::i18n::tf("game_menu.hours_ago", &[("n", &(secs / 3600).to_string())])
        }
        _ => crate::i18n::tf("game_menu.days_ago", &[("n", &(secs / 86_400).to_string())]),
    }
}

/// The app's own volume, which is also on the menu's first page.
const VOLUME: &str = "volume";

/// A setting's row, enriched with localized label, value, description and per-game override status.
fn setting_row(setting: &SettingNow, overridden: bool) -> Row {
    let label = core_settings::localized_label(setting.id, setting.name);
    let mut row = Row::new(label, Does::Setting(setting.index));
    let shown_val = setting.values.show(setting.value);
    let localized_val = core_settings::localized_value(&shown_val);
    row.value = if overridden { format!("* {localized_val}") } else { localized_val.into_owned() };
    if let Values::Range(first, last, step, _) = setting.values
        && setting.values.is_volume(setting.id)
    {
        let by = if setting.id == VOLUME { 1 } else { step.max(1) };
        row.slide = Some(Slide { value: setting.value, ends: (first, last), by });
        row.value = shown_val;
    }
    let desc = core_settings::description(setting.id);
    let per_game = crate::i18n::t("game_menu.per_game_override");
    let after_reset = crate::i18n::t("game_menu.applies_after_reset");
    let used_reset = crate::i18n::t("game_menu.used_after_reset");
    row.detail = match (desc.is_empty(), setting.at_reset, overridden) {
        (false, true, true) => format!("{desc} ({per_game}, {after_reset})"),
        (false, true, false) => format!("{desc} ({after_reset})"),
        (false, false, true) => format!("{desc} ({per_game})"),
        (false, false, false) => desc.to_owned(),
        (true, true, true) => format!("{per_game} ({after_reset})"),
        (true, true, false) => used_reset.into(),
        (true, false, true) => per_game.into(),
        (true, false, false) => String::new(),
    };
    row
}

impl InGame {
    /// The menu, closed.
    pub fn new() -> Self {
        Self {
            ctx: MenuContext::default(),
            theme: DARK,
            display: DisplayMetrics::default(),
            last_fm: None,
            page: Page::Main,
            chosen: 0,
            sliding: None,
            sidebar_focus: false,
            asking: None,
            said: String::new(),
            changed: true,
            pictures: Vec::new(),
            hits: Vec::new(),
            scrolled: 0.0,
            mobile_scroll: 0.0,
            mobile_max_scroll: 0.0,
            mobile_follow: true,
            side_list: Rect::default(),
            side_scroll: 0.0,
            side_max: 0.0,
            side_moved: None,
            side_held: false,
            scroll_over: Overscroll::default(),
            mobile_ctrl_tab: MobileCtrlTab::Touch,
            mobile_ctrl_tab_pinned: false,
            touch_layout: None,
            touch_rgba: Vec::new(),
            touch_preview_rect: Rect::new(0.0, 0.0, 0.0, 0.0),
            touch_preview_vp: None,
            touch_dragging: None,
            touch_selected: None,
            touch_fullscreen: false,
            text: Text::new(),
            ctrl_editor: None,
            ctrl_art: ControllerArt::default(),
            live_pads: Vec::new(),
            last_input: InputSource::MouseKeyboard,
            backups: Vec::new(),
            imports: Vec::new(),
            current_compat: None,
            compat_rx: None,
            coming_disc: None,
            put_in: None,
            needs_reload_controls: false,
            needs_sync_touch: false,
            active_emulator: String::new(),
            active_game_id: String::new(),
            active_game_title: String::new(),
            pending_reset: Vec::new(),
            shortcuts: Vec::new(),
            rail: 0,
            engine: String::new(),
            hot_keys: Default::default(),
            cached_store: std::cell::RefCell::new(None),
            pending_stream_changes: Vec::new(),
            stream_note: String::new(),
            room: None,
            room_asks: Vec::new(),
            copy: None,
            room_port: None,
        }
    }

    /// Keeps what the stream runs at (`forge_app::stream::describe`), shown under Stream scaling.
    pub fn set_stream_note(&mut self, note: &str) {
        note.clone_into(&mut self.stream_note);
    }

    /// The room of the game, when several play it, or none.
    pub fn set_room(&mut self, room: Option<RoomView>) {
        self.room = room;
        self.changed = true;
    }

    /// The room and where it is reached, for an app whose menu talks to the room itself.
    pub fn set_room_port(
        &mut self,
        room: Option<RoomView>,
        port: Option<Arc<dyn crate::room_menu::RoomPort>>,
    ) {
        self.room_port = port;
        self.set_room(room);
    }

    /// What the room asked and said, through the port, while the menu is open.
    fn pump_room(&mut self) {
        let Some(port) = self.room_port.clone() else { return };
        for ask in self.take_room_asks() {
            port.ask(ask);
        }
        for (id, value) in self.take_stream_changes() {
            port.stream_setting(&id, &value);
        }
        if let Some(text) = self.copy.take() {
            self.said = if port.copy(&text) { "Link copied".into() } else { text };
        }
        let heard = port.heard();
        if heard.is_empty() {
            return;
        }
        for message in heard {
            if let Some(said) = self.room.as_mut().and_then(|room| room.hear(message)) {
                self.said = said;
            }
        }
        self.changed = true;
    }

    /// The room, to change as it says what happens.
    pub fn room_mut(&mut self) -> Option<&mut RoomView> {
        self.changed = true;
        self.room.as_mut()
    }

    /// The room, as it is.
    #[must_use]
    pub fn room(&self) -> Option<&RoomView> {
        self.room.as_ref()
    }

    /// What was asked of the room since the last call, for the room's socket.
    pub fn take_room_asks(&mut self) -> Vec<ToRoom> {
        std::mem::take(&mut self.room_asks)
    }

    /// Text to put on the clipboard, once.
    pub fn take_copy(&mut self) -> Option<String> {
        self.copy.take()
    }

    /// Drains live streaming setting changes `(id, value)` produced since the last turn.
    pub fn take_stream_changes(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.pending_stream_changes)
    }

    /// Sets whether the currently running game is a server-side streamed session.
    pub fn set_streamed(&mut self, streamed: bool) {
        if self.ctx.streamed != streamed {
            self.ctx.streamed = streamed;
            self.changed = true;
        }
    }

    /// Clears the cached `CoreProfileStore` so external hotkey updates reflect immediately.
    pub fn invalidate_profile_cache(&mut self) {
        self.cached_store.borrow_mut().take();
        self.changed = true;
    }

    /// Cycles the persisted MangoHud stats overlay (`Off` -> `Compact` -> `Detailed` -> `Off`)
    /// for the running game using the same profile key and store as `InGame -> Streaming`.
    pub fn cycle_stream_stats(&mut self, game: &dyn Control) -> String {
        let emu = game.session().emulator().name.to_owned();
        let key = self.game_id_key(game);
        let title = self.clean_game_title(game);
        let mut store = self.load_store(game);
        let profile = store.resolve_for_game(&key);
        let resolved = core_settings::resolve_stream_settings(&emu, &profile);
        let cur = resolved.get("stream_stats_overlay").map(String::as_str).unwrap_or("Off");
        let next = match cur {
            "Off" => "Compact",
            "Compact" => "Detailed",
            _ => "Off",
        };
        store.set_game_setting_override(&key, &title, "stream_stats_overlay", next);
        let defs = core_settings::stream_settings_for_emulator(&emu);
        let target = core_settings::ProfileTarget::Game { game_id: key, title: String::new() };
        store.settle(&target, core_settings::defaults_of(&defs));
        let _ = self.save_store(&emu, &store);
        self.changed = true;
        next.to_owned()
    }

    /// Settings visible in `InGame` menus. On streamed sessions, local-only app settings that
    /// have no effect (`vsync`, `show_fps`, `volume`) are hidden while `fullscreen`, `aspect`,
    /// and `integer_scale` stay enabled to drive the streamed video viewport.
    fn visible_session_settings(&self, game: &dyn Control) -> Vec<forge_app::session::SettingNow> {
        let mut settings = forge_app::control::settings_of(game);
        if self.ctx.android || cfg!(target_os = "ios") {
            // A phone's game always has the whole screen.
            settings.retain(|s| s.id != "fullscreen");
        }
        if self.ctx.streamed {
            settings.retain(|s| {
                !(s.owner == forge_app::session::Owner::App
                    && matches!(s.id, "vsync" | "show_fps" | "volume"))
            });
        }
        if self.is_guest() {
            settings.retain(|s| s.owner == forge_app::session::Owner::App);
        }
        settings
    }

    /// Whether this person is in somebody else's room: the game, its saves and its stream are the
    /// host's, and the server takes nothing about them from anybody else. How this device shows the
    /// picture is theirs: the settings of the app, such as the aspect and integer scaling.
    fn is_guest(&self) -> bool {
        self.room.as_ref().is_some_and(|room| !room.hosting())
    }

    /// Whether one of the stream's settings does something now, and is this person's to set.
    fn offers_stream(&self, id: &str, resolved: &BTreeMap<String, String>) -> bool {
        core_settings::stream_setting_active(id, resolved)
            && (!self.is_guest() || core_settings::stream_setting_is_own(id))
    }

    /// Whether a page is this person's to open.
    fn has_page(&self, page: Page) -> bool {
        !self.is_guest() || matches!(page, Page::Main | Page::Controls | Page::Settings(_))
    }

    /// Active settings categories for the running session (includes `Streaming` first when streamed).
    fn active_categories(&self, game: &dyn Control) -> Vec<SettingCategory> {
        let settings = self.visible_session_settings(game);
        let emu_name = game.session().emulator().name;
        let mut cats = core_settings::present_categories(emu_name, &settings);
        if self.ctx.streamed && !cats.contains(&SettingCategory::Streaming) {
            cats.insert(0, SettingCategory::Streaming);
        }
        cats
    }

    /// Whether the FORGE-01 pause HUD is drawn.
    fn is_forge01(&self) -> bool {
        self.theme.style == crate::theme::UiStyle::Forge01
    }

    /// Applies the active frontend theme to the in-game pause menu.
    pub fn set_theme(&mut self, theme: Theme) {
        if self.theme != theme {
            self.theme = theme;
            self.changed = true;
        }
    }

    fn is_mobile(&self) -> bool {
        self.last_fm
            .map_or(self.display.touch || self.ctx.android || self.ctx.mobile_mode, |fm| fm.mobile)
    }

    fn is_mobile_landscape(&self) -> bool {
        self.last_fm.is_some_and(|fm| fm.mobile && !fm.portrait)
    }

    fn sidebar_pages(&self, game: &dyn Control) -> Vec<Page> {
        let mut pages = vec![Page::Main, Page::SaveStates, Page::GameSaves];
        if self.has_discs(game) {
            pages.push(Page::Discs);
        }
        pages.push(Page::Controls);
        for cat in self.active_categories(game) {
            pages.push(Page::Settings(cat));
        }
        pages.push(Page::Report);
        pages.retain(|&page| self.has_page(page));
        pages
    }

    /// Whether there is another disc of the game, and a drive to put it in.
    fn has_discs(&self, game: &dyn Control) -> bool {
        self.ctx.discs.len() > 1 && game.session().changes_discs()
    }

    fn disc_row(&self) -> Row {
        let now = self.ctx.discs.get(self.ctx.disc).map(|disc| disc.name.clone());
        Row::new(crate::i18n::t("game_menu.change_disc"), Does::Open(Page::Discs))
            .value(now.unwrap_or_default())
            .detail(crate::i18n::t("game_menu.change_disc_desc"))
    }

    /// The library's file of the disc that was put in, if one was since the game started.
    pub fn disc_put_in(&self) -> Option<&PathBuf> {
        self.put_in.as_ref()
    }

    /// A disc was chosen: it is put in, once it is here.
    fn choose_disc(&mut self, at: usize, game: &mut dyn Control) -> MenuFlow {
        if at == self.ctx.disc {
            return MenuFlow::Resume;
        }
        let Some(disc) = self.ctx.discs.get(at) else { return MenuFlow::Stay };
        let Some(fetch) = disc.fetch.clone() else {
            return self.put_disc_in(at, Ok(disc.path.clone()), game);
        };
        let (there, stop) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)));
        let (tell, done) = mpsc::channel();
        self.said = format!("Getting {}...", disc.name);
        self.coming_disc =
            Some(ComingDisc { at, there: there.clone(), shown: 0, stop: stop.clone(), done });
        std::thread::spawn(move || tell.send(fetch(&there, &stop)));
        MenuFlow::Stay
    }

    /// Puts the disc in that came, if one did.
    fn disc_came(&mut self, game: &mut dyn Control) -> MenuFlow {
        let Some(coming) = &mut self.coming_disc else { return MenuFlow::Stay };
        let at = coming.at;
        match coming.done.try_recv() {
            Ok(here) => {
                self.coming_disc = None;
                self.put_disc_in(at, here, game)
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.coming_disc = None;
                self.put_disc_in(at, Err("it did not come".into()), game)
            }
            Err(mpsc::TryRecvError::Empty) => {
                let there = coming.there.load(Ordering::Relaxed);
                if there != coming.shown {
                    coming.shown = there;
                    self.said = format!("Getting {}... {there}%", self.ctx.discs[at].name);
                    self.changed = true;
                }
                MenuFlow::Stay
            }
        }
    }

    fn put_disc_in(
        &mut self,
        at: usize,
        here: Result<PathBuf, String>,
        game: &mut dyn Control,
    ) -> MenuFlow {
        self.changed = true;
        let disc = &self.ctx.discs[at];
        match here.and_then(|here| game.session_mut().insert_disc(&here)) {
            Ok(()) => {
                // A page says so when its worker put it in.
                if !cfg!(target_family = "wasm") {
                    game.say(&format!("{} is in the drive", disc.name));
                }
                self.said.clear();
                self.put_in = Some(disc.path.clone());
                self.ctx.disc = at;
                MenuFlow::Resume
            }
            Err(why) => {
                self.said = format!("{}: {why}", disc.name);
                MenuFlow::Stay
            }
        }
    }

    fn load_store(&self, game: &dyn Control) -> core_settings::CoreProfileStore {
        let emu = game.session().emulator().name;
        let mut slot = self.cached_store.borrow_mut();
        if let Some((cached_emu, store)) = slot.as_ref()
            && cached_emu == emu
        {
            return store.clone();
        }
        let store = core_settings::CoreProfileStore::load(&self.ctx.frontend_data, emu);
        *slot = Some((emu.to_owned(), store.clone()));
        store
    }

    fn save_store(
        &self,
        emu: &str,
        store: &core_settings::CoreProfileStore,
    ) -> std::io::Result<()> {
        *self.cached_store.borrow_mut() = Some((emu.to_owned(), store.clone()));
        store.save(&self.ctx.frontend_data, emu)
    }

    fn ensure_touch_layout(&mut self, game: &dyn Control) {
        let emu = game.session().emulator().name;
        let sys = canonical_system(emu);
        self.active_emulator = emu.to_owned();
        self.active_game_id = self.game_id_key(game);
        self.active_game_title = self.clean_game_title(game);
        if self.touch_layout.as_ref().is_none_or(|l| l.system != sys) {
            let store = self.load_store(game);
            let resolved = store.resolve_for_game(&self.active_game_id);
            let mut layout =
                core_settings::resolve_launch_touch(&resolved, &self.ctx.frontend_data, sys);
            Self::suit(&mut layout, game);
            self.touch_layout = Some(layout);
        }
    }

    /// Shows the controls that the game is played with.
    fn suit(layout: &mut TouchLayout, game: &dyn Control) {
        let console = game.session().console_ref();
        layout.fit(console.preferred_shape().unwrap_or_else(|| console.square()) as f32);
        layout.follow(console.controller().as_deref());
    }

    fn save_touch_layout(&mut self) {
        if let Some(layout) = &self.touch_layout
            && !self.ctx.frontend_data.as_os_str().is_empty()
            && !self.active_emulator.is_empty()
            && !self.active_game_id.is_empty()
        {
            let mut store = core_settings::CoreProfileStore::load(
                &self.ctx.frontend_data,
                &self.active_emulator,
            );
            let under = store.under(&core_settings::ProfileTarget::Game {
                game_id: self.active_game_id.clone(),
                title: String::new(),
            });
            let data = &self.ctx.frontend_data;
            let under = core_settings::resolve_launch_touch(&under, data, &layout.system);
            let text = layout.to_text();
            store.set_game_touch_override(
                &self.active_game_id,
                &self.active_game_title,
                (text != under.to_text()).then_some(text),
            );
            if let Err(e) = self.save_store(&self.active_emulator, &store) {
                self.said = format!("Could not save touch layout: {e}");
            }
            self.needs_sync_touch = true;
        }
    }

    fn save_touch_layout_live(&mut self, game: &mut dyn Control) {
        self.active_emulator = game.session().emulator().name.to_owned();
        self.active_game_id = self.game_id_key(game);
        self.active_game_title = self.clean_game_title(game);
        self.save_touch_layout();
        if let Some(layout) = self.touch_layout.clone() {
            game.set_touch_layout(Some(layout));
            self.needs_sync_touch = false;
        }
    }

    fn flush_pending_sync(&mut self, game: &mut dyn Control) {
        if self.needs_reload_controls {
            self.needs_reload_controls = false;
            self.sync_in_game_controls(game);
        }
        if self.needs_sync_touch {
            self.needs_sync_touch = false;
            if let Some(layout) = self.touch_layout.clone() {
                game.set_touch_layout(Some(layout));
            }
        }
    }

    fn sync_in_game_controls(&mut self, game: &mut dyn Control) {
        let Some(text) = self.ctrl_editor.as_ref().and_then(ControllerEditor::controls_text) else {
            return;
        };
        if let Some(ed) = &mut self.ctrl_editor {
            let _ = ed.take_controls_dirty();
        }
        let emu = game.session().emulator().name;
        let key = self.game_id_key(game);
        let title = self.clean_game_title(game);
        let mut store = self.load_store(game);
        let under = store.under(&core_settings::ProfileTarget::Game {
            game_id: key.clone(),
            title: String::new(),
        });
        let dir = self.core_data_dir(game);
        let under = core_settings::resolve_launch_controls(&under, Some(&dir));
        let own = self.ctrl_editor.as_ref().and_then(|ed| ed.controls_unlike(under.as_deref()));
        store.set_game_controls_override(&key, &title, own);
        let _ = self.save_store(emu, &store);
        game.set_controls_text(&text);
    }

    fn apply_resolved_profile(
        &mut self,
        game: &mut dyn Control,
        resolved: &core_settings::ProfileData,
    ) {
        let live_settings = game.session().settings();
        let mut needs_restart = false;
        for s in &live_settings {
            let target_val = resolved
                .settings
                .get(s.id)
                .or_else(|| resolved.settings.get(s.name))
                .and_then(|raw| core_settings::parse_setting_now_value(s.values, raw))
                .unwrap_or(s.default);
            if target_val != s.value {
                game.set(s.index, target_val);
                if s.at_reset {
                    needs_restart = true;
                    if !self.pending_reset.iter().any(|n| n == s.name) {
                        self.pending_reset.push(s.name.to_owned());
                    }
                }
            }
        }
        let core_dir = self.core_data_dir(game);
        let ctrl_text = core_settings::resolve_launch_controls(resolved, Some(&core_dir));
        game.set_controls_text(ctrl_text.as_deref().unwrap_or(""));
        if let Some(ed) = &mut self.ctrl_editor {
            ed.apply_controls_text(ctrl_text.as_deref());
        }
        let sys = canonical_system(game.session().emulator().name);
        let mut layout =
            core_settings::resolve_launch_touch(resolved, &self.ctx.frontend_data, sys);
        Self::suit(&mut layout, game);
        game.set_touch_layout(Some(layout.clone()));
        self.touch_layout = Some(layout);
        if needs_restart {
            self.said = "Profile applied (restart game for at-reset settings)".into();
        }
    }

    fn cycle_game_profile(&mut self, game: &mut dyn Control, by: isize) {
        let emu = game.session().emulator().name;
        let key = self.game_id_key(game);
        let title = self.clean_game_title(game);
        let mut store = self.load_store(game);
        let mut choices: Vec<Option<String>> = vec![None];
        for name in store.profile_names() {
            choices.push(Some(name));
        }
        let was_custom = store.is_game_custom(&key);
        let cur_named = store.games.get(&key).and_then(|e| e.profile.clone());
        let next: Option<String> = if choices.len() == 1 {
            if !was_custom {
                self.said =
                    "Only Default profile exists; create named profiles in Main Settings -> Core Settings"
                        .into();
                return;
            }
            None
        } else if was_custom {
            if by > 0 { choices[1].clone() } else { None }
        } else {
            let idx = choices.iter().position(|c| *c == cur_named).unwrap_or(0) as isize;
            choices[(idx + by).rem_euclid(choices.len() as isize) as usize].clone()
        };
        store.assign_game_profile(&key, &title, next.as_deref());
        let _ = self.save_store(emu, &store);
        let resolved = store.resolve_for_game(&key);
        self.apply_resolved_profile(game, &resolved);
        let label = next.as_deref().unwrap_or(core_settings::DEFAULT_PROFILE);
        if self.said.is_empty() || !self.said.contains("restart") {
            self.said = format!("Switched this game to profile: {label}");
        }
    }

    fn take_screenshot(&mut self, game: &mut dyn Control) {
        if game.does_itself(Itself::Screenshot) {
            self.said = "Screenshot saved".into();
            return;
        }
        let path = game.screenshot_file();
        let (size, rgba) = game.picture();
        if size.0 == 0 || size.1 == 0 {
            self.said = "No picture frame available yet".into();
        } else {
            #[cfg(target_family = "wasm")]
            {
                let _ = (path, rgba);
            }
            #[cfg(not(target_family = "wasm"))]
            {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match forge_app::files::write_png(&path, size, &rgba) {
                    Ok(()) => {
                        game.say("Screenshot saved");
                        self.said = "Screenshot saved".into();
                    }
                    Err(e) => self.said = format!("Screenshot failed: {e}"),
                }
            }
        }
    }

    /// Updates the active game context (called right before launching a game).
    pub fn set_context(&mut self, ctx: MenuContext) {
        self.ctx = ctx;
        // Its profiles may have been changed in the settings since.
        self.cached_store.take();
        self.ctrl_editor = None;
        self.current_compat = None;
        self.compat_rx = None;
        self.coming_disc = None;
        self.put_in = None;
        self.pending_reset.clear();
    }

    fn core_data_dir(&self, game: &dyn Control) -> PathBuf {
        let name = game.session().emulator().name;
        if self.ctx.android && !self.ctx.frontend_data.as_os_str().is_empty() {
            self.ctx.frontend_data.join(name)
        } else {
            forge_app::files::default_data_dir(name)
                .unwrap_or_else(|| self.ctx.frontend_data.join(name))
        }
    }

    fn game_id_key(&self, game: &dyn Control) -> String {
        if let Some(id) = &self.ctx.title_id
            && !id.is_empty()
        {
            return id.clone();
        }
        let raw = self.ctx.game_name.as_deref().unwrap_or_else(|| game.session().title());
        report::slugify_title(raw)
    }

    fn clean_game_title(&self, game: &dyn Control) -> String {
        if let Some(name) = &self.ctx.game_name
            && !name.is_empty()
        {
            return name.clone();
        }
        game.session().title().to_owned()
    }

    fn refresh_saves(&mut self, game: &dyn Control) {
        let dir = self.core_data_dir(game);
        let key = self.game_id_key(game);
        self.backups = saves::list_backups(&dir, &key);
        self.imports = saves::list_importable(&dir);
    }

    fn ensure_ctrl_editor(&mut self, game: &dyn Control) {
        if self.ctrl_editor.is_some() {
            return;
        }
        let emu = game.session().emulator();
        let sys_idx = self
            .ctx
            .system_idx
            .or_else(|| crate::SYSTEMS.iter().position(|s| s.emulator_id() == Some(emu.name)));
        let Some(sys_idx) = sys_idx else { return };
        let mode = match self.last_input {
            InputSource::Gamepad => ControlUiMode::Gamepad,
            InputSource::MouseKeyboard => ControlUiMode::Gui,
        };
        let store = self.load_store(game);
        let key = self.game_id_key(game);
        let resolved = store.resolve_for_game(&key);
        let core_dir = self.core_data_dir(game);
        let ctrl_text = core_settings::resolve_launch_controls(&resolved, Some(&core_dir));
        let mut ed = ControllerEditor::for_in_game(
            self.ctx.frontend_data.clone(),
            self.ctx.android,
            sys_idx,
            emu.name,
            emu.buttons,
            ctrl_text.as_deref(),
            mode,
        );
        ed.note = Some(format!(
            "Game-only {} bindings (switches this game to Custom). Edit core defaults in Main Settings -> Core Settings.",
            crate::SYSTEMS[sys_idx].label
        ));
        self.ctrl_editor = Some(ed);
    }

    fn start_compat_lookup(&mut self, game: &dyn Control) {
        if self.current_compat.is_some() || self.compat_rx.is_some() {
            return;
        }
        if cfg!(target_family = "wasm") {
            self.current_compat = Some(self.ctx.stage.unwrap_or_default());
            return;
        }
        let emu = game.session().emulator().name.to_owned();
        let game_id = self.game_id_key(game);
        let (tx, rx) = mpsc::channel();
        self.compat_rx = Some(rx);
        std::thread::spawn(move || {
            let status = report::fetch_current_status(&emu, &game_id);
            let _ = tx.send(status);
        });
    }

    fn poll_compat_lookup(&mut self) -> bool {
        let Some(rx) = &self.compat_rx else { return false };
        match rx.try_recv() {
            Ok(status) => {
                self.current_compat = Some(status);
                self.compat_rx = None;
                self.changed = true;
                true
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.compat_rx = None;
                false
            }
            Err(mpsc::TryRecvError::Empty) => false,
        }
    }

    /// **The rows of a page,** from the game's data.
    pub fn rows(&self, page: Page, game: &dyn Control) -> Vec<Row> {
        let mut rows = self.rows_of(page, game);
        if page == Page::Main
            && let Some(room) = &self.room
        {
            self.room_main(room, &mut rows);
        }
        if page == Page::Main
            && !self.is_forge01()
            && let Some(volume) = self.volume_row(game)
        {
            // Resume and Quit are pinned above the list, and on a phone held upright the four
            // tiles are too.
            let above = |r: &Row| match r.does {
                Does::Resume | Does::Ask(Ask::Quit) => true,
                Does::Screenshot => self.is_mobile() && !self.is_mobile_landscape(),
                _ => false,
            };
            let at = rows.iter().rposition(above).map_or(0, |at| at + 1);
            rows.insert(at, volume);
        }
        rows
    }

    /// The first page in a room: a guest has only what is theirs (resume, controls, volume and how
    /// this device shows the game), and leaves where the host ends the room. The room itself is run from its
    /// bar over the game ([`crate::room_ui`]).
    fn room_main(&self, room: &RoomView, rows: &mut Vec<Row>) {
        let host = room.hosting();
        if !host {
            rows.retain(|r| {
                matches!(
                    r.does,
                    Does::Resume
                        | Does::Open(Page::Controls)
                        | Does::Open(Page::Settings(_))
                        | Does::Screenshot
                        | Does::Ask(Ask::Quit)
                ) || r.slide.is_some()
            });
        }
        for row in rows.iter_mut().filter(|r| r.does == Does::Ask(Ask::Quit)) {
            if host {
                row.label = crate::i18n::t("room.end_room").into();
                row.detail = crate::i18n::t("room.end_room_desc").into();
            } else {
                row.label = crate::i18n::t("room.leave_room").into();
                row.detail = crate::i18n::t("room.leave_room_desc").into();
            }
        }
    }

    fn rows_of(&self, page: Page, game: &dyn Control) -> Vec<Row> {
        let settings = forge_app::control::settings_of(game);
        let emu_name = game.session().emulator().name;
        match page {
            Page::Main => {
                use crate::i18n::{t, tf};
                let used_slots =
                    game.session().slots().iter().filter(|s| s.saved.is_some()).count();
                let slot_badge = tf(
                    "game_menu.slots_used",
                    &[("used", &used_slots.to_string()), ("total", &SLOTS.to_string())],
                );
                let store = self.load_store(game);
                let key = self.game_id_key(game);
                let prof_label = store.game_profile_label(&key);
                let prof_detail = if store.is_game_custom(&key) {
                    "Isolated custom settings for this game. Click to switch profile; manage all profiles in Main Settings -> Core Settings."
                } else {
                    "Any setting or control change here applies only to this game (switching it to Custom). Edit core-wide profiles in Main Settings -> Core Settings."
                };
                if self.is_forge01() {
                    // FORGE-01: Resume, the pages, Screenshot and Quit are on the rail, so this
                    // page keeps only the pending restart (when active), profile and reset lines.
                    let mut rows = Vec::new();
                    if let Some(restart) = self.restart_row() {
                        rows.push(restart);
                    }
                    rows.extend([
                        Row::new(t("game_menu.game_profile"), Does::CycleProfile(1))
                            .value(prof_label)
                            .detail(prof_detail),
                        Row::new(
                            t("game_menu.reset_to_default"),
                            Does::Ask(Ask::RestoreAllSettings),
                        )
                        .detail(t("game_menu.reset_to_default_desc")),
                        Row::new(t("game_menu.soft_reset"), Does::Ask(Ask::SoftReset))
                            .detail(t("game_menu.soft_reset_desc")),
                        Row::new(t("game_menu.power_cycle"), Does::Ask(Ask::HardReset))
                            .detail(t("game_menu.power_cycle_desc")),
                    ]);
                    return rows;
                }
                if self.is_mobile_landscape() {
                    // Landscape Quick Menu: settings categories & Report are in the left sidebar,
                    // so keep the right pane strictly focused on quick actions in exact visual order:
                    // Resume and Quit pinned over the list, then the list.
                    let mut rows = vec![
                        Row::new(t("game_menu.resume"), Does::Resume)
                            .detail(t("game_menu.resume_desc")),
                        Row::new(t("game_menu.quit_game"), Does::Ask(Ask::Quit))
                            .detail(t("game_menu.quit_desc")),
                    ];
                    if let Some(restart) = self.restart_row() {
                        rows.push(restart);
                    }
                    rows.extend([
                        Row::new(t("game_menu.game_profile"), Does::CycleProfile(1))
                            .value(prof_label)
                            .detail(prof_detail),
                        Row::new(t("game_menu.save_states"), Does::Open(Page::SaveStates))
                            .value(slot_badge)
                            .detail(t("game_menu.save_states_desc")),
                        Row::new(t("game_menu.take_screenshot"), Does::Screenshot)
                            .detail(t("game_menu.screenshot_desc")),
                        Row::new(t("game_menu.controls"), Does::Open(Page::Controls))
                            .detail(t("game_menu.controls_desc")),
                        Row::new(
                            t("game_menu.reset_to_default"),
                            Does::Ask(Ask::RestoreAllSettings),
                        )
                        .detail(t("game_menu.reset_to_default_desc")),
                        Row::new(t("game_menu.soft_reset"), Does::Ask(Ask::SoftReset))
                            .detail(t("game_menu.soft_reset_desc")),
                        Row::new(t("game_menu.power_cycle"), Does::Ask(Ask::HardReset))
                            .detail(t("game_menu.power_cycle_desc")),
                    ]);
                    return rows;
                }
                if self.is_mobile() {
                    // Portrait Main page: exact top-to-bottom visual order matching Header (Resume
                    // and Quit) -> 2x2 Quick Action grid (Save States, Controls, Game Saves,
                    // Screenshot) -> pending restart (when active) -> scrollable settings & system
                    // actions list below.
                    let mut rows = vec![
                        Row::new(t("game_menu.resume"), Does::Resume)
                            .detail(t("game_menu.resume_desc")),
                        Row::new(t("game_menu.quit_game"), Does::Ask(Ask::Quit))
                            .detail(t("game_menu.quit_desc")),
                        Row::new(t("game_menu.save_states"), Does::Open(Page::SaveStates))
                            .value(slot_badge)
                            .detail(t("game_menu.save_states_desc")),
                        Row::new(t("game_menu.controls"), Does::Open(Page::Controls))
                            .detail(t("game_menu.controls_desc")),
                        Row::new(t("game_menu.game_saves"), Does::Open(Page::GameSaves))
                            .detail(t("game_menu.game_saves_desc")),
                        Row::new(t("game_menu.take_screenshot"), Does::Screenshot)
                            .detail(t("game_menu.screenshot_desc")),
                    ];
                    if let Some(restart) = self.restart_row() {
                        rows.push(restart);
                    }
                    rows.push(
                        Row::new(t("game_menu.game_profile"), Does::CycleProfile(1))
                            .value(prof_label)
                            .detail(prof_detail),
                    );
                    if self.has_discs(game) {
                        rows.push(self.disc_row());
                    }
                    let cats = self.active_categories(game);
                    for cat in cats {
                        let count = if cat == SettingCategory::Streaming {
                            let store = self.load_store(game);
                            let key = self.game_id_key(game);
                            let profile = store.resolve_for_game(&key);
                            let resolved =
                                core_settings::resolve_stream_settings(emu_name, &profile);
                            core_settings::STREAM_SETTINGS
                                .iter()
                                .filter(|(id, ..)| self.offers_stream(id, &resolved))
                                .count()
                        } else {
                            core_settings::in_category(emu_name, &settings, cat).len()
                        };
                        rows.push(
                            Row::new(cat.label(), Does::Open(Page::Settings(cat)))
                                .value(format!("{count}"))
                                .detail(cat.summary()),
                        );
                    }
                    rows.push(
                        Row::new(t("game_menu.report_compat_bug"), Does::Open(Page::Report))
                            .detail(t("game_menu.report_compat_bug_desc")),
                    );
                    rows.push(
                        Row::new(
                            t("game_menu.reset_to_default"),
                            Does::Ask(Ask::RestoreAllSettings),
                        )
                        .detail(t("game_menu.reset_to_default_desc")),
                    );
                    rows.push(
                        Row::new(t("game_menu.soft_reset"), Does::Ask(Ask::SoftReset))
                            .detail(t("game_menu.soft_reset_desc")),
                    );
                    rows.push(
                        Row::new(t("game_menu.power_cycle"), Does::Ask(Ask::HardReset))
                            .detail(t("game_menu.power_cycle_desc")),
                    );
                    return rows;
                }
                // Resume and Quit are pinned as a button group over the list.
                let mut rows = vec![
                    Row::new(t("game_menu.resume"), Does::Resume)
                        .detail(t("game_menu.resume_desc")),
                    Row::new(t("game_menu.quit_to_library"), Does::Ask(Ask::Quit))
                        .detail(t("game_menu.quit_desc")),
                ];
                if let Some(restart) = self.restart_row() {
                    rows.push(restart);
                }
                rows.extend([
                    Row::new(t("game_menu.game_profile"), Does::CycleProfile(1))
                        .value(prof_label)
                        .detail(prof_detail),
                    Row::new(t("game_menu.save_states"), Does::Open(Page::SaveStates))
                        .value(slot_badge)
                        .detail(t("game_menu.save_states_desc")),
                    Row::new(t("game_menu.game_saves"), Does::Open(Page::GameSaves))
                        .detail(t("game_menu.game_saves_desc")),
                    Row::new(t("game_menu.controls"), Does::Open(Page::Controls))
                        .detail(t("game_menu.controls_desc")),
                ]);
                if self.has_discs(game) {
                    rows.insert(rows.len() - 1, self.disc_row());
                }
                let visible_settings = self.visible_session_settings(game);
                let cats = self.active_categories(game);
                for cat in cats {
                    let count = if cat == SettingCategory::Streaming {
                        let store = self.load_store(game);
                        let profile = store.resolve_for_game(&self.game_id_key(game));
                        let resolved = core_settings::resolve_stream_settings(emu_name, &profile);
                        core_settings::stream_settings_for_emulator(emu_name)
                            .iter()
                            .filter(|s| self.offers_stream(&s.name, &resolved))
                            .count()
                    } else {
                        core_settings::in_category(emu_name, &visible_settings, cat).len()
                    };
                    rows.push(
                        Row::new(cat.label(), Does::Open(Page::Settings(cat)))
                            .value(format!("{count}"))
                            .detail(cat.summary()),
                    );
                }
                rows.push(
                    Row::new(t("game_menu.take_screenshot"), Does::Screenshot)
                        .detail(t("game_menu.screenshot_desc")),
                );
                rows.push(
                    Row::new(t("game_menu.report_compat_bug"), Does::Open(Page::Report))
                        .detail(t("game_menu.report_compat_bug_desc")),
                );
                rows.push(
                    Row::new(t("game_menu.reset_to_default"), Does::Ask(Ask::RestoreAllSettings))
                        .detail(t("game_menu.reset_to_default_desc")),
                );
                rows.push(
                    Row::new(t("game_menu.soft_reset"), Does::Ask(Ask::SoftReset))
                        .detail(t("game_menu.soft_reset_desc")),
                );
                rows.push(
                    Row::new(t("game_menu.power_cycle"), Does::Ask(Ask::HardReset))
                        .detail(t("game_menu.power_cycle_desc")),
                );
                rows
            }
            Page::Settings(SettingCategory::Streaming) => {
                let store = self.load_store(game);
                let key = self.game_id_key(game);
                let profile = store.resolve_for_game(&key);
                let resolved = core_settings::resolve_stream_settings(emu_name, &profile);
                let defs = core_settings::stream_settings_for_emulator(emu_name);
                self.restart_row()
                    .into_iter()
                    .chain(
                        defs.into_iter()
                            .filter(|item| self.offers_stream(&item.name, &resolved))
                            .map(|item| {
                                let cur = resolved
                                    .get(&item.name)
                                    .and_then(|raw| item.values.parse(raw))
                                    .unwrap_or(item.default);
                                let overridden = store.is_game_setting_overridden(&key, &item.name);
                                let label = core_settings::localized_label(&item.name, &item.label);
                                let mut row = Row::new(label, Does::StreamSetting(item.index));
                                let disp = item.values.format_display(cur);
                                row.value = if overridden { format!("* {disp}") } else { disp };
                                if let core_settings::SettingValues::Range {
                                    min, max, step, ..
                                } = &item.values
                                {
                                    let by = if item.name == "stream_volume" {
                                        1
                                    } else {
                                        (*step).max(1)
                                    };
                                    row.slide = Some(Slide { value: cur, ends: (*min, *max), by });
                                    row.value = item.values.format_display(cur);
                                }
                                let detail = if item.name == "stream_scale"
                                    && !self.stream_note.is_empty()
                                {
                                    self.stream_note.clone()
                                } else {
                                    item.description.to_owned()
                                };
                                let per_game = crate::i18n::t("game_menu.per_game_override");
                                row.detail = match (detail.is_empty(), overridden) {
                                    (false, true) => format!("{detail} ({per_game})"),
                                    (false, false) => detail,
                                    (true, true) => per_game.into(),
                                    (true, false) => String::new(),
                                };
                                row
                            }),
                    )
                    .chain(std::iter::once(
                        Row::new(crate::i18n::t("game_menu.powered_by_selkies"), Does::OpenSelkies)
                            .detail(crate::i18n::t("game_menu.selkies_desc")),
                    ))
                    .collect()
            }
            Page::Settings(cat) => {
                let store = self.load_store(game);
                let key = self.game_id_key(game);
                let mut rows: Vec<Row> = Vec::new();
                if let Some(restart) = self.restart_row() {
                    rows.push(restart);
                }
                let visible_settings = self.visible_session_settings(game);
                rows.extend(
                    core_settings::in_category(emu_name, &visible_settings, cat)
                        .into_iter()
                        .map(|s| setting_row(s, store.is_game_setting_overridden(&key, s.id))),
                );
                rows
            }
            Page::GameSaves => {
                let live_size = game.save_data().map(|b| b.len());
                let (keep, how) = if cfg!(target_family = "wasm") {
                    (
                        crate::i18n::t("game_menu.save_now"),
                        crate::i18n::t("game_menu.save_now_desc"),
                    )
                } else {
                    (
                        crate::i18n::t("game_menu.create_backup"),
                        crate::i18n::t("game_menu.create_backup_desc"),
                    )
                };
                let export = if cfg!(target_family = "wasm") {
                    "Download the save as a standalone .srm file"
                } else {
                    "Write a standalone .srm save file to the exports folder"
                };
                let mut rows = Vec::new();
                if let Some(restart) = self.restart_row() {
                    rows.push(restart);
                }
                rows.extend([
                    Row::new(keep, Does::CreateSaveBackup)
                        .value(
                            live_size
                                .map(|n| format!("{} KB", n.div_ceil(1024)))
                                .unwrap_or_else(|| crate::i18n::t("game_menu.no_save").into()),
                        )
                        .detail(how),
                    Row::new(crate::i18n::t("game_menu.export_save"), Does::ExportSave)
                        .detail(export),
                ]);
                for (idx, b) in self.backups.iter().enumerate() {
                    rows.push(
                        Row::new(
                            crate::i18n::tf("game_menu.restore_backup", &[("name", &b.name)]),
                            Does::RestoreSaveBackup(idx),
                        )
                        .value(format!("{} KB", b.bytes.div_ceil(1024)))
                        .detail(crate::i18n::t("game_menu.restore_backup_desc")),
                    );
                }
                for (idx, item) in self.imports.iter().enumerate() {
                    rows.push(
                        Row::new(
                            crate::i18n::tf("game_menu.import_save", &[("name", &item.name)]),
                            Does::ImportSave(idx),
                        )
                        .value(format!("{} KB", item.bytes.div_ceil(1024)))
                        .detail(crate::i18n::t("game_menu.import_save_desc")),
                    );
                }
                rows
            }
            Page::Report => {
                let current = self
                    .current_compat
                    .map_or(crate::i18n::t("game_menu.checking_compat"), CompatStage::label);
                let mut rows = Vec::new();
                if let Some(restart) = self.restart_row() {
                    rows.push(restart);
                }
                rows.push(
                    Row::new(
                        crate::i18n::tf("game_menu.current_status", &[("status", current)]),
                        Does::Nothing,
                    )
                    .detail(crate::i18n::t("game_menu.pick_compat_hint")),
                );
                for stage in CompatStage::SELECTABLE {
                    rows.push(
                        Row::new(
                            crate::i18n::tf("game_menu.set_to_stage", &[("stage", stage.label())]),
                            Does::ReportStage(stage),
                        )
                        .detail(stage.detail()),
                    );
                }
                rows.push(
                    Row::new(crate::i18n::t("game_menu.file_bug_report"), Does::ReportBug)
                        .detail(crate::i18n::t("game_menu.file_bug_desc")),
                );
                rows.push(
                    Row::new(crate::i18n::t("game_menu.get_help_github"), Does::OpenHelp)
                        .detail(crate::i18n::t("game_menu.get_help_desc")),
                );
                rows
            }
            Page::Discs => (self.ctx.discs.iter().enumerate())
                .map(|(at, disc)| {
                    let file = disc.path.file_name().unwrap_or_default().to_string_lossy();
                    Row::new(&disc.name, Does::Disc(at))
                        .value(if at == self.ctx.disc {
                            crate::i18n::t("game_menu.in_the_drive")
                        } else {
                            ""
                        })
                        .detail(file)
                })
                .collect(),
            Page::SaveStates | Page::Controls => Vec::new(),
        }
    }

    /// The volume, on the first page: a game that is too loud is the first thing to put right.
    fn volume_row(&self, game: &dyn Control) -> Option<Row> {
        if self.ctx.streamed {
            let emu = game.session().emulator().name;
            let store = self.load_store(game);
            let key = self.game_id_key(game);
            let profile = store.resolve_for_game(&key);
            let resolved = core_settings::resolve_stream_settings(emu, &profile);
            let defs = core_settings::stream_settings_for_emulator(emu);
            let item = defs.into_iter().find(|s| s.name == "stream_volume")?;
            let cur = resolved
                .get(&item.name)
                .and_then(|raw| item.values.parse(raw))
                .unwrap_or(item.default);
            let mut row =
                Row::new(crate::i18n::t("game_menu.volume"), Does::StreamSetting(item.index));
            row.value = item.values.format_display(cur);
            row.slide = Some(Slide { value: cur, ends: (0, 100), by: 1 });
            let own = store.is_game_setting_overridden(&key, "stream_volume");
            row.detail = if own {
                crate::i18n::t("game_menu.for_this_game")
            } else {
                crate::i18n::t("game_menu.from_its_profile")
            }
            .into();
            return Some(row);
        }
        let settings = forge_app::control::settings_of(game);
        let volume = settings.iter().find(|s| s.id == VOLUME)?;
        let mut row = setting_row(volume, false);
        let own = self.load_store(game).is_game_setting_overridden(&self.game_id_key(game), VOLUME);
        row.detail = if own {
            crate::i18n::t("game_menu.for_this_game")
        } else {
            crate::i18n::t("game_menu.from_its_profile")
        }
        .into();
        Some(row)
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
        let (south_lbl, north_lbl, west_lbl, east_lbl) = pad_button_labels(&self.live_pads);
        let rows = self.rows(self.page, game);
        let hint = match (self.asking, self.page) {
            (Some(_), _) => {
                format!("Left/Right  Pick      {south_lbl}  Confirm      {east_lbl}  Cancel")
            }
            (None, Page::Main) if rows.get(self.chosen).is_some_and(|r| r.slide.is_some()) => {
                format!("Left/Right  Change      {east_lbl} / Start  Resume")
            }
            (None, Page::Main) if self.chosen < pinned(Page::Main, &rows) => {
                format!("Left/Right  Pick      {south_lbl}  Choose      {east_lbl} / Start  Resume")
            }
            (None, Page::Main) => format!("{south_lbl}  Choose      {east_lbl} / Start  Resume"),
            (None, Page::SaveStates) => {
                format!(
                    "{south_lbl}  Save      {north_lbl}  Load      {west_lbl}  Delete      {east_lbl}  Back"
                )
            }
            (None, Page::Discs) => {
                format!("{south_lbl}  Put It In      {east_lbl}  Back      Start  Resume")
            }
            (None, Page::GameSaves) => {
                format!("{south_lbl}  Run Action      {east_lbl}  Back      Start  Resume")
            }
            (None, Page::Controls) => {
                format!(
                    "Click or {south_lbl}  Remap      {north_lbl}  Map All      {west_lbl}  Reset      {east_lbl}  Back"
                )
            }
            (None, Page::Settings(_)) => {
                format!("Left/Right  Change      {south_lbl}  Next      {east_lbl}  Back")
            }
            (None, Page::Report) => {
                format!("{south_lbl}  Select      {east_lbl}  Back      Start  Resume")
            }
        };
        Shown {
            page: self.page,
            game: session.title().to_owned(),
            about,
            stopped: session.stopped().is_some(),
            rows,
            slots,
            chosen: self.chosen,
            asking: self.asking,
            said: self.said.clone(),
            hint,
            see_through: self.page == Page::Settings(SettingCategory::Video),
            pending_reset: self.pending_reset.clone(),
            shortcuts: if matches!(self.page, Page::Main | Page::Settings(_)) {
                self.shortcuts.clone()
            } else {
                Vec::new()
            },
        }
    }

    /// How many rows or slots the page has.
    fn count(&self, game: &dyn Control) -> usize {
        if self.page.has_slots() { SLOTS } else { self.rows(self.page, game).len() }
    }

    fn open_page(&mut self, page: Page, game: &dyn Control) {
        self.page = page;
        self.chosen = if page.has_slots() { game.slot() } else { 0 };
        self.mobile_scroll = 0.0;
        self.mobile_follow = true;
        self.scroll_over.reset();
        self.said.clear();
        if page.has_slots() {
            self.read_pictures(game);
        } else if page == Page::GameSaves {
            self.refresh_saves(game);
        } else if page == Page::Controls {
            self.ensure_ctrl_editor(game);
            self.cached_store.borrow_mut().take();
            self.ensure_touch_layout(game);
            self.mobile_ctrl_tab_pinned = false;
            if !self.live_pads.is_empty() {
                self.mobile_ctrl_tab = MobileCtrlTab::Gamepad;
            }
        } else if page == Page::Report {
            self.start_compat_lookup(game);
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

    /// The host has other states in the slots now.
    pub fn slots_changed(&mut self, game: &dyn Control) {
        self.read_pictures(game);
        self.changed = true;
    }

    /// The host says this in the menu.
    pub fn told(&mut self, what: impl Into<String>) {
        self.said = what.into();
        self.changed = true;
    }

    /// The host could not put the disc in that was chosen.
    pub fn disc_is_still(&mut self, disc: usize) {
        self.ctx.disc = disc;
        self.put_in = None;
        self.changed = true;
    }

    /// The place of the disc in the drive, among the game's.
    pub fn disc(&self) -> usize {
        self.ctx.disc
    }

    /// What the player chose for this game: its own settings, or its profile's.
    pub fn profile_of(&self, game: &dyn Control) -> core_settings::ProfileData {
        self.load_store(game).resolve_for_game(&self.game_id_key(game))
    }

    /// Canonical per-game profile key for the game set in [`Self::set_context`], matching
    /// [`Self::profile_of`] so launch-time streaming settings resolve the exact same overrides.
    #[must_use]
    pub fn active_profile_key(&self) -> Option<String> {
        if let Some(id) = &self.ctx.title_id
            && !id.is_empty()
        {
            return Some(id.clone());
        }
        self.ctx.game_name.as_deref().map(report::slugify_title)
    }

    /// Back: from a page to the first, and from the first to the game.
    fn back(&mut self, game: &dyn Control) -> MenuFlow {
        if self.page == Page::Main {
            return MenuFlow::Resume;
        }
        let from = self.page;
        self.open_page(Page::Main, game);
        let rows = self.rows(Page::Main, game);
        self.chosen = rows.iter().position(|r| r.does == Does::Open(from)).unwrap_or(0);
        MenuFlow::Stay
    }

    /// Changes a setting by one step strictly for this game (switching its profile to `"Custom"`
    /// without altering the core's Default or named profiles), recording it if it requires restart.
    fn step(&mut self, game: &mut dyn Control, index: usize, up: bool, wrap: bool) {
        let settings = game.session().settings();
        let Some(setting) = settings.iter().find(|s| s.index == index) else { return };
        let value = setting.values.step(setting.value, up, wrap);
        self.put(game, index, value, true);
    }

    /// Drops what this game has of its own and is the same in its profile.
    fn settle(store: &mut core_settings::CoreProfileStore, key: &str, game: &dyn Control) -> bool {
        let target =
            core_settings::ProfileTarget::Game { game_id: key.into(), title: String::new() };
        let settings = game.session().settings();
        let default = |s: &SettingNow| core_settings::format_setting_now_value(s.values, s.default);
        store.settle(&target, settings.iter().map(|s| (s.id, s.name, default(s))))
    }

    /// Focusable row that restarts the core to apply pending at-reset setting changes.
    fn restart_row(&self) -> Option<Row> {
        if self.pending_reset.is_empty() {
            return None;
        }
        Some(
            Row::new(crate::i18n::t("game_menu.restart_to_apply_title"), Does::ApplyRestart)
                .value(crate::i18n::t("game_menu.restart_now"))
                .detail(crate::i18n::tf(
                    "game_menu.pending_restart",
                    &[("list", &self.pending_reset.join(", "))],
                )),
        )
    }

    /// Gives a setting a value, and keeps it for this game. A slider that is still held is heard,
    /// and kept when it is let go.
    fn put(&mut self, game: &mut dyn Control, index: usize, value: i32, keep: bool) {
        let settings = game.session().settings();
        let Some(setting) = settings.iter().find(|s| s.index == index) else { return };
        if !keep {
            if value != setting.value {
                game.set(index, value);
            }
            return;
        }
        if value != setting.value
            || matches!(setting.values, Values::Toggle)
            || setting.values.is_volume(setting.id)
        {
            let (id, name) = (setting.id, setting.name.to_owned());
            let at_reset = setting.at_reset;
            let persisted = core_settings::format_setting_now_value(setting.values, value);
            game.set(index, value);
            let emu = game.session().emulator().name;
            let key = self.game_id_key(game);
            let title = self.clean_game_title(game);
            let mut store = self.load_store(game);
            store.set_game_setting_override(&key, &title, id, &persisted);
            Self::settle(&mut store, &key, game);
            let _ = self.save_store(emu, &store);
            if at_reset && !self.pending_reset.contains(&name) {
                let was_empty = self.pending_reset.is_empty();
                self.pending_reset.push(name);
                if was_empty && matches!(self.page, Page::Settings(_)) {
                    // Row 0 is now `Does::ApplyRestart`; keep focus on the edited setting so a
                    // single D-pad Up moves straight onto Restart Now.
                    self.chosen = self.chosen.saturating_add(1);
                }
            }
        }
    }

    /// Steps one streaming setting (`core_settings::STREAM_SETTINGS[index]`) for this game.
    fn step_stream(&mut self, game: &mut dyn Control, index: usize, up: bool, wrap: bool) {
        let emu = game.session().emulator().name;
        let defs = core_settings::stream_settings_for_emulator(emu);
        let Some(item) = defs.get(index) else { return };
        let key = self.game_id_key(game);
        let store = self.load_store(game);
        let profile = store.resolve_for_game(&key);
        let resolved = core_settings::resolve_stream_settings(emu, &profile);
        let cur =
            resolved.get(&item.name).and_then(|raw| item.values.parse(raw)).unwrap_or(item.default);
        let mut next = item.values.step(cur, up, wrap);
        // An encoder this player cannot decode is not offered: the step goes past it.
        if item.name == "stream_encoder" {
            let decodes = core_settings::stream_decodes();
            for _ in 0..forge_stream::caps::LADDER.len() {
                if decodes.plays(&item.values.format_persisted(next)) {
                    break;
                }
                next = item.values.step(next, up, true);
            }
        }
        self.put_stream(game, index, next, true);
    }

    /// Sets one streaming setting to `value`, persisting when `keep` is true and queueing a live
    /// update for `selkies-web-core` / `emuserver-session`.
    fn put_stream(&mut self, game: &mut dyn Control, index: usize, value: i32, keep: bool) {
        let emu = game.session().emulator().name;
        let defs = core_settings::stream_settings_for_emulator(emu);
        let Some(item) = defs.get(index) else { return };
        let persisted = item.values.format_persisted(value);
        self.pending_stream_changes.push((item.name.clone(), persisted.clone()));
        let key = self.game_id_key(game);
        let title = self.clean_game_title(game);
        let mut store = self.load_store(game);
        store.set_game_setting_override(&key, &title, &item.name, &persisted);
        if keep {
            let target =
                core_settings::ProfileTarget::Game { game_id: key.clone(), title: String::new() };
            store.settle(&target, core_settings::defaults_of(&defs));
            let _ = self.save_store(emu, &store);
        } else {
            *self.cached_store.borrow_mut() = Some((emu.to_owned(), store));
        }
        // Clamp selection if toggling CBR<->CRF or CPU Encoding changed visible row count.
        let count = self.rows(self.page, game).len();
        if count > 0 && self.chosen >= count {
            self.chosen = count - 1;
        }
    }

    fn apply_restart(&mut self, game: &mut dyn Control) -> MenuFlow {
        match game.reset(true) {
            Ok(_) => {
                self.pending_reset.clear();
                game.say("Restarted game to apply settings");
                MenuFlow::Resume
            }
            Err(why) => {
                self.said = format!("Could not restart: {why}");
                MenuFlow::Stay
            }
        }
    }

    fn save_slot(&mut self, slot: usize, game: &mut dyn Control) -> MenuFlow {
        self.chosen = slot;
        self.said = match game.save_state(&Target::Slot(slot)) {
            Ok(()) => {
                if cfg!(target_family = "wasm") {
                    crate::i18n::tf("game_menu.toast.saving_slot", &[("slot", &slot.to_string())])
                } else {
                    game.say(&format!("Saved state to slot {slot}"));
                    format!("Saved to Slot {slot}")
                }
            }
            Err(why) => format!("Slot {slot} not saved: {why}"),
        };
        if !cfg!(target_family = "wasm") {
            self.read_pictures(game);
        }
        MenuFlow::Stay
    }

    fn load_slot(&mut self, slot: usize, game: &mut dyn Control) -> MenuFlow {
        self.chosen = slot;
        if !game.session().is_used(slot) {
            self.said = format!("Slot {slot} is empty");
            return MenuFlow::Stay;
        }
        match game.load_state(&Target::Slot(slot)) {
            Ok(_) => {
                if cfg!(target_family = "wasm") {
                    self.said = crate::i18n::tf(
                        "game_menu.toast.loading_slot",
                        &[("slot", &slot.to_string())],
                    );
                    MenuFlow::Stay
                } else {
                    game.say(&format!("Loaded state from slot {slot}"));
                    MenuFlow::Resume
                }
            }
            Err(why) => {
                self.said = format!("Slot {slot}: {why}");
                MenuFlow::Stay
            }
        }
    }

    /// Does what the chosen row or slot does.
    fn choose(&mut self, game: &mut dyn Control) -> MenuFlow {
        if self.page.has_slots() {
            return self.save_slot(self.chosen, game);
        }
        let rows = self.rows(self.page, game);
        let Some(row) = rows.get(self.chosen) else { return MenuFlow::Stay };
        match row.does {
            Does::Resume => MenuFlow::Resume,
            Does::ApplyRestart => self.apply_restart(game),
            Does::Open(page) => {
                self.open_page(page, game);
                MenuFlow::Stay
            }
            Does::Ask(ask) => {
                self.asking = Some((ask, false));
                MenuFlow::Stay
            }
            Does::Setting(_) | Does::StreamSetting(_) if row.slide.is_some() => MenuFlow::Stay,
            Does::Setting(index) => {
                self.step(game, index, true, true);
                MenuFlow::Stay
            }
            Does::StreamSetting(index) => {
                self.step_stream(game, index, true, true);
                MenuFlow::Stay
            }
            Does::Disc(at) => self.choose_disc(at, game),
            Does::CycleProfile(by) => {
                self.cycle_game_profile(game, by);
                MenuFlow::Stay
            }
            Does::Screenshot if game.does_itself(Itself::Screenshot) => {
                self.said = "Screenshot saved".into();
                MenuFlow::Stay
            }
            Does::Screenshot => {
                let path = game.screenshot_file();
                let (size, rgba) = game.picture();
                if size.0 == 0 || size.1 == 0 {
                    self.said = "No picture frame available yet".into();
                } else {
                    #[cfg(target_family = "wasm")]
                    {
                        let _ = (path, rgba);
                    }
                    #[cfg(not(target_family = "wasm"))]
                    {
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        match forge_app::files::write_png(&path, size, &rgba) {
                            Ok(()) => {
                                game.say("Screenshot saved");
                                self.said = format!("Saved screenshot: {}", path.display());
                            }
                            Err(e) => self.said = format!("Screenshot failed: {e}"),
                        }
                    }
                }
                MenuFlow::Stay
            }
            Does::CreateSaveBackup if game.does_itself(Itself::KeepSave) => {
                self.said = "The save is on the server".into();
                MenuFlow::Stay
            }
            Does::ExportSave if game.does_itself(Itself::ExportSave) => {
                self.said = "The save is in your downloads".into();
                MenuFlow::Stay
            }
            Does::CreateSaveBackup => {
                let Some(data) = game.save_data() else {
                    self.said = "This game has no battery / SRAM save data".into();
                    return MenuFlow::Stay;
                };
                let dir = self.core_data_dir(game);
                let key = self.game_id_key(game);
                match saves::create_backup(&dir, &key, data) {
                    Ok(path) => {
                        let name = path
                            .file_stem()
                            .map_or_else(|| "backup".into(), |s| s.to_string_lossy().into_owned());
                        self.said = format!("Created backup: {name}");
                        self.refresh_saves(game);
                    }
                    Err(e) => self.said = format!("Backup failed: {e}"),
                }
                MenuFlow::Stay
            }
            Does::RestoreSaveBackup(idx) => {
                let Some(b) = self.backups.get(idx).cloned() else { return MenuFlow::Stay };
                match std::fs::read(&b.path) {
                    Ok(bytes) => match game.load_save_data(&bytes) {
                        Ok(()) => {
                            game.say(&format!("Restored save {}", b.name));
                            self.said = format!("Restored backup: {}", b.name);
                        }
                        Err(e) => self.said = format!("Restore failed: {e}"),
                    },
                    Err(e) => self.said = format!("Could not read backup: {e}"),
                }
                MenuFlow::Stay
            }
            Does::ExportSave => {
                let Some(data) = game.save_data() else {
                    self.said = "This game has no battery / SRAM save data to export".into();
                    return MenuFlow::Stay;
                };
                let dir = self.core_data_dir(game);
                let key = self.game_id_key(game);
                match saves::export_save(&dir, &key, "srm", data) {
                    Ok(path) => self.said = format!("Exported save to {}", path.display()),
                    Err(e) => self.said = format!("Export failed: {e}"),
                }
                MenuFlow::Stay
            }
            Does::ImportSave(idx) => {
                let Some(item) = self.imports.get(idx).cloned() else { return MenuFlow::Stay };
                let expected = game.save_data().map(|b| b.len());
                match std::fs::read(&item.path) {
                    Ok(raw) => {
                        let norm = saves::normalize_import(&raw, expected);
                        match game.load_save_data(&norm) {
                            Ok(()) => {
                                game.say("Imported save file");
                                self.said =
                                    format!("Imported {} ({} bytes)", item.name, norm.len());
                            }
                            Err(e) => self.said = format!("Import rejected by core: {e}"),
                        }
                    }
                    Err(e) => self.said = format!("Could not read file: {e}"),
                }
                MenuFlow::Stay
            }
            Does::ReportStage(stage) => {
                self.asking = Some((Ask::ReportAction(ReportKind::Compatibility, stage), true));
                MenuFlow::Stay
            }
            Does::ReportBug => {
                self.asking = Some((Ask::ReportAction(ReportKind::Bug, CompatStage::InGame), true));
                MenuFlow::Stay
            }
            Does::OpenHelp => {
                let url = "https://github.com/emuforge/harness";
                if game.does_itself(Itself::Open(url.into())) {
                    return MenuFlow::Stay;
                }
                match report::open_browser(url) {
                    Ok(()) => self.said = "Opened emuforge/harness on GitHub".into(),
                    Err(e) => self.said = format!("Visit {url} ({e})"),
                }
                MenuFlow::Stay
            }
            Does::OpenSelkies => {
                let url = "https://selkies.io/";
                if game.does_itself(Itself::Open(url.into())) {
                    return MenuFlow::Stay;
                }
                match report::open_browser(url) {
                    Ok(()) => self.said = "Opened selkies.io".into(),
                    Err(e) => self.said = format!("Visit {url} ({e})"),
                }
                MenuFlow::Stay
            }
            Does::Nothing => MenuFlow::Stay,
        }
    }

    fn build_report(
        &self,
        game: &dyn Control,
        kind: ReportKind,
        stage: CompatStage,
    ) -> PendingReport {
        let session = game.session();
        let emu = session.emulator();
        let commit = emu.commit.unwrap_or("").to_owned();
        let seconds = self.ctx.started_at.map_or(10.0, |t| t.elapsed().as_secs_f64());
        PendingReport {
            kind,
            emulator: emu.name.to_owned(),
            version: emu.version.to_owned(),
            commit,
            game_title: self.clean_game_title(game),
            game_id: self.game_id_key(game),
            release: self.ctx.release.clone().unwrap_or_default(),
            seconds,
            previous: self.current_compat.unwrap_or(CompatStage::Untested),
            reported: stage,
            note: String::new(),
        }
    }

    /// What was asked was answered.
    fn answer(&mut self, ask: Ask, yes: bool, game: &mut dyn Control) -> MenuFlow {
        self.asking = None;
        match ask {
            Ask::ReportAction(kind, stage) => {
                let rep = self.build_report(game, kind, stage);
                if yes {
                    let url = report::github_issue_url(&rep);
                    let opened = match game.does_itself(Itself::Open(url.clone())) {
                        true => Ok(()),
                        false => report::open_browser(&url),
                    };
                    match opened {
                        Ok(()) => {
                            self.said = match kind {
                                ReportKind::Compatibility => {
                                    "Opened pre-filled compatibility report on GitHub".into()
                                }
                                ReportKind::Bug => "Opened pre-filled bug report on GitHub".into(),
                            };
                        }
                        Err(e) => {
                            let _ = report::save_pending(&self.ctx.frontend_data, rep);
                            self.said = format!("Saved report locally (browser unavailable: {e})");
                        }
                    }
                    MenuFlow::Stay
                } else {
                    match report::save_pending(&self.ctx.frontend_data, rep) {
                        Ok(_count) => {
                            game.say("Report saved - file anytime from Home Settings");
                            MenuFlow::Resume
                        }
                        Err(e) => {
                            self.said = format!("Could not save report: {e}");
                            MenuFlow::Stay
                        }
                    }
                }
            }
            Ask::SoftReset => {
                if !yes {
                    return MenuFlow::Stay;
                }
                match game.reset(false) {
                    Ok(_) => {
                        self.pending_reset.clear();
                        MenuFlow::Resume
                    }
                    Err(why) => {
                        self.said = format!("Not reset: {why}");
                        MenuFlow::Stay
                    }
                }
            }
            Ask::HardReset => {
                if !yes {
                    return MenuFlow::Stay;
                }
                match game.reset(true) {
                    Ok(_) => {
                        self.pending_reset.clear();
                        MenuFlow::Resume
                    }
                    Err(why) => {
                        self.said = format!("Not reset: {why}");
                        MenuFlow::Stay
                    }
                }
            }
            Ask::RestoreControls => {
                if !yes {
                    return MenuFlow::Stay;
                }
                let emu = game.session().emulator().name;
                let key = self.game_id_key(game);
                let title = self.clean_game_title(game);
                let mut store = self.load_store(game);
                store.set_game_controls_override(&key, &title, None);
                let _ = self.save_store(emu, &store);
                let resolved = store.resolve_for_game(&key);
                let core_dir = self.core_data_dir(game);
                let ctrl_text = core_settings::resolve_launch_controls(&resolved, Some(&core_dir));
                game.set_controls_text(ctrl_text.as_deref().unwrap_or(""));
                if let Some(ed) = &mut self.ctrl_editor {
                    ed.apply_controls_text(ctrl_text.as_deref());
                }
                self.said = "Reset this game's controller bindings to profile defaults".into();
                MenuFlow::Stay
            }
            Ask::RestoreAllSettings => {
                if !yes {
                    return MenuFlow::Stay;
                }
                let emu = game.session().emulator().name;
                let key = self.game_id_key(game);
                let mut store = self.load_store(game);
                store.clear_game(&key);
                let _ = self.save_store(emu, &store);
                let resolved = store.resolve_for_game(&key);
                self.apply_resolved_profile(game, &resolved);
                if self.said.is_empty() || !self.said.contains("restart") {
                    self.said = "Reset this game to the core's Default profile".into();
                }
                MenuFlow::Stay
            }
            Ask::Quit => {
                if !yes {
                    return MenuFlow::Stay;
                }
                game.quit();
                MenuFlow::Resume
            }
            Ask::DeleteSlot(slot) => {
                if !yes {
                    return MenuFlow::Stay;
                }
                match game.delete_slot(slot) {
                    Ok(()) => {
                        self.said = format!("Deleted Slot {slot}");
                        self.read_pictures(game);
                    }
                    Err(e) => self.said = format!("Could not delete Slot {slot}: {e}"),
                }
                MenuFlow::Stay
            }
        }
    }

    fn move_by(&mut self, by: isize, game: &dyn Control) {
        let count = self.count(game);
        if count == 0 {
            return;
        }
        self.chosen = (self.chosen as isize + by).rem_euclid(count as isize) as usize;
    }

    /// The 4-way moves on and off the first page's pinned Resume and Quit buttons: Left and Right
    /// go between them, Down goes from either to the list under them, and Up from the top of the
    /// list comes back to Resume. `None` leaves the press to the list.
    fn press_pinned(
        &mut self,
        button: Button,
        mobile_land: bool,
        game: &dyn Control,
    ) -> Option<MenuFlow> {
        if !matches!(button, Button::Up | Button::Down | Button::Left | Button::Right) {
            return None;
        }
        let rows = self.rows(Page::Main, game);
        let pins = pinned(Page::Main, &rows);
        let at = self.chosen;
        if pins == 0 {
            return None;
        }
        // In portrait, Save States (2) and Controls (3) sit right under Resume (0) and Quit (1).
        if self.is_mobile() && !mobile_land && at == pins + 1 && button == Button::Up {
            self.chosen = (pins - 1).min(1);
            return Some(MenuFlow::Stay);
        }
        if at > pins {
            return None;
        }
        let last = rows.len().saturating_sub(1);
        match button {
            Button::Up if at == pins => self.chosen = 0,
            Button::Up => self.chosen = last,
            Button::Down if at < pins && last >= pins => self.chosen = pins,
            Button::Left if at > 0 && at < pins => self.chosen = at - 1,
            Button::Left if at == 0 && mobile_land => self.sidebar_focus = true,
            Button::Right if at + 1 < pins => self.chosen = at + 1,
            _ if at < pins => {}
            // The first row of the list keeps its own Left and Right (a slider, a profile).
            _ => return None,
        }
        Some(MenuFlow::Stay)
    }

    fn apply_ctrl_hit(&mut self, hit: CtrlHit, right_click: bool, game: &mut dyn Control) {
        let Some(ed) = &mut self.ctrl_editor else { return };
        let mut changed_bindings = false;
        match hit {
            CtrlHit::Mode(mode) => ed.mode = mode,
            CtrlHit::StartWizard => ed.start_wizard(),
            CtrlHit::CancelCapture => ed.cancel_capture(Some("Binding cancelled")),
            CtrlHit::Hotspot(idx) => {
                if right_click {
                    ed.reset_single(idx);
                    changed_bindings = true;
                } else {
                    ed.start_bind(idx);
                }
            }
            CtrlHit::ResetDefaults => {
                self.asking = Some((Ask::RestoreControls, false));
                return;
            }
            CtrlHit::Tuning(which, delta) if ed.step_tuning(which, delta) => {
                changed_bindings = true;
            }
            _ => {}
        }
        if changed_bindings {
            self.sync_in_game_controls(game);
        }
    }

    /// Icon glyph for an in-game pause menu page.
    fn page_icon(page: Page) -> &'static str {
        match page {
            Page::Main => ui::PLAY,
            Page::SaveStates => ui::DATABASE,
            Page::GameSaves => ui::FOLDER,
            Page::Discs => ui::DISC,
            Page::Controls => ui::CONTROLLER,
            Page::Settings(SettingCategory::Video) => ui::MONITOR,
            Page::Settings(SettingCategory::Audio) => ui::SLIDERS,
            Page::Settings(SettingCategory::System) => ui::CPU,
            Page::Settings(SettingCategory::Enhancements) => ui::SPARKLE,
            Page::Settings(SettingCategory::Input) => ui::CONTROLLER,
            Page::Settings(SettingCategory::Streaming) => ui::GLOBE,
            Page::Report => ui::INFO,
        }
    }

    fn sidebar_label(page: Page) -> &'static str {
        match page {
            Page::Main => crate::i18n::t("home.quick_menu"),
            Page::Report => crate::i18n::t("game_menu.report"),
            other => other.title(),
        }
    }

    fn does_icon(does: Does) -> &'static str {
        match does {
            Does::Resume => ui::PLAY,
            Does::ApplyRestart => ui::REFRESH,
            Does::Open(p) => Self::page_icon(p),
            Does::Disc(_) => ui::DISC,
            Does::Screenshot => ui::IMAGE,
            Does::CreateSaveBackup
            | Does::RestoreSaveBackup(_)
            | Does::ExportSave
            | Does::ImportSave(_) => ui::FOLDER,
            Does::Setting(_) | Does::StreamSetting(_) | Does::CycleProfile(_) => ui::SLIDERS,
            Does::ReportStage(_) | Does::ReportBug => ui::INFO,
            Does::OpenHelp | Does::OpenSelkies => ui::LINK,
            Does::Ask(Ask::Quit) => ui::CLOSE,
            Does::Ask(_) => ui::REFRESH,
            Does::Nothing => ui::INFO,
        }
    }

    /// Touch- and gamepad-friendly mobile in-game pause menu (Portrait & Landscape).
    fn draw_mobile(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        shown: &Shown,
        game: &dyn Control,
    ) {
        let c = &theme.colours;
        let safe = fm.safe;
        let u = fm.u;
        self.hits.clear();
        self.touch_preview_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.touch_preview_vp = None;

        // Fullscreen 1:1 touch layout editor directly over the live paused game frame!
        if self.page == Page::Controls && self.touch_fullscreen {
            self.draw_mobile_touch_fullscreen(canvas, theme, fm);
            return;
        }

        // Lighter scrim on Video settings so scaling/shader tweaks are visible live behind the sheet.
        let shade = if shown.see_through { c.shade.alpha(105) } else { c.shade.alpha(192) };
        canvas.clear_rgba(shade);

        if fm.portrait {
            self.draw_mobile_portrait(canvas, theme, fm, shown);
        } else {
            self.draw_mobile_landscape(canvas, theme, fm, shown, game);
        }

        // Floating feedback toast (above bottom safe edge).
        if !shown.said.is_empty() && shown.asking.is_none() {
            let toast_h = 36.0 * u;
            let max_w = (safe.w - 24.0 * u).min(420.0 * u);
            let fit = self.text.fit(&shown.said, 13.0 * u, Face::Bold, max_w - 24.0 * u);
            let tw = (self.text.width(&fit, 13.0 * u, Face::Bold) + 24.0 * u).min(max_w);
            let tr = Rect::new(
                safe.x + (safe.w - tw) * 0.5,
                safe.y + safe.h - toast_h - 10.0 * u,
                tw,
                toast_h,
            );
            canvas.rounded(tr, 18.0 * u, c.accent);
            self.text.draw_centred(
                canvas,
                (tr.x + tr.w * 0.5, tr.y + tr.h * 0.5 + 4.5 * u),
                &fit,
                13.0 * u,
                Face::Bold,
                c.on_accent,
            );
        }

        if let Some((ask, yes)) = shown.asking {
            self.hits.clear();
            self.draw_mobile_confirm(canvas, theme, fm, ask, yes);
        }
    }

    fn draw_mobile_portrait(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        shown: &Shown,
    ) {
        let c = &theme.colours;
        let safe = fm.safe;
        let u = fm.u;
        let pad = 12.0 * u;

        let is_deck = theme.style == crate::theme::UiStyle::Deck;
        let is_folio = theme.style == crate::theme::UiStyle::Folio;
        let light = crate::style::is_light(c.background);
        let wm = resolve_pause_wordmark(&self.ctx, &shown.about);
        let top_hud_h = if is_deck { 60.0 * u } else { 0.0 };
        if is_deck {
            // Floating frosted top HUD pill leaving the paused game visible below.
            let hud_r = Rect::new(
                safe.x + 10.0 * u,
                safe.y + 8.0 * u,
                (safe.w - 20.0 * u).max(180.0 * u),
                top_hud_h - 6.0 * u,
            );
            canvas.rounded(hud_r, 15.0 * u, Rgba(10, 14, 26, 218));
            if let Some(hero) = self.ctx.hero.as_deref() {
                let hw = hud_r.w * 0.58;
                canvas.image_feathered(
                    Rect::new(hud_r.x + hud_r.w - hw, hud_r.y, hw, hud_r.h),
                    15.0 * u,
                    hero,
                    0.34,
                    true,
                    [0.72, 0.0, 0.0, 0.0],
                );
            }
            canvas.outline(hud_r, 15.0 * u, 1.0, Rgba(255, 255, 255, 36));
            let mut htx = hud_r.x + 12.0 * u;
            if let Some(cov) = self.ctx.cover.as_deref() {
                let ch = hud_r.h - 12.0 * u;
                let cw = (ch * 0.78).max(26.0 * u);
                let cr = Rect::new(htx, hud_r.y + 6.0 * u, cw, ch);
                canvas.image_contain_rounded(cr, 5.0 * u, cov, 1.0);
                canvas.outline(cr, 5.0 * u, 1.0, Rgba(255, 255, 255, 34));
                htx += cw + 10.0 * u;
            } else {
                canvas.circle(
                    (hud_r.x + 18.0 * u, hud_r.y + hud_r.h * 0.5),
                    5.0 * u,
                    Rgba::hex(0xf59e0b),
                );
                htx = hud_r.x + 32.0 * u;
            }
            let mut hud_right = hud_r.x + hud_r.w - 10.0 * u;
            if let Some(wm_img) = wm.as_deref()
                && hud_r.w >= 240.0 * u
            {
                let wm_h = 18.0 * u;
                let max_w = (hud_r.w * 0.28).min(76.0 * u);
                let w = (wm_h * wm_img.shape().clamp(1.2, 5.0)).min(max_w);
                let drawn = crate::style::draw_wordmark_badge(
                    canvas,
                    wm_img,
                    hud_right - w,
                    hud_r.y + (hud_r.h - wm_h) * 0.5,
                    wm_h,
                    max_w,
                );
                if drawn > 0.0 {
                    hud_right -= drawn + 8.0 * u;
                }
            }
            let htw = (hud_right - htx).max(70.0 * u);
            let tfit = self.text.fit(&shown.game, 14.0 * u, Face::Bold, htw);
            self.text.draw(
                canvas,
                (htx, hud_r.y + 22.0 * u),
                &tfit,
                14.0 * u,
                Face::Bold,
                Rgba::hex(0xf8fafc),
            );
            let sub = format!("PAUSED  ·  {}", shown.about);
            let sfit = self.text.fit(&sub, 11.0 * u, Face::Regular, htw);
            self.text.draw(
                canvas,
                (htx, hud_r.y + 40.0 * u),
                &sfit,
                11.0 * u,
                Face::Regular,
                Rgba::hex(0x94a3b8),
            );
            canvas.push_region(
                forge_app::ui_inspect::UiRegionKind::TopBar,
                "deck_pause_hud",
                "Paused Game HUD",
                hud_r,
            );
        }

        // DECK docks the mobile pause menu as a comfortable bottom sheet leaving ~28% of the
        // paused gameplay frame vividly visible at the top!
        let panel = if is_deck {
            let sheet_h =
                (safe.h * 0.72).clamp(320.0 * u, (safe.h - top_hud_h - 24.0 * u).max(200.0 * u));
            Rect::new(
                safe.x + 10.0 * u,
                (safe.y + safe.h - sheet_h - 10.0 * u).max(safe.y + top_hud_h + 12.0 * u),
                (safe.w - 20.0 * u).max(200.0 * u),
                sheet_h,
            )
        } else {
            Rect::new(
                safe.x + 8.0 * u,
                safe.y + 8.0 * u,
                (safe.w - 16.0 * u).max(200.0 * u),
                (safe.h - 16.0 * u).max(200.0 * u),
            )
        };
        let panel_r = if is_deck {
            22.0 * u
        } else if is_folio {
            16.0 * u
        } else {
            18.0 * u
        };
        let panel_bg = if is_folio {
            if light { Rgba(248, 246, 240, 236) } else { Rgba(18, 20, 25, 228) }
        } else if shown.see_through {
            c.background.alpha(228)
        } else {
            c.background.alpha(244)
        };
        canvas.rounded(panel, panel_r, panel_bg);
        canvas.outline(
            panel,
            panel_r,
            1.0 * u,
            if is_deck || is_folio {
                if light { Rgba(25, 24, 22, 34) } else { Rgba(255, 255, 255, 38) }
            } else {
                c.high
            },
        );
        canvas.push_region(
            forge_app::ui_inspect::UiRegionKind::GameMenu,
            if is_folio { "folio_pause_theater" } else { "pause_sheet" },
            shown.page.title(),
            panel,
        );

        // Header bar inside sheet.
        let hdr_h = if is_deck { 62.0 * u } else { 58.0 * u };
        let hdr = Rect::new(panel.x, panel.y, panel.w, hdr_h);
        canvas.rounded(Rect::new(hdr.x, hdr.y, hdr.w, hdr.h), panel_r, c.panel);
        canvas.fill(Rect::new(hdr.x, hdr.y + hdr.h - panel_r, hdr.w, panel_r), c.panel);
        if let Some(hero) = self.ctx.hero.as_deref() {
            let hw = hdr.w * 0.56;
            canvas.image_feathered(
                Rect::new(hdr.x + hdr.w - hw, hdr.y, hw, hdr.h),
                0.0,
                hero,
                if light { 0.16 } else { 0.28 },
                true,
                [0.72, 0.0, 0.0, 0.0],
            );
        }
        canvas.fill(Rect::new(hdr.x, hdr.y + hdr.h - 1.0, hdr.w, 1.0), c.high);

        let resume_w = if shown.page == Page::Main { 104.0 * u } else { 42.0 * u };
        let resume_h = 40.0 * u;
        // On the first page Quit is pinned at the header's right end, with Resume beside it.
        let pins = pinned(shown.page, &shown.rows);
        let quit_w = if pins > 0 { 40.0 * u + 8.0 * u } else { 0.0 };
        let resume_r = Rect::new(
            hdr.x + hdr.w - pad - quit_w - resume_w,
            hdr.y + (hdr.h - resume_h) * 0.5,
            resume_w,
            resume_h,
        );
        if pins > 0 {
            let quit_r = Rect::new(resume_r.x + resume_w + 8.0 * u, resume_r.y, 40.0 * u, resume_h);
            let focused = shown.chosen == 1;
            canvas.rounded(quit_r, 12.0 * u, c.danger.alpha(if focused { 62 } else { 30 }));
            if focused {
                crate::style::draw_focus_ring(canvas, quit_r, 12.0 * u, c.danger, theme, u);
            } else {
                canvas.outline(quit_r, 12.0 * u, 1.0 * u, c.danger.alpha(120));
            }
            self.text.draw_centred(
                canvas,
                (quit_r.x + quit_r.w * 0.5, quit_r.y + quit_r.h * 0.5 + 5.5 * u),
                ui::CLOSE,
                16.0 * u,
                Face::Icons,
                c.danger,
            );
            self.hits.push((quit_r, MenuHit::Item(1)));
        }
        // Highlight header Resume button when gamepad focus is on the Resume row (Main portrait).
        let resume_focused = shown.page == Page::Main
            && shown.rows.get(shown.chosen).is_some_and(|r| r.does == Does::Resume);
        let resume_ink = if resume_focused {
            canvas.rounded(resume_r, 12.0 * u, c.accent);
            canvas.outline(resume_r, 12.0 * u, (2.0 * u).max(1.5), c.on_accent.alpha(220));
            crate::style::draw_focus_ring(
                canvas,
                Rect::new(
                    resume_r.x - 2.0 * u,
                    resume_r.y - 2.0 * u,
                    resume_r.w + 4.0 * u,
                    resume_r.h + 4.0 * u,
                ),
                14.0 * u,
                c.accent,
                theme,
                u,
            );
            c.on_accent
        } else {
            canvas.rounded(resume_r, 12.0 * u, c.accent.alpha(42));
            canvas.outline(resume_r, 12.0 * u, 1.0 * u, c.accent.alpha(140));
            c.accent
        };
        if shown.page == Page::Main {
            let tx = resume_r.x + 14.0 * u;
            let by = resume_r.y + resume_r.h * 0.5 + 5.0 * u;
            self.text.draw(canvas, (tx, by), ui::PLAY, 14.5 * u, Face::Icons, resume_ink);
            self.text.draw(canvas, (tx + 20.0 * u, by), "Resume", 14.0 * u, Face::Bold, resume_ink);
        } else {
            self.text.draw_centred(
                canvas,
                (resume_r.x + resume_r.w * 0.5 + 1.0 * u, resume_r.y + resume_r.h * 0.5 + 5.5 * u),
                ui::PLAY,
                16.0 * u,
                Face::Icons,
                resume_ink,
            );
        }
        self.hits.push((resume_r, MenuHit::Resume));

        let mut hx = hdr.x + pad;
        if shown.page != Page::Main {
            let back_s = 40.0 * u;
            let back_r = Rect::new(hx, hdr.y + (hdr.h - back_s) * 0.5, back_s, back_s);
            canvas.rounded(back_r, 11.0 * u, c.raised);
            self.text.draw_centred(
                canvas,
                (back_r.x + back_r.w * 0.5, back_r.y + back_r.h * 0.5 + 5.5 * u),
                ui::ARROW_LEFT,
                17.0 * u,
                Face::Icons,
                c.text,
            );
            self.hits.push((back_r, MenuHit::Back));
            hx += back_s + 10.0 * u;
        }

        let title_w = (resume_r.x - hx - 10.0 * u).max(60.0 * u);
        if shown.page == Page::Main && is_deck {
            let pw = self.text.draw(
                canvas,
                (hx, hdr.y + 21.0 * u),
                "PAUSED",
                10.5 * u,
                Face::Bold,
                c.accent,
            );
            if let Some(wm_img) = wm.as_deref()
                && title_w - pw >= 62.0 * u
            {
                let _ = crate::style::draw_wordmark_badge(
                    canvas,
                    wm_img,
                    hx + pw + 8.0 * u,
                    hdr.y + 8.0 * u,
                    16.0 * u,
                    (title_w - pw - 10.0 * u).min(68.0 * u),
                );
            }
            let tfit = self.text.fit(&shown.game, 17.0 * u, Face::Bold, title_w);
            self.text.draw(canvas, (hx, hdr.y + 44.0 * u), &tfit, 17.0 * u, Face::Bold, c.text);
        } else if shown.page == Page::Main {
            let mut sub_x = hx;
            if let Some(wm_img) = wm.as_deref()
                && title_w >= 130.0 * u
            {
                let drawn = crate::style::draw_wordmark_badge(
                    canvas,
                    wm_img,
                    sub_x,
                    hdr.y + 33.0 * u,
                    16.0 * u,
                    66.0 * u,
                );
                if drawn > 0.0 {
                    sub_x += drawn + 6.0 * u;
                }
            }
            let tfit = self.text.fit(&shown.game, 16.5 * u, Face::Bold, title_w);
            self.text.draw(canvas, (hx, hdr.y + 25.0 * u), &tfit, 16.5 * u, Face::Bold, c.text);
            let sub_col = if shown.stopped { c.danger } else { c.dim };
            let sfit = self.text.fit(
                &shown.about,
                11.5 * u,
                Face::Regular,
                (hx + title_w - sub_x).max(40.0 * u),
            );
            self.text.draw(
                canvas,
                (sub_x, hdr.y + 45.0 * u),
                &sfit,
                11.5 * u,
                Face::Regular,
                sub_col,
            );
        } else {
            let tfit = self.text.fit(shown.page.title(), 17.5 * u, Face::Bold, title_w);
            self.text.draw(
                canvas,
                (hx, hdr.y + hdr.h * 0.5 + 6.0 * u),
                &tfit,
                17.5 * u,
                Face::Bold,
                c.text,
            );
        }

        let cur_y = hdr.y + hdr.h + 10.0 * u;
        let inner_x = panel.x + pad;
        let inner_w = panel.w - pad * 2.0;

        let body =
            Rect::new(inner_x, cur_y, inner_w, (panel.y + panel.h - pad - cur_y).max(80.0 * u));
        match shown.page {
            Page::Main => self.draw_mobile_main_portrait(canvas, theme, u, body, shown),
            Page::SaveStates => self.draw_mobile_slots(canvas, theme, u, body, shown, 2),
            Page::Controls => self.draw_mobile_controls(canvas, theme, fm, body),
            _ => self.draw_mobile_rows(canvas, theme, u, body, shown, true),
        }
    }

    fn draw_mobile_landscape(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        shown: &Shown,
        game: &dyn Control,
    ) {
        let c = &theme.colours;
        let safe = fm.safe;
        let u = fm.u;
        let pad = 8.0 * u;
        let gap = 10.0 * u;

        let side_w = (safe.w * 0.28).clamp(186.0 * u, 224.0 * u);
        let side = Rect::new(
            safe.x + 6.0 * u,
            safe.y + 6.0 * u,
            side_w,
            (safe.h - 12.0 * u).max(160.0 * u),
        );
        let pane_x = side.x + side.w + gap;
        let pane_w = (safe.x + safe.w - 6.0 * u - pane_x).max(200.0 * u);
        let pane = Rect::new(pane_x, side.y, pane_w, side.h);

        let panel_bg = if shown.see_through { c.panel.alpha(228) } else { c.panel.alpha(248) };
        canvas.rounded(side, 16.0 * u, panel_bg);
        canvas.outline(side, 16.0 * u, 1.0 * u, c.high);
        canvas.push_region(
            forge_app::ui_inspect::UiRegionKind::Rail,
            "pause_sidebar",
            "Pause Navigation",
            side,
        );

        // Sidebar header: Emulator wordmark + Game Title + Emulator + Full-width Resume button.
        let mut sy = side.y + pad;
        let sx = side.x + pad;
        let sw = side.w - pad * 2.0;

        if let Some(wm_img) = resolve_pause_wordmark(&self.ctx, &shown.about) {
            let drawn = crate::style::draw_wordmark_badge(
                canvas,
                &wm_img,
                sx,
                sy,
                18.0 * u,
                sw.min(82.0 * u),
            );
            if drawn > 0.0 {
                sy += 22.0 * u;
            }
        } else if theme.style == crate::theme::UiStyle::Deck {
            self.text.draw(
                canvas,
                (sx, sy + 9.5 * u),
                crate::i18n::t("game_menu.paused_upper"),
                9.0 * u,
                Face::Bold,
                c.accent,
            );
            sy += 12.0 * u;
        } else if theme.style == crate::theme::UiStyle::Folio {
            self.text.draw(
                canvas,
                (sx, sy + 9.5 * u),
                crate::i18n::t("game_menu.paused_upper"),
                9.0 * u,
                Face::MonoBold,
                c.accent,
            );
            sy += 12.0 * u;
        } else if theme.style == crate::theme::UiStyle::Kart {
            self.text.draw(
                canvas,
                (sx, sy + 9.5 * u),
                crate::i18n::t("game_menu.service_menu"),
                9.0 * u,
                Face::MonoBold,
                crate::style::kart_gold_ink(c.background),
            );
            sy += 12.0 * u;
        }
        let gface =
            if theme.style == crate::theme::UiStyle::Folio { Face::SerifBold } else { Face::Bold };
        let gfit = self.text.fit(&shown.game, 14.0 * u, gface, sw);
        self.text.draw(canvas, (sx, sy + 13.5 * u), &gfit, 14.0 * u, gface, c.text);
        let sub_col = if shown.stopped { c.danger } else { c.dim };
        let afit = self.text.fit(&shown.about, 10.5 * u, Face::Regular, sw);
        self.text.draw(canvas, (sx, sy + 26.5 * u), &afit, 10.5 * u, Face::Regular, sub_col);
        sy += 32.0 * u;

        let res_h = 36.0 * u;
        let res_r = Rect::new(sx, sy, sw, res_h);
        canvas.rounded(res_r, 11.0 * u, c.accent);
        let r_mid = res_r.y + res_r.h * 0.5 + 4.5 * u;
        let res_lbl = crate::i18n::t("game_menu.resume");
        let r_txt_w = self.text.width(res_lbl, 13.5 * u, Face::Bold) + 20.0 * u;
        let rx0 = res_r.x + (res_r.w - r_txt_w) * 0.5;
        self.text.draw(canvas, (rx0, r_mid), ui::PLAY, 14.0 * u, Face::Icons, c.on_accent);
        self.text.draw(canvas, (rx0 + 20.0 * u, r_mid), res_lbl, 13.5 * u, Face::Bold, c.on_accent);
        self.hits.push((res_r, MenuHit::Resume));
        sy += res_h + 6.0 * u;

        // Bottom pinned quick utility bar (Screenshot | Reset | Quit).
        let util_h = 38.0 * u;
        let util_y = side.y + side.h - pad - util_h;
        let ugap = 6.0 * u;
        let uw = (sw - ugap * 2.0) / 3.0;
        let utils = [
            (ui::IMAGE, c.raised, c.text, MenuHit::Screenshot),
            (ui::REFRESH, c.raised, c.text, MenuHit::Ask(Ask::SoftReset)),
            (ui::CLOSE, c.danger.alpha(38), c.danger, MenuHit::Ask(Ask::Quit)),
        ];
        for (i, &(icon, bg, fg, hit)) in utils.iter().enumerate() {
            let ur = Rect::new(sx + i as f32 * (uw + ugap), util_y, uw, util_h);
            canvas.rounded(ur, 10.0 * u, bg);
            self.text.draw_centred(
                canvas,
                (ur.x + ur.w * 0.5, ur.y + ur.h * 0.5 + 5.5 * u),
                icon,
                16.0 * u,
                Face::Icons,
                fg,
            );
            self.hits.push((ur, hit));
        }

        // Vertical page list between Resume and Utility bar (every item >= 36dp for touch).
        let pages = self.sidebar_pages(game);
        let list_h = (util_y - 6.0 * u - sy).max(40.0 * u);
        let item_gap = 3.0 * u;
        let item_h = ((list_h - item_gap * (pages.len().saturating_sub(1) as f32))
            / pages.len().max(1) as f32)
            .clamp(36.0 * u, 42.0 * u);
        let item_step = item_h + item_gap;
        let total_list_h = pages.len() as f32 * item_step - item_gap;
        let active_idx = pages.iter().position(|&pg| pg == shown.page).unwrap_or(0);
        self.side_max = (total_list_h - list_h).max(0.0);
        if self.side_moved != Some(shown.page) {
            // The page that is open is in the middle, until a finger scrolls the list.
            self.side_moved = None;
            self.side_scroll = active_idx as f32 * item_step - (list_h - item_h) * 0.5;
        }
        self.side_scroll = self.side_scroll.clamp(0.0, self.side_max);
        let nav_scroll = self.side_scroll;
        let used_slots = game.session().slots().iter().filter(|s| s.saved.is_some()).count();

        let nav_clip = Rect::new(sx, sy, sw, list_h);
        self.side_list = nav_clip;
        canvas.push_scroll_clip(nav_clip);
        for (idx, &pg) in pages.iter().enumerate() {
            let r = Rect::new(sx, sy + idx as f32 * item_step - nav_scroll, sw, item_h);
            let top = r.y.max(nav_clip.y);
            let seen = (r.y + r.h).min(nav_clip.y + nav_clip.h) - top;
            if seen <= 0.0 {
                continue;
            }
            let active = pg == shown.page;
            canvas.rounded(r, 10.0 * u, if active { c.accent } else { c.raised.alpha(160) });
            if active && self.sidebar_focus {
                crate::style::draw_focus_ring(canvas, r, 10.0 * u, c.accent, theme, u);
            }
            let fg = if active { c.on_accent } else { c.text };
            let by = r.y + r.h * 0.5 + 4.5 * u;
            self.text.draw(
                canvas,
                (r.x + 10.0 * u, by),
                Self::page_icon(pg),
                14.5 * u,
                Face::Icons,
                fg,
            );
            let badge =
                if pg == Page::SaveStates { Some(format!("{used_slots}/{SLOTS}")) } else { None };
            let badge_w =
                badge.as_ref().map_or(0.0, |b| self.text.width(b, 11.0 * u, Face::Bold) + 8.0 * u);
            let lfit = self.text.fit(
                Self::sidebar_label(pg),
                12.5 * u,
                Face::Bold,
                (r.w - 34.0 * u - badge_w).max(40.0 * u),
            );
            self.text.draw(canvas, (r.x + 30.0 * u, by), &lfit, 12.5 * u, Face::Bold, fg);
            if let Some(b) = badge {
                let bw = self.text.width(&b, 11.0 * u, Face::Bold);
                self.text.draw(
                    canvas,
                    (r.x + r.w - bw - 8.0 * u, by),
                    &b,
                    11.0 * u,
                    Face::Bold,
                    if active { c.on_accent } else { c.dim },
                );
            }
            // Only so much of a cut one as a finger can hit.
            if seen >= item_h * 0.5 {
                self.hits.push((Rect::new(r.x, top, r.w, seen), MenuHit::OpenPage(pg)));
            }
        }
        canvas.pop_clip();

        // Right Content Pane.
        let content_bg =
            if shown.see_through { c.background.alpha(224) } else { c.background.alpha(246) };
        canvas.rounded(pane, 16.0 * u, content_bg);
        canvas.outline(pane, 16.0 * u, 1.0 * u, c.high);
        canvas.push_region(
            forge_app::ui_inspect::UiRegionKind::Details,
            "pause_pane",
            shown.page.title(),
            pane,
        );

        let mut cy = pane.y + pad;
        let cx = pane.x + pad;
        let cw = pane.w - pad * 2.0;

        // Compact pane title row (only when not on Controls so Controls gets maximum height).
        if shown.page != Page::Controls {
            let hdr_txt = match shown.page {
                Page::Main => crate::i18n::t("game_menu.quick_actions"),
                other => other.title(),
            };
            self.text.draw(
                canvas,
                (cx + 2.0 * u, cy + 17.0 * u),
                hdr_txt,
                16.0 * u,
                Face::Bold,
                c.text,
            );
            if shown.page == Page::SaveStates {
                let sum = crate::i18n::tf(
                    "game_menu.slots_of_used",
                    &[("used", &used_slots.to_string()), ("total", &SLOTS.to_string())],
                );
                let sw_txt = self.text.width(&sum, 12.0 * u, Face::Regular);
                self.text.draw(
                    canvas,
                    (cx + cw - sw_txt - 2.0 * u, cy + 16.0 * u),
                    &sum,
                    12.0 * u,
                    Face::Regular,
                    c.dim,
                );
            }
            cy += 26.0 * u;
        }

        let body = Rect::new(cx, cy, cw, (pane.y + pane.h - pad - cy).max(80.0 * u));
        let pins = pinned(shown.page, &shown.rows);
        match shown.page {
            Page::SaveStates => self.draw_mobile_slots(canvas, theme, u, body, shown, 3),
            Page::Controls => self.draw_mobile_controls(canvas, theme, fm, body),
            Page::Main if pins > 0 && body.h >= 160.0 * u => {
                // Resume and Quit stay over the quick actions, whichever is chosen.
                let group_h = 48.0 * u;
                let group = Rect::new(body.x, body.y, body.w, group_h);
                self.draw_mobile_pinned(canvas, theme, u, group, shown, !self.sidebar_focus);
                let below = group_h + 8.0 * u;
                let list = Rect::new(body.x, body.y + below, body.w, body.h - below);
                let keep = |d: Does| !matches!(d, Does::Resume | Does::Ask(Ask::Quit));
                let focus = !self.sidebar_focus;
                self.draw_mobile_rows_filtered(canvas, theme, u, list, shown, focus, keep);
            }
            _ => self.draw_mobile_rows(canvas, theme, u, body, shown, !self.sidebar_focus),
        }
    }

    /// The first page's pinned Resume and Quit buttons, side by side, on a phone held sideways.
    fn draw_mobile_pinned(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        u: f32,
        group: Rect,
        shown: &Shown,
        show_focus: bool,
    ) {
        let c = &theme.colours;
        let gap = 8.0 * u;
        let resume_w = ((group.w - gap) * 0.58).round();
        let places = [
            Rect::new(group.x, group.y, resume_w, group.h),
            Rect::new(group.x + resume_w + gap, group.y, group.w - resume_w - gap, group.h),
        ];
        for (at, r) in places.into_iter().enumerate() {
            let Some(row) = shown.rows.get(at) else { continue };
            let focused = show_focus && shown.chosen == at;
            let (icon, ink) = if row.does == Does::Resume {
                if focused {
                    canvas.rounded(r, 12.0 * u, c.accent);
                    canvas.outline(r, 12.0 * u, (2.0 * u).max(1.5), c.on_accent.alpha(220));
                    crate::style::draw_focus_ring(
                        canvas,
                        Rect::new(r.x - 2.0 * u, r.y - 2.0 * u, r.w + 4.0 * u, r.h + 4.0 * u),
                        14.0 * u,
                        c.accent,
                        theme,
                        u,
                    );
                    (ui::PLAY, c.on_accent)
                } else {
                    canvas.rounded(r, 12.0 * u, c.accent.alpha(42));
                    canvas.outline(r, 12.0 * u, 1.0 * u, c.accent.alpha(140));
                    (ui::PLAY, c.accent)
                }
            } else {
                canvas.rounded(r, 12.0 * u, c.danger.alpha(if focused { 62 } else { 30 }));
                if focused {
                    crate::style::draw_focus_ring(canvas, r, 12.0 * u, c.danger, theme, u);
                } else {
                    canvas.outline(r, 12.0 * u, 1.0 * u, c.danger.alpha(120));
                }
                (ui::CLOSE, c.danger)
            };
            let icon_w = self.text.width(icon, 15.0 * u, Face::Icons);
            let max_w = (r.w - icon_w - 28.0 * u).max(40.0 * u);
            let label = self.text.fit(&row.label, 14.5 * u, Face::Bold, max_w);
            let label_w = self.text.width(&label, 14.5 * u, Face::Bold);
            let x = r.x + (r.w - icon_w - 8.0 * u - label_w) * 0.5;
            let y = r.y + r.h * 0.5 + 5.0 * u;
            self.text.draw(canvas, (x, y + 0.5 * u), icon, 15.0 * u, Face::Icons, ink);
            self.text.draw(canvas, (x + icon_w + 8.0 * u, y), &label, 14.5 * u, Face::Bold, ink);
            self.hits.push((r, MenuHit::Item(at)));
        }
    }

    fn draw_mobile_main_portrait(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        u: f32,
        area: Rect,
        shown: &Shown,
    ) {
        let c = &theme.colours;
        let slot_sub = shown
            .rows
            .iter()
            .find(|r| r.does == Does::Open(Page::SaveStates))
            .map(|r| r.value.trim_end_matches(" used").to_owned())
            .unwrap_or_else(|| format!("0 / {SLOTS}"));

        // Top 2x2 Quick Action hero grid (always 1 tap away in Portrait).
        let qgap = 8.0 * u;
        let qh = 62.0 * u;
        let qw = (area.w - qgap) * 0.5;
        let quick = [
            (
                ui::DATABASE,
                crate::i18n::t("game_menu.save_states"),
                slot_sub,
                MenuHit::OpenPage(Page::SaveStates),
                Does::Open(Page::SaveStates),
            ),
            (
                ui::CONTROLLER,
                crate::i18n::t("game_menu.controls"),
                crate::i18n::t("game_menu.mobile.touch_and_pad").into(),
                MenuHit::OpenPage(Page::Controls),
                Does::Open(Page::Controls),
            ),
            (
                ui::FOLDER,
                crate::i18n::t("game_menu.game_saves"),
                crate::i18n::t("game_menu.mobile.sram_backup").into(),
                MenuHit::OpenPage(Page::GameSaves),
                Does::Open(Page::GameSaves),
            ),
            (
                ui::IMAGE,
                crate::i18n::t("game_menu.screenshot"),
                crate::i18n::t("game_menu.mobile.save_png").into(),
                MenuHit::Screenshot,
                Does::Screenshot,
            ),
        ];
        let mut quick = Vec::from(quick);
        quick.retain(|(.., does)| !matches!(does, Does::Open(page) if !self.has_page(*page)));
        for (i, (icon, title, sub, hit, does)) in quick.iter().enumerate() {
            let col = i % 2;
            let row = i / 2;
            let r = Rect::new(
                area.x + col as f32 * (qw + qgap),
                area.y + row as f32 * (qh + qgap),
                qw,
                qh,
            );
            let focused = shown.rows.get(shown.chosen).is_some_and(|rw| rw.does == *does);
            canvas.rounded(r, 13.0 * u, if focused { c.raised } else { c.panel });
            canvas.outline(
                r,
                13.0 * u,
                if focused { 2.0 * u } else { 1.0 * u },
                if focused { c.accent } else { c.high },
            );
            self.text.draw(
                canvas,
                (r.x + 12.0 * u, r.y + r.h * 0.5 + 6.0 * u),
                icon,
                20.0 * u,
                Face::Icons,
                c.accent,
            );
            let tx = r.x + 40.0 * u;
            let tw = (r.w - 48.0 * u).max(40.0 * u);
            let tfit = self.text.fit(title, 13.5 * u, Face::Bold, tw);
            self.text.draw(canvas, (tx, r.y + 26.0 * u), &tfit, 13.5 * u, Face::Bold, c.text);
            let sfit = self.text.fit(sub, 11.5 * u, Face::Regular, tw);
            self.text.draw(canvas, (tx, r.y + 46.0 * u), &sfit, 11.5 * u, Face::Regular, c.dim);
            self.hits.push((r, *hit));
        }

        let tiles = quick.len().div_ceil(2) as f32;
        let list_y = area.y + (qh + qgap) * tiles + 4.0 * u;
        let list_area = Rect::new(area.x, list_y, area.w, (area.y + area.h - list_y).max(60.0 * u));
        // Skip rows already represented by the header Resume and Quit buttons and 2x2 Quick Action
        // hero tiles.
        let keep = |d: Does| {
            !matches!(
                d,
                Does::Resume
                    | Does::Ask(Ask::Quit)
                    | Does::Open(Page::SaveStates | Page::Controls | Page::GameSaves)
                    | Does::Screenshot
            )
        };
        self.draw_mobile_rows_filtered(canvas, theme, u, list_area, shown, true, keep);
    }

    fn draw_mobile_rows(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        u: f32,
        area: Rect,
        shown: &Shown,
        show_focus: bool,
    ) {
        self.draw_mobile_rows_filtered(canvas, theme, u, area, shown, show_focus, |_| true);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_rows_filtered(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        u: f32,
        area: Rect,
        shown: &Shown,
        show_focus: bool,
        keep: impl Fn(Does) -> bool,
    ) {
        let c = &theme.colours;
        let row_h = 56.0 * u;
        let gap = 7.0 * u;
        let step = row_h + gap;
        let visible_rows: Vec<(usize, &Row)> =
            shown.rows.iter().enumerate().filter(|(_, r)| keep(r.does)).collect();
        let whole = visible_rows.len() as f32 * step;
        self.mobile_max_scroll = (whole - area.h).max(0.0);
        if self.mobile_follow
            && let Some(vis_pos) = visible_rows.iter().position(|(idx, _)| *idx == shown.chosen)
        {
            let target = vis_pos as f32 * step;
            if target < self.mobile_scroll {
                self.mobile_scroll = target;
            } else if target + row_h > self.mobile_scroll + area.h {
                self.mobile_scroll = target + row_h - area.h;
            }
            self.mobile_follow = false;
        }
        self.mobile_scroll = self.mobile_scroll.clamp(0.0, self.mobile_max_scroll);

        canvas.push_scroll_clip(area);
        let mut y = area.y - (self.mobile_scroll + self.scroll_over.offset);
        for (idx, row) in visible_rows {
            let r = Rect::new(area.x, y, area.w, row_h);
            let y0 = r.y.max(area.y);
            let y1 = (r.y + r.h).min(area.y + area.h);
            let vis_h = (y1 - y0).max(0.0);
            if vis_h >= 1.0 {
                let focused = show_focus && idx == shown.chosen;
                let danger = matches!(row.does, Does::Ask(Ask::Quit));
                let restart = row.does == Does::ApplyRestart;
                let warn_fill = Rgba::hex(0xd99b26);
                let warn_ink = crate::style::warn_ink(c.background);
                let bg = if danger {
                    if focused { c.danger.alpha(62) } else { c.danger.alpha(30) }
                } else if restart {
                    if focused { warn_fill.alpha(62) } else { warn_fill.alpha(34) }
                } else if focused {
                    c.raised
                } else {
                    c.panel
                };
                canvas.rounded(r, 12.0 * u, bg);
                if focused {
                    if !danger && !restart && theme.style == crate::theme::UiStyle::Deck {
                        crate::style::draw_focus_ring(canvas, r, 12.0 * u, c.accent, theme, u);
                    } else {
                        canvas.outline(
                            r,
                            12.0 * u,
                            2.0 * u,
                            if danger {
                                c.danger
                            } else if restart {
                                warn_fill
                            } else {
                                c.accent
                            },
                        );
                    }
                } else if danger {
                    canvas.outline(r, 12.0 * u, 1.0 * u, c.danger.alpha(120));
                } else if restart {
                    canvas.outline(r, 12.0 * u, 1.5 * u, warn_fill);
                }

                let icon_col = if danger {
                    c.danger
                } else if restart {
                    warn_ink
                } else {
                    row.colour.unwrap_or(c.accent)
                };
                let icon =
                    if row.slide.is_some() { ui::SPEAKER } else { Self::does_icon(row.does) };
                self.text.draw(
                    canvas,
                    (r.x + 14.0 * u, r.y + r.h * 0.5 + 6.0 * u),
                    icon,
                    17.0 * u,
                    Face::Icons,
                    icon_col,
                );

                let tx = r.x + 42.0 * u;
                let has_chevron = matches!(row.does, Does::Open(_));
                let val_w = if row.value.is_empty() {
                    0.0
                } else {
                    (self.text.width(&row.value, 12.5 * u, Face::Bold) + 18.0 * u).min(r.w * 0.42)
                };
                let val_w = if row.slide.is_some() { 52.0 * u } else { val_w };
                let track_w = if row.slide.is_some() { r.w * 0.35 } else { 0.0 };
                let between = if row.slide.is_some() { 12.0 * u } else { 0.0 };
                let right_reserve =
                    between + track_w + val_w + if has_chevron { 24.0 * u } else { 12.0 * u };
                let max_tw = (r.x + r.w - right_reserve - tx - 8.0 * u).max(60.0 * u);

                let lbl_col = if danger {
                    c.danger
                } else if restart {
                    warn_ink
                } else {
                    c.text
                };
                let lfit = self.text.fit(&row.label, 14.5 * u, Face::Bold, max_tw);
                if row.detail.is_empty() {
                    self.text.draw(
                        canvas,
                        (tx, r.y + r.h * 0.5 + 5.0 * u),
                        &lfit,
                        14.5 * u,
                        Face::Bold,
                        lbl_col,
                    );
                } else {
                    self.text.draw(
                        canvas,
                        (tx, r.y + 24.0 * u),
                        &lfit,
                        14.5 * u,
                        Face::Bold,
                        lbl_col,
                    );
                    let dfit = self.text.fit(&row.detail, 11.5 * u, Face::Regular, max_tw);
                    self.text.draw(
                        canvas,
                        (tx, r.y + 43.0 * u),
                        &dfit,
                        11.5 * u,
                        Face::Regular,
                        c.dim,
                    );
                }

                let mut rx = r.x + r.w - 12.0 * u;
                if row.does == Does::OpenSelkies
                    && let Some(logo) = crate::style::selkies_logo()
                {
                    let side = r.h * 0.62;
                    let w = side * logo.shape();
                    draw_pause_logo(
                        canvas,
                        Rect::new(rx - w, r.y + (r.h - side) * 0.5, w, side),
                        &logo,
                    );
                    rx -= w + 8.0 * u;
                }
                if has_chevron {
                    self.text.draw(
                        canvas,
                        (rx - 14.0 * u, r.y + r.h * 0.5 + 5.5 * u),
                        ui::CARET_RIGHT,
                        15.0 * u,
                        Face::Icons,
                        c.dim,
                    );
                    rx -= 20.0 * u;
                }
                if !row.value.is_empty() {
                    let pill = Rect::new(rx - val_w, r.y + 11.0 * u, val_w, r.h - 22.0 * u);
                    canvas.rounded(pill, 8.0 * u, if restart { warn_fill } else { c.background });
                    let vfit = self.text.fit(&row.value, 12.0 * u, Face::Bold, pill.w - 10.0 * u);
                    self.text.draw_centred(
                        canvas,
                        (pill.x + pill.w * 0.5, pill.y + pill.h * 0.5 + 4.0 * u),
                        &vfit,
                        12.0 * u,
                        Face::Bold,
                        if restart { Rgba::hex(0x0b1017) } else { c.accent },
                    );
                }

                if vis_h >= 36.0 * u {
                    self.hits.push((Rect::new(r.x, y0, r.w, vis_h), MenuHit::Item(idx)));
                }
                if let Some(slide) = row.slide {
                    let x = rx - val_w - 12.0 * u - track_w;
                    let track = Rect::new(x, r.y, track_w, r.h);
                    crate::style::draw_slider(canvas, track, slide.at(), focused, theme, u);
                    if vis_h >= 36.0 * u {
                        self.hits.push((Rect::new(x, y0, track_w, vis_h), MenuHit::Slide(idx)));
                    }
                }
            }
            y += step;
        }
        canvas.pop_clip();
    }

    fn draw_mobile_slots(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        u: f32,
        area: Rect,
        shown: &Shown,
        cols: usize,
    ) {
        let c = &theme.colours;
        let gap = 10.0 * u;
        let cell_w = ((area.w - gap * (cols as f32 - 1.0)) / cols as f32).max(110.0 * u);
        let shot_h = (cell_w * 0.58).clamp(68.0 * u, 116.0 * u);
        let cell_h = shot_h + 76.0 * u;
        let step_y = cell_h + gap;
        let total_rows = shown.slots.len().div_ceil(cols);
        let whole_h = total_rows as f32 * step_y;
        self.mobile_max_scroll = (whole_h - area.h).max(0.0);

        if self.mobile_follow && !shown.slots.is_empty() {
            let row = shown.chosen / cols;
            let target = row as f32 * step_y;
            if target < self.mobile_scroll {
                self.mobile_scroll = target;
            } else if target + cell_h > self.mobile_scroll + area.h {
                self.mobile_scroll = target + cell_h - area.h;
            }
            self.mobile_follow = false;
        }
        self.mobile_scroll = self.mobile_scroll.clamp(0.0, self.mobile_max_scroll);

        canvas.push_scroll_clip(area);
        let scroll_vis = self.mobile_scroll + self.scroll_over.offset;
        for (i, slot) in shown.slots.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let cell = Rect::new(
                area.x + col as f32 * (cell_w + gap),
                area.y + row as f32 * step_y - scroll_vis,
                cell_w,
                cell_h,
            );
            if cell.y + cell.h < area.y || cell.y > area.y + area.h {
                continue;
            }
            let chosen = !self.sidebar_focus && i == shown.chosen;
            canvas.rounded(cell, 12.0 * u, if chosen { c.raised } else { c.panel });
            if chosen && theme.style == crate::theme::UiStyle::Deck {
                crate::style::draw_focus_ring(canvas, cell, 12.0 * u, c.accent, theme, u);
            } else {
                canvas.outline(
                    cell,
                    12.0 * u,
                    if chosen { 2.2 * u } else { 1.0 * u },
                    if chosen { c.accent } else { c.high },
                );
            }

            // Screenshot preview box.
            let pad = 7.0 * u;
            let shot = Rect::new(cell.x + pad, cell.y + pad, cell.w - pad * 2.0, shot_h);
            canvas.rounded(shot, 8.0 * u, c.background);
            if let Some(Some(pic)) = self.pictures.get(slot.slot) {
                let shape = pic.shape().max(0.1);
                let (w, h) = if shot.w / shot.h > shape {
                    (shot.h * shape, shot.h)
                } else {
                    (shot.w, shot.w / shape)
                };
                let fitted =
                    Rect::new(shot.x + (shot.w - w) * 0.5, shot.y + (shot.h - h) * 0.5, w, h);
                canvas.image(fitted, pic, 1.0);
            } else {
                self.text.draw_centred(
                    canvas,
                    (shot.x + shot.w * 0.5, shot.y + shot.h * 0.5 + 4.5 * u),
                    crate::i18n::t("common.empty"),
                    12.5 * u,
                    Face::Regular,
                    c.dim,
                );
            }

            // Corner slot pill badge.
            let badge_txt = crate::i18n::tf("game_menu.slot_n", &[("n", &slot.slot.to_string())]);
            let bw = self.text.width(&badge_txt, 10.5 * u, Face::Bold) + 12.0 * u;
            let badge = Rect::new(shot.x + 5.0 * u, shot.y + 5.0 * u, bw, 19.0 * u);
            canvas.rounded(badge, 6.0 * u, Rgba(12, 16, 24, 215));
            self.text.draw_centred(
                canvas,
                (badge.x + badge.w * 0.5, badge.y + badge.h * 0.5 + 3.5 * u),
                &badge_txt,
                10.5 * u,
                Face::Bold,
                c.text,
            );

            // Corner delete button when slot is used (>= 36dp for clean touch targets).
            if slot.used {
                let del_s = 36.0 * u;
                let del_r =
                    Rect::new(shot.x + shot.w - del_s - 4.0 * u, shot.y + 4.0 * u, del_s, del_s);
                let y0 = del_r.y.max(area.y);
                let y1 = (del_r.y + del_r.h).min(area.y + area.h);
                canvas.rounded(del_r, 8.0 * u, c.danger.alpha(190));
                self.text.draw_centred(
                    canvas,
                    (del_r.x + del_r.w * 0.5, del_r.y + del_r.h * 0.5 + 5.0 * u),
                    ui::TRASH,
                    14.0 * u,
                    Face::Icons,
                    Rgba::hex(0xffffff),
                );
                if y1 - y0 >= 36.0 * u {
                    self.hits.push((
                        Rect::new(del_r.x, y0, del_r.w, y1 - y0),
                        MenuHit::SlotDelete(slot.slot),
                    ));
                }
            }

            // Timestamp line.
            let meta_y = shot.y + shot.h + 17.0 * u;
            let wfit = self.text.fit(&slot.when, 11.5 * u, Face::Regular, shot.w);
            self.text.draw(
                canvas,
                (shot.x + 2.0 * u, meta_y),
                &wfit,
                11.5 * u,
                Face::Regular,
                c.dim,
            );

            // Action row: Save + Load buttons (>= 38dp touch target height).
            let btn_h = 38.0 * u;
            let btn_y = cell.y + cell.h - btn_h - pad;
            let bgap = 6.0 * u;
            let half_w = (shot.w - bgap) * 0.5;
            let save_r = Rect::new(shot.x, btn_y, half_w, btn_h);
            let load_r = Rect::new(shot.x + half_w + bgap, btn_y, half_w, btn_h);
            let btns_fit = btn_y >= area.y - 1.0 && btn_y + btn_h <= area.y + area.h + 1.0;

            canvas.rounded(save_r, 8.0 * u, c.accent);
            if btns_fit {
                self.text.draw_centred(
                    canvas,
                    (save_r.x + save_r.w * 0.5, save_r.y + save_r.h * 0.5 + 4.5 * u),
                    crate::i18n::t("game_menu.save"),
                    12.5 * u,
                    Face::Bold,
                    c.on_accent,
                );
            }
            let sy0 = save_r.y.max(area.y);
            let sy1 = (save_r.y + save_r.h).min(area.y + area.h);
            if sy1 - sy0 >= 36.0 * u {
                self.hits.push((
                    Rect::new(save_r.x, sy0, save_r.w, sy1 - sy0),
                    MenuHit::SlotSave(slot.slot),
                ));
            }

            canvas.rounded(
                load_r,
                8.0 * u,
                if slot.used { c.raised } else { c.background.alpha(120) },
            );
            if slot.used {
                canvas.outline(load_r, 8.0 * u, 1.0 * u, c.accent.alpha(150));
            }
            if btns_fit {
                self.text.draw_centred(
                    canvas,
                    (load_r.x + load_r.w * 0.5, load_r.y + load_r.h * 0.5 + 4.5 * u),
                    crate::i18n::t("game_menu.load"),
                    12.5 * u,
                    Face::Bold,
                    if slot.used { c.text } else { c.dim.alpha(110) },
                );
            }
            if slot.used && sy1 - sy0 >= 36.0 * u {
                self.hits.push((
                    Rect::new(load_r.x, sy0, load_r.w, sy1 - sy0),
                    MenuHit::SlotLoad(slot.slot),
                ));
            }
        }
        canvas.pop_clip();
    }

    fn draw_mobile_controls(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        area: Rect,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let has_pad = !self.live_pads.is_empty();
        let active_tab = if has_pad { self.mobile_ctrl_tab } else { MobileCtrlTab::Touch };

        // 50/50 split bar: Touch Controls | Gamepad (grayed out if no physical gamepad detected).
        let seg_h = if fm.portrait { 42.0 * u } else { 38.0 * u };
        let gap = 8.0 * u;
        let half_w = (area.w - gap) * 0.5;
        let left_r = Rect::new(area.x, area.y, half_w, seg_h);
        let right_r = Rect::new(area.x + half_w + gap, area.y, half_w, seg_h);

        let touch_on = active_tab == MobileCtrlTab::Touch;
        canvas.rounded(left_r, 11.0 * u, if touch_on { c.accent } else { c.raised });
        self.text.draw_centred(
            canvas,
            (left_r.x + left_r.w * 0.5, left_r.y + left_r.h * 0.5 + 4.5 * u),
            crate::i18n::t("settings.touch.controls"),
            13.5 * u,
            Face::Bold,
            if touch_on { c.on_accent } else { c.text },
        );
        self.hits.push((left_r, MenuHit::MobileCtrlTab(MobileCtrlTab::Touch)));

        let pad_on = active_tab == MobileCtrlTab::Gamepad;
        let rbg = if !has_pad {
            c.panel.alpha(140)
        } else if pad_on {
            c.accent
        } else {
            c.raised
        };
        let rfg = if !has_pad {
            c.dim.alpha(140)
        } else if pad_on {
            c.on_accent
        } else {
            c.text
        };
        canvas.rounded(right_r, 11.0 * u, rbg);
        let pad_lbl = if has_pad {
            crate::i18n::t("game_menu.mobile.gamepad")
        } else {
            crate::i18n::t("game_menu.mobile.gamepad_none")
        };
        let pfit = self.text.fit(pad_lbl, 13.5 * u, Face::Bold, right_r.w - 14.0 * u);
        self.text.draw_centred(
            canvas,
            (right_r.x + right_r.w * 0.5, right_r.y + right_r.h * 0.5 + 4.5 * u),
            &pfit,
            13.5 * u,
            Face::Bold,
            rfg,
        );
        self.hits.push((right_r, MenuHit::MobileCtrlTab(MobileCtrlTab::Gamepad)));

        let body = Rect::new(
            area.x,
            area.y + seg_h + 10.0 * u,
            area.w,
            (area.h - seg_h - 10.0 * u).max(80.0 * u),
        );
        match active_tab {
            MobileCtrlTab::Touch => self.draw_mobile_controls_touch(canvas, theme, fm, body),
            MobileCtrlTab::Gamepad => self.draw_mobile_controls_gamepad(canvas, theme, fm, body),
        }
    }

    fn draw_mobile_controls_touch(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        area: Rect,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let Some(layout) = self.touch_layout.clone() else { return };
        let orient =
            if fm.portrait { TouchOrientation::Portrait } else { TouchOrientation::Landscape };

        // Split into preview + controls stack (top/bottom in Portrait, left/right in Landscape).
        let (prev_space, ctrl_space) = if fm.portrait {
            let ctrl_h = if layout.pad().is_some() { 263.0 * u } else { 218.0 * u };
            let ph = (area.h - ctrl_h - 10.0 * u).max(110.0 * u);
            (
                Rect::new(area.x, area.y, area.w, ph),
                Rect::new(area.x, area.y + ph + 10.0 * u, area.w, area.h - ph - 10.0 * u),
            )
        } else {
            let cw = (area.w * 0.44).clamp(180.0 * u, 250.0 * u);
            let pw = (area.w - cw - 10.0 * u).max(120.0 * u);
            (
                Rect::new(area.x, area.y, pw, area.h),
                Rect::new(area.x + pw + 10.0 * u, area.y, cw, area.h),
            )
        };

        // Live WYSIWYG touch layout mini preview.
        let phone_aspect = match orient {
            TouchOrientation::Portrait => 9.0 / 17.5,
            TouchOrientation::Landscape => 17.5 / 9.0,
        };
        let (pw, ph) = if prev_space.w / prev_space.h > phone_aspect {
            (prev_space.h * phone_aspect, prev_space.h)
        } else {
            (prev_space.w, prev_space.w / phone_aspect)
        };
        let pw_u = pw.round().max(64.0) as u32;
        let ph_u = ph.round().max(64.0) as u32;
        let prect = Rect::new(
            (prev_space.x + (prev_space.w - pw_u as f32) * 0.5).round(),
            (prev_space.y + (prev_space.h - ph_u as f32) * 0.5).round(),
            pw_u as f32,
            ph_u as f32,
        );
        let frame =
            Rect::new(prect.x - 3.0 * u, prect.y - 3.0 * u, prect.w + 6.0 * u, prect.h + 6.0 * u);
        canvas.rounded(frame, 12.0 * u, Rgba::hex(0x0b0e14));
        canvas.outline(frame, 12.0 * u, 1.2 * u, c.high);
        let ct = console_theme(&layout.system);
        let vp = compute_viewport_for((pw_u, ph_u), [0.0; 4], layout.shape(), &layout);
        let gr = Rect::new(
            prect.x + vp.game_rect[0],
            prect.y + vp.game_rect[1],
            vp.game_rect[2],
            vp.game_rect[3],
        );
        canvas.fill(prect, Rgba::hex(0x07090d));
        canvas.fill(gr, Rgba(22, 30, 44, 255));
        canvas.outline(gr, 2.0, 1.0, Rgba(ct.accent[0], ct.accent[1], ct.accent[2], 140));
        let needed = pw_u as usize * ph_u as usize * 4;
        if self.touch_rgba.len() != needed {
            self.touch_rgba.resize(needed, 0);
        }
        render_rgba(&mut self.touch_rgba, &layout, &vp, None, self.touch_selected.as_deref());
        canvas.blit_rgba((prect.x as i32, prect.y as i32), &self.touch_rgba, (pw_u, ph_u));
        crate::mobile::draw_screen_handles(
            canvas,
            gr,
            vp.unit,
            self.touch_selected.as_deref() == Some("screen"),
        );
        self.touch_preview_rect = prect;
        self.touch_preview_vp = Some(vp);

        // Controls stack: Enabled On/Off + Overlay/Bezel + Size -/+ + Opacity -/+ + 1:1 + Reset.
        let mut cy = ctrl_space.y;
        let bh = if fm.portrait { 38.0 * u } else { 36.0 * u };
        let gap = 6.0 * u;
        let en_w = (ctrl_space.w * 0.34).clamp(76.0 * u, 96.0 * u);
        let mode_w = ((ctrl_space.w - en_w - gap * 2.0) * 0.5).max(52.0 * u);

        // Hard On/Off toggle (useful for Nintendo DS touch play or controller-only setups).
        let en_r = Rect::new(ctrl_space.x, cy, en_w, bh);
        let en_bg = if layout.enabled { Rgba::hex(0x2f8f50) } else { c.danger.alpha(65) };
        canvas.rounded(en_r, 9.0 * u, en_bg);
        let en_lbl = if layout.enabled {
            crate::i18n::t("game_menu.mobile.touch_on")
        } else {
            crate::i18n::t("game_menu.mobile.touch_off")
        };
        let en_fit = self.text.fit(en_lbl, 11.5 * u, Face::Bold, en_r.w - 8.0 * u);
        self.text.draw_centred(
            canvas,
            (en_r.x + en_r.w * 0.5, en_r.y + en_r.h * 0.5 + 4.0 * u),
            &en_fit,
            11.5 * u,
            Face::Bold,
            Rgba::hex(0xffffff),
        );
        self.hits.push((en_r, MenuHit::TouchEnabled));

        let mx0 = en_r.x + en_r.w + gap;
        for (i, (mode, lbl)) in [
            (TouchMode::Overlay, crate::i18n::t("settings.touch.overlay")),
            (TouchMode::Bezel, crate::i18n::t("settings.touch.bezel")),
        ]
        .iter()
        .enumerate()
        {
            let r = Rect::new(mx0 + i as f32 * (mode_w + gap), cy, mode_w, bh);
            let on = layout.enabled && layout.mode == *mode;
            canvas.rounded(r, 9.0 * u, if on { c.accent } else { c.raised });
            let mfit = self.text.fit(lbl, 12.0 * u, Face::Bold, r.w - 8.0 * u);
            self.text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.0 * u),
                &mfit,
                12.0 * u,
                Face::Bold,
                if on { c.on_accent } else { c.text },
            );
            self.hits.push((r, MenuHit::TouchMode(*mode)));
        }
        cy += bh + 7.0 * u;
        if layout.pad().is_some() {
            let r = Rect::new(ctrl_space.x, cy, ctrl_space.w, bh);
            let text = &mut self.text;
            let places =
                crate::mobile::draw_touch_choices(canvas, text, theme, r, &layout, u, true);
            self.hits.extend(places.into_iter().map(|(r, what)| (r, MenuHit::TouchPad(what))));
            cy += bh + 7.0 * u;
        }

        let stepper = |this: &mut Self,
                       canvas: &mut Canvas<'_>,
                       y: f32,
                       lbl: &str,
                       minus_hit: MenuHit,
                       plus_hit: MenuHit| {
            let bs = 38.0 * u;
            let mr = Rect::new(ctrl_space.x, y, bs, bh);
            let pr = Rect::new(ctrl_space.x + ctrl_space.w - bs, y, bs, bh);
            let mid = Rect::new(
                ctrl_space.x + bs + 6.0 * u,
                y,
                (ctrl_space.w - bs * 2.0 - 12.0 * u).max(40.0),
                bh,
            );
            canvas.rounded(mr, 9.0 * u, c.raised);
            canvas.rounded(pr, 9.0 * u, c.raised);
            canvas.rounded(mid, 9.0 * u, c.panel);
            this.text.draw_centred(
                canvas,
                (mr.x + mr.w * 0.5, mr.y + mr.h * 0.5 + 5.0 * u),
                "-",
                16.0 * u,
                Face::Bold,
                c.text,
            );
            this.text.draw_centred(
                canvas,
                (pr.x + pr.w * 0.5, pr.y + pr.h * 0.5 + 5.0 * u),
                "+",
                16.0 * u,
                Face::Bold,
                c.text,
            );
            let lfit = this.text.fit(lbl, 12.0 * u, Face::Bold, (mid.w - 8.0 * u).max(30.0));
            this.text.draw_centred(
                canvas,
                (mid.x + mid.w * 0.5, mid.y + mid.h * 0.5 + 4.5 * u),
                &lfit,
                12.0 * u,
                Face::Bold,
                c.text,
            );
            this.hits.push((mr, minus_hit));
            this.hits.push((pr, plus_hit));
        };

        let size_lbl = match self.touch_selected.as_deref() {
            Some("screen") => {
                let pct = (layout.screen(orient).map_or(1.0, |s| s.scale) * 100.0).round() as i32;
                format!("Screen Size ({pct}%)")
            }
            Some("bezel") => "Bezel (Drag Edge)".to_owned(),
            Some(id) => format!("Size: {id}"),
            None => "Button Size".to_owned(),
        };
        stepper(self, canvas, cy, &size_lbl, MenuHit::TouchScale(-1), MenuHit::TouchScale(1));
        cy += bh + 7.0 * u;

        if layout.mode == TouchMode::Overlay {
            let pct = ((layout.opacity * 100.0).round() as i32).to_string();
            let op_lbl = crate::i18n::tf("settings.touch.opacity", &[("pct", &pct)]);
            stepper(self, canvas, cy, &op_lbl, MenuHit::TouchOpacity(-1), MenuHit::TouchOpacity(1));
            cy += bh + 7.0 * u;
        }

        // Fullscreen 1:1 editor + Reset row
        let rst_w = 80.0 * u;
        let fs_r = Rect::new(ctrl_space.x, cy, (ctrl_space.w - rst_w - 6.0 * u).max(90.0 * u), bh);
        canvas.rounded(fs_r, 10.0 * u, c.accent);
        let ffit = self.text.fit(
            crate::i18n::t("settings.touch.edit_1_1_over_game"),
            12.5 * u,
            Face::Bold,
            fs_r.w - 10.0 * u,
        );
        self.text.draw_centred(
            canvas,
            (fs_r.x + fs_r.w * 0.5, fs_r.y + fs_r.h * 0.5 + 4.5 * u),
            &ffit,
            12.5 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((fs_r, MenuHit::TouchFullscreen(true)));

        let rst = Rect::new(fs_r.x + fs_r.w + 6.0 * u, cy, rst_w, bh);
        canvas.rounded(rst, 10.0 * u, c.danger.alpha(34));
        canvas.outline(rst, 10.0 * u, 1.0 * u, c.danger.alpha(120));
        self.text.draw_centred(
            canvas,
            (rst.x + rst.w * 0.5, rst.y + rst.h * 0.5 + 4.5 * u),
            crate::i18n::t("common.reset"),
            12.5 * u,
            Face::Bold,
            c.danger,
        );
        self.hits.push((rst, MenuHit::TouchReset));
        cy += bh + 10.0 * u;

        let tip =
            "Drag screen, bezel edge, or buttons directly above. Changes apply live on Resume.";
        for line in self.text.wrap(tip, 11.5 * u, Face::Regular, ctrl_space.w, 2) {
            if cy + 14.0 * u <= ctrl_space.y + ctrl_space.h {
                self.text.draw(
                    canvas,
                    (ctrl_space.x + 2.0 * u, cy + 8.0 * u),
                    &line,
                    11.5 * u,
                    Face::Regular,
                    c.dim,
                );
                cy += 15.0 * u;
            }
        }
    }

    /// 1:1 fullscreen touch control editor drawn right over the live paused game frame.
    fn draw_mobile_touch_fullscreen(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let safe = fm.safe;
        let Some(layout) = self.touch_layout.clone() else { return };
        let size = (fm.size.0.round().max(1.0) as u32, fm.size.1.round().max(1.0) as u32);
        let vp = compute_viewport_for(size, self.display.insets, layout.shape(), &layout);

        crate::mobile::draw_touch_controls(
            canvas,
            &mut self.touch_rgba,
            &layout,
            &vp,
            self.touch_selected.as_deref(),
        );

        // Highlight game screen bounds & corner resize handles so the player sees it can be moved and resized.
        let gr = Rect::new(vp.game_rect[0], vp.game_rect[1], vp.game_rect[2], vp.game_rect[3]);
        let screen_sel = self.touch_selected.as_deref() == Some("screen");
        canvas.outline(
            gr,
            4.0 * u,
            if screen_sel { 2.5 * u } else { 1.5 * u },
            if screen_sel { Rgba::hex(0xffffff) } else { c.accent.alpha(180) },
        );
        crate::mobile::draw_screen_handles(canvas, gr, u, screen_sel);

        self.touch_preview_rect = Rect::new(0.0, 0.0, fm.size.0, fm.size.1);
        self.touch_preview_vp = Some(vp);

        // Compact floating toolbar at top safe edge: Mode | Size -/+ | Reset | Done.
        let bar_h = 44.0 * u;
        let bar_w = (safe.w - 16.0 * u).min(460.0 * u);
        let bar = Rect::new(safe.x + (safe.w - bar_w) * 0.5, safe.y + 6.0 * u, bar_w, bar_h);
        canvas.rounded(bar, 14.0 * u, Rgba(15, 19, 27, 232));
        canvas.outline(bar, 14.0 * u, 1.2 * u, c.high);

        let pad = 6.0 * u;
        let bh = bar.h - pad * 2.0;
        let by = bar.y + pad;
        let mut bx = bar.x + pad;

        let mode_lbl = if layout.mode == TouchMode::Overlay {
            crate::i18n::t("settings.touch.overlay")
        } else {
            crate::i18n::t("settings.touch.bezel")
        };
        let next_mode =
            if layout.mode == TouchMode::Overlay { TouchMode::Bezel } else { TouchMode::Overlay };
        let mode_w = 72.0 * u;
        let mode_r = Rect::new(bx, by, mode_w, bh);
        canvas.rounded(mode_r, 9.0 * u, c.raised);
        self.text.draw_centred(
            canvas,
            (mode_r.x + mode_r.w * 0.5, mode_r.y + mode_r.h * 0.5 + 4.5 * u),
            mode_lbl,
            12.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((mode_r, MenuHit::TouchMode(next_mode)));
        bx += mode_w + 5.0 * u;

        let sq = 32.0 * u;
        let sm = Rect::new(bx, by, sq, bh);
        canvas.rounded(sm, 8.0 * u, c.raised);
        self.text.draw_centred(
            canvas,
            (sm.x + sm.w * 0.5, sm.y + sm.h * 0.5 + 5.0 * u),
            "-",
            16.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((sm, MenuHit::TouchScale(-1)));
        bx += sq + 4.0 * u;

        let sp = Rect::new(bx, by, sq, bh);
        canvas.rounded(sp, 8.0 * u, c.raised);
        self.text.draw_centred(
            canvas,
            (sp.x + sp.w * 0.5, sp.y + sp.h * 0.5 + 5.0 * u),
            "+",
            16.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((sp, MenuHit::TouchScale(1)));
        bx += sq + 6.0 * u;

        let done_w = 66.0 * u;
        let rst_w = 60.0 * u;
        let done_r = Rect::new(bar.x + bar.w - pad - done_w, by, done_w, bh);
        let rst_r = Rect::new(done_r.x - 5.0 * u - rst_w, by, rst_w, bh);

        let sel_space = (rst_r.x - bx - 6.0 * u).max(0.0);
        if sel_space >= 44.0 * u {
            let lbl = match self.touch_selected.as_deref() {
                Some("screen") => "Screen",
                Some("bezel") => "Bezel",
                Some(id) => id,
                None => "Drag any item",
            };
            let lfit = self.text.fit(lbl, 11.5 * u, Face::Regular, sel_space);
            self.text.draw_centred(
                canvas,
                (bx + sel_space * 0.5, by + bh * 0.5 + 4.0 * u),
                &lfit,
                11.5 * u,
                Face::Regular,
                c.dim,
            );
        }

        canvas.rounded(rst_r, 9.0 * u, c.danger.alpha(42));
        self.text.draw_centred(
            canvas,
            (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.5 + 4.5 * u),
            crate::i18n::t("common.reset"),
            11.5 * u,
            Face::Bold,
            c.danger,
        );
        self.hits.push((rst_r, MenuHit::TouchReset));

        canvas.rounded(done_r, 9.0 * u, c.accent);
        self.text.draw_centred(
            canvas,
            (done_r.x + done_r.w * 0.5, done_r.y + done_r.h * 0.5 + 4.5 * u),
            crate::i18n::t("common.done"),
            12.5 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((done_r, MenuHit::TouchFullscreen(false)));
    }

    fn draw_mobile_controls_gamepad(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        area: Rect,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let Some(ed) = self.ctrl_editor.as_ref() else { return };
        let spec = ed.spec();
        let live_pad = self.live_pads.first();
        let cap_idx = match ed.capture {
            Some(Capture::Single(i) | Capture::Wizard(i)) => Some(i),
            _ => None,
        };
        let active_idx = cap_idx.unwrap_or(ed.focused);

        let (left_col, list_area) = if fm.portrait {
            let top_h = 186.0 * u;
            (
                Rect::new(area.x, area.y, area.w, top_h),
                Rect::new(
                    area.x,
                    area.y + top_h + 10.0 * u,
                    area.w,
                    (area.h - top_h - 10.0 * u).max(60.0 * u),
                ),
            )
        } else {
            let lw = (area.w * 0.44).clamp(170.0 * u, 250.0 * u);
            let rw = (area.w - lw - 10.0 * u).max(150.0 * u);
            (
                Rect::new(area.x, area.y, lw, area.h),
                Rect::new(area.x + lw + 10.0 * u, area.y, rw, area.h),
            )
        };

        // Action row (Wizard + Reset or active Capture banner) at bottom of `left_col`.
        let act_h = 36.0 * u;
        let act_y = left_col.y + left_col.h - act_h;
        if let Some(ci) = cap_idx {
            let banner = Rect::new(left_col.x, act_y, left_col.w, act_h);
            canvas.rounded(banner, 10.0 * u, c.accent.alpha(36));
            canvas.outline(banner, 10.0 * u, 1.5 * u, c.accent);
            let cancel_w = 72.0 * u;
            let cancel_r = Rect::new(
                banner.x + banner.w - cancel_w - 4.0 * u,
                banner.y + 4.0 * u,
                cancel_w,
                act_h - 8.0 * u,
            );
            let label = spec.hotspots.get(ci).map_or("control", |h| h.label);
            let press_msg = format!("Press {label}...");
            let pfit = self.text.fit(
                &press_msg,
                12.0 * u,
                Face::Bold,
                (cancel_r.x - banner.x - 14.0 * u).max(40.0),
            );
            self.text.draw(
                canvas,
                (banner.x + 10.0 * u, banner.y + banner.h * 0.5 + 4.5 * u),
                &pfit,
                12.0 * u,
                Face::Bold,
                c.text,
            );
            canvas.rounded(cancel_r, 8.0 * u, c.raised);
            self.text.draw_centred(
                canvas,
                (cancel_r.x + cancel_r.w * 0.5, cancel_r.y + cancel_r.h * 0.5 + 4.0 * u),
                "Cancel",
                11.5 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((cancel_r, MenuHit::MobileGamepadCancelCapture));
        } else {
            let rst_w = 76.0 * u;
            let wiz_r =
                Rect::new(left_col.x, act_y, (left_col.w - rst_w - 6.0 * u).max(80.0 * u), act_h);
            canvas.rounded(wiz_r, 10.0 * u, c.accent);
            self.text.draw_centred(
                canvas,
                (wiz_r.x + wiz_r.w * 0.5, wiz_r.y + wiz_r.h * 0.5 + 4.5 * u),
                "Map All (Wizard)",
                12.5 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((wiz_r, MenuHit::MobileGamepadWizard));

            let rst_r = Rect::new(wiz_r.x + wiz_r.w + 6.0 * u, act_y, rst_w, act_h);
            canvas.rounded(rst_r, 10.0 * u, c.raised);
            self.text.draw_centred(
                canvas,
                (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.5 + 4.5 * u),
                "Reset",
                12.5 * u,
                Face::Bold,
                c.danger,
            );
            self.hits.push((rst_r, MenuHit::MobileGamepadResetAll));
        }

        // Controller illustration PNG preview card with live hotspots.
        let pcard = Rect::new(
            left_col.x,
            left_col.y,
            left_col.w,
            (act_y - left_col.y - 8.0 * u).max(60.0 * u),
        );
        canvas.rounded(pcard, 12.0 * u, c.panel);
        canvas.outline(pcard, 12.0 * u, 1.0 * u, c.high);
        let pad_art = 8.0 * u;
        let max_aw = (pcard.w - pad_art * 2.0).max(50.0);
        let max_ah = (pcard.h - pad_art * 2.0).max(40.0);
        let art_aspect = 400.0 / 260.0;
        let (aw, ah) = if max_aw / max_ah > art_aspect {
            (max_ah * art_aspect, max_ah)
        } else {
            (max_aw, max_aw / art_aspect)
        };
        let art_r =
            Rect::new(pcard.x + (pcard.w - aw) * 0.5, pcard.y + (pcard.h - ah) * 0.5, aw, ah);
        if let Some(img) = self.ctrl_art.get(spec) {
            canvas.image(art_r, img, 1.0);
        }
        for (idx, hs) in spec.hotspots.iter().enumerate() {
            let hx = art_r.x + hs.x * art_r.w;
            let hy = art_r.y + hs.y * art_r.h;
            let hr = (hs.r * art_r.w).max(8.0 * u);
            let focused = idx == active_idx && !self.sidebar_focus;
            let pressed = live_pad.is_some_and(|p| ed.is_hotspot_pressed(idx, p));
            if cap_idx == Some(idx) {
                canvas.circle((hx, hy), hr * 1.35, c.accent.alpha(160));
                canvas.ring((hx, hy), hr * 1.35, 2.0 * u, Rgba::hex(0xffffff));
            } else if pressed {
                canvas.circle((hx, hy), hr * 1.18, Rgba::hex(0x34c759).alpha(190));
            } else if focused {
                canvas.circle((hx, hy), hr * 1.15, c.accent.alpha(130));
            }
            self.hits.push((
                Rect::new(hx - hr, hy - hr, hr * 2.0, hr * 2.0),
                MenuHit::MobileGamepadBind(idx),
            ));
        }

        // Scrollable single-column binding list with rubber-band overscroll.
        let row_h = if fm.portrait { 50.0 * u } else { 44.0 * u };
        let row_gap = 6.0 * u;
        let whole_h = spec.hotspots.len() as f32 * (row_h + row_gap);
        self.mobile_max_scroll = (whole_h - list_area.h).max(0.0);
        if self.mobile_follow {
            let target_y = active_idx as f32 * (row_h + row_gap);
            if target_y < self.mobile_scroll {
                self.mobile_scroll = target_y;
            } else if target_y + row_h > self.mobile_scroll + list_area.h {
                self.mobile_scroll = target_y + row_h - list_area.h;
            }
            self.mobile_follow = false;
        }
        self.mobile_scroll = self.mobile_scroll.clamp(0.0, self.mobile_max_scroll);

        canvas.clip(list_area);
        let mut ry = list_area.y - (self.mobile_scroll + self.scroll_over.offset);
        for (idx, hs) in spec.hotspots.iter().enumerate() {
            let r = Rect::new(list_area.x, ry, list_area.w, row_h);
            if r.y + r.h >= list_area.y && r.y <= list_area.y + list_area.h {
                let focused = idx == active_idx && !self.sidebar_focus;
                let pressed = live_pad.is_some_and(|p| ed.is_hotspot_pressed(idx, p));
                canvas.rounded(r, 10.0 * u, if focused { c.raised } else { c.panel });
                if focused {
                    canvas.outline(r, 10.0 * u, 2.0 * u, c.accent);
                }
                if pressed {
                    canvas.circle((r.x + 12.0 * u, r.y + r.h * 0.5), 4.0 * u, Rgba::hex(0x34c759));
                }
                let tx = r.x + if pressed { 24.0 * u } else { 12.0 * u };
                let (pad_lbl, _) = ed.binding_labels(idx);
                let val_txt = if pad_lbl.is_empty() { "Unbound".to_owned() } else { pad_lbl };
                let vw =
                    (self.text.width(&val_txt, 12.0 * u, Face::Bold) + 14.0 * u).min(r.w * 0.48);
                let lfit =
                    self.text.fit(hs.label, 13.5 * u, Face::Bold, (r.w - vw - 28.0 * u).max(50.0));
                self.text.draw(
                    canvas,
                    (tx, r.y + r.h * 0.5 + 4.5 * u),
                    &lfit,
                    13.5 * u,
                    Face::Bold,
                    c.text,
                );

                let vr = Rect::new(r.x + r.w - vw - 8.0 * u, r.y + 8.0 * u, vw, r.h - 16.0 * u);
                canvas.rounded(vr, 7.0 * u, c.background);
                let vfit = self.text.fit(&val_txt, 11.5 * u, Face::Bold, vr.w - 8.0 * u);
                self.text.draw_centred(
                    canvas,
                    (vr.x + vr.w * 0.5, vr.y + vr.h * 0.5 + 4.0 * u),
                    &vfit,
                    11.5 * u,
                    Face::Bold,
                    c.accent,
                );
                let y0 = r.y.max(list_area.y);
                let y1 = (r.y + r.h).min(list_area.y + list_area.h);
                if y1 > y0 {
                    self.hits
                        .push((Rect::new(r.x, y0, r.w, y1 - y0), MenuHit::MobileGamepadBind(idx)));
                }
            }
            ry += row_h + row_gap;
        }
        canvas.unclip();
    }

    fn draw_mobile_confirm(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        ask: Ask,
        yes: bool,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let safe = fm.safe;
        let full = Rect::new(0.0, 0.0, fm.size.0, fm.size.1);
        canvas.fill(full, c.shade.alpha(200));
        self.hits.push((full, MenuHit::ModalBackdrop));

        let w = (safe.w - 32.0 * u).min(360.0 * u);
        let lines = self.text.wrap(&ask.question(), 16.0 * u, Face::Bold, w - 32.0 * u, 3);
        let h = (126.0 + 22.0 * (lines.len().max(1) - 1) as f32) * u;
        let card = Rect::new(safe.x + (safe.w - w) * 0.5, safe.y + (safe.h - h) * 0.5, w, h);
        canvas.rounded(card, 18.0 * u, c.panel);
        canvas.outline(card, 18.0 * u, 1.5 * u, c.high);

        let mut ty = card.y + 38.0 * u;
        for line in lines {
            self.text.draw_centred(
                canvas,
                (card.x + card.w * 0.5, ty),
                &line,
                16.0 * u,
                Face::Bold,
                c.text,
            );
            ty += 22.0 * u;
        }

        let (left_lbl, right_lbl) = ask.buttons();
        let destructive = matches!(
            ask,
            Ask::Quit
                | Ask::DeleteSlot(_)
                | Ask::SoftReset
                | Ask::HardReset
                | Ask::RestoreAllSettings
                | Ask::RestoreControls
        );
        let pad = 16.0 * u;
        let gap = 10.0 * u;
        let bw = (card.w - pad * 2.0 - gap) * 0.5;
        let bh = 46.0 * u;
        let by = card.y + card.h - pad - bh;

        for (idx, lbl) in [left_lbl, right_lbl].into_iter().enumerate() {
            let r = Rect::new(card.x + pad + idx as f32 * (bw + gap), by, bw, bh);
            let chosen = (idx == 1) == yes;
            let (bg, fg) = if idx == 1 && destructive {
                (
                    if chosen { c.danger } else { c.danger.alpha(42) },
                    if chosen { Rgba::hex(0xffffff) } else { c.danger },
                )
            } else if chosen {
                (c.accent, c.on_accent)
            } else {
                (c.raised, c.text)
            };
            canvas.rounded(r, 12.0 * u, bg);
            if chosen {
                canvas.outline(r, 12.0 * u, 2.0 * u, Rgba::hex(0xffffff));
            }
            let fit = self.text.fit(lbl, 14.0 * u, Face::Bold, r.w - 14.0 * u);
            self.text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 5.0 * u),
                &fit,
                14.0 * u,
                Face::Bold,
                fg,
            );
            self.hits.push((r, MenuHit::Item(idx)));
        }
    }
}

/// FORGE-01's palette for the pause HUD, taken from the active theme so emulator themes still
/// apply; cyan is the shell's second accent.
#[derive(Clone, Copy)]
struct F01 {
    bg: Rgba,
    surface: Rgba,
    surface2: Rgba,
    border: Rgba,
    border_hi: Rgba,
    ink: Rgba,
    dim: Rgba,
    accent: Rgba,
    accent_soft: Rgba,
    on_accent: Rgba,
    cyan: Rgba,
    cyan_soft: Rgba,
    danger: Rgba,
    danger_soft: Rgba,
    light: bool,
}

impl F01 {
    fn of(theme: &Theme) -> Self {
        let c = &theme.colours;
        let light = crate::style::is_light(c.background);
        let cyan = if light { Rgba::hex(0x02779e) } else { Rgba::hex(0x22d3ee) };
        Self {
            bg: c.background,
            surface: c.panel,
            surface2: c.raised,
            border: c.raised.lerp(c.high, 0.55),
            border_hi: c.high,
            ink: c.text,
            dim: c.dim,
            accent: c.accent,
            accent_soft: c.accent.alpha(36),
            on_accent: c.on_accent,
            cyan,
            cyan_soft: cyan.alpha(34),
            danger: c.danger,
            danger_soft: c.danger.alpha(40),
            light,
        }
    }
}

/// What FORGE-01's HUD needs from the running game, gathered once per draw so that the layout
/// itself does not need a core.
#[derive(Clone, Debug, Default)]
struct ForgeCtx {
    /// The rail's entries.
    rail: Vec<RailItem>,
    /// The settings categories that this core has (Core Settings' tabs).
    cats: Vec<SettingCategory>,
    /// For each row of the page: `Some(on)` when it is an on/off setting.
    toggles: Vec<Option<bool>>,
    volume: Option<Slide>,
    /// The line under the game's name: the emulator and the release's region.
    sub: String,
    /// How many save state slots hold a state.
    used_slots: usize,
}

/// Where FORGE-01's HUD puts things for one frame.
#[derive(Clone, Copy, Debug)]
struct ForgeLayout {
    u: f32,
    mobile: bool,
    /// Portrait mobile: the rail is over the detail pane instead of beside it.
    stacked: bool,
    rail_cols: usize,
    slot_cols: usize,
    rail: Rect,
    detail: Rect,
    footer: Option<Rect>,
    safe: Rect,
}

/// A button's label in FORGE-01's detail rows, and whether it is destructive.
fn forge_action(does: Does) -> Option<(&'static str, bool)> {
    Some(match does {
        Does::Resume => (crate::i18n::t("game_menu.resume"), false),
        Does::ApplyRestart => (crate::i18n::t("game_menu.restart_now"), false),
        Does::Open(_) => (crate::i18n::t("common.open"), false),
        Does::Disc(_) => (crate::i18n::t("game_menu.forge.put_in"), false),
        Does::Screenshot => (crate::i18n::t("game_menu.forge.capture"), false),
        Does::CreateSaveBackup => (crate::i18n::t("game_menu.create_backup"), false),
        Does::RestoreSaveBackup(_) => (crate::i18n::t("common.restore"), false),
        Does::ExportSave => (crate::i18n::t("common.export"), false),
        Does::ImportSave(_) => (crate::i18n::t("common.import"), false),
        Does::ReportStage(_) => (crate::i18n::t("common.select"), false),
        Does::ReportBug => (crate::i18n::t("game_menu.forge.file_bug"), false),
        Does::OpenHelp | Does::OpenSelkies => (crate::i18n::t("common.open"), false),
        Does::Ask(Ask::SoftReset) => (crate::i18n::t("game_menu.soft_reset"), false),
        Does::Ask(Ask::HardReset) => (crate::i18n::t("game_menu.power_cycle"), true),
        Does::Ask(Ask::Quit) => (crate::i18n::t("common.quit"), true),
        Does::Ask(_) => (crate::i18n::t("common.reset"), true),
        Does::Setting(_) | Does::StreamSetting(_) | Does::CycleProfile(_) | Does::Nothing => {
            return None;
        }
    })
}

/// The colour of a compatibility stage on FORGE-01's LED.
fn stage_colour(theme: &Theme, stage: CompatStage) -> Rgba {
    let s = &theme.colours.stages;
    match stage {
        CompatStage::Untested => theme.colours.dim,
        CompatStage::Nothing => s[0],
        CompatStage::Picture => s[1],
        CompatStage::Responds => s[2],
        CompatStage::InGame => s[3],
        CompatStage::Playable => s[4],
    }
}

impl InGame {
    /// FORGE-01's rail: Resume, the pages (settings as one entry), Screenshot, Profile / Reset,
    /// and Quit pinned last.
    fn forge_rail(&self, game: &dyn Control) -> Vec<RailItem> {
        let settings = forge_app::control::settings_of(game);
        let cats = self.active_categories(game);
        let mut rail = vec![
            RailItem::Resume,
            RailItem::Page(Page::SaveStates),
            RailItem::Page(Page::GameSaves),
        ];
        if self.has_discs(game) {
            rail.push(RailItem::Page(Page::Discs));
        }
        rail.push(RailItem::Page(Page::Controls));
        let first = cats
            .iter()
            .copied()
            .find(|&c| Page::Settings(c) == self.page)
            .or(cats.first().copied());
        if let Some(cat) = first {
            rail.push(RailItem::Page(Page::Settings(cat)));
        }
        rail.extend([
            RailItem::Screenshot,
            RailItem::Page(Page::Report),
            RailItem::Page(Page::Main),
            RailItem::Quit,
        ]);
        if self.is_guest() {
            // Its first page has the host's profile and resets only.
            rail.retain(|item| match *item {
                RailItem::Page(page) => page != Page::Main && self.has_page(page),
                _ => true,
            });
        }
        if self.ctx.streamed || settings.iter().any(|s| s.id == VOLUME) {
            // In columns it has a whole row, as Quit does.
            let at = if self.forge_rail_cols() == 1 { 1 } else { rail.len() - 1 };
            rail.insert(at, RailItem::Volume);
        }
        rail
    }

    fn forge_ctx(&self, game: &dyn Control, shown: &Shown) -> ForgeCtx {
        let settings = forge_app::control::settings_of(game);
        let emu = game.session().emulator().name;
        let stream_defs = core_settings::stream_settings_for_emulator(emu);
        let stream_resolved = if self.ctx.streamed {
            let store = self.load_store(game);
            let profile = store.resolve_for_game(&self.game_id_key(game));
            Some(core_settings::resolve_stream_settings(emu, &profile))
        } else {
            None
        };
        let toggles = (shown.rows.iter())
            .map(|r| match r.does {
                Does::Setting(i) => settings
                    .iter()
                    .find(|s| s.index == i)
                    .and_then(|s| matches!(s.values, Values::Toggle).then_some(s.value != 0)),
                Does::StreamSetting(i) => stream_defs.get(i).and_then(|item| {
                    if !matches!(item.values, core_settings::SettingValues::Toggle) {
                        return None;
                    }
                    let v = stream_resolved
                        .as_ref()
                        .and_then(|m| m.get(&item.name))
                        .and_then(|raw| item.values.parse(raw))
                        .unwrap_or(item.default);
                    Some(v != 0)
                }),
                _ => None,
            })
            .collect();
        let region = (self.ctx.release.as_deref())
            .and_then(|r| r.split('-').next())
            .filter(|r| !r.is_empty())
            .map(str::to_uppercase);
        let about = shown.about.to_uppercase();
        let sub = match region {
            Some(region) if !shown.stopped => format!("{about} \u{b7} {region}"),
            _ => about,
        };
        ForgeCtx {
            rail: self.forge_rail(game),
            cats: self.active_categories(game),
            toggles,
            volume: self.volume_row(game).and_then(|row| row.slide),
            sub,
            used_slots: game.session().slots().iter().filter(|s| s.saved.is_some()).count(),
        }
    }

    /// Portrait mobile: the rail sits over the detail pane.
    fn forge_stacked(&self) -> bool {
        self.last_fm.is_some_and(|fm| fm.mobile && fm.portrait)
    }

    fn forge_rail_cols(&self) -> usize {
        match self.last_fm {
            Some(fm) if fm.mobile && fm.portrait => 4,
            Some(fm) if fm.mobile => 2,
            _ => 1,
        }
    }

    fn forge_slot_cols(&self) -> usize {
        match self.last_fm {
            Some(fm) if fm.mobile && fm.portrait => 2,
            Some(fm) if fm.mobile => 3,
            _ => SLOTS.div_ceil(2),
        }
    }

    /// Short (grid) or full (list) label of a rail entry.
    fn rail_label(item: RailItem, short: bool) -> &'static str {
        match (item, short) {
            (RailItem::Volume, _) => crate::i18n::t("game_menu.volume"),
            (RailItem::Resume, true) => crate::i18n::t("game_menu.resume"),
            (RailItem::Resume, false) => crate::i18n::t("game_menu.forge.resume_game"),
            (RailItem::Page(Page::SaveStates), _) => crate::i18n::t("game_menu.save_states"),
            (RailItem::Page(Page::GameSaves), _) => crate::i18n::t("game_menu.game_saves"),
            (RailItem::Page(Page::Discs), true) => crate::i18n::t("game_menu.discs"),
            (RailItem::Page(Page::Discs), false) => crate::i18n::t("game_menu.change_disc"),
            (RailItem::Page(Page::Controls), _) => crate::i18n::t("game_menu.controls"),
            (RailItem::Page(Page::Settings(_)), true) => crate::i18n::t("game_menu.settings"),
            (RailItem::Page(Page::Settings(_)), false) => {
                crate::i18n::t("game_menu.forge.core_settings")
            }
            (RailItem::Screenshot, _) => crate::i18n::t("game_menu.screenshot"),
            (RailItem::Page(Page::Report), true) => crate::i18n::t("game_menu.report"),
            (RailItem::Page(Page::Report), false) => crate::i18n::t("game_menu.report_compat_bug"),
            (RailItem::Page(Page::Main), true) => crate::i18n::t("common.reset"),
            (RailItem::Page(Page::Main), false) => crate::i18n::t("game_menu.forge.profile_reset"),
            (RailItem::Quit, _) => crate::i18n::t("game_menu.quit_to_library"),
        }
    }

    /// Gives the rail the focus, on the entry of the page that is open.
    fn focus_rail(&mut self, game: &dyn Control) {
        let rail = self.forge_rail(game);
        self.sidebar_focus = true;
        if let Some(i) = rail_index_of(&rail, self.page) {
            self.rail = i;
        }
    }

    /// Does what a rail entry does: Resume, open a page (and go into it), Screenshot, or Quit.
    fn activate_rail(&mut self, index: usize, game: &mut dyn Control) -> MenuFlow {
        let rail = self.forge_rail(game);
        let Some(&item) = rail.get(index) else { return MenuFlow::Stay };
        self.rail = index;
        self.sidebar_focus = true;
        match item {
            RailItem::Resume => MenuFlow::Resume,
            RailItem::Volume => MenuFlow::Stay,
            RailItem::Page(page) => {
                if !same_rail_page(page, self.page) {
                    self.open_page(page, game);
                }
                self.sidebar_focus = false;
                MenuFlow::Stay
            }
            RailItem::Screenshot => {
                self.take_screenshot(game);
                MenuFlow::Stay
            }
            RailItem::Quit => {
                self.asking = Some((Ask::Quit, false));
                MenuFlow::Stay
            }
        }
    }

    /// Moves the rail's cursor, opening the page under it so the detail pane follows.
    fn move_rail(&mut self, to: usize, rail: &[RailItem], game: &dyn Control) {
        self.rail = to.min(rail.len().saturating_sub(1));
        if let Some(&RailItem::Page(page)) = rail.get(self.rail)
            && !same_rail_page(page, self.page)
        {
            self.open_page(page, game);
        }
    }

    /// FORGE-01's own gamepad handling: the rail, shoulder buttons, and the edges of the detail
    /// pane. `None` leaves the press to the shared handling of the page's content.
    fn press_forge01(&mut self, button: Button, game: &mut dyn Control) -> Option<MenuFlow> {
        let rail = self.forge_rail(game);
        let n = rail.len();
        let cols = self.forge_rail_cols();
        let stacked = self.forge_stacked();
        let mobile = self.is_mobile();
        let desktop_controls = !self.sidebar_focus && self.page == Page::Controls && !mobile;
        if matches!(button, Button::L1 | Button::R1) && !desktop_controls {
            let pages: Vec<Page> = (rail.iter())
                .filter_map(|r| if let RailItem::Page(p) = r { Some(*p) } else { None })
                .collect();
            let cur = pages.iter().position(|&p| same_rail_page(p, self.page)).unwrap_or(0);
            let len = pages.len().max(1);
            let next = if button == Button::L1 { (cur + len - 1) % len } else { (cur + 1) % len };
            if let Some(&page) = pages.get(next) {
                self.open_page(page, game);
                self.rail = rail_index_of(&rail, page).unwrap_or(self.rail);
            }
            return Some(MenuFlow::Stay);
        }
        if matches!(button, Button::L2 | Button::R2)
            && let Page::Settings(cat) = self.page
        {
            let cats = self.active_categories(game);
            if !cats.is_empty() {
                let cur = cats.iter().position(|&c| c == cat).unwrap_or(0);
                let len = cats.len();
                let next =
                    if button == Button::L2 { (cur + len - 1) % len } else { (cur + 1) % len };
                self.open_page(Page::Settings(cats[next]), game);
            }
            return Some(MenuFlow::Stay);
        }
        if self.sidebar_focus {
            let i = self.rail.min(n.saturating_sub(1));
            let last = n.saturating_sub(1);
            // The entries flow in `cols` columns, and the last ones take a whole row each.
            let flow = n.saturating_sub(whole_rows(&rail));
            let col = i % cols;
            match button {
                Button::Left | Button::Right if rail.get(i) == Some(&RailItem::Volume) => {
                    let settings = game.session().settings();
                    if let Some(volume) = settings.iter().find(|s| s.id == VOLUME) {
                        self.step(game, volume.index, button == Button::Right, false);
                    }
                }
                Button::Up if cols == 1 => self.move_rail((i + n - 1) % n, &rail, game),
                Button::Down if cols == 1 => self.move_rail((i + 1) % n, &rail, game),
                Button::Up if i > flow => self.move_rail(i - 1, &rail, game),
                Button::Up if i == flow => {
                    self.move_rail((flow.saturating_sub(1) / cols) * cols, &rail, game);
                }
                Button::Up if i >= cols => self.move_rail(i - cols, &rail, game),
                Button::Down if i == last => {
                    if stacked {
                        self.sidebar_focus = false;
                    }
                }
                Button::Down if i >= flow => self.move_rail(i + 1, &rail, game),
                Button::Down => self.move_rail((i + cols).min(flow), &rail, game),
                Button::Left if cols > 1 && i < flow && col > 0 => {
                    self.move_rail(i - 1, &rail, game);
                }
                Button::Right if cols > 1 && i < flow && col < cols - 1 && i + 1 < flow => {
                    self.move_rail(i + 1, &rail, game);
                }
                Button::Right if !stacked => self.sidebar_focus = false,
                Button::South => return Some(self.activate_rail(i, game)),
                Button::East => return Some(MenuFlow::Resume),
                Button::West => self.asking = Some((Ask::Quit, false)),
                _ => {}
            }
            return Some(MenuFlow::Stay);
        }
        if button == Button::East {
            self.focus_rail(game);
            return Some(MenuFlow::Stay);
        }
        if self.page == Page::Controls {
            return None;
        }
        let grid = self.page.has_slots();
        let slot_cols = self.forge_slot_cols();
        if stacked && button == Button::Up {
            let top = if grid { self.chosen < slot_cols } else { self.chosen == 0 };
            if top {
                self.focus_rail(game);
                return Some(MenuFlow::Stay);
            }
        }
        if !stacked && button == Button::Left {
            let edge = if grid {
                self.chosen.is_multiple_of(slot_cols)
            } else {
                !matches!(
                    self.rows(self.page, game).get(self.chosen).map(|r| r.does),
                    Some(Does::Setting(_) | Does::StreamSetting(_) | Does::CycleProfile(_))
                )
            };
            if edge {
                self.focus_rail(game);
                return Some(MenuFlow::Stay);
            }
        }
        None
    }

    fn forge_layout(&self, theme: &Theme, fm: FrameMetrics, size: (f32, f32)) -> ForgeLayout {
        let mobile = fm.mobile;
        let stacked = mobile && fm.portrait;
        let u = if mobile { fm.u } else { theme.unit(size) };
        let safe = if mobile { fm.safe } else { Rect::new(0.0, 0.0, size.0, size.1) };
        let footer_h = if mobile { 0.0 } else { 32.0 * u };
        let pad = if mobile { 10.0 * u } else { 16.0 * u };
        let gap = if mobile { 10.0 * u } else { 14.0 * u };
        let area = Rect::new(
            safe.x + pad,
            safe.y + pad,
            (safe.w - 2.0 * pad).max(80.0 * u),
            (safe.h - 2.0 * pad - footer_h).max(120.0 * u),
        );
        let rail_cols = if stacked {
            4
        } else if mobile {
            2
        } else {
            1
        };
        let slot_cols = if stacked {
            2
        } else if mobile {
            3
        } else {
            SLOTS.div_ceil(2)
        };
        let (rail, detail) = if stacked {
            // Header, then Resume..Reset in two rows of four, the volume, and Quit: at most ~270 dp.
            let rail_h =
                (3.0 * u + 10.0 * u + 40.0 * u + 4.0 * 44.0 * u + 3.0 * 6.0 * u + 10.0 * u)
                    .min(area.h * 0.5);
            let rail = Rect::new(area.x, area.y, area.w, rail_h);
            let top = rail.y + rail.h + gap;
            (rail, Rect::new(area.x, top, area.w, (area.y + area.h - top).max(60.0 * u)))
        } else {
            let rail_w = if mobile {
                (area.w * 0.3).clamp(200.0 * u, 250.0 * u)
            } else {
                (270.0 * u).min(area.w * 0.36)
            };
            let rail = Rect::new(area.x, area.y, rail_w, area.h);
            let dx = rail.x + rail.w + gap;
            (rail, Rect::new(dx, area.y, (area.x + area.w - dx).max(80.0 * u), area.h))
        };
        let footer = (!mobile).then(|| Rect::new(0.0, size.1 - footer_h, size.0, footer_h));
        ForgeLayout { u, mobile, stacked, rail_cols, slot_cols, rail, detail, footer, safe }
    }

    /// **FORGE-01's pause HUD:** scrim and scanlines over the frozen frame, the rail, the detail
    /// pane, the prompt bar, and any question over them.
    fn draw_forge01(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        fm: FrameMetrics,
        shown: &Shown,
        fc: &ForgeCtx,
    ) {
        use forge_app::ui_inspect::UiRegionKind;
        self.hits.clear();
        self.touch_preview_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.touch_preview_vp = None;
        let p = F01::of(theme);
        let size = canvas.size();
        let lay = self.forge_layout(theme, fm, size);
        let u = lay.u;

        // Translucent scrim (lighter on Video so scaling and shader changes show) and CRT lines.
        let scrim = match (p.light, shown.see_through) {
            (false, false) => Rgba(10, 12, 18, 184),
            (false, true) => Rgba(10, 12, 18, 110),
            (true, false) => Rgba(236, 234, 226, 214),
            (true, true) => Rgba(236, 234, 226, 140),
        };
        canvas.clear_rgba(scrim);
        if !canvas.is_inspecting() {
            let step = (3.0 * u).round().max(3.0);
            let line = Rgba(0, 0, 0, if p.light { 14 } else { 46 });
            let mut y = 0.0;
            while y < size.1 {
                canvas.fill(Rect::new(0.0, y, size.0, 1.0), line);
                y += step;
            }
        }

        canvas.push_region(UiRegionKind::Rail, "pause_rail", "Pause rail", lay.rail);
        canvas.push_region(UiRegionKind::Details, "pause_detail", shown.page.title(), lay.detail);
        self.draw_forge01_rail(canvas, theme, &p, &lay, shown, fc);
        self.draw_forge01_detail(canvas, theme, &p, &lay, fm, shown, fc);

        if let Some(bar) = lay.footer {
            canvas.push_region(UiRegionKind::BottomBar, "pause_prompts", "Prompt bar", bar);
            self.draw_forge01_footer(
                canvas,
                &p,
                u,
                bar,
                shown,
                fc.rail.get(self.rail) == Some(&RailItem::Volume),
            );
        } else if !shown.said.is_empty() && shown.asking.is_none() {
            let toast_h = 36.0 * u;
            let max_w = (lay.safe.w - 24.0 * u).min(420.0 * u);
            let fit = self.text.fit(&shown.said, 12.0 * u, Face::MonoBold, max_w - 24.0 * u);
            let tw = (self.text.width(&fit, 12.0 * u, Face::MonoBold) + 24.0 * u).min(max_w);
            let tr = Rect::new(
                lay.safe.x + (lay.safe.w - tw) * 0.5,
                lay.safe.y + lay.safe.h - toast_h - 10.0 * u,
                tw,
                toast_h,
            );
            canvas.push_region(UiRegionKind::Toast, "pause_toast", "Toast", tr);
            canvas.chamfered(tr, 6.0 * u, p.accent);
            self.text.draw_centred(
                canvas,
                (tr.x + tr.w * 0.5, tr.y + tr.h * 0.5 + 4.2 * u),
                &fit,
                12.0 * u,
                Face::MonoBold,
                p.on_accent,
            );
        }

        if let Some((ask, yes)) = shown.asking {
            self.hits.clear();
            self.draw_forge01_confirm(canvas, &p, &lay, ask, yes);
        }
    }

    fn draw_forge01_rail(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        p: &F01,
        lay: &ForgeLayout,
        shown: &Shown,
        fc: &ForgeCtx,
    ) {
        let u = lay.u;
        let r = lay.rail;
        canvas.fill(r, p.surface);
        let wm = resolve_pause_wordmark(&self.ctx, &shown.about);
        if let Some(hero) = self.ctx.hero.as_deref() {
            let hero_h = if lay.stacked { 56.0 * u } else { 104.0 * u };
            canvas.image_feathered(
                Rect::new(r.x + 1.0, r.y + 3.0 * u, (r.w - 2.0).max(1.0), hero_h.min(r.h * 0.45)),
                0.0,
                hero,
                if p.light { 0.16 } else { 0.28 },
                true,
                [0.0, 0.0, 0.0, 0.82],
            );
        }
        canvas.outline(r, 0.0, 1.0, p.border_hi);
        canvas.fill(Rect::new(r.x, r.y, r.w, 3.0 * u), p.accent);
        let ip = if lay.mobile { 10.0 * u } else { 12.0 * u };
        let x = r.x + ip;
        let w = r.w - 2.0 * ip;
        let mut y = r.y + 3.0 * u + ip;

        // Header: status badge, emulator wordmark, cover/logo/title, and core + region.
        let (badge, badge_col) = if shown.stopped {
            (crate::i18n::t("game_menu.emulation_stopped"), p.danger)
        } else {
            (crate::i18n::t("game_menu.emulation_paused"), p.accent)
        };
        let sub_col = if shown.stopped { p.danger } else { p.dim };
        canvas.fill(Rect::new(x, y + 2.0 * u, 7.0 * u, 7.0 * u), badge_col);
        let bw = self.text.draw(
            canvas,
            (x + 12.0 * u, y + 9.5 * u),
            badge,
            10.0 * u,
            Face::MonoBold,
            badge_col,
        );
        if lay.stacked {
            let mut right_edge = x + w;
            if let Some(wm_img) = wm.as_deref()
                && w >= 220.0 * u
            {
                let wm_h = 18.0 * u;
                let max_w = 72.0 * u;
                let est_w = (wm_h * wm_img.shape().clamp(1.2, 5.0)).min(max_w);
                let drawn = crate::style::draw_wordmark_badge(
                    canvas,
                    wm_img,
                    right_edge - est_w,
                    y - 2.0 * u,
                    wm_h,
                    max_w,
                );
                if drawn > 0.0 {
                    right_edge -= drawn + 8.0 * u;
                }
            }
            let sx = x + 12.0 * u + bw + 10.0 * u;
            if right_edge > sx + 30.0 * u {
                let sfit = self.text.fit(&fc.sub, 10.0 * u, Face::Mono, right_edge - sx);
                let sw = self.text.width(&sfit, 10.0 * u, Face::Mono);
                self.text.draw(
                    canvas,
                    (right_edge - sw, y + 9.5 * u),
                    &sfit,
                    10.0 * u,
                    Face::Mono,
                    sub_col,
                );
            }
            let tfit = self.text.fit(&shown.game, 15.0 * u, Face::Bold, w);
            self.text.draw(canvas, (x, y + 31.0 * u), &tfit, 15.0 * u, Face::Bold, p.ink);
            y += 42.0 * u;
        } else {
            y += 16.0 * u;
            let room = !lay.mobile || r.h >= 420.0 * u;
            if let Some(wm_img) = wm.as_deref().filter(|_| room) {
                let drawn = crate::style::draw_wordmark_badge(
                    canvas,
                    wm_img,
                    x,
                    y,
                    20.0 * u,
                    w.min(92.0 * u),
                );
                if drawn > 0.0 {
                    y += 26.0 * u;
                }
            }
            let mut tx = x;
            let mut tw = w;
            let cov_h = 46.0 * u;
            if let Some(cov) = self.ctx.cover.as_deref()
                && w >= 180.0 * u
            {
                let cw = 35.0 * u;
                let cr = Rect::new(x, y, cw, cov_h);
                canvas.fill(cr, p.bg);
                canvas.image_contain(cr, cov, 1.0);
                canvas.outline(cr, 0.0, 1.0, p.border_hi);
                tx += cw + 10.0 * u;
                tw = (w - cw - 10.0 * u).max(60.0 * u);
            }
            if let Some(logo) = self.ctx.logo.as_deref() {
                draw_pause_logo(canvas, Rect::new(tx, y, tw, 26.0 * u), logo);
                let sfit = self.text.fit(&fc.sub, 10.0 * u, Face::Mono, tw);
                self.text.draw(canvas, (tx, y + 40.0 * u), &sfit, 10.0 * u, Face::Mono, sub_col);
                let block_h = if self.ctx.cover.is_some() { cov_h } else { 44.0 * u };
                canvas.fill(Rect::new(x, y + block_h + 8.0 * u, w, 1.0), p.border);
                y += block_h + 16.0 * u;
            } else {
                let tfit = self.text.fit(&shown.game, 15.5 * u, Face::Bold, tw);
                self.text.draw(canvas, (tx, y + 18.0 * u), &tfit, 15.5 * u, Face::Bold, p.ink);
                let sfit = self.text.fit(&fc.sub, 10.0 * u, Face::Mono, tw);
                self.text.draw(canvas, (tx, y + 34.0 * u), &sfit, 10.0 * u, Face::Mono, sub_col);
                let block_h = if self.ctx.cover.is_some() { cov_h } else { 40.0 * u };
                canvas.fill(Rect::new(x, y + block_h + 8.0 * u, w, 1.0), p.border);
                y += block_h + 16.0 * u;
            }
        }

        let n = fc.rail.len();
        if n == 0 {
            return;
        }
        let cols = lay.rail_cols;
        let short = cols > 1;
        let mut igap = 6.0 * u;
        let bottom = r.y + r.h - ip;
        let mut item_h = if lay.mobile { 44.0 * u } else { 34.0 * u };
        let flow = if cols == 1 { n - 1 } else { n - whole_rows(&fc.rail) };
        let flow_rows = flow.div_ceil(cols);
        if cols == 1 {
            // Quit is pinned to the bottom; the rest shrink (never under 26) to fit above it.
            let room = bottom - item_h - igap - y;
            let need = flow as f32 * (item_h + igap);
            if need > room {
                item_h = ((room / flow as f32) - igap).max(26.0 * u);
            }
        } else {
            let rows = (flow_rows + n - flow) as f32;
            if rows * (item_h + igap) - igap > bottom - y {
                igap = 4.0 * u;
                item_h = ((bottom - y + igap) / rows - igap).clamp(36.0 * u, item_h);
            }
        }
        let cell_w = (w - igap * (cols - 1) as f32) / cols as f32;
        let (south_lbl, _, west_lbl, east_lbl) = pad_button_labels(&self.live_pads);
        for (i, &item) in fc.rail.iter().enumerate() {
            let rect = if i >= flow {
                let qy = if cols == 1 {
                    bottom - item_h
                } else {
                    y + (flow_rows + i - flow) as f32 * (item_h + igap)
                };
                Rect::new(x, qy, w, item_h)
            } else {
                let (row, col) = (i / cols, i % cols);
                Rect::new(
                    x + col as f32 * (cell_w + igap),
                    y + row as f32 * (item_h + igap),
                    cell_w,
                    item_h,
                )
            };
            let active = matches!(item, RailItem::Page(pg) if same_rail_page(pg, shown.page));
            let focused = self.sidebar_focus && self.rail == i && shown.asking.is_none();
            let label = match (item, self.room.as_ref()) {
                (RailItem::Quit, Some(room)) if room.hosting() => crate::i18n::t("room.end_room"),
                (RailItem::Quit, Some(_)) => crate::i18n::t("room.leave_room"),
                _ => Self::rail_label(item, short),
            };
            let size = if short { 11.5 * u } else { 12.5 * u };
            let mid = rect.y + rect.h * 0.5 + size * 0.36;
            let right = match item {
                RailItem::Resume => east_lbl.to_owned(),
                RailItem::Quit => west_lbl.to_owned(),
                RailItem::Page(Page::SaveStates) if !short => format!("{}/{SLOTS}", fc.used_slots),
                RailItem::Screenshot if !short => self.hot_keys[2].clone(),
                _ => String::new(),
            };
            let _ = south_lbl;
            match item {
                RailItem::Resume => {
                    canvas.chamfered(rect, 7.0 * u, p.accent);
                    if focused {
                        canvas.chamfered_outline(rect.inset(-2.5 * u), 8.0 * u, 2.0 * u, p.ink);
                    }
                    let mut tx = rect.x + 10.0 * u;
                    self.text.draw(canvas, (tx, mid), ui::PLAY, size, Face::Icons, p.on_accent);
                    tx += size + 6.0 * u;
                    let rw =
                        if short { 0.0 } else { self.text.width(&right, 11.0 * u, Face::MonoBold) };
                    let fit = self.text.fit(
                        label,
                        size,
                        Face::Bold,
                        (rect.x + rect.w - tx - rw - 14.0 * u).max(10.0),
                    );
                    self.text.draw(canvas, (tx, mid), &fit, size, Face::Bold, p.on_accent);
                    if !short {
                        self.text.draw(
                            canvas,
                            (rect.x + rect.w - rw - 12.0 * u, mid),
                            &right,
                            11.0 * u,
                            Face::MonoBold,
                            p.on_accent,
                        );
                    }
                }
                RailItem::Volume => {
                    let Some(slide) = fc.volume else { continue };
                    canvas.fill(rect, p.surface2);
                    canvas.outline(rect, 0.0, 1.0, p.border);
                    if focused {
                        canvas.outline(rect.inset(-2.0 * u), 0.0, 2.0 * u, p.accent);
                    }
                    let name_w = if rect.w < 240.0 * u {
                        let at = (rect.x + 10.0 * u, mid + 1.5 * u);
                        self.text.draw(canvas, at, ui::SPEAKER, 15.0 * u, Face::Icons, p.ink);
                        15.0 * u
                    } else {
                        self.text.draw(
                            canvas,
                            (rect.x + 10.0 * u, mid),
                            label,
                            size,
                            Face::Bold,
                            p.ink,
                        )
                    };
                    let value = format!("{}%", slide.value);
                    let vw = self.text.width(&value, 10.5 * u, Face::MonoBold);
                    let vx = rect.x + rect.w - 10.0 * u;
                    let at = (vx - vw, mid);
                    self.text.draw(canvas, at, &value, 10.5 * u, Face::MonoBold, p.accent);
                    let left = rect.x + 10.0 * u + name_w + 12.0 * u;
                    let end = vx - self.text.width("100%", 10.5 * u, Face::MonoBold) - 10.0 * u;
                    let track = Rect::new(left, rect.y, (end - left).max(40.0 * u), rect.h);
                    crate::style::draw_slider(canvas, track, slide.at(), focused, theme, u);
                    self.hits.push((rect, MenuHit::Rail(i)));
                    self.hits.push((track, MenuHit::RailSlide));
                    continue;
                }
                RailItem::Quit => {
                    canvas.fill(rect, if focused { p.danger_soft } else { p.danger.alpha(14) });
                    canvas.outline(rect, 0.0, 1.0, p.danger.alpha(110));
                    if focused {
                        canvas.outline(rect.inset(-2.0 * u), 0.0, 2.0 * u, p.danger);
                    }
                    let rw = self.text.width(&right, 11.0 * u, Face::MonoBold);
                    let fit =
                        self.text.fit(label, size, Face::Bold, (rect.w - rw - 34.0 * u).max(10.0));
                    self.text.draw(
                        canvas,
                        (rect.x + 10.0 * u, mid),
                        &fit,
                        size,
                        Face::Bold,
                        p.danger,
                    );
                    self.text.draw(
                        canvas,
                        (rect.x + rect.w - rw - 10.0 * u, mid),
                        &right,
                        11.0 * u,
                        Face::MonoBold,
                        p.danger,
                    );
                }
                RailItem::Page(_) | RailItem::Screenshot => {
                    let (bg, edge, fg) = if active {
                        (p.cyan_soft, p.cyan, p.cyan)
                    } else {
                        (p.surface2, p.border, p.ink)
                    };
                    canvas.fill(rect, bg);
                    canvas.outline(rect, 0.0, 1.0, edge);
                    if focused {
                        canvas.outline(rect.inset(-2.0 * u), 0.0, 2.0 * u, p.accent);
                    }
                    let tx = if short { rect.x + 6.0 * u } else { rect.x + 10.0 * u };
                    let rw = if right.is_empty() {
                        if short { 0.0 } else { 12.0 * u }
                    } else {
                        self.text.width(&right, 10.5 * u, Face::MonoBold)
                    };
                    let room =
                        (rect.x + rect.w - tx - rw - if short { 6.0 } else { 18.0 } * u).max(10.0);
                    let fit = self.text.fit(label, size, Face::Bold, room);
                    if short {
                        let fw = self.text.width(&fit, size, Face::Bold);
                        self.text.draw(
                            canvas,
                            (rect.x + (rect.w - fw) * 0.5, mid),
                            &fit,
                            size,
                            Face::Bold,
                            fg,
                        );
                    } else {
                        self.text.draw(canvas, (tx, mid), &fit, size, Face::Bold, fg);
                        if right.is_empty() {
                            self.text.draw(
                                canvas,
                                (rect.x + rect.w - 20.0 * u, mid),
                                ui::CARET_RIGHT,
                                12.0 * u,
                                Face::Icons,
                                if active { p.cyan } else { p.dim },
                            );
                        } else {
                            self.text.draw(
                                canvas,
                                (rect.x + rect.w - rw - 10.0 * u, mid),
                                &right,
                                10.5 * u,
                                Face::MonoBold,
                                if active { p.cyan } else { p.dim },
                            );
                        }
                    }
                }
            }
            self.hits.push((rect, MenuHit::Rail(i)));
        }
    }

    /// The section head of the detail pane: title and description.
    fn forge_head(shown: &Shown, fc: &ForgeCtx) -> (&'static str, String) {
        match shown.page {
            Page::SaveStates => (
                crate::i18n::t("game_menu.save_states"),
                crate::i18n::tf(
                    "game_menu.slots_of_used",
                    &[("used", &fc.used_slots.to_string()), ("total", &SLOTS.to_string())],
                ),
            ),
            Page::GameSaves => (
                crate::i18n::t("game_menu.game_saves"),
                crate::i18n::t("game_menu.game_saves_desc").into(),
            ),
            Page::Discs => (
                crate::i18n::t("game_menu.change_disc"),
                crate::i18n::t("game_menu.change_disc_desc").into(),
            ),
            Page::Controls => (
                crate::i18n::t("game_menu.controls"),
                crate::i18n::t("game_menu.forge.in_game_controls_desc").into(),
            ),
            Page::Settings(_) => (
                crate::i18n::t("game_menu.forge.core_settings"),
                crate::i18n::t("game_menu.forge.changes_per_game").into(),
            ),
            Page::Report => (
                crate::i18n::t("game_menu.report_compat_bug"),
                crate::i18n::t("game_menu.report_compat_bug_desc").into(),
            ),
            Page::Main => (
                crate::i18n::t("game_menu.forge.profile_reset"),
                crate::i18n::t("game_menu.forge.profile_reset_desc").into(),
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_forge01_detail(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        p: &F01,
        lay: &ForgeLayout,
        fm: FrameMetrics,
        shown: &Shown,
        fc: &ForgeCtx,
    ) {
        let u = lay.u;
        let d = lay.detail;
        canvas.fill(d, p.surface);
        canvas.outline(d, 0.0, 1.0, p.border_hi);
        let (ipx, ipy) = if lay.mobile { (12.0 * u, 12.0 * u) } else { (16.0 * u, 14.0 * u) };
        let x = d.x + ipx;
        let w = d.w - 2.0 * ipx;
        let mut y = d.y + ipy;

        if !(lay.mobile && shown.page == Page::Controls) {
            let (title, desc) = Self::forge_head(shown, fc);
            let ts = if lay.mobile { 15.0 * u } else { 18.0 * u };
            let tfit = self.text.fit(title, ts, Face::Bold, w);
            self.text.draw(canvas, (x, y + ts * 0.85), &tfit, ts, Face::Bold, p.ink);
            let dy = y + ts * 0.85 + 15.0 * u;
            let dfit = self.text.fit(&desc, 10.5 * u, Face::Mono, w);
            self.text.draw(canvas, (x, dy), &dfit, 10.5 * u, Face::Mono, p.dim);
            let line_y = dy + 9.0 * u;
            canvas.fill(Rect::new(x, line_y, w, 2.0 * u), p.border);
            y = line_y + 2.0 * u + 10.0 * u;
        }

        // Core Settings: the categories as a segmented control, stepped with LT / RT.
        if let Page::Settings(cur) = shown.page
            && !fc.cats.is_empty()
        {
            let h = if lay.mobile { 44.0 * u } else { 26.0 * u };
            let fs = 10.5 * u;
            let pad_in = 2.0 * u;
            let widths: Vec<f32> = (fc.cats.iter())
                .map(|c| self.text.width(&c.label().to_uppercase(), fs, Face::MonoBold) + 18.0 * u)
                .collect();
            let natural: f32 = widths.iter().sum::<f32>() + pad_in * (widths.len() + 1) as f32;
            let scale = if natural > w { w / natural } else { 1.0 };
            let strip = Rect::new(x, y, natural * scale, h);
            canvas.fill(strip, p.bg);
            canvas.outline(strip, 0.0, 1.0, p.border_hi);
            let mut bx = strip.x + pad_in;
            for (cat, bw) in fc.cats.iter().zip(widths) {
                let bw = bw * scale;
                let br = Rect::new(bx, strip.y + pad_in, bw, h - 2.0 * pad_in);
                let on = *cat == cur;
                if on {
                    canvas.fill(br, p.accent);
                }
                let label = cat.label().to_uppercase();
                let lfit = self.text.fit(&label, fs, Face::MonoBold, bw - 4.0 * u);
                self.text.draw_centred(
                    canvas,
                    (br.x + br.w * 0.5, br.y + br.h * 0.5 + fs * 0.36),
                    &lfit,
                    fs,
                    Face::MonoBold,
                    if on { p.on_accent } else { p.dim },
                );
                self.hits.push((br, MenuHit::OpenPage(Page::Settings(*cat))));
                bx += bw + pad_in;
            }
            if !lay.mobile && strip.x + strip.w + 90.0 * u < x + w {
                self.text.draw(
                    canvas,
                    (strip.x + strip.w + 12.0 * u, strip.y + h * 0.5 + 3.8 * u),
                    "LT / RT  TAB",
                    10.0 * u,
                    Face::Mono,
                    p.dim,
                );
            }
            y += h + 10.0 * u;
        }

        let body = Rect::new(x, y, w, (d.y + d.h - ipy - y).max(40.0 * u));
        match shown.page {
            Page::SaveStates => self.draw_forge01_slots(canvas, p, lay, shown, body),
            Page::Controls => {
                if lay.mobile {
                    self.draw_mobile_controls(canvas, theme, fm, body);
                } else if let Some(ed) = self.ctrl_editor.as_ref() {
                    let mut chits = Vec::new();
                    controllers_view::draw_scoped(
                        canvas,
                        &mut self.text,
                        theme,
                        u,
                        body,
                        &self.live_pads,
                        ed,
                        &mut self.ctrl_art,
                        &mut chits,
                    );
                    for (r, h) in chits {
                        self.hits.push((r, MenuHit::Ctrl(h)));
                    }
                }
            }
            _ => self.draw_forge01_rows(canvas, theme, p, lay, shown, fc, body),
        }
    }

    /// A pointer holds a slider, moves it and lets it go.
    fn slide(&mut self, phase: DragPhase, at: (f32, f32), game: &mut dyn Control) -> bool {
        if phase == DragPhase::Start {
            let hit = self.hits.iter().rev().find(|(rect, _)| rect.contains(at)).copied();
            self.sliding = None;
            let row = match hit {
                _ if self.asking.is_some() => None,
                Some((_, MenuHit::Slide(line))) => {
                    self.chosen = line;
                    self.sidebar_focus = false;
                    self.rows(self.page, game).get(line).cloned()
                }
                Some((_, MenuHit::RailSlide)) => {
                    let rail = self.forge_rail(game);
                    self.rail = rail.iter().position(|i| *i == RailItem::Volume).unwrap_or(0);
                    self.sidebar_focus = true;
                    self.volume_row(game)
                }
                _ => None,
            };
            if let (Some((track, _)), Some(row)) = (hit, row)
                && let Some(slide) = row.slide
            {
                match row.does {
                    Does::Setting(index) => {
                        self.sliding = Some((SlideTarget::Core(index), track, slide))
                    }
                    Does::StreamSetting(index) => {
                        self.sliding = Some((SlideTarget::Stream(index), track, slide))
                    }
                    _ => {}
                }
            }
        }
        let Some((target, track, mut slide)) = self.sliding else { return false };
        self.changed = true;
        if phase == DragPhase::End {
            self.sliding = None;
            match target {
                SlideTarget::Core(index) => self.put(game, index, slide.value, true),
                SlideTarget::Stream(index) => self.put_stream(game, index, slide.value, true),
            }
        } else {
            slide.value = slide.value_at(track, at.0);
            self.sliding = Some((target, track, slide));
            match target {
                SlideTarget::Core(index) => self.put(game, index, slide.value, false),
                SlideTarget::Stream(index) => self.put_stream(game, index, slide.value, false),
            }
        }
        true
    }

    /// Keeps the chosen item of a scrolled body in view while following, and returns the offset.
    fn forge_scroll(&mut self, top: f32, h: f32, whole: f32, area_h: f32) -> f32 {
        self.mobile_max_scroll = (whole - area_h).max(0.0);
        if self.mobile_follow {
            if top < self.mobile_scroll {
                self.mobile_scroll = top;
            } else if top + h > self.mobile_scroll + area_h {
                self.mobile_scroll = top + h - area_h;
            }
            self.mobile_follow = false;
        }
        self.mobile_scroll = self.mobile_scroll.clamp(0.0, self.mobile_max_scroll);
        self.mobile_scroll + self.scroll_over.offset
    }

    /// A thin scroll position mark on the right edge of a scrolled body.
    fn forge_scrollbar(&self, canvas: &mut Canvas<'_>, p: &F01, u: f32, area: Rect, whole: f32) {
        if self.mobile_max_scroll <= 0.0 || whole <= 0.0 {
            return;
        }
        let track = Rect::new(area.x + area.w - 3.0 * u, area.y, 3.0 * u, area.h);
        canvas.fill(track, p.border.alpha(120));
        let th = (area.h * area.h / whole).max(18.0 * u);
        let ty =
            area.y + (area.h - th) * (self.mobile_scroll / self.mobile_max_scroll).clamp(0.0, 1.0);
        canvas.fill(Rect::new(track.x, ty, track.w, th), p.accent);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_forge01_rows(
        &mut self,
        canvas: &mut Canvas<'_>,
        theme: &Theme,
        p: &F01,
        lay: &ForgeLayout,
        shown: &Shown,
        fc: &ForgeCtx,
        body: Rect,
    ) {
        let u = lay.u;
        let row_h = if lay.mobile { 58.0 * u } else { 48.0 * u };
        let n = shown.rows.len();
        let whole = n as f32 * row_h;
        let off = self.forge_scroll(shown.chosen as f32 * row_h, row_h, whole, body.h);
        let panel = Rect::new(body.x, body.y, body.w, whole.min(body.h));
        canvas.fill(panel, p.bg.alpha(110));
        canvas.outline(panel, 0.0, 1.0, p.border);
        let detail_focus = !self.sidebar_focus && shown.asking.is_none();
        let label_fs = if lay.mobile { 14.0 * u } else { 13.0 * u };
        let desc_fs = if lay.mobile { 11.0 * u } else { 10.5 * u };
        canvas.clip(body);
        for (i, row) in shown.rows.iter().enumerate() {
            let r = Rect::new(body.x, body.y + i as f32 * row_h - off, body.w, row_h);
            if r.y + r.h < body.y || r.y > body.y + body.h {
                continue;
            }
            if i > 0 {
                canvas.fill(Rect::new(r.x + 12.0 * u, r.y, r.w - 24.0 * u, 1.0), p.border);
            }
            let focused = detail_focus && i == shown.chosen;
            if focused {
                let fr = r.inset(2.0 * u);
                canvas.fill(fr, p.cyan_soft);
                canvas.outline(fr, 0.0, 1.5 * u, p.cyan);
                canvas.fill(Rect::new(fr.x, fr.y, 3.0 * u, fr.h), p.cyan);
            } else if i == shown.chosen && shown.asking.is_none() {
                canvas.fill(
                    Rect::new(r.x + 2.0 * u, r.y + 8.0 * u, 2.0 * u, r.h - 16.0 * u),
                    p.cyan.alpha(120),
                );
            }

            let y0 = r.y.max(body.y);
            let y1 = (r.y + r.h).min(body.y + body.h);
            let row_text_ok = r.y >= body.y - 1.0 && r.y + r.h <= body.y + body.h + 1.0;
            if !row_text_ok {
                // Partially scrolled-out row: draw its container only, skip clipped text/sliver hit.
                continue;
            }
            let warn = Rgba::hex(0xd99b26);
            let warn_text = crate::style::warn_ink(p.surface);
            let (lbl_col, led) = match row.does {
                Does::Ask(Ask::HardReset | Ask::Quit) => (p.danger, None),
                Does::ApplyRestart => (warn_text, None),
                Does::ReportStage(stage) => (p.ink, Some(stage_colour(theme, stage))),
                Does::Nothing => (p.ink, self.current_compat.map(|s| stage_colour(theme, s))),
                _ => (p.ink, None),
            };
            let mut lx = r.x + 14.0 * u;
            if let Some(col) = led {
                let s = 10.0 * u;
                canvas.fill(Rect::new(lx, r.y + (r.h - s) * 0.5, s, s), col);
                lx += s + 9.0 * u;
            }

            // Right side: an industrial switch, a value stepper, or an action button.
            let rx = r.x + r.w - 12.0 * u;
            let overridden = row.value.starts_with("* ");
            let value = row.value.trim_start_matches("* ");
            let mut left_edge = rx;
            let mut track = None;
            match (fc.toggles.get(i).copied().flatten(), row.does) {
                (None, _) if row.slide.is_some() => {
                    let fs = 12.0 * u;
                    let end = rx - self.text.width("100%", fs, Face::MonoBold);
                    let vx = rx - self.text.width(value, fs, Face::MonoBold);
                    let vy = r.y + r.h * 0.5 + fs * 0.36;
                    self.text.draw(canvas, (vx, vy), value, fs, Face::MonoBold, p.accent);
                    let w = (r.w * 0.4).min(320.0 * u);
                    let at = Rect::new(end - 14.0 * u - w, r.y, w, r.h);
                    track = Some(at);
                    left_edge = at.x;
                }
                (Some(on), _) => {
                    let (sw_w, sw_h) =
                        if lay.mobile { (52.0 * u, 28.0 * u) } else { (44.0 * u, 22.0 * u) };
                    let sw = Rect::new(rx - sw_w, r.y + (r.h - sw_h) * 0.5, sw_w, sw_h);
                    canvas.fill(sw, if on { p.accent_soft } else { p.bg });
                    canvas.outline(sw, 0.0, 1.0, if on { p.accent } else { p.border_hi });
                    let k = sw_h - 6.0 * u;
                    let kx = if on { sw.x + sw.w - k - 3.0 * u } else { sw.x + 3.0 * u };
                    canvas.fill(
                        Rect::new(kx, sw.y + 3.0 * u, k, k),
                        if on { p.accent } else { p.dim },
                    );
                    left_edge = sw.x;
                }
                (None, Does::Setting(_) | Does::StreamSetting(_) | Does::CycleProfile(_)) => {
                    let fs = 11.0 * u;
                    let max_w = (r.w * 0.42).max(80.0 * u);
                    let vfit = self.text.fit(value, fs, Face::MonoBold, max_w - 40.0 * u);
                    let vw = self.text.width(&vfit, fs, Face::MonoBold);
                    let bw = (vw + 44.0 * u).max(96.0 * u).min(max_w);
                    let bh = if lay.mobile { 32.0 * u } else { 26.0 * u };
                    let b = Rect::new(rx - bw, r.y + (r.h - bh) * 0.5, bw, bh);
                    canvas.fill(b, p.bg);
                    canvas.outline(b, 0.0, 1.0, if focused { p.accent } else { p.border_hi });
                    let caret = if focused { p.accent } else { p.dim };
                    let cy = b.y + b.h * 0.5 + 4.2 * u;
                    self.text.draw(
                        canvas,
                        (b.x + 6.0 * u, cy),
                        ui::CARET_LEFT,
                        11.0 * u,
                        Face::Icons,
                        caret,
                    );
                    self.text.draw(
                        canvas,
                        (b.x + b.w - 17.0 * u, cy),
                        ui::CARET_RIGHT,
                        11.0 * u,
                        Face::Icons,
                        caret,
                    );
                    self.text.draw_centred(
                        canvas,
                        (b.x + b.w * 0.5, b.y + b.h * 0.5 + fs * 0.36),
                        &vfit,
                        fs,
                        Face::MonoBold,
                        p.accent,
                    );
                    left_edge = b.x;
                }
                (None, Does::OpenSelkies) if crate::style::selkies_logo().is_some() => {
                    if let Some(logo) = crate::style::selkies_logo() {
                        let side = r.h * 0.62;
                        let w = side * logo.shape();
                        let at = Rect::new(rx - w, r.y + (r.h - side) * 0.5, w, side);
                        draw_pause_logo(canvas, at, &logo);
                        left_edge = at.x;
                    }
                }
                (None, does) => {
                    if let Some((label, danger)) = forge_action(does) {
                        let fs = 10.5 * u;
                        let bw = self.text.width(label, fs, Face::MonoBold) + 22.0 * u;
                        let bh = if lay.mobile { 32.0 * u } else { 26.0 * u };
                        let b = Rect::new(rx - bw, r.y + (r.h - bh) * 0.5, bw, bh);
                        let primary = matches!(does, Does::ApplyRestart);
                        let (bg, edge, fg) = if primary {
                            (warn, warn, Rgba::hex(0x0b1017))
                        } else if danger {
                            (p.danger_soft, p.danger, p.danger)
                        } else if focused {
                            (p.accent_soft, p.accent, p.accent)
                        } else {
                            (p.surface2, p.border_hi, p.ink)
                        };
                        canvas.fill(b, bg);
                        canvas.outline(b, 0.0, 1.0, edge);
                        self.text.draw_centred(
                            canvas,
                            (b.x + b.w * 0.5, b.y + b.h * 0.5 + fs * 0.36),
                            label,
                            fs,
                            Face::MonoBold,
                            fg,
                        );
                        left_edge = b.x;
                        if !value.is_empty() {
                            let vw = self.text.width(value, 10.5 * u, Face::MonoBold);
                            left_edge = b.x - 10.0 * u - vw;
                            self.text.draw(
                                canvas,
                                (left_edge, r.y + r.h * 0.5 + 3.8 * u),
                                value,
                                10.5 * u,
                                Face::MonoBold,
                                p.dim,
                            );
                        }
                    }
                }
            }
            if overridden {
                let bw = self.text.width("OVR", 9.0 * u, Face::MonoBold) + 10.0 * u;
                let b =
                    Rect::new(left_edge - bw - 8.0 * u, r.y + r.h * 0.5 - 8.0 * u, bw, 16.0 * u);
                canvas.fill(b, p.accent_soft);
                canvas.outline(b, 0.0, 1.0, p.accent);
                self.text.draw_centred(
                    canvas,
                    (b.x + b.w * 0.5, b.y + 11.5 * u),
                    "OVR",
                    9.0 * u,
                    Face::MonoBold,
                    p.accent,
                );
                left_edge = b.x;
            }

            let tw = (left_edge - 12.0 * u - lx).max(40.0 * u);
            let lfit = self.text.fit(&row.label, label_fs, Face::Bold, tw);
            if row.detail.is_empty() {
                self.text.draw(
                    canvas,
                    (lx, r.y + r.h * 0.5 + label_fs * 0.36),
                    &lfit,
                    label_fs,
                    Face::Bold,
                    lbl_col,
                );
            } else {
                let ly = r.y + r.h * 0.5 - 2.0 * u;
                self.text.draw(canvas, (lx, ly), &lfit, label_fs, Face::Bold, lbl_col);
                let dfit = self.text.fit(&row.detail, desc_fs, Face::Mono, tw);
                self.text.draw(
                    canvas,
                    (lx, ly + desc_fs + 5.0 * u),
                    &dfit,
                    desc_fs,
                    Face::Mono,
                    p.dim,
                );
            }
            let min_hit = if lay.mobile { 36.0 * u } else { 14.0 * u };
            if y1 - y0 >= min_hit {
                self.hits.push((Rect::new(r.x, y0, r.w, y1 - y0), MenuHit::Item(i)));
                if let (Some(track), Some(slide)) = (track, row.slide) {
                    crate::style::draw_slider(canvas, track, slide.at(), focused, theme, u);
                    self.hits.push((track, MenuHit::Slide(i)));
                }
            }
        }
        canvas.unclip();
        self.forge_scrollbar(canvas, p, u, body, whole);
    }

    fn draw_forge01_slots(
        &mut self,
        canvas: &mut Canvas<'_>,
        p: &F01,
        lay: &ForgeLayout,
        shown: &Shown,
        body: Rect,
    ) {
        let u = lay.u;
        let cols = lay.slot_cols.max(1);
        let gap = if lay.mobile { 10.0 * u } else { 8.0 * u };
        let rows = shown.slots.len().div_ceil(cols).max(1);
        let cell_w = (body.w - gap * (cols - 1) as f32) / cols as f32;
        let btn_h = if lay.mobile { 44.0 * u } else { 22.0 * u };
        let meta_h = 6.0 * u + 12.0 * u + 13.0 * u + 6.0 * u + btn_h + 6.0 * u;
        let mut thumb_h = cell_w * 0.75;
        if lay.mobile {
            thumb_h = thumb_h.min(if lay.stacked { 104.0 * u } else { 124.0 * u });
        } else {
            // On desktop all ten slots show at once: the thumbnails give way first.
            let fit = (body.h - gap * (rows - 1) as f32) / rows as f32 - meta_h;
            thumb_h = thumb_h.min(fit).max(40.0 * u);
        }
        let cell_h = thumb_h + meta_h;
        let whole = rows as f32 * cell_h + (rows - 1) as f32 * gap;
        let chosen_row = shown.chosen / cols;
        let off = self.forge_scroll(chosen_row as f32 * (cell_h + gap), cell_h, whole, body.h);
        let detail_focus = !self.sidebar_focus && shown.asking.is_none();
        canvas.clip(body);
        for (n, slot) in shown.slots.iter().enumerate() {
            let (col, row) = (n % cols, n / cols);
            let cell = Rect::new(
                body.x + col as f32 * (cell_w + gap),
                body.y + row as f32 * (cell_h + gap) - off,
                cell_w,
                cell_h,
            );
            if cell.y + cell.h < body.y || cell.y > body.y + body.h {
                continue;
            }
            let chosen = n == shown.chosen;
            canvas.fill(cell, p.bg);
            canvas.outline(cell, 0.0, 1.0, if slot.used { p.border_hi } else { p.border });

            let thumb = Rect::new(cell.x + 1.0, cell.y + 1.0, cell.w - 2.0, thumb_h - 1.0);
            canvas.fill(thumb, p.surface2);
            let in_body = |baseline: f32, size: f32| {
                baseline - size >= body.y - 0.5 && baseline + size * 0.35 <= body.y + body.h + 0.5
            };
            let min_hit = if lay.mobile { 36.0 * u } else { 14.0 * u };
            match self.pictures.get(slot.slot).and_then(Option::as_ref) {
                Some(image) => {
                    let shape = image.shape().max(0.1);
                    let (iw, ih) = if thumb.w / thumb.h > shape {
                        (thumb.h * shape, thumb.h)
                    } else {
                        (thumb.w, thumb.w / shape)
                    };
                    let at = Rect::new(
                        thumb.x + (thumb.w - iw) / 2.0,
                        thumb.y + (thumb.h - ih) / 2.0,
                        iw,
                        ih,
                    );
                    canvas.image(at, image, 1.0);
                }
                None => {
                    let ey = thumb.y + thumb.h / 2.0 + 3.6 * u;
                    if in_body(ey, 10.0 * u) {
                        let empty_u = crate::i18n::t("common.empty").to_uppercase();
                        self.text.draw_centred(
                            canvas,
                            (thumb.x + thumb.w / 2.0, ey),
                            &empty_u,
                            10.0 * u,
                            Face::MonoBold,
                            p.dim,
                        );
                    }
                }
            }
            let tag = crate::i18n::tf("game_menu.slot_n", &[("n", &slot.slot.to_string())])
                .to_uppercase();
            let tw = self.text.width(&tag, 9.5 * u, Face::MonoBold) + 8.0 * u;
            let tr = Rect::new(thumb.x + 4.0 * u, thumb.y + 4.0 * u, tw, 15.0 * u);
            canvas.fill(tr, Rgba(10, 12, 16, 217));
            if in_body(tr.y + 11.0 * u, 9.5 * u) {
                self.text.draw(
                    canvas,
                    (tr.x + 4.0 * u, tr.y + 11.0 * u),
                    &tag,
                    9.5 * u,
                    Face::MonoBold,
                    Rgba::hex(0xffffff),
                );
            }

            let mx = cell.x + 6.0 * u;
            let mw = cell.w - 12.0 * u;
            let l1 = thumb.y + thumb.h + 6.0 * u + 10.0 * u;
            let (t1, c1, t2) = if slot.used {
                (slot.when.to_uppercase(), p.ink, crate::i18n::t("game_menu.forge.state_on_disk"))
            } else {
                (
                    crate::i18n::t("game_menu.forge.no_snapshot").into(),
                    p.dim,
                    crate::i18n::t("game_menu.forge.save_to_fill"),
                )
            };
            if in_body(l1, 10.0 * u) {
                let f1 = self.text.fit(&t1, 10.0 * u, Face::MonoBold, mw);
                self.text.draw(canvas, (mx, l1), &f1, 10.0 * u, Face::MonoBold, c1);
            }
            if in_body(l1 + 13.0 * u, 9.5 * u) {
                let f2 = self.text.fit(t2, 9.5 * u, Face::Mono, mw);
                self.text.draw(canvas, (mx, l1 + 13.0 * u), &f2, 9.5 * u, Face::Mono, p.dim);
            }

            // The card (above its buttons) selects; its buttons act.
            let by = cell.y + cell.h - 6.0 * u - btn_h;
            let (cy0, cy1) = (cell.y.max(body.y), (by - 2.0 * u).min(body.y + body.h));
            if cy1 - cy0 >= min_hit {
                self.hits.push((Rect::new(cell.x, cy0, cell.w, cy1 - cy0), MenuHit::Item(n)));
            }
            let bgap = 3.0 * u;
            let fs = if lay.mobile { 11.0 * u } else { 9.5 * u };
            let buttons: Vec<(&str, MenuHit, Rgba, f32)> = if slot.used {
                let del_w = (mw * 0.26).max(if lay.mobile { 44.0 * u } else { 28.0 * u });
                let half = (mw - del_w - 2.0 * bgap) / 2.0;
                vec![
                    (
                        crate::i18n::t("game_menu.load"),
                        MenuHit::SlotLoad(slot.slot),
                        p.accent,
                        half,
                    ),
                    (crate::i18n::t("game_menu.save"), MenuHit::SlotSave(slot.slot), p.ink, half),
                    (
                        crate::i18n::t("common.del_short"),
                        MenuHit::SlotDelete(slot.slot),
                        p.danger,
                        del_w,
                    ),
                ]
            } else {
                vec![(crate::i18n::t("game_menu.save"), MenuHit::SlotSave(slot.slot), p.accent, mw)]
            };
            let mut bx = mx;
            for (label, hit, fg, bw) in buttons {
                let b = Rect::new(bx, by, bw, btn_h);
                canvas.fill(b, p.surface);
                canvas.outline(b, 0.0, 1.0, fg.alpha(if fg == p.ink { 90 } else { 170 }));
                let ty = b.y + b.h * 0.5 + fs * 0.36;
                if in_body(ty, fs) {
                    let lfit = self.text.fit(label, fs, Face::MonoBold, bw - 4.0 * u);
                    self.text.draw_centred(
                        canvas,
                        (b.x + b.w * 0.5, ty),
                        &lfit,
                        fs,
                        Face::MonoBold,
                        fg,
                    );
                }
                let y0 = b.y.max(body.y);
                let y1 = (b.y + b.h).min(body.y + body.h);
                if y1 - y0 >= min_hit {
                    self.hits.push((Rect::new(b.x, y0, b.w, y1 - y0), hit));
                }
                bx += bw + bgap;
            }
            if chosen && shown.asking.is_none() {
                if detail_focus {
                    canvas.outline(cell.inset(-u), 0.0, 2.0 * u, p.accent);
                } else {
                    canvas.outline(cell, 0.0, 1.0, p.accent.alpha(140));
                }
            }
        }
        canvas.unclip();
        self.forge_scrollbar(canvas, p, u, body, whole);
    }

    /// The prompt bar: the buttons that work here (or what was just done), and the engine line.
    fn draw_forge01_footer(
        &mut self,
        canvas: &mut Canvas<'_>,
        p: &F01,
        u: f32,
        bar: Rect,
        shown: &Shown,
        on_volume: bool,
    ) {
        canvas.fill(bar, p.surface);
        canvas.fill(Rect::new(bar.x, bar.y, bar.w, 1.0), p.border_hi);
        let cy = bar.y + bar.h * 0.5;
        let engine_w = self.text.width(&self.engine, 10.5 * u, Face::Mono);
        let right_x = bar.x + bar.w - 16.0 * u - engine_w;
        let mut x = bar.x + 16.0 * u;
        if !shown.said.is_empty() && shown.asking.is_none() {
            let fit = self.text.fit(
                &shown.said,
                11.5 * u,
                Face::MonoBold,
                (right_x - x - 20.0 * u).max(40.0 * u),
            );
            self.text.draw(canvas, (x, cy + 4.0 * u), &fit, 11.5 * u, Face::MonoBold, p.accent);
        } else {
            let (south, north, west, east) = pad_button_labels(&self.live_pads);
            let back = format!("{east} / ESC");
            let mut chips: Vec<(String, &str, bool)> = Vec::new();
            if self.sidebar_focus {
                chips.push((back, "RESUME GAME", true));
                if on_volume {
                    chips.push(("LEFT / RIGHT".into(), "CHANGE", false));
                } else {
                    chips.push((south.to_owned(), "OPEN", false));
                }
                chips.push(("LB / RB".into(), "PAGE", false));
            } else {
                match shown.page {
                    Page::SaveStates => {
                        chips.push((south.to_owned(), "SAVE", false));
                        chips.push((north.to_owned(), "LOAD", false));
                        chips.push((west.to_owned(), "DELETE", false));
                    }
                    Page::Settings(_) => {
                        chips.push(("LEFT / RIGHT".into(), "CHANGE", false));
                        chips.push(("LT / RT".into(), "TAB", false));
                    }
                    _ if shown.rows.get(shown.chosen).is_some_and(|r| r.slide.is_some()) => {
                        chips.push(("LEFT / RIGHT".into(), "CHANGE", false));
                    }
                    Page::Controls => {
                        chips.push((south.to_owned(), "REMAP", false));
                        chips.push((north.to_owned(), "MAP ALL", false));
                        chips.push((west.to_owned(), "RESET", false));
                    }
                    _ => chips.push((south.to_owned(), "SELECT", false)),
                }
                chips.push((back, "BACK", true));
                chips.push(("START".into(), "RESUME GAME", false));
            }
            let [save, load, shot] = self.hot_keys.clone();
            let hot: Vec<(String, &str)> =
                [(save, "QUICK SAVE"), (load, "QUICK LOAD"), (shot, "SCREENSHOT")]
                    .into_iter()
                    .filter(|(k, _)| !k.is_empty())
                    .collect();
            let mut fits = true;
            for (key, label, hot) in chips {
                let kw = self.text.width(&key, 10.0 * u, Face::MonoBold) + 12.0 * u;
                let lw = self.text.width(label, 10.5 * u, Face::Mono);
                if x + kw + 6.0 * u + lw > right_x - 20.0 * u {
                    fits = false;
                    break;
                }
                let kr = Rect::new(x, cy - 9.0 * u, kw, 18.0 * u);
                canvas.fill(kr, if hot { p.accent_soft } else { p.surface2 });
                canvas.outline(kr, 0.0, 1.0, if hot { p.accent } else { p.border_hi });
                self.text.draw_centred(
                    canvas,
                    (kr.x + kr.w * 0.5, cy + 3.6 * u),
                    &key,
                    10.0 * u,
                    Face::MonoBold,
                    if hot { p.accent } else { p.ink },
                );
                x += kw + 6.0 * u;
                self.text.draw(canvas, (x, cy + 3.8 * u), label, 10.5 * u, Face::Mono, p.dim);
                x += lw + 16.0 * u;
            }
            // The game's own hotkeys work once it runs again, so they are marked as in game.
            let tag_w = self.text.width("IN GAME", 9.5 * u, Face::MonoBold) + 10.0 * u;
            if fits && !hot.is_empty() && x + tag_w < right_x - 20.0 * u {
                canvas.fill(Rect::new(x - 6.0 * u, cy - 9.0 * u, 1.0, 18.0 * u), p.border_hi);
                self.text.draw(
                    canvas,
                    (x + 4.0 * u, cy + 3.4 * u),
                    "IN GAME",
                    9.5 * u,
                    Face::MonoBold,
                    p.dim,
                );
                x += tag_w + 6.0 * u;
                for (key, label) in hot {
                    let kw = self.text.width(&key, 10.0 * u, Face::MonoBold) + 12.0 * u;
                    let lw = self.text.width(label, 10.5 * u, Face::Mono);
                    if x + kw + 6.0 * u + lw > right_x - 20.0 * u {
                        break;
                    }
                    let kr = Rect::new(x, cy - 9.0 * u, kw, 18.0 * u);
                    canvas.fill(kr, p.surface2);
                    canvas.outline(kr, 0.0, 1.0, p.border_hi);
                    self.text.draw_centred(
                        canvas,
                        (kr.x + kr.w * 0.5, cy + 3.6 * u),
                        &key,
                        10.0 * u,
                        Face::MonoBold,
                        p.ink,
                    );
                    x += kw + 6.0 * u;
                    self.text.draw(canvas, (x, cy + 3.8 * u), label, 10.5 * u, Face::Mono, p.dim);
                    x += lw + 16.0 * u;
                }
            }
        }
        if right_x > x {
            self.text.draw(
                canvas,
                (right_x, cy + 3.8 * u),
                &self.engine,
                10.5 * u,
                Face::Mono,
                p.dim,
            );
        }
    }

    /// A question over the HUD, as a machined panel with square buttons.
    fn draw_forge01_confirm(
        &mut self,
        canvas: &mut Canvas<'_>,
        p: &F01,
        lay: &ForgeLayout,
        ask: Ask,
        yes: bool,
    ) {
        let u = lay.u;
        let size = canvas.size();
        let full = Rect::new(0.0, 0.0, size.0, size.1);
        canvas.fill(full, if p.light { Rgba(236, 234, 226, 170) } else { Rgba(6, 8, 12, 170) });
        self.hits.push((full, MenuHit::ModalBackdrop));
        let destructive = matches!(
            ask,
            Ask::Quit
                | Ask::DeleteSlot(_)
                | Ask::SoftReset
                | Ask::HardReset
                | Ask::RestoreAllSettings
                | Ask::RestoreControls
        );
        let safe = lay.safe;
        let question = ask.question();
        let asks = self.text.width(&question, 15.0 * u, Face::Bold) + 36.0 * u;
        let w = asks.clamp(340.0 * u, 460.0 * u).min(safe.w - 32.0 * u);
        let lines = self.text.wrap(&question, 15.0 * u, Face::Bold, w - 32.0 * u, 3);
        let bh = if lay.mobile { 46.0 * u } else { 38.0 * u };
        let h = 48.0 * u + 20.0 * u * lines.len().max(1) as f32 + bh + 16.0 * u;
        let card = Rect::new(safe.x + (safe.w - w) * 0.5, safe.y + (safe.h - h) * 0.5, w, h);
        canvas.fill(card, p.surface);
        canvas.outline(card, 0.0, 1.0, p.border_hi);
        let top = if destructive { p.danger } else { p.accent };
        canvas.fill(Rect::new(card.x, card.y, card.w, 3.0 * u), top);
        let x = card.x + 16.0 * u;
        let iw = card.w - 32.0 * u;
        self.text.draw(
            canvas,
            (x, card.y + 24.0 * u),
            crate::i18n::t("game_menu.confirm_action"),
            10.0 * u,
            Face::MonoBold,
            top,
        );
        let mut ty = card.y + 48.0 * u;
        for line in lines {
            self.text.draw(canvas, (x, ty), &line, 15.0 * u, Face::Bold, p.ink);
            ty += 20.0 * u;
        }
        let (left_lbl, right_lbl) = ask.buttons();
        let gap = 10.0 * u;
        let bw = (iw - gap) * 0.5;
        let by = card.y + card.h - 16.0 * u - bh;
        for (idx, lbl) in [left_lbl, right_lbl].into_iter().enumerate() {
            let r = Rect::new(x + idx as f32 * (bw + gap), by, bw, bh);
            let chosen = (idx == 1) == yes;
            let (bg, edge, fg) = match (chosen, idx == 1 && destructive) {
                (true, true) => (p.danger, p.danger, Rgba::hex(0xffffff)),
                (true, false) => (p.accent, p.accent, p.on_accent),
                (false, true) => (p.danger_soft, p.danger.alpha(150), p.danger),
                (false, false) => (p.surface2, p.border_hi, p.ink),
            };
            canvas.fill(r, bg);
            canvas.outline(r, 0.0, 1.0, edge);
            if chosen {
                canvas.outline(r.inset(-2.5 * u), 0.0, 1.5 * u, p.ink);
            }
            let label = lbl.to_uppercase();
            let fit = self.text.fit(&label, 11.5 * u, Face::MonoBold, r.w - 12.0 * u);
            self.text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.2 * u),
                &fit,
                11.5 * u,
                Face::MonoBold,
                fg,
            );
            self.hits.push((r, MenuHit::Item(idx)));
        }
    }

    fn draw_on_canvas(&mut self, canvas: &mut Canvas<'_>, size: (u32, u32), game: &dyn Control) {
        self.poll_compat_lookup();
        self.changed = false;
        if self.page == Page::Controls {
            self.ensure_ctrl_editor(game);
            self.ensure_touch_layout(game);
        }
        let fm = FrameMetrics::compute(
            (size.0 as f32, size.1 as f32),
            self.display,
            self.ctx.android || self.ctx.mobile_mode,
        );
        self.last_fm = Some(fm);
        self.text.set_least(fm.least_text());
        let theme = self.theme;
        // Fast-path fullscreen 1:1 touch layout editing: skip building `shown()` / core settings
        // on every drag move so button repositioning runs at locked 60 fps.
        if fm.mobile && self.page == Page::Controls && self.touch_fullscreen {
            self.hits.clear();
            self.touch_preview_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
            self.touch_preview_vp = None;
            self.draw_mobile_touch_fullscreen(canvas, &theme, fm);
            return;
        }
        let shown = self.shown(game);
        if self.is_forge01() {
            let fc = self.forge_ctx(game, &shown);
            self.draw_forge01(canvas, &theme, fm, &shown, &fc);
            return;
        }
        if fm.mobile {
            self.draw_mobile(canvas, &theme, fm, &shown, game);
            return;
        }
        let mut hits = Vec::new();
        draw_full(
            canvas,
            &theme,
            &mut self.text,
            &shown,
            &self.ctx,
            &self.pictures,
            self.ctrl_editor.as_ref(),
            &mut self.ctrl_art,
            &self.live_pads,
            &mut hits,
        );
        self.hits = hits;
    }
}

impl InGame {
    /// Goes back one step that a person sees: to the list of pages alone is none.
    pub fn go_back(&mut self, game: &mut dyn Control) -> MenuFlow {
        let before = (self.page, self.sidebar_focus);
        let flow = self.press(Button::East, game);
        let only_focus = self.page == before.0 && !before.1 && self.sidebar_focus;
        if flow == MenuFlow::Stay && only_focus {
            return self.press(Button::East, game);
        }
        flow
    }
}

impl GameMenu for InGame {
    fn back(&mut self, game: &mut dyn Control) -> MenuFlow {
        self.go_back(game)
    }

    fn open(&mut self, game: &mut dyn Control) {
        self.page = Page::Main;
        self.chosen = 0;
        self.sidebar_focus = false;
        self.asking = None;
        self.coming_disc = None;
        self.said.clear();
        self.changed = true;
        self.mobile_scroll = 0.0;
        self.mobile_follow = true;
        self.scroll_over.reset();
        self.ctrl_editor = None;
        self.touch_layout = None;
        self.touch_dragging = None;
        self.touch_selected = None;
        self.touch_fullscreen = false;
        self.mobile_ctrl_tab_pinned = false;
        if !self.live_pads.is_empty() {
            self.mobile_ctrl_tab = MobileCtrlTab::Gamepad;
        }
        self.cached_store.borrow_mut().take();
        let (mut store, key) = (self.load_store(game), self.game_id_key(game));
        if Self::settle(&mut store, &key, game) {
            let _ = self.save_store(game.session().emulator().name, &store);
        }
        self.ensure_touch_layout(game);
        let hk = forge_app::hotkeys::Hotkeys::read(&self.ctx.frontend_data);
        self.shortcuts = crate::controllers::live_shortcut_summary(&hk);
        self.start_compat_lookup(game);
        if self.is_forge01() {
            use forge_app::hotkeys::HotkeyAction;
            self.hot_keys = [
                hk.key_for(HotkeyAction::SaveState).to_owned(),
                hk.key_for(HotkeyAction::LoadState).to_owned(),
                hk.key_for(HotkeyAction::Screenshot).to_owned(),
            ];
            let emulator = game.session().emulator();
            let mut engine = format!("CORE: {} {}", emulator.name.to_uppercase(), emulator.version);
            let fps = game.session_mut().console().frame_rate();
            if fps.is_finite() && fps > 0.0 {
                engine.push_str(&format!(" \u{b7} {fps:.2} FPS"));
            }
            let ((w, h), _) = game.picture();
            if w > 0 && h > 0 {
                engine.push_str(&format!(" \u{b7} {w}x{h}"));
            }
            self.engine = engine;
            // The HUD opens on the save states beside the rail (a guest's controls), with Resume chosen.
            self.rail = 0;
            self.sidebar_focus = true;
            self.open_page(if self.is_guest() { Page::Controls } else { Page::SaveStates }, game);
        }
    }

    fn turn(&mut self, game: &mut dyn Control) -> MenuFlow {
        self.pump_room();
        self.disc_came(game)
    }

    fn changed(&self) -> bool {
        self.changed || self.scroll_over.is_animating()
    }

    fn display_metrics(&mut self, metrics: DisplayMetrics) {
        if self.display != metrics {
            self.display = metrics;
            self.changed = true;
        }
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32), game: &dyn Control) {
        let mut canvas = Canvas::new(rgba, size);
        self.draw_on_canvas(&mut canvas, size, game);
    }

    fn draw_gpu(&mut self, frame: &mut forge_app::ui_gpu::UiFrame, game: &dyn Control) -> bool {
        let size = frame.size;
        let mut canvas = Canvas::recording(frame);
        self.draw_on_canvas(&mut canvas, size, game);
        true
    }

    fn press(&mut self, button: Button, game: &mut dyn Control) -> MenuFlow {
        self.scroll_over.stop_fling();
        self.changed = true;
        self.mobile_follow = true;
        if let Some((ask, yes)) = self.asking {
            return match button {
                Button::Left | Button::Right | Button::Up | Button::Down => {
                    self.asking = Some((ask, !yes));
                    MenuFlow::Stay
                }
                Button::South => self.answer(ask, yes, game),
                Button::East | Button::Start => {
                    self.asking = None;
                    MenuFlow::Stay
                }
                _ => MenuFlow::Stay,
            };
        }
        self.flush_pending_sync(game);
        if button == Button::Start {
            if self.touch_fullscreen {
                self.touch_fullscreen = false;
                return MenuFlow::Stay;
            }
            return MenuFlow::Resume;
        }
        if self.touch_fullscreen {
            if button == Button::East {
                self.touch_fullscreen = false;
            }
            return MenuFlow::Stay;
        }

        let mobile = self.is_mobile();
        let mobile_land = self.is_mobile_landscape();
        let forge = self.is_forge01();
        if forge && let Some(flow) = self.press_forge01(button, game) {
            return flow;
        }

        // Landscape mobile sidebar navigation (mirrors Landscape Settings).
        if mobile_land {
            let pages = self.sidebar_pages(game);
            if matches!(button, Button::L1 | Button::R1) && !pages.is_empty() {
                let cur = pages.iter().position(|&p| p == self.page).unwrap_or(0);
                let next = if button == Button::L1 {
                    (cur + pages.len() - 1) % pages.len()
                } else {
                    (cur + 1) % pages.len()
                };
                self.open_page(pages[next], game);
                return MenuFlow::Stay;
            }
            if self.sidebar_focus {
                match button {
                    Button::Up if !pages.is_empty() => {
                        let cur = pages.iter().position(|&p| p == self.page).unwrap_or(0);
                        self.open_page(pages[(cur + pages.len() - 1) % pages.len()], game);
                    }
                    Button::Down if !pages.is_empty() => {
                        let cur = pages.iter().position(|&p| p == self.page).unwrap_or(0);
                        self.open_page(pages[(cur + 1) % pages.len()], game);
                    }
                    Button::Right | Button::South => {
                        self.sidebar_focus = false;
                    }
                    Button::East => return MenuFlow::Resume,
                    _ => {}
                }
                return MenuFlow::Stay;
            }
        }

        if self.page == Page::Controls {
            self.ensure_ctrl_editor(game);
            self.cached_store.borrow_mut().take();
            self.ensure_touch_layout(game);
            if mobile {
                if button == Button::East {
                    if mobile_land {
                        self.sidebar_focus = true;
                        return MenuFlow::Stay;
                    }
                    return self.back(game);
                }
                if matches!(button, Button::L2 | Button::R2) && !self.live_pads.is_empty() {
                    self.mobile_ctrl_tab = match self.mobile_ctrl_tab {
                        MobileCtrlTab::Touch => MobileCtrlTab::Gamepad,
                        MobileCtrlTab::Gamepad => MobileCtrlTab::Touch,
                    };
                    self.mobile_ctrl_tab_pinned = true;
                    self.mobile_scroll = 0.0;
                    self.scroll_over.reset();
                    return MenuFlow::Stay;
                }
                if self.mobile_ctrl_tab == MobileCtrlTab::Gamepad && !self.live_pads.is_empty() {
                    if let Some(ed) = &mut self.ctrl_editor {
                        let n = ed.spec().hotspots.len().max(1);
                        match button {
                            Button::Up => ed.focused = (ed.focused + n - 1) % n,
                            Button::Down => ed.focused = (ed.focused + 1) % n,
                            Button::South => {
                                let idx = ed.focused.min(n - 1);
                                ed.start_bind(idx);
                            }
                            Button::West => {
                                let idx = ed.focused.min(n - 1);
                                ed.reset_single(idx);
                                self.sync_in_game_controls(game);
                            }
                            Button::North => ed.start_wizard(),
                            Button::Left if mobile_land => self.sidebar_focus = true,
                            _ => {}
                        }
                    }
                    return MenuFlow::Stay;
                }
                match button {
                    Button::South => {
                        if let Some(layout) = &mut self.touch_layout {
                            layout.mode = match layout.mode {
                                TouchMode::Overlay => TouchMode::Bezel,
                                TouchMode::Bezel => TouchMode::Overlay,
                            };
                        }
                        self.save_touch_layout_live(game);
                    }
                    Button::Left if mobile_land => self.sidebar_focus = true,
                    _ => {}
                }
                return MenuFlow::Stay;
            }
            if button == Button::East {
                return self.back(game);
            }
            let mut dirty = false;
            let mut to_rail = false;
            if let Some(ed) = &mut self.ctrl_editor {
                to_rail = ed.press_in_content(button, false);
                dirty = ed.take_controls_dirty();
            }
            if dirty {
                self.sync_in_game_controls(game);
            }
            if forge && to_rail && !self.forge_stacked() {
                self.focus_rail(game);
            }
            return MenuFlow::Stay;
        }

        if !forge
            && self.page == Page::Main
            && let Some(flow) = self.press_pinned(button, mobile_land, game)
        {
            return flow;
        }

        let columns = if forge {
            self.forge_slot_cols() as isize
        } else if mobile {
            if mobile_land { 3 } else { 2 }
        } else {
            THEME.places.slots as isize
        };
        let grid = self.page.has_slots();
        match button {
            Button::Up => self.move_by(if grid { -columns } else { -1 }, game),
            Button::Down => self.move_by(if grid { columns } else { 1 }, game),
            Button::Left if grid => {
                if mobile_land && (self.chosen as isize) % columns == 0 {
                    self.sidebar_focus = true;
                } else {
                    self.move_by(-1, game);
                }
            }
            Button::Right if grid => self.move_by(1, game),
            Button::North if grid => {
                return self.load_slot(self.chosen, game);
            }
            Button::West if grid => {
                let slot = self.chosen;
                if game.session().is_used(slot) {
                    self.asking = Some((Ask::DeleteSlot(slot), false));
                } else {
                    self.said = format!("Slot {slot} is already empty");
                }
            }
            Button::Left | Button::Right => {
                match self.rows(self.page, game).get(self.chosen).map(|r| r.does) {
                    Some(Does::Setting(index)) => {
                        self.step(game, index, button == Button::Right, false);
                    }
                    Some(Does::StreamSetting(index)) => {
                        self.step_stream(game, index, button == Button::Right, false);
                    }
                    Some(Does::CycleProfile(_)) => {
                        self.cycle_game_profile(game, if button == Button::Right { 1 } else { -1 });
                    }
                    _ if mobile_land && button == Button::Left => {
                        self.sidebar_focus = true;
                    }
                    _ => {}
                }
            }
            Button::South => return self.choose(game),
            Button::East => {
                if mobile_land {
                    self.sidebar_focus = true;
                    return MenuFlow::Stay;
                }
                return self.back(game);
            }
            _ => {}
        }
        MenuFlow::Stay
    }

    fn point(&mut self, at: (f64, f64), how: Point, game: &mut dyn Control) -> MenuFlow {
        self.scroll_over.stop_fling();
        let at = (at.0 as f32, at.1 as f32);
        let Some(&(_, hit)) = self.hits.iter().rev().find(|(rect, _)| rect.contains(at)) else {
            return MenuFlow::Stay;
        };
        self.changed = true;
        if let Some((ask, _)) = self.asking {
            if let MenuHit::Item(index) = hit {
                return self.answer(ask, index == 1, game);
            }
            return MenuFlow::Stay;
        }
        match hit {
            MenuHit::Slide(_) | MenuHit::RailSlide => {
                if self.slide(DragPhase::Start, at, game) {
                    self.slide(DragPhase::End, at, game);
                }
                MenuFlow::Stay
            }
            MenuHit::Back => self.back(game),
            MenuHit::Resume => MenuFlow::Resume,
            MenuHit::OpenPage(page) => {
                self.sidebar_focus = false;
                self.open_page(page, game);
                MenuFlow::Stay
            }
            MenuHit::Screenshot => {
                self.take_screenshot(game);
                MenuFlow::Stay
            }
            MenuHit::Ask(ask) => {
                self.asking = Some((ask, false));
                MenuFlow::Stay
            }
            MenuHit::SlotSave(slot) => self.save_slot(slot, game),
            MenuHit::SlotLoad(slot) => self.load_slot(slot, game),
            MenuHit::SlotDelete(slot) => {
                if game.session().is_used(slot) {
                    self.asking = Some((Ask::DeleteSlot(slot), false));
                }
                MenuFlow::Stay
            }
            MenuHit::Ctrl(ch) => {
                self.apply_ctrl_hit(ch, how == Point::RightClick, game);
                MenuFlow::Stay
            }
            MenuHit::MobileCtrlTab(tab) => {
                if tab == MobileCtrlTab::Touch || !self.live_pads.is_empty() {
                    self.mobile_ctrl_tab = tab;
                    self.mobile_ctrl_tab_pinned = true;
                    self.mobile_scroll = 0.0;
                    self.scroll_over.reset();
                } else {
                    self.said = "Connect a Bluetooth or USB gamepad to configure bindings".into();
                }
                MenuFlow::Stay
            }
            MenuHit::TouchEnabled => {
                self.cached_store.borrow_mut().take();
                self.ensure_touch_layout(game);
                if let Some(layout) = &mut self.touch_layout {
                    layout.enabled = !layout.enabled;
                    self.said = if layout.enabled {
                        "Touch controls enabled for this game (Custom)".into()
                    } else {
                        "Touch controls disabled for this game (Custom)".into()
                    };
                }
                self.save_touch_layout_live(game);
                MenuFlow::Stay
            }
            MenuHit::TouchPad(what) => {
                self.cached_store.borrow_mut().take();
                self.ensure_touch_layout(game);
                if let Some(layout) = &mut self.touch_layout {
                    what.turn(layout);
                    Self::suit(layout, game);
                    self.said = format!("Touch controller: {}", layout.choice_label());
                }
                self.touch_selected = None;
                self.save_touch_layout_live(game);
                MenuFlow::Stay
            }
            MenuHit::TouchMode(mode) => {
                self.cached_store.borrow_mut().take();
                self.ensure_touch_layout(game);
                if let Some(layout) = &mut self.touch_layout {
                    layout.enabled = true;
                    layout.mode = mode;
                }
                self.save_touch_layout_live(game);
                self.said = format!(
                    "Touch controls for this game: {} (Custom)",
                    if mode == TouchMode::Overlay { "Overlay" } else { "Bezel" }
                );
                MenuFlow::Stay
            }
            MenuHit::TouchOpacity(delta) => {
                self.cached_store.borrow_mut().take();
                self.ensure_touch_layout(game);
                if let Some(layout) = &mut self.touch_layout {
                    layout.opacity = (layout.opacity + delta as f32 * 0.1).clamp(0.15, 1.0);
                    self.said =
                        format!("Overlay opacity: {}%", (layout.opacity * 100.0).round() as i32);
                }
                self.save_touch_layout_live(game);
                MenuFlow::Stay
            }
            MenuHit::TouchScale(delta) => {
                self.cached_store.borrow_mut().take();
                self.ensure_touch_layout(game);
                let orient = if self.is_mobile_landscape() {
                    TouchOrientation::Landscape
                } else {
                    TouchOrientation::Portrait
                };
                if let Some(layout) = &mut self.touch_layout {
                    let step = delta as f32 * 0.08;
                    match self.touch_selected.as_deref() {
                        Some("screen") => {
                            let cur = layout.screen(orient).unwrap_or(ScreenPlacement {
                                x: 0.5,
                                y: match orient {
                                    TouchOrientation::Portrait => 0.22,
                                    TouchOrientation::Landscape => 0.5,
                                },
                                scale: 1.0,
                            });
                            layout.set_screen(
                                orient,
                                Some(ScreenPlacement {
                                    x: cur.x,
                                    y: cur.y,
                                    scale: (cur.scale + step).clamp(0.25, 1.0),
                                }),
                            );
                            self.said = "Adjusted game screen size".into();
                        }
                        Some(id) if id != "bezel" => {
                            if let Some(ctrl) =
                                layout.controls_mut(orient).iter_mut().find(|c| c.id == id)
                            {
                                ctrl.scale = (ctrl.scale + step).clamp(0.60, 1.75);
                                self.said = format!("Adjusted {id} size");
                            }
                        }
                        _ => {
                            for ctrl in layout.controls_mut(orient) {
                                ctrl.scale = (ctrl.scale + step).clamp(0.65, 1.65);
                            }
                            self.said = "Adjusted touch button size".into();
                        }
                    }
                }
                self.save_touch_layout_live(game);
                MenuFlow::Stay
            }
            MenuHit::TouchFullscreen(on) => {
                self.flush_pending_sync(game);
                self.touch_fullscreen = on;
                self.touch_dragging = None;
                MenuFlow::Stay
            }
            MenuHit::TouchReset => {
                let emu = game.session().emulator().name;
                let sys = canonical_system(emu);
                let key = self.game_id_key(game);
                let title = self.clean_game_title(game);
                let mut store = self.load_store(game);
                store.set_game_touch_override(&key, &title, None);
                let _ = self.save_store(emu, &store);
                let resolved = store.resolve_for_game(&key);
                let mut layout =
                    core_settings::resolve_launch_touch(&resolved, &self.ctx.frontend_data, sys);
                Self::suit(&mut layout, game);
                game.set_touch_layout(Some(layout.clone()));
                self.touch_layout = Some(layout);
                self.touch_selected = None;
                self.said = "Reset this game's touch layout to profile default".into();
                MenuFlow::Stay
            }
            MenuHit::MobileGamepadBind(idx) => {
                self.ensure_ctrl_editor(game);
                if let Some(ed) = &mut self.ctrl_editor {
                    ed.focused = idx;
                    ed.start_bind(idx);
                }
                MenuFlow::Stay
            }
            MenuHit::MobileGamepadWizard => {
                self.ensure_ctrl_editor(game);
                if let Some(ed) = &mut self.ctrl_editor {
                    ed.start_wizard();
                }
                MenuFlow::Stay
            }
            MenuHit::MobileGamepadCancelCapture => {
                if let Some(ed) = &mut self.ctrl_editor {
                    ed.cancel_capture(Some("Binding cancelled"));
                }
                MenuFlow::Stay
            }
            MenuHit::MobileGamepadResetAll => {
                self.asking = Some((Ask::RestoreControls, false));
                MenuFlow::Stay
            }
            MenuHit::ModalBackdrop => MenuFlow::Stay,
            MenuHit::Rail(index) => self.activate_rail(index, game),
            MenuHit::Item(index) => {
                if self.is_forge01() {
                    self.sidebar_focus = false;
                }
                if self.page.has_slots() {
                    self.chosen = index;
                    if how == Point::RightClick && game.session().is_used(index) {
                        self.asking = Some((Ask::DeleteSlot(index), false));
                    }
                    return MenuFlow::Stay;
                }
                self.chosen = index;
                self.choose(game)
            }
        }
    }

    fn scroll(&mut self, by: f64, game: &mut dyn Control) -> MenuFlow {
        if self.is_mobile() {
            if self.asking.is_some() {
                return MenuFlow::Stay;
            }
            if self.side_held && self.is_mobile_landscape() {
                self.side_scroll = (self.side_scroll + by as f32).clamp(0.0, self.side_max);
                self.side_moved = Some(self.page);
                self.changed = true;
                return MenuFlow::Stay;
            }
            let u = self.last_fm.map_or(1.0, |fm| fm.u);
            self.mobile_follow = false;
            self.scroll_over.apply(
                &mut self.mobile_scroll,
                self.mobile_max_scroll,
                by as f32,
                72.0 * u,
            );
            self.changed = true;
            return MenuFlow::Stay;
        }
        self.scrolled += by;
        self.mobile_follow = true;
        let row = f64::from(THEME.sizes.row);
        while self.scrolled.abs() >= row {
            let down = self.scrolled > 0.0;
            self.move_by(if down { 1 } else { -1 }, game);
            self.scrolled -= if down { row } else { -row };
            self.changed = true;
        }
        MenuFlow::Stay
    }

    fn scroll_end(&mut self) {
        self.scroll_over.release();
        if self.scroll_over.is_animating() {
            self.changed = true;
        }
    }

    fn drag(&mut self, phase: DragPhase, at: (f64, f64), game: &mut dyn Control) -> bool {
        if self.slide(phase, (at.0 as f32, at.1 as f32), game) {
            return true;
        }
        if phase == DragPhase::Start {
            self.scroll_over.touch_down();
            self.side_held = self.side_list.contains((at.0 as f32, at.1 as f32));
        }
        if self.asking.is_some()
            || self.page != Page::Controls
            || (!self.touch_fullscreen && self.mobile_ctrl_tab != MobileCtrlTab::Touch)
        {
            self.touch_dragging = None;
            return false;
        }
        let Some(vp) = self.touch_preview_vp else {
            self.touch_dragging = None;
            return false;
        };
        let Some(layout) = &mut self.touch_layout else {
            self.touch_dragging = None;
            return false;
        };
        let rect = self.touch_preview_rect;
        let pt = (at.0 as f32, at.1 as f32);
        match phase {
            DragPhase::Start => {
                if !rect.contains(pt) {
                    return false;
                }
                if self.touch_fullscreen && self.hits.iter().rev().any(|(r, _)| r.contains(pt)) {
                    return false;
                }
                let local = (pt.0 - rect.x, pt.1 - rect.y);
                let u_px = self.last_fm.map_or(1.0, |fm| fm.u);
                let slop = (20.0 * u_px).max(24.0);
                // 1. Controls take top priority.
                if let Some(idx) = layout.hit_test(local, &vp, slop) {
                    let ctrl = &layout.controls(vp.orientation)[idx];
                    let (cx, cy, _, _) = TouchLayout::control_bounds(ctrl, &vp);
                    self.touch_selected = Some(ctrl.id.clone());
                    self.touch_dragging =
                        Some(InGameTouchDrag::Control { idx, ox: local.0 - cx, oy: local.1 - cy });
                    self.changed = true;
                    return true;
                }
                // 2. Corner resize handles on the game screen box let the player drag-resize it directly.
                let corner_slop = (22.0 * u_px).max(24.0);
                if let Some((corner, anchor)) =
                    crate::mobile::hit_screen_corner(local, vp.game_rect, corner_slop)
                {
                    self.touch_selected = Some("screen".into());
                    self.touch_dragging = Some(InGameTouchDrag::ScreenResize { corner, anchor });
                    self.changed = true;
                    return true;
                }
                // 3. Bezel surface / trim edge resize in Bezel mode.
                if layout.mode == TouchMode::Bezel {
                    let edge_slop = (24.0 * u_px).max(26.0);
                    match vp.orientation {
                        TouchOrientation::Portrait => {
                            let deck_y = vp.bezel_split[1];
                            if local.1 >= deck_y - edge_slop {
                                self.touch_selected = Some("bezel".into());
                                self.touch_dragging = Some(InGameTouchDrag::Bezel {
                                    edge: InGameBezelEdge::PortraitDeck,
                                    grab_offset: local.1 - deck_y,
                                });
                                self.changed = true;
                                return true;
                            }
                        }
                        TouchOrientation::Landscape => {
                            let left_x = vp.bezel_split[0];
                            let right_x = vp.bezel_split[2];
                            if local.0 <= left_x + edge_slop {
                                self.touch_selected = Some("bezel".into());
                                self.touch_dragging = Some(InGameTouchDrag::Bezel {
                                    edge: InGameBezelEdge::LandscapeLeft,
                                    grab_offset: local.0 - left_x,
                                });
                                self.changed = true;
                                return true;
                            }
                            if local.0 >= right_x - edge_slop {
                                self.touch_selected = Some("bezel".into());
                                self.touch_dragging = Some(InGameTouchDrag::Bezel {
                                    edge: InGameBezelEdge::LandscapeRight,
                                    grab_offset: local.0 - right_x,
                                });
                                self.changed = true;
                                return true;
                            }
                        }
                    }
                }
                // 3. Game screen relocation.
                let gr =
                    Rect::new(vp.game_rect[0], vp.game_rect[1], vp.game_rect[2], vp.game_rect[3]);
                if gr.contains(local) {
                    self.touch_selected = Some("screen".into());
                    self.touch_dragging = Some(InGameTouchDrag::Screen {
                        ox: local.0 - (gr.x + gr.w * 0.5),
                        oy: local.1 - (gr.y + gr.h * 0.5),
                    });
                    self.changed = true;
                    return true;
                }
                false
            }
            DragPhase::Move => {
                let Some(drag) = self.touch_dragging else { return false };
                let local = (pt.0 - rect.x, pt.1 - rect.y);
                match drag {
                    InGameTouchDrag::Control { idx, ox, oy } => {
                        let cx = local.0 - ox;
                        let cy = local.1 - oy;
                        let nx = ((cx - vp.safe[0]) / vp.safe[2].max(1.0)).clamp(0.02, 0.98);
                        let ny = ((cy - vp.safe[1]) / vp.safe[3].max(1.0)).clamp(0.02, 0.98);
                        if let Some(ctrl) = layout.controls_mut(vp.orientation).get_mut(idx) {
                            ctrl.x = nx;
                            ctrl.y = ny;
                        }
                    }
                    InGameTouchDrag::Screen { ox, oy } => {
                        let cx = local.0 - ox;
                        let cy = local.1 - oy;
                        let nx = ((cx - vp.safe[0]) / vp.safe[2].max(1.0)).clamp(0.0, 1.0);
                        let ny = ((cy - vp.safe[1]) / vp.safe[3].max(1.0)).clamp(0.0, 1.0);
                        let scale = layout.screen(vp.orientation).map_or(1.0, |s| s.scale);
                        layout.set_screen(
                            vp.orientation,
                            Some(ScreenPlacement { x: nx, y: ny, scale }),
                        );
                    }
                    InGameTouchDrag::ScreenResize { corner, anchor } => {
                        let placed =
                            crate::mobile::resize_screen_from_corner(&vp, corner, anchor, local);
                        layout.set_screen(vp.orientation, Some(placed));
                    }
                    InGameTouchDrag::Bezel { edge, grab_offset } => {
                        let ratio = match edge {
                            InGameBezelEdge::PortraitDeck => {
                                let target_y = local.1 - grab_offset;
                                (vp.safe[1] + vp.safe[3] - target_y) / vp.safe[3].max(1.0)
                            }
                            InGameBezelEdge::LandscapeLeft => {
                                let target_x = local.0 - grab_offset;
                                (target_x - vp.safe[0]) / vp.safe[2].max(1.0)
                            }
                            InGameBezelEdge::LandscapeRight => {
                                let target_x = local.0 - grab_offset;
                                (vp.safe[0] + vp.safe[2] - target_x) / vp.safe[2].max(1.0)
                            }
                        };
                        layout.set_bezel_ratio(vp.orientation, Some(ratio));
                    }
                }
                self.changed = true;
                true
            }
            DragPhase::End => {
                if self.touch_dragging.take().is_some() {
                    self.save_touch_layout();
                    self.changed = true;
                    return true;
                }
                false
            }
        }
    }

    fn next(&self) -> Option<Instant> {
        let waits = self.compat_rx.is_some() || self.coming_disc.is_some();
        let compat = waits.then(|| Instant::now() + std::time::Duration::from_millis(120));
        [self.scroll_over.next_frame(), compat].into_iter().flatten().min()
    }

    fn tick(&mut self) -> bool {
        let mut dirty = self.poll_compat_lookup();
        if self.scroll_over.tick_pos(
            &mut self.mobile_scroll,
            self.mobile_max_scroll,
            Instant::now(),
        ) {
            self.changed = true;
            dirty = true;
        }
        dirty
    }

    fn wants_pads(&self) -> bool {
        self.is_mobile() || matches!(self.page, Page::Controls | Page::SaveStates)
    }

    fn pads(&mut self, pads: &[PadSnapshot]) {
        if crate::front::pads_meaningfully_changed(&self.live_pads, pads) {
            self.live_pads = pads.to_vec();
            if pads.is_empty() {
                self.mobile_ctrl_tab_pinned = false;
            } else if !self.mobile_ctrl_tab_pinned
                && !self.touch_fullscreen
                && self.mobile_ctrl_tab != MobileCtrlTab::Gamepad
            {
                self.mobile_ctrl_tab = MobileCtrlTab::Gamepad;
            }
            self.changed = true;
        }
        if let Some(ed) = &mut self.ctrl_editor
            && ed.poll_analog_capture(pads, 0, Instant::now())
        {
            self.needs_reload_controls = true;
            self.changed = true;
        }
    }

    fn lock_gamepad_nav(&self) -> bool {
        !self.is_mobile()
            && self.page == Page::Controls
            && self.ctrl_editor.as_ref().is_some_and(|e| e.mode == ControlUiMode::Gui)
    }

    fn capturing_input(&self) -> bool {
        self.page == Page::Controls
            && self.ctrl_editor.as_ref().is_some_and(|e| e.capture.is_some())
    }

    fn captured_key(&mut self, key_name: &str, game: &mut dyn Control) -> MenuFlow {
        let mut dirty = false;
        if let Some(ed) = &mut self.ctrl_editor {
            ed.handle_captured_key(key_name);
            dirty = ed.take_controls_dirty();
            self.changed = true;
        }
        if dirty {
            self.sync_in_game_controls(game);
        }
        MenuFlow::Stay
    }

    fn captured_pad(&mut self, pad_name: &str, game: &mut dyn Control) -> MenuFlow {
        let mut dirty = false;
        if let Some(ed) = &mut self.ctrl_editor {
            ed.handle_captured_pad(pad_name);
            dirty = ed.take_controls_dirty();
            self.changed = true;
        }
        if dirty {
            self.sync_in_game_controls(game);
        }
        MenuFlow::Stay
    }

    fn inspect(
        &mut self,
        size: (u32, u32),
        game: &dyn Control,
        out: &mut forge_app::ui_inspect::UiRecorder,
    ) {
        use forge_app::ui_inspect::{
            InspectRect, UiElementMeta, UiRegionKind, UiRole, UiStateSummary,
        };
        if self.page == Page::Controls {
            self.ensure_ctrl_editor(game);
            self.cached_store.borrow_mut().take();
            self.ensure_touch_layout(game);
        }
        let fm = FrameMetrics::compute(
            (size.0 as f32, size.1 as f32),
            self.display,
            self.ctx.android || self.ctx.mobile_mode,
        );
        self.last_fm = Some(fm);
        self.text.set_least(fm.least_text());
        let theme = self.theme;
        let shown = self.shown(game);
        let vp = InspectRect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
        if self.is_forge01() {
            // FORGE-01 names its rail, detail pane and prompt bar inside the menu's region.
            out.push_region(UiRegionKind::GameMenu, "in_game_menu", self.page.title(), vp);
        }
        {
            let mut canvas = Canvas::inspecting(out, size);
            if fm.mobile && self.page == Page::Controls && self.touch_fullscreen {
                self.hits.clear();
                self.draw_mobile_touch_fullscreen(&mut canvas, &theme, fm);
            } else if self.is_forge01() {
                let fc = self.forge_ctx(game, &shown);
                self.draw_forge01(&mut canvas, &theme, fm, &shown, &fc);
            } else if fm.mobile {
                self.draw_mobile(&mut canvas, &theme, fm, &shown, game);
            } else {
                let mut hits = Vec::new();
                draw_full(
                    &mut canvas,
                    &theme,
                    &mut self.text,
                    &shown,
                    &self.ctx,
                    &self.pictures,
                    self.ctrl_editor.as_ref(),
                    &mut self.ctrl_art,
                    &self.live_pads,
                    &mut hits,
                );
                self.hits = hits;
            }
        }
        let mut stack = vec!["in_game".into(), format!("menu:{}", self.page.title())];
        if let Some((ask, _)) = self.asking {
            stack.push(format!("confirm:{ask:?}"));
        }
        out.set_state(UiStateSummary {
            mode: "in_game_menu".into(),
            shell: Some(self.theme.style.key().into()),
            layout: None,
            mobile_mode: fm.mobile,
            screen_stack: stack,
            focus_zone: Some("in_game_menu".into()),
            toast: (!self.said.is_empty()).then(|| self.said.clone()),
            typing: false,
            osk_open: false,
            capturing_input: self.capturing_input(),
            extra: serde_json::json!({
                "page": self.page.title(),
                "chosen": self.chosen,
                "game": game.session().title(),
                "emulator": game.session().emulator().name,
                "theme_mode": if crate::style::is_light(self.theme.colours.background) {
                    "light"
                } else {
                    "dark"
                },
            }),
        });
        let forge = self.is_forge01();
        if !forge {
            out.push_region(UiRegionKind::GameMenu, "in_game_menu", self.page.title(), vp);
        }
        let rail = if forge { self.forge_rail(game) } else { Vec::new() };
        let pins = if forge { 0 } else { pinned(self.page, &shown.rows) };
        for &(rect, hit) in &self.hits {
            let ir = crate::draw::to_inspect_rect(rect);
            let mut m = UiElementMeta { pad_focusable: true, ..UiElementMeta::default() };
            match hit {
                MenuHit::Item(i) => {
                    if let Some((ask, yes)) = self.asking {
                        let (left, right) = ask.buttons();
                        m.role = UiRole::Button;
                        m.label = if i == 1 { right } else { left }.into();
                        m.focused = (i == 1) == yes;
                    } else {
                        m.role = UiRole::MenuItem;
                        m.label = shown
                            .rows
                            .get(i)
                            .map_or_else(|| format!("Item {}", i + 1), |r| r.label.clone());
                        m.value = shown
                            .rows
                            .get(i)
                            .and_then(|r| (!r.value.is_empty()).then(|| r.value.clone()));
                        m.focused = self.chosen == i && !(forge && self.sidebar_focus);
                        if i < pins {
                            // Resume and Quit are a group of buttons pinned over the list.
                            m.role = UiRole::Button;
                            m.focused &= !(self.is_mobile_landscape() && self.sidebar_focus);
                        }
                        if forge && self.page.has_slots() {
                            m.role = UiRole::Card;
                            m.label = format!("Slot {i}");
                        }
                    }
                }
                MenuHit::Slide(i) => {
                    m.role = UiRole::Slider;
                    m.label = shown.rows[i].label.clone();
                    m.value = Some(shown.rows[i].value.clone());
                    m.pad_focusable = false;
                }
                MenuHit::RailSlide => {
                    m.role = UiRole::Slider;
                    m.label = "VOLUME".into();
                    m.value = self.volume_row(game).map(|row| row.value);
                    m.pad_focusable = false;
                }
                MenuHit::Rail(i) => {
                    let item = rail.get(i).copied().unwrap_or(RailItem::Resume);
                    m.role = if matches!(item, RailItem::Page(_)) {
                        UiRole::Tab
                    } else {
                        UiRole::Button
                    };
                    m.label = match (item, self.room.as_ref()) {
                        (RailItem::Quit, Some(room)) if room.hosting() => "END ROOM",
                        (RailItem::Quit, Some(_)) => "LEAVE ROOM",
                        _ => Self::rail_label(item, false),
                    }
                    .into();
                    m.selected = matches!(item, RailItem::Page(p) if same_rail_page(p, self.page));
                    m.focused = self.asking.is_none() && self.sidebar_focus && self.rail == i;
                }
                MenuHit::Resume => {
                    m.role = UiRole::Button;
                    m.label = "Resume".into();
                    // On a phone held upright the header's Resume is the first page's first row.
                    m.focused = fm.mobile
                        && fm.portrait
                        && self.asking.is_none()
                        && self.page == Page::Main
                        && shown.rows.get(self.chosen).is_some_and(|r| r.does == Does::Resume);
                }
                MenuHit::Back => {
                    m.role = UiRole::Button;
                    m.label = "Back".into();
                }
                MenuHit::OpenPage(p) => {
                    m.role = UiRole::Tab;
                    m.label = p.title().into();
                    m.selected = self.page == p;
                }
                MenuHit::SlotSave(s) => {
                    m.role = UiRole::Button;
                    m.label = format!("Save Slot {s}");
                }
                MenuHit::SlotLoad(s) => {
                    m.role = UiRole::Button;
                    m.label = format!("Load Slot {s}");
                }
                MenuHit::SlotDelete(s) => {
                    m.role = UiRole::Button;
                    m.label = format!("Delete Slot {s}");
                }
                MenuHit::Screenshot => {
                    m.role = UiRole::Button;
                    m.label = "Screenshot".into();
                }
                MenuHit::Ask(ask) => {
                    m.role = UiRole::Button;
                    m.label = format!("{ask:?}");
                }
                MenuHit::ModalBackdrop => {
                    m.role = UiRole::Backdrop;
                    m.label = "Backdrop".into();
                    m.pad_focusable = false;
                }
                other => {
                    m.role = UiRole::Button;
                    m.label = format!("{other:?}");
                }
            }
            out.push_element(ir, vp, m);
        }
    }

    fn input_source(&mut self, source: InputSource) {
        self.last_input = source;
    }
}

/// **Draws what the menu shows** over a game, with a theme, returning row/slot/answer hits
/// (kept for direct rendering and tests).
pub fn draw(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    pictures: &[Option<Image>],
) -> Vec<(Rect, usize)> {
    let mut hits = Vec::new();
    let mut art = ControllerArt::default();
    let ctx = MenuContext::default();
    draw_full(canvas, theme, text, shown, &ctx, pictures, None, &mut art, &[], &mut hits);
    hits.into_iter()
        .filter_map(|(r, h)| match h {
            MenuHit::Item(i) => Some((r, i)),
            _ => None,
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn draw_full(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    ctx: &MenuContext,
    pictures: &[Option<Image>],
    ctrl_editor: Option<&ControllerEditor>,
    ctrl_art: &mut ControllerArt,
    live_pads: &[PadSnapshot],
    hits: &mut Vec<(Rect, MenuHit)>,
) {
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let size = canvas.size();
    let u = theme.unit(size);
    let gap = s.gap * u;

    // Lighter backdrop on Video settings so the player can preview scaling/shader changes live.
    let shade = if shown.see_through { c.shade.alpha(90) } else { c.shade };
    canvas.clear_rgba(shade);

    let is_wide_page = shown.page.has_slots() || shown.page == Page::Controls;
    let is_deck_blade = theme.style == crate::theme::UiStyle::Deck && !is_wide_page;
    let is_folio = theme.style == crate::theme::UiStyle::Folio;
    let is_kart = theme.style == crate::theme::UiStyle::Kart;
    let light = crate::style::is_light(c.background);
    let wide = if is_wide_page {
        theme.places.column.max(880.0)
    } else {
        match theme.style {
            crate::theme::UiStyle::Deck => 436.0,
            crate::theme::UiStyle::Kart => 520.0,
            crate::theme::UiStyle::Folio => 660.0,
            crate::theme::UiStyle::Forge01 => 620.0,
        }
    };
    let width = (wide * u).min(size.0 - 2.0 * gap);
    let panel = match theme.style {
        // DECK & KART dock the main pause menu as a sleek right-hand Quick Access Blade so
        // the paused game stays vividly visible on the left!
        crate::theme::UiStyle::Deck | crate::theme::UiStyle::Kart if !is_wide_page => {
            Rect::new((size.0 - width - gap).max(gap), gap, width, size.1 - 2.0 * gap)
        }
        // FOLIO floats a centered translucent Glass Theater Card over the dimmed frozen frame.
        crate::theme::UiStyle::Folio => {
            let max_h = (size.1 - gap * 3.0).max(320.0 * u);
            let card_h = if is_wide_page { max_h.min(640.0 * u) } else { max_h.min(590.0 * u) };
            Rect::new((size.0 - width) / 2.0, (size.1 - card_h) / 2.0, width, card_h)
        }
        _ => Rect::new((size.0 - width) / 2.0, gap, width, size.1 - 2.0 * gap),
    };

    let wm = resolve_pause_wordmark(ctx, &shown.about);

    // DECK floating top-left frosted HUD pill showing paused game, cover, emulator wordmark & hero!
    if is_deck_blade && panel.x > 260.0 * u {
        let hud_w = (panel.x - gap * 2.5).min(410.0 * u);
        let hud_h = if ctx.cover.is_some() || wm.is_some() { 64.0 * u } else { 52.0 * u };
        let hud_r = Rect::new(gap * 1.2, gap * 1.1, hud_w, hud_h);
        canvas.rounded(hud_r, 15.0 * u, Rgba(10, 14, 26, 218));
        if let Some(hero) = ctx.hero.as_deref() {
            let hw = hud_r.w * 0.62;
            canvas.image_feathered(
                Rect::new(hud_r.x + hud_r.w - hw, hud_r.y, hw, hud_r.h),
                15.0 * u,
                hero,
                0.36,
                true,
                [0.72, 0.0, 0.0, 0.0],
            );
        }
        canvas.outline(hud_r, 15.0 * u, 1.0, Rgba(255, 255, 255, 36));
        let mut htx = hud_r.x + 12.0 * u;
        if let Some(cov) = ctx.cover.as_deref() {
            let ch = hud_r.h - 12.0 * u;
            let cw = (ch * 0.76).max(30.0 * u);
            let cr = Rect::new(htx, hud_r.y + 6.0 * u, cw, ch);
            canvas.image_contain_rounded(cr, 6.0 * u, cov, 1.0);
            canvas.outline(cr, 6.0 * u, 1.0, Rgba(255, 255, 255, 38));
            htx += cw + 10.0 * u;
        } else {
            canvas.circle(
                (hud_r.x + 18.0 * u, hud_r.y + hud_r.h * 0.5),
                5.0 * u,
                Rgba::hex(0xf59e0b),
            );
            htx = hud_r.x + 32.0 * u;
        }
        let mut hud_right = hud_r.x + hud_r.w - 12.0 * u;
        if let Some(wm_img) = wm.as_deref()
            && hud_r.w >= 260.0 * u
        {
            let wm_h = 20.0 * u;
            let max_w = (hud_r.w * 0.28).min(86.0 * u);
            let est_w = (wm_h * wm_img.shape().clamp(1.2, 5.0)).min(max_w);
            let drawn = crate::style::draw_wordmark_badge(
                canvas,
                wm_img,
                hud_right - est_w,
                hud_r.y + (hud_r.h - wm_h) * 0.5,
                wm_h,
                max_w,
            );
            if drawn > 0.0 {
                hud_right -= drawn + 10.0 * u;
            }
        }
        let htw = (hud_right - htx).max(80.0 * u);
        let tfit = text.fit(&shown.game, 14.5 * u, Face::Bold, htw);
        text.draw(
            canvas,
            (htx, hud_r.y + hud_r.h * 0.42),
            &tfit,
            14.5 * u,
            Face::Bold,
            Rgba::hex(0xf8fafc),
        );
        let sub = format!("PAUSED  ·  {}", shown.about);
        let sfit = text.fit(&sub, 11.0 * u, Face::Regular, htw);
        text.draw(
            canvas,
            (htx, hud_r.y + hud_r.h * 0.76),
            &sfit,
            11.0 * u,
            Face::Regular,
            Rgba::hex(0x94a3b8),
        );
        canvas.push_region(
            forge_app::ui_inspect::UiRegionKind::TopBar,
            "deck_pause_hud",
            "Paused Game HUD",
            hud_r,
        );
    }

    let panel_bg = if is_folio {
        // Translucent frosted glass theater card (--glass: rgba(18,20,25,0.88) / rgba(248,246,240,0.92)).
        let alpha = if shown.see_through {
            206
        } else if light {
            234
        } else {
            224
        };
        if light { Rgba(248, 246, 240, alpha) } else { Rgba(18, 20, 25, alpha) }
    } else if shown.see_through {
        c.panel.alpha(224)
    } else if is_deck_blade {
        c.panel.alpha(242)
    } else {
        c.panel
    };
    if is_folio {
        let r = 16.0 * u;
        if canvas.is_gpu() {
            canvas.shadow(
                panel,
                r,
                22.0 * u,
                10.0 * u,
                Rgba(0, 0, 0, if light { 46 } else { 145 }),
            );
        }
        canvas.rounded(panel, r, panel_bg);
        canvas.outline(
            panel,
            r,
            1.0,
            if light { Rgba(25, 24, 22, 36) } else { Rgba(255, 255, 255, 34) },
        );
        // Subtle top glass specular rim.
        canvas.hairline_h(
            panel.x + r,
            panel.y + 1.0,
            (panel.w - r * 2.0).max(0.0),
            if light { Rgba(255, 255, 255, 190) } else { Rgba(255, 255, 255, 36) },
        );
    } else {
        crate::style::draw_surface(canvas, panel, theme, u, panel_bg, true);
    }
    canvas.push_region(
        forge_app::ui_inspect::UiRegionKind::GameMenu,
        if is_deck_blade {
            "deck_pause_blade"
        } else if is_folio {
            "folio_pause_theater"
        } else if is_kart {
            "kart_service_menu"
        } else {
            "pause_panel"
        },
        shown.page.title(),
        panel,
    );
    // Subtle edge-feathered Hero header wash inside the pause card when Main page is shown.
    if shown.page == Page::Main
        && let Some(hero) = ctx.hero.as_deref()
    {
        let hdr_rad = if is_folio { 16.0 * u } else { theme.sizes.panel_radius * u };
        let hero_h = (118.0 * u).min(panel.h * 0.34);
        canvas.image_feathered(
            Rect::new(panel.x + 1.0, panel.y + 1.0, (panel.w - 2.0).max(1.0), hero_h),
            hdr_rad,
            hero,
            if light { 0.18 } else { 0.34 },
            true,
            [0.0, 0.0, 0.0, 0.84],
        );
    }
    if theme.style == crate::theme::UiStyle::Forge01 {
        canvas.clip(panel);
        canvas.dot_grid(panel, (16.0 * u).max(12.0), Rgba(255, 255, 255, 14));
        canvas.unclip();
        canvas.fill(
            Rect::new(panel.x + 6.0 * u, panel.y, (panel.w - 12.0 * u).max(0.0), 2.5 * u),
            c.accent,
        );
    } else if theme.style == crate::theme::UiStyle::Kart {
        crate::style::draw_kart_stripe(
            canvas,
            Rect::new(panel.x + 8.0 * u, panel.y + 1.0, (panel.w - 16.0 * u).max(0.0), 3.0 * u),
        );
    }
    let inner = panel.inset(gap);

    // Header: optional Back pill + Page Title + Emulator Wordmark + Game Cover/Logo/Title
    let mut hx = inner.x;
    let y_title = inner.y + t.title.size * u;
    let mut y;
    if is_deck_blade && shown.page == Page::Main {
        text.draw(
            canvas,
            (inner.x, inner.y + 14.0 * u),
            crate::i18n::t("game_menu.paused_upper"),
            10.5 * u,
            Face::Bold,
            c.accent,
        );
        if let Some(wm_img) = wm.as_deref() {
            let wm_h = 20.0 * u;
            let max_w = (inner.w * 0.42).min(96.0 * u);
            let est_w = (wm_h * wm_img.shape().clamp(1.2, 5.0)).min(max_w);
            let _ = crate::style::draw_wordmark_badge(
                canvas,
                wm_img,
                inner.x + inner.w - est_w,
                inner.y - 1.0 * u,
                wm_h,
                max_w,
            );
        }
        if let Some(logo) = ctx.logo.as_deref() {
            draw_pause_logo(
                canvas,
                Rect::new(inner.x, inner.y + 24.0 * u, inner.w * 0.85, 36.0 * u),
                logo,
            );
            canvas.hairline_h(inner.x, inner.y + 66.0 * u, inner.w, c.high);
            y = inner.y + 78.0 * u;
        } else {
            let gfit = text.fit(&shown.game, 20.0 * u, Face::Bold, inner.w);
            text.draw(canvas, (inner.x, inner.y + 44.0 * u), &gfit, 20.0 * u, Face::Bold, c.text);
            canvas.hairline_h(inner.x, inner.y + 56.0 * u, inner.w, c.high);
            y = inner.y + 68.0 * u;
        }
    } else if is_folio && shown.page == Page::Main {
        text.draw(
            canvas,
            (inner.x, inner.y + 13.0 * u),
            crate::i18n::t("game_menu.paused_upper"),
            10.0 * u,
            Face::MonoBold,
            c.accent,
        );
        if let Some(wm_img) = wm.as_deref() {
            let wm_h = 22.0 * u;
            let max_w = (inner.w * 0.34).min(104.0 * u);
            let est_w = (wm_h * wm_img.shape().clamp(1.2, 5.0)).min(max_w);
            let _ = crate::style::draw_wordmark_badge(
                canvas,
                wm_img,
                inner.x + inner.w - est_w,
                inner.y - 1.0 * u,
                wm_h,
                max_w,
            );
        }
        let body_y = inner.y + 24.0 * u;
        let mut tx = inner.x;
        let mut tw = inner.w;
        let cov_h = 58.0 * u;
        if let Some(cov) = ctx.cover.as_deref() {
            let cw = 44.0 * u;
            let cr = Rect::new(inner.x, body_y, cw, cov_h);
            canvas.image_contain_rounded(cr, 6.0 * u, cov, 1.0);
            canvas.outline(cr, 6.0 * u, 1.0, c.high.alpha(180));
            tx += cw + 14.0 * u;
            tw = (inner.w - cw - 14.0 * u).max(120.0 * u);
        }
        if let Some(logo) = ctx.logo.as_deref() {
            draw_pause_logo(canvas, Rect::new(tx, body_y, tw.min(280.0 * u), 36.0 * u), logo);
        } else {
            let gfit = text.fit(&shown.game, 23.0 * u, Face::SerifBold, tw);
            text.draw(canvas, (tx, body_y + 24.0 * u), &gfit, 23.0 * u, Face::SerifBold, c.text);
        }
        let about_colour = if shown.stopped { c.danger } else { c.dim };
        let about = text.fit(&shown.about, 11.5 * u, Face::Mono, tw);
        text.draw(
            canvas,
            (tx, body_y + if ctx.logo.is_some() { 51.0 * u } else { 44.0 * u }),
            &about,
            11.5 * u,
            Face::Mono,
            about_colour,
        );
        let div_y = body_y + if ctx.cover.is_some() { cov_h + 10.0 * u } else { 56.0 * u };
        canvas.hairline_h(inner.x, div_y, inner.w, c.high.alpha(160));
        y = div_y + 10.0 * u;
    } else if is_kart && shown.page == Page::Main {
        let kart_hdr = format!(
            "{} // {}",
            crate::i18n::t("game_menu.service_menu"),
            crate::i18n::t("game_menu.paused_upper")
        );
        text.draw(
            canvas,
            (inner.x, inner.y + 13.0 * u),
            &kart_hdr,
            10.0 * u,
            Face::MonoBold,
            crate::style::kart_gold_ink(c.background),
        );
        if let Some(wm_img) = wm.as_deref() {
            let wm_h = 20.0 * u;
            let max_w = (inner.w * 0.36).min(96.0 * u);
            let est_w = (wm_h * wm_img.shape().clamp(1.2, 5.0)).min(max_w);
            let _ = crate::style::draw_wordmark_badge(
                canvas,
                wm_img,
                inner.x + inner.w - est_w,
                inner.y - 1.0 * u,
                wm_h,
                max_w,
            );
        }
        let body_y = inner.y + 24.0 * u;
        let mut tx = inner.x;
        let mut tw = inner.w;
        let cov_h = 56.0 * u;
        if let Some(cov) = ctx.cover.as_deref() {
            let cw = 42.0 * u;
            let cr = Rect::new(inner.x, body_y, cw, cov_h);
            canvas.image_contain_rounded(cr, 5.0 * u, cov, 1.0);
            canvas.outline(cr, 5.0 * u, 1.4 * u, crate::style::kart_gold(c.background));
            tx += cw + 12.0 * u;
            tw = (inner.w - cw - 12.0 * u).max(120.0 * u);
        }
        if let Some(logo) = ctx.logo.as_deref() {
            draw_pause_logo(canvas, Rect::new(tx, body_y, tw.min(260.0 * u), 34.0 * u), logo);
        } else {
            let gfit = text.fit(&shown.game, 20.5 * u, Face::Bold, tw);
            text.draw(canvas, (tx, body_y + 22.0 * u), &gfit, 20.5 * u, Face::Bold, c.text);
        }
        let about_colour = if shown.stopped { c.danger } else { c.dim };
        let about = text.fit(&shown.about, 11.0 * u, Face::Mono, tw);
        text.draw(
            canvas,
            (tx, body_y + if ctx.logo.is_some() { 49.0 * u } else { 42.0 * u }),
            &about,
            11.0 * u,
            Face::Mono,
            about_colour,
        );
        let div_y = body_y + if ctx.cover.is_some() { cov_h + 10.0 * u } else { 54.0 * u };
        canvas.hairline_h(inner.x, div_y, inner.w, c.high);
        y = div_y + 10.0 * u;
    } else {
        if shown.page != Page::Main {
            let back_txt = format!("< {}", crate::i18n::t("common.back"));
            let back_w = (text.width(&back_txt, 13.5 * u, Face::Bold) + 22.0 * u).max(72.0 * u);
            let back_r = Rect::new(hx, inner.y + 2.0 * u, back_w, 32.0 * u);
            canvas.rounded(back_r, 8.0 * u, c.raised);
            if is_folio {
                canvas.outline(back_r, 8.0 * u, 1.0, c.high);
            }
            text.draw_centred(
                canvas,
                (back_r.x + back_r.w / 2.0, back_r.y + 21.0 * u),
                &back_txt,
                13.5 * u,
                Face::Bold,
                c.text,
            );
            hits.push((back_r, MenuHit::Back));
            hx += back_w + 12.0 * u;
        }
        let page_face = if is_folio { Face::SerifBold } else { t.title.face };
        text.draw(canvas, (hx, y_title), shown.page.title(), t.title.size * u, page_face, c.text);

        let mut right_edge = inner.x + inner.w;
        if let Some(wm_img) = wm.as_deref()
            && inner.w >= 460.0 * u
        {
            let wm_h = 20.0 * u;
            let max_w = 88.0 * u;
            let est_w = (wm_h * wm_img.shape().clamp(1.2, 5.0)).min(max_w);
            let drawn = crate::style::draw_wordmark_badge(
                canvas,
                wm_img,
                right_edge - est_w,
                inner.y + 6.0 * u,
                wm_h,
                max_w,
            );
            if drawn > 0.0 {
                right_edge -= drawn + 10.0 * u;
            }
        }
        let game = text.fit(&shown.game, t.heading.size * u, t.heading.face, inner.w * 0.38);
        let game_w = text.width(&game, t.heading.size * u, t.heading.face);
        let at = (right_edge - game_w, y_title);
        text.draw(canvas, at, &game, t.heading.size * u, t.heading.face, c.dim);

        y = y_title + t.detail.size * u + gap * 0.55;
        let about_colour = if shown.stopped { c.danger } else { c.dim };
        let about = text.fit(&shown.about, t.detail.size * u, t.detail.face, inner.w);
        text.draw(canvas, (inner.x, y), &about, t.detail.size * u, t.detail.face, about_colour);
        y += gap * 0.85;
    }

    // Slot usage summary + controller action hints on Save States page
    if shown.page.has_slots() {
        let used = shown.slots.iter().filter(|s| s.used).count();
        let summary = crate::i18n::tf(
            "game_menu.slots_of_used",
            &[("used", &used.to_string()), ("total", &shown.slots.len().to_string())],
        );
        text.draw(canvas, (inner.x, y + 14.0 * u), &summary, 13.5 * u, Face::Regular, c.dim);
        let (south_lbl, north_lbl, west_lbl, _) = pad_button_labels(live_pads);
        let legend_items = [
            (prompt::A, format!("{south_lbl} {}", crate::i18n::t("game_menu.save"))),
            (prompt::Y, format!("{north_lbl} {}", crate::i18n::t("game_menu.load"))),
            (prompt::X, format!("{west_lbl} {}", crate::i18n::t("game_menu.delete"))),
        ];
        let mut rx = inner.x + inner.w;
        for (glyph, lbl) in legend_items.iter().rev() {
            let lw = text.width(lbl, 12.5 * u, Face::Bold);
            let gw = text.width(glyph, 14.5 * u, Face::Prompts);
            rx -= lw;
            text.draw(canvas, (rx, y + 14.0 * u), lbl, 12.5 * u, Face::Bold, c.text);
            rx -= gw + 4.0 * u;
            text.draw(canvas, (rx, y + 15.0 * u), glyph, 14.5 * u, Face::Prompts, c.accent);
            rx -= 16.0 * u;
        }
        y += 24.0 * u;
    }

    let bottom = s.bottom_bar * u;
    let avail_h = (inner.y + inner.h - bottom - y).max(80.0 * u);
    let show_shortcuts = matches!(shown.page, Page::Main | Page::Settings(_))
        && !shown.shortcuts.is_empty()
        && avail_h >= 280.0 * u;
    let shortcut_h = if show_shortcuts { 32.0 * u } else { 0.0 };
    let body = Rect::new(inner.x, y, inner.w, (avail_h - shortcut_h).max(80.0 * u));

    if shown.page.has_slots() {
        draw_slots(canvas, theme, text, shown, pictures, live_pads, body, hits);
    } else if shown.page == Page::Controls
        && let Some(ed) = ctrl_editor
    {
        let mut chits = Vec::new();
        controllers_view::draw_scoped(
            canvas, text, theme, u, body, live_pads, ed, ctrl_art, &mut chits,
        );
        for (r, h) in chits {
            hits.push((r, MenuHit::Ctrl(h)));
        }
    } else {
        draw_rows(canvas, theme, text, shown, body, hits);
    }

    if show_shortcuts {
        let sbar = Rect::new(inner.x, body.y + body.h + 4.0 * u, inner.w, 24.0 * u);
        canvas.rounded(sbar, 6.0 * u, c.raised.alpha(160));
        let line_txt: String = shown
            .shortcuts
            .iter()
            .take(4)
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join("    |    ");
        let fit = text.fit(&line_txt, 11.5 * u, Face::Regular, sbar.w - 16.0 * u);
        text.draw_centred(
            canvas,
            (sbar.x + sbar.w / 2.0, sbar.y + sbar.h * 0.68),
            &fit,
            11.5 * u,
            Face::Regular,
            c.dim,
        );
    }

    // Bottom status / hint line
    let line = inner.y + inner.h - bottom / 2.0 + t.hint.size * u / 3.0;
    let (words, colour) =
        if shown.said.is_empty() { (&shown.hint, c.dim) } else { (&shown.said, c.accent) };
    let words = text.fit(words, t.hint.size * u, t.hint.face, inner.w);
    text.draw(canvas, (inner.x, line), &words, t.hint.size * u, t.hint.face, colour);

    if let Some((ask, yes)) = shown.asking {
        hits.clear();
        for (r, idx) in draw_question(canvas, theme, text, ask, yes) {
            hits.push((r, MenuHit::Item(idx)));
        }
    }
}

/// The rows of a page, as many as fit around the chosen one.
fn draw_rows(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    area: Rect,
    hits: &mut Vec<(Rect, MenuHit)>,
) {
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let u = theme.unit(canvas.size());
    let row_h = s.row * u;
    let pins = pinned(shown.page, &shown.rows);
    let pins = if pins > 0 && area.h >= row_h * 2.0 { pins } else { 0 };
    let area = if pins > 0 {
        // Resume and Quit stay above the rows, whichever of them is chosen.
        let group = Rect::new(area.x, area.y, area.w, row_h - 4.0 * u);
        draw_pinned(canvas, theme, text, shown, group, hits);
        let below = row_h + 6.0 * u;
        Rect::new(area.x, area.y + below, area.w, area.h - below)
    } else {
        area
    };
    let fits = ((area.h / row_h).floor() as usize).max(1);
    let listed = shown.rows.len() - pins;
    let first =
        shown.chosen.saturating_sub(pins).saturating_sub(fits - 1).min(listed.saturating_sub(fits));
    canvas.clip(Rect::new(area.x - 4.0 * u, area.y - 4.0 * u, area.w + 8.0 * u, area.h + 8.0 * u));
    let is_deck = theme.style == crate::theme::UiStyle::Deck;
    let is_folio = theme.style == crate::theme::UiStyle::Folio;
    let is_kart = theme.style == crate::theme::UiStyle::Kart;
    let styled_rows = is_deck || is_folio || is_kart;
    for (line, row) in shown.rows.iter().enumerate().skip(pins + first).take(fits) {
        let place = Rect::new(area.x, area.y + (line - pins - first) as f32 * row_h, area.w, row_h);
        let r = Rect::new(place.x, place.y, place.w, place.h - 4.0 * u);
        let chosen = line == shown.chosen;
        let is_resume = styled_rows && row.does == Does::Resume;
        let is_danger = styled_rows && matches!(row.does, Does::Ask(Ask::Quit));
        let is_restart = row.does == Does::ApplyRestart;
        let warn_fill = Rgba::hex(0xd99b26);
        let warn_ink = crate::style::warn_ink(c.background);
        let rr = if is_kart {
            6.0 * u
        } else if is_folio {
            8.0 * u
        } else {
            12.0 * u
        };
        if is_resume {
            canvas.rounded(r, rr, c.accent);
            if chosen {
                crate::style::draw_focus_ring(canvas, r, rr, c.accent, theme, u);
            }
        } else if is_danger {
            canvas.rounded(r, rr, if chosen { c.danger.alpha(64) } else { c.danger.alpha(28) });
            canvas.outline(
                r,
                rr,
                if chosen { 2.0 * u } else { 1.0 * u },
                if chosen { c.danger } else { c.danger.alpha(110) },
            );
        } else if is_restart {
            let cr = if styled_rows { rr } else { s.radius * u };
            canvas.rounded(r, cr, if chosen { warn_fill.alpha(64) } else { warn_fill.alpha(34) });
            canvas.outline(r, cr, if chosen { 2.0 * u } else { 1.5 * u }, warn_fill);
            if chosen {
                if styled_rows {
                    crate::style::draw_focus_ring(canvas, r, cr, warn_fill, theme, u);
                }
                let bar = Rect::new(
                    r.x,
                    r.y + 10.0 * u,
                    if is_folio { 3.0 * u } else { 4.0 * u },
                    r.h - 20.0 * u,
                );
                canvas.rounded(bar, 2.0 * u, warn_fill);
            }
        } else if chosen {
            let cr = if is_folio { 8.0 * u } else { s.radius * u };
            canvas.rounded(r, cr, c.raised);
            if styled_rows {
                crate::style::draw_focus_ring(canvas, r, cr, c.accent, theme, u);
            }
            let bar = Rect::new(
                r.x,
                r.y + 10.0 * u,
                if is_folio { 3.0 * u } else { 4.0 * u },
                r.h - 20.0 * u,
            );
            canvas.rounded(bar, 2.0 * u, c.accent);
        } else if is_folio {
            canvas.hairline_h(
                r.x + 12.0 * u,
                r.y + r.h + 1.0,
                (r.w - 24.0 * u).max(0.0),
                c.high.alpha(80),
            );
        }
        if let Some(colour) = row.colour {
            // A seat's player colour, chosen or not.
            let bar = Rect::new(r.x, r.y + 8.0 * u, 5.0 * u, r.h - 16.0 * u);
            canvas.rounded(bar, 2.5 * u, colour);
        }
        let left = r.x + 18.0 * u;
        let logo = (row.does == Does::OpenSelkies).then(crate::style::selkies_logo).flatten();
        let value_w = if let Some(logo) = &logo {
            let side = r.h * 0.7;
            draw_pause_logo(
                canvas,
                Rect::new(
                    r.x + r.w - 18.0 * u - side * logo.shape(),
                    r.y + r.h * 0.15,
                    side * logo.shape(),
                    side,
                ),
                logo,
            );
            side * logo.shape() + 12.0 * u
        } else if row.value.is_empty() {
            0.0
        } else if is_restart {
            (text.width(&row.value, 12.5 * u, Face::Bold) + 28.0 * u).max(120.0 * u).min(r.w * 0.42)
        } else {
            text.width(&row.value, t.row.size * u, t.button.face).min(r.w * 0.42)
        };
        let track = row.slide.map(|slide| {
            let end = r.x + r.w - 18.0 * u - text.width("100%", t.row.size * u, t.button.face);
            let w = (r.w * 0.36).min(340.0 * u);
            (slide, Rect::new(end - 16.0 * u - w, r.y, w, r.h))
        });
        let value_w = track.map_or(value_w, |(_, track)| r.x + r.w - 18.0 * u - track.x);
        let label_w = (r.w - 36.0 * u - value_w - 12.0 * u).max(60.0 * u);
        let (label_y, detail_y) = if row.detail.is_empty() {
            (r.y + r.h / 2.0 + t.row.size * u / 3.0, 0.0)
        } else {
            (r.y + r.h * 0.44, r.y + r.h * 0.44 + t.detail.size * u * 1.2)
        };
        let label_col = if is_resume {
            c.on_accent
        } else if is_danger {
            c.danger
        } else if is_restart {
            warn_ink
        } else {
            c.text
        };
        let detail_col = if is_resume { c.on_accent.alpha(210) } else { c.dim };
        let label = text.fit(&row.label, t.row.size * u, t.row.face, label_w);
        text.draw(canvas, (left, label_y), &label, t.row.size * u, t.row.face, label_col);
        if !row.detail.is_empty() {
            let detail = text.fit(&row.detail, t.detail.size * u, t.detail.face, label_w);
            text.draw(
                canvas,
                (left, detail_y),
                &detail,
                t.detail.size * u,
                t.detail.face,
                detail_col,
            );
        }
        if !row.value.is_empty() {
            if is_restart {
                let btn_h = (r.h - 14.0 * u).max(26.0 * u);
                let btn = Rect::new(
                    r.x + r.w - value_w - 10.0 * u,
                    r.y + (r.h - btn_h) * 0.5,
                    value_w,
                    btn_h,
                );
                canvas.rounded(btn, 7.0 * u, warn_fill);
                let vfit =
                    text.fit(&row.value, 12.5 * u, Face::Bold, (btn.w - 12.0 * u).max(40.0 * u));
                text.draw_centred(
                    canvas,
                    (btn.x + btn.w * 0.5, btn.y + btn.h * 0.5 + 4.5 * u),
                    &vfit,
                    12.5 * u,
                    Face::Bold,
                    Rgba::hex(0x0b1017),
                );
            } else {
                let value = text.fit(&row.value, t.row.size * u, t.button.face, r.w * 0.42);
                let w = text.width(&value, t.row.size * u, t.button.face);
                let colour = if matches!(
                    row.does,
                    Does::Setting(_) | Does::StreamSetting(_) | Does::CycleProfile(_)
                ) {
                    c.accent
                } else {
                    c.dim
                };
                let mid = r.y + r.h / 2.0 + t.row.size * u / 3.0;
                let y = if track.is_some() { mid } else { label_y };
                let at = (r.x + r.w - 18.0 * u - w, y);
                text.draw(canvas, at, &value, t.row.size * u, t.button.face, colour);
            }
        }
        hits.push((r, MenuHit::Item(line)));
        if let Some((slide, track)) = track {
            crate::style::draw_slider(canvas, track, slide.at(), chosen, theme, u);
            hits.push((track, MenuHit::Slide(line)));
        }
    }
    canvas.unclip();
}

/// The first page's pinned button group: Resume, filled with the accent, and Quit (End Room or
/// Leave Room in a room) beside it in the danger colour, each pointing at its row.
fn draw_pinned(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    group: Rect,
    hits: &mut Vec<(Rect, MenuHit)>,
) {
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let u = theme.unit(canvas.size());
    let radius = match theme.style {
        crate::theme::UiStyle::Kart => 6.0 * u,
        crate::theme::UiStyle::Folio => 8.0 * u,
        crate::theme::UiStyle::Deck => 12.0 * u,
        crate::theme::UiStyle::Forge01 => s.radius * u,
    };
    let gap = 8.0 * u;
    let resume_w = ((group.w - gap) * 0.58).round();
    let places = [
        Rect::new(group.x, group.y, resume_w, group.h),
        Rect::new(group.x + resume_w + gap, group.y, group.w - resume_w - gap, group.h),
    ];
    let size = t.row.size * u;
    for (at, r) in places.into_iter().enumerate() {
        let Some(row) = shown.rows.get(at) else { continue };
        let chosen = shown.chosen == at;
        let (icon, ink) = if row.does == Does::Resume {
            if chosen {
                canvas.rounded(r, radius, c.accent);
                canvas.outline(r, radius, (2.0 * u).max(1.5), c.on_accent.alpha(220));
                crate::style::draw_focus_ring(
                    canvas,
                    Rect::new(r.x - 2.0 * u, r.y - 2.0 * u, r.w + 4.0 * u, r.h + 4.0 * u),
                    radius + 2.0 * u,
                    c.accent,
                    theme,
                    u,
                );
                (ui::PLAY, c.on_accent)
            } else {
                canvas.rounded(r, radius, c.accent.alpha(42));
                canvas.outline(r, radius, 1.0 * u, c.accent.alpha(140));
                (ui::PLAY, c.accent)
            }
        } else {
            canvas.rounded(r, radius, if chosen { c.danger.alpha(64) } else { c.danger.alpha(28) });
            if chosen {
                crate::style::draw_focus_ring(canvas, r, radius, c.danger, theme, u);
            } else {
                canvas.outline(r, radius, 1.0 * u, c.danger.alpha(110));
            }
            (ui::CLOSE, c.danger)
        };
        let icon_w = text.width(icon, size, Face::Icons);
        let label = text.fit(&row.label, size, t.row.face, (r.w - icon_w - 32.0 * u).max(40.0 * u));
        let label_w = text.width(&label, size, t.row.face);
        let x = r.x + (r.w - icon_w - 8.0 * u - label_w) / 2.0;
        let y = r.y + r.h / 2.0 + size / 3.0;
        text.draw(canvas, (x, y + 1.0 * u), icon, size, Face::Icons, ink);
        text.draw(canvas, (x + icon_w + 8.0 * u, y), &label, size, t.row.face, ink);
        hits.push((r, MenuHit::Item(at)));
    }
}

/// Returns face button names (`south`, `north`, `west`, `east`) tailored to the plugged-in gamepad.
fn pad_button_labels(
    pads: &[PadSnapshot],
) -> (&'static str, &'static str, &'static str, &'static str) {
    let Some(name) = pads.first().map(|p| p.name.to_ascii_lowercase()) else {
        return ("A", "Y", "X", "B");
    };
    if name.contains("dualshock")
        || name.contains("dualsense")
        || name.contains("playstation")
        || name.contains("sony")
        || name.contains("ps4")
        || name.contains("ps5")
    {
        ("Cross", "Triangle", "Square", "Circle")
    } else if name.contains("nintendo") || name.contains("switch") || name.contains("joy-con") {
        ("B", "X", "Y", "A")
    } else {
        ("A", "Y", "X", "B")
    }
}

/// The ten slots, each with its thumbnail, timestamp, and direct Save / Load / Delete buttons
/// showing PromptFont controller button indicators on the active slot.
#[allow(clippy::too_many_arguments)]
fn draw_slots(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    text: &mut Text,
    shown: &Shown,
    pictures: &[Option<Image>],
    live_pads: &[PadSnapshot],
    area: Rect,
    hits: &mut Vec<(Rect, MenuHit)>,
) {
    let _ = live_pads;
    let (c, t, s) = (&theme.colours, &theme.types, &theme.sizes);
    let u = theme.unit(canvas.size());
    let columns = theme.places.slots.max(1);
    let rows = shown.slots.len().div_ceil(columns).max(1);
    let gap = s.gap * u * 0.75;
    let cell_w = (area.w - gap * (columns - 1) as f32) / columns as f32;
    let footer_h = 54.0 * u;
    let cell_h = ((area.h - gap * (rows - 1) as f32) / rows as f32).min(cell_w * 0.72 + footer_h);
    let picture_h = (cell_h - footer_h).max(28.0 * u);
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
                text.draw_centred(
                    canvas,
                    middle,
                    crate::i18n::t("common.empty"),
                    t.detail.size * u,
                    t.detail.face,
                    c.dim,
                );
            }
        }
        let name = crate::i18n::tf("game_menu.slot_n", &[("n", &slot.slot.to_string())]);
        let line = cell.y + picture_h + 15.0 * u;
        let x = cell.x + 8.0 * u;
        text.draw(canvas, (x, line), &name, 12.5 * u, Face::Bold, c.text);
        let status = if slot.used { slot.when.as_str() } else { crate::i18n::t("common.empty") };
        let sw = text.width(status, 11.0 * u, Face::Regular);
        let sfit = text.fit(status, 11.0 * u, Face::Regular, (cell.w - 64.0 * u).max(20.0 * u));
        text.draw(
            canvas,
            (cell.x + cell.w - 8.0 * u - sw.min((cell.w - 64.0 * u).max(20.0 * u)), line),
            &sfit,
            11.0 * u,
            Face::Regular,
            c.dim,
        );

        // Direct Save, Load, and Delete action buttons inside the slot card.
        let btn_h = 24.0 * u;
        let btn_y = cell.y + cell.h - btn_h - 6.0 * u;
        let btn_gap = 5.0 * u;
        let del_w = if slot.used { 24.0 * u } else { 0.0 };
        let avail_w = cell.w - 16.0 * u - if slot.used { del_w + btn_gap } else { 0.0 };
        let save_w = ((avail_w - btn_gap) / 2.0).max(28.0 * u);
        let load_w = save_w;

        // Upper thumbnail/header area selects the slot without overlapping action buttons.
        let select_r = Rect::new(cell.x, cell.y, cell.w, (btn_y - 2.0 * u - cell.y).max(20.0 * u));
        hits.push((select_r, MenuHit::Item(n)));

        let draw_btn_with_glyph = |canvas: &mut Canvas<'_>,
                                   text: &mut Text,
                                   r: Rect,
                                   glyph: Option<&str>,
                                   label: &str,
                                   fg: Rgba| {
            let ty = r.y + r.h * 0.68;
            if let Some(g) = glyph {
                let gw = text.width(g, 12.5 * u, Face::Prompts);
                let lw = text.width(label, 11.0 * u, Face::Bold);
                let total = gw + 3.0 * u + lw;
                if total <= r.w - 4.0 * u {
                    let sx = r.x + (r.w - total) / 2.0;
                    text.draw(canvas, (sx, ty + 0.5 * u), g, 12.5 * u, Face::Prompts, fg);
                    text.draw(canvas, (sx + gw + 3.0 * u, ty), label, 11.0 * u, Face::Bold, fg);
                    return;
                }
            }
            text.draw_centred(canvas, (r.x + r.w / 2.0, ty), label, 11.5 * u, Face::Bold, fg);
        };

        let save_r = Rect::new(x, btn_y, save_w, btn_h);
        canvas.rounded(save_r, 6.0 * u, c.accent);
        draw_btn_with_glyph(
            canvas,
            text,
            save_r,
            chosen.then_some(prompt::A),
            crate::i18n::t("game_menu.save"),
            c.on_accent,
        );
        hits.push((save_r, MenuHit::SlotSave(slot.slot)));

        let load_r = Rect::new(save_r.x + save_w + btn_gap, btn_y, load_w, btn_h);
        let load_bg = if slot.used { c.panel } else { c.panel.alpha(110) };
        let load_fg = if slot.used { c.text } else { c.dim.alpha(120) };
        canvas.rounded(load_r, 6.0 * u, load_bg);
        if slot.used {
            canvas.outline(load_r, 6.0 * u, 1.0 * u, c.accent.alpha(140));
            hits.push((load_r, MenuHit::SlotLoad(slot.slot)));
        }
        draw_btn_with_glyph(
            canvas,
            text,
            load_r,
            (chosen && slot.used).then_some(prompt::Y),
            crate::i18n::t("game_menu.load"),
            load_fg,
        );

        if slot.used {
            let del_r = Rect::new(load_r.x + load_w + btn_gap, btn_y, del_w, btn_h);
            canvas.rounded(del_r, 6.0 * u, c.danger.alpha(45));
            let (dg, df) = if chosen { (prompt::X, Face::Prompts) } else { ("x", Face::Bold) };
            text.draw_centred(
                canvas,
                (del_r.x + del_r.w / 2.0, del_r.y + del_r.h * 0.70),
                dg,
                12.5 * u,
                df,
                c.danger,
            );
            hits.push((del_r, MenuHit::SlotDelete(slot.slot)));
        }

        if chosen {
            if matches!(
                theme.style,
                crate::theme::UiStyle::Deck
                    | crate::theme::UiStyle::Folio
                    | crate::theme::UiStyle::Kart
            ) {
                crate::style::draw_focus_ring(canvas, cell, s.radius * u, c.accent, theme, u);
            } else {
                canvas.outline(cell, s.radius * u, s.line * u * 1.5, c.accent);
            }
        }
    }
}

/// A confirmation / choice dialog over everything.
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
    let q = ask.question();
    let q_face =
        if theme.style == crate::theme::UiStyle::Folio { Face::SerifBold } else { t.heading.face };
    // As wide as what it says, within bounds.
    let asks = text.width(&q, t.heading.size * u, q_face) + 56.0 * u;
    let w = asks.clamp(340.0 * u, 480.0 * u).min(size.0 - 32.0 * u);
    let lines = text.wrap(&q, t.heading.size * u, q_face, w - 40.0 * u, 3);
    let line_h = t.heading.size * u * 1.3;
    let h = 130.0 * u + line_h * (lines.len().max(1) - 1) as f32;
    let dialog = Rect::new((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h);
    canvas.rounded(dialog, s.panel_radius * u, c.panel);
    canvas.outline(dialog, s.panel_radius * u, s.line * u, c.high);
    let middle = dialog.x + w / 2.0;
    for (i, line) in lines.iter().enumerate() {
        let at = (middle, dialog.y + 42.0 * u + line_h * i as f32);
        text.draw_centred(canvas, at, line, t.heading.size * u, q_face, c.text);
    }
    let (left_lbl, right_lbl) = ask.buttons();
    let bw = ((w - 52.0 * u) / 2.0).clamp(100.0 * u, 210.0 * u);
    let bh = 42.0 * u;
    let mut hits = Vec::new();
    for (n, label) in [left_lbl, right_lbl].into_iter().enumerate() {
        let x = middle + if n == 0 { -bw - 6.0 * u } else { 6.0 * u };
        let r = Rect::new(x, dialog.y + h - bh - 20.0 * u, bw, bh);
        let chosen = (n == 1) == yes;
        let (back, front): (Rgba, Rgba) =
            if chosen { (c.accent, c.on_accent) } else { (c.raised, c.text) };
        canvas.rounded(r, s.radius * u, back);
        if chosen
            && matches!(
                theme.style,
                crate::theme::UiStyle::Deck
                    | crate::theme::UiStyle::Folio
                    | crate::theme::UiStyle::Kart
            )
        {
            crate::style::draw_focus_ring(canvas, r, s.radius * u, c.accent, theme, u);
        }
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0 + t.button.size * u / 3.0);
        let fitted = text.fit(label, t.button.size * u, t.button.face, r.w - 14.0 * u);
        text.draw_centred(canvas, at, &fitted, t.button.size * u, t.button.face, front);
        hits.push((r, n));
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game that runs elsewhere, which does as it is told.
    struct Far(forge_app::session::Session);

    impl Control for Far {
        fn session(&self) -> &forge_app::session::Session {
            &self.0
        }
        fn session_mut(&mut self) -> &mut forge_app::session::Session {
            &mut self.0
        }
        fn has_app_settings(&self) -> bool {
            true
        }
        fn paused(&self) -> bool {
            true
        }
        fn frame(&self) -> u64 {
            0
        }
        fn slot(&self) -> usize {
            0
        }
        fn pause(&mut self, _: bool) {}
        fn set(&mut self, setting: usize, value: i32) {
            self.0.set(setting, value);
        }
        fn save_state(&mut self, _: &Target) -> Result<(), String> {
            Ok(())
        }
        fn load_state(&mut self, _: &Target) -> Result<bool, String> {
            Ok(false)
        }
        fn reset(&mut self, _: bool) -> Result<forge_app::session::ResetHow, String> {
            Ok(forge_app::session::ResetHow::Power)
        }
        fn picture(&self) -> ((u32, u32), Vec<u8>) {
            ((0, 0), Vec::new())
        }
        fn quit(&mut self) {}
    }

    #[test]
    fn what_is_chosen_in_the_menu_is_there_the_next_time_the_game_starts() {
        let home = tempfile::tempdir().expect("a folder");
        let hello = serde_json::json!({
            "emulator": {"name": "menuemu", "version": "1", "files": ["bin"]},
            "buttons": [],
            "settings": [{"id": "ntsc_filter", "name": "Video filter", "owner": "core",
                "kind": "choice", "choices": ["Off", "Colors"], "default": "Off"}],
        });
        let game = forge_app::mirror::Game { id: "0123456789".into(), ..Default::default() };
        let session = forge_app::mirror::open(&hello, &game, &[]).expect("a session");
        let emulator = session.emulator();
        let mut game = Far(session);
        let mut menu = InGame::new();
        menu.set_context(MenuContext {
            frontend_data: home.path().into(),
            game_name: Some("A Game".into()),
            ..MenuContext::default()
        });
        menu.open(&mut game);
        let video = Page::Settings(SettingCategory::Video);
        let rows = menu.rows(video, &game);
        let labels: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
        assert!(labels.contains(&"Aspect") && labels.contains(&"Video filter"), "{labels:?}");
        let filter = rows.iter().find(|r| r.label == "Video filter").expect("the filter");
        let Does::Setting(index) = filter.does else { panic!("it is a setting") };
        menu.step(&mut game, index, true, true);

        let launch = |menu: &InGame| {
            let profile = menu.profile_of(&game);
            core_settings::resolve_launch_settings(emulator, None, &profile)
        };
        assert_eq!(launch(&menu), [(index, 1)]);
        // One that an older menu kept by its label is found too.
        let mut store = core_settings::CoreProfileStore::default();
        store.set_game_setting_override("a-game", "A Game", "Video filter", "Colors");
        store.save(home.path(), "menuemu").expect("kept");
        let mut menu = InGame::new();
        menu.set_context(MenuContext {
            frontend_data: home.path().into(),
            game_name: Some("A Game".into()),
            ..MenuContext::default()
        });
        assert_eq!(launch(&menu), [(index, 1)]);
    }

    #[test]
    fn the_touch_controls_of_a_system_with_several_controllers_are_chosen_and_drawn() {
        let home = tempfile::tempdir().expect("a folder");
        let hello = serde_json::json!({"emulator": {"name": "ps1emu", "version": "1"}});
        let game = forge_app::mirror::Game { id: "0123456789".into(), ..Default::default() };
        let mut game = Far(forge_app::mirror::open(&hello, &game, &[]).expect("a session"));
        let mut menu = InGame::new();
        let context = || MenuContext {
            frontend_data: home.path().into(),
            game_name: Some("A Game".into()),
            android: true,
            ..MenuContext::default()
        };
        menu.set_context(context());
        menu.open(&mut game);
        menu.open_page(Page::Controls, &game);
        menu.mobile_ctrl_tab = MobileCtrlTab::Touch;
        let mut frame = forge_app::ui_gpu::UiFrame::default();
        frame.begin((1080, 2400), 1);
        assert!(menu.draw_gpu(&mut frame, &game));
        let (choice, _) = (menu.hits.iter())
            .find(|(_, hit)| matches!(hit, MenuHit::TouchPad(_)))
            .expect("the choice is on the page");
        let middle = (choice.x + choice.w / 2.0, choice.y + choice.h / 2.0);
        for says in ["Digital Pad", "DualShock"] {
            menu.point((middle.0.into(), middle.1.into()), Point::Click, &mut game);
            let layout = menu.touch_layout.as_ref().expect("a layout");
            assert_eq!(layout.choice_label(), says);
        }

        // Over the game, on a GPU too.
        menu.touch_fullscreen = true;
        frame.begin((1080, 2400), 1);
        assert!(menu.draw_gpu(&mut frame, &game));

        let mut menu = InGame::new();
        menu.set_context(context());
        let profile = menu.profile_of(&game);
        let kept = core_settings::resolve_launch_touch(&profile, home.path(), "psx");
        assert_eq!(kept.choice_label(), "DualShock");
    }

    /// A game whose core has these settings besides the app's own.
    fn far_with(settings: serde_json::Value) -> Far {
        let mut all = vec![serde_json::json!({
            "id": "volume", "name": "Volume", "owner": "app", "kind": "range",
            "min": 0, "max": 100, "step": 5, "unit": "%", "default": 100,
        })];
        all.extend(settings.as_array().cloned().unwrap_or_default());
        // Each is a build of its own, as what a build says is kept.
        let build = serde_json::json!(all).to_string().len().to_string();
        let hello = serde_json::json!({
            "emulator": {"name": "nesemu", "version": build, "commit": null, "files": ["nes"]},
            "buttons": [{"name": "up", "pad": "up"}, {"name": "a", "pad": "east"}],
            "settings": all,
        });
        let game = forge_app::mirror::Game {
            id: "ab".repeat(20),
            title: "A Game".into(),
            frame_rate: 60.0,
            changes_discs: false,
        };
        Far(forge_app::mirror::open(&hello, &game, &[]).expect("it opens"))
    }

    #[test]
    fn the_first_page_of_every_theme_has_the_volume_as_a_slider() {
        let root = std::env::temp_dir().join(format!("emuforge-volume-{}", std::process::id()));
        let volume = |game: &Far| {
            game.session().settings().iter().find(|s| s.id == VOLUME).expect("there is one").value
        };
        let mobile = |mobile_mode| MenuContext {
            frontend_data: root.clone(),
            mobile_mode,
            ..MenuContext::default()
        };
        for style in crate::theme::UiStyle::ALL {
            for (size, phone) in [
                ((1280, 720), false),
                ((412, 915), true),
                ((915, 412), true),
                ((1920, 1080), false),
            ] {
                let _ = std::fs::remove_dir_all(&root);
                let what = format!("{style:?} {size:?}");
                let mut game = far_with(serde_json::json!([]));
                let mut menu = InGame::new();
                let spec = crate::theme::ThemeSpec { style, ..Default::default() };
                menu.set_theme(spec.resolve(Some(true), None));
                menu.set_context(mobile(phone));
                menu.open(&mut game);
                let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
                menu.draw(&mut pixels, size, &game);
                let (track, line) = (menu.hits.iter())
                    .find_map(|&(r, h)| match h {
                        MenuHit::Slide(i) => Some((r, i)),
                        MenuHit::RailSlide => Some((r, usize::MAX)),
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("{what}: no slider"));
                assert!(track.w >= 80.0 && track.x >= 0.0, "{what}: {track:?}");
                // A pointer chooses any value, and it is kept when it is let go.
                let y = f64::from(track.y + track.h * 0.5);
                let x = |at: f32| f64::from(track.x + track.w * at);
                assert!(menu.drag(DragPhase::Start, (x(0.9), y), &mut game), "{what}");
                assert!(menu.drag(DragPhase::Move, (x(0.43), y + 300.0), &mut game));
                assert_eq!(volume(&game), 43, "{what}");
                assert!(!root.exists(), "{what}: it is still held");
                assert!(menu.drag(DragPhase::End, (0.0, 0.0), &mut game));
                assert!(!menu.drag(DragPhase::Move, (x(0.9), y), &mut game), "{what}: let go");
                let store = core_settings::CoreProfileStore::load(&root, "nesemu");
                let key = menu.game_id_key(&game);
                assert!(store.is_game_setting_overridden(&key, VOLUME), "{what}");
                // Buttons go from step to step, and stop at the ends.
                if line == usize::MAX {
                    assert_eq!(menu.forge_rail(&game)[menu.rail], RailItem::Volume, "{what}");
                } else {
                    assert_eq!(menu.chosen, line, "{what}");
                }
                for (a, (one, hit)) in menu.hits.iter().enumerate() {
                    assert!(one.y + one.h <= size.1 as f32, "{what}: {hit:?} is off the screen");
                    for (two, other) in &menu.hits[a + 1..] {
                        let rail = |h: &MenuHit| matches!(h, MenuHit::Rail(_));
                        let over = one.x < two.x + two.w - 0.5
                            && two.x < one.x + one.w - 0.5
                            && one.y < two.y + two.h - 0.5
                            && two.y < one.y + one.h - 0.5;
                        assert!(!(over && rail(hit) && rail(other)), "{what}: {hit:?} {other:?}");
                    }
                }
                menu.press(Button::Right, &mut game);
                assert_eq!(volume(&game), 45, "{what}");
                for _ in 0..12 {
                    menu.press(Button::Left, &mut game);
                }
                assert_eq!(volume(&game), 0, "{what}");
                menu.press(Button::South, &mut game);
                assert_eq!(volume(&game), 0, "{what}: choosing it is not loud");
                menu.point((x(0.999), y), Point::Click, &mut game);
                assert_eq!(volume(&game), 100, "{what}: a click on it goes there");
                menu.point((f64::from(track.x) - 8.0, y), Point::Click, &mut game);
                assert_eq!(volume(&game), 100, "{what}: and one on its name does not");
                if let Some(to) = std::env::var_os("VOLUME_PICTURES") {
                    menu.point((x(0.35), y), Point::Click, &mut game);
                    pixels.fill(0);
                    menu.draw(&mut pixels, size, &game);
                    let name = format!("{style:?}-{}.png", size.0);
                    let to = std::path::Path::new(&to).join(name);
                    forge_app::files::write_png(&to, size, &pixels).expect("it is written");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_question_is_as_big_as_what_it_says() {
        for style in crate::theme::UiStyle::ALL {
            for (size, phone) in [((1280, 720), false), ((2560, 1440), false), ((412, 915), true)] {
                let mut game = far_with(serde_json::json!([]));
                let mut menu = InGame::new();
                let spec = crate::theme::ThemeSpec { style, ..Default::default() };
                menu.set_theme(spec.resolve(Some(true), None));
                menu.set_context(MenuContext { mobile_mode: phone, ..MenuContext::default() });
                menu.open(&mut game);
                for (name, ask) in [
                    ("quit", Ask::Quit),
                    ("restore", Ask::RestoreControls),
                    ("report", Ask::ReportAction(ReportKind::Bug, CompatStage::InGame)),
                ] {
                    menu.asking = Some((ask, true));
                    let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
                    menu.draw(&mut pixels, size, &game);
                    let answers: Vec<Rect> = (menu.hits.iter())
                        .filter_map(|(r, h)| matches!(h, MenuHit::Item(_)).then_some(*r))
                        .collect();
                    let [no, yes] = answers[..] else { panic!("{style:?}: two answers") };
                    let unit = if phone { 1.0 } else { size.1 as f32 / 720.0 };
                    let wide = yes.x + yes.w - no.x;
                    assert!(wide <= 460.0 * unit, "{style:?} {size:?} {name}: {wide}");
                    assert!(no.x >= 0.0 && yes.x + yes.w <= size.0 as f32);
                    if let Some(to) = std::env::var_os("VOLUME_PICTURES") {
                        let name = format!("ask-{style:?}-{}-{name}.png", size.0);
                        let to = std::path::Path::new(&to).join(name);
                        forge_app::files::write_png(&to, size, &pixels).expect("it is written");
                    }
                }
            }
        }
    }

    #[test]
    fn a_game_that_is_like_its_profile_again_is_not_custom() {
        let home = tempfile::tempdir().expect("a folder");
        let mut game = far_with(serde_json::json!([{
            "id": "filter", "name": "Filter", "owner": "core", "kind": "choice",
            "choices": ["Off", "Soft", "Sharp"], "default": "Off",
        }]));
        let mut menu = InGame::new();
        menu.set_context(MenuContext { frontend_data: home.path().into(), ..Default::default() });
        menu.open(&mut game);
        let index = |game: &Far, id: &str| {
            game.session().settings().iter().find(|s| s.id == id).expect("there is one").index
        };
        let (volume, filter) = (index(&game, VOLUME), index(&game, "filter"));
        let label = |menu: &InGame, game: &Far| {
            core_settings::CoreProfileStore::load(home.path(), "nesemu")
                .game_profile_label(&menu.game_id_key(game))
        };
        menu.step(&mut game, volume, false, false);
        menu.step(&mut game, filter, true, true);
        assert_eq!(label(&menu, &game), "Custom");
        menu.step(&mut game, volume, true, false);
        assert_eq!(label(&menu, &game), "Custom", "the filter is still its own");
        menu.step(&mut game, filter, false, true);
        assert_eq!(label(&menu, &game), "Default");

        // It goes back to the profile that it had, and what that profile has is not a default.
        let mut store = core_settings::CoreProfileStore::load(home.path(), "nesemu");
        let mut soft = core_settings::ProfileData::default();
        soft.settings.insert("filter".into(), "Soft".into());
        store.create_profile("Soft", Some(soft)).expect("a profile");
        let key = menu.game_id_key(&game);
        store.assign_game_profile(&key, "A Game", Some("Soft"));
        store.set_game_setting_override(&key, "A Game", "volume", "100");
        store.save(home.path(), "nesemu").expect("kept");
        menu.open(&mut game);
        assert_eq!(label(&menu, &game), "Soft", "one that was kept before is dropped too");
        menu.put(&mut game, filter, 0, true);
        menu.put(&mut game, filter, 2, true);
        assert_eq!(label(&menu, &game), "Custom");
        menu.put(&mut game, filter, 1, true);
        assert_eq!(label(&menu, &game), "Soft");

        // The same with the touch controls and the buttons.
        menu.ensure_touch_layout(&game);
        let first = menu.touch_layout.as_ref().expect("a layout").enabled;
        for (enabled, is) in [(!first, "Custom"), (first, "Soft")] {
            menu.touch_layout.as_mut().expect("a layout").enabled = enabled;
            menu.save_touch_layout_live(&mut game);
            assert_eq!(label(&menu, &game), is);
        }
        menu.ensure_ctrl_editor(&game);
        let first = menu.ctrl_editor.as_ref().expect("an editor").controls_text().expect("some");
        let other = first.replacen("key up = ArrowUp", "key up = KeyT", 1);
        assert_ne!(other, first, "{first}");
        for (text, is) in [(&other, "Custom"), (&first, "Soft")] {
            menu.ctrl_editor.as_mut().expect("an editor").apply_controls_text(Some(text));
            menu.sync_in_game_controls(&mut game);
            assert_eq!(label(&menu, &game), is, "{text}");
        }
    }

    #[test]
    fn audio_has_a_page_only_when_there_is_more_than_the_volume() {
        let pages = |game: &Far| InGame::new().sidebar_pages(game);
        let audio = Page::Settings(SettingCategory::Audio);
        assert!(!pages(&far_with(serde_json::json!([]))).contains(&audio));
        let more = serde_json::json!([{
            "id": "fm_volume", "name": "FM volume", "owner": "core", "kind": "range",
            "min": 0, "max": 200, "step": 10, "unit": "%", "default": 100,
        }]);
        assert!(pages(&far_with(more)).contains(&audio));
    }

    #[test]
    fn a_finger_scrolls_the_pages_of_a_phone_on_its_side() {
        let home = tempfile::tempdir().expect("a folder");
        let mut game = far_with(serde_json::json!([
            {"id": "filter", "name": "Filter", "owner": "core", "kind": "choice",
             "choices": ["Off", "Soft"], "default": "Off"},
            {"id": "fm_volume", "name": "FM volume", "owner": "core", "kind": "range",
             "min": 0, "max": 200, "step": 10, "unit": "%", "default": 100},
        ]));
        let mut menu = InGame::new();
        menu.set_context(MenuContext {
            frontend_data: home.path().into(),
            mobile_mode: true,
            android: true,
            ..MenuContext::default()
        });
        menu.open(&mut game);
        let size = (915, 360);
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
        let last = |menu: &InGame| {
            menu.hits.iter().any(|(_, h)| matches!(h, MenuHit::OpenPage(Page::Report)))
        };
        menu.draw(&mut pixels, size, &game);
        assert!(menu.side_max > 0.0 && !last(&menu));
        let list = menu.side_list;
        let at = (f64::from(list.x + 20.0), f64::from(list.y + 20.0));
        menu.drag(DragPhase::Start, at, &mut game);
        menu.scroll(1000.0, &mut game);
        menu.draw(&mut pixels, size, &game);
        assert!(last(&menu));
        assert!(menu.mobile_scroll.abs() < 0.5, "the page beside it stays");
        assert!(menu.visible_session_settings(&game).iter().all(|s| s.id != "fullscreen"));
    }

    #[test]
    fn resume_and_quit_are_pinned_over_the_first_page_and_resume_is_chosen() {
        let many = serde_json::json!([
            {"id": "filter", "name": "Filter", "owner": "core", "kind": "choice",
             "choices": ["Off", "Soft"], "default": "Off"},
            {"id": "fm_volume", "name": "FM volume", "owner": "core", "kind": "range",
             "min": 0, "max": 200, "step": 10, "unit": "%", "default": 100},
        ]);
        for style in crate::theme::UiStyle::ALL {
            for (size, phone) in [
                ((1280, 720), false),
                ((960, 540), false),
                ((1920, 1080), false),
                ((412, 915), true),
                ((360, 640), true),
                ((915, 412), true),
            ] {
                let what = format!("{style:?} {size:?}");
                let home = tempfile::tempdir().expect("a folder");
                let mut game = far_with(many.clone());
                let mut menu = InGame::new();
                let spec = crate::theme::ThemeSpec { style, ..Default::default() };
                menu.set_theme(spec.resolve(Some(true), None));
                menu.set_context(MenuContext {
                    frontend_data: home.path().into(),
                    mobile_mode: phone,
                    ..MenuContext::default()
                });
                menu.open(&mut game);
                let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
                menu.draw(&mut pixels, size, &game);
                let on_screen = |r: Rect| {
                    r.x >= 0.0
                        && r.y >= 0.0
                        && r.x + r.w <= size.0 as f32
                        && r.y + r.h <= size.1 as f32
                };
                if style == crate::theme::UiStyle::Forge01 {
                    // FORGE-01 pins them on its rail: Resume first and chosen, Quit last.
                    let rail = menu.forge_rail(&game);
                    assert_eq!(rail.first(), Some(&RailItem::Resume), "{what}");
                    assert_eq!(rail.last(), Some(&RailItem::Quit), "{what}");
                    assert!(menu.sidebar_focus && menu.rail == 0, "{what}");
                    for at in [0, rail.len() - 1] {
                        let hit = menu
                            .hits
                            .iter()
                            .find(|(_, h)| matches!(h, MenuHit::Rail(i) if *i == at));
                        let (r, _) = hit.unwrap_or_else(|| panic!("{what}: rail {at}"));
                        assert!(on_screen(*r), "{what}: rail {at} {r:?}");
                    }
                    continue;
                }
                let rows = menu.rows(Page::Main, &game);
                assert_eq!(pinned(Page::Main, &rows), 2, "{what}");
                assert_eq!(menu.chosen, 0, "{what}: Resume is chosen when the menu opens");
                let item = |menu: &InGame, at: usize| {
                    menu.hits.iter().find_map(|&(r, h)| match h {
                        MenuHit::Item(i) if i == at => Some(r),
                        _ => None,
                    })
                };
                let resume = item(&menu, 0)
                    .or_else(|| {
                        menu.hits
                            .iter()
                            .find_map(|&(r, h)| matches!(h, MenuHit::Resume).then_some(r))
                    })
                    .unwrap_or_else(|| panic!("{what}: no Resume"));
                let quit = item(&menu, 1).unwrap_or_else(|| panic!("{what}: no Quit"));
                assert!(on_screen(resume) && on_screen(quit), "{what}: {resume:?} {quit:?}");
                assert!(resume.x + resume.w <= quit.x + 0.5, "{what}: Resume is left of Quit");
                for &(r, h) in &menu.hits {
                    if let MenuHit::Item(i) = h
                        && i >= 2
                    {
                        assert!(r.y >= quit.y + quit.h - 0.5, "{what}: row {i} is over them");
                    }
                }
                // The 4-way moves between them, into the list and back.
                menu.press(Button::Left, &mut game);
                assert_eq!(menu.chosen, 0, "{what}");
                if menu.is_mobile_landscape() {
                    // Left of Resume is the list of pages, and Right comes back.
                    assert!(menu.sidebar_focus, "{what}: Left goes to the pages");
                    menu.press(Button::Right, &mut game);
                    assert!(!menu.sidebar_focus && menu.chosen == 0, "{what}");
                }
                menu.press(Button::Right, &mut game);
                assert_eq!(menu.chosen, 1, "{what}: Right goes to Quit");
                menu.press(Button::Right, &mut game);
                assert_eq!(menu.chosen, 1, "{what}");
                menu.press(Button::Down, &mut game);
                assert_eq!(menu.chosen, 2, "{what}: Down goes into the list");
                menu.press(Button::Up, &mut game);
                assert_eq!(menu.chosen, 0, "{what}: Up comes back to Resume");
                menu.press(Button::Right, &mut game);
                menu.press(Button::South, &mut game);
                assert_eq!(menu.asking, Some((Ask::Quit, false)), "{what}: Quit asks first");
                menu.press(Button::East, &mut game);
                menu.press(Button::Left, &mut game);
                assert_eq!(menu.press(Button::South, &mut game), MenuFlow::Resume, "{what}");
                // A click on Quit asks too.
                let at = (f64::from(quit.x + quit.w / 2.0), f64::from(quit.y + quit.h / 2.0));
                menu.point(at, Point::Click, &mut game);
                assert_eq!(menu.asking, Some((Ask::Quit, false)), "{what}: a click on Quit");
                if let Some(to) = std::env::var_os("PAUSE_PICTURES") {
                    menu.asking = None;
                    menu.chosen = 0;
                    pixels.fill(0);
                    menu.draw(&mut pixels, size, &game);
                    let name = format!("pinned-{style:?}-{}x{}.png", size.0, size.1);
                    let to = std::path::Path::new(&to).join(name);
                    forge_app::files::write_png(&to, size, &pixels).expect("it is written");
                }
            }
        }
    }

    #[test]
    fn controller_reaches_resume_and_end_room_in_all_themes_and_layouts() {
        use forge_stream::room::{Member, Role, RoomState};
        let make_room = |hosting: bool| {
            let role = if hosting { Role::Host } else { Role::Player };
            let mut state = RoomState::default();
            state.members.push(Member {
                id: 1,
                name: "Me".into(),
                role,
                client: String::new(),
                plays: None,
                stuck: None,
                camera: false,
                mic: false,
                transport: None,
            });
            RoomView { state, you: 1, ..RoomView::default() }
        };
        let many = serde_json::json!([
            {"id": "filter", "name": "Filter", "owner": "core", "kind": "choice",
             "choices": ["Off", "Soft"], "default": "Off"},
            {"id": "fm_volume", "name": "FM volume", "owner": "core", "kind": "range",
             "min": 0, "max": 200, "step": 10, "unit": "%", "default": 100},
        ]);
        for hosting in [true, false] {
            let expected_label = if hosting { "End Room" } else { "Leave Room" };
            for style in crate::theme::UiStyle::ALL {
                for (size, phone) in [((1280, 720), false), ((412, 915), true), ((915, 412), true)]
                {
                    let what = format!("host={hosting} {style:?} {size:?}");
                    let home = tempfile::tempdir().expect("a folder");
                    let mut game = far_with(many.clone());
                    let mut menu = InGame::new();
                    let spec = crate::theme::ThemeSpec { style, ..Default::default() };
                    menu.set_theme(spec.resolve(Some(true), None));
                    menu.set_context(MenuContext {
                        frontend_data: home.path().into(),
                        mobile_mode: phone,
                        streamed: true,
                        ..MenuContext::default()
                    });
                    menu.set_room(Some(make_room(hosting)));
                    menu.open(&mut game);
                    let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
                    menu.draw(&mut pixels, size, &game);

                    if style == crate::theme::UiStyle::Forge01 {
                        let rail = menu.forge_rail(&game);
                        assert_eq!(rail.first(), Some(&RailItem::Resume), "{what}");
                        assert_eq!(rail.last(), Some(&RailItem::Quit), "{what}");
                        assert_eq!(
                            menu.press(Button::South, &mut game),
                            MenuFlow::Resume,
                            "{what}"
                        );
                        menu.open(&mut game);
                        menu.draw(&mut pixels, size, &game);
                        // Walk Down to the last entry (Quit/End).
                        for _ in 0..rail.len() {
                            if menu.rail == rail.len() - 1 {
                                break;
                            }
                            menu.press(Button::Down, &mut game);
                        }
                        assert_eq!(menu.rail, rail.len() - 1, "{what}: Down reached Quit");
                        menu.press(Button::South, &mut game);
                        assert_eq!(menu.asking, Some((Ask::Quit, false)), "{what}");
                        continue;
                    }

                    let rows = menu.rows(Page::Main, &game);
                    assert_eq!(rows[0].does, Does::Resume, "{what}");
                    assert_eq!(rows[1].does, Does::Ask(Ask::Quit), "{what}");
                    assert_eq!(rows[1].label, expected_label, "{what}");
                    assert_eq!(pinned(Page::Main, &rows), 2, "{what}");

                    // 1. Resume is focused on open, South resumes.
                    let mut out = forge_app::ui_inspect::UiRecorder::new();
                    menu.inspect(size, &game, &mut out);
                    let snap = out.finish(size, menu.display);
                    assert_eq!(
                        snap.focused().map(|e| e.meta.label.as_str()),
                        Some("Resume"),
                        "{what}: open focus"
                    );
                    assert_eq!(menu.press(Button::South, &mut game), MenuFlow::Resume, "{what}");

                    // 2. Right moves to End Room / Leave Room, inspector reports focus, South asks.
                    menu.open(&mut game);
                    menu.draw(&mut pixels, size, &game);
                    menu.press(Button::Right, &mut game);
                    let mut out = forge_app::ui_inspect::UiRecorder::new();
                    menu.inspect(size, &game, &mut out);
                    let snap = out.finish(size, menu.display);
                    assert_eq!(
                        snap.focused().map(|e| e.meta.label.as_str()),
                        Some(expected_label),
                        "{what}: Right focus"
                    );
                    menu.press(Button::South, &mut game);
                    assert_eq!(
                        menu.asking,
                        Some((Ask::Quit, false)),
                        "{what}: South opens confirm"
                    );
                    menu.press(Button::East, &mut game);
                    assert_eq!(menu.asking, None, "{what}");

                    // 3. Down into the list, Up back to Resume, Right to End Room / Leave Room.
                    menu.press(Button::Down, &mut game);
                    assert_eq!(menu.chosen, 2, "{what}");
                    menu.press(Button::Up, &mut game);
                    assert_eq!(menu.chosen, 0, "{what}");
                    menu.press(Button::Right, &mut game);
                    assert_eq!(menu.chosen, 1, "{what}");

                    // 4. Up from pinned wraps to last, Down from last wraps to Resume.
                    menu.press(Button::Up, &mut game);
                    assert_eq!(menu.chosen, rows.len() - 1, "{what}");
                    menu.press(Button::Down, &mut game);
                    assert_eq!(menu.chosen, 0, "{what}");

                    // 5. In portrait, Up from the top-right quick tile (Controls, index 3)
                    // lands directly on End Room / Leave Room (index 1).
                    if phone && size.1 > size.0 && rows.len() > 3 {
                        menu.chosen = 3;
                        menu.press(Button::Up, &mut game);
                        assert_eq!(menu.chosen, 1, "{what}: portrait Up from Controls -> End");
                    }
                }
            }
        }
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
            see_through: false,
            pending_reset: Vec::new(),
            shortcuts: Vec::new(),
        };
        let size = (960, 720);
        let mut pixels = vec![0u8; 960 * 720 * 4];
        let mut text = Text::new();
        let mut canvas = Canvas::new(&mut pixels, size);
        let hits = draw(&mut canvas, THEME, &mut text, &shown, &[]);
        assert_eq!(hits.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [0, 1]);
        // The corner is the game, seen through the shade; the panel is docked right for DECK
        // (and centered for other styles) and sits nearly opaque above the shade.
        assert_eq!(pixels[3], THEME.colours.shade.3);
        let first_hit = hits[0].0;
        let px = ((first_hit.x + first_hit.w * 0.5) as usize).min(959);
        let py = ((first_hit.y + first_hit.h * 0.5) as usize).min(719);
        let sample = (py * 960 + px) * 4;
        assert!(
            pixels[sample + 3] >= 240,
            "panel pixel should be opaque/frosted, got {}",
            pixels[sample + 3]
        );
        let asking = Shown { asking: Some((Ask::Quit, false)), ..shown };
        let mut canvas = Canvas::new(&mut pixels, size);
        let hits = draw(&mut canvas, THEME, &mut text, &asking, &[]);
        assert_eq!(hits.iter().map(|(_, n)| *n).collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn forge01_pause_hud_draws_rail_slots_confirm_and_mobile_layout() {
        let spec =
            crate::theme::ThemeSpec { style: crate::theme::UiStyle::Forge01, ..Default::default() };
        let theme = spec.resolve(Some(true), None);
        let mut menu = InGame::new();
        menu.set_theme(theme);
        menu.engine = "CORE: TESTEMU 0.1 \u{b7} 60.00 FPS \u{b7} 256x240".into();
        menu.hot_keys = ["F2".into(), "F4".into(), "F12".into()];

        let slots: Vec<SlotShown> = (0..SLOTS)
            .map(|slot| SlotShown {
                slot,
                when: if slot == 0 { "Just now".into() } else { "Empty".into() },
                used: slot == 0,
            })
            .collect();
        let shown = Shown {
            page: Page::SaveStates,
            game: "Loop Runner".into(),
            about: "testemu 0.1".into(),
            stopped: false,
            rows: Vec::new(),
            slots,
            chosen: 0,
            asking: None,
            said: String::new(),
            hint: String::new(),
            see_through: false,
            pending_reset: Vec::new(),
            shortcuts: Vec::new(),
        };
        let fc = ForgeCtx {
            rail: vec![
                RailItem::Resume,
                RailItem::Page(Page::SaveStates),
                RailItem::Page(Page::GameSaves),
                RailItem::Page(Page::Controls),
                RailItem::Page(Page::Settings(SettingCategory::Video)),
                RailItem::Screenshot,
                RailItem::Page(Page::Report),
                RailItem::Page(Page::Main),
                RailItem::Quit,
            ],
            cats: vec![SettingCategory::Video, SettingCategory::System],
            toggles: Vec::new(),
            volume: None,
            sub: "TESTEMU 0.1 \u{b7} USA".into(),
            used_slots: 1,
        };

        // Desktop 1280x720: rail + 10 slot cards + Save/Load/Del buttons + footer.
        let size = (1280u32, 720u32);
        let fm =
            FrameMetrics::compute((size.0 as f32, size.1 as f32), DisplayMetrics::default(), false);
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
        let mut canvas = Canvas::new(&mut pixels, size);
        menu.draw_forge01(&mut canvas, &theme, fm, &shown, &fc);
        let rail_hits = menu.hits.iter().filter(|(_, h)| matches!(h, MenuHit::Rail(_))).count();
        let slot_cards = menu.hits.iter().filter(|(_, h)| matches!(h, MenuHit::Item(_))).count();
        let save_btns = menu.hits.iter().filter(|(_, h)| matches!(h, MenuHit::SlotSave(_))).count();
        let load_btns = menu.hits.iter().filter(|(_, h)| matches!(h, MenuHit::SlotLoad(_))).count();
        let del_btns =
            menu.hits.iter().filter(|(_, h)| matches!(h, MenuHit::SlotDelete(_))).count();
        assert_eq!(rail_hits, 9);
        assert_eq!(slot_cards, SLOTS);
        assert_eq!(save_btns, SLOTS);
        assert_eq!(load_btns, 1);
        assert_eq!(del_btns, 1);

        // Mobile portrait 390x844: stacked rail, 2-column slots, all touch hits >= 36dp.
        let msize = (390u32, 844u32);
        let mfm = FrameMetrics::compute(
            (msize.0 as f32, msize.1 as f32),
            DisplayMetrics { touch: true, ..DisplayMetrics::default() },
            true,
        );
        let mut mpixels = vec![0u8; (msize.0 * msize.1 * 4) as usize];
        let mut mcanvas = Canvas::new(&mut mpixels, msize);
        menu.draw_forge01(&mut mcanvas, &theme, mfm, &shown, &fc);
        assert!(
            menu.hits.iter().all(|(r, _)| r.w >= 36.0 && r.h >= 36.0),
            "every mobile touch hit must be >= 36dp"
        );

        // Confirm dialog replaces hits with ModalBackdrop + 2 answer buttons.
        let asking = Shown { asking: Some((Ask::Quit, true)), ..shown };
        let mut acanvas = Canvas::new(&mut pixels, size);
        menu.draw_forge01(&mut acanvas, &theme, fm, &asking, &fc);
        let items: Vec<usize> = menu
            .hits
            .iter()
            .filter_map(|(_, h)| match h {
                MenuHit::Item(i) => Some(*i),
                _ => None,
            })
            .collect();
        assert_eq!(items, [0, 1]);
    }

    #[test]
    fn kart_service_menu_draws_dark_and_light_main_slots_and_confirm() {
        let spec =
            crate::theme::ThemeSpec { style: crate::theme::UiStyle::Kart, ..Default::default() };
        let slots: Vec<SlotShown> = (0..SLOTS)
            .map(|slot| SlotShown {
                slot,
                when: if slot == 0 { "Just now".into() } else { "Empty".into() },
                used: slot == 0,
            })
            .collect();
        let main = Shown {
            page: Page::Main,
            game: "Chrono Trigger".into(),
            about: "snesemu 0.4".into(),
            stopped: false,
            rows: vec![
                Row::new("Resume", Does::Resume),
                Row::new("Save States", Does::Open(Page::SaveStates)),
                Row::new("Quit", Does::Ask(Ask::Quit)),
            ],
            slots: Vec::new(),
            chosen: 0,
            asking: None,
            said: String::new(),
            hint: "A  Select".into(),
            see_through: false,
            pending_reset: Vec::new(),
            shortcuts: Vec::new(),
        };
        let states = Shown { page: Page::SaveStates, rows: Vec::new(), slots, ..main.clone() };
        let asking = Shown { asking: Some((Ask::Quit, false)), ..main.clone() };
        let size = (1280, 720);
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
        let mut text = Text::new();
        for dark in [true, false] {
            let theme = spec.resolve(Some(dark), None);
            for shown in [&main, &states, &asking] {
                let mut canvas = Canvas::new(&mut pixels, size);
                let hits = draw(&mut canvas, &theme, &mut text, shown, &[]);
                assert!(!hits.is_empty(), "KART pause menu should produce hits (dark={dark})");
            }
        }
    }

    #[test]
    fn all_four_pause_menus_render_with_wordmarks_and_game_artwork() {
        let hero = Arc::new(Image::new(vec![160u8; 64 * 32 * 4], (64, 32)));
        let logo = Arc::new(Image::new(vec![240u8; 48 * 16 * 4], (48, 16)));
        let cover = Arc::new(Image::new(vec![120u8; 32 * 44 * 4], (32, 44)));
        let nes = crate::SYSTEMS.iter().position(|s| s.folder == "nes");
        let ctx = MenuContext {
            system_idx: nes,
            hero: Some(hero),
            logo: Some(logo),
            cover: Some(cover),
            ..MenuContext::default()
        };
        let main = Shown {
            page: Page::Main,
            game: "Metroid".into(),
            about: "nesemu 0.4".into(),
            stopped: false,
            rows: vec![
                Row::new("Resume", Does::Resume),
                Row::new("Save States", Does::Open(Page::SaveStates)),
                Row::new("Controls", Does::Open(Page::Controls)),
                Row::new("Quit", Does::Ask(Ask::Quit)),
            ],
            slots: Vec::new(),
            chosen: 0,
            asking: None,
            said: String::new(),
            hint: "A  Select".into(),
            see_through: false,
            pending_reset: Vec::new(),
            shortcuts: Vec::new(),
        };
        let size = (1280, 720);
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
        let mut text = Text::new();
        let mut art = ControllerArt::default();
        for style in crate::theme::UiStyle::ALL {
            let spec = crate::theme::ThemeSpec { style, ..Default::default() };
            for dark in [true, false] {
                let theme = spec.resolve(Some(dark), None);
                if style == crate::theme::UiStyle::Forge01 {
                    let mut menu = InGame::new();
                    menu.set_theme(theme);
                    menu.set_context(ctx.clone());
                    let fc = ForgeCtx {
                        rail: vec![
                            RailItem::Resume,
                            RailItem::Page(Page::SaveStates),
                            RailItem::Page(Page::Main),
                            RailItem::Quit,
                        ],
                        sub: "NESEMU 0.4".into(),
                        ..ForgeCtx::default()
                    };
                    let fm = FrameMetrics::compute(
                        (size.0 as f32, size.1 as f32),
                        DisplayMetrics::default(),
                        false,
                    );
                    let mut canvas = Canvas::new(&mut pixels, size);
                    menu.draw_forge01(&mut canvas, &theme, fm, &main, &fc);
                    assert!(!menu.hits.is_empty());
                } else {
                    let mut hits = Vec::new();
                    let mut canvas = Canvas::new(&mut pixels, size);
                    draw_full(
                        &mut canvas,
                        &theme,
                        &mut text,
                        &main,
                        &ctx,
                        &[],
                        None,
                        &mut art,
                        &[],
                        &mut hits,
                    );
                    assert!(
                        !hits.is_empty(),
                        "pause menu {style:?} (dark={dark}) should produce hits"
                    );
                }
            }
        }
    }

    /// **A guest in somebody's room is offered what is theirs**, in every theme and layout: the host's
    /// saves, resets and core settings are on no page, tile or rail, and of the stream's settings
    /// they have those of this device.
    #[test]
    fn a_guest_is_offered_nothing_of_the_hosts() {
        use forge_stream::room::{Member, Role, RoomState};
        let room = |role| {
            let me = serde_json::json!({"id": 1, "name": "Me", "role": role});
            let me: Member = serde_json::from_value(me).expect("a member");
            RoomView {
                state: RoomState { members: vec![me], ..RoomState::default() },
                you: 1,
                ..RoomView::default()
            }
        };
        let hosts = |d: &Does| {
            matches!(
                d,
                Does::Open(Page::SaveStates | Page::GameSaves | Page::Discs)
                    | Does::CycleProfile(_)
                    | Does::Ask(Ask::SoftReset | Ask::HardReset | Ask::RestoreAllSettings)
            )
        };
        let some = serde_json::json!([{"id": "filter", "name": "Filter", "owner": "core",
            "kind": "choice", "choices": ["Off", "Soft"], "default": "Off"}]);
        for style in crate::theme::UiStyle::ALL {
            for (size, phone) in [((1280, 720), false), ((412, 915), true), ((915, 412), true)] {
                for role in [Role::Host, Role::Player, Role::Viewer] {
                    let what = format!("{role:?} {style:?} {size:?}");
                    let home = tempfile::tempdir().expect("a folder");
                    let mut game = far_with(some.clone());
                    let mut menu = InGame::new();
                    let spec = crate::theme::ThemeSpec { style, ..Default::default() };
                    menu.set_theme(spec.resolve(Some(true), None));
                    menu.set_context(MenuContext {
                        frontend_data: home.path().into(),
                        mobile_mode: phone,
                        streamed: true,
                        ..MenuContext::default()
                    });
                    menu.set_room(Some(room(role)));
                    menu.open(&mut game);
                    let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
                    menu.draw(&mut pixels, size, &game);
                    let mut offered = menu.rows(menu.page, &game).iter().any(|r| hosts(&r.does));
                    offered |= menu.hits.iter().any(|(_, hit)| {
                        matches!(hit, MenuHit::OpenPage(page) if hosts(&Does::Open(*page)))
                    });
                    if style == crate::theme::UiStyle::Forge01 {
                        offered |= menu.forge_rail(&game).iter().any(|item| {
                            matches!(item, RailItem::Page(page) if hosts(&Does::Open(*page)))
                        });
                    }
                    assert_eq!(offered, role == Role::Host, "{what}");
                    let cats = menu.active_categories(&game);
                    let streams = menu.rows(Page::Settings(SettingCategory::Streaming), &game);
                    let has = |name: &str| streams.iter().any(|r| r.label == name);
                    assert!(has("Stats overlay") && has("Anti-aliasing"), "{what}");
                    assert_eq!(has("Video encoder"), role == Role::Host, "{what}");
                    assert_eq!(has("Stream scaling"), role == Role::Host, "{what}");
                    // The picture's shape is this device's, the core's filter the host's.
                    let labels: Vec<String> = (cats.iter())
                        .filter(|&&cat| cat != SettingCategory::Streaming)
                        .flat_map(|&cat| menu.rows(Page::Settings(cat), &game))
                        .map(|row| row.label)
                        .collect();
                    let has = |name: &str| labels.iter().any(|label| label == name);
                    assert!(has("Aspect") && has("Integer scaling"), "{what}: {labels:?}");
                    assert_eq!(has("Filter"), role == Role::Host, "{what}: {labels:?}");
                }
            }
        }
    }

    /// A streamed game's Streaming page ends with the row that opens Selkies' site.
    #[test]
    fn a_streamed_games_streaming_page_credits_selkies_last() {
        let home = tempfile::tempdir().expect("a folder");
        let hello = serde_json::json!({
            "emulator": {"name": "streamemu", "version": "1", "files": ["bin"]},
            "buttons": [],
            "settings": [],
        });
        let game = forge_app::mirror::Game { id: "0123456789".into(), ..Default::default() };
        let session = forge_app::mirror::open(&hello, &game, &[]).expect("a session");
        let mut game = Far(session);
        let mut menu = InGame::new();
        menu.set_context(MenuContext {
            frontend_data: home.path().into(),
            game_name: Some("A Game".into()),
            streamed: true,
            ..MenuContext::default()
        });
        menu.open(&mut game);
        let rows = menu.rows(Page::Settings(SettingCategory::Streaming), &game);
        let last = rows.last().expect("rows");
        assert_eq!((last.label.as_str(), last.does), ("Powered by Selkies", Does::OpenSelkies));
        assert!(crate::style::selkies_logo().is_some(), "the logo rasterizes");
    }

    #[test]
    fn pending_restart_is_gamepad_accessible_on_settings_and_main_across_shells() {
        let settings_json = serde_json::json!([{
            "id": "renderer",
            "name": "Renderer",
            "owner": "core",
            "kind": "choice",
            "choices": ["Vulkan", "Software"],
            "default": "Vulkan",
            "at_reset": true
        }]);
        for style in [
            crate::theme::UiStyle::Deck,
            crate::theme::UiStyle::Kart,
            crate::theme::UiStyle::Folio,
            crate::theme::UiStyle::Forge01,
        ] {
            for (phone, size) in [(false, (1280u32, 720u32)), (true, (390u32, 844u32))] {
                let home = tempfile::tempdir().expect("tempdir");
                let mut game = far_with(settings_json.clone());
                let mut menu = InGame::new();
                let spec = crate::theme::ThemeSpec { style, ..Default::default() };
                menu.set_theme(spec.resolve(Some(true), None));
                menu.set_context(MenuContext {
                    frontend_data: home.path().into(),
                    game_name: Some("Rez".into()),
                    mobile_mode: phone,
                    ..MenuContext::default()
                });
                menu.open(&mut game);
                let cat = menu
                    .active_categories(&game)
                    .into_iter()
                    .find(|&c| {
                        menu.rows(Page::Settings(c), &game).iter().any(|r| r.label == "Renderer")
                    })
                    .expect("category containing Renderer");
                menu.open_page(Page::Settings(cat), &game);
                menu.sidebar_focus = false;
                let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
                menu.draw(&mut pixels, size, &game);

                let before = menu.rows(menu.page, &game);
                let idx = before.iter().position(|r| r.label == "Renderer").expect("renderer row");
                menu.chosen = idx;
                assert_eq!(menu.press(Button::Right, &mut game), MenuFlow::Stay);
                assert_eq!(menu.pending_reset, vec!["Renderer"]);

                // Focus stayed on the setting row (shifted +1) and D-pad Up reaches Restart Now.
                let after = menu.rows(menu.page, &game);
                assert_eq!(after[0].does, Does::ApplyRestart, "{style:?} phone={phone}");
                assert_eq!(menu.chosen, idx + 1, "{style:?} phone={phone}");
                assert_eq!(menu.press(Button::Up, &mut game), MenuFlow::Stay);
                if menu.chosen != 0 {
                    // Navigate up until row 0 if other settings precede Renderer.
                    for _ in 0..after.len() {
                        if menu.chosen == 0 {
                            break;
                        }
                        menu.press(Button::Up, &mut game);
                    }
                }
                assert_eq!(menu.chosen, 0);
                assert_eq!(after[menu.chosen].does, Does::ApplyRestart);

                // Backing out to Main still exposes Restart Now as a gamepad-focusable row.
                menu.open_page(Page::Main, &game);
                let main_rows = menu.rows(Page::Main, &game);
                let restart_idx = main_rows
                    .iter()
                    .position(|r| r.does == Does::ApplyRestart)
                    .expect("Restart Now row on Main");
                menu.chosen = restart_idx;
                menu.draw(&mut pixels, size, &game);
                assert!(
                    menu.hits
                        .iter()
                        .any(|(_, h)| matches!(h, MenuHit::Item(i) if *i == restart_idx)),
                    "Restart Now row must have a live hit rect ({style:?} phone={phone})"
                );
                assert_eq!(menu.press(Button::South, &mut game), MenuFlow::Resume);
                assert!(menu.pending_reset.is_empty());
            }
        }
    }
}
