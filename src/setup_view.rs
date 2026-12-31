//! **How the settings screen is drawn**: a categorized two-pane desktop/gamepad Settings UI with
//! Phosphor UI icons, PromptFont controller glyphs, a persistent REG-Vault 1,000/day meter, an
//! IGDB Twitch OAuth2 linking card, a Lichii-style 4-port visual Controller Setup GUI, and visual
//! Appearance preset cards.

use forge_app::shell::{DisplayMetrics, DragPhase};
use forge_app::touch_controls::{
    ScreenPlacement, TouchLayout, TouchMode, TouchOrientation, ViewportLayout,
    compute_viewport_for, console_theme, render_rgba,
};

use crate::SYSTEMS;
use crate::controllers::{Capture, ControlScope, ControllerSpec};
use crate::controllers_view::{self, ControllerArt, CtrlHit};
use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::home::Layout;
use crate::icons::{prompt, ui};
use crate::meta::creds;
use crate::settings::Settings;
use crate::setup::{
    Category, ControllerTab, CoreSettingsHit, CoreSettingsPage, IgdbField, Kind, MobileCtrlTab,
    Page, Part, ProfileEditorTab, Row, SavesHit, SavesPage, ServerAction, Setup,
};
use crate::theme::{
    CustomSlot, DARK, EMULATOR_THEMES, LIGHT, Theme, ThemeMode, Type, UiStyle, format_hex,
    hsv_to_rgb,
};

/// What can be clicked or tapped on the settings screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Sidebar category button.
    Category(Category),
    /// A list row, or a sub-part of it.
    Row(usize, Part),
    /// Top-right Back button.
    Back,
    /// Folder browser "Use this folder".
    Use,
    /// Folder browser "Places".
    Places,
    /// Removal confirmation dialog Yes/No.
    Answer(bool),
    /// Clicked outside confirmation dialog.
    Outside,
    /// Clicked inside confirmation panel (no-op).
    Panel,
    /// Metadata -> focus IGDB Client ID / Client Secret input.
    IgdbField(IgdbField),
    /// Metadata -> paste OS clipboard into an IGDB field.
    IgdbPaste(IgdbField),
    /// Metadata -> toggle secret reveal.
    IgdbReveal,
    /// Metadata -> live Test & Save IGDB connection.
    IgdbTest,
    /// Metadata -> toggle SteamGridDB API key reveal.
    SgdbReveal,
    /// Metadata -> live Verify & Save SteamGridDB API key.
    SgdbTest,
    /// Metadata -> toggle SteamGridDB artwork class (`0`=Heroes, `1`=Logos, `2`=Grids).
    SgdbToggle(u8),
    /// Metadata -> mobile on-screen keyboard key for IGDB credentials (`\x08` del, `\x15` clear, `\r` done).
    IgdbKey(char),
    /// Metadata -> scan missing title metadata for one system or the whole library (`None`).
    /// Dual-mode Controllers & Hotkeys UI interaction.
    Ctrl(CtrlHit),
    /// Mobile Controllers -> 50/50 split tab (`Touch` vs `Gamepad`).
    MobileCtrlTab(MobileCtrlTab),
    /// Mobile Touch Controls -> select console layout to edit.
    TouchSystem(usize),
    /// Mobile Touch Controls -> switch between `Overlay` and `Bezel`.
    TouchMode(TouchMode),
    /// The next of the system's controllers, or of what else its layout has.
    TouchPad(crate::mobile::TouchChoice),
    /// Mobile Touch Controls -> hard toggle On/Off for the selected system.
    TouchEnabled,
    /// Mobile Touch Controls -> switch preview/edit orientation (`Portrait` vs `Landscape`).
    TouchOrient(TouchOrientation),
    /// Mobile Touch Controls -> resize selected control (`-1` smaller, `+1` larger).
    TouchScale(i8),
    /// Mobile Touch Controls -> adjust overlay opacity (`-1` / `+1`).
    TouchOpacity(i8),
    /// Mobile Touch Controls -> reset current orientation layout to system default.
    TouchReset,
    /// Mobile Touch Controls -> toggle 1:1 fullscreen drag-to-reposition mode.
    TouchFullscreen(bool),
    /// Mobile Gamepad -> switch Global / Per-System scope.
    MobileGamepadScope(ControlScope),
    /// Mobile Gamepad -> switch Port / Hotkeys tab.
    MobileGamepadPort(ControllerTab),
    /// Mobile Gamepad -> tap a binding row or preview hotspot to capture/rebind.
    MobileGamepadBind(usize),
    /// Mobile Gamepad -> cancel active input capture.
    MobileGamepadCancelCapture,
    /// Mobile Gamepad -> start guided Map All wizard.
    MobileGamepadWizard,
    /// Mobile Gamepad -> reset current console/global bindings to defaults.
    MobileGamepadResetAll,
    /// Appearance -> pick interface shell style (`DECK`, `KART`, `FOLIO`, `FORGE-01`).
    PickStyle(UiStyle),
    /// Appearance -> toggle ambient Hero backdrop behind highlighted games and details headers.
    ToggleAmbientHero,
    /// Appearance -> pick layout preset directly.
    PickLayout(Layout),
    /// Appearance -> select base theme mode (`Dark`, `Light`, or `Custom`).
    PickThemeMode(ThemeMode),
    /// Appearance -> select or toggle an emulator theme (index into [`EMULATOR_THEMES`]).
    PickEmulatorTheme(usize),
    /// Appearance -> pick UI language (`None` = Auto OS/browser hint, `Some(loc)` = explicit).
    PickLanguage(Option<crate::i18n::Locale>),
    /// Appearance -> clear static emulator theme back to default emuforge Light/Dark.
    ClearEmulatorTheme,
    /// Appearance -> toggle live "Use emulator theme when selected".
    ToggleDynamicTheme,
    /// Appearance -> toggle desktop fullscreen mode.
    ToggleFullscreen,
    /// Appearance -> toggle touch-friendly Mobile Mode layout.
    ToggleMobileMode,
    /// Custom theme editor -> select which UI element color slot to edit.
    CustomThemeSlot(CustomSlot),
    /// Custom theme editor -> reset custom colors from Dark (`true`) or Light (`false`) base.
    CustomThemeSeed(bool),
    /// Custom theme editor -> return to Appearance screen.
    CustomThemeClose,
    /// Cores -> switch an already-installed system's core between Stable and Nightly.
    SwitchCoreChannel(usize),
    /// Cores -> re-read cores from disk (or server) without checking the hub.
    RefreshCores,
    /// Cores -> check for updates now.
    CheckCoreUpdates,
    /// Core Settings -> profiles, per-game overrides, and profile editor actions.
    CoreSettings(CoreSettingsHit),
    /// Saves -> battery saves, backups, import/export, and savestate slot management.
    Saves(SavesHit),
    /// Docs -> remote system markdown documentation viewer actions.
    Docs(crate::docs_viewer::DocsHit),
    /// About -> file a saved compatibility/bug report on GitHub.
    FilePendingReport(usize),
    /// About -> open a GitHub / help URL in the player's browser.
    OpenUrl(&'static str),
    /// Restart the app now to apply settings that require a restart.
    RestartApp,
    /// Restore general settings to defaults (opens confirm dialog).
    RestoreGeneralDefaults,
    /// Restore all gamepad settings to defaults (opens confirm dialog).
    RestoreGamepadDefaults,
    /// Empty titlebar background (drag window / double-click to maximize).
    TitleBarDrag,
    /// Minimize window button (client-side decorations).
    WinMinimize,
    /// Maximize / restore window button (client-side decorations).
    WinMaximize,
    /// Close window button (client-side decorations).
    WinClose,
    /// Mobile DECK bottom nav -> close Settings and open Systems touch sheet on Home.
    MobileNavSystems,
    /// Mobile DECK bottom nav -> close Settings and open Search on Home.
    MobileNavSearch,
    /// Server admin -> trigger read-only ROM folder rescan.
    ServerRescan,
    /// Server admin -> prompt to add a read-only ROM folder.
    ServerAddFolder,
    /// Server admin -> remove configured ROM folder at index.
    ServerRemoveFolder(usize),
    /// Server / profile -> mint a new Level 2 scoped app key for the signed-in profile.
    ServerCreateKey,
    /// Scoped Create Key modal -> focus Name or Systems input.
    CreateKeyField(crate::setup::CreateKeyField),
    /// Scoped Create Key modal -> choose role.
    CreateKeyRole(crate::access::AccessRole),
    /// Scoped Create Key modal -> toggle capability.
    CreateKeyToggle(usize),
    /// Scoped Create Key modal -> submit key creation.
    CreateKeySubmit,
    /// Scoped Create Key modal -> cancel.
    CreateKeyCancel,
    /// Profile Settings modal -> focus Name or Systems input.
    ProfileEditField(crate::setup::ProfileEditField),
    /// Profile Settings modal -> choose role.
    ProfileEditRole(crate::access::AccessRole),
    /// Profile Settings modal -> toggle capability.
    ProfileEditToggle(usize),
    /// Profile Settings modal -> revoke all active keys under this profile.
    ProfileEditRevokeKeys,
    /// Profile Settings modal -> reset auto-created external user default policy to environment.
    ProfileEditResetDefault,
    /// Profile Settings modal -> submit create/update profile.
    ProfileEditSubmit,
    /// Profile Settings modal -> cancel.
    ProfileEditCancel,
    /// Server admin -> revoke pairing/application key at index.
    ServerRevokeKey(usize),
    /// Server admin -> scrape missing metadata & artwork on the server.
    ServerScrapeMissing,
    /// Server admin -> jump straight to Metadata settings.
    ServerOpenMetadata,
    /// Server admin -> sign out of the current session.
    ServerSignOut,
    /// Server / profile -> pair a new `emuserver` using a QR pairing string or manual server key.
    ServerPairServer,
    /// Server key modal -> focus Server Address or Server Key text input.
    ServerPairField(crate::setup::ServerPairField),
    /// Server key modal -> reveal or mask the server key input.
    ServerPairReveal,
    /// Server key modal -> paste server key or pairing link from clipboard.
    ServerPairPaste,
    /// Server key modal -> launch Android QR camera scanner.
    ServerPairScanQr,
    /// Server key modal -> submit and authenticate with the server key.
    ServerPairSubmit,
    /// Server key modal -> cancel and close the modal.
    ServerPairCancel,
    /// Server / profile -> switch to Local Library mode (native only).
    ServerUseLocal,
    /// Server / profile -> switch to saved server at index.
    ServerSelectSaved(usize),
    /// Server / profile -> remove saved server at index.
    ServerRemoveSaved(usize),
    /// Server / profile -> create a new profile on the active server.
    ServerCreateProfile,
    /// Server / profile -> revoke and regenerate the primary login key for profile at index.
    ServerRegenerateProfileKey(usize),
    /// Server / profile -> open Profile Settings modal for profile at index.
    ServerEditProfile(usize),
    /// Server / profile -> delete profile at index on the server.
    ServerDeleteProfile(usize),
    /// Server admin -> open enlarged Pair Device QR modal.
    ServerOpenQr,
    /// Server admin -> close Pair Device QR modal.
    ServerCloseQr,
    /// Server admin -> the QR code is of the key for the app, or of the browser link.
    ServerQrMode(bool),
    /// Server admin -> copy current pairing string to clipboard.
    ServerCopyQr,
    /// Save the QR code as a picture.
    ServerSaveQr,
    /// Server admin -> dismiss the one-time newly created key/QR banner.
    ServerDismissKey,
    /// Server / client -> clear local cached cores, ROMs, and artwork.
    ServerClearCache,
    /// Server admin -> refresh sign-in settings, diagnostics, and logins.
    ServerRefreshSignIn,
    /// Open the screen of the live rooms.
    LiveRooms,
    /// Server admin -> test `"oidc"` or `"proxy"`.
    ServerTestSignIn(&'static str),
    /// Server admin -> edit a text/number/secret sign-in setting at index.
    ServerEditSignIn(usize),
    /// Server admin -> toggle a boolean sign-in setting at index.
    ServerToggleSignIn(usize),
    /// Server admin -> open default policy modal for newly auto-created external-auth users.
    ServerEditNewUserPolicy,
    /// Server admin -> open Profile Settings modal for the profile of external login at index.
    ServerEditLoginProfile(usize),
    /// Server admin -> patch login at index (`"approve"`, `"admin"`, `"disable"`, `"unbind"`).
    ServerPatchProfile {
        /// Login index inside `ServerSignInInfo::logins`.
        index: usize,
        /// Action name.
        action: &'static str,
    },
    /// Background scrape / scan notification strip button (`Cancel`, `Close`, or `Try Again`).
    Scan(crate::meta_ui::ScanHit),
}

#[derive(Clone, Copy, Debug)]
enum BezelEdge {
    PortraitDeck,
    LandscapeLeft,
    LandscapeRight,
}

#[derive(Clone, Copy, Debug)]
enum TouchDrag {
    Control { idx: usize, ox: f32, oy: f32 },
    Screen { ox: f32, oy: f32 },
    ScreenResize { corner: crate::mobile::ScreenCorner, anchor: (f32, f32) },
    Bezel { edge: BezelEdge, grab_offset: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CustomDrag {
    Wheel,
    Value,
}

struct WheelCache {
    diameter: u32,
    image: Image,
}

/// Draw state and click hit-map of the Settings screen.
#[derive(Default)]
pub struct SetupView {
    /// Clickable areas in draw order (last wins).
    pub hits: Vec<(Rect, Hit)>,
    /// Currently hovered hit rectangle under the mouse pointer.
    pub hover_rect: Option<Rect>,
    /// Host display scale, safe-area insets, and primary touch mode.
    pub display: DisplayMetrics,
    /// User-toggled Mobile Mode override (synced from `Settings::mobile_mode`).
    mobile_mode: bool,
    /// GPU-only entrance fade when opening Settings or switching categories.
    pub anim: crate::anim::SetupAnim,
    scrolled: f32,
    max_scroll: f32,
    scroll_over: crate::mobile::Overscroll,
    follow: bool,
    page: String,
    art: ControllerArt,
    mobile_cat_strip: Rect,
    cat_scroll: f32,
    cat_max_scroll: f32,
    cat_over: crate::mobile::Overscroll,
    last_mobile_cat: Option<Category>,
    touch_sys_strip: Rect,
    touch_sys_scroll: f32,
    touch_sys_max_scroll: f32,
    touch_sys_over: crate::mobile::Overscroll,
    gamepad_scope_strip: Rect,
    gamepad_scope_scroll: f32,
    gamepad_scope_max_scroll: f32,
    gamepad_scope_over: crate::mobile::Overscroll,
    last_u: f32,
    touch_preview_rect: Rect,
    touch_preview_vp: Option<ViewportLayout>,
    touch_dragging: Option<TouchDrag>,
    touch_rgba: Vec<u8>,
    system_icons: Vec<Option<Image>>,
    wheel_rect: Rect,
    /// The slider that a pointer holds: its row, its track and where it is.
    sliding: Option<(usize, Rect, f32)>,
    val_slider_rect: Rect,
    custom_dragging: Option<CustomDrag>,
    wheel_cache: Option<WheelCache>,
    state_thumbs: crate::saves_view::StateThumbCache,
    core_summaries: std::collections::HashMap<String, String>,
    docs_viewport_h: f32,
}

impl SetupView {
    /// Resets transient scroll/drag/focus navigation when reopening Settings while preserving
    /// expensive rasterized caches (controller SVGs, system PNGs, color wheel, touch buffer).
    pub fn reset_navigation(&mut self) {
        self.hits.clear();
        self.scrolled = 0.0;
        self.max_scroll = 0.0;
        self.scroll_over = crate::mobile::Overscroll::default();
        self.follow = false;
        self.page.clear();
        self.cat_scroll = 0.0;
        self.cat_max_scroll = 0.0;
        self.cat_over = crate::mobile::Overscroll::default();
        self.last_mobile_cat = None;
        self.touch_sys_scroll = 0.0;
        self.touch_sys_max_scroll = 0.0;
        self.touch_sys_over = crate::mobile::Overscroll::default();
        self.gamepad_scope_scroll = 0.0;
        self.gamepad_scope_max_scroll = 0.0;
        self.gamepad_scope_over = crate::mobile::Overscroll::default();
        self.touch_dragging = None;
        self.custom_dragging = None;
        self.state_thumbs.clear();
        self.core_summaries.clear();
    }

    /// Invalidates cached core-profile summary text after Core Settings mutations.
    pub fn clear_core_summaries(&mut self) {
        self.core_summaries.clear();
    }
    /// Whether this view is currently rendering in mobile handheld layout.
    #[must_use]
    pub fn is_mobile_mode(&self) -> bool {
        self.mobile_mode || self.display.touch
    }

    fn ensure_system_icons(&mut self) {
        if self.system_icons.len() != SYSTEMS.len() {
            self.system_icons =
                SYSTEMS.iter().map(|s| s.icon_png().and_then(|b| Image::png(&b))).collect();
        }
    }

    fn ensure_wheel_image(&mut self, diameter: u32) -> &Image {
        let d = diameter.clamp(80, 360);
        let rebuild = self.wheel_cache.as_ref().is_none_or(|c| c.diameter != d);
        if rebuild {
            let mut rgba = vec![0u8; (d * d * 4) as usize];
            let half = d as f32 * 0.5;
            let radius = (half - 1.0).max(1.0);
            for py in 0..d {
                let dy = py as f32 + 0.5 - half;
                let row_base = (py * d * 4) as usize;
                for px in 0..d {
                    let dx = px as f32 + 0.5 - half;
                    let dist = dx.hypot(dy);
                    if dist <= radius + 1.0 {
                        let sat = (dist / radius).min(1.0);
                        let hue = dy.atan2(dx).to_degrees().rem_euclid(360.0);
                        let col = hsv_to_rgb(hue, sat, 1.0);
                        let cov = (radius + 0.5 - dist).clamp(0.0, 1.0);
                        let a = (cov * 255.0).round() as u8;
                        let off = row_base + (px * 4) as usize;
                        rgba[off] = col.0;
                        rgba[off + 1] = col.1;
                        rgba[off + 2] = col.2;
                        rgba[off + 3] = a;
                    }
                }
            }
            self.wheel_cache = Some(WheelCache { diameter: d, image: Image::new(rgba, (d, d)) });
        }
        &self.wheel_cache.as_ref().expect("wheel cache populated").image
    }

    /// Direct 1:1 pointer drag handler for the Custom Theme HSV color wheel and brightness slider.
    /// Returns `true` when the pointer was captured by the wheel or slider.
    pub fn handle_custom_theme_drag(
        &mut self,
        phase: DragPhase,
        at: (f64, f64),
        setup: &mut Setup,
        settings: &mut Settings,
    ) -> bool {
        if setup.confirm.is_some()
            || setup.category != Category::Appearance
            || !setup.custom_theme_open
        {
            self.custom_dragging = None;
            return false;
        }
        let pt = (at.0 as f32, at.1 as f32);
        let apply_wheel = |wheel: Rect, setup: &mut Setup, settings: &mut Settings| {
            let cx = wheel.x + wheel.w * 0.5;
            let cy = wheel.y + wheel.h * 0.5;
            let r = (wheel.w.min(wheel.h) * 0.5).max(1.0);
            let dx = pt.0 - cx;
            let dy = pt.1 - cy;
            let h = dy.atan2(dx).to_degrees().rem_euclid(360.0);
            let s = (dx.hypot(dy) / r).clamp(0.0, 1.0);
            let v = setup.custom_hsv.2;
            setup.custom_hsv = (h, s, v);
            settings.theme.custom.set(setup.custom_theme_slot, hsv_to_rgb(h, s, v));
            settings.theme.mode = Some(ThemeMode::Custom);
        };
        let apply_val = |bar: Rect, setup: &mut Setup, settings: &mut Settings| {
            let v = ((pt.0 - bar.x) / bar.w.max(1.0)).clamp(0.0, 1.0);
            let (h, s, _) = setup.custom_hsv;
            setup.custom_hsv = (h, s, v);
            settings.theme.custom.set(setup.custom_theme_slot, hsv_to_rgb(h, s, v));
            settings.theme.mode = Some(ThemeMode::Custom);
        };
        match phase {
            DragPhase::Start => {
                let w = self.wheel_rect;
                if w.w > 1.0 && w.h > 1.0 {
                    let cx = w.x + w.w * 0.5;
                    let cy = w.y + w.h * 0.5;
                    let r = w.w.min(w.h) * 0.5;
                    if (pt.0 - cx).hypot(pt.1 - cy) <= r + (12.0 * self.last_u.max(1.0)) {
                        self.custom_dragging = Some(CustomDrag::Wheel);
                        apply_wheel(w, setup, settings);
                        return true;
                    }
                }
                let b = self.val_slider_rect;
                if b.w > 1.0 && b.h > 1.0 {
                    let slop = 14.0 * self.last_u.max(1.0);
                    let hit = Rect::new(b.x - slop, b.y - slop, b.w + slop * 2.0, b.h + slop * 2.0);
                    if hit.contains(pt) {
                        self.custom_dragging = Some(CustomDrag::Value);
                        apply_val(b, setup, settings);
                        return true;
                    }
                }
                false
            }
            DragPhase::Move => match self.custom_dragging {
                Some(CustomDrag::Wheel) => {
                    apply_wheel(self.wheel_rect, setup, settings);
                    true
                }
                Some(CustomDrag::Value) => {
                    apply_val(self.val_slider_rect, setup, settings);
                    true
                }
                None => false,
            },
            DragPhase::End => self.custom_dragging.take().is_some(),
        }
    }

    /// A pointer holds a slider, moves it and lets it go.
    pub fn handle_slider_drag(
        &mut self,
        phase: DragPhase,
        at: (f64, f64),
        setup: &mut Setup,
    ) -> bool {
        let at = (at.0 as f32, at.1 as f32);
        if phase == DragPhase::Start {
            let hit = self.hits.iter().rev().find(|(rect, _)| rect.contains(at)).copied();
            self.sliding = match hit {
                Some((track, Hit::CoreSettings(CoreSettingsHit::SlideSetting(idx)))) => {
                    Some((idx, track, 0.0))
                }
                _ => None,
            };
        }
        let Some((idx, track, mut to)) = self.sliding else { return false };
        if phase == DragPhase::End {
            self.sliding = None;
        } else {
            to = (at.0 - track.x) / track.w.max(1.0);
            self.sliding = Some((idx, track, to));
        }
        setup.slide_profile_setting(idx, to, phase == DragPhase::End);
        true
    }

    /// Direct 1:1 pointer drag handler for repositioning touch controls inside the preview or
    /// fullscreen editor. Returns `true` when the pointer was captured by a touch control.
    pub fn handle_touch_drag(
        &mut self,
        phase: DragPhase,
        at: (f64, f64),
        setup: &mut Setup,
    ) -> bool {
        let in_touch = (setup.category == Category::Controllers
            && (setup.touch_fullscreen || setup.mobile_ctrl_tab == MobileCtrlTab::Touch))
            || (setup.category == Category::CoreSettings
                && matches!(
                    setup.core_settings.page,
                    CoreSettingsPage::Edit { tab: ProfileEditorTab::Touch, .. }
                ));
        if setup.confirm.is_some() || !in_touch {
            self.touch_dragging = None;
            return false;
        }
        let Some(vp) = self.touch_preview_vp else {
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
                // Let floating toolbar buttons in fullscreen mode stay clickable.
                if setup.touch_fullscreen && self.hits.iter().rev().any(|(r, _)| r.contains(pt)) {
                    return false;
                }
                let local = (pt.0 - rect.x, pt.1 - rect.y);
                let u_px = self.last_u.max(1.0);
                let slop = (20.0 * u_px).max(24.0);
                // 1. Controls always take highest priority so buttons never lose grabs.
                if let Some(idx) = setup.touch_layout.hit_test(local, &vp, slop) {
                    let ctrl = &setup.touch_layout.controls(vp.orientation)[idx];
                    let (cx, cy, _, _) = TouchLayout::control_bounds(ctrl, &vp);
                    setup.touch_selected = Some(ctrl.id.clone());
                    setup.touch_orient = vp.orientation;
                    self.touch_dragging =
                        Some(TouchDrag::Control { idx, ox: local.0 - cx, oy: local.1 - cy });
                    return true;
                }
                // 2. Corner resize handles on the game screen box let the player drag-resize it directly.
                let corner_slop = (22.0 * u_px).max(24.0);
                if let Some((corner, anchor)) =
                    crate::mobile::hit_screen_corner(local, vp.game_rect, corner_slop)
                {
                    setup.touch_selected = Some("screen".into());
                    setup.touch_orient = vp.orientation;
                    self.touch_dragging = Some(TouchDrag::ScreenResize { corner, anchor });
                    return true;
                }
                // 3. In Bezel mode, dragging the bezel trim bar or empty bezel surface resizes it.
                if setup.touch_layout.mode == TouchMode::Bezel {
                    let edge_slop = (24.0 * u_px).max(26.0);
                    match vp.orientation {
                        TouchOrientation::Portrait => {
                            let deck_y = vp.bezel_split[1];
                            if local.1 >= deck_y - edge_slop {
                                setup.touch_selected = Some("bezel".into());
                                setup.touch_orient = vp.orientation;
                                self.touch_dragging = Some(TouchDrag::Bezel {
                                    edge: BezelEdge::PortraitDeck,
                                    grab_offset: local.1 - deck_y,
                                });
                                return true;
                            }
                        }
                        TouchOrientation::Landscape => {
                            let left_x = vp.bezel_split[0];
                            let right_x = vp.bezel_split[2];
                            if local.0 <= left_x + edge_slop {
                                setup.touch_selected = Some("bezel".into());
                                setup.touch_orient = vp.orientation;
                                self.touch_dragging = Some(TouchDrag::Bezel {
                                    edge: BezelEdge::LandscapeLeft,
                                    grab_offset: local.0 - left_x,
                                });
                                return true;
                            }
                            if local.0 >= right_x - edge_slop {
                                setup.touch_selected = Some("bezel".into());
                                setup.touch_orient = vp.orientation;
                                self.touch_dragging = Some(TouchDrag::Bezel {
                                    edge: BezelEdge::LandscapeRight,
                                    grab_offset: local.0 - right_x,
                                });
                                return true;
                            }
                        }
                    }
                }
                // 3. Dragging the game screen itself relocates it (in both Overlay and Bezel).
                let [gx, gy, gw, gh] = vp.game_rect;
                if local.0 >= gx && local.0 <= gx + gw && local.1 >= gy && local.1 <= gy + gh {
                    let cx = gx + gw * 0.5;
                    let cy = gy + gh * 0.5;
                    let cur_scale =
                        setup.touch_layout.screen(vp.orientation).map_or(1.0, |s| s.scale);
                    let nx = ((cx - vp.safe[0]) / vp.safe[2].max(1.0)).clamp(0.0, 1.0);
                    let ny = ((cy - vp.safe[1]) / vp.safe[3].max(1.0)).clamp(0.0, 1.0);
                    setup.touch_layout.set_screen(
                        vp.orientation,
                        Some(ScreenPlacement { x: nx, y: ny, scale: cur_scale }),
                    );
                    setup.touch_selected = Some("screen".into());
                    setup.touch_orient = vp.orientation;
                    self.touch_dragging =
                        Some(TouchDrag::Screen { ox: local.0 - cx, oy: local.1 - cy });
                    return true;
                }
                false
            }
            DragPhase::Move => {
                let Some(drag) = self.touch_dragging else { return false };
                match drag {
                    TouchDrag::Control { idx, ox, oy } => {
                        let local = (pt.0 - rect.x - ox, pt.1 - rect.y - oy);
                        let nx = ((local.0 - vp.safe[0]) / vp.safe[2].max(1.0)).clamp(0.04, 0.96);
                        let ny = ((local.1 - vp.safe[1]) / vp.safe[3].max(1.0)).clamp(0.04, 0.96);
                        if let Some(ctrl) =
                            setup.touch_layout.controls_mut(vp.orientation).get_mut(idx)
                        {
                            ctrl.x = nx;
                            ctrl.y = ny;
                        }
                    }
                    TouchDrag::Screen { ox, oy } => {
                        let local = (pt.0 - rect.x - ox, pt.1 - rect.y - oy);
                        let nx = ((local.0 - vp.safe[0]) / vp.safe[2].max(1.0)).clamp(0.0, 1.0);
                        let ny = ((local.1 - vp.safe[1]) / vp.safe[3].max(1.0)).clamp(0.0, 1.0);
                        let scale =
                            setup.touch_layout.screen(vp.orientation).map_or(1.0, |s| s.scale);
                        setup.touch_layout.set_screen(
                            vp.orientation,
                            Some(ScreenPlacement { x: nx, y: ny, scale }),
                        );
                    }
                    TouchDrag::ScreenResize { corner, anchor } => {
                        let local = (pt.0 - rect.x, pt.1 - rect.y);
                        let placed =
                            crate::mobile::resize_screen_from_corner(&vp, corner, anchor, local);
                        setup.touch_layout.set_screen(vp.orientation, Some(placed));
                    }
                    TouchDrag::Bezel { edge, grab_offset } => {
                        let local = (pt.0 - rect.x, pt.1 - rect.y);
                        let ratio = match edge {
                            BezelEdge::PortraitDeck => {
                                let target_y = local.1 - grab_offset;
                                1.0 - (target_y - vp.safe[1]) / vp.safe[3].max(1.0)
                            }
                            BezelEdge::LandscapeLeft => {
                                let target_x = local.0 - grab_offset;
                                (target_x - vp.safe[0]) / vp.safe[2].max(1.0)
                            }
                            BezelEdge::LandscapeRight => {
                                let target_x = local.0 - grab_offset;
                                (vp.safe[0] + vp.safe[2] - target_x) / vp.safe[2].max(1.0)
                            }
                        };
                        setup.touch_layout.set_bezel_ratio(vp.orientation, Some(ratio));
                    }
                }
                true
            }
            DragPhase::End => {
                if self.touch_dragging.take().is_some() {
                    setup.save_touch_layout();
                    return true;
                }
                false
            }
        }
    }
    /// Keep the focused row visible after keyboard/gamepad movement.
    pub fn follow(&mut self) {
        self.follow = true;
    }

    /// Scroll vertically by wheel or touch drag.
    pub fn scroll(&mut self, by: f32) {
        if self.display.touch || self.mobile_mode {
            let u = self.last_u.max(1.0);
            self.scroll_over.apply(&mut self.scrolled, self.max_scroll, by, 72.0 * u);
        } else {
            self.scrolled = (self.scrolled + by).max(0.0);
        }
        self.follow = false;
    }

    /// Applies a gamepad or navigation scroll command inside `Settings -> Docs`.
    pub fn apply_docs_scroll(&mut self, cmd: crate::docs_viewer::DocsScroll) {
        let u = self.last_u.max(1.0);
        match cmd {
            crate::docs_viewer::DocsScroll::Top => {
                self.scrolled = 0.0;
                self.scroll_over.reset();
            }
            crate::docs_viewer::DocsScroll::Delta(px) => {
                self.scrolled = (self.scrolled + px as f32 * u).clamp(0.0, self.max_scroll);
                self.follow = false;
            }
            crate::docs_viewer::DocsScroll::PagePercent(pct) => {
                let page_h = self.docs_viewport_h.max(240.0 * u);
                let frac = pct as f32 / 100.0;
                self.scrolled = (self.scrolled + page_h * frac).clamp(0.0, self.max_scroll);
                self.follow = false;
            }
        }
    }

    /// Scroll horizontal mobile strips (category pills, touch systems, gamepad scopes).
    pub fn scroll_x(&mut self, origin: (f64, f64), by: f32) -> bool {
        let pt = (origin.0 as f32, origin.1 as f32);
        let u = self.last_u.max(1.0);
        let elastic = self.display.touch || self.mobile_mode;
        if self.mobile_cat_strip.contains(pt) {
            if elastic {
                self.cat_over.apply(&mut self.cat_scroll, self.cat_max_scroll, by, 54.0 * u);
            } else {
                self.cat_scroll = (self.cat_scroll + by).clamp(0.0, self.cat_max_scroll);
            }
            return true;
        }
        if self.touch_sys_strip.contains(pt) {
            if elastic {
                self.touch_sys_over.apply(
                    &mut self.touch_sys_scroll,
                    self.touch_sys_max_scroll,
                    by,
                    54.0 * u,
                );
            } else {
                self.touch_sys_scroll =
                    (self.touch_sys_scroll + by).clamp(0.0, self.touch_sys_max_scroll);
            }
            return true;
        }
        if self.gamepad_scope_strip.contains(pt) {
            if elastic {
                self.gamepad_scope_over.apply(
                    &mut self.gamepad_scope_scroll,
                    self.gamepad_scope_max_scroll,
                    by,
                    54.0 * u,
                );
            } else {
                self.gamepad_scope_scroll =
                    (self.gamepad_scope_scroll + by).clamp(0.0, self.gamepad_scope_max_scroll);
            }
            return true;
        }
        false
    }

    /// Catches any active inertial flings when a finger touches down on Settings.
    pub fn touch_down(&mut self) {
        self.scroll_over.touch_down();
        self.cat_over.touch_down();
        self.touch_sys_over.touch_down();
        self.gamepad_scope_over.touch_down();
    }

    /// Stops any active inertial flings (e.g. on tap or gamepad navigation).
    pub fn stop_flings(&mut self) {
        self.scroll_over.stop_fling();
        self.cat_over.stop_fling();
        self.touch_sys_over.stop_fling();
        self.gamepad_scope_over.stop_fling();
    }

    /// Updates the hovered hit rectangle for mouse tracking; returns `(interactive, changed)`.
    pub fn set_hover(&mut self, at: Option<(f64, f64)>) -> (bool, bool) {
        let next = at.and_then(|(x, y)| {
            let pos = (x as f32, y as f32);
            self.hits.iter().rev().find_map(|(rect, hit)| {
                if !rect.contains(pos) {
                    return None;
                }
                if matches!(hit, Hit::Outside | Hit::Panel) {
                    return None;
                }
                Some(*rect)
            })
        });
        let changed = false;
        self.hover_rect = next;
        (next.is_some(), changed)
    }

    /// Releases active rubber-band pulls and starts inertial fling coasting on GPU.
    pub fn scroll_end(&mut self, gpu: bool) -> bool {
        if !gpu {
            let had_over = self.scroll_over.offset != 0.0
                || self.cat_over.offset != 0.0
                || self.touch_sys_over.offset != 0.0
                || self.gamepad_scope_over.offset != 0.0;
            self.scroll_over.reset();
            self.cat_over.reset();
            self.touch_sys_over.reset();
            self.gamepad_scope_over.reset();
            return had_over;
        }
        self.scroll_over.release();
        self.cat_over.release();
        self.touch_sys_over.release();
        self.gamepad_scope_over.release();
        self.is_animating()
    }

    /// Advances inertial coasting, overscroll spring-back, and GPU panel fade animations.
    pub fn tick(&mut self, now: forge_app::clock::Instant, gpu: bool) -> bool {
        self.scroll_over.tick_pos(&mut self.scrolled, self.max_scroll, now)
            | self.cat_over.tick_pos(&mut self.cat_scroll, self.cat_max_scroll, now)
            | self.touch_sys_over.tick_pos(
                &mut self.touch_sys_scroll,
                self.touch_sys_max_scroll,
                now,
            )
            | self.gamepad_scope_over.tick_pos(
                &mut self.gamepad_scope_scroll,
                self.gamepad_scope_max_scroll,
                now,
            )
            | self.anim.tick(now, gpu)
    }

    /// Whether any elastic overscroll or GPU animation is currently running.
    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.scroll_over.is_animating()
            || self.cat_over.is_animating()
            || self.touch_sys_over.is_animating()
            || self.gamepad_scope_over.is_animating()
            || self.anim.panel_fade.is_active()
    }

    /// Monotonic deadline for the next animation frame (strictly `None` when idle or on CPU).
    #[must_use]
    pub fn next_frame(&self, gpu: bool) -> Option<forge_app::clock::Instant> {
        if !gpu {
            return None;
        }
        [
            self.scroll_over.next_frame(),
            self.cat_over.next_frame(),
            self.touch_sys_over.next_frame(),
            self.gamepad_scope_over.next_frame(),
            self.anim.next_frame(true),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Clears cached controller diagrams (e.g. after hot-swapping a core).
    pub fn clear_art(&mut self) {
        self.art.clear();
    }

    /// Clears cached savestate thumbnails (e.g. after deleting a slot).
    pub fn clear_state_thumbs(&mut self) {
        self.state_thumbs.clear();
    }

    /// Returns the topmost hit target at `at`.
    pub fn hit(&self, at: (f32, f32)) -> Option<Hit> {
        self.hits.iter().rev().find(|(rect, _)| rect.contains(at)).map(|&(_, hit)| hit)
    }

    /// Draws the entire Settings screen.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        setup: &Setup,
        settings: &Settings,
    ) {
        if theme.style == UiStyle::Forge01 {
            // FORGE-01 machines every corner of the engineering deck to a hard 3px.
            let fm = crate::mobile::FrameMetrics::compute(
                canvas.size(),
                self.display,
                setup.facts.android || settings.mobile_mode,
            );
            let u = if fm.mobile { fm.u } else { theme.unit(canvas.size()) };
            canvas.set_radius_cap(Some(3.0 * u));
            self.draw_screen(canvas, text, theme, setup, settings);
            canvas.set_radius_cap(None);
        } else {
            self.draw_screen(canvas, text, theme, setup, settings);
        }
    }

    fn draw_screen(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        setup: &Setup,
        settings: &Settings,
    ) {
        self.mobile_mode = settings.mobile_mode;
        let fm = crate::mobile::FrameMetrics::compute(
            canvas.size(),
            self.display,
            setup.facts.android || settings.mobile_mode,
        );
        text.set_least(fm.least_text());
        if fm.mobile {
            self.draw_mobile(canvas, text, theme, setup, settings, fm);
            return;
        }
        let (c, s) = (&theme.colours, &theme.sizes);
        let size = canvas.size();
        let u = theme.unit(size);
        self.last_u = u;
        self.hits.clear();
        self.touch_sys_strip = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.gamepad_scope_strip = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.touch_preview_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.touch_preview_vp = None;
        self.wheel_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.val_slider_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        crate::style::draw_backdrop(
            canvas,
            Rect::new(0.0, 0.0, size.0, size.1),
            theme,
            u,
            None,
            c.accent,
        );

        if (setup.category == Category::Controllers || setup.category == Category::CoreSettings)
            && setup.touch_fullscreen
        {
            self.draw_mobile_touch_fullscreen(canvas, text, theme, fm, setup);
            return;
        }

        let page_key = format!(
            "{}:{:?}:{:?}:{:?}",
            setup.title(),
            setup.category,
            setup.core_settings.page,
            setup.saves.page
        );
        if page_key != self.page {
            self.page = page_key;
            self.scrolled = 0.0;
            self.scroll_over.reset();
            self.follow = true;
        }

        if theme.style == UiStyle::Forge01 {
            self.draw_f01_desktop(canvas, text, theme, setup, settings, u);
            return;
        }

        // Top bar
        let bar = Rect::new(0.0, 0.0, size.0, 62.0 * u);
        canvas.fill(bar, c.panel);
        if theme.style == UiStyle::Kart {
            crate::style::draw_kart_stripe(
                canvas,
                Rect::new(bar.x, bar.y, bar.w, (3.0 * u).max(3.0)),
            );
        }
        canvas.fill(Rect::new(0.0, bar.h - 1.0, bar.w, 1.0), c.high);
        self.hits.push((bar, Hit::TitleBarDrag));
        let gap = s.gap * u;
        let by = bar.y + bar.h / 2.0 + 7.0 * u;
        let head_icon = match setup.page {
            Page::Main => ui::GEAR,
            _ => ui::FOLDER_OPEN,
        };
        let is_folio = theme.style == UiStyle::Folio;
        let is_kart = theme.style == UiStyle::Kart;
        let head_face = if is_folio { Face::SerifBold } else { Face::Bold };
        text.draw(canvas, (gap * 1.3, by), head_icon, 22.0 * u, Face::Icons, c.accent);
        text.draw(canvas, (gap * 1.3 + 30.0 * u, by), &setup.title(), 22.0 * u, head_face, c.text);

        // Client-side window buttons (hidden in fullscreen and on Android).
        let right_edge = if !setup.facts.is_fullscreen && !setup.facts.android && crate::OWN_WINDOW
        {
            let ([min_r, max_r, close_r], next_right) = crate::draw::draw_window_controls(
                canvas,
                text,
                bar,
                u,
                setup.facts.is_maximized,
                c,
            );
            self.hits.push((min_r, Hit::WinMinimize));
            self.hits.push((max_r, Hit::WinMaximize));
            self.hits.push((close_r, Hit::WinClose));
            next_right
        } else {
            bar.w - gap * 1.2
        };

        let back_label = setup.back_button_label();
        let bw = text.width(back_label, 14.5 * u, Face::Bold) + 46.0 * u;
        let back_r = Rect::new(right_edge - bw, bar.y + 13.0 * u, bw, 36.0 * u);
        let back_rad = if is_kart {
            6.0 * u
        } else if is_folio {
            7.0 * u
        } else {
            9.0 * u
        };
        canvas.rounded(back_r, back_rad, c.raised);
        if is_folio || is_kart {
            canvas.outline(back_r, back_rad, 1.0, c.high);
        }
        text.draw(
            canvas,
            (back_r.x + 12.0 * u, back_r.y + 24.0 * u),
            ui::ARROW_LEFT,
            15.0 * u,
            Face::Icons,
            c.text,
        );
        text.draw(
            canvas,
            (back_r.x + 32.0 * u, back_r.y + 24.0 * u),
            back_label,
            14.5 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((back_r, Hit::Back));

        let bottom_h = 44.0 * u;
        let body = Rect::new(0.0, bar.h, size.0, size.1 - bar.h - bottom_h);

        if matches!(setup.page, Page::Main) {
            let side_w = (224.0 * u).min(body.w * 0.27);
            let side = Rect::new(gap, body.y + gap, side_w, body.h - gap * 2.0);
            let anim_settle =
                if canvas.is_gpu() { (1.0 - self.anim.panel_fade.eased()) * 8.0 * u } else { 0.0 };
            let mut main_top = body.y + gap + anim_settle;
            let main_x = side.x + side.w + gap;
            let main_w = (body.w - side.w - gap * 3.0).max(200.0 * u);

            // Prominent "Restart Required to Apply" section whenever any restart-only setting flipped.
            if !setup.facts.restart_required.is_empty() {
                let warn = Rgba::hex(0xd99b26);
                let bh = 44.0 * u;
                let banner = Rect::new(main_x, main_top, main_w, bh);
                canvas.rounded(banner, 10.0 * u, warn.alpha(38));
                canvas.outline(banner, 10.0 * u, 1.5 * u, warn);
                let btn_w = 148.0 * u;
                let msg = crate::i18n::tf(
                    "settings.chrome.restart_required",
                    &[("list", &setup.facts.restart_required.join(", "))],
                );
                let fit = text.fit(
                    &msg,
                    13.5 * u,
                    Face::Bold,
                    (banner.w - btn_w - 44.0 * u).max(80.0 * u),
                );
                text.draw(
                    canvas,
                    (banner.x + 12.0 * u, banner.y + banner.h * 0.64),
                    ui::WARNING,
                    16.0 * u,
                    Face::Icons,
                    warn,
                );
                text.draw(
                    canvas,
                    (banner.x + 34.0 * u, banner.y + banner.h * 0.64),
                    &fit,
                    13.5 * u,
                    Face::Bold,
                    warn,
                );
                let btn = Rect::new(
                    banner.x + banner.w - btn_w - 6.0 * u,
                    banner.y + 6.0 * u,
                    btn_w,
                    banner.h - 12.0 * u,
                );
                canvas.rounded(btn, 7.0 * u, warn);
                text.draw_centred(
                    canvas,
                    (btn.x + btn.w / 2.0, btn.y + btn.h * 0.66),
                    if setup.facts.android {
                        crate::i18n::t("settings.chrome.close_to_restart")
                    } else {
                        crate::i18n::t("settings.chrome.restart_now")
                    },
                    12.5 * u,
                    Face::Bold,
                    Rgba::hex(0x0b1017),
                );
                self.hits.push((btn, Hit::RestartApp));
                main_top += bh + 10.0 * u;
            }
            main_top += self.draw_background_notice(
                canvas,
                text,
                theme,
                u,
                (main_x, main_top, main_w),
                setup,
            );

            let main = Rect::new(
                main_x,
                main_top,
                main_w,
                (body.y + body.h - gap - main_top).max(160.0 * u),
            );
            self.draw_sidebar(
                canvas,
                text,
                theme,
                u,
                side,
                setup.category,
                setup.sidebar_focus,
                setup.sidebar_restore_focus,
                setup.facts.android,
                setup.facts.server_mode,
            );
            match setup.category {
                Category::Library => {
                    let rows = setup.rows(settings);
                    let sel = if setup.sidebar_focus { usize::MAX } else { setup.shown_chosen() };
                    self.draw_rows(canvas, text, theme, u, main, &rows, sel);
                }
                Category::Metadata => {
                    self.draw_metadata(canvas, text, theme, u, main, setup, settings)
                }
                Category::Controllers => {
                    self.draw_controllers(canvas, text, theme, u, main, setup, settings);
                }
                Category::Appearance => {
                    self.draw_appearance(canvas, text, theme, u, main, setup, settings);
                }
                Category::Cores => self.draw_cores(canvas, text, theme, u, main, setup, settings),
                Category::CoreSettings => {
                    self.draw_core_settings(canvas, text, theme, u, main, false, setup);
                }
                Category::Saves => {
                    self.draw_saves(canvas, text, theme, u, main, false, setup);
                }
                Category::Server => self.draw_server(canvas, text, theme, u, main, setup, settings),
                Category::Docs => {
                    self.draw_docs(canvas, text, theme, u, main, false, setup);
                }
                Category::About => self.draw_about(canvas, text, theme, u, main, setup),
            }
        } else {
            // Focused sub-page (Folders, Browser, Regions)
            let width = (body.w - 2.0 * gap).min(860.0 * u);
            let left = (body.w - width) / 2.0;
            let mut top = body.y + gap;
            let about = setup.about();
            if !about.is_empty() {
                for line in text.wrap(&about, 14.5 * u, Face::Regular, width, 2) {
                    top += 20.0 * u;
                    text.draw(canvas, (left, top), &line, 14.5 * u, Face::Regular, c.dim);
                }
                top += 10.0 * u;
            }
            if let Some(browser) = setup.browser() {
                top = self.draw_location(canvas, text, theme, u, (left, top, width), browser);
            }
            let area = Rect::new(left, top, width, (body.y + body.h - top - gap).max(120.0 * u));
            let rows = setup.rows(settings);
            self.draw_rows(canvas, text, theme, u, area, &rows, setup.shown_chosen());
        }

        // Bottom bar with PromptFont glyphs
        let bbar = Rect::new(0.0, size.1 - bottom_h, size.0, bottom_h);
        canvas.fill(bbar, c.panel);
        canvas.fill(Rect::new(0.0, bbar.y, bbar.w, 1.0), c.high);
        let bby = bbar.y + bbar.h / 2.0 + 5.5 * u;
        if let Some(said) = &setup.said {
            let fitted = text.fit(said, 14.0 * u, Face::Bold, bbar.w - 40.0 * u);
            text.draw(canvas, (22.0 * u, bby), &fitted, 14.0 * u, Face::Bold, c.accent);
        } else {
            let mut hx = 22.0 * u;
            let hints = bottom_hints(setup, settings);
            for (glyph, label) in hints {
                let gw = text.width(glyph, 16.0 * u, Face::Prompts);
                let lw = text.width(label, 14.0 * u, Face::Regular);
                text.draw(canvas, (hx, bby + 1.0 * u), glyph, 16.0 * u, Face::Prompts, c.accent);
                hx += gw + 6.0 * u;
                text.draw(canvas, (hx, bby), label, 14.0 * u, Face::Regular, c.dim);
                hx += lw + 20.0 * u;
            }
        }

        if let Some(confirm) = &setup.confirm {
            self.draw_confirm(canvas, text, theme, u, size, confirm);
        } else if let Some(pair) = &setup.server_pair {
            self.draw_server_pair_modal(canvas, text, theme, u, size, setup, pair);
        } else if let Some(ck) = &setup.create_key {
            self.draw_create_key_modal(canvas, text, theme, u, size, ck);
        } else if let Some(pe) = &setup.profile_edit {
            self.draw_profile_edit_modal(canvas, text, theme, u, size, pe);
        } else if setup.qr_open {
            self.draw_qr_modal(canvas, text, theme, u, size, setup);
        }
    }

    /// Touch-first responsive Settings screen for phones and small screens (portrait & landscape).
    #[allow(clippy::too_many_arguments)]
    fn draw_mobile(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        setup: &Setup,
        settings: &Settings,
        fm: crate::mobile::FrameMetrics,
    ) {
        let c = &theme.colours;
        let size = fm.size;
        let safe = fm.safe;
        let u = fm.u;
        self.last_u = u;
        self.hits.clear();
        self.touch_sys_strip = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.gamepad_scope_strip = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.touch_preview_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.touch_preview_vp = None;
        self.wheel_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        self.val_slider_rect = Rect::new(0.0, 0.0, 0.0, 0.0);
        crate::style::draw_backdrop(
            canvas,
            Rect::new(0.0, 0.0, size.0, size.1),
            theme,
            u,
            None,
            c.accent,
        );

        if (setup.category == Category::Controllers || setup.category == Category::CoreSettings)
            && setup.touch_fullscreen
        {
            self.draw_mobile_touch_fullscreen(canvas, text, theme, fm, setup);
            return;
        }

        let page_key = format!(
            "{}:{:?}:{:?}:{:?}",
            setup.title(),
            setup.category,
            setup.core_settings.page,
            setup.saves.page
        );
        if page_key != self.page {
            self.page = page_key;
            self.scrolled = 0.0;
            self.scroll_over.reset();
            self.follow = true;
        }

        let pad = 12.0 * u;
        let is_deck_main = theme.style == UiStyle::Deck && matches!(setup.page, Page::Main);
        let bottom_nav_h = if is_deck_main { 62.0 * u } else { 0.0 };
        let safe_bottom = (safe.y + safe.h - bottom_nav_h).max(safe.y + 140.0 * u);
        let row_sel = if setup.sidebar_focus { usize::MAX } else { setup.shown_chosen() };

        // All four shells (DECK, KART, FOLIO, FORGE-01) use the top horizontal category ribbon
        // on mobile across both portrait and landscape so all 8 categories stay inside safe-area
        // insets with zero cutoff.
        let f01 = theme.style == UiStyle::Forge01;
        let is_folio_main = theme.style == UiStyle::Folio && matches!(setup.page, Page::Main);
        let is_kart_main = theme.style == UiStyle::Kart && matches!(setup.page, Page::Main);
        if !fm.portrait
            && matches!(setup.page, Page::Main)
            && !is_deck_main
            && !f01
            && !is_folio_main
            && !is_kart_main
        {
            let side_w = 172.0 * u;
            let side_right = safe.x + side_w;
            canvas.fill(Rect::new(0.0, 0.0, side_right, size.1), c.panel);
            canvas.fill(Rect::new(side_right - 1.0, 0.0, 1.0, size.1), c.high);
            self.mobile_cat_strip = Rect::new(0.0, 0.0, 0.0, 0.0);

            // Top-left Back + Settings title inside the sidebar.
            let back_s = 36.0 * u;
            let back_r = Rect::new(safe.x + 10.0 * u, safe.y + 10.0 * u, back_s, back_s);
            canvas.rounded(back_r, 10.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (back_r.x + back_r.w * 0.5, back_r.y + back_r.h * 0.5 + 5.5 * u),
                ui::ARROW_LEFT,
                16.0 * u,
                Face::Icons,
                c.text,
            );
            self.hits.push((back_r, Hit::Back));
            text.draw(
                canvas,
                (back_r.x + back_r.w + 10.0 * u, back_r.y + back_r.h * 0.5 + 6.0 * u),
                crate::i18n::t("common.settings"),
                17.0 * u,
                Face::Bold,
                c.text,
            );

            // Vertical category buttons in the left sidebar.
            let cats = Category::visible(setup.facts.android);
            let mut cy = back_r.y + back_r.h + 12.0 * u;
            let cat_h = ((safe_bottom - cy - 10.0 * u) / cats.len() as f32 - 6.0 * u)
                .clamp(36.0 * u, 46.0 * u);
            for &cat in cats {
                let r = Rect::new(safe.x + 10.0 * u, cy, side_w - 20.0 * u, cat_h);
                let is_active = cat == setup.category;
                canvas.rounded(r, 10.0 * u, if is_active { c.accent } else { c.raised });
                if is_active && setup.sidebar_focus {
                    canvas.outline(r, 10.0 * u, 2.5 * u, Rgba::hex(0xffffff));
                }
                let fg = if is_active { c.on_accent } else { c.text };
                let base = r.y + r.h * 0.5 + 5.0 * u;
                text.draw(canvas, (r.x + 11.0 * u, base), cat.icon(), 15.0 * u, Face::Icons, fg);
                text.draw(canvas, (r.x + 33.0 * u, base), cat.label(), 13.5 * u, Face::Bold, fg);
                self.hits.push((r, Hit::Category(cat)));
                cy += cat_h + 6.0 * u;
            }

            // Right content pane gets full vertical height!
            let mut main_y = safe.y + 8.0 * u;
            let main_x = side_right + pad;
            let main_w = (safe.x + safe.w - pad - main_x).max(160.0 * u);
            if !setup.facts.restart_required.is_empty() {
                let warn = Rgba::hex(0xd99b26);
                let bh = 38.0 * u;
                let banner = Rect::new(main_x, main_y, main_w, bh);
                canvas.rounded(banner, 10.0 * u, warn.alpha(38));
                canvas.outline(banner, 10.0 * u, 1.5 * u, warn);
                let btn_w = 96.0 * u;
                let msg = format!("Restart: {}", setup.facts.restart_required.join(", "));
                let fit =
                    text.fit(&msg, 12.0 * u, Face::Bold, (banner.w - btn_w - 20.0 * u).max(60.0));
                text.draw(
                    canvas,
                    (banner.x + 10.0 * u, banner.y + banner.h * 0.64),
                    &fit,
                    12.0 * u,
                    Face::Bold,
                    warn,
                );
                let btn = Rect::new(
                    banner.x + banner.w - btn_w - 4.0 * u,
                    banner.y + 4.0 * u,
                    btn_w,
                    bh - 8.0 * u,
                );
                canvas.rounded(btn, 8.0 * u, warn);
                text.draw_centred(
                    canvas,
                    (btn.x + btn.w * 0.5, btn.y + btn.h * 0.66),
                    crate::i18n::t("common.restart"),
                    12.0 * u,
                    Face::Bold,
                    Rgba::hex(0x0b1017),
                );
                self.hits.push((btn, Hit::RestartApp));
                main_y += bh + 8.0 * u;
            }
            main_y += self.draw_background_notice(
                canvas,
                text,
                theme,
                u,
                (main_x, main_y, main_w),
                setup,
            );
            let main =
                Rect::new(main_x, main_y, main_w, (safe_bottom - main_y - 8.0 * u).max(100.0 * u));
            match setup.category {
                Category::Library => {
                    let rows = setup.rows(settings);
                    self.draw_rows(canvas, text, theme, u, main, &rows, row_sel);
                }
                Category::Metadata => {
                    self.draw_mobile_metadata(canvas, text, theme, u, main, setup, settings);
                }
                Category::Controllers => {
                    self.draw_mobile_controllers(canvas, text, theme, fm, main, setup);
                }
                Category::Appearance => {
                    self.draw_mobile_appearance(canvas, text, theme, u, main, setup, settings);
                }
                Category::Cores => {
                    self.draw_mobile_cores(canvas, text, theme, u, main, setup, settings);
                }
                Category::CoreSettings => {
                    self.draw_core_settings(canvas, text, theme, u, main, true, setup);
                }
                Category::Saves => {
                    self.draw_saves(canvas, text, theme, u, main, true, setup);
                }
                Category::Server => self.draw_server(canvas, text, theme, u, main, setup, settings),
                Category::Docs => {
                    self.draw_docs(canvas, text, theme, u, main, true, setup);
                }
                Category::About => {
                    self.draw_mobile_about(canvas, text, theme, u, main, setup);
                }
            }
            if let Some(said) = &setup.said {
                let toast_h = 34.0 * u;
                let max_w = (main_w - 24.0 * u).min(420.0 * u);
                let fit = text.fit(said, 12.5 * u, Face::Bold, max_w - 24.0 * u);
                let tw = (text.width(&fit, 12.5 * u, Face::Bold) + 24.0 * u).min(max_w);
                let tr = Rect::new(
                    main_x + (main_w - tw) * 0.5,
                    safe_bottom - toast_h - 8.0 * u,
                    tw,
                    toast_h,
                );
                canvas.rounded(tr, 17.0 * u, c.accent);
                text.draw_centred(
                    canvas,
                    (tr.x + tr.w * 0.5, tr.y + tr.h * 0.5 + 4.5 * u),
                    &fit,
                    12.5 * u,
                    Face::Bold,
                    c.on_accent,
                );
            }
            if let Some(confirm) = &setup.confirm {
                self.draw_mobile_confirm(canvas, text, theme, fm, confirm);
            } else if let Some(pair) = &setup.server_pair {
                self.draw_server_pair_modal(canvas, text, theme, u, size, setup, pair);
            } else if let Some(ck) = &setup.create_key {
                self.draw_create_key_modal(canvas, text, theme, u, size, ck);
            } else if let Some(pe) = &setup.profile_edit {
                self.draw_profile_edit_modal(canvas, text, theme, u, size, pe);
            } else if setup.qr_open {
                self.draw_qr_modal(canvas, text, theme, u, size, setup);
            }
            return;
        }

        // Portrait / DECK Mobile (or sub-pages): top header bar + horizontal category pills.
        let header_h = if f01 { 56.0 * u } else { 54.0 * u };
        let header_bottom = safe.y + header_h;
        let light_bg = crate::style::is_light(c.background);
        let f01_compact = f01 && !fm.portrait && safe.h < 480.0 * u;
        let mut f01_rail = (0.0, 0.0);
        if f01 {
            f01_rail =
                self.draw_f01_mobile_header(canvas, text, theme, setup, fm, header_h, f01_compact);
        } else {
            let hdr_fill = if is_deck_main {
                if light_bg { Rgba(255, 255, 255, 232) } else { Rgba(13, 20, 34, 224) }
            } else {
                c.panel
            };
            canvas.fill(Rect::new(0.0, 0.0, size.0, header_bottom), hdr_fill);
            canvas.fill(Rect::new(0.0, header_bottom - 1.0, size.0, 1.0), c.high);
            if !setup.facts.is_fullscreen && !setup.facts.android && crate::OWN_WINDOW {
                self.hits.push((Rect::new(0.0, 0.0, size.0, header_bottom), Hit::TitleBarDrag));
            }
            let back_s = 40.0 * u;
            let back_r =
                Rect::new(safe.x + pad, safe.y + (header_h - back_s) * 0.5, back_s, back_s);
            canvas.rounded(back_r, if is_deck_main { back_s * 0.5 } else { 12.0 * u }, c.raised);
            text.draw_centred(
                canvas,
                (back_r.x + back_r.w * 0.5, back_r.y + back_r.h * 0.5 + 6.0 * u),
                ui::ARROW_LEFT,
                17.0 * u,
                Face::Icons,
                c.text,
            );
            self.hits.push((back_r, Hit::Back));

            let title_right = if !fm.portrait
                && !setup.facts.is_fullscreen
                && !setup.facts.android
                && crate::OWN_WINDOW
            {
                let ([min_r, max_r, close_r], next_right) = crate::draw::draw_window_controls(
                    canvas,
                    text,
                    Rect::new(0.0, safe.y, size.0, header_h),
                    u,
                    setup.facts.is_maximized,
                    c,
                );
                self.hits.push((min_r, Hit::WinMinimize));
                self.hits.push((max_r, Hit::WinMaximize));
                self.hits.push((close_r, Hit::WinClose));
                next_right
            } else {
                safe.x + safe.w - pad
            };

            let tx = back_r.x + back_r.w + 12.0 * u;
            let title_w = (title_right - tx).max(80.0 * u);
            let title_raw = setup.title();
            let title = text.fit(&title_raw, 19.0 * u, Face::Bold, title_w);
            text.draw(
                canvas,
                (tx, safe.y + header_h * 0.5 + 6.5 * u),
                &title,
                19.0 * u,
                Face::Bold,
                c.text,
            );
        }

        let mut cur_y = header_bottom;

        if matches!(setup.page, Page::Main) {
            // Horizontal swipeable category pill strip.
            let strip_h = if f01_compact {
                0.0
            } else if f01 {
                56.0 * u
            } else {
                48.0 * u
            };
            let strip = if f01_compact {
                Rect::new(f01_rail.0, safe.y, (f01_rail.1 - f01_rail.0).max(80.0 * u), header_h)
            } else {
                Rect::new(safe.x, cur_y, safe.w, strip_h)
            };
            self.mobile_cat_strip = strip;
            if f01 {
                self.draw_f01_mobile_rail(
                    canvas,
                    text,
                    theme,
                    u,
                    strip,
                    setup.category,
                    setup.sidebar_focus,
                    f01_compact,
                    setup.facts.android,
                );
            } else {
                self.draw_mobile_categories(
                    canvas,
                    text,
                    theme,
                    u,
                    strip,
                    setup.category,
                    setup.sidebar_focus,
                    setup.facts.android,
                );
            }
            cur_y += strip_h;
            if f01 && (fm.portrait || safe.h > 600.0 * u) {
                cur_y += 8.0 * u;
                cur_y += self.draw_f01_mobile_head(
                    canvas,
                    text,
                    theme,
                    u,
                    (safe.x + pad, cur_y, safe.w - pad * 2.0),
                    setup.category,
                    setup.facts.android,
                );
            }

            // Restart banner if needed.
            if !setup.facts.restart_required.is_empty() {
                let warn = Rgba::hex(0xd99b26);
                let bh = 44.0 * u;
                let banner = Rect::new(safe.x + pad, cur_y + 4.0 * u, safe.w - pad * 2.0, bh);
                canvas.rounded(banner, 10.0 * u, warn.alpha(38));
                canvas.outline(banner, 10.0 * u, 1.5 * u, warn);
                let btn_w = 112.0 * u;
                let msg = format!("Restart to apply: {}", setup.facts.restart_required.join(", "));
                let fit = text.fit(
                    &msg,
                    12.5 * u,
                    Face::Bold,
                    (banner.w - btn_w - 22.0 * u).max(60.0 * u),
                );
                text.draw(
                    canvas,
                    (banner.x + 10.0 * u, banner.y + banner.h * 0.63),
                    &fit,
                    12.5 * u,
                    Face::Bold,
                    warn,
                );
                let btn = Rect::new(
                    banner.x + banner.w - btn_w - 5.0 * u,
                    banner.y + 5.0 * u,
                    btn_w,
                    bh - 10.0 * u,
                );
                canvas.rounded(btn, 8.0 * u, warn);
                text.draw_centred(
                    canvas,
                    (btn.x + btn.w * 0.5, btn.y + btn.h * 0.65),
                    crate::i18n::t("common.restart"),
                    12.5 * u,
                    Face::Bold,
                    Rgba::hex(0x0b1017),
                );
                self.hits.push((btn, Hit::RestartApp));
                cur_y += bh + 10.0 * u;
            }
            cur_y += self.draw_background_notice(
                canvas,
                text,
                theme,
                u,
                (safe.x + pad, cur_y + 4.0 * u, safe.w - pad * 2.0),
                setup,
            );

            let anim_settle =
                if canvas.is_gpu() { (1.0 - self.anim.panel_fade.eased()) * 8.0 * u } else { 0.0 };
            let main = Rect::new(
                safe.x + pad,
                cur_y + 6.0 * u + anim_settle,
                safe.w - pad * 2.0,
                (safe_bottom - cur_y - 10.0 * u).max(100.0 * u),
            );
            match setup.category {
                Category::Library => {
                    let rows = setup.rows(settings);
                    self.draw_rows(canvas, text, theme, u, main, &rows, row_sel);
                }
                Category::Metadata => {
                    self.draw_mobile_metadata(canvas, text, theme, u, main, setup, settings);
                }
                Category::Controllers => {
                    self.draw_mobile_controllers(canvas, text, theme, fm, main, setup);
                }
                Category::Appearance => {
                    self.draw_mobile_appearance(canvas, text, theme, u, main, setup, settings);
                }
                Category::Cores => {
                    self.draw_mobile_cores(canvas, text, theme, u, main, setup, settings);
                }
                Category::CoreSettings => {
                    self.draw_core_settings(canvas, text, theme, u, main, true, setup);
                }
                Category::Saves => {
                    self.draw_saves(canvas, text, theme, u, main, true, setup);
                }
                Category::Server => self.draw_server(canvas, text, theme, u, main, setup, settings),
                Category::Docs => {
                    self.draw_docs(canvas, text, theme, u, main, true, setup);
                }
                Category::About => {
                    self.draw_mobile_about(canvas, text, theme, u, main, setup);
                }
            }
            if is_deck_main {
                // Persistent DECK Thumb-Zone Bottom Navigation Bar (Settings active).
                let nav_bar = Rect::new(safe.x, safe_bottom, safe.w, bottom_nav_h);
                let nav_bg =
                    if light_bg { Rgba(255, 255, 255, 245) } else { Rgba(14, 21, 38, 245) };
                let nav_bd = if light_bg { c.high } else { Rgba(255, 255, 255, 26) };
                canvas.fill(
                    Rect::new(0.0, nav_bar.y, size.0, (size.1 - nav_bar.y).max(bottom_nav_h)),
                    nav_bg,
                );
                canvas.fill(Rect::new(0.0, nav_bar.y, size.0, 1.0), nav_bd);
                let inner_w = nav_bar.w.min(540.0 * u);
                let start_x = nav_bar.x + (nav_bar.w - inner_w) * 0.5;
                let ngap = 6.0 * u;
                let tw = (inner_w - 16.0 * u - ngap * 3.0) / 4.0;
                let th = bottom_nav_h - 12.0 * u;
                let ty = nav_bar.y + 6.0 * u;
                let items: [(&str, &str, bool, Option<Hit>); 4] = [
                    (ui::GRID, crate::i18n::t("common.library"), false, Some(Hit::Back)),
                    (
                        ui::CONTROLLER,
                        crate::i18n::t("common.systems"),
                        false,
                        Some(Hit::MobileNavSystems),
                    ),
                    (
                        ui::SEARCH,
                        crate::i18n::t("common.search"),
                        false,
                        Some(Hit::MobileNavSearch),
                    ),
                    (ui::GEAR, crate::i18n::t("common.settings"), true, None),
                ];
                for (i, (ic, lbl, active, hit)) in items.into_iter().enumerate() {
                    let r = Rect::new(start_x + 8.0 * u + i as f32 * (tw + ngap), ty, tw, th);
                    if active {
                        canvas.rounded(r, 13.0 * u, c.accent.alpha(if light_bg { 28 } else { 36 }));
                    }
                    let col = if active { c.accent } else { c.dim };
                    text.draw_centred(
                        canvas,
                        (r.x + r.w * 0.5, r.y + th * 0.44 + 4.0 * u),
                        ic,
                        19.0 * u,
                        Face::Icons,
                        col,
                    );
                    text.draw_centred(
                        canvas,
                        (r.x + r.w * 0.5, r.y + th - 6.0 * u),
                        lbl,
                        10.8 * u,
                        Face::Bold,
                        col,
                    );
                    if let Some(h) = hit {
                        self.hits.push((r, h));
                    }
                }
            }
        } else {
            self.mobile_cat_strip = Rect::new(0.0, 0.0, 0.0, 0.0);
            let mut top = cur_y + 8.0 * u;
            let width = safe.w - pad * 2.0;
            let left = safe.x + pad;
            let about = setup.about();
            if !about.is_empty() {
                for line in text.wrap(&about, 13.5 * u, Face::Regular, width, 2) {
                    top += 18.0 * u;
                    text.draw(canvas, (left, top), &line, 13.5 * u, Face::Regular, c.dim);
                }
                top += 10.0 * u;
            }
            if let Some(browser) = setup.browser() {
                top = self.draw_location(canvas, text, theme, u, (left, top, width), browser);
            }
            let area = Rect::new(left, top, width, (safe_bottom - top - 8.0 * u).max(100.0 * u));
            let rows = setup.rows(settings);
            self.draw_rows(canvas, text, theme, u, area, &rows, setup.shown_chosen());
        }

        // Floating toast when `setup.said` is set (clear of bottom gesture pill).
        if let Some(said) = &setup.said {
            let toast_h = 38.0 * u;
            let max_w = (safe.w - pad * 2.0).min(420.0 * u);
            let fit = text.fit(said, 13.0 * u, Face::Bold, max_w - 26.0 * u);
            let tw = (text.width(&fit, 13.0 * u, Face::Bold) + 26.0 * u).min(max_w);
            let toast_y = if setup.category == Category::Controllers {
                safe_bottom - toast_h - 94.0 * u
            } else {
                safe_bottom - toast_h - 8.0 * u
            };
            let tr = Rect::new(safe.x + (safe.w - tw) * 0.5, toast_y, tw, toast_h);
            canvas.rounded(tr, 19.0 * u, c.accent);
            text.draw_centred(
                canvas,
                (tr.x + tr.w * 0.5, tr.y + tr.h * 0.5 + 4.5 * u),
                &fit,
                13.0 * u,
                Face::Bold,
                c.on_accent,
            );
        }

        if let Some(confirm) = &setup.confirm {
            self.draw_mobile_confirm(canvas, text, theme, fm, confirm);
        } else if let Some(pair) = &setup.server_pair {
            self.draw_server_pair_modal(canvas, text, theme, u, size, setup, pair);
        } else if let Some(ck) = &setup.create_key {
            self.draw_create_key_modal(canvas, text, theme, u, size, ck);
        } else if let Some(pe) = &setup.profile_edit {
            self.draw_profile_edit_modal(canvas, text, theme, u, size, pe);
        } else if setup.qr_open {
            self.draw_qr_modal(canvas, text, theme, u, size, setup);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_categories(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        strip: Rect,
        active: Category,
        sidebar_focus: bool,
        mobile_bundled: bool,
    ) {
        let c = &theme.colours;
        let pad = 12.0 * u;
        let cats = Category::visible(mobile_bundled);
        let gap = 8.0 * u;
        let chip_h = 36.0 * u;
        let chip_y = strip.y + (strip.h - chip_h) * 0.5;
        let baseline = chip_y + chip_h * 0.5 + 5.0 * u;
        let widths: Vec<f32> = cats
            .iter()
            .map(|cat| text.width(cat.label(), 13.5 * u, Face::Bold) + 48.0 * u)
            .collect();
        let whole: f32 = widths.iter().map(|w| w + gap).sum::<f32>() - gap;
        let view_w = (strip.w - pad * 2.0).max(40.0 * u);
        self.cat_max_scroll = (whole - view_w).max(0.0);
        if self.last_mobile_cat != Some(active) {
            self.last_mobile_cat = Some(active);
            let mut ax = 0.0f32;
            for (&cat, &w) in cats.iter().zip(&widths) {
                if cat == active {
                    if ax < self.cat_scroll {
                        self.cat_scroll = ax;
                    } else if ax + w > self.cat_scroll + view_w {
                        self.cat_scroll = ax + w - view_w;
                    }
                    break;
                }
                ax += w + gap;
            }
        }
        self.cat_scroll = self.cat_scroll.clamp(0.0, self.cat_max_scroll);

        let clip = Rect::new(0.0, strip.y, canvas.size().0, strip.h);
        canvas.push_scroll_clip(clip);
        let mut x = strip.x + pad - (self.cat_scroll + self.cat_over.offset);
        let clip_right = clip.x + clip.w;
        let hit_left = strip.x;
        let hit_right = strip.x + strip.w;
        for (&cat, &w) in cats.iter().zip(&widths) {
            let pill = Rect::new(x, chip_y, w, chip_h);
            if pill.x + pill.w >= clip.x && pill.x <= clip_right {
                let is_active = cat == active;
                if theme.style == UiStyle::Deck {
                    let light = crate::style::is_light(c.background);
                    let fill = if is_active {
                        c.accent.alpha(if light { 34 } else { 42 })
                    } else if light {
                        c.raised.alpha(180)
                    } else {
                        Rgba(255, 255, 255, 16)
                    };
                    canvas.rounded(pill, 13.0 * u, fill);
                    if is_active {
                        crate::style::draw_focus_ring(canvas, pill, 13.0 * u, c.accent, theme, u);
                    }
                    let ibox = Rect::new(
                        pill.x + 5.0 * u,
                        pill.y + 5.0 * u,
                        chip_h - 10.0 * u,
                        chip_h - 10.0 * u,
                    );
                    canvas.rounded(ibox, 8.0 * u, if is_active { c.accent } else { c.raised });
                    text.draw_centred(
                        canvas,
                        (ibox.x + ibox.w * 0.5, ibox.y + ibox.h * 0.5 + 4.8 * u),
                        cat.icon(),
                        14.0 * u,
                        Face::Icons,
                        if is_active { c.on_accent } else { c.dim },
                    );
                    let lbl_x = ibox.x + ibox.w + 7.0 * u;
                    let lbl_room = (pill.x + pill.w - lbl_x - 6.0 * u).max(16.0 * u);
                    let lfit = text.fit(cat.label(), 13.0 * u, Face::Bold, lbl_room);
                    text.draw(
                        canvas,
                        (lbl_x, baseline),
                        &lfit,
                        13.0 * u,
                        Face::Bold,
                        if is_active { c.text } else { c.dim },
                    );
                } else {
                    canvas.rounded(pill, 12.0 * u, if is_active { c.accent } else { c.raised });
                    if is_active && sidebar_focus {
                        canvas.outline(pill, 12.0 * u, 2.2 * u, Rgba::hex(0xffffff));
                    }
                    let fg = if is_active { c.on_accent } else { c.text };
                    text.draw(
                        canvas,
                        (pill.x + 11.0 * u, baseline),
                        cat.icon(),
                        15.0 * u,
                        Face::Icons,
                        fg,
                    );
                    let lbl_x = pill.x + 31.0 * u;
                    let lbl_room = (pill.x + pill.w - lbl_x - 6.0 * u).max(16.0 * u);
                    let lfit = text.fit(cat.label(), 13.5 * u, Face::Bold, lbl_room);
                    text.draw(canvas, (lbl_x, baseline), &lfit, 13.5 * u, Face::Bold, fg);
                }
                let x0 = pill.x.max(hit_left);
                let x1 = (pill.x + pill.w).min(hit_right);
                if x1 - x0 >= 36.0 * u {
                    self.hits.push((Rect::new(x0, strip.y, x1 - x0, strip.h), Hit::Category(cat)));
                }
            }
            x += w + gap;
        }
        canvas.pop_clip();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_controllers(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        fm: crate::mobile::FrameMetrics,
        area: Rect,
        setup: &Setup,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let has_pad = !setup.live_pads.is_empty();
        let active_tab = if has_pad { setup.mobile_ctrl_tab } else { MobileCtrlTab::Touch };

        // Top 50/50 split toggle: Left = Touch Controls, Right = Gamepad (grayed out if none detected).
        let seg_h = if fm.portrait { 44.0 * u } else { 36.0 * u };
        let gap = 8.0 * u;
        let half_w = (area.w - gap) * 0.5;
        let left_r = Rect::new(area.x, area.y, half_w, seg_h);
        let right_r = Rect::new(area.x + half_w + gap, area.y, half_w, seg_h);

        let touch_active = active_tab == MobileCtrlTab::Touch;
        canvas.rounded(left_r, 12.0 * u, if touch_active { c.accent } else { c.raised });
        let lfg = if touch_active { c.on_accent } else { c.text };
        text.draw_centred(
            canvas,
            (left_r.x + left_r.w * 0.5, left_r.y + left_r.h * 0.5 + 5.0 * u),
            "Touch Controls",
            14.0 * u,
            Face::Bold,
            lfg,
        );
        self.hits.push((left_r, Hit::MobileCtrlTab(MobileCtrlTab::Touch)));

        let pad_active = active_tab == MobileCtrlTab::Gamepad;
        let rbg = if !has_pad {
            c.panel
        } else if pad_active {
            c.accent
        } else {
            c.raised
        };
        canvas.rounded(right_r, 12.0 * u, rbg);
        if !has_pad {
            canvas.outline(right_r, 12.0 * u, 1.0 * u, c.high.alpha(120));
        }
        let rfg = if !has_pad {
            c.dim.alpha(140)
        } else if pad_active {
            c.on_accent
        } else {
            c.text
        };
        let pad_lbl = if !has_pad {
            "Gamepad (None)".to_owned()
        } else if setup.live_pads.len() == 1 {
            "Gamepad (1)".to_owned()
        } else {
            format!("Gamepad ({})", setup.live_pads.len())
        };
        let rfit = text.fit(&pad_lbl, 13.5 * u, Face::Bold, right_r.w - 14.0 * u);
        text.draw_centred(
            canvas,
            (right_r.x + right_r.w * 0.5, right_r.y + right_r.h * 0.5 + 5.0 * u),
            &rfit,
            13.5 * u,
            Face::Bold,
            rfg,
        );
        self.hits.push((right_r, Hit::MobileCtrlTab(MobileCtrlTab::Gamepad)));

        let body = Rect::new(
            area.x,
            area.y + seg_h + if fm.portrait { 10.0 * u } else { 8.0 * u },
            area.w,
            (area.h - seg_h - if fm.portrait { 10.0 * u } else { 8.0 * u }).max(80.0 * u),
        );
        match active_tab {
            MobileCtrlTab::Touch => {
                if fm.portrait {
                    self.draw_mobile_touch_editor(canvas, text, theme, u, body, setup);
                } else {
                    self.draw_mobile_touch_editor_landscape(canvas, text, theme, u, body, setup);
                }
            }
            MobileCtrlTab::Gamepad => {
                if fm.portrait {
                    self.draw_mobile_gamepad(canvas, text, theme, fm, body, setup);
                } else {
                    self.draw_mobile_gamepad_landscape(canvas, text, theme, u, body, setup);
                }
            }
        }
    }

    /// Landscape 2-column Touch Controls editor: big live preview on the left, compact controls
    /// stack on the right (zero wasted vertical chrome!).
    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_touch_editor_landscape(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
    ) {
        self.ensure_system_icons();
        let c = &theme.colours;
        let col_gap = 12.0 * u;
        let ctrl_w = (area.w * 0.36).clamp(210.0 * u, 270.0 * u);
        let prev_w = (area.w - ctrl_w - col_gap).max(160.0 * u);
        let preview_space = Rect::new(area.x, area.y, prev_w, area.h);
        let ctrl_area = Rect::new(area.x + prev_w + col_gap, area.y, ctrl_w, area.h);

        // Left: Large interactive WYSIWYG preview canvas.
        let phone_aspect = match setup.touch_orient {
            TouchOrientation::Portrait => 9.0 / 18.0,
            TouchOrientation::Landscape => 18.0 / 9.0,
        };
        let (pw, ph) = if preview_space.w / preview_space.h > phone_aspect {
            (preview_space.h * phone_aspect, preview_space.h)
        } else {
            (preview_space.w, preview_space.w / phone_aspect)
        };
        let pw_u = pw.round().max(64.0) as u32;
        let ph_u = ph.round().max(64.0) as u32;
        let prect = Rect::new(
            (preview_space.x + (preview_space.w - pw_u as f32) * 0.5).round(),
            (preview_space.y + (preview_space.h - ph_u as f32) * 0.5).round(),
            pw_u as f32,
            ph_u as f32,
        );
        let frame =
            Rect::new(prect.x - 4.0 * u, prect.y - 4.0 * u, prect.w + 8.0 * u, prect.h + 8.0 * u);
        canvas.rounded(frame, 14.0 * u, Rgba::hex(0x0b0e14));
        canvas.outline(frame, 14.0 * u, 1.5 * u, c.high);

        let ct = console_theme(&setup.touch_layout.system);
        let vp = compute_viewport_for(
            (pw_u, ph_u),
            [0.0; 4],
            setup.touch_layout.shape(),
            &setup.touch_layout,
        );
        let gr = Rect::new(
            prect.x + vp.game_rect[0],
            prect.y + vp.game_rect[1],
            vp.game_rect[2],
            vp.game_rect[3],
        );
        canvas.fill(prect, Rgba::hex(0x07090d));
        canvas.fill(gr, Rgba(22, 30, 44, 255));
        canvas.outline(gr, 2.0, 1.0, Rgba(ct.accent[0], ct.accent[1], ct.accent[2], 140));
        let screen_lbl = format!("{} Screen", SYSTEMS[setup.touch_system].label);
        let sfit = text.fit(&screen_lbl, 11.5 * u, Face::Bold, (gr.w - 10.0 * u).max(30.0));
        text.draw_centred(
            canvas,
            (gr.x + gr.w * 0.5, gr.y + gr.h * 0.5 + 4.0 * u),
            &sfit,
            11.5 * u,
            Face::Bold,
            Rgba::hex(0xb8c4d8),
        );

        let needed = pw_u as usize * ph_u as usize * 4;
        if self.touch_rgba.len() != needed {
            self.touch_rgba.resize(needed, 0);
        }
        render_rgba(
            &mut self.touch_rgba,
            &setup.touch_layout,
            &vp,
            None,
            setup.touch_selected.as_deref(),
        );
        canvas.blit_rgba((prect.x as i32, prect.y as i32), &self.touch_rgba, (pw_u, ph_u));
        crate::mobile::draw_screen_handles(
            canvas,
            gr,
            vp.unit,
            setup.touch_selected.as_deref() == Some("screen"),
        );
        self.touch_preview_rect = prect;
        self.touch_preview_vp = Some(vp);

        // Right column: compact controls stack.
        let mut cy = ctrl_area.y;
        // 1. System icon strip (swipeable).
        let mut order: Vec<usize> = setup.facts.owned_systems.clone();
        for idx in 0..SYSTEMS.len() {
            if !order.contains(&idx) {
                order.push(idx);
            }
        }
        let strip_h = 38.0 * u;
        let strip = Rect::new(ctrl_area.x, cy, ctrl_area.w, strip_h);
        self.touch_sys_strip = strip;
        let icon_s = 20.0 * u;
        let gap = 6.0 * u;
        let chip_h = 36.0 * u;
        let chip_y = strip.y + (strip.h - chip_h) * 0.5;
        let base_y = chip_y + chip_h * 0.5 + 4.0 * u;
        let widths: Vec<f32> = order
            .iter()
            .map(|&s| {
                let selected = s == setup.touch_system;
                let has_img = self.system_icons.get(s).and_then(Option::as_ref).is_some();
                if selected {
                    text.width(SYSTEMS[s].label, 12.0 * u, Face::Bold)
                        + 18.0 * u
                        + if has_img { icon_s + 5.0 * u } else { 0.0 }
                } else if has_img {
                    (icon_s + 18.0 * u).max(38.0 * u)
                } else {
                    (text.width(SYSTEMS[s].label, 11.5 * u, Face::Bold) + 14.0 * u).max(38.0 * u)
                }
            })
            .collect();
        let whole: f32 = widths.iter().map(|w| w + gap).sum::<f32>() - gap;
        self.touch_sys_max_scroll = (whole - strip.w).max(0.0);
        self.touch_sys_scroll = self.touch_sys_scroll.clamp(0.0, self.touch_sys_max_scroll);

        canvas.push_scroll_clip(strip);
        let mut sx = strip.x - (self.touch_sys_scroll + self.touch_sys_over.offset);
        for (&sys_idx, &w) in order.iter().zip(&widths) {
            let pill = Rect::new(sx, chip_y, w, chip_h);
            if pill.x + pill.w >= strip.x && pill.x <= strip.x + strip.w {
                let selected = sys_idx == setup.touch_system;
                canvas.rounded(pill, 9.0 * u, if selected { c.system(sys_idx) } else { c.raised });
                let img = self.system_icons.get(sys_idx).and_then(Option::as_ref);
                if !selected && let Some(img) = img {
                    canvas.image(
                        Rect::new(
                            pill.x + (pill.w - icon_s) * 0.5,
                            pill.y + (pill.h - icon_s) * 0.5,
                            icon_s,
                            icon_s,
                        ),
                        img,
                        1.0,
                    );
                } else {
                    let mut tx = pill.x + 8.0 * u;
                    if let Some(img) = img {
                        canvas.image(
                            Rect::new(tx, pill.y + (pill.h - icon_s) * 0.5, icon_s, icon_s),
                            img,
                            1.0,
                        );
                        tx += icon_s + 5.0 * u;
                    }
                    let room = (pill.x + pill.w - tx - 4.0 * u).max(16.0 * u);
                    let lfit = text.fit(SYSTEMS[sys_idx].label, 12.0 * u, Face::Bold, room);
                    text.draw(
                        canvas,
                        (tx, base_y),
                        &lfit,
                        12.0 * u,
                        Face::Bold,
                        if selected { Rgba::hex(0xffffff) } else { c.text },
                    );
                }
                let x0 = pill.x.max(strip.x);
                let x1 = (pill.x + pill.w).min(strip.x + strip.w);
                if x1 - x0 >= 36.0 * u {
                    self.hits.push((
                        Rect::new(x0, strip.y, x1 - x0, strip.h),
                        Hit::TouchSystem(sys_idx),
                    ));
                }
            }
            sx += w + gap;
        }
        canvas.pop_clip();
        let ctrl_bot = ctrl_area.y + ctrl_area.h;
        cy += strip_h + 6.0 * u;

        // 2. Touch Enabled On/Off + Mode (Overlay vs Bezel)
        let bh = 38.0 * u;
        let half = (ctrl_area.w - 6.0 * u) * 0.5;
        let en_w = (ctrl_area.w * 0.34).clamp(64.0 * u, 86.0 * u);
        let m_w = ((ctrl_area.w - en_w - 10.0 * u) * 0.5).max(48.0 * u);
        if cy + bh <= ctrl_bot {
            let en_r = Rect::new(ctrl_area.x, cy, en_w, bh);
            let en_bg =
                if setup.touch_layout.enabled { Rgba::hex(0x2f8f50) } else { c.danger.alpha(68) };
            canvas.rounded(en_r, 9.0 * u, en_bg);
            let en_lbl = if setup.touch_layout.enabled { "On" } else { "Off" };
            text.draw_centred(
                canvas,
                (en_r.x + en_r.w * 0.5, en_r.y + en_r.h * 0.5 + 4.5 * u),
                en_lbl,
                12.0 * u,
                Face::Bold,
                Rgba::hex(0xffffff),
            );
            self.hits.push((en_r, Hit::TouchEnabled));

            let mx0 = en_r.x + en_r.w + 5.0 * u;
            for (i, (mode, lbl)) in
                [(TouchMode::Overlay, "Overlay"), (TouchMode::Bezel, "Bezel")].iter().enumerate()
            {
                let r = Rect::new(mx0 + i as f32 * (m_w + 5.0 * u), cy, m_w, bh);
                let on = setup.touch_layout.enabled && setup.touch_layout.mode == *mode;
                canvas.rounded(r, 9.0 * u, if on { c.accent } else { c.raised });
                let mfit = text.fit(lbl, 11.5 * u, Face::Bold, r.w - 6.0 * u);
                text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                    &mfit,
                    11.5 * u,
                    Face::Bold,
                    if on { c.on_accent } else { c.text },
                );
                self.hits.push((r, Hit::TouchMode(*mode)));
            }
            cy += bh + 6.0 * u;
        }

        // Which controller, for a system that has several.
        if setup.touch_layout.pad().is_some() && cy + bh <= ctrl_bot {
            let r = Rect::new(ctrl_area.x, cy, ctrl_area.w, bh);
            let layout = &setup.touch_layout;
            let places =
                crate::mobile::draw_touch_choices(canvas, text, theme, r, layout, u, false);
            self.hits.extend(places.into_iter().map(|(r, what)| (r, Hit::TouchPad(what))));
            cy += bh + 6.0 * u;
        }

        // 3. Orientation 50/50
        if cy + bh <= ctrl_bot {
            for (i, (orient, lbl)) in [
                (TouchOrientation::Portrait, "Portrait"),
                (TouchOrientation::Landscape, "Landscape"),
            ]
            .iter()
            .enumerate()
            {
                let r = Rect::new(ctrl_area.x + i as f32 * (half + 6.0 * u), cy, half, bh);
                let on = setup.touch_orient == *orient;
                canvas.rounded(r, 9.0 * u, if on { c.accent } else { c.raised });
                text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                    lbl,
                    12.0 * u,
                    Face::Bold,
                    if on { c.on_accent } else { c.text },
                );
                self.hits.push((r, Hit::TouchOrient(*orient)));
            }
            cy += bh + 6.0 * u;
        }

        // Reserve bottom row for Fullscreen (1:1) + Reset so it always stays inside ctrl_area.
        let bot_y = ctrl_bot - bh;
        let show_bottom_bar = bot_y >= cy;
        let mid_limit = if show_bottom_bar { bot_y - 4.0 * u } else { ctrl_bot };

        // 4. Selected hint + Size -/+ + Opacity -/+ rows (only when vertical space permits)
        let sq = 38.0 * u;
        if cy + 20.0 * u + bh <= mid_limit {
            let sel_txt = match setup.touch_selected.as_deref() {
                Some("screen") => {
                    let pct =
                        (setup.touch_layout.screen(setup.touch_orient).map_or(1.0, |s| s.scale)
                            * 100.0)
                            .round() as i32;
                    format!("Screen ({pct}%)")
                }
                Some("bezel") => "Bezel deck".to_owned(),
                Some(id) => format!("Button: {id}"),
                None => "Drag screen, corners, or buttons".to_owned(),
            };
            let sfit = text.fit(&sel_txt, 11.5 * u, Face::Bold, ctrl_area.w);
            text.draw(
                canvas,
                (ctrl_area.x + 2.0 * u, cy + 12.0 * u),
                &sfit,
                11.5 * u,
                section_face(theme),
                section_col(theme, c.dim),
            );
            cy += 20.0 * u;
        }

        if cy + bh <= mid_limit {
            let sm = Rect::new(ctrl_area.x, cy, sq, bh);
            canvas.rounded(sm, 8.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (sm.x + sm.w * 0.5, sm.y + sm.h * 0.5 + 5.0 * u),
                "-",
                15.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((sm, Hit::TouchScale(-1)));
            let sp = Rect::new(ctrl_area.x + ctrl_area.w - sq, cy, sq, bh);
            canvas.rounded(sp, 8.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (sp.x + sp.w * 0.5, sp.y + sp.h * 0.5 + 5.0 * u),
                "+",
                15.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((sp, Hit::TouchScale(1)));
            text.draw_centred(
                canvas,
                (ctrl_area.x + ctrl_area.w * 0.5, cy + bh * 0.5 + 4.5 * u),
                "Size",
                12.0 * u,
                Face::Bold,
                c.text,
            );
            cy += bh + 6.0 * u;
        }

        if setup.touch_layout.mode == TouchMode::Overlay && cy + bh <= mid_limit {
            let om = Rect::new(ctrl_area.x, cy, sq, bh);
            canvas.rounded(om, 8.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (om.x + om.w * 0.5, om.y + om.h * 0.5 + 5.0 * u),
                "-",
                15.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((om, Hit::TouchOpacity(-1)));
            let op = Rect::new(ctrl_area.x + ctrl_area.w - sq, cy, sq, bh);
            canvas.rounded(op, 8.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (op.x + op.w * 0.5, op.y + op.h * 0.5 + 5.0 * u),
                "+",
                15.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((op, Hit::TouchOpacity(1)));
            let pct = format!("Opacity {}%", (setup.touch_layout.opacity * 100.0).round() as i32);
            text.draw_centred(
                canvas,
                (ctrl_area.x + ctrl_area.w * 0.5, cy + bh * 0.5 + 4.5 * u),
                &pct,
                11.5 * u,
                Face::Bold,
                c.text,
            );
        }

        // 5. Fullscreen (1:1) + Reset anchored at bottom of right column.
        if show_bottom_bar {
            let rst_w = 70.0 * u;
            let fs_r =
                Rect::new(ctrl_area.x, bot_y, (ctrl_area.w - rst_w - 6.0 * u).max(80.0 * u), bh);
            canvas.rounded(fs_r, 9.0 * u, c.accent);
            text.draw_centred(
                canvas,
                (fs_r.x + fs_r.w * 0.5, fs_r.y + fs_r.h * 0.5 + 4.5 * u),
                "Fullscreen (1:1)",
                12.0 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((fs_r, Hit::TouchFullscreen(true)));

            let rst_r = Rect::new(fs_r.x + fs_r.w + 6.0 * u, bot_y, rst_w, bh);
            canvas.rounded(rst_r, 9.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.5 + 4.5 * u),
                "Reset",
                12.0 * u,
                Face::Bold,
                c.danger,
            );
            self.hits.push((rst_r, Hit::TouchReset));
        }
    }

    /// Landscape 2-column Gamepad setup: Scope + Controller preview PNG + Wizard on left,
    /// full-height single-column linear binding list on right!
    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_gamepad_landscape(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
    ) {
        let c = &theme.colours;
        let ed = &setup.controller_editor;
        let spec: &'static ControllerSpec = ed.spec();
        let col_gap = 12.0 * u;
        let left_w = (area.w * 0.47).max(200.0 * u);
        let right_w = (area.w - left_w - col_gap).max(180.0 * u);
        let left_col = Rect::new(area.x, area.y, left_w, area.h);
        let list_area = Rect::new(area.x + left_w + col_gap, area.y, right_w, area.h);

        // Left top: Scope strip
        let scopes = ed.visible_scopes();
        let strip_h = 34.0 * u;
        let strip = Rect::new(left_col.x, left_col.y, left_col.w, strip_h);
        self.gamepad_scope_strip = strip;
        let gap = 6.0 * u;
        let labels: Vec<String> = scopes
            .iter()
            .map(|sc| {
                let ControlScope::System(i) = *sc;
                SYSTEMS[i].label.to_owned()
            })
            .collect();
        let widths: Vec<f32> =
            labels.iter().map(|l| text.width(l, 12.0 * u, Face::Bold) + 18.0 * u).collect();
        let whole: f32 = widths.iter().map(|w| w + gap).sum::<f32>() - gap;
        self.gamepad_scope_max_scroll = (whole - strip.w).max(0.0);
        self.gamepad_scope_scroll =
            self.gamepad_scope_scroll.clamp(0.0, self.gamepad_scope_max_scroll);

        canvas.clip(strip);
        let mut sx = strip.x - (self.gamepad_scope_scroll + self.gamepad_scope_over.offset);
        for ((&scope, lbl), &w) in scopes.iter().zip(&labels).zip(&widths) {
            let r = Rect::new(sx, strip.y + 1.0 * u, w, strip_h - 2.0 * u);
            if r.x + r.w >= strip.x && r.x <= strip.x + strip.w {
                let on = ed.scope == scope;
                canvas.rounded(r, 9.0 * u, if on { c.accent } else { c.raised });
                text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                    lbl,
                    12.0 * u,
                    Face::Bold,
                    if on { c.on_accent } else { c.text },
                );
                let x0 = r.x.max(strip.x);
                let x1 = (r.x + r.w).min(strip.x + strip.w);
                if x1 > x0 {
                    self.hits.push((
                        Rect::new(x0, strip.y, x1 - x0, strip.h),
                        Hit::MobileGamepadScope(scope),
                    ));
                }
            }
            sx += w + gap;
        }
        canvas.unclip();

        let live_pad = setup.live_pads.first();
        let cap_idx = match ed.capture {
            Some(Capture::Single(i) | Capture::Wizard(i)) => Some(i),
            _ => None,
        };
        let active_idx = cap_idx.unwrap_or(ed.focused);

        // Left bottom: Wizard + Reset or Capture banner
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
            let press_raw = format!("Press {label}...");
            let pfit = text.fit(
                &press_raw,
                12.0 * u,
                Face::Bold,
                (cancel_r.x - banner.x - 14.0 * u).max(40.0),
            );
            text.draw(
                canvas,
                (banner.x + 10.0 * u, banner.y + banner.h * 0.5 + 4.5 * u),
                &pfit,
                12.0 * u,
                Face::Bold,
                c.text,
            );
            canvas.rounded(cancel_r, 8.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (cancel_r.x + cancel_r.w * 0.5, cancel_r.y + cancel_r.h * 0.5 + 4.0 * u),
                "Cancel",
                11.5 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((cancel_r, Hit::MobileGamepadCancelCapture));
        } else {
            let rst_w = 78.0 * u;
            let wiz_r =
                Rect::new(left_col.x, act_y, (left_col.w - rst_w - 6.0 * u).max(80.0 * u), act_h);
            canvas.rounded(wiz_r, 10.0 * u, c.accent);
            text.draw_centred(
                canvas,
                (wiz_r.x + wiz_r.w * 0.5, wiz_r.y + wiz_r.h * 0.5 + 4.5 * u),
                "Map All (Wizard)",
                12.5 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((wiz_r, Hit::MobileGamepadWizard));

            let rst_r = Rect::new(wiz_r.x + wiz_r.w + 6.0 * u, act_y, rst_w, act_h);
            canvas.rounded(rst_r, 10.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.5 + 4.5 * u),
                "Reset",
                12.5 * u,
                Face::Bold,
                c.danger,
            );
            self.hits.push((rst_r, Hit::MobileGamepadResetAll));
        }

        // Left middle: Large controller preview PNG with live hotspots!
        let p_y = strip.y + strip.h + 8.0 * u;
        let pcard = Rect::new(left_col.x, p_y, left_col.w, (act_y - p_y - 8.0 * u).max(80.0 * u));
        canvas.rounded(pcard, 12.0 * u, c.panel);
        canvas.outline(pcard, 12.0 * u, 1.0 * u, c.high);
        let pad_art = 8.0 * u;
        let max_aw = (pcard.w - pad_art * 2.0).max(60.0);
        let max_ah = (pcard.h - pad_art * 2.0).max(40.0);
        let art_aspect = 400.0 / 260.0;
        let (aw, ah) = if max_aw / max_ah > art_aspect {
            (max_ah * art_aspect, max_ah)
        } else {
            (max_aw, max_aw / art_aspect)
        };
        let art_r =
            Rect::new(pcard.x + (pcard.w - aw) * 0.5, pcard.y + (pcard.h - ah) * 0.5, aw, ah);
        if let Some(img) = self.art.get(spec) {
            canvas.image(art_r, img, 1.0);
        }
        for (idx, hs) in spec.hotspots.iter().enumerate() {
            let hx = art_r.x + hs.x * art_r.w;
            let hy = art_r.y + hs.y * art_r.h;
            let hr = (hs.r * art_r.w).max(7.0 * u);
            let pressed = live_pad.is_some_and(|p| ed.is_hotspot_pressed(idx, p));
            let focused = idx == active_idx;
            if pressed {
                canvas.circle((hx, hy), hr, Rgba(52, 199, 89, 150));
            } else if focused {
                canvas.circle((hx, hy), hr * 1.15, c.accent.alpha(130));
            }
            self.hits.push((
                Rect::new(hx - hr, hy - hr, hr * 2.0, hr * 2.0),
                Hit::MobileGamepadBind(idx),
            ));
        }

        // Right column: Full-height linear scrollable binding list!
        let row_h = 46.0 * u;
        let row_gap = 6.0 * u;
        let whole_h = spec.hotspots.len() as f32 * (row_h + row_gap);
        if self.follow {
            let target_y = active_idx as f32 * (row_h + row_gap);
            if target_y < self.scrolled {
                self.scrolled = target_y;
            } else if target_y + row_h > self.scrolled + list_area.h {
                self.scrolled = target_y + row_h - list_area.h;
            }
            self.follow = false;
        }
        self.max_scroll = (whole_h - list_area.h).max(0.0);
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);
        canvas.clip(list_area);
        let mut ry = list_area.y - (self.scrolled + self.scroll_over.offset);
        for (idx, hs) in spec.hotspots.iter().enumerate() {
            let r = Rect::new(list_area.x, ry, list_area.w, row_h);
            if r.y + r.h >= list_area.y && r.y <= list_area.y + list_area.h {
                let focused = idx == active_idx && !setup.sidebar_focus;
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
                let vw = (text.width(&val_txt, 12.0 * u, Face::Bold) + 14.0 * u).min(r.w * 0.48);
                let lfit =
                    text.fit(hs.label, 13.5 * u, Face::Bold, (r.w - vw - 28.0 * u).max(50.0));
                text.draw(
                    canvas,
                    (tx, r.y + r.h * 0.5 + 4.5 * u),
                    &lfit,
                    13.5 * u,
                    Face::Bold,
                    c.text,
                );

                let vr = Rect::new(r.x + r.w - vw - 8.0 * u, r.y + 8.0 * u, vw, r.h - 16.0 * u);
                canvas.rounded(vr, 7.0 * u, c.background);
                let vfit = text.fit(&val_txt, 11.5 * u, Face::Bold, vr.w - 8.0 * u);
                text.draw_centred(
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
                    self.hits.push((Rect::new(r.x, y0, r.w, y1 - y0), Hit::MobileGamepadBind(idx)));
                }
            }
            ry += row_h + row_gap;
        }
        canvas.unclip();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_touch_editor(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
    ) {
        self.ensure_system_icons();
        let c = &theme.colours;

        // Build ordered system list: owned systems first, then all remaining systems.
        let mut order: Vec<usize> = setup.facts.owned_systems.clone();
        for idx in 0..SYSTEMS.len() {
            if !order.contains(&idx) {
                order.push(idx);
            }
        }

        // 1. Swipeable per-system icon strip.
        let strip_h = 44.0 * u;
        let strip = Rect::new(area.x, area.y, area.w, strip_h);
        self.touch_sys_strip = strip;
        let icon_s = 22.0 * u;
        let gap = 7.0 * u;
        let chip_h = 36.0 * u;
        let chip_y = strip.y + (strip.h - chip_h) * 0.5;
        let base_y = chip_y + chip_h * 0.5 + 4.5 * u;
        let widths: Vec<f32> = order
            .iter()
            .map(|&s| {
                let selected = s == setup.touch_system;
                let has_img = self.system_icons.get(s).and_then(Option::as_ref).is_some();
                if selected {
                    text.width(SYSTEMS[s].label, 13.0 * u, Face::Bold)
                        + 22.0 * u
                        + if has_img { icon_s + 6.0 * u } else { 0.0 }
                } else if has_img {
                    icon_s + 18.0 * u
                } else {
                    text.width(SYSTEMS[s].label, 12.5 * u, Face::Bold) + 18.0 * u
                }
            })
            .collect();
        let whole: f32 = widths.iter().map(|w| w + gap).sum::<f32>() - gap;
        self.touch_sys_max_scroll = (whole - strip.w).max(0.0);
        self.touch_sys_scroll = self.touch_sys_scroll.clamp(0.0, self.touch_sys_max_scroll);

        let clip = Rect::new(0.0, strip.y, canvas.size().0, strip.h);
        canvas.push_scroll_clip(clip);
        let clip_right = clip.x + clip.w;
        let mut sx = strip.x - (self.touch_sys_scroll + self.touch_sys_over.offset);
        for (&sys_idx, &w) in order.iter().zip(&widths) {
            let pill = Rect::new(sx, chip_y, w, chip_h);
            if pill.x + pill.w >= clip.x && pill.x <= clip_right {
                let selected = sys_idx == setup.touch_system;
                canvas.rounded(pill, 11.0 * u, if selected { c.system(sys_idx) } else { c.raised });
                let img = self.system_icons.get(sys_idx).and_then(Option::as_ref);
                if !selected && let Some(img) = img {
                    canvas.image(
                        Rect::new(
                            pill.x + (pill.w - icon_s) * 0.5,
                            pill.y + (pill.h - icon_s) * 0.5,
                            icon_s,
                            icon_s,
                        ),
                        img,
                        1.0,
                    );
                } else {
                    let mut tx = pill.x + 10.0 * u;
                    if let Some(img) = img {
                        canvas.image(
                            Rect::new(tx, pill.y + (pill.h - icon_s) * 0.5, icon_s, icon_s),
                            img,
                            1.0,
                        );
                        tx += icon_s + 6.0 * u;
                    }
                    let lbl_room = (pill.x + pill.w - tx - 6.0 * u).max(16.0 * u);
                    let fit = text.fit(SYSTEMS[sys_idx].label, 13.0 * u, Face::Bold, lbl_room);
                    text.draw(
                        canvas,
                        (tx, base_y),
                        &fit,
                        13.0 * u,
                        Face::Bold,
                        if selected { Rgba::hex(0xffffff) } else { c.text },
                    );
                }
                let x0 = pill.x.max(strip.x);
                let x1 = (pill.x + pill.w).min(strip.x + strip.w);
                if x1 > x0 {
                    self.hits.push((
                        Rect::new(x0, strip.y, x1 - x0, strip.h),
                        Hit::TouchSystem(sys_idx),
                    ));
                }
            }
            sx += w + gap;
        }
        canvas.pop_clip();

        // 2. Enabled On/Off + Mode (Overlay vs Bezel) + Orientation (Portrait vs Landscape) toolbar.
        let mut y = strip.y + strip.h + 8.0 * u;
        let pill_h = 36.0 * u;
        let qgap = 5.0 * u;
        let en_w = 54.0 * u;
        let rem = (area.w - en_w - qgap * 4.0).max(160.0 * u);
        let seg_w = rem * 0.25;

        let en_r = Rect::new(area.x, y, en_w, pill_h);
        let en_bg =
            if setup.touch_layout.enabled { Rgba::hex(0x2f8f50) } else { c.danger.alpha(68) };
        canvas.rounded(en_r, 10.0 * u, en_bg);
        text.draw_centred(
            canvas,
            (en_r.x + en_r.w * 0.5, en_r.y + en_r.h * 0.5 + 4.5 * u),
            if setup.touch_layout.enabled { "On" } else { "Off" },
            12.5 * u,
            Face::Bold,
            Rgba::hex(0xffffff),
        );
        self.hits.push((en_r, Hit::TouchEnabled));

        let mx0 = en_r.x + en_r.w + qgap;
        let mode_items =
            [(TouchMode::Overlay, "Overlay", mx0), (TouchMode::Bezel, "Bezel", mx0 + seg_w + qgap)];
        for (mode, lbl, mx) in mode_items {
            let r = Rect::new(mx, y, seg_w, pill_h);
            let on = setup.touch_layout.enabled && setup.touch_layout.mode == mode;
            canvas.rounded(r, 10.0 * u, if on { c.accent } else { c.raised });
            let lfit = text.fit(lbl, 12.0 * u, Face::Bold, r.w - 6.0 * u);
            text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                &lfit,
                12.0 * u,
                Face::Bold,
                if on { c.on_accent } else { c.text },
            );
            self.hits.push((r, Hit::TouchMode(mode)));
        }
        let ox0 = mx0 + (seg_w + qgap) * 2.0;
        let orient_items = [
            (TouchOrientation::Portrait, "Portrait", ox0),
            (TouchOrientation::Landscape, "Landscape", ox0 + seg_w + qgap),
        ];
        for (orient, lbl, ox) in orient_items {
            let r = Rect::new(ox, y, seg_w, pill_h);
            let on = setup.touch_orient == orient;
            canvas.rounded(r, 10.0 * u, if on { c.accent } else { c.raised });
            let lfit = text.fit(lbl, 12.0 * u, Face::Bold, r.w - 6.0 * u);
            text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                &lfit,
                12.0 * u,
                Face::Bold,
                if on { c.on_accent } else { c.text },
            );
            self.hits.push((r, Hit::TouchOrient(orient)));
        }
        y += pill_h + 10.0 * u;

        // Which controller, for a system that has several.
        if setup.touch_layout.pad().is_some() {
            let r = Rect::new(area.x, y - 4.0 * u, area.w, pill_h);
            let layout = &setup.touch_layout;
            let places =
                crate::mobile::draw_touch_choices(canvas, text, theme, r, layout, u, false);
            self.hits.extend(places.into_iter().map(|(r, what)| (r, Hit::TouchPad(what))));
            y += pill_h + 6.0 * u;
        }

        // 3. Bottom controls bar (Size -/+, Opacity -/+, Fullscreen, Reset).
        let bottom_h = 84.0 * u;
        let bottom_y = area.y + area.h - bottom_h;
        let preview_space = Rect::new(area.x, y, area.w, (bottom_y - y - 10.0 * u).max(120.0 * u));

        // Fit realistic phone preview aspect inside `preview_space`.
        let phone_aspect = match setup.touch_orient {
            TouchOrientation::Portrait => 9.0 / 18.0,
            TouchOrientation::Landscape => 18.0 / 9.0,
        };
        let (pw, ph) = if preview_space.w / preview_space.h > phone_aspect {
            (preview_space.h * phone_aspect, preview_space.h)
        } else {
            (preview_space.w, preview_space.w / phone_aspect)
        };
        let pw_u = pw.round().max(64.0) as u32;
        let ph_u = ph.round().max(64.0) as u32;
        let prect = Rect::new(
            (preview_space.x + (preview_space.w - pw_u as f32) * 0.5).round(),
            (preview_space.y + (preview_space.h - ph_u as f32) * 0.5).round(),
            pw_u as f32,
            ph_u as f32,
        );

        // Phone bezel shell around preview.
        let frame =
            Rect::new(prect.x - 4.0 * u, prect.y - 4.0 * u, prect.w + 8.0 * u, prect.h + 8.0 * u);
        canvas.rounded(frame, 16.0 * u, Rgba::hex(0x0b0e14));
        canvas.outline(frame, 16.0 * u, 1.5 * u, c.high);

        // Simulated game screen behind the touch layout so Overlay vs Bezel is crystal clear.
        let ct = console_theme(&setup.touch_layout.system);
        let vp = compute_viewport_for(
            (pw_u, ph_u),
            [0.0; 4],
            setup.touch_layout.shape(),
            &setup.touch_layout,
        );
        let gr = Rect::new(
            prect.x + vp.game_rect[0],
            prect.y + vp.game_rect[1],
            vp.game_rect[2],
            vp.game_rect[3],
        );
        canvas.fill(prect, Rgba::hex(0x07090d));
        canvas.fill(gr, Rgba(22, 30, 44, 255));
        canvas.outline(gr, 2.0, 1.0, Rgba(ct.accent[0], ct.accent[1], ct.accent[2], 140));
        let screen_lbl = format!("{} Game Screen", SYSTEMS[setup.touch_system].label);
        let sfit = text.fit(&screen_lbl, 11.5 * u, Face::Bold, (gr.w - 12.0 * u).max(30.0));
        text.draw_centred(
            canvas,
            (gr.x + gr.w * 0.5, gr.y + gr.h * 0.5 + 4.0 * u),
            &sfit,
            11.5 * u,
            Face::Bold,
            Rgba::hex(0xb8c4d8),
        );

        // Render exact WYSIWYG touch controls via `forge_app::touch_controls::render_rgba`.
        let needed = pw_u as usize * ph_u as usize * 4;
        if self.touch_rgba.len() != needed {
            self.touch_rgba.resize(needed, 0);
        }
        render_rgba(
            &mut self.touch_rgba,
            &setup.touch_layout,
            &vp,
            None,
            setup.touch_selected.as_deref(),
        );
        canvas.blit_rgba((prect.x as i32, prect.y as i32), &self.touch_rgba, (pw_u, ph_u));
        crate::mobile::draw_screen_handles(
            canvas,
            gr,
            vp.unit,
            setup.touch_selected.as_deref() == Some("screen"),
        );
        self.touch_preview_rect = prect;
        self.touch_preview_vp = Some(vp);

        // Bottom Row 1: Drag hint / Selected Size -/+ and Overlay Opacity -/+.
        let r1_y = bottom_y;
        let btn_h = 38.0 * u;
        let btn_s = 38.0 * u;
        let mut bx = area.x;
        let sel_txt = match setup.touch_selected.as_deref() {
            Some("screen") => {
                let pct = (setup.touch_layout.screen(setup.touch_orient).map_or(1.0, |s| s.scale)
                    * 100.0)
                    .round() as i32;
                format!("Screen {pct}% (drag corners)")
            }
            Some("bezel") => "Bezel deck".to_owned(),
            Some(id) => format!("Button: {id}"),
            None => "Drag screen, corners, or buttons".to_owned(),
        };
        let right_controls_w = if setup.touch_layout.mode == TouchMode::Overlay {
            btn_s * 4.0 + 90.0 * u
        } else {
            btn_s * 2.0 + 48.0 * u
        };
        let hint_fit = text.fit(
            &sel_txt,
            12.0 * u,
            Face::Bold,
            (area.w - right_controls_w - 8.0 * u).max(40.0 * u),
        );
        text.draw(
            canvas,
            (bx, r1_y + btn_h * 0.5 + 4.5 * u),
            &hint_fit,
            12.0 * u,
            Face::Bold,
            c.dim,
        );

        bx = area.x + area.w - right_controls_w;
        // Size - / +
        let sm = Rect::new(bx, r1_y, btn_s, btn_h);
        canvas.rounded(sm, 9.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (sm.x + sm.w * 0.5, sm.y + sm.h * 0.5 + 5.0 * u),
            "-",
            16.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((sm, Hit::TouchScale(-1)));
        bx += btn_s + 4.0 * u;
        text.draw_centred(
            canvas,
            (bx + 18.0 * u, r1_y + btn_h * 0.5 + 4.5 * u),
            "Size",
            11.5 * u,
            Face::Bold,
            c.dim,
        );
        bx += 40.0 * u;
        let sp = Rect::new(bx, r1_y, btn_s, btn_h);
        canvas.rounded(sp, 9.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (sp.x + sp.w * 0.5, sp.y + sp.h * 0.5 + 5.0 * u),
            "+",
            16.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((sp, Hit::TouchScale(1)));
        bx += btn_s + 8.0 * u;

        if setup.touch_layout.mode == TouchMode::Overlay {
            let om = Rect::new(bx, r1_y, btn_s, btn_h);
            canvas.rounded(om, 9.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (om.x + om.w * 0.5, om.y + om.h * 0.5 + 5.0 * u),
                "-",
                16.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((om, Hit::TouchOpacity(-1)));
            bx += btn_s + 4.0 * u;
            let pct = format!("{}%", (setup.touch_layout.opacity * 100.0).round() as i32);
            text.draw_centred(
                canvas,
                (bx + 18.0 * u, r1_y + btn_h * 0.5 + 4.5 * u),
                &pct,
                11.5 * u,
                Face::Bold,
                c.dim,
            );
            bx += 38.0 * u;
            let op = Rect::new(bx, r1_y, btn_s, btn_h);
            canvas.rounded(op, 9.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (op.x + op.w * 0.5, op.y + op.h * 0.5 + 5.0 * u),
                "+",
                16.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((op, Hit::TouchOpacity(1)));
        }

        // Bottom Row 2: Edit Fullscreen (1:1) + Reset Layout
        let r2_y = r1_y + btn_h + 8.0 * u;
        let reset_w = 112.0 * u;
        let fs_r = Rect::new(area.x, r2_y, (area.w - reset_w - 8.0 * u).max(100.0 * u), btn_h);
        canvas.rounded(fs_r, 10.0 * u, c.accent);
        text.draw_centred(
            canvas,
            (fs_r.x + fs_r.w * 0.5, fs_r.y + fs_r.h * 0.5 + 4.5 * u),
            "Edit Fullscreen (1:1)",
            13.5 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((fs_r, Hit::TouchFullscreen(true)));

        let rst_r = Rect::new(fs_r.x + fs_r.w + 8.0 * u, r2_y, reset_w, btn_h);
        canvas.rounded(rst_r, 10.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.5 + 4.5 * u),
            "Reset",
            13.5 * u,
            Face::Bold,
            c.danger,
        );
        self.hits.push((rst_r, Hit::TouchReset));
    }

    fn draw_mobile_touch_fullscreen(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        fm: crate::mobile::FrameMetrics,
        setup: &Setup,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let (wf, hf) = canvas.size();
        let (w, h) = (wf.round().max(1.0) as u32, hf.round().max(1.0) as u32);
        let full = Rect::new(0.0, 0.0, wf, hf);
        let ct = console_theme(&setup.touch_layout.system);
        let vp = compute_viewport_for(
            (w, h),
            self.display.insets,
            setup.touch_layout.shape(),
            &setup.touch_layout,
        );
        let gr = Rect::new(vp.game_rect[0], vp.game_rect[1], vp.game_rect[2], vp.game_rect[3]);

        canvas.fill(full, Rgba::hex(0x07090d));
        canvas.fill(gr, Rgba(22, 30, 44, 255));
        canvas.outline(gr, 2.0, 1.5, Rgba(ct.accent[0], ct.accent[1], ct.accent[2], 160));
        let lbl =
            format!("{}  -  Drag screen, corners, or controls", SYSTEMS[setup.touch_system].label);
        let lfit = text.fit(&lbl, 14.0 * u, Face::Bold, (gr.w - 20.0 * u).max(60.0));
        text.draw_centred(
            canvas,
            (gr.x + gr.w * 0.5, gr.y + gr.h * 0.5 + 5.0 * u),
            &lfit,
            14.0 * u,
            Face::Bold,
            c.dim,
        );

        crate::mobile::draw_touch_controls(
            canvas,
            &mut self.touch_rgba,
            &setup.touch_layout,
            &vp,
            setup.touch_selected.as_deref(),
        );
        crate::mobile::draw_screen_handles(
            canvas,
            gr,
            u,
            setup.touch_selected.as_deref() == Some("screen"),
        );
        self.touch_preview_rect = full;
        self.touch_preview_vp = Some(vp);

        // Compact floating top toolbar inside safe area (Mode, Size -/+, Reset, Done).
        let bar_h = 40.0 * u;
        let bar_w = (fm.safe.w - 16.0 * u).min(460.0 * u);
        let bar =
            Rect::new(fm.safe.x + (fm.safe.w - bar_w) * 0.5, fm.safe.y + 8.0 * u, bar_w, bar_h);
        canvas.rounded(bar, 12.0 * u, Rgba(16, 20, 28, 228));
        canvas.outline(bar, 12.0 * u, 1.0 * u, c.high);

        let mut bx = bar.x + 6.0 * u;
        let bh = bar_h - 10.0 * u;
        let by = bar.y + 5.0 * u;
        let next_mode = match setup.touch_layout.mode {
            TouchMode::Overlay => TouchMode::Bezel,
            TouchMode::Bezel => TouchMode::Overlay,
        };
        let mw = 82.0 * u;
        let mr = Rect::new(bx, by, mw, bh);
        canvas.rounded(mr, 8.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (mr.x + mr.w * 0.5, mr.y + mr.h * 0.5 + 4.5 * u),
            setup.touch_layout.mode.label(),
            12.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((mr, Hit::TouchMode(next_mode)));
        bx += mw + 6.0 * u;

        let sb = 32.0 * u;
        let sm = Rect::new(bx, by, sb, bh);
        canvas.rounded(sm, 8.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (sm.x + sm.w * 0.5, sm.y + sm.h * 0.5 + 5.0 * u),
            "-",
            15.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((sm, Hit::TouchScale(-1)));
        bx += sb + 4.0 * u;
        let sp = Rect::new(bx, by, sb, bh);
        canvas.rounded(sp, 8.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (sp.x + sp.w * 0.5, sp.y + sp.h * 0.5 + 5.0 * u),
            "+",
            15.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((sp, Hit::TouchScale(1)));

        let done_w = 72.0 * u;
        let done_r = Rect::new(bar.x + bar.w - done_w - 6.0 * u, by, done_w, bh);
        canvas.rounded(done_r, 8.0 * u, c.accent);
        text.draw_centred(
            canvas,
            (done_r.x + done_r.w * 0.5, done_r.y + done_r.h * 0.5 + 4.5 * u),
            "Done",
            12.5 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((done_r, Hit::TouchFullscreen(false)));

        let rst_w = 64.0 * u;
        let rst_r = Rect::new(done_r.x - rst_w - 6.0 * u, by, rst_w, bh);
        canvas.rounded(rst_r, 8.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.5 + 4.5 * u),
            "Reset",
            12.0 * u,
            Face::Bold,
            c.danger,
        );
        self.hits.push((rst_r, Hit::TouchReset));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_gamepad(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        fm: crate::mobile::FrameMetrics,
        area: Rect,
        setup: &Setup,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let ed = &setup.controller_editor;
        let spec: &'static ControllerSpec = ed.spec();

        // 1. Scope chips (Global + owned consoles) swipeable strip.
        let scopes = ed.visible_scopes();
        let strip_h = 38.0 * u;
        let strip = Rect::new(area.x, area.y, area.w, strip_h);
        self.gamepad_scope_strip = strip;
        let gap = 6.0 * u;
        let labels: Vec<String> = scopes
            .iter()
            .map(|sc| {
                let ControlScope::System(i) = *sc;
                SYSTEMS[i].label.to_owned()
            })
            .collect();
        let widths: Vec<f32> =
            labels.iter().map(|l| text.width(l, 12.5 * u, Face::Bold) + 22.0 * u).collect();
        let whole: f32 = widths.iter().map(|w| w + gap).sum::<f32>() - gap;
        self.gamepad_scope_max_scroll = (whole - strip.w).max(0.0);
        self.gamepad_scope_scroll =
            self.gamepad_scope_scroll.clamp(0.0, self.gamepad_scope_max_scroll);

        canvas.clip(strip);
        let mut sx = strip.x - (self.gamepad_scope_scroll + self.gamepad_scope_over.offset);
        for ((&scope, lbl), &w) in scopes.iter().zip(&labels).zip(&widths) {
            let r = Rect::new(sx, strip.y + 2.0 * u, w, strip_h - 4.0 * u);
            if r.x + r.w >= strip.x && r.x <= strip.x + strip.w {
                let on = ed.scope == scope;
                canvas.rounded(r, 10.0 * u, if on { c.accent } else { c.raised });
                text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                    lbl,
                    12.5 * u,
                    Face::Bold,
                    if on { c.on_accent } else { c.text },
                );
                let x0 = r.x.max(strip.x);
                let x1 = (r.x + r.w).min(strip.x + strip.w);
                if x1 > x0 {
                    self.hits.push((
                        Rect::new(x0, strip.y, x1 - x0, strip.h),
                        Hit::MobileGamepadScope(scope),
                    ));
                }
            }
            sx += w + gap;
        }
        canvas.unclip();

        let mut y = strip.y + strip.h + 8.0 * u;

        // 2. Controller illustration preview card (using desktop controller PNG + live hotspot highlight).
        let preview_h = if fm.portrait { 154.0 * u } else { 120.0 * u };
        let pcard = Rect::new(area.x, y, area.w, preview_h);
        canvas.rounded(pcard, 14.0 * u, c.panel);
        canvas.outline(pcard, 14.0 * u, 1.0 * u, c.high);

        // Compute centered 400:260 art rect inside `pcard`.
        let pad_art = 10.0 * u;
        let max_aw = (pcard.w - pad_art * 2.0).max(60.0);
        let max_ah = (pcard.h - pad_art * 2.0).max(40.0);
        let art_aspect = 400.0 / 260.0;
        let (aw, ah) = if max_aw / max_ah > art_aspect {
            (max_ah * art_aspect, max_ah)
        } else {
            (max_aw, max_aw / art_aspect)
        };
        let art_r =
            Rect::new(pcard.x + (pcard.w - aw) * 0.5, pcard.y + (pcard.h - ah) * 0.5, aw, ah);
        if let Some(img) = self.art.get(spec) {
            canvas.image(art_r, img, 1.0);
        }
        let live_pad = setup.live_pads.first();
        let cap_idx = match ed.capture {
            Some(Capture::Single(i) | Capture::Wizard(i)) => Some(i),
            _ => None,
        };
        let active_idx = cap_idx.unwrap_or(ed.focused);
        for (idx, hs) in spec.hotspots.iter().enumerate() {
            let hx = art_r.x + hs.x * art_r.w;
            let hy = art_r.y + hs.y * art_r.h;
            let hr = (hs.r * art_r.w).max(8.0 * u);
            let pressed = live_pad.is_some_and(|p| ed.is_hotspot_pressed(idx, p));
            let focused = idx == active_idx;
            if pressed {
                canvas.circle((hx, hy), hr, Rgba(52, 199, 89, 150));
            } else if focused {
                canvas.circle((hx, hy), hr * 1.15, c.accent.alpha(120));
            }
            self.hits.push((
                Rect::new(hx - hr, hy - hr, hr * 2.0, hr * 2.0),
                Hit::MobileGamepadBind(idx),
            ));
        }
        y += preview_h + 8.0 * u;

        // 3. Action bar: Map All (Wizard) + Reset (or active capture prompt + Cancel).
        let act_h = 40.0 * u;
        if let Some(ci) = cap_idx {
            let banner = Rect::new(area.x, y, area.w, act_h);
            canvas.rounded(banner, 11.0 * u, c.accent.alpha(36));
            canvas.outline(banner, 11.0 * u, 1.5 * u, c.accent);
            let cancel_w = 82.0 * u;
            let cancel_r = Rect::new(
                banner.x + banner.w - cancel_w - 5.0 * u,
                banner.y + 4.0 * u,
                cancel_w,
                act_h - 8.0 * u,
            );
            let label = spec.hotspots.get(ci).map_or("control", |h| h.label);
            let prompt_txt = format!("Press button for {label}...");
            let pfit = text.fit(
                &prompt_txt,
                13.0 * u,
                Face::Bold,
                (cancel_r.x - banner.x - 18.0 * u).max(60.0),
            );
            text.draw(
                canvas,
                (banner.x + 12.0 * u, banner.y + banner.h * 0.5 + 4.5 * u),
                &pfit,
                13.0 * u,
                Face::Bold,
                c.text,
            );
            canvas.rounded(cancel_r, 8.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (cancel_r.x + cancel_r.w * 0.5, cancel_r.y + cancel_r.h * 0.5 + 4.5 * u),
                "Cancel",
                12.5 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((cancel_r, Hit::MobileGamepadCancelCapture));
        } else {
            let rst_w = 104.0 * u;
            let wiz_r = Rect::new(area.x, y, (area.w - rst_w - 8.0 * u).max(80.0 * u), act_h);
            canvas.rounded(wiz_r, 11.0 * u, c.accent);
            text.draw_centred(
                canvas,
                (wiz_r.x + wiz_r.w * 0.5, wiz_r.y + wiz_r.h * 0.5 + 5.0 * u),
                "Map All Buttons (Wizard)",
                13.5 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((wiz_r, Hit::MobileGamepadWizard));

            let rst_r = Rect::new(wiz_r.x + wiz_r.w + 8.0 * u, y, rst_w, act_h);
            canvas.rounded(rst_r, 11.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.5 + 5.0 * u),
                "Reset",
                13.5 * u,
                Face::Bold,
                c.danger,
            );
            self.hits.push((rst_r, Hit::MobileGamepadResetAll));
        }
        y += act_h + 8.0 * u;

        // 4. Single-column touch & gamepad scrollable binding list.
        let list_area = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(60.0 * u));
        let row_h = 52.0 * u;
        let row_gap = 6.0 * u;
        let whole_h = spec.hotspots.len() as f32 * (row_h + row_gap);
        if self.follow {
            let target_y = active_idx as f32 * (row_h + row_gap);
            if target_y < self.scrolled {
                self.scrolled = target_y;
            } else if target_y + row_h > self.scrolled + list_area.h {
                self.scrolled = target_y + row_h - list_area.h;
            }
            self.follow = false;
        }
        self.max_scroll = (whole_h - list_area.h).max(0.0);
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);

        canvas.clip(list_area);
        let mut ry = list_area.y - (self.scrolled + self.scroll_over.offset);
        for (idx, hs) in spec.hotspots.iter().enumerate() {
            let r = Rect::new(list_area.x, ry, list_area.w, row_h);
            if r.y + r.h >= list_area.y && r.y <= list_area.y + list_area.h {
                let focused = idx == active_idx && !setup.sidebar_focus;
                let pressed = live_pad.is_some_and(|p| ed.is_hotspot_pressed(idx, p));
                canvas.rounded(r, 11.0 * u, if focused { c.raised } else { c.panel });
                if focused {
                    canvas.outline(r, 11.0 * u, 2.0 * u, c.accent);
                }
                if pressed {
                    canvas.circle((r.x + 14.0 * u, r.y + r.h * 0.5), 4.5 * u, Rgba::hex(0x34c759));
                }
                let tx = r.x + if pressed { 26.0 * u } else { 14.0 * u };
                let (pad_lbl, _) = ed.binding_labels(idx);
                let val_txt = if pad_lbl.is_empty() { "Unbound".to_owned() } else { pad_lbl };
                let vw = (text.width(&val_txt, 13.0 * u, Face::Bold) + 16.0 * u).min(r.w * 0.48);
                let lfit =
                    text.fit(hs.label, 14.5 * u, Face::Bold, (r.w - vw - 34.0 * u).max(60.0));
                text.draw(
                    canvas,
                    (tx, r.y + r.h * 0.5 + 5.0 * u),
                    &lfit,
                    14.5 * u,
                    Face::Bold,
                    c.text,
                );

                let vr = Rect::new(r.x + r.w - vw - 10.0 * u, r.y + 9.0 * u, vw, r.h - 18.0 * u);
                canvas.rounded(vr, 8.0 * u, c.background);
                let vfit = text.fit(&val_txt, 12.5 * u, Face::Bold, vr.w - 10.0 * u);
                text.draw_centred(
                    canvas,
                    (vr.x + vr.w * 0.5, vr.y + vr.h * 0.5 + 4.5 * u),
                    &vfit,
                    12.5 * u,
                    Face::Bold,
                    c.accent,
                );
                let y0 = r.y.max(list_area.y);
                let y1 = (r.y + r.h).min(list_area.y + list_area.h);
                if y1 > y0 {
                    self.hits.push((Rect::new(r.x, y0, r.w, y1 - y0), Hit::MobileGamepadBind(idx)));
                }
            }
            ry += row_h + row_gap;
        }
        canvas.unclip();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_appearance(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        if setup.custom_theme_open {
            self.draw_custom_theme_editor(canvas, text, theme, u, area, setup, settings);
        } else {
            self.draw_appearance_body(canvas, text, theme, u, area, setup, settings, true);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_appearance_body(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
        mobile: bool,
    ) {
        self.ensure_system_icons();
        let c = &theme.colours;
        let gap = 10.0 * u;
        let box_pad = if mobile { 12.0 * u } else { 14.0 * u };
        let inner_w = (area.w - box_pad * 2.0).max(160.0 * u);

        // Responsive column count for the 21 emulator theme tiles inside Box 2.
        let emu_cols: usize = if inner_w >= 540.0 * u {
            4
        } else if inner_w >= 360.0 * u {
            3
        } else {
            2
        };
        let emu_rows = EMULATOR_THEMES.len().div_ceil(emu_cols);

        // Compute total vertical height for smooth scrolling.
        let is_mobile_4 =
            mobile && matches!(theme.style, UiStyle::Deck | UiStyle::Folio | UiStyle::Kart);
        let style_h = if mobile { 208.0 * u } else { 112.0 * u };
        let layout_h = if is_mobile_4 && area.w < 460.0 * u { 156.0 * u } else { 80.0 * u };
        let mode_card_h = if mobile { 84.0 * u } else { 82.0 * u };
        let dyn_row_h = if mobile { 58.0 * u } else { 52.0 * u };
        let amb_row_h = if mobile { 58.0 * u } else { 52.0 * u };
        let mode_box_h = box_pad
            + 24.0 * u
            + mode_card_h
            + 12.0 * u
            + 1.0
            + 10.0 * u
            + dyn_row_h
            + 8.0 * u
            + amb_row_h
            + box_pad;
        let emu_tile_h = if mobile { 78.0 * u } else { 76.0 * u };
        let emu_gap = 8.0 * u;
        let emu_grid_h =
            emu_rows as f32 * emu_tile_h + (emu_rows.saturating_sub(1) as f32) * emu_gap;
        let emu_box_h = box_pad + 26.0 * u + emu_grid_h + box_pad;
        let lang_cols: usize = if inner_w >= 540.0 * u {
            4
        } else if inner_w >= 340.0 * u {
            3
        } else {
            2
        };
        let lang_total = 1 + crate::i18n::Locale::COUNT;
        let lang_rows = lang_total.div_ceil(lang_cols);
        let lang_tile_h = if mobile { 42.0 * u } else { 38.0 * u };
        let lang_gap = 8.0 * u;
        let lang_grid_h =
            lang_rows as f32 * lang_tile_h + (lang_rows.saturating_sub(1) as f32) * lang_gap;
        let lang_box_h = box_pad + 26.0 * u + lang_grid_h + box_pad;
        let mobile_mode_h = if !setup.facts.android { 56.0 * u + 14.0 * u } else { 0.0 };
        let fullscreen_h = if !mobile && !setup.facts.android { 54.0 * u + 14.0 * u } else { 0.0 };
        let restore_h = if mobile { 46.0 * u } else { 0.0 };
        let style_block_h = 24.0 * u + style_h + 14.0 * u;
        let whole = style_block_h
            + mobile_mode_h
            + 24.0 * u
            + layout_h
            + 18.0 * u
            + mode_box_h
            + 16.0 * u
            + emu_box_h
            + 16.0 * u
            + lang_box_h
            + 16.0 * u
            + fullscreen_h
            + restore_h
            + 16.0 * u;

        self.max_scroll = (whole - area.h).max(0.0);
        if self.follow && !setup.sidebar_focus && !mobile {
            let after_style = style_block_h + mobile_mode_h;
            let emu_top = after_style + 24.0 * u + layout_h + 18.0 * u + mode_box_h + 16.0 * u;
            let lang_top = emu_top + emu_box_h + 16.0 * u;
            let target_y = match setup.appearance_section {
                0 => 0.0,
                1 => style_block_h,
                2 => after_style,
                3 => after_style + 24.0 * u + layout_h + 18.0 * u,
                4 => {
                    after_style + 24.0 * u + layout_h + 18.0 * u + mode_box_h
                        - dyn_row_h
                        - amb_row_h
                        - box_pad
                }
                5 => emu_top,
                6 => lang_top,
                _ => whole,
            };
            let target_h = match setup.appearance_section {
                0 => style_block_h,
                1 => mobile_mode_h,
                2 => layout_h + 24.0 * u,
                3 => mode_card_h + 48.0 * u,
                4 => dyn_row_h + amb_row_h + 24.0 * u,
                5 => emu_box_h.min(area.h),
                6 => lang_box_h.min(area.h),
                _ => fullscreen_h + 16.0 * u,
            };
            if target_y < self.scrolled {
                self.scrolled = target_y;
            } else if target_y + target_h > self.scrolled + area.h {
                self.scrolled = target_y + target_h - area.h;
            }
        }
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);
        canvas.clip(area);
        let mut y = area.y - (self.scrolled + self.scroll_over.offset);
        let clip_top = area.y;
        let clip_bot = area.y + area.h;

        // 0. Interface Style Switcher (DECK, KART, FOLIO, FORGE-01)
        let sec_foc = !setup.sidebar_focus && !mobile;
        text.draw(
            canvas,
            (area.x + 4.0 * u, y + 15.0 * u),
            crate::i18n::t("settings.appearance.interface_style"),
            12.0 * u,
            section_face(theme),
            if sec_foc && setup.appearance_section == 0 {
                c.accent
            } else {
                section_col(theme, c.dim)
            },
        );
        y += 24.0 * u;
        let style_cols: usize = if mobile { 2 } else { 4 };
        let style_card_w = (area.w - gap * (style_cols - 1) as f32) / style_cols as f32;
        let style_row_h = if mobile { (style_h - gap) * 0.5 } else { style_h };
        for (i, &style) in UiStyle::ALL.iter().enumerate() {
            let col = i % style_cols;
            let row = i / style_cols;
            let r = Rect::new(
                area.x + col as f32 * (style_card_w + gap),
                y + row as f32 * (style_row_h + gap),
                style_card_w,
                style_row_h,
            );
            let active = settings.theme.style == style;
            let foc = sec_foc && setup.appearance_section == 0 && active;
            let cr = match style {
                UiStyle::Deck => 14.0 * u,
                UiStyle::Kart => 7.0 * u,
                UiStyle::Folio => 9.0 * u,
                UiStyle::Forge01 => 3.0 * u,
            };
            let fill = if foc {
                c.high
            } else if active {
                c.raised
            } else {
                c.panel
            };
            if style == UiStyle::Forge01 {
                canvas.chamfered(r, 6.0 * u, fill);
                canvas.chamfered_outline(
                    r,
                    6.0 * u,
                    if foc {
                        2.5 * u
                    } else if active {
                        2.0 * u
                    } else {
                        1.0 * u
                    },
                    if active || foc { c.accent } else { c.high },
                );
            } else {
                canvas.rounded(r, cr, fill);
                canvas.outline(
                    r,
                    cr,
                    if foc {
                        2.5 * u
                    } else if active {
                        2.0 * u
                    } else {
                        1.0 * u
                    },
                    if active || foc { c.accent } else { c.high },
                );
            }
            // Signature geometric shell emblem centered at top of each style card.
            let sw = style.swatch();
            let logo_w = (40.0 * u).min(r.w - 20.0 * u);
            let logo_h = 30.0 * u;
            let logo_r = Rect::new(r.x + (r.w - logo_w) * 0.5, r.y + 12.0 * u, logo_w, logo_h);
            crate::style::draw_shell_logo(
                canvas,
                text,
                logo_r,
                style,
                if active || foc { sw } else { sw.alpha(185) },
                if active { c.background } else { c.raised },
                if active { c.text } else { c.dim },
                u,
            );
            let title_face = match style {
                UiStyle::Folio => Face::SerifBold,
                UiStyle::Forge01 | UiStyle::Kart => Face::MonoBold,
                UiStyle::Deck => Face::Bold,
            };
            let lbl = text.fit(style.label(), 14.5 * u, title_face, r.w - 16.0 * u);
            text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + style_row_h * 0.62),
                &lbl,
                14.5 * u,
                title_face,
                if active { c.text } else { c.dim },
            );
            let sub = text.fit(style.tagline(), 10.5 * u, Face::Regular, r.w - 14.0 * u);
            text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + style_row_h * 0.84),
                &sub,
                10.5 * u,
                Face::Regular,
                if active { c.accent } else { c.dim },
            );
            if r.y + r.h > clip_top && r.y < clip_bot {
                self.hits.push((r, Hit::PickStyle(style)));
            }
        }
        y += style_h + 14.0 * u;

        // 1. Mobile Mode toggle (visible right under Interface Style in both desktop & mobile modes
        //    on non-Android so touch computer users and developers can toggle in & out immediately).
        if !setup.facts.android {
            let mm_h = 56.0 * u;
            let mm_r = Rect::new(area.x, y, area.w, mm_h);
            let mm_foc = sec_foc && setup.appearance_section == 1;
            canvas.rounded(mm_r, 12.0 * u, if mm_foc { c.high } else { c.panel });
            canvas.outline(
                mm_r,
                12.0 * u,
                if mm_foc { 2.0 * u } else { 1.0 * u },
                if mm_foc { c.accent } else { c.high },
            );
            text.draw(
                canvas,
                (mm_r.x + 14.0 * u, mm_r.y + 34.0 * u),
                ui::CONTROLLER,
                18.0 * u,
                Face::Icons,
                c.accent,
            );
            let sw_w = 46.0 * u;
            let sw_h = 26.0 * u;
            let sw_r = Rect::new(
                mm_r.x + mm_r.w - sw_w - 14.0 * u,
                mm_r.y + (mm_r.h - sw_h) * 0.5,
                sw_w,
                sw_h,
            );
            let max_tw = (sw_r.x - (mm_r.x + 42.0 * u) - 10.0 * u).max(80.0 * u);
            let mm_title = text.fit(
                crate::i18n::t("settings.appearance.mobile_mode"),
                14.0 * u,
                Face::Bold,
                max_tw,
            );
            text.draw(
                canvas,
                (mm_r.x + 42.0 * u, mm_r.y + 25.0 * u),
                &mm_title,
                14.0 * u,
                Face::Bold,
                c.text,
            );
            let mm_sub = text.fit(
                crate::i18n::t("settings.appearance.mobile_mode_desc"),
                11.5 * u,
                Face::Regular,
                max_tw,
            );
            text.draw(
                canvas,
                (mm_r.x + 42.0 * u, mm_r.y + 44.0 * u),
                &mm_sub,
                11.5 * u,
                Face::Regular,
                c.dim,
            );
            let on = settings.mobile_mode;
            if !f01_toggle_if(canvas, theme, sw_r, on, u) {
                canvas.rounded(sw_r, sw_h * 0.5, if on { c.accent } else { c.raised });
                canvas.outline(sw_r, sw_h * 0.5, 1.0 * u, if on { c.accent } else { c.high });
                let knob_r = (sw_h - 6.0 * u) * 0.5;
                let knob_x =
                    if on { sw_r.x + sw_r.w - knob_r - 3.0 * u } else { sw_r.x + knob_r + 3.0 * u };
                canvas.circle(
                    (knob_x, sw_r.y + sw_r.h * 0.5),
                    knob_r,
                    if on { c.on_accent } else { c.text },
                );
            }
            if mm_r.y + mm_r.h > clip_top && mm_r.y < clip_bot {
                self.hits.push((mm_r, Hit::ToggleMobileMode));
            }
            y += mm_h + 14.0 * u;
        }

        // 2. Collection / Library View Preset
        let sec_layout = if setup.facts.android { 1 } else { 2 };
        let sec_mode = sec_layout + 1;
        let sec_dyn = sec_layout + 2;
        let sec_emu = sec_layout + 3;
        text.draw(
            canvas,
            (area.x + 4.0 * u, y + 15.0 * u),
            if mobile {
                crate::i18n::t("settings.appearance.library_view")
            } else {
                crate::i18n::t("settings.appearance.collection_view_preset")
            },
            12.0 * u,
            section_face(theme),
            if sec_foc && setup.appearance_section == sec_layout {
                c.accent
            } else {
                section_col(theme, c.dim)
            },
        );
        y += 24.0 * u;
        if mobile && !matches!(theme.style, UiStyle::Deck | UiStyle::Folio | UiStyle::Kart) {
            let half_w = (area.w - gap) * 0.5;
            for (i, &layout) in [Layout::Tiles, Layout::List].iter().enumerate() {
                let r = Rect::new(area.x + i as f32 * (half_w + gap), y, half_w, layout_h);
                let active = if layout == Layout::Tiles {
                    settings.view != Layout::List
                } else {
                    settings.view == Layout::List
                };
                canvas.rounded(r, 14.0 * u, if active { c.raised } else { c.panel });
                canvas.outline(
                    r,
                    14.0 * u,
                    if active { 2.0 * u } else { 1.0 * u },
                    if active { c.accent } else { c.high },
                );
                text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + 36.0 * u),
                    layout.icon(),
                    24.0 * u,
                    Face::Icons,
                    if active { c.accent } else { c.dim },
                );
                let label = if layout == Layout::Tiles {
                    crate::i18n::t("layouts.box_art_grid")
                } else {
                    crate::i18n::t("layouts.list_view")
                };
                text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + 64.0 * u),
                    label,
                    13.0 * u,
                    Face::Bold,
                    if active { c.text } else { c.dim },
                );
                if r.y + r.h > clip_top && r.y < clip_bot {
                    self.hits.push((r, Hit::PickLayout(layout)));
                }
            }
        } else {
            let layouts = match theme.style {
                UiStyle::Deck => [Layout::Showcase, Layout::Compact, Layout::Tiles, Layout::List],
                UiStyle::Folio => [Layout::Showcase, Layout::Tiles, Layout::List, Layout::Compact],
                UiStyle::Kart => [Layout::Tiles, Layout::Showcase, Layout::List, Layout::Compact],
                _ => Layout::ALL,
            };
            let cols: usize = if is_mobile_4 && area.w < 460.0 * u { 2 } else { 4 };
            let card_w = (area.w - gap * (cols - 1) as f32) / cols as f32;
            let row_h = if cols == 2 { (layout_h - gap) * 0.5 } else { layout_h };
            for (i, &layout) in layouts.iter().enumerate() {
                let col = i % cols;
                let row = i / cols;
                let r = Rect::new(
                    area.x + col as f32 * (card_w + gap),
                    y + row as f32 * (row_h + gap),
                    card_w,
                    row_h,
                );
                let active = settings.view == layout;
                let foc = sec_foc && setup.appearance_section == sec_layout && active;
                canvas.rounded(
                    r,
                    12.0 * u,
                    if foc {
                        c.high
                    } else if active {
                        c.raised
                    } else {
                        c.panel
                    },
                );
                canvas.outline(
                    r,
                    12.0 * u,
                    if foc {
                        2.5 * u
                    } else if active {
                        2.0 * u
                    } else {
                        1.0 * u
                    },
                    if active || foc { c.accent } else { c.high },
                );
                text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + row_h * 0.45),
                    layout.icon(),
                    24.0 * u,
                    Face::Icons,
                    if active { c.accent } else { c.dim },
                );
                let raw_lbl = match theme.style {
                    UiStyle::Deck => crate::shells::deck::deck_view_label(layout),
                    UiStyle::Folio => crate::shells::folio::folio_view_label(layout),
                    UiStyle::Kart => crate::shells::kart::kart_view_label(layout),
                    _ => layout.label(),
                };
                let lbl = text.fit(raw_lbl, 13.0 * u, Face::Bold, r.w - 12.0 * u);
                let ly = r.y + row_h * 0.80;
                if ly - 13.0 * u >= clip_top && ly + 3.0 * u <= clip_bot {
                    text.draw_centred(
                        canvas,
                        (r.x + r.w * 0.5, ly),
                        &lbl,
                        13.0 * u,
                        Face::Bold,
                        if active { c.text } else { c.dim },
                    );
                }
                if r.y + r.h > clip_top && r.y < clip_bot {
                    self.hits.push((r, Hit::PickLayout(layout)));
                }
            }
        }
        y += layout_h + 18.0 * u;

        // 2. Box 1: Theme Mode (Dark / Light / Custom) + "Use emulator theme when selected" toggle
        let effective_mode = settings.theme.effective_mode(self.display.dark_mode);
        let is_dark = effective_mode != ThemeMode::Light;
        let is_custom = effective_mode == ThemeMode::Custom;

        let mode_box = Rect::new(area.x, y, area.w, mode_box_h);
        canvas.rounded(mode_box, 14.0 * u, c.panel);
        canvas.outline(
            mode_box,
            14.0 * u,
            if sec_foc && setup.appearance_section == sec_mode { 2.0 * u } else { 1.0 * u },
            if sec_foc && setup.appearance_section == sec_mode { c.accent } else { c.high },
        );

        let mut my = mode_box.y + box_pad;
        text.draw(
            canvas,
            (mode_box.x + box_pad, my + 14.0 * u),
            crate::i18n::t("settings.appearance.theme_mode"),
            12.0 * u,
            section_face(theme),
            section_col(theme, c.dim),
        );
        if settings.theme.mode.is_none() {
            let badge = crate::i18n::t("settings.appearance.auto_os");
            let bw = text.width(badge, 11.0 * u, Face::Bold) + 14.0 * u;
            let br = Rect::new(mode_box.x + mode_box.w - box_pad - bw, my, bw, 20.0 * u);
            canvas.rounded(br, 10.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (br.x + br.w * 0.5, br.y + 14.0 * u),
                badge,
                11.0 * u,
                Face::Bold,
                c.dim,
            );
        }
        my += 24.0 * u;

        let mode_gap = 8.0 * u;
        let mode_w = (inner_w - mode_gap * 2.0) / 3.0;
        let custom_preview = settings.theme.custom.to_theme();
        for (i, &mode) in ThemeMode::ALL.iter().enumerate() {
            let r = Rect::new(
                mode_box.x + box_pad + i as f32 * (mode_w + mode_gap),
                my,
                mode_w,
                mode_card_h,
            );
            let active = effective_mode == mode;
            canvas.rounded(r, 12.0 * u, if active { c.raised } else { c.background });
            canvas.outline(
                r,
                12.0 * u,
                if active { 2.0 * u } else { 1.0 * u },
                if active { c.accent } else { c.high },
            );
            let sw_cols = match mode {
                ThemeMode::Dark => {
                    [DARK.colours.background, DARK.colours.panel, DARK.colours.accent]
                }
                ThemeMode::Light => {
                    [LIGHT.colours.background, LIGHT.colours.panel, LIGHT.colours.accent]
                }
                ThemeMode::Custom => [
                    custom_preview.colours.background,
                    custom_preview.colours.panel,
                    custom_preview.colours.accent,
                ],
            };
            let sy = r.y + 24.0 * u;
            let sr = 9.5 * u;
            let step = (sr * 2.25).min(r.w * 0.24);
            let cx = r.x + r.w * 0.5;
            for (si, &scol) in sw_cols.iter().enumerate() {
                let sx = cx + (si as f32 - 1.0) * step;
                canvas.circle((sx, sy), sr, scol);
                canvas.ring((sx, sy), sr, 1.0 * u, c.high);
            }
            let lbl = text.fit(mode.label(), 13.5 * u, Face::Bold, r.w - 10.0 * u);
            text.draw_centred(
                canvas,
                (cx, r.y + 54.0 * u),
                &lbl,
                13.5 * u,
                Face::Bold,
                if active { c.text } else { c.dim },
            );
            let sub = match mode {
                ThemeMode::Dark => crate::i18n::t("settings.appearance.dark_base"),
                ThemeMode::Light => crate::i18n::t("settings.appearance.light_base"),
                ThemeMode::Custom => crate::i18n::t("settings.appearance.edit_colors"),
            };
            let sub_fit = text.fit(sub, 10.5 * u, Face::Regular, r.w - 8.0 * u);
            text.draw_centred(
                canvas,
                (cx, r.y + 71.0 * u),
                &sub_fit,
                10.5 * u,
                Face::Regular,
                if active && mode == ThemeMode::Custom { c.accent } else { c.dim },
            );
            if r.y + r.h > clip_top && r.y < clip_bot {
                let y0 = r.y.max(clip_top);
                let y1 = (r.y + r.h).min(clip_bot);
                if y1 > y0 {
                    self.hits.push((Rect::new(r.x, y0, r.w, y1 - y0), Hit::PickThemeMode(mode)));
                }
            }
        }
        my += mode_card_h + 12.0 * u;

        // Divider + "Use emulator theme when selected" toggle inside Box 1
        canvas.fill(Rect::new(mode_box.x + box_pad, my, inner_w, 1.0), c.high);
        my += 11.0 * u;

        let dyn_r = Rect::new(mode_box.x + box_pad, my, inner_w, dyn_row_h);
        canvas.rounded(dyn_r, 10.0 * u, c.background);
        let sw_w = 46.0 * u;
        let sw_h = 26.0 * u;
        let sw_r = Rect::new(
            dyn_r.x + dyn_r.w - sw_w - 10.0 * u,
            dyn_r.y + (dyn_r.h - sw_h) * 0.5,
            sw_w,
            sw_h,
        );
        let dyn_on = settings.theme.dynamic_emulator;
        let sw_col =
            if dyn_on { if is_custom { c.accent.alpha(120) } else { c.accent } } else { c.raised };
        let knob_r = (sw_h - 6.0 * u) * 0.5;
        if !f01_toggle_if(canvas, theme, sw_r, dyn_on, u) {
            canvas.rounded(sw_r, sw_h * 0.5, sw_col);
            canvas.outline(sw_r, sw_h * 0.5, 1.0 * u, if dyn_on { sw_col } else { c.high });
            let knob_x =
                if dyn_on { sw_r.x + sw_r.w - knob_r - 3.0 * u } else { sw_r.x + knob_r + 3.0 * u };
            canvas.circle(
                (knob_x, sw_r.y + sw_r.h * 0.5),
                knob_r,
                if dyn_on { c.on_accent } else { c.text },
            );
        }

        let text_max = (sw_r.x - dyn_r.x - 18.0 * u).max(80.0 * u);
        let dyn_title = text.fit(
            crate::i18n::t("settings.appearance.dynamic_theme"),
            13.5 * u,
            Face::Bold,
            text_max,
        );
        text.draw(
            canvas,
            (dyn_r.x + 12.0 * u, dyn_r.y + dyn_r.h * 0.43),
            &dyn_title,
            13.5 * u,
            Face::Bold,
            if is_custom { c.dim } else { c.text },
        );
        let dyn_sub = if is_custom {
            crate::i18n::t("settings.appearance.dynamic_overridden")
        } else {
            crate::i18n::t("settings.appearance.dynamic_home_desc")
        };
        let dyn_sub_fit = text.fit(dyn_sub, 11.5 * u, Face::Regular, text_max);
        text.draw(
            canvas,
            (dyn_r.x + 12.0 * u, dyn_r.y + dyn_r.h * 0.78),
            &dyn_sub_fit,
            11.5 * u,
            Face::Regular,
            c.dim,
        );
        if dyn_r.y + dyn_r.h > clip_top && dyn_r.y < clip_bot {
            if sec_foc && setup.appearance_section == sec_dyn {
                canvas.outline(dyn_r, 10.0 * u, 2.0 * u, c.accent);
            }
            self.hits.push((dyn_r, Hit::ToggleDynamicTheme));
        }

        // Ambient Hero Backdrop toggle inside Box 1
        my += dyn_row_h + 8.0 * u;
        let amb_r = Rect::new(mode_box.x + box_pad, my, inner_w, amb_row_h);
        canvas.rounded(amb_r, 10.0 * u, c.background);
        let asw_r = Rect::new(
            amb_r.x + amb_r.w - sw_w - 10.0 * u,
            amb_r.y + (amb_r.h - sw_h) * 0.5,
            sw_w,
            sw_h,
        );
        let amb_on = settings.theme.ambient_hero;
        let asw_col = if amb_on { c.accent } else { c.raised };
        if !f01_toggle_if(canvas, theme, asw_r, amb_on, u) {
            canvas.rounded(asw_r, sw_h * 0.5, asw_col);
            canvas.outline(asw_r, sw_h * 0.5, 1.0 * u, if amb_on { asw_col } else { c.high });
            let aknob_x = if amb_on {
                asw_r.x + asw_r.w - knob_r - 3.0 * u
            } else {
                asw_r.x + knob_r + 3.0 * u
            };
            canvas.circle(
                (aknob_x, asw_r.y + asw_r.h * 0.5),
                knob_r,
                if amb_on { c.on_accent } else { c.text },
            );
        }
        let amb_title = text.fit(
            crate::i18n::t("settings.appearance.ambient_hero"),
            13.5 * u,
            Face::Bold,
            text_max,
        );
        text.draw(
            canvas,
            (amb_r.x + 12.0 * u, amb_r.y + amb_r.h * 0.43),
            &amb_title,
            13.5 * u,
            Face::Bold,
            c.text,
        );
        let amb_sub = text.fit(
            crate::i18n::t("settings.appearance.ambient_hero_full_desc"),
            11.5 * u,
            Face::Regular,
            text_max,
        );
        text.draw(
            canvas,
            (amb_r.x + 12.0 * u, amb_r.y + amb_r.h * 0.78),
            &amb_sub,
            11.5 * u,
            Face::Regular,
            c.dim,
        );
        if amb_r.y + amb_r.h > clip_top && amb_r.y < clip_bot {
            let y0 = amb_r.y.max(clip_top);
            let y1 = (amb_r.y + amb_r.h).min(clip_bot);
            if y1 - y0 >= if mobile { 36.0 * u } else { 1.0 } {
                self.hits.push((Rect::new(amb_r.x, y0, amb_r.w, y1 - y0), Hit::ToggleAmbientHero));
            }
        }

        y += mode_box_h + 16.0 * u;

        // 3. Box 2: Emulator Themes (all 21 official emuforge emulators)
        let emu_box = Rect::new(area.x, y, area.w, emu_box_h);
        canvas.rounded(emu_box, 14.0 * u, c.panel);
        canvas.outline(
            emu_box,
            14.0 * u,
            if sec_foc && setup.appearance_section == sec_emu { 2.0 * u } else { 1.0 * u },
            if sec_foc && setup.appearance_section == sec_emu { c.accent } else { c.high },
        );

        let mut ey = emu_box.y + box_pad;
        text.draw(
            canvas,
            (emu_box.x + box_pad, ey + 14.0 * u),
            crate::i18n::t("settings.appearance.emulator_themes"),
            12.0 * u,
            section_face(theme),
            section_col(theme, c.dim),
        );
        if is_custom {
            let note = crate::i18n::t("settings.appearance.overridden_by_custom");
            let nw = text.width(note, 11.0 * u, Face::Regular);
            text.draw(
                canvas,
                (emu_box.x + emu_box.w - box_pad - nw, ey + 14.0 * u),
                note,
                11.0 * u,
                Face::Regular,
                c.dim,
            );
        } else if settings.theme.emulator.is_some() {
            let clr = crate::i18n::t("common.default");
            let cw = text.width(clr, 11.5 * u, Face::Bold) + 18.0 * u;
            let cr = Rect::new(emu_box.x + emu_box.w - box_pad - cw, ey - 1.0 * u, cw, 22.0 * u);
            canvas.rounded(cr, 11.0 * u, c.raised);
            canvas.outline(cr, 11.0 * u, 1.0 * u, c.high);
            text.draw_centred(
                canvas,
                (cr.x + cr.w * 0.5, cr.y + 15.0 * u),
                clr,
                11.5 * u,
                Face::Bold,
                c.text,
            );
            if cr.y + cr.h > clip_top && cr.y < clip_bot {
                self.hits.push((cr, Hit::ClearEmulatorTheme));
            }
        } else {
            let note = crate::i18n::t("settings.appearance.default_emuforge");
            let nw = text.width(note, 11.0 * u, Face::Regular);
            text.draw(
                canvas,
                (emu_box.x + emu_box.w - box_pad - nw, ey + 14.0 * u),
                note,
                11.0 * u,
                Face::Regular,
                c.dim,
            );
        }
        ey += 26.0 * u;

        let tile_w = (inner_w - emu_gap * (emu_cols.saturating_sub(1) as f32)) / emu_cols as f32;
        for (idx, pal) in EMULATOR_THEMES.iter().enumerate() {
            let col = idx % emu_cols;
            let row = idx / emu_cols;
            let r = Rect::new(
                emu_box.x + box_pad + col as f32 * (tile_w + emu_gap),
                ey + row as f32 * (emu_tile_h + emu_gap),
                tile_w,
                emu_tile_h,
            );
            if r.y + r.h < clip_top - 4.0 * u || r.y > clip_bot + 4.0 * u {
                continue;
            }
            let selected = settings.theme.emulator.as_deref() == Some(pal.id);
            let active = selected && !is_custom;
            let emu_foc = sec_foc
                && setup.appearance_section == sec_emu
                && setup.appearance_emu_idx == idx + 1;
            let pal_theme = pal.theme(is_dark);

            canvas.rounded(
                r,
                11.0 * u,
                if emu_foc {
                    c.high
                } else if active {
                    c.raised
                } else {
                    c.background
                },
            );
            canvas.outline(
                r,
                11.0 * u,
                if emu_foc {
                    2.5 * u
                } else if active {
                    2.0 * u
                } else {
                    1.0 * u
                },
                if emu_foc || active {
                    c.accent
                } else if selected {
                    c.dim
                } else {
                    c.high
                },
            );

            // Top row: crisp emulator text wordmark badge (lazily rasterized once on first view).
            let pad_x = 9.0 * u;
            let wm_h = 24.0 * u;
            let wm_max = (r.w - pad_x * 2.0).max(40.0 * u);
            if let Some(wm) = crate::style::emulator_wordmark_at(idx) {
                let _ = crate::style::draw_wordmark_badge(
                    canvas,
                    &wm,
                    r.x + pad_x,
                    r.y + 8.0 * u,
                    wm_h,
                    wm_max,
                );
            } else if let Some(sys_idx) = SYSTEMS.iter().position(|s| s.folder == pal.folder)
                && let Some(Some(img)) = self.system_icons.get(sys_idx)
            {
                let ir = Rect::new(r.x + pad_x, r.y + 8.0 * u, 20.0 * u, 20.0 * u);
                canvas.image(ir, img, 1.0);
            }

            // Middle row: readable system name.
            let lbl_max = (r.w - pad_x * 2.0 - if active { 20.0 * u } else { 0.0 }).max(32.0 * u);
            let lbl = text.fit(pal.label, 11.5 * u, Face::Bold, lbl_max);
            text.draw(
                canvas,
                (r.x + pad_x, r.y + 47.0 * u),
                &lbl,
                11.5 * u,
                Face::Bold,
                if active {
                    c.text
                } else if is_custom {
                    c.dim
                } else {
                    c.text
                },
            );

            // Bottom row: 3 Dark/Light-adapted swatches + subtle active check
            let sy = r.y + r.h - 13.0 * u;
            let sr = 6.5 * u;
            let swatches =
                [pal_theme.colours.background, pal_theme.colours.panel, pal_theme.colours.accent];
            for (si, &scol) in swatches.iter().enumerate() {
                let sx = r.x + pad_x + sr + si as f32 * (sr * 2.35);
                canvas.circle((sx, sy), sr, scol);
                canvas.ring((sx, sy), sr, 1.0 * u, c.high);
            }
            if active {
                text.draw(
                    canvas,
                    (r.x + r.w - 22.0 * u, sy + 5.0 * u),
                    ui::CHECK_CIRCLE,
                    14.0 * u,
                    Face::Icons,
                    c.accent,
                );
            }
            if r.y + r.h > clip_top && r.y < clip_bot {
                self.hits.push((r, Hit::PickEmulatorTheme(idx)));
            }
        }

        y += emu_box_h + 16.0 * u;

        // 4. Language selector (Auto OS/Browser + 16 native autonyms)
        let sec_lang = sec_emu + 1;
        let lang_box = Rect::new(area.x, y, area.w, lang_box_h);
        canvas.rounded(lang_box, 14.0 * u, c.panel);
        canvas.outline(
            lang_box,
            14.0 * u,
            if sec_foc && setup.appearance_section == sec_lang { 2.0 * u } else { 1.0 * u },
            if sec_foc && setup.appearance_section == sec_lang { c.accent } else { c.high },
        );
        let mut ly = lang_box.y + box_pad;
        text.draw(
            canvas,
            (lang_box.x + box_pad, ly + 14.0 * u),
            crate::i18n::t("settings.appearance.language"),
            12.0 * u,
            section_face(theme),
            section_col(theme, c.dim),
        );
        if settings.language.is_none() {
            let auto_badge = crate::i18n::t("settings.appearance.auto_os");
            let bw = text.width(auto_badge, 11.0 * u, Face::Bold) + 14.0 * u;
            let br = Rect::new(lang_box.x + lang_box.w - box_pad - bw, ly, bw, 20.0 * u);
            canvas.rounded(br, 10.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (br.x + br.w * 0.5, br.y + 14.0 * u),
                auto_badge,
                11.0 * u,
                Face::Bold,
                c.dim,
            );
        }
        ly += 26.0 * u;

        let lang_tile_w = (inner_w - lang_gap * (lang_cols - 1) as f32) / lang_cols as f32;
        for idx in 0..lang_total {
            let col = idx % lang_cols;
            let row = idx / lang_cols;
            let r = Rect::new(
                lang_box.x + box_pad + col as f32 * (lang_tile_w + lang_gap),
                ly + row as f32 * (lang_tile_h + lang_gap),
                lang_tile_w,
                lang_tile_h,
            );
            let choice =
                if idx == 0 { None } else { crate::i18n::Locale::ALL.get(idx - 1).copied() };
            let active = match choice {
                None => settings.language.is_none(),
                Some(loc) => settings.language.as_deref() == Some(loc.code()),
            };
            let foc =
                sec_foc && setup.appearance_section == sec_lang && setup.appearance_lang_idx == idx;
            canvas.rounded(
                r,
                10.0 * u,
                if foc {
                    c.high
                } else if active {
                    c.raised
                } else {
                    c.background
                },
            );
            canvas.outline(
                r,
                10.0 * u,
                if foc || active { 2.0 * u } else { 1.0 * u },
                if foc || active { c.accent } else { c.high },
            );
            let raw_lbl = match choice {
                None => crate::i18n::t("settings.appearance.auto_system"),
                Some(loc) => loc.autonym(),
            };
            let lbl = text.fit(raw_lbl, 12.5 * u, Face::Bold, r.w - 12.0 * u);
            text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.5 * u),
                &lbl,
                12.5 * u,
                Face::Bold,
                if active || foc { c.text } else { c.dim },
            );
            if r.y + r.h > clip_top && r.y < clip_bot {
                let y0 = r.y.max(clip_top);
                let y1 = (r.y + r.h).min(clip_bot);
                if y1 > y0 {
                    self.hits.push((Rect::new(r.x, y0, r.w, y1 - y0), Hit::PickLanguage(choice)));
                }
            }
        }

        y += lang_box_h + 16.0 * u;

        // 5. Desktop Fullscreen toggle
        if !mobile && !setup.facts.android {
            let fs_r = Rect::new(area.x, y, area.w, 54.0 * u);
            let fs_foc = sec_foc && setup.appearance_section == sec_lang + 1;
            canvas.rounded(fs_r, 12.0 * u, if fs_foc { c.high } else { c.panel });
            canvas.outline(
                fs_r,
                12.0 * u,
                if fs_foc { 2.0 * u } else { 1.0 * u },
                if fs_foc { c.accent } else { c.high },
            );
            text.draw(
                canvas,
                (fs_r.x + 14.0 * u, fs_r.y + 33.0 * u),
                ui::MONITOR,
                18.0 * u,
                Face::Icons,
                c.accent,
            );
            text.draw(
                canvas,
                (fs_r.x + 42.0 * u, fs_r.y + 26.0 * u),
                crate::i18n::t("settings.appearance.fullscreen"),
                14.0 * u,
                Face::Bold,
                c.text,
            );
            text.draw(
                canvas,
                (fs_r.x + 42.0 * u, fs_r.y + 44.0 * u),
                crate::i18n::t("settings.appearance.fullscreen_desc"),
                11.5 * u,
                Face::Regular,
                c.dim,
            );
            let sw_w = 46.0 * u;
            let sw_h = 26.0 * u;
            let sw_r = Rect::new(
                fs_r.x + fs_r.w - sw_w - 14.0 * u,
                fs_r.y + (fs_r.h - sw_h) * 0.5,
                sw_w,
                sw_h,
            );
            let on = settings.fullscreen;
            if !f01_toggle_if(canvas, theme, sw_r, on, u) {
                canvas.rounded(sw_r, sw_h * 0.5, if on { c.accent } else { c.raised });
                canvas.outline(sw_r, sw_h * 0.5, 1.0 * u, if on { c.accent } else { c.high });
                let knob_r = (sw_h - 6.0 * u) * 0.5;
                let knob_x =
                    if on { sw_r.x + sw_r.w - knob_r - 3.0 * u } else { sw_r.x + knob_r + 3.0 * u };
                canvas.circle(
                    (knob_x, sw_r.y + sw_r.h * 0.5),
                    knob_r,
                    if on { c.on_accent } else { c.text },
                );
            }
            if fs_r.y + fs_r.h > clip_top && fs_r.y < clip_bot {
                self.hits.push((fs_r, Hit::ToggleFullscreen));
            }
            y += 54.0 * u + 14.0 * u;
        }

        // 5. Restore All Defaults button on mobile (desktop has it pinned in the sidebar)
        if mobile {
            let rest = Rect::new(area.x, y, area.w, restore_h);
            canvas.rounded(rest, 12.0 * u, c.danger.alpha(28));
            canvas.outline(rest, 12.0 * u, 1.2 * u, c.danger.alpha(140));
            text.draw_centred(
                canvas,
                (rest.x + rest.w * 0.5, rest.y + rest.h * 0.5 + 5.0 * u),
                crate::i18n::t("settings.appearance.restore_defaults"),
                14.0 * u,
                Face::Bold,
                c.danger,
            );
            if rest.y + rest.h > clip_top && rest.y < clip_bot {
                self.hits.push((rest, Hit::RestoreGeneralDefaults));
            }
        }
        canvas.unclip();
    }

    /// Interactive Custom Theme color-wheel editor shared across desktop and mobile.
    #[allow(clippy::too_many_arguments)]
    fn draw_custom_theme_editor(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let c = &theme.colours;
        let pad = 12.0 * u;
        let gap = 10.0 * u;
        let wide = area.w >= 620.0 * u;

        let slot = setup.custom_theme_slot;
        let (h, s, v) = setup.custom_hsv;
        let active_col = settings.theme.custom.get(slot);
        let active_hex = format_hex(active_col);

        let header_h = 44.0 * u;
        let wheel_diam_f = if wide {
            ((area.w * 0.42 - pad * 2.0).min(area.h - header_h - 140.0 * u))
                .clamp(150.0 * u, 250.0 * u)
        } else {
            (area.w * 0.58).clamp(150.0 * u, 220.0 * u)
        };
        let slider_h = 26.0 * u;
        let slot_h = if wide { 56.0 * u } else { 58.0 * u };
        let preview_h = 104.0 * u;

        let left_h =
            pad + wheel_diam_f + 16.0 * u + 20.0 * u + slider_h + 16.0 * u + 44.0 * u + pad;
        let right_h = pad + 22.0 * u + slot_h * 3.0 + gap * 2.0 + 16.0 * u + preview_h + pad;
        let whole = if wide {
            header_h + gap + left_h.max(right_h) + 12.0 * u
        } else {
            header_h + gap + left_h + gap + right_h + 16.0 * u
        };

        self.max_scroll = (whole - area.h).max(0.0);
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);
        canvas.clip(area);
        let clip_top = area.y;
        let clip_bot = area.y + area.h;
        let top_y = area.y - (self.scrolled + self.scroll_over.offset);

        // Header bar: active slot badge + Dark Base / Light Base / Done buttons
        let hdr = Rect::new(area.x, top_y, area.w, header_h);
        canvas.rounded(hdr, 12.0 * u, c.panel);
        canvas.outline(hdr, 12.0 * u, 1.0 * u, c.high);

        let btn_h = 30.0 * u;
        let by = hdr.y + (hdr.h - btn_h) * 0.5;
        let done_w = 66.0 * u;
        let seed_w = if wide { 90.0 * u } else { 78.0 * u };
        let done_r = Rect::new(hdr.x + hdr.w - done_w - 8.0 * u, by, done_w, btn_h);
        let light_r = Rect::new(done_r.x - seed_w - 6.0 * u, by, seed_w, btn_h);
        let dark_r = Rect::new(light_r.x - seed_w - 6.0 * u, by, seed_w, btn_h);

        let title_max = (dark_r.x - hdr.x - 18.0 * u).max(40.0 * u);
        if title_max >= 80.0 * u {
            let head_raw = format!("{}  {}", slot.label(), active_hex);
            let head_lbl = text.fit(&head_raw, 13.5 * u, Face::Bold, title_max - 22.0 * u);
            canvas.circle((hdr.x + 18.0 * u, hdr.y + hdr.h * 0.5), 8.0 * u, active_col);
            canvas.ring((hdr.x + 18.0 * u, hdr.y + hdr.h * 0.5), 8.0 * u, 1.2 * u, c.high);
            text.draw(
                canvas,
                (hdr.x + 32.0 * u, hdr.y + hdr.h * 0.5 + 5.0 * u),
                &head_lbl,
                13.5 * u,
                Face::Bold,
                c.text,
            );
        }

        let ct_foc = !setup.sidebar_focus;
        for (idx, (r, lbl, dark_seed)) in [
            (dark_r, crate::i18n::t("settings.appearance.dark_base"), true),
            (light_r, crate::i18n::t("settings.appearance.light_base"), false),
        ]
        .into_iter()
        .enumerate()
        {
            let focused = ct_foc && setup.custom_theme_row == 4 + idx;
            canvas.rounded(r, 8.0 * u, if focused { c.high } else { c.raised });
            canvas.outline(
                r,
                8.0 * u,
                if focused { 2.0 * u } else { 1.0 * u },
                if focused { c.accent } else { c.high },
            );
            let fit = text.fit(lbl, 11.5 * u, Face::Bold, r.w - 8.0 * u);
            text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.0 * u),
                &fit,
                11.5 * u,
                Face::Bold,
                c.text,
            );
            if r.y + r.h > clip_top && r.y < clip_bot {
                self.hits.push((r, Hit::CustomThemeSeed(dark_seed)));
            }
        }
        canvas.rounded(done_r, 8.0 * u, c.accent);
        if ct_foc && setup.custom_theme_row == 6 {
            canvas.outline(
                Rect::new(
                    done_r.x - 2.0 * u,
                    done_r.y - 2.0 * u,
                    done_r.w + 4.0 * u,
                    done_r.h + 4.0 * u,
                ),
                10.0 * u,
                2.0 * u,
                c.text,
            );
        }
        text.draw_centred(
            canvas,
            (done_r.x + done_r.w * 0.5, done_r.y + done_r.h * 0.5 + 4.5 * u),
            crate::i18n::t("common.done"),
            12.5 * u,
            Face::Bold,
            c.on_accent,
        );
        if done_r.y + done_r.h > clip_top && done_r.y < clip_bot {
            self.hits.push((done_r, Hit::CustomThemeClose));
        }

        // Compute Wheel + Slider panel rect and Slots + Preview panel rect.
        let body_y = hdr.y + hdr.h + gap;
        let (wheel_panel, slots_panel) = if wide {
            let lw = (area.w * 0.43).clamp(240.0 * u, 360.0 * u);
            let rw = area.w - lw - gap;
            let ph = left_h.max(right_h);
            (Rect::new(area.x, body_y, lw, ph), Rect::new(area.x + lw + gap, body_y, rw, ph))
        } else {
            (
                Rect::new(area.x, body_y, area.w, left_h),
                Rect::new(area.x, body_y + left_h + gap, area.w, right_h),
            )
        };

        // --- Panel A: Cached Interactive HSV Color Wheel + Brightness Slider ---
        let wheel_foc = ct_foc && matches!(setup.custom_theme_row, 1..=3);
        canvas.rounded(wheel_panel, 14.0 * u, c.panel);
        canvas.outline(
            wheel_panel,
            14.0 * u,
            if wheel_foc { 2.0 * u } else { 1.0 * u },
            if wheel_foc { c.accent } else { c.high },
        );

        let wheel_x = wheel_panel.x + (wheel_panel.w - wheel_diam_f) * 0.5;
        let wheel_y = wheel_panel.y + pad;
        let wheel_r = Rect::new(wheel_x, wheel_y, wheel_diam_f, wheel_diam_f);
        let wheel_cx = wheel_r.x + wheel_r.w * 0.5;
        let wheel_cy = wheel_r.y + wheel_r.h * 0.5;
        let wheel_rad = wheel_r.w * 0.5;

        let wheel_px = wheel_diam_f.round().clamp(80.0, 360.0) as u32;
        let wheel_img = self.ensure_wheel_image(wheel_px);
        canvas.image(wheel_r, wheel_img, 1.0);

        // Apply HSV brightness visually over the cached full-value wheel (capped so hues stay visible at v=0).
        let dim_alpha = ((1.0 - v).clamp(0.0, 1.0) * 215.0).round() as u8;
        if dim_alpha > 0 {
            canvas.circle(
                (wheel_cx, wheel_cy),
                (wheel_rad - 0.5).max(1.0),
                Rgba(0, 0, 0, dim_alpha),
            );
        }
        canvas.ring((wheel_cx, wheel_cy), wheel_rad, 1.5 * u, c.high);

        // Reticle at picked (h, s)
        let rad_ang = h.to_radians();
        let rx = wheel_cx + rad_ang.cos() * (s.clamp(0.0, 1.0) * (wheel_rad - 2.0));
        let ry = wheel_cy + rad_ang.sin() * (s.clamp(0.0, 1.0) * (wheel_rad - 2.0));
        canvas.circle((rx, ry), 9.0 * u, active_col);
        canvas.ring((rx, ry), 9.5 * u, 2.2 * u, Rgba::hex(0xffffff));
        canvas.ring((rx, ry), 11.2 * u, 1.4 * u, Rgba::hex(0x000000));

        if wheel_r.y + wheel_r.h > clip_top && wheel_r.y < clip_bot {
            self.wheel_rect = wheel_r;
        }

        // Brightness (Value) gradient slider
        let mut wy = wheel_r.y + wheel_r.h + 14.0 * u;
        let bx = wheel_panel.x + pad;
        let bw = (wheel_panel.w - pad * 2.0).max(80.0 * u);
        text.draw(
            canvas,
            (bx, wy + 13.0 * u),
            crate::i18n::t("settings.appearance.brightness"),
            11.5 * u,
            section_face(theme),
            section_col(theme, c.dim),
        );
        let pct = format!("{}%", (v * 100.0).round() as u32);
        let pw = text.width(&pct, 11.5 * u, Face::Bold);
        text.draw(canvas, (bx + bw - pw, wy + 13.0 * u), &pct, 11.5 * u, Face::Bold, c.text);
        wy += 20.0 * u;

        let bar = Rect::new(bx, wy, bw, slider_h);
        let full_col = hsv_to_rgb(h, s, 1.0);
        let half_h = bar.h * 0.5;
        canvas.circle((bar.x + half_h, bar.y + half_h), half_h, Rgba::hex(0x000000));
        canvas.circle((bar.x + bar.w - half_h, bar.y + half_h), half_h, full_col);
        if bar.w > bar.h {
            let mid = Rect::new(bar.x + half_h, bar.y, bar.w - bar.h, bar.h);
            canvas.fill(mid, Rgba::hex(0x000000));
            canvas.fade_h(mid, full_col, false);
        }
        canvas.outline(bar, half_h, 1.4 * u, c.high);
        let thumb_x = bar.x + v.clamp(0.0, 1.0) * bar.w;
        let thumb_y = bar.y + half_h;
        canvas.circle((thumb_x, thumb_y), half_h + 2.0 * u, active_col);
        canvas.ring((thumb_x, thumb_y), half_h + 2.5 * u, 2.2 * u, Rgba::hex(0xffffff));
        canvas.ring((thumb_x, thumb_y), half_h + 4.0 * u, 1.3 * u, Rgba::hex(0x000000));

        if bar.y + bar.h > clip_top && bar.y < clip_bot {
            self.val_slider_rect = bar;
        }

        // Active color summary strip
        wy += slider_h + 16.0 * u;
        let info_r = Rect::new(bx, wy, bw, 42.0 * u);
        canvas.rounded(info_r, 10.0 * u, c.background);
        canvas.outline(info_r, 10.0 * u, 1.0 * u, c.high);
        let sw_box = Rect::new(info_r.x + 8.0 * u, info_r.y + 7.0 * u, 42.0 * u, 28.0 * u);
        canvas.rounded(sw_box, 7.0 * u, active_col);
        canvas.outline(sw_box, 7.0 * u, 1.0 * u, c.high);
        let slot_fit =
            text.fit(slot.label(), 13.0 * u, Face::Bold, (info_r.w - 130.0 * u).max(50.0 * u));
        text.draw(
            canvas,
            (sw_box.x + sw_box.w + 10.0 * u, info_r.y + 26.0 * u),
            &slot_fit,
            13.0 * u,
            Face::Bold,
            c.text,
        );
        let hw = text.width(&active_hex, 13.0 * u, Face::Bold);
        text.draw(
            canvas,
            (info_r.x + info_r.w - hw - 12.0 * u, info_r.y + 26.0 * u),
            &active_hex,
            13.0 * u,
            Face::Bold,
            c.dim,
        );

        // --- Panel B: 9 Settable Elements (3x3 Grid) + Live Mini Theme Preview ---
        canvas.rounded(slots_panel, 14.0 * u, c.panel);
        canvas.outline(slots_panel, 14.0 * u, 1.0 * u, c.high);

        let mut sy = slots_panel.y + pad;
        let sx0 = slots_panel.x + pad;
        let sw_inner = (slots_panel.w - pad * 2.0).max(120.0 * u);
        text.draw(
            canvas,
            (sx0, sy + 14.0 * u),
            crate::i18n::t("settings.appearance.ui_elements"),
            12.0 * u,
            section_face(theme),
            section_col(theme, c.dim),
        );
        sy += 22.0 * u;

        let cell_w = (sw_inner - gap * 2.0) / 3.0;
        for (i, &s_kind) in CustomSlot::ALL.iter().enumerate() {
            let col_i = i % 3;
            let row_i = i / 3;
            let r = Rect::new(
                sx0 + col_i as f32 * (cell_w + gap),
                sy + row_i as f32 * (slot_h + gap),
                cell_w,
                slot_h,
            );
            let active = s_kind == slot;
            let scol = settings.theme.custom.get(s_kind);
            canvas.rounded(r, 10.0 * u, if active { c.raised } else { c.background });
            canvas.outline(
                r,
                10.0 * u,
                if active { 2.0 * u } else { 1.0 * u },
                if active { c.accent } else { c.high },
            );
            let dot_r = 9.0 * u;
            canvas.circle((r.x + 15.0 * u, r.y + r.h * 0.5), dot_r, scol);
            canvas.ring((r.x + 15.0 * u, r.y + r.h * 0.5), dot_r, 1.0 * u, c.high);
            let tx = r.x + 30.0 * u;
            let tmax = (r.x + r.w - tx - 6.0 * u).max(24.0 * u);
            let lbl = text.fit(s_kind.label(), 12.0 * u, Face::Bold, tmax);
            text.draw(
                canvas,
                (tx, r.y + r.h * 0.44),
                &lbl,
                12.0 * u,
                Face::Bold,
                if active { c.text } else { c.dim },
            );
            let hex = format_hex(scol);
            let hfit = text.fit(&hex, 10.5 * u, Face::Regular, tmax);
            text.draw(canvas, (tx, r.y + r.h * 0.78), &hfit, 10.5 * u, Face::Regular, c.dim);
            if r.y + r.h > clip_top && r.y < clip_bot {
                self.hits.push((r, Hit::CustomThemeSlot(s_kind)));
            }
        }

        // Live Mini Theme Preview Card
        sy += slot_h * 3.0 + gap * 2.0 + 16.0 * u;
        let pv_theme = settings.theme.custom.to_theme();
        let pc = &pv_theme.colours;
        let pv = Rect::new(sx0, sy, sw_inner, preview_h);
        canvas.rounded(pv, 12.0 * u, pc.background);
        canvas.outline(pv, 12.0 * u, 1.2 * u, pc.high);

        let inner_pv = pv.inset(10.0 * u);
        canvas.rounded(inner_pv, 9.0 * u, pc.panel);
        canvas.outline(inner_pv, 9.0 * u, 1.0 * u, pc.high);
        text.draw(
            canvas,
            (inner_pv.x + 12.0 * u, inner_pv.y + 22.0 * u),
            crate::i18n::t("settings.appearance.live_preview"),
            14.0 * u,
            Face::Bold,
            pc.text,
        );
        let sub_pv = text.fit(
            crate::i18n::t("settings.appearance.live_preview_sub"),
            11.5 * u,
            Face::Regular,
            (inner_pv.w - 24.0 * u).max(60.0 * u),
        );
        text.draw(
            canvas,
            (inner_pv.x + 12.0 * u, inner_pv.y + 40.0 * u),
            &sub_pv,
            11.5 * u,
            Face::Regular,
            pc.dim,
        );
        let chip_y = inner_pv.y + inner_pv.h - 32.0 * u;
        let chip_h = 24.0 * u;
        let b1 = Rect::new(inner_pv.x + 12.0 * u, chip_y, 76.0 * u, chip_h);
        canvas.rounded(b1, 7.0 * u, pc.accent);
        text.draw_centred(
            canvas,
            (b1.x + b1.w * 0.5, b1.y + 16.0 * u),
            crate::i18n::t("settings.appearance.preview_primary"),
            11.5 * u,
            Face::Bold,
            pc.on_accent,
        );
        let b2 = Rect::new(b1.x + b1.w + 8.0 * u, chip_y, 76.0 * u, chip_h);
        canvas.rounded(b2, 7.0 * u, pc.raised);
        canvas.outline(b2, 7.0 * u, 1.0 * u, pc.high);
        text.draw_centred(
            canvas,
            (b2.x + b2.w * 0.5, b2.y + 16.0 * u),
            crate::i18n::t("settings.appearance.preview_button"),
            11.5 * u,
            Face::Bold,
            pc.text,
        );
        let b3 = Rect::new(b2.x + b2.w + 8.0 * u, chip_y, 76.0 * u, chip_h);
        if b3.x + b3.w <= inner_pv.x + inner_pv.w - 8.0 * u {
            canvas.rounded(b3, 7.0 * u, pc.danger.alpha(34));
            canvas.outline(b3, 7.0 * u, 1.0 * u, pc.danger);
            text.draw_centred(
                canvas,
                (b3.x + b3.w * 0.5, b3.y + 16.0 * u),
                crate::i18n::t("settings.appearance.slot_danger"),
                11.5 * u,
                Face::Bold,
                pc.danger,
            );
        }

        canvas.unclip();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_metadata(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let c = &theme.colours;
        let rows = setup.rows(settings);

        // When an IGDB credential box is focused on touch, dock a compact alphanumeric keyboard at the bottom,
        // where there is none of the system's (Android's comes over the bottom edge).
        let mut body = area;
        if setup.igdb_focus.is_some() && !setup.facts.android {
            let kh = (4.0 * 44.0 * u + 12.0 * u).min(area.h * 0.48);
            body.h = (area.h - kh - 6.0 * u).max(120.0 * u);
            let kb_area = Rect::new(area.x, body.y + body.h + 6.0 * u, area.w, kh);
            self.draw_mobile_igdb_keyboard(canvas, text, theme, u, kb_area);
        }

        // Split metadata rows so "Scan Missing Metadata" (library + owned systems) and the
        // provider/online toggles sit right at the top, above the optional IGDB/SteamGridDB cards.
        let split = rows
            .iter()
            .position(|r| matches!(r.kind, Kind::Heading) && r.label.contains("ALL OTHER"))
            .unwrap_or(rows.len());

        let row_h = 56.0 * u;
        let head_h = 26.0 * u;
        let row_gap = 6.0 * u;
        let pad = 14.0 * u;
        let has_status = setup.igdb_status.is_some();
        let igdb_h = if has_status { 320.0 * u } else { 286.0 * u };
        let sgdb_has_status = setup.sgdb_status.is_some();
        let sgdb_h = if sgdb_has_status { 258.0 * u } else { 232.0 * u };
        let quota_h = 90.0 * u;

        let section_height = |slice: &[Row]| -> f32 {
            slice
                .iter()
                .map(|r| if matches!(r.kind, Kind::Heading) { head_h } else { row_h } + row_gap)
                .sum()
        };
        let whole = section_height(&rows[..split])
            + igdb_h
            + 12.0 * u
            + sgdb_h
            + 12.0 * u
            + quota_h
            + 12.0 * u
            + section_height(&rows[split..])
            + 12.0 * u;
        self.max_scroll = (whole - body.h).max(0.0);
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);

        canvas.push_scroll_clip(body);
        let mut y = body.y - (self.scrolled + self.scroll_over.offset);

        let row_sel = if setup.sidebar_focus { usize::MAX } else { setup.shown_chosen() };
        let draw_row_slice = |this: &mut Self,
                              canvas: &mut Canvas<'_>,
                              text: &mut Text,
                              y: &mut f32,
                              start: usize,
                              end: usize| {
            for (idx, row) in rows[start..end].iter().enumerate() {
                let row_idx = start + idx;
                if matches!(row.kind, Kind::Heading) {
                    if *y + head_h >= body.y && *y <= body.y + body.h {
                        text.draw(
                            canvas,
                            (body.x + 4.0 * u, *y + 18.0 * u),
                            &row.label,
                            12.0 * u,
                            section_face(theme),
                            section_col(theme, c.dim),
                        );
                    }
                    *y += head_h + row_gap;
                    continue;
                }
                let r = Rect::new(body.x, *y, body.w, row_h);
                let y0 = r.y.max(body.y);
                let y1 = (r.y + r.h).min(body.y + body.h);
                if y1 > y0 {
                    let focused = row_idx == row_sel;
                    canvas.rounded(r, 12.0 * u, if focused { c.raised } else { c.panel });
                    if focused {
                        canvas.outline(r, 12.0 * u, 2.0 * u, c.accent);
                    }
                    let mut tx = r.x + 14.0 * u;
                    if let Some(icon) = row.icon {
                        text.draw(
                            canvas,
                            (tx, r.y + r.h * 0.5 + 6.0 * u),
                            icon,
                            17.0 * u,
                            Face::Icons,
                            c.accent,
                        );
                        tx += 26.0 * u;
                    }
                    let right_w = match row.kind {
                        Kind::Switch(_) => 54.0 * u,
                        _ => 112.0 * u,
                    };
                    let max_tw = (r.x + r.w - right_w - tx - 10.0 * u).max(60.0 * u);
                    let lbl = text.fit(&row.label, 14.5 * u, Face::Bold, max_tw);
                    if !row.detail.is_empty() {
                        text.draw(canvas, (tx, r.y + 24.0 * u), &lbl, 14.5 * u, Face::Bold, c.text);
                        let dfit = text.fit(&row.detail, 11.5 * u, Face::Regular, max_tw);
                        text.draw(
                            canvas,
                            (tx, r.y + 43.0 * u),
                            &dfit,
                            11.5 * u,
                            Face::Regular,
                            c.dim,
                        );
                    } else {
                        text.draw(
                            canvas,
                            (tx, r.y + r.h * 0.5 + 5.0 * u),
                            &lbl,
                            14.5 * u,
                            Face::Bold,
                            c.text,
                        );
                    }
                    match row.kind {
                        Kind::Switch(on) => {
                            let sw = 44.0 * u;
                            let sh = 24.0 * u;
                            let sr = Rect::new(
                                r.x + r.w - sw - 12.0 * u,
                                r.y + (r.h - sh) * 0.5,
                                sw,
                                sh,
                            );
                            if !f01_toggle_if(canvas, theme, sr, on, u) {
                                canvas.rounded(sr, sh * 0.5, if on { c.accent } else { c.raised });
                                let kx = if on { sr.x + sr.w - sh * 0.5 } else { sr.x + sh * 0.5 };
                                canvas.circle(
                                    (kx, sr.y + sh * 0.5),
                                    sh * 0.36,
                                    Rgba::hex(0xffffff),
                                );
                            }
                        }
                        _ => {
                            if !row.value.is_empty() {
                                let vf =
                                    text.fit(&row.value, 13.0 * u, Face::Bold, right_w - 14.0 * u);
                                let vw = text.width(&vf, 13.0 * u, Face::Bold);
                                let vx = r.x + r.w - vw - 14.0 * u;
                                text.draw(
                                    canvas,
                                    (vx, r.y + r.h * 0.5 + 4.5 * u),
                                    &vf,
                                    13.0 * u,
                                    Face::Bold,
                                    c.accent,
                                );
                            }
                        }
                    }
                    if y1 - y0 >= 36.0 * u {
                        this.hits
                            .push((Rect::new(r.x, y0, r.w, y1 - y0), Hit::Row(row_idx, Part::Row)));
                    }
                }
                *y += row_h + row_gap;
            }
        };

        // 1. Scan Missing Metadata (library + detected systems) & Metadata Source toggles.
        draw_row_slice(self, canvas, text, &mut y, 0, split);

        // 2. REG-Vault daily lookup meter card.
        let qcard = Rect::new(body.x, y, body.w, quota_h);
        if qcard.y + qcard.h >= body.y && qcard.y <= body.y + body.h {
            canvas.rounded(qcard, 14.0 * u, c.panel);
            canvas.outline(qcard, 14.0 * u, 1.0 * u, c.high);
            let used = setup.facts.regvault_today;
            let limit = setup.facts.regvault_limit.max(1);
            let hdr = format!("REG-Vault Daily Lookups: {used} / {limit}");
            let hfit = text.fit(&hdr, 14.0 * u, Face::Bold, qcard.w - pad * 2.0);
            text.draw(
                canvas,
                (qcard.x + pad, qcard.y + 28.0 * u),
                &hfit,
                14.0 * u,
                Face::Bold,
                c.text,
            );
            let track = Rect::new(qcard.x + pad, qcard.y + 42.0 * u, qcard.w - pad * 2.0, 10.0 * u);
            canvas.rounded(track, 5.0 * u, c.raised);
            let frac = (used as f32 / limit as f32).clamp(0.0, 1.0);
            if frac > 0.0 {
                canvas.rounded(
                    Rect::new(track.x, track.y, (track.w * frac).max(10.0 * u), track.h),
                    5.0 * u,
                    c.accent,
                );
            }
            let note = text.fit(
                "Free fallback provider (resets 00:00 UTC).",
                12.0 * u,
                Face::Regular,
                qcard.w - pad * 2.0,
            );
            text.draw(
                canvas,
                (qcard.x + pad, qcard.y + 72.0 * u),
                &note,
                12.0 * u,
                Face::Regular,
                c.dim,
            );
        }
        y += quota_h + 12.0 * u;

        // 3. IGDB Account (Twitch OAuth2 Credentials) form card.
        let icard = Rect::new(body.x, y, body.w, igdb_h);
        if icard.y + icard.h >= body.y && icard.y <= body.y + body.h {
            canvas.rounded(icard, 14.0 * u, c.panel);
            canvas.outline(icard, 14.0 * u, 1.0 * u, c.high);
            text.draw(
                canvas,
                (icard.x + pad, icard.y + 26.0 * u),
                ui::KEY,
                17.0 * u,
                Face::Icons,
                c.accent,
            );
            let hdr = text.fit(
                "IGDB Account (Twitch Credentials)",
                15.0 * u,
                Face::Bold,
                icard.w - pad * 2.0 - 26.0 * u,
            );
            text.draw(
                canvas,
                (icard.x + pad + 24.0 * u, icard.y + 26.0 * u),
                &hdr,
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let mut ty = icard.y + 46.0 * u;
            for line in text.wrap(
                "Create a Confidential app at dev.twitch.tv/console/apps (Redirect: http://localhost) and paste Client ID & Secret.",
                12.0 * u,
                Face::Regular,
                icard.w - pad * 2.0,
                2,
            ) {
                text.draw(canvas, (icard.x + pad, ty), &line, 12.0 * u, Face::Regular, c.dim);
                ty += 16.5 * u;
            }

            let field_h = 40.0 * u;
            let paste_w = 72.0 * u;
            let eye_w = 40.0 * u;

            // Client ID
            let lbl1_y = icard.y + 92.0 * u;
            let f_id = setup.igdb_focus == Some(IgdbField::ClientId);
            text.draw(
                canvas,
                (icard.x + pad, lbl1_y),
                "Client ID",
                12.5 * u,
                Face::Bold,
                if f_id { c.accent } else { c.dim },
            );
            let box1_y = lbl1_y + 7.0 * u;
            let id_w = (icard.w - pad * 2.0 - paste_w - 8.0 * u).max(100.0 * u);
            let id_box = Rect::new(icard.x + pad, box1_y, id_w, field_h);
            crate::draw::draw_text_input(
                canvas,
                text,
                id_box,
                u,
                &setup.igdb_client_id,
                "Tap to type or Paste...",
                f_id,
                13.5 * u,
                c,
            );
            let push_clipped = |hits: &mut Vec<(Rect, Hit)>, r: Rect, h: Hit| {
                let y0 = r.y.max(body.y);
                let y1 = (r.y + r.h).min(body.y + body.h);
                if y1 - y0 >= 36.0 * u {
                    hits.push((Rect::new(r.x, y0, r.w, y1 - y0), h));
                }
            };
            push_clipped(&mut self.hits, id_box, Hit::IgdbField(IgdbField::ClientId));

            let paste1 = Rect::new(id_box.x + id_box.w + 8.0 * u, box1_y, paste_w, field_h);
            canvas.rounded(paste1, 9.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (paste1.x + paste1.w * 0.5, paste1.y + paste1.h * 0.5 + 4.5 * u),
                "Paste",
                12.5 * u,
                Face::Bold,
                c.accent,
            );
            push_clipped(&mut self.hits, paste1, Hit::IgdbPaste(IgdbField::ClientId));

            // Client Secret
            let lbl2_y = box1_y + field_h + 22.0 * u;
            let f_sec = setup.igdb_focus == Some(IgdbField::ClientSecret);
            text.draw(
                canvas,
                (icard.x + pad, lbl2_y),
                "Client Secret",
                12.5 * u,
                Face::Bold,
                if f_sec { c.accent } else { c.dim },
            );
            let box2_y = lbl2_y + 7.0 * u;
            let sec_w = (icard.w - pad * 2.0 - paste_w - eye_w - 16.0 * u).max(80.0 * u);
            let sec_box = Rect::new(icard.x + pad, box2_y, sec_w, field_h);
            let sec_val = if setup.igdb_client_secret.is_empty() || setup.show_secret {
                setup.igdb_client_secret.clone()
            } else {
                creds::mask(&setup.igdb_client_secret)
            };
            crate::draw::draw_text_input(
                canvas,
                text,
                sec_box,
                u,
                &sec_val,
                "Tap to type or Paste...",
                f_sec,
                13.5 * u,
                c,
            );
            push_clipped(&mut self.hits, sec_box, Hit::IgdbField(IgdbField::ClientSecret));

            let paste2 = Rect::new(sec_box.x + sec_box.w + 8.0 * u, box2_y, paste_w, field_h);
            canvas.rounded(paste2, 9.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (paste2.x + paste2.w * 0.5, paste2.y + paste2.h * 0.5 + 4.5 * u),
                "Paste",
                12.5 * u,
                Face::Bold,
                c.accent,
            );
            push_clipped(&mut self.hits, paste2, Hit::IgdbPaste(IgdbField::ClientSecret));

            let eye_r = Rect::new(paste2.x + paste2.w + 8.0 * u, box2_y, eye_w, field_h);
            canvas.rounded(eye_r, 9.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (eye_r.x + eye_r.w * 0.5, eye_r.y + eye_r.h * 0.5 + 5.5 * u),
                if setup.show_secret { ui::EYE_SLASH } else { ui::EYE },
                16.0 * u,
                Face::Icons,
                c.text,
            );
            push_clipped(&mut self.hits, eye_r, Hit::IgdbReveal);

            // Full-width Test & Save Connection button
            let test_y = box2_y + field_h + 14.0 * u;
            let test_r = Rect::new(icard.x + pad, test_y, icard.w - pad * 2.0, 44.0 * u);
            canvas.rounded(test_r, 11.0 * u, c.accent);
            let tlabel = if setup.igdb_testing { "Testing..." } else { "Test & Save Connection" };
            text.draw_centred(
                canvas,
                (test_r.x + test_r.w * 0.5, test_r.y + test_r.h * 0.5 + 5.5 * u),
                tlabel,
                14.5 * u,
                Face::Bold,
                c.on_accent,
            );
            push_clipped(&mut self.hits, test_r, Hit::IgdbTest);

            if let Some((ok, msg)) = &setup.igdb_status {
                let sy = test_y + 44.0 * u + 20.0 * u;
                let st_col = if *ok { Rgba::hex(0x34c759) } else { c.danger };
                let icon = if *ok { ui::CHECK_CIRCLE } else { ui::WARNING };
                text.draw(canvas, (icard.x + pad, sy), icon, 15.0 * u, Face::Icons, st_col);
                let sfit = text.fit(msg, 12.5 * u, Face::Regular, icard.w - pad * 2.0 - 22.0 * u);
                text.draw(
                    canvas,
                    (icard.x + pad + 20.0 * u, sy),
                    &sfit,
                    12.5 * u,
                    Face::Regular,
                    st_col,
                );
            }
        }
        y += igdb_h + 12.0 * u;

        // 2b. SteamGridDB API v2 Artwork Enhancer card (mobile).
        let scard = Rect::new(body.x, y, body.w, sgdb_h);
        if scard.y + scard.h >= body.y && scard.y <= body.y + body.h {
            canvas.rounded(scard, 14.0 * u, c.panel);
            canvas.outline(scard, 14.0 * u, 1.0 * u, c.high);
            let push_clipped = |hits: &mut Vec<(Rect, Hit)>, r: Rect, h: Hit| {
                let y0 = r.y.max(body.y);
                let y1 = (r.y + r.h).min(body.y + body.h);
                if y1 - y0 >= 36.0 * u {
                    hits.push((Rect::new(r.x, y0, r.w, y1 - y0), h));
                }
            };
            text.draw(
                canvas,
                (scard.x + pad, scard.y + 26.0 * u),
                ui::IMAGE,
                17.0 * u,
                Face::Icons,
                c.accent,
            );
            let shdr = text.fit(
                "SteamGridDB API v2 (Heroes & Logos)",
                15.0 * u,
                Face::Bold,
                scard.w - pad * 2.0 - 26.0 * u,
            );
            text.draw(
                canvas,
                (scard.x + pad + 24.0 * u, scard.y + 26.0 * u),
                &shdr,
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let stip = text.fit(
                "Personal API key from steamgriddb.com/profile/preferences/api",
                11.5 * u,
                Face::Regular,
                scard.w - pad * 2.0,
            );
            text.draw(
                canvas,
                (scard.x + pad, scard.y + 46.0 * u),
                &stip,
                11.5 * u,
                Face::Regular,
                c.dim,
            );

            let field_h = 40.0 * u;
            let paste_w = 68.0 * u;
            let eye_w = 40.0 * u;
            let box_y = scard.y + 58.0 * u;
            let key_w = (scard.w - pad * 2.0 - paste_w - eye_w - 16.0 * u).max(80.0 * u);
            let key_box = Rect::new(scard.x + pad, box_y, key_w, field_h);
            let f_key = setup.igdb_focus == Some(IgdbField::SgdbApiKey);
            let key_val = if setup.sgdb_api_key.is_empty() || setup.sgdb_show_key {
                setup.sgdb_api_key.clone()
            } else {
                creds::mask(&setup.sgdb_api_key)
            };
            crate::draw::draw_text_input(
                canvas,
                text,
                key_box,
                u,
                &key_val,
                "Paste SteamGridDB API key...",
                f_key,
                13.0 * u,
                c,
            );
            push_clipped(&mut self.hits, key_box, Hit::IgdbField(IgdbField::SgdbApiKey));

            let spaste = Rect::new(key_box.x + key_box.w + 8.0 * u, box_y, paste_w, field_h);
            canvas.rounded(spaste, 9.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (spaste.x + spaste.w * 0.5, spaste.y + spaste.h * 0.5 + 4.5 * u),
                "Paste",
                12.5 * u,
                Face::Bold,
                c.accent,
            );
            push_clipped(&mut self.hits, spaste, Hit::IgdbPaste(IgdbField::SgdbApiKey));

            let seye = Rect::new(spaste.x + spaste.w + 8.0 * u, box_y, eye_w, field_h);
            canvas.rounded(seye, 9.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (seye.x + seye.w * 0.5, seye.y + seye.h * 0.5 + 5.5 * u),
                if setup.sgdb_show_key { ui::EYE_SLASH } else { ui::EYE },
                16.0 * u,
                Face::Icons,
                c.text,
            );
            push_clipped(&mut self.hits, seye, Hit::SgdbReveal);

            // 3 artwork class pills row
            let pill_y = box_y + field_h + 12.0 * u;
            let pill_h = 38.0 * u;
            let pill_gap = 8.0 * u;
            let pill_w = (scard.w - pad * 2.0 - pill_gap * 2.0) / 3.0;
            for (i, (idx, lbl, on)) in [
                (0u8, "Heroes", settings.sgdb_heroes),
                (1u8, "Logos", settings.sgdb_logos),
                (2u8, "2:3 Grids", settings.sgdb_grids),
            ]
            .into_iter()
            .enumerate()
            {
                let pr = Rect::new(
                    scard.x + pad + i as f32 * (pill_w + pill_gap),
                    pill_y,
                    pill_w,
                    pill_h,
                );
                canvas.rounded(pr, 10.0 * u, if on { c.accent.alpha(42) } else { c.raised });
                canvas.outline(pr, 10.0 * u, 1.0 * u, if on { c.accent } else { c.high });
                let fit = text.fit(lbl, 12.5 * u, Face::Bold, (pr.w - 10.0 * u).max(20.0));
                text.draw_centred(
                    canvas,
                    (pr.x + pr.w * 0.5, pr.y + pr.h * 0.5 + 4.5 * u),
                    &fit,
                    12.5 * u,
                    Face::Bold,
                    if on { c.text } else { c.dim },
                );
                push_clipped(&mut self.hits, pr, Hit::SgdbToggle(idx));
            }

            // Full-width Verify & Save Key button
            let test_y = pill_y + pill_h + 12.0 * u;
            let test_r = Rect::new(scard.x + pad, test_y, scard.w - pad * 2.0, 42.0 * u);
            canvas.rounded(test_r, 11.0 * u, c.accent);
            let slabel = if setup.sgdb_testing { "Verifying..." } else { "Verify & Save Key" };
            text.draw_centred(
                canvas,
                (test_r.x + test_r.w * 0.5, test_r.y + test_r.h * 0.5 + 5.0 * u),
                slabel,
                14.0 * u,
                Face::Bold,
                c.on_accent,
            );
            push_clipped(&mut self.hits, test_r, Hit::SgdbTest);

            if let Some((ok, msg)) = &setup.sgdb_status {
                let sy = test_y + 42.0 * u + 18.0 * u;
                let st_col = if *ok { Rgba::hex(0x34c759) } else { c.danger };
                let sfit = text.fit(msg, 12.0 * u, Face::Regular, scard.w - pad * 2.0);
                text.draw(canvas, (scard.x + pad, sy), &sfit, 12.0 * u, Face::Regular, st_col);
            }
        }
        y += sgdb_h + 12.0 * u;

        // 4. Remaining per-system scrape rows.
        draw_row_slice(self, canvas, text, &mut y, split, rows.len());
        canvas.pop_clip();
    }

    fn draw_mobile_igdb_keyboard(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
    ) {
        let c = &theme.colours;
        canvas.rounded(area, 12.0 * u, c.panel);
        let rows: [&[(&str, char, f32)]; 4] = [
            &[
                ("1", '1', 1.0),
                ("2", '2', 1.0),
                ("3", '3', 1.0),
                ("4", '4', 1.0),
                ("5", '5', 1.0),
                ("6", '6', 1.0),
                ("7", '7', 1.0),
                ("8", '8', 1.0),
                ("9", '9', 1.0),
                ("0", '0', 1.0),
            ],
            &[
                ("q", 'q', 1.0),
                ("w", 'w', 1.0),
                ("e", 'e', 1.0),
                ("r", 'r', 1.0),
                ("t", 't', 1.0),
                ("y", 'y', 1.0),
                ("u", 'u', 1.0),
                ("i", 'i', 1.0),
                ("o", 'o', 1.0),
                ("p", 'p', 1.0),
            ],
            &[
                ("a", 'a', 1.0),
                ("s", 's', 1.0),
                ("d", 'd', 1.0),
                ("f", 'f', 1.0),
                ("g", 'g', 1.0),
                ("h", 'h', 1.0),
                ("j", 'j', 1.0),
                ("k", 'k', 1.0),
                ("l", 'l', 1.0),
                ("Del", '\x08', 1.6),
            ],
            &[
                ("Clr", '\x15', 1.5),
                ("z", 'z', 1.0),
                ("x", 'x', 1.0),
                ("c", 'c', 1.0),
                ("v", 'v', 1.0),
                ("b", 'b', 1.0),
                ("n", 'n', 1.0),
                ("m", 'm', 1.0),
                ("Done", '\r', 2.1),
            ],
        ];
        let pad = 5.0 * u;
        let gap = 4.0 * u;
        let row_h = ((area.h - pad * 2.0) / rows.len() as f32).max(28.0 * u);
        for (ri, row) in rows.iter().enumerate() {
            let units: f32 = row.iter().map(|(_, _, w)| *w).sum();
            let unit_w = (area.w - pad * 2.0 - gap * (row.len() as f32 - 1.0)) / units;
            let y = area.y + pad + ri as f32 * row_h;
            let mut x = area.x + pad;
            for &(lbl, ch, span) in *row {
                let w = unit_w * span;
                let r = Rect::new(x, y + 2.0 * u, w, row_h - 4.0 * u);
                let is_done = ch == '\r';
                let bg = if is_done { c.accent } else { c.raised };
                let fg = if is_done { c.on_accent } else { c.text };
                canvas.rounded(r, 7.0 * u, bg);
                let fsize = if lbl.len() > 1 { 12.0 * u } else { 15.0 * u };
                text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + r.h * 0.5 + fsize * 0.35),
                    lbl,
                    fsize,
                    Face::Bold,
                    fg,
                );
                self.hits.push((r, Hit::IgdbKey(ch)));
                x += w + gap;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_cores(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let c = &theme.colours;
        let ok_col = crate::style::ok_ink(c.background);
        let row_h = 62.0 * u;
        let gap = 8.0 * u;
        let can_switch = setup.chooses_cores();
        let banner_h = if can_switch { 98.0 * u } else { 52.0 * u };
        let whole = banner_h + 12.0 * u + SYSTEMS.len() as f32 * (row_h + gap);
        self.max_scroll = (whole - area.h).max(0.0);
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);
        canvas.push_scroll_clip(area);

        let mut y = area.y - (self.scrolled + self.scroll_over.offset);
        let banner = Rect::new(area.x, y, area.w, banner_h);
        if banner.y + banner.h > area.y && banner.y < area.y + area.h {
            canvas.rounded(banner, 12.0 * u, c.panel);
            canvas.outline(banner, 12.0 * u, 1.0 * u, c.high);
            let loaded_count = crate::cores::loaded_count();
            let status = if setup.facts.android {
                if loaded_count > 0 {
                    format!("{loaded_count} bundled cores loaded in APK")
                } else {
                    "No bundled cores in this dev APK".to_owned()
                }
            } else if cfg!(target_family = "wasm") {
                crate::i18n::tf(
                    "settings.cores.server_cores_status",
                    &[("count", &loaded_count.to_string())],
                )
            } else {
                crate::i18n::tf(
                    "settings.cores.all_up_to_date",
                    &[("count", &loaded_count.to_string())],
                )
            };
            let sfit = text.fit(&status, 14.0 * u, Face::Bold, banner.w - 28.0 * u);
            let status_y =
                if can_switch { banner.y + 28.0 * u } else { banner.y + banner.h * 0.5 + 5.0 * u };
            text.draw(
                canvas,
                (banner.x + 14.0 * u, status_y),
                &sfit,
                14.0 * u,
                Face::Bold,
                if loaded_count > 0 { ok_col } else { c.dim },
            );
            if can_switch {
                let btn_gap = 8.0 * u;
                let btn_h = 40.0 * u;
                let btn_y = banner.y + banner.h - btn_h - 10.0 * u;
                let btn_w = ((banner.w - 28.0 * u - btn_gap) * 0.5).max(80.0 * u);
                let ref_r = Rect::new(banner.x + 14.0 * u, btn_y, btn_w, btn_h);
                let chk_r = Rect::new(ref_r.x + btn_w + btn_gap, btn_y, btn_w, btn_h);

                canvas.rounded(ref_r, 9.0 * u, c.raised);
                canvas.outline(
                    ref_r,
                    9.0 * u,
                    if !setup.sidebar_focus
                        && setup.cores_selected == 0
                        && setup.cores_banner_col == 0
                    {
                        2.0 * u
                    } else {
                        1.0 * u
                    },
                    if !setup.sidebar_focus
                        && setup.cores_selected == 0
                        && setup.cores_banner_col == 0
                    {
                        c.accent
                    } else {
                        c.high
                    },
                );
                let ref_fit = text.fit(
                    crate::i18n::t("settings.cores.refresh"),
                    12.5 * u,
                    Face::Bold,
                    (ref_r.w - 16.0 * u).max(40.0 * u),
                );
                text.draw_centred(
                    canvas,
                    (ref_r.x + ref_r.w * 0.5, ref_r.y + ref_r.h * 0.5 + 4.5 * u),
                    &ref_fit,
                    12.5 * u,
                    Face::Bold,
                    c.text,
                );
                let ry0 = ref_r.y.max(area.y);
                let ry1 = (ref_r.y + ref_r.h).min(area.y + area.h);
                if ry1 - ry0 >= 36.0 * u {
                    self.hits
                        .push((Rect::new(ref_r.x, ry0, ref_r.w, ry1 - ry0), Hit::RefreshCores));
                }

                canvas.rounded(chk_r, 9.0 * u, c.accent);
                if !setup.sidebar_focus && setup.cores_selected == 0 && setup.cores_banner_col == 1
                {
                    canvas.outline(
                        Rect::new(
                            chk_r.x - 2.0 * u,
                            chk_r.y - 2.0 * u,
                            chk_r.w + 4.0 * u,
                            chk_r.h + 4.0 * u,
                        ),
                        11.0 * u,
                        2.0 * u,
                        c.text,
                    );
                }
                let chk_fit = text.fit(
                    crate::i18n::t("settings.cores.check_updates"),
                    12.5 * u,
                    Face::Bold,
                    (chk_r.w - 16.0 * u).max(40.0 * u),
                );
                text.draw_centred(
                    canvas,
                    (chk_r.x + chk_r.w * 0.5, chk_r.y + chk_r.h * 0.5 + 4.5 * u),
                    &chk_fit,
                    12.5 * u,
                    Face::Bold,
                    c.on_accent,
                );
                let cy0 = chk_r.y.max(area.y);
                let cy1 = (chk_r.y + chk_r.h).min(area.y + area.h);
                if cy1 - cy0 >= 36.0 * u {
                    self.hits
                        .push((Rect::new(chk_r.x, cy0, chk_r.w, cy1 - cy0), Hit::CheckCoreUpdates));
                }
            }
        }
        y += banner_h + 12.0 * u;

        let warn_col = crate::style::warn_ink(c.panel);
        for i in setup.ordered_core_indices() {
            let sys = &SYSTEMS[i];
            let r = Rect::new(area.x, y, area.w, row_h);
            let vis_top = r.y.max(area.y);
            let vis_bot = (r.y + r.h).min(area.y + area.h);
            if vis_bot > vis_top {
                canvas.rounded(r, 12.0 * u, c.panel);
                let emu_id = sys.emulator_id().unwrap_or("");
                let loaded = (!emu_id.is_empty()).then(|| crate::cores::loaded(emu_id)).flatten();
                let core_state = setup.facts.core_snapshot.cores.get(emu_id);
                let is_installed = loaded.is_some();
                let dot_col = if is_installed {
                    ok_col
                } else if core_state.is_some_and(|s| s.error.is_some()) {
                    warn_col
                } else {
                    c.high
                };
                canvas.circle((r.x + 18.0 * u, r.y + r.h * 0.5), 5.0 * u, dot_col);
                let title = text.fit(sys.name, 14.5 * u, Face::Bold, r.w - 130.0 * u);
                text.draw(
                    canvas,
                    (r.x + 34.0 * u, r.y + 26.0 * u),
                    &title,
                    14.5 * u,
                    Face::Bold,
                    c.text,
                );
                let (sub, sub_col) = if core_state.is_some_and(|s| s.updating) {
                    let status = if is_installed {
                        crate::i18n::t("settings.cores.switching")
                    } else {
                        crate::i18n::t("settings.cores.downloading")
                    };
                    (format!("{emu_id}  {status}"), c.accent)
                } else if let Some(found) = loaded {
                    let is_own = core_state.is_some_and(|s| s.active_own)
                        || crate::cores::is_using_own(&found.name);
                    let tag = core_state
                        .and_then(|s| (!is_own).then_some(s.installed.as_ref()).flatten())
                        .map(|m| m.tag.as_str())
                        .filter(|t| !t.is_empty())
                        .unwrap_or(found.version.as_str());
                    let label = if is_own {
                        if tag.is_empty() {
                            format!("{} ({})", found.name, crate::cores::choice_label(None))
                        } else {
                            format!("{}  {tag} ({})", found.name, crate::cores::choice_label(None))
                        }
                    } else if tag.is_empty() {
                        found.name.clone()
                    } else {
                        format!("{}  {tag}", found.name)
                    };
                    (label, c.dim)
                } else if let Some(err) = core_state.and_then(|s| s.error.as_deref()) {
                    (err.to_owned(), warn_col)
                } else {
                    let owned = setup.facts.owned_systems.contains(&i);
                    let txt = if owned {
                        crate::i18n::tf("settings.cores.waiting_download", &[("id", emu_id)])
                    } else {
                        crate::i18n::tf("settings.cores.downloads_when_found", &[("id", emu_id)])
                    };
                    (txt, c.dim)
                };
                let sfit = text.fit(&sub, 12.0 * u, Face::Regular, r.w - 130.0 * u);
                text.draw(
                    canvas,
                    (r.x + 34.0 * u, r.y + 46.0 * u),
                    &sfit,
                    12.0 * u,
                    Face::Regular,
                    sub_col,
                );
                if can_switch && let Some((all, at)) = crate::cores::choices(settings, emu_id) {
                    let bw = 84.0 * u;
                    let bh = 38.0 * u;
                    let br = Rect::new(r.x + r.w - bw - 10.0 * u, r.y + (r.h - bh) * 0.5, bw, bh);
                    canvas.rounded(br, 9.0 * u, c.raised);
                    text.draw_centred(
                        canvas,
                        (br.x + br.w * 0.5, br.y + br.h * 0.5 + 4.5 * u),
                        crate::cores::choice_label(all[at]),
                        12.0 * u,
                        Face::Bold,
                        c.text,
                    );
                    let by0 = br.y.max(area.y);
                    let by1 = (br.y + br.h).min(area.y + area.h);
                    if by1 - by0 >= 36.0 * u {
                        self.hits.push((
                            Rect::new(br.x, by0, br.w, by1 - by0),
                            Hit::SwitchCoreChannel(i),
                        ));
                    }
                }
            }
            y += row_h + gap;
        }
        canvas.pop_clip();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_mobile_about(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
    ) {
        let c = &theme.colours;
        let versions = crate::versions();
        let row_h = 46.0 * u;
        let gap = 8.0 * u;
        let whole = 92.0 * u + versions.len() as f32 * (row_h + gap);
        self.max_scroll = (whole - area.h).max(0.0);
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);
        canvas.clip(area);
        let mut y = area.y - (self.scrolled + self.scroll_over.offset);

        let card = Rect::new(area.x, y, area.w, 80.0 * u);
        canvas.rounded(card, 14.0 * u, c.panel);
        canvas.outline(card, 14.0 * u, 1.0 * u, c.high);
        text.draw(
            canvas,
            (card.x + 14.0 * u, card.y + 30.0 * u),
            "emuforge",
            19.0 * u,
            Face::Bold,
            c.text,
        );
        let sub = crate::i18n::tf(
            "settings.about.pending_reports_count",
            &[("count", &setup.facts.pending_reports.len().to_string())],
        );
        let sfit = text.fit(&sub, 13.0 * u, Face::Regular, card.w - 28.0 * u);
        text.draw(
            canvas,
            (card.x + 14.0 * u, card.y + 56.0 * u),
            &sfit,
            13.0 * u,
            Face::Regular,
            c.dim,
        );
        y += 92.0 * u;

        for line in &versions {
            let r = Rect::new(area.x, y, area.w, row_h);
            if r.y + r.h >= area.y && r.y <= area.y + area.h {
                canvas.rounded(r, 10.0 * u, c.panel);
                let fit = text.fit(line, 13.5 * u, Face::Regular, r.w - 24.0 * u);
                text.draw(
                    canvas,
                    (r.x + 12.0 * u, r.y + r.h * 0.5 + 4.5 * u),
                    &fit,
                    13.5 * u,
                    Face::Regular,
                    c.text,
                );
            }
            y += row_h + gap;
        }
        canvas.unclip();
    }

    fn draw_mobile_confirm(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        fm: crate::mobile::FrameMetrics,
        confirm: &crate::setup::Confirm,
    ) {
        let c = &theme.colours;
        let u = fm.u;
        let full = Rect::new(0.0, 0.0, fm.size.0, fm.size.1);
        canvas.fill(full, c.shade);
        self.hits.push((full, Hit::Outside));

        let safe = fm.safe;
        let pad = 18.0 * u;
        let w = (safe.w - 28.0 * u).min(420.0 * u);
        let question = text.wrap(&confirm.question, 17.5 * u, Face::Bold, w - pad * 2.0, 2);
        let detail = text.wrap(&confirm.detail, 13.5 * u, Face::Regular, w - pad * 2.0, 4);
        let said = 22.0 * question.len() as f32 + 18.0 * detail.len() as f32;
        let h = (36.0 + said + 64.0) * u;
        let panel = Rect::new(safe.x + (safe.w - w) * 0.5, safe.y + (safe.h - h) * 0.5, w, h);
        canvas.rounded(panel, 18.0 * u, c.panel);
        canvas.outline(panel, 18.0 * u, 1.5 * u, c.high);
        self.hits.push((panel, Hit::Panel));

        let mut y = panel.y + 36.0 * u;
        for line in question {
            text.draw(canvas, (panel.x + pad, y), &line, 17.5 * u, Face::Bold, c.text);
            y += 22.0 * u;
        }
        for line in detail {
            text.draw(canvas, (panel.x + pad, y + 6.0 * u), &line, 13.5 * u, Face::Regular, c.dim);
            y += 18.0 * u;
        }

        let btn_h = 46.0 * u;
        let bw = (w - pad * 2.0 - 10.0 * u) * 0.5;
        let by = panel.y + h - pad - btn_h;
        for (i, (label, yes, bg)) in
            [(confirm.no_label, false, c.raised), (confirm.yes_label, true, c.danger)]
                .into_iter()
                .enumerate()
        {
            let r = Rect::new(panel.x + pad + i as f32 * (bw + 10.0 * u), by, bw, btn_h);
            canvas.rounded(r, 12.0 * u, bg);
            let fg = if yes { Rgba::hex(0xffffff) } else { c.text };
            text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 5.5 * u),
                label,
                14.5 * u,
                Face::Bold,
                fg,
            );
            self.hits.push((r, Hit::Answer(yes)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_sidebar(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        active: Category,
        sidebar_focus: bool,
        restore_focus: bool,
        mobile_bundled: bool,
        server_mode: bool,
    ) {
        let c = &theme.colours;
        let is_deck = theme.style == UiStyle::Deck;
        let is_folio = theme.style == UiStyle::Folio;
        let is_kart = theme.style == UiStyle::Kart;
        let light = crate::style::is_light(c.background);
        let side_bg = if is_deck {
            if light { Rgba(255, 255, 255, 215) } else { Rgba(15, 22, 40, 208) }
        } else if is_folio {
            if light { c.background.darken(0.03) } else { c.panel.darken(0.16) }
        } else {
            c.panel
        };
        let side_r = if is_deck {
            18.0 * u
        } else if is_kart {
            9.0 * u
        } else if is_folio {
            11.0 * u
        } else {
            14.0 * u
        };
        canvas.rounded(area, side_r, side_bg);
        if sidebar_focus {
            canvas.outline(area, side_r, 1.5 * u, c.accent.alpha(140));
        } else if is_deck || is_folio || is_kart {
            canvas.outline(
                area,
                side_r,
                1.0,
                if light || is_kart { c.high } else { Rgba(255, 255, 255, 24) },
            );
        }
        let pad = 10.0 * u;
        let row_h = if is_deck { 48.0 * u } else { 44.0 * u };
        let cats = Category::visible_for(mobile_bundled, server_mode);
        for (i, &cat) in cats.iter().enumerate() {
            let r = Rect::new(
                area.x + pad,
                area.y + pad + i as f32 * (row_h + 5.0 * u),
                area.w - pad * 2.0,
                row_h,
            );
            let is_active = cat == active && !restore_focus;
            if is_deck {
                if is_active {
                    let fill = c.accent.alpha(if light { 34 } else { 40 });
                    canvas.rounded(r, 14.0 * u, fill);
                    crate::style::draw_focus_ring(canvas, r, 14.0 * u, c.accent, theme, u);
                }
                let ibox_s = 32.0 * u;
                let ibox = Rect::new(r.x + 8.0 * u, r.y + (r.h - ibox_s) * 0.5, ibox_s, ibox_s);
                canvas.rounded(
                    ibox,
                    10.0 * u,
                    if is_active {
                        c.accent
                    } else if light {
                        c.raised
                    } else {
                        Rgba(255, 255, 255, 18)
                    },
                );
                text.draw_centred(
                    canvas,
                    (ibox.x + ibox.w * 0.5, ibox.y + ibox.h * 0.5 + 5.5 * u),
                    cat.icon(),
                    16.0 * u,
                    Face::Icons,
                    if is_active { c.on_accent } else { c.dim },
                );
                let by = r.y + r.h * 0.5 + 5.0 * u;
                text.draw(
                    canvas,
                    (ibox.x + ibox.w + 11.0 * u, by),
                    cat.label(),
                    14.5 * u,
                    Face::Bold,
                    if is_active { c.text } else { c.dim },
                );
            } else {
                if is_active {
                    let rr = if is_kart {
                        6.0 * u
                    } else if is_folio {
                        8.0 * u
                    } else {
                        10.0 * u
                    };
                    canvas.rounded(r, rr, if sidebar_focus { c.high } else { c.raised });
                    canvas.rounded(
                        Rect::new(
                            r.x,
                            r.y + 8.0 * u,
                            if is_folio { 3.0 * u } else { 4.0 * u },
                            r.h - 16.0 * u,
                        ),
                        2.0 * u,
                        c.accent,
                    );
                    if sidebar_focus {
                        if is_folio || is_kart {
                            crate::style::draw_focus_ring(canvas, r, rr, c.accent, theme, u);
                        } else {
                            canvas.outline(r, rr, 1.5 * u, c.accent);
                        }
                    } else if is_kart {
                        canvas.outline(r, rr, 1.2, crate::style::kart_gold(c.background));
                    }
                }
                let by = r.y + r.h * 0.65;
                let icon_col = if is_active { c.accent } else { c.dim };
                let txt_col = if is_active { c.text } else { c.dim };
                text.draw(
                    canvas,
                    (r.x + 14.0 * u, by),
                    cat.icon(),
                    18.0 * u,
                    Face::Icons,
                    icon_col,
                );
                text.draw(
                    canvas,
                    (r.x + 42.0 * u, by),
                    cat.label(),
                    15.0 * u,
                    if is_active { Face::Bold } else { Face::Regular },
                    txt_col,
                );
            }
            self.hits.push((r, Hit::Category(cat)));
        }

        // Single main-menu "Restore All Defaults" button at the bottom of the sidebar (with full-reset nag).
        let rst_h = 36.0 * u;
        let last_cat_y = area.y + pad + cats.len() as f32 * (row_h + 4.0 * u);
        if area.y + area.h - pad - rst_h > last_cat_y + 8.0 * u {
            let rr =
                Rect::new(area.x + pad, area.y + area.h - pad - rst_h, area.w - pad * 2.0, rst_h);
            let rst_foc = sidebar_focus && restore_focus;
            canvas.rounded(
                rr,
                8.0 * u,
                if rst_foc { c.danger.alpha(65) } else { c.danger.alpha(28) },
            );
            canvas.outline(
                rr,
                8.0 * u,
                if rst_foc { 2.0 * u } else { 1.0 * u },
                if rst_foc { c.accent } else { c.danger.alpha(95) },
            );
            text.draw_centred(
                canvas,
                (rr.x + rr.w / 2.0, rr.y + rr.h * 0.65),
                &text.fit(
                    crate::i18n::t("settings.appearance.restore_defaults"),
                    12.5 * u,
                    Face::Bold,
                    rr.w - 10.0 * u,
                ),
                12.5 * u,
                Face::Bold,
                if rst_foc { c.text } else { c.danger },
            );
            self.hits.push((rr, Hit::RestoreGeneralDefaults));
        }
    }

    /// **The Metadata page**: one list that scrolls as a whole, with the settings and the scans
    /// first, then the accounts, then the systems without games.
    #[allow(clippy::too_many_arguments)]
    fn draw_metadata(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let rows = setup.rows(settings);
        let split = Setup::metadata_split(&rows);
        let (above, below) = rows.split_at(split);
        let (above_at, above_h) = rows_layout(theme, u, area.w, above);
        let (below_at, below_h) = rows_layout(theme, u, area.w, below);
        let gap = CARD_GAP * u;
        let cards_at = above_h + gap;
        let sgdb_h = sgdb_height(u, area.w);
        let below_y = cards_at + (METER_H + IGDB_H) * u + sgdb_h + gap * 3.0;
        let whole = below_y + below_h;

        let focused = !setup.sidebar_focus;
        let row = (focused && setup.meta_card.is_none()).then(|| setup.shown_chosen());
        if self.follow && focused {
            let (start, end) = match (setup.meta_card, row) {
                (Some(stop), _) => {
                    let igdb = cards_at + METER_H * u + gap;
                    let top = if stop < 3 { igdb } else { igdb + IGDB_H * u + gap };
                    (top, top + if stop < 3 { IGDB_H * u } else { sgdb_h })
                }
                // The first row shows the heading over it too.
                (None, Some(at)) if at <= 1 => (0.0, 60.0 * u),
                (None, Some(at)) => {
                    let start = match above_at.get(at) {
                        Some(start) => *start,
                        None => below_y + below_at.get(at - split).copied().unwrap_or(0.0),
                    };
                    (start, start + 60.0 * u)
                }
                (None, None) => (0.0, 0.0),
            };
            if start < self.scrolled {
                self.scrolled = start;
            } else if end > self.scrolled + area.h {
                self.scrolled = end - area.h;
            }
        }
        let most = (whole - area.h).max(0.0);
        self.scrolled = self.scrolled.clamp(0.0, most);
        let top = area.y - (self.scrolled + self.scroll_over.offset);

        // The rows are drawn at their whole height, so that only the page scrolls.
        let (scrolled, follow) = (self.scrolled, std::mem::replace(&mut self.follow, false));
        let over = std::mem::take(&mut self.scroll_over);
        self.scrolled = 0.0;
        let first_hit = self.hits.len();
        canvas.push_scroll_clip(area);
        let at = Rect::new(area.x, top, area.w, above_h);
        self.draw_rows(canvas, text, theme, u, at, above, row.unwrap_or(usize::MAX));
        self.draw_account_cards(
            canvas,
            text,
            theme,
            u,
            Rect::new(area.x, top + cards_at, area.w, below_y - cards_at),
            setup,
            settings,
        );
        let below_hit = self.hits.len();
        let at = Rect::new(area.x, top + below_y, area.w, below_h);
        let chosen = row.and_then(|at| at.checked_sub(split)).unwrap_or(usize::MAX);
        self.draw_rows(canvas, text, theme, u, at, below, chosen);
        canvas.pop_clip();
        (self.scrolled, self.max_scroll) = (scrolled, most);
        (self.follow, self.scroll_over) = (follow, over);

        for (_, hit) in &mut self.hits[below_hit..] {
            if let Hit::Row(at, _) = hit {
                *at += split;
            }
        }
        // Only what is seen can be clicked.
        let hits = self.hits.split_off(first_hit);
        self.hits.extend(hits.into_iter().filter_map(|(r, hit)| {
            let (y0, y1) = (r.y.max(area.y), (r.y + r.h).min(area.y + area.h));
            (y1 - y0 >= 1.0).then(|| (Rect::new(r.x, y0, r.w, y1 - y0), hit))
        }));
    }

    /// REG-Vault's meter, and the accounts of IGDB and SteamGridDB.
    #[allow(clippy::too_many_arguments)]
    fn draw_account_cards(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let c = &theme.colours;
        let mut y = area.y;

        // 1. REG-Vault 1,000 calls/day meter card
        let qh = METER_H * u;
        let qcard = Rect::new(area.x, y, area.w, qh);
        canvas.rounded(qcard, 12.0 * u, c.panel);
        canvas.outline(qcard, 12.0 * u, 1.0 * u, c.high);
        let used = setup.facts.regvault_today;
        let limit = setup.facts.regvault_limit.max(1);
        let frac = (used as f32 / limit as f32).clamp(0.0, 1.0);
        let meter_col = if frac >= 0.95 {
            c.danger
        } else if frac >= 0.75 {
            Rgba::hex(0xd99b26)
        } else {
            c.accent
        };
        text.draw(
            canvas,
            (qcard.x + 14.0 * u, qcard.y + 26.0 * u),
            ui::INFO,
            18.0 * u,
            Face::Icons,
            meter_col,
        );
        let count_lbl = crate::i18n::tf(
            "settings.metadata.calls_today",
            &[("used", &used.to_string()), ("limit", &limit.to_string())],
        );
        let cw = text.width(&count_lbl, 13.5 * u, Face::Bold);
        text.draw(
            canvas,
            (qcard.x + 38.0 * u, qcard.y + 26.0 * u),
            &text.fit(
                crate::i18n::t("settings.metadata.regvault_limit"),
                14.5 * u,
                Face::Bold,
                (qcard.w - cw - 60.0 * u).max(80.0 * u),
            ),
            14.5 * u,
            Face::Bold,
            c.text,
        );
        text.draw(
            canvas,
            (qcard.x + qcard.w - cw - 14.0 * u, qcard.y + 26.0 * u),
            &count_lbl,
            13.5 * u,
            Face::Bold,
            c.dim,
        );
        let track = Rect::new(qcard.x + 14.0 * u, qcard.y + 42.0 * u, qcard.w - 28.0 * u, 10.0 * u);
        canvas.rounded(track, 5.0 * u, c.raised);
        if frac > 0.0 {
            canvas.rounded(
                Rect::new(track.x, track.y, (track.w * frac).max(8.0 * u), track.h),
                5.0 * u,
                meter_col,
            );
        }
        y += qh + CARD_GAP * u;

        // 2. IGDB (Twitch OAuth2) User-Owned Account Card
        let igdb_h = IGDB_H * u;
        let icard = Rect::new(area.x, y, area.w, igdb_h);
        canvas.rounded(icard, 12.0 * u, c.panel);
        canvas.outline(icard, 12.0 * u, 1.0 * u, c.high);
        let pad = 14.0 * u;
        text.draw(
            canvas,
            (icard.x + pad, icard.y + 26.0 * u),
            ui::KEY,
            18.0 * u,
            Face::Icons,
            c.accent,
        );
        text.draw(
            canvas,
            (icard.x + pad + 26.0 * u, icard.y + 26.0 * u),
            &text.fit(
                crate::i18n::t("settings.metadata.igdb_card"),
                15.5 * u,
                Face::Bold,
                icard.w - pad * 2.0 - 26.0 * u,
            ),
            15.5 * u,
            Face::Bold,
            c.text,
        );
        let tip = text.fit(
            "Register a Confidential app at dev.twitch.tv/console/apps (Redirect: http://localhost) and enter ID + Secret below.",
            12.5 * u,
            Face::Regular,
            icard.w - pad * 2.0,
        );
        text.draw(
            canvas,
            (icard.x + pad, icard.y + 46.0 * u),
            &tip,
            12.5 * u,
            Face::Regular,
            c.dim,
        );

        let label_w = 110.0 * u;
        let paste_w = 72.0 * u;
        let input_w = (icard.w - pad * 2.0 - label_w - paste_w - 48.0 * u).max(120.0 * u);

        // Client ID input + Paste button
        let iy1 = icard.y + 60.0 * u;
        let f_id = setup.igdb_focus == Some(IgdbField::ClientId);
        text.draw(
            canvas,
            (icard.x + pad, iy1 + 22.0 * u),
            &text.fit(
                crate::i18n::t("settings.metadata.client_id"),
                13.5 * u,
                Face::Bold,
                label_w - 6.0 * u,
            ),
            13.5 * u,
            Face::Bold,
            if f_id { c.accent } else { c.dim },
        );
        let id_box = Rect::new(icard.x + pad + label_w, iy1, input_w, 32.0 * u);
        crate::draw::draw_text_input(
            canvas,
            text,
            id_box,
            u,
            &setup.igdb_client_id,
            crate::i18n::t("settings.metadata.paste_placeholder"),
            f_id,
            14.0 * u,
            c,
        );
        self.hits.push((id_box, Hit::IgdbField(IgdbField::ClientId)));

        let paste1 = Rect::new(id_box.x + id_box.w + 8.0 * u, iy1, paste_w, 32.0 * u);
        canvas.rounded(paste1, 7.0 * u, c.raised);
        text.draw(
            canvas,
            (paste1.x + 8.0 * u, paste1.y + 21.0 * u),
            ui::PASTE,
            14.0 * u,
            Face::Icons,
            c.accent,
        );
        text.draw(
            canvas,
            (paste1.x + 26.0 * u, paste1.y + 21.0 * u),
            &text.fit(crate::i18n::t("common.paste"), 12.5 * u, Face::Bold, paste_w - 30.0 * u),
            12.5 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((paste1, Hit::IgdbPaste(IgdbField::ClientId)));

        // Client Secret input + Paste + Eye toggle
        let iy2 = iy1 + 40.0 * u;
        let f_sec = setup.igdb_focus == Some(IgdbField::ClientSecret);
        text.draw(
            canvas,
            (icard.x + pad, iy2 + 22.0 * u),
            &text.fit(
                crate::i18n::t("settings.metadata.client_secret"),
                13.5 * u,
                Face::Bold,
                label_w - 6.0 * u,
            ),
            13.5 * u,
            Face::Bold,
            if f_sec { c.accent } else { c.dim },
        );
        let sec_box = Rect::new(icard.x + pad + label_w, iy2, input_w, 32.0 * u);
        let sec_val = if setup.igdb_client_secret.is_empty() || setup.show_secret {
            setup.igdb_client_secret.clone()
        } else {
            creds::mask(&setup.igdb_client_secret)
        };
        crate::draw::draw_text_input(
            canvas,
            text,
            sec_box,
            u,
            &sec_val,
            crate::i18n::t("settings.metadata.paste_placeholder"),
            f_sec,
            14.0 * u,
            c,
        );
        self.hits.push((sec_box, Hit::IgdbField(IgdbField::ClientSecret)));

        let paste2 = Rect::new(sec_box.x + sec_box.w + 8.0 * u, iy2, paste_w, 32.0 * u);
        canvas.rounded(paste2, 7.0 * u, c.raised);
        text.draw(
            canvas,
            (paste2.x + 8.0 * u, paste2.y + 21.0 * u),
            ui::PASTE,
            14.0 * u,
            Face::Icons,
            c.accent,
        );
        text.draw(
            canvas,
            (paste2.x + 26.0 * u, paste2.y + 21.0 * u),
            &text.fit(crate::i18n::t("common.paste"), 12.5 * u, Face::Bold, paste_w - 30.0 * u),
            12.5 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((paste2, Hit::IgdbPaste(IgdbField::ClientSecret)));

        let eye_r = Rect::new(paste2.x + paste2.w + 8.0 * u, iy2, 32.0 * u, 32.0 * u);
        canvas.rounded(eye_r, 7.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (eye_r.x + eye_r.w / 2.0, eye_r.y + 22.0 * u),
            if setup.show_secret { ui::EYE_SLASH } else { ui::EYE },
            16.0 * u,
            Face::Icons,
            c.text,
        );
        self.hits.push((eye_r, Hit::IgdbReveal));

        // Test & Save button + live status
        let iy3 = iy2 + 42.0 * u;
        let tlabel = if setup.igdb_testing {
            crate::i18n::t("settings.metadata.testing")
        } else {
            crate::i18n::t("settings.metadata.test_save")
        };
        let test_w = (text.width(tlabel, 13.5 * u, Face::Bold) + 28.0 * u).max(188.0 * u);
        let test_r = Rect::new(icard.x + pad, iy3, test_w, 32.0 * u);
        canvas.rounded(test_r, 8.0 * u, c.accent);
        text.draw_centred(
            canvas,
            (test_r.x + test_r.w / 2.0, test_r.y + 21.0 * u),
            tlabel,
            13.5 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((test_r, Hit::IgdbTest));

        if let Some((ok, msg)) = &setup.igdb_status {
            let sx = test_r.x + test_r.w + 14.0 * u;
            let st_col = if *ok { Rgba::hex(0x2f8f50) } else { c.danger };
            let icon = if *ok { ui::CHECK_CIRCLE } else { ui::WARNING };
            text.draw(canvas, (sx, iy3 + 21.0 * u), icon, 16.0 * u, Face::Icons, st_col);
            let fitted = text.fit(
                msg,
                13.0 * u,
                Face::Regular,
                (icard.x + icard.w - pad - sx - 24.0 * u).max(60.0 * u),
            );
            text.draw(
                canvas,
                (sx + 22.0 * u, iy3 + 21.0 * u),
                &fitted,
                13.0 * u,
                Face::Regular,
                st_col,
            );
        }

        y += igdb_h + CARD_GAP * u;

        // 3. SteamGridDB API v2 Artwork Enhancer Card (Heroes, Transparent Logos, Uniform Grids)
        let sgdb_h = sgdb_height(u, area.w);
        let scard = Rect::new(area.x, y, area.w, sgdb_h);
        canvas.rounded(scard, 12.0 * u, c.panel);
        canvas.outline(scard, 12.0 * u, 1.0 * u, c.high);
        text.draw(
            canvas,
            (scard.x + pad, scard.y + 26.0 * u),
            ui::IMAGE,
            18.0 * u,
            Face::Icons,
            c.accent,
        );
        text.draw(
            canvas,
            (scard.x + pad + 26.0 * u, scard.y + 26.0 * u),
            &text.fit(
                crate::i18n::t("settings.metadata.sgdb_card"),
                15.0 * u,
                Face::Bold,
                scard.w - pad * 2.0 - 26.0 * u,
            ),
            15.0 * u,
            Face::Bold,
            c.text,
        );
        let stip = text.fit(
            "Generate a free personal API key at steamgriddb.com/profile/preferences/api for widescreen Hero banners & transparent logos.",
            12.0 * u,
            Face::Regular,
            scard.w - pad * 2.0,
        );
        text.draw(
            canvas,
            (scard.x + pad, scard.y + 45.0 * u),
            &stip,
            12.0 * u,
            Face::Regular,
            c.dim,
        );

        let sy1 = scard.y + 56.0 * u;
        let f_sgdb = setup.igdb_focus == Some(IgdbField::SgdbApiKey);
        text.draw(
            canvas,
            (scard.x + pad, sy1 + 22.0 * u),
            &text.fit(
                crate::i18n::t("settings.metadata.api_key"),
                13.5 * u,
                Face::Bold,
                label_w - 6.0 * u,
            ),
            13.5 * u,
            Face::Bold,
            if f_sgdb { c.accent } else { c.dim },
        );
        let sgdb_box = Rect::new(scard.x + pad + label_w, sy1, input_w, 32.0 * u);
        let sgdb_val = if setup.sgdb_api_key.is_empty() || setup.sgdb_show_key {
            setup.sgdb_api_key.clone()
        } else {
            creds::mask(&setup.sgdb_api_key)
        };
        crate::draw::draw_text_input(
            canvas,
            text,
            sgdb_box,
            u,
            &sgdb_val,
            crate::i18n::t("settings.metadata.sgdb_placeholder"),
            f_sgdb,
            13.5 * u,
            c,
        );
        self.hits.push((sgdb_box, Hit::IgdbField(IgdbField::SgdbApiKey)));

        let spaste = Rect::new(sgdb_box.x + sgdb_box.w + 8.0 * u, sy1, paste_w, 32.0 * u);
        canvas.rounded(spaste, 7.0 * u, c.raised);
        text.draw(
            canvas,
            (spaste.x + 8.0 * u, spaste.y + 21.0 * u),
            ui::PASTE,
            14.0 * u,
            Face::Icons,
            c.accent,
        );
        text.draw(
            canvas,
            (spaste.x + 26.0 * u, spaste.y + 21.0 * u),
            &text.fit(crate::i18n::t("common.paste"), 12.5 * u, Face::Bold, paste_w - 30.0 * u),
            12.5 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((spaste, Hit::IgdbPaste(IgdbField::SgdbApiKey)));

        let seye = Rect::new(spaste.x + spaste.w + 8.0 * u, sy1, 32.0 * u, 32.0 * u);
        canvas.rounded(seye, 7.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (seye.x + seye.w * 0.5, seye.y + 22.0 * u),
            if setup.sgdb_show_key { ui::EYE_SLASH } else { ui::EYE },
            16.0 * u,
            Face::Icons,
            c.text,
        );
        self.hits.push((seye, Hit::SgdbReveal));

        // Row 2 inside SteamGridDB card: Verify Key button + 3 artwork class pills + status
        let sy2 = sy1 + 42.0 * u;
        let slabel = if setup.sgdb_testing {
            crate::i18n::t("settings.metadata.verifying")
        } else {
            crate::i18n::t("settings.metadata.verify_save")
        };
        let sbtn_w = (text.width(slabel, 13.0 * u, Face::Bold) + 26.0 * u).max(136.0 * u);
        let sbtn = Rect::new(scard.x + pad, sy2, sbtn_w, 32.0 * u);
        canvas.rounded(sbtn, 8.0 * u, c.accent);
        text.draw_centred(
            canvas,
            (sbtn.x + sbtn.w * 0.5, sbtn.y + 21.0 * u),
            slabel,
            13.0 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((sbtn, Hit::SgdbTest));

        let mut stops = [id_box, sec_box, test_r, sgdb_box, sbtn, sbtn, sbtn, sbtn];
        // Under the button where there is no room beside it.
        let (mut px, pills_y) = if sgdb_h > SGDB_H * u {
            (scard.x + pad, sy2 + 40.0 * u)
        } else {
            (sbtn.x + sbtn.w + 10.0 * u, sy2 + 2.0 * u)
        };
        for (idx, lbl, on) in [
            (0u8, crate::i18n::t("settings.metadata.heroes"), settings.sgdb_heroes),
            (1u8, crate::i18n::t("settings.metadata.logos"), settings.sgdb_logos),
            (2u8, crate::i18n::t("settings.metadata.grids_23"), settings.sgdb_grids),
        ] {
            let pw = text.width(lbl, 12.5 * u, Face::Bold) + 26.0 * u;
            let pr = Rect::new(px, pills_y, pw, 28.0 * u);
            canvas.rounded(pr, 14.0 * u, if on { c.accent.alpha(42) } else { c.raised });
            canvas.outline(pr, 14.0 * u, 1.0 * u, if on { c.accent } else { c.high });
            text.draw_centred(
                canvas,
                (pr.x + pr.w * 0.5, pr.y + 18.5 * u),
                lbl,
                12.5 * u,
                Face::Bold,
                if on { c.text } else { c.dim },
            );
            self.hits.push((pr, Hit::SgdbToggle(idx)));
            stops[5 + usize::from(idx)] = pr;
            px += pw + 8.0 * u;
        }
        if let Some((ok, msg)) = &setup.sgdb_status {
            let rem = scard.x + scard.w - pad - px;
            if rem > 60.0 * u {
                let st_col = if *ok { Rgba::hex(0x2f8f50) } else { c.danger };
                let fit = text.fit(msg, 12.0 * u, Face::Regular, rem);
                text.draw(
                    canvas,
                    (px + 4.0 * u, pills_y + 19.0 * u),
                    &fit,
                    12.0 * u,
                    Face::Regular,
                    st_col,
                );
            }
        }

        if !setup.sidebar_focus
            && let Some(stop) = setup.meta_card.and_then(|stop| stops.get(stop))
        {
            canvas.outline(stop.inset(-2.0 * u), 10.0 * u, 2.0 * u, c.text);
        }
    }

    /// Dual-mode Controller Setup GUI + RetroArch-parity Hotkeys & Combos tab.
    #[allow(clippy::too_many_arguments)]
    fn draw_controllers(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let mut chits = Vec::new();
        controllers_view::draw(
            canvas,
            text,
            theme,
            u,
            area,
            setup.controller_tab,
            &settings.ports,
            &settings.nav,
            settings.ask_version_on_launch,
            setup.nav_row,
            setup.nav_capture,
            &setup.live_pads,
            &setup.controller_editor,
            &mut self.art,
            setup.sidebar_focus,
            setup.port_row,
            &mut chits,
        );
        for (r, h) in chits {
            self.hits.push((r, Hit::Ctrl(h)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_appearance(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        if setup.custom_theme_open {
            self.draw_custom_theme_editor(canvas, text, theme, u, area, setup, settings);
        } else {
            self.draw_appearance_body(canvas, text, theme, u, area, setup, settings, false);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_cores(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let c = &theme.colours;
        let ok_col = crate::style::ok_ink(c.background);
        canvas.rounded(area, 12.0 * u, c.panel);
        canvas.outline(area, 12.0 * u, 1.0 * u, c.high);
        let pad = 18.0 * u;
        let mut y = area.y + 16.0 * u;

        // Top Chromium-style auto-update status bar with Refresh + Check for Updates buttons
        let warn_col = crate::style::warn_ink(c.raised);
        let (icon, status_text, status_col) = match &setup.facts.core_snapshot.phase {
            // In a browser the cores are the server's.
            _ if cfg!(target_family = "wasm") => (
                ui::CHECK_CIRCLE,
                crate::i18n::tf(
                    "settings.cores.server_cores_status",
                    &[("count", &crate::cores::loaded_count().to_string())],
                ),
                ok_col,
            ),
            crate::cores::UpdatePhase::Checking => {
                (ui::REFRESH, crate::i18n::t("settings.cores.checking_updates").into(), c.accent)
            }
            crate::cores::UpdatePhase::Updating { current, done, total } => (
                ui::CLOUD_DOWN,
                format!("Updating {current} ({} of {total})...", done + 1),
                c.accent,
            ),
            crate::cores::UpdatePhase::UpToDate { count } if *count > 0 => (
                ui::CHECK_CIRCLE,
                crate::i18n::tf("settings.cores.all_up_to_date", &[("count", &count.to_string())]),
                ok_col,
            ),
            crate::cores::UpdatePhase::NeedsAttention { installed, issues } => (
                ui::WARNING,
                if *issues == 1 {
                    format!("{installed} installed, 1 core unavailable or failed")
                } else {
                    format!("{installed} installed, {issues} cores unavailable or failed")
                },
                warn_col,
            ),
            crate::cores::UpdatePhase::Offline(why) => {
                (ui::WARNING, format!("Offline ({why}) - installed cores still run"), c.dim)
            }
            _ => (ui::CPU, crate::i18n::t("settings.cores.auto_download").into(), c.text),
        };
        let ref_lbl = crate::i18n::t("settings.cores.refresh");
        let chk_lbl = crate::i18n::t("settings.cores.check_updates");
        let btn_gap = 8.0 * u;
        let ref_w = (text.width(ref_lbl, 12.5 * u, Face::Bold) + 26.0 * u).max(96.0 * u);
        let chk_w = (text.width(chk_lbl, 12.5 * u, Face::Bold) + 26.0 * u).max(128.0 * u);
        let banner_w = area.w - pad * 2.0;
        let stacked =
            setup.chooses_cores() && (banner_w - ref_w - chk_w - btn_gap - 56.0 * u) < 220.0 * u;
        let banner_h = if stacked { 84.0 * u } else { 44.0 * u };
        let banner = Rect::new(area.x + pad, y, banner_w, banner_h);
        canvas.rounded(banner, 9.0 * u, c.raised);

        let bby = if stacked { banner.y + 27.0 * u } else { banner.y + banner.h * 0.64 };
        text.draw(canvas, (banner.x + 12.0 * u, bby), icon, 17.0 * u, Face::Icons, status_col);
        let text_avail = if !setup.chooses_cores() || stacked {
            (banner.w - 48.0 * u).max(80.0 * u)
        } else {
            (banner.w - ref_w - chk_w - btn_gap - 56.0 * u).max(80.0 * u)
        };
        let fit = text.fit(&status_text, 13.5 * u, Face::Bold, text_avail);
        text.draw(canvas, (banner.x + 36.0 * u, bby), &fit, 13.5 * u, Face::Bold, status_col);

        if setup.chooses_cores() {
            let (ref_r, chk_r) = if stacked {
                let bh = 32.0 * u;
                let by = banner.y + banner.h - bh - 8.0 * u;
                let max_each = ((banner.w - 24.0 * u - btn_gap) * 0.5).max(80.0 * u);
                let rw = ref_w.min(max_each);
                let cw = chk_w.min(max_each);
                (
                    Rect::new(banner.x + 12.0 * u, by, rw, bh),
                    Rect::new(banner.x + 12.0 * u + rw + btn_gap, by, cw, bh),
                )
            } else {
                let bh = banner.h - 12.0 * u;
                let by = banner.y + 6.0 * u;
                let chk_x = banner.x + banner.w - chk_w - 6.0 * u;
                let ref_x = chk_x - btn_gap - ref_w;
                (Rect::new(ref_x, by, ref_w, bh), Rect::new(chk_x, by, chk_w, bh))
            };

            let ref_focused =
                !setup.sidebar_focus && setup.cores_selected == 0 && setup.cores_banner_col == 0;
            canvas.rounded(ref_r, 7.0 * u, c.panel);
            canvas.outline(
                ref_r,
                7.0 * u,
                if ref_focused { 2.0 * u } else { 1.0 * u },
                if ref_focused { c.accent } else { c.high },
            );
            let ref_fit =
                text.fit(ref_lbl, 12.5 * u, Face::Bold, (ref_r.w - 14.0 * u).max(40.0 * u));
            text.draw_centred(
                canvas,
                (ref_r.x + ref_r.w / 2.0, ref_r.y + ref_r.h * 0.66),
                &ref_fit,
                12.5 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((ref_r, Hit::RefreshCores));

            let chk_focused =
                !setup.sidebar_focus && setup.cores_selected == 0 && setup.cores_banner_col == 1;
            canvas.rounded(chk_r, 7.0 * u, c.accent);
            if chk_focused {
                canvas.outline(
                    Rect::new(
                        chk_r.x - 2.0 * u,
                        chk_r.y - 2.0 * u,
                        chk_r.w + 4.0 * u,
                        chk_r.h + 4.0 * u,
                    ),
                    9.0 * u,
                    2.0 * u,
                    c.text,
                );
            }
            let chk_fit =
                text.fit(chk_lbl, 12.5 * u, Face::Bold, (chk_r.w - 14.0 * u).max(40.0 * u));
            text.draw_centred(
                canvas,
                (chk_r.x + chk_r.w / 2.0, chk_r.y + chk_r.h * 0.66),
                &chk_fit,
                12.5 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((chk_r, Hit::CheckCoreUpdates));
        }

        y += banner.h + 14.0 * u;
        text.draw(
            canvas,
            (area.x + pad, y + 12.0 * u),
            crate::i18n::t("settings.cores.section"),
            12.0 * u,
            section_face(theme),
            section_col(theme, c.dim),
        );
        y += 22.0 * u;

        let list_bottom = area.y + area.h - 38.0 * u;
        let list_area =
            Rect::new(area.x + pad, y, area.w - pad * 2.0, (list_bottom - y).max(80.0 * u));
        let row_h = 38.0 * u;
        let row_step = row_h + 4.0 * u;
        let order = setup.ordered_core_indices();
        let whole = order.len() as f32 * row_step;
        self.max_scroll = (whole - list_area.h).max(0.0);
        if self.follow && !setup.sidebar_focus && setup.cores_selected > 0 {
            let sel_y = (setup.cores_selected - 1) as f32 * row_step;
            if sel_y < self.scrolled {
                self.scrolled = sel_y;
            } else if sel_y + row_h > self.scrolled + list_area.h {
                self.scrolled = sel_y + row_h - list_area.h;
            }
        }
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);

        canvas.clip(list_area);
        let mut ry = list_area.y - (self.scrolled + self.scroll_over.offset);
        for (shown_idx, i) in order.into_iter().enumerate() {
            let row = Rect::new(list_area.x, ry, list_area.w, row_h);
            ry += row_step;
            if row.y + row.h < list_area.y || row.y > list_area.y + list_area.h {
                continue;
            }
            let sys = &SYSTEMS[i];
            let focused = !setup.sidebar_focus && setup.cores_selected == shown_idx + 1;
            if focused {
                canvas.rounded(row, 8.0 * u, c.high);
                canvas.outline(row, 8.0 * u, 1.5 * u, c.accent);
            } else if shown_idx.is_multiple_of(2) {
                canvas.rounded(row, 8.0 * u, c.raised.alpha(120));
            }
            let by = row.y + 24.0 * u;
            canvas.circle((row.x + 14.0 * u, row.y + row.h / 2.0), 5.0 * u, c.system(i));
            let name_fit = text.fit(sys.name, 14.0 * u, Face::Bold, row.w * 0.38);
            text.draw(canvas, (row.x + 28.0 * u, by), &name_fit, 14.0 * u, Face::Bold, c.text);

            let emu_id = sys.emulator_id();
            let loaded = emu_id.and_then(crate::cores::loaded);
            let core_state = emu_id.and_then(|id| setup.facts.core_snapshot.cores.get(id));
            let mut rx = row.x + row.w - 10.0 * u;

            // Post-download Stable / Nightly channel toggle button (desktop only, once installed)
            if let Some((all, at)) = emu_id.and_then(|id| crate::cores::choices(settings, id))
                && setup.chooses_cores()
            {
                let ch_lbl = format!("{}  <>", crate::cores::choice_label(all[at]));
                let cw = 96.0 * u;
                let cr = Rect::new(rx - cw, row.y + 5.0 * u, cw, row.h - 10.0 * u);
                let bg = if all[at] == Some(crate::cores::Channel::Nightly) {
                    Rgba::hex(0xd99b26).alpha(55)
                } else {
                    c.panel
                };
                canvas.rounded(cr, 6.0 * u, bg);
                canvas.outline(cr, 6.0 * u, 1.0 * u, if focused { c.accent } else { c.high });
                text.draw_centred(
                    canvas,
                    (cr.x + cr.w / 2.0, by - 1.0 * u),
                    &ch_lbl,
                    12.0 * u,
                    Face::Bold,
                    c.text,
                );
                let y0 = cr.y.max(list_area.y);
                let y1 = (cr.y + cr.h).min(list_area.y + list_area.h);
                if y1 > y0 {
                    self.hits.push((Rect::new(cr.x, y0, cr.w, y1 - y0), Hit::SwitchCoreChannel(i)));
                }
                rx = cr.x - 10.0 * u;
            }

            // Show live progress while a core is downloading or switching release channels.
            let replaced = core_state.is_some_and(|s| s.updating);
            let (badge_icon, badge_txt, badge_col) =
                if let Some(found) = loaded.filter(|_| !replaced) {
                    let is_own = core_state.is_some_and(|s| s.active_own)
                        || crate::cores::is_using_own(&found.name);
                    let tag = core_state
                        .and_then(|s| (!is_own).then_some(s.installed.as_ref()).flatten())
                        .map(|m| m.tag.as_str())
                        .filter(|t| !t.is_empty())
                        .unwrap_or(found.version.as_str());
                    let label = if is_own {
                        if tag.is_empty() {
                            format!("{} ({})", found.name, crate::cores::choice_label(None))
                        } else {
                            format!("{} {tag} ({})", found.name, crate::cores::choice_label(None))
                        }
                    } else if tag.is_empty() {
                        found.name.clone()
                    } else {
                        format!("{} {tag}", found.name)
                    };
                    (Some(ui::CHECK_CIRCLE), label, ok_col)
                } else if core_state.is_some_and(|s| s.updating) {
                    (
                        Some(ui::CLOUD_DOWN),
                        if loaded.is_some() {
                            crate::i18n::t("settings.cores.switching")
                        } else {
                            crate::i18n::t("settings.cores.downloading")
                        }
                        .into(),
                        c.accent,
                    )
                } else if let Some(err) = core_state.and_then(|s| s.error.as_deref()) {
                    (Some(ui::WARNING), err.to_owned(), warn_col)
                } else if let Some(id) = emu_id {
                    let owned = setup.facts.owned_systems.contains(&i);
                    let txt = if owned {
                        crate::i18n::tf("settings.cores.waiting_download", &[("id", id)])
                    } else {
                        crate::i18n::tf("settings.cores.downloads_when_found", &[("id", id)])
                    };
                    (None, txt, c.dim)
                } else {
                    let names: Vec<String> = sys.cores.iter().map(|p| p.name()).collect();
                    (None, names.join(" / "), c.dim)
                };

            let bw = text.width(&badge_txt, 13.0 * u, Face::Regular);
            let iw = badge_icon.map_or(0.0, |ic| text.width(ic, 14.0 * u, Face::Icons) + 5.0 * u);
            let bx = (rx - bw - iw).max(row.x + row.w * 0.42);
            if let Some(ic) = badge_icon {
                text.draw(canvas, (bx, by), ic, 14.0 * u, Face::Icons, badge_col);
            }
            let bfit =
                text.fit(&badge_txt, 13.0 * u, Face::Regular, (rx - bx - iw + u).max(40.0 * u));
            text.draw(canvas, (bx + iw, by), &bfit, 13.0 * u, Face::Regular, badge_col);
        }
        canvas.unclip();

        if cfg!(target_family = "wasm") {
            return;
        }
        let lr = settings
            .libretro
            .as_ref()
            .map(|p| {
                crate::i18n::tf(
                    "settings.cores.libretro_set",
                    &[("path", &p.display().to_string())],
                )
            })
            .unwrap_or_else(|| crate::i18n::t("settings.cores.libretro_unset").into());
        let fitted = text.fit(&lr, 12.5 * u, Face::Regular, area.w - pad * 2.0);
        text.draw(
            canvas,
            (area.x + pad, area.y + area.h - 18.0 * u),
            &fitted,
            12.5 * u,
            Face::Regular,
            c.dim,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_server(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
        settings: &Settings,
    ) {
        let c = &theme.colours;
        let info = &setup.facts.server_info;
        let connected = setup.facts.server_mode;
        let awaited = (settings.servers.iter())
            .find(|s| !connected && settings.active_server.as_ref() == Some(&s.id));
        let is_admin = !setup.facts.server_mode || info.is_admin;
        let ok_col = crate::style::ok_ink(c.background);
        let on_ok = if crate::style::is_light(ok_col) {
            Rgba(12, 20, 16, 255)
        } else {
            Rgba(255, 255, 255, 255)
        };
        let warn_col = if crate::style::is_light(c.background) {
            Rgba(158, 92, 10, 255)
        } else {
            Rgba(235, 168, 66, 255)
        };
        let pad = 18.0 * u;
        let gap = 12.0 * u;
        let touch = self.is_mobile_mode();
        let row_h = if touch { 48.0 * u } else { 36.0 * u };

        let local_saves_only = connected && !info.permissions.allow_save_sync;
        let ov_h = if local_saves_only { 104.0 * u } else { 84.0 * u };
        // Saved sources card: Local Library (native only) + saved servers
        let show_local = !cfg!(target_family = "wasm");
        let src_rows = (usize::from(show_local) + settings.servers.len()).max(1);
        let src_h = 54.0 * u + src_rows as f32 * (row_h + 6.0 * u) + 12.0 * u;

        let prof_rows = info.profiles.len().max(1);
        let narrow_prof = (area.w - pad * 2.0) < 480.0 * u;
        let prof_row_h = if narrow_prof { row_h + 38.0 * u } else { row_h };
        let prof_h = if connected && is_admin {
            54.0 * u + prof_rows as f32 * (prof_row_h + 6.0 * u) + 12.0 * u
        } else {
            0.0
        };

        let f_rows = info.folders.len().max(1);
        let f_h = if connected && is_admin {
            54.0 * u + f_rows as f32 * (row_h + 6.0 * u) + 12.0 * u
        } else {
            0.0
        };
        let sc_h = if connected && is_admin { 84.0 * u } else { 0.0 };
        let show_cache = connected
            || info.cache_entries > 0
            || info.cache_bytes > 0
            || !cfg!(target_family = "wasm");
        let cache_h = if show_cache { 84.0 * u } else { 0.0 };
        let rooms_h = if connected && info.permissions.allow_multiplayer { 84.0 * u } else { 0.0 };
        let narrow_login = (area.w - pad * 2.0) < 540.0 * u;
        let login_row_h = if narrow_login { row_h + 36.0 * u } else { row_h };
        let signin_h = if connected && is_admin {
            if let Some(si) = &info.signin {
                let diag_lines = 6.0;
                let s_rows = (si.settings.len() + 1) as f32;
                let l_rows = si.logins.len().max(1) as f32;
                54.0 * u
                    + diag_lines * 20.0 * u
                    + 26.0 * u
                    + s_rows * (row_h + 4.0 * u)
                    + 26.0 * u
                    + l_rows * (login_row_h + 4.0 * u)
                    + 18.0 * u
            } else {
                84.0 * u
            }
        } else {
            0.0
        };

        let can_manage_keys =
            connected && (is_admin || info.can_issue_keys || info.permissions.can_issue_keys);
        let has_new = info.last_created_key.is_some();
        let visible_keys: Vec<(usize, &crate::setup::ServerKeyInfo)> =
            info.keys.iter().enumerate().filter(|(_, k)| is_admin || !k.is_profile_key).collect();
        let k_rows = visible_keys.len().max(1);
        let qr_banner_h = if has_new { 126.0 * u } else { 0.0 };
        let k_h = if can_manage_keys {
            54.0 * u + qr_banner_h + k_rows as f32 * (row_h + 6.0 * u) + 12.0 * u
        } else {
            0.0
        };

        let client_h = if cfg!(target_family = "wasm") { 84.0 * u } else { 0.0 };
        let mut total_h = ov_h + gap + src_h + 8.0 * u;
        if client_h > 0.0 {
            total_h += gap + client_h;
        }
        if prof_h > 0.0 {
            total_h += gap + prof_h;
        }
        if k_h > 0.0 {
            total_h += gap + k_h;
        }
        if f_h > 0.0 {
            total_h += gap + f_h;
        }
        if sc_h > 0.0 {
            total_h += gap + sc_h;
        }
        if cache_h > 0.0 {
            total_h += gap + cache_h;
        }
        if rooms_h > 0.0 {
            total_h += gap + rooms_h;
        }
        if signin_h > 0.0 {
            total_h += gap + signin_h;
        }
        self.max_scroll = (total_h - area.h).max(0.0);
        let focused_act =
            (!setup.sidebar_focus).then(|| setup.focused_server_action(settings)).flatten();
        if self.follow
            && let Some(act) = focused_act
            && let Some((fy_top, fy_bot)) = server_action_y_band(
                act,
                (ov_h, client_h, src_h, prof_h, k_h, f_h, sc_h, cache_h, rooms_h, qr_banner_h),
                gap,
                row_h,
                prof_row_h,
                login_row_h,
                u,
                connected,
                is_admin,
                show_local,
                settings,
                info,
            )
        {
            let margin = 12.0 * u;
            if fy_top - margin < self.scrolled {
                self.scrolled = (fy_top - margin).max(0.0);
            } else if fy_bot + margin > self.scrolled + area.h {
                self.scrolled = (fy_bot + margin - area.h).max(0.0);
            }
        }
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);
        let draw_focus = |canvas: &mut Canvas<'_>, r: Rect, rad: f32, active: bool| {
            if active {
                if canvas.is_gpu() {
                    canvas.focus_glow(r, rad, 8.0 * u, c.accent);
                }
                let ring = Rect::new(r.x - 2.0 * u, r.y - 2.0 * u, r.w + 4.0 * u, r.h + 4.0 * u);
                canvas.outline(ring, rad + 2.0 * u, 2.0 * u, c.text);
                canvas.outline(r, rad, 1.5 * u, c.accent);
            }
        };
        let mut y = area.y - self.scrolled;
        let hits_start = self.hits.len();
        canvas.push_scroll_clip(area);

        // 1. Connection & Overview Card
        let ov = Rect::new(area.x, y, area.w, ov_h);
        canvas.rounded(ov, 12.0 * u, c.panel);
        canvas.outline(ov, 12.0 * u, 1.0 * u, c.high);
        canvas.circle(
            (ov.x + pad + 5.0 * u, ov.y + 27.0 * u),
            5.0 * u,
            if connected {
                ok_col
            } else if awaited.is_some() {
                warn_col
            } else {
                c.accent
            },
        );
        let header_line = if connected {
            let prof = if info.current_profile_name.is_empty() {
                crate::i18n::t("settings.server.admin")
            } else {
                &info.current_profile_name
            };
            let ver = if info.version.is_empty() { "0.1.0" } else { &info.version };
            let role_summary = info.permissions.summary();
            format!("emuserver {ver}  -  {prof}  [{role_summary}]")
        } else if let Some(server) = awaited {
            format!("{} does not answer", server.name)
        } else {
            crate::i18n::t("settings.server.local_mode_banner").into()
        };
        let hfit = text.fit(&header_line, 15.0 * u, Face::Bold, ov.w - 170.0 * u);
        text.draw(
            canvas,
            (ov.x + pad + 18.0 * u, ov.y + 32.0 * u),
            &hfit,
            15.0 * u,
            Face::Bold,
            c.text,
        );
        let sub_line = if connected {
            let url_part = if info.public_url.is_empty() {
                crate::i18n::t("common.connected")
            } else {
                &info.public_url
            };
            format!(
                "{url_part}   |   {} games   |   {} cores   |   {} keys",
                info.games,
                info.cores,
                info.keys.len()
            )
        } else if awaited.is_some() {
            "Switch to another library below, or wait: it is asked again.".into()
        } else {
            crate::i18n::t("settings.server.pair_hint").into()
        };
        let subfit = text.fit(&sub_line, 12.0 * u, Face::Regular, ov.w - 170.0 * u);
        text.draw(canvas, (ov.x + pad, ov.y + 59.0 * u), &subfit, 12.0 * u, Face::Regular, c.dim);
        if local_saves_only {
            let note = text.fit(
                "Local saves only  -  saves stay on this device (server sync disabled)",
                11.5 * u,
                Face::Bold,
                ov.w - pad * 2.0,
            );
            text.draw(canvas, (ov.x + pad, ov.y + 84.0 * u), &note, 11.5 * u, Face::Bold, warn_col);
        }
        if connected {
            let btn_w = 104.0 * u;
            let btn_h = 34.0 * u;
            let sign_out = Rect::new(ov.x + ov.w - pad - btn_w, ov.y + 25.0 * u, btn_w, btn_h);
            canvas.rounded(sign_out, 8.0 * u, c.raised);
            canvas.outline(sign_out, 8.0 * u, 1.0 * u, c.high);
            draw_focus(canvas, sign_out, 8.0 * u, focused_act == Some(ServerAction::SignOut));
            text.draw_centred(
                canvas,
                (sign_out.x + sign_out.w * 0.5, sign_out.y + sign_out.h * 0.5 + 4.5 * u),
                crate::i18n::t("settings.server.sign_out"),
                12.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((sign_out, Hit::ServerSignOut));
        }
        y += ov_h + gap;

        // 1b. Native Desktop & Mobile App Card (web host only)
        if client_h > 0.0 {
            let cli_c = Rect::new(area.x, y, area.w, client_h);
            canvas.rounded(cli_c, 12.0 * u, c.panel);
            canvas.outline(cli_c, 12.0 * u, 1.0 * u, c.high);
            let btn_lbl = crate::i18n::t("settings.server.client_app_btn");
            let btn_w = (text.width(btn_lbl, 12.0 * u, Face::Bold) + 26.0 * u)
                .clamp(124.0 * u, (cli_c.w * 0.42).max(124.0 * u));
            let btn_h = 34.0 * u;
            let text_w = (cli_c.w - pad * 2.0 - btn_w - 14.0 * u).max(80.0 * u);
            let title = text.fit(
                crate::i18n::t("settings.server.client_app_title"),
                15.0 * u,
                Face::Bold,
                text_w,
            );
            text.draw(
                canvas,
                (cli_c.x + pad, cli_c.y + 32.0 * u),
                &title,
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let desc = text.fit(
                crate::i18n::t("settings.server.client_app_desc"),
                12.0 * u,
                Face::Regular,
                text_w,
            );
            text.draw(
                canvas,
                (cli_c.x + pad, cli_c.y + 58.0 * u),
                &desc,
                12.0 * u,
                Face::Regular,
                c.dim,
            );
            let dl_btn =
                Rect::new(cli_c.x + cli_c.w - pad - btn_w, cli_c.y + 25.0 * u, btn_w, btn_h);
            canvas.rounded(dl_btn, 8.0 * u, c.accent);
            draw_focus(canvas, dl_btn, 8.0 * u, focused_act == Some(ServerAction::DownloadClient));
            let btn_fit = text.fit(btn_lbl, 12.0 * u, Face::Bold, btn_w - 12.0 * u);
            text.draw_centred(
                canvas,
                (dl_btn.x + dl_btn.w * 0.5, dl_btn.y + dl_btn.h * 0.5 + 4.5 * u),
                &btn_fit,
                12.0 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((dl_btn, Hit::OpenUrl(crate::setup::FRONTEND_RELEASES_URL)));
            y += client_h + gap;
        }

        // 2. Active Source & Saved Servers Card
        let src_c = Rect::new(area.x, y, area.w, src_h);
        canvas.rounded(src_c, 12.0 * u, c.panel);
        canvas.outline(src_c, 12.0 * u, 1.0 * u, c.high);
        let pair_lbl = crate::i18n::t("settings.server.pair_btn");
        let pair_w = (text.width(pair_lbl, 12.0 * u, Face::Bold) + 24.0 * u).max(124.0 * u);
        text.draw(
            canvas,
            (src_c.x + pad, src_c.y + 30.0 * u),
            &text.fit(
                crate::i18n::t("settings.server.source_title"),
                15.0 * u,
                Face::Bold,
                (src_c.w - pad * 2.0 - pair_w - 12.0 * u).max(80.0 * u),
            ),
            15.0 * u,
            Face::Bold,
            c.text,
        );
        let pair_btn =
            Rect::new(src_c.x + src_c.w - pad - pair_w, src_c.y + 12.0 * u, pair_w, 30.0 * u);
        canvas.rounded(pair_btn, 8.0 * u, c.accent);
        draw_focus(canvas, pair_btn, 8.0 * u, focused_act == Some(ServerAction::PairServer));
        text.draw_centred(
            canvas,
            (pair_btn.x + pair_btn.w * 0.5, pair_btn.y + pair_btn.h * 0.5 + 4.0 * u),
            pair_lbl,
            12.0 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((pair_btn, Hit::ServerPairServer));

        let mut sy = src_c.y + 52.0 * u;
        if show_local {
            let r = Rect::new(src_c.x + pad, sy, src_c.w - pad * 2.0, row_h);
            let active = settings.active_server.is_none() && !setup.facts.server_mode;
            let row_focused = focused_act == Some(ServerAction::UseLocal);
            canvas.rounded(r, 8.0 * u, if row_focused { c.high } else { c.raised });
            if active {
                canvas.outline(r, 8.0 * u, 1.0 * u, ok_col);
            } else if row_focused {
                canvas.outline(r, 8.0 * u, 1.2 * u, c.accent);
            }
            text.draw(
                canvas,
                (r.x + 12.0 * u, r.y + r.h * 0.5 + 4.0 * u),
                crate::i18n::t("settings.server.local_device"),
                12.5 * u,
                Face::Bold,
                c.text,
            );
            let badge = Rect::new(r.x + r.w - 88.0 * u, r.y + 5.0 * u, 80.0 * u, r.h - 10.0 * u);
            canvas.rounded(badge, 6.0 * u, if active { ok_col } else { c.panel });
            draw_focus(canvas, badge, 6.0 * u, row_focused);
            text.draw_centred(
                canvas,
                (badge.x + badge.w * 0.5, badge.y + badge.h * 0.5 + 4.0 * u),
                if active {
                    crate::i18n::t("settings.server.active")
                } else {
                    crate::i18n::t("settings.server.switch")
                },
                11.5 * u,
                Face::Bold,
                if active { on_ok } else { c.text },
            );
            if !active {
                self.hits.push((badge, Hit::ServerUseLocal));
            }
            sy += row_h + 6.0 * u;
        }
        if settings.servers.is_empty() && !show_local {
            text.draw(
                canvas,
                (src_c.x + pad, sy + 20.0 * u),
                crate::i18n::t("settings.server.signed_in_here"),
                12.0 * u,
                Face::Regular,
                c.dim,
            );
        } else {
            for (i, srv) in settings.servers.iter().enumerate() {
                let r = Rect::new(src_c.x + pad, sy, src_c.w - pad * 2.0, row_h);
                let active = settings.active_server.as_deref() == Some(srv.id.as_str());
                let sw_focused = focused_act == Some(ServerAction::SelectSaved(i));
                let rm_focused = focused_act == Some(ServerAction::RemoveSaved(i));
                let row_focused = sw_focused || rm_focused;
                canvas.rounded(r, 8.0 * u, if row_focused { c.high } else { c.raised });
                if active {
                    canvas.outline(r, 8.0 * u, 1.0 * u, ok_col);
                } else if row_focused {
                    canvas.outline(r, 8.0 * u, 1.2 * u, c.accent);
                }
                let p_tag = if srv.profile.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", srv.profile)
                };
                let label = format!("{}{}   ({})", srv.name, p_tag, srv.address());
                let fit = text.fit(&label, 12.0 * u, Face::Mono, r.w - 188.0 * u);
                text.draw(
                    canvas,
                    (r.x + 12.0 * u, r.y + r.h * 0.5 + 4.0 * u),
                    &fit,
                    12.0 * u,
                    Face::Mono,
                    c.text,
                );
                let rm = Rect::new(r.x + r.w - 82.0 * u, r.y + 5.0 * u, 74.0 * u, r.h - 10.0 * u);
                canvas.rounded(rm, 6.0 * u, c.panel);
                draw_focus(canvas, rm, 6.0 * u, rm_focused);
                text.draw_centred(
                    canvas,
                    (rm.x + rm.w * 0.5, rm.y + rm.h * 0.5 + 4.0 * u),
                    crate::i18n::t("settings.server.remove"),
                    11.5 * u,
                    Face::Bold,
                    if rm_focused { c.text } else { c.dim },
                );
                self.hits.push((rm, Hit::ServerRemoveSaved(i)));
                let sw = Rect::new(rm.x - 84.0 * u, r.y + 5.0 * u, 76.0 * u, r.h - 10.0 * u);
                canvas.rounded(sw, 6.0 * u, if active { ok_col } else { c.accent });
                draw_focus(canvas, sw, 6.0 * u, sw_focused);
                text.draw_centred(
                    canvas,
                    (sw.x + sw.w * 0.5, sw.y + sw.h * 0.5 + 4.0 * u),
                    if active {
                        crate::i18n::t("settings.server.active")
                    } else {
                        crate::i18n::t("settings.server.switch")
                    },
                    11.5 * u,
                    Face::Bold,
                    if active { on_ok } else { c.on_accent },
                );
                if !active {
                    self.hits.push((sw, Hit::ServerSelectSaved(i)));
                }
                sy += row_h + 6.0 * u;
            }
        }
        y += src_h + gap;

        // 3. Virtual-User Profiles Card (admin only)
        if connected && is_admin {
            let pc = Rect::new(area.x, y, area.w, prof_h);
            canvas.rounded(pc, 12.0 * u, c.panel);
            canvas.outline(pc, 12.0 * u, 1.0 * u, c.high);
            let prof_head = text.fit(
                crate::i18n::t("settings.server.profiles_card"),
                15.0 * u,
                Face::Bold,
                pc.w - pad * 2.0 - 130.0 * u,
            );
            text.draw(
                canvas,
                (pc.x + pad, pc.y + 30.0 * u),
                &prof_head,
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let add_p_lbl = crate::i18n::t("settings.server.new_profile");
            let add_p_w = (text.width(add_p_lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(122.0 * u);
            let add_p = Rect::new(pc.x + pc.w - pad - add_p_w, pc.y + 12.0 * u, add_p_w, 30.0 * u);
            canvas.rounded(add_p, 8.0 * u, c.accent);
            draw_focus(canvas, add_p, 8.0 * u, focused_act == Some(ServerAction::CreateProfile));
            text.draw_centred(
                canvas,
                (add_p.x + add_p.w * 0.5, add_p.y + add_p.h * 0.5 + 4.0 * u),
                add_p_lbl,
                12.0 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((add_p, Hit::ServerCreateProfile));

            let mut py = pc.y + 52.0 * u;
            if info.profiles.is_empty() {
                text.draw(
                    canvas,
                    (pc.x + pad, py + 20.0 * u),
                    "Default Admin profile active.",
                    12.5 * u,
                    Face::Regular,
                    c.dim,
                );
            } else {
                for (i, prof) in info.profiles.iter().enumerate() {
                    let r = Rect::new(pc.x + pad, py, pc.w - pad * 2.0, prof_row_h);
                    let active = prof.id == info.current_profile
                        || (info.current_profile.is_empty() && prof.id == "admin");
                    let has_regen = prof.id != "admin";
                    let rk_focused = focused_act == Some(ServerAction::RegenerateProfileKey(i));
                    let ed_focused = focused_act == Some(ServerAction::EditProfile(i));
                    let del_focused = focused_act == Some(ServerAction::DeleteProfile(i));
                    let row_focused = rk_focused || ed_focused || del_focused;
                    canvas.rounded(r, 8.0 * u, if row_focused { c.high } else { c.raised });
                    if active {
                        canvas.outline(r, 8.0 * u, 1.0 * u, ok_col);
                    } else if row_focused {
                        canvas.outline(r, 8.0 * u, 1.2 * u, c.accent);
                    }

                    let role_lbl = if prof.is_admin { "Admin" } else { prof.role.label() };
                    let key_tag = match prof.key_count {
                        0 => "no keys".to_owned(),
                        1 => "1 key".to_owned(),
                        n => format!("{n} keys"),
                    };
                    let own_tag = if !prof.is_admin
                        && (prof.can_issue_keys || prof.permissions.can_issue_keys)
                    {
                        " · app keys"
                    } else {
                        ""
                    };
                    let label = format!("{}  [{} · {}{}]", prof.name, role_lbl, key_tag, own_tag);

                    let btn_gap = 6.0 * u;
                    let regen_w = 76.0 * u;
                    let edit_w = 50.0 * u;
                    let del_w = 58.0 * u;
                    let has_del = !prof.is_admin;
                    let total_btns_w = if has_regen { regen_w + btn_gap } else { 0.0 }
                        + edit_w
                        + if has_del { btn_gap + del_w } else { 0.0 };

                    let (label_max_w, label_y, mut bx, by, bh) = if narrow_prof {
                        (
                            r.w - 24.0 * u,
                            r.y + 22.0 * u,
                            r.x + 10.0 * u,
                            r.y + 34.0 * u,
                            r.h - 40.0 * u,
                        )
                    } else {
                        (
                            (r.w - total_btns_w - 26.0 * u).max(60.0 * u),
                            r.y + r.h * 0.5 + 4.0 * u,
                            r.x + r.w - 8.0 * u - total_btns_w,
                            r.y + 5.0 * u,
                            r.h - 10.0 * u,
                        )
                    };

                    let fit = text.fit(&label, 12.5 * u, Face::Bold, label_max_w);
                    text.draw(
                        canvas,
                        (r.x + 12.0 * u, label_y),
                        &fit,
                        12.5 * u,
                        Face::Bold,
                        c.text,
                    );

                    // 1. Direct "Regen Key" button (revokes & regenerates this profile's primary login key)
                    if has_regen {
                        let regen_r = Rect::new(bx, by, regen_w, bh);
                        canvas.rounded(regen_r, 6.0 * u, c.accent);
                        draw_focus(canvas, regen_r, 6.0 * u, rk_focused);
                        text.draw_centred(
                            canvas,
                            (regen_r.x + regen_r.w * 0.5, regen_r.y + regen_r.h * 0.5 + 4.0 * u),
                            crate::i18n::t("settings.server.regen_key"),
                            11.5 * u,
                            Face::Bold,
                            c.on_accent,
                        );
                        self.hits.push((regen_r, Hit::ServerRegenerateProfileKey(i)));
                        bx += regen_w + btn_gap;
                    }

                    // 2. Direct "Edit" policy button
                    let edit_r = Rect::new(bx, by, edit_w, bh);
                    canvas.rounded(edit_r, 6.0 * u, c.panel);
                    canvas.outline(edit_r, 6.0 * u, 1.0 * u, c.high);
                    draw_focus(canvas, edit_r, 6.0 * u, ed_focused);
                    text.draw_centred(
                        canvas,
                        (edit_r.x + edit_r.w * 0.5, edit_r.y + edit_r.h * 0.5 + 4.0 * u),
                        crate::i18n::t("common.edit"),
                        11.5 * u,
                        Face::Bold,
                        c.text,
                    );
                    self.hits.push((edit_r, Hit::ServerEditProfile(i)));
                    bx += edit_w + btn_gap;

                    // 3. Delete button (non-admin profiles)
                    if has_del {
                        let del = Rect::new(bx, by, del_w, bh);
                        canvas.rounded(del, 6.0 * u, c.panel);
                        canvas.outline(del, 6.0 * u, 1.0 * u, c.high);
                        draw_focus(canvas, del, 6.0 * u, del_focused);
                        text.draw_centred(
                            canvas,
                            (del.x + del.w * 0.5, del.y + del.h * 0.5 + 4.0 * u),
                            crate::i18n::t("common.delete"),
                            11.5 * u,
                            Face::Bold,
                            if del_focused { c.text } else { c.dim },
                        );
                        self.hits.push((del, Hit::ServerDeleteProfile(i)));
                    }

                    py += prof_row_h + 6.0 * u;
                }
            }
            y += prof_h + gap;
        }

        // 4. Keys Card (admin sees Profile Keys & App Keys; non-admin with can_issue_keys sees own App Keys)
        if can_manage_keys {
            let kc = Rect::new(area.x, y, area.w, k_h);
            canvas.rounded(kc, 12.0 * u, c.panel);
            canvas.outline(kc, 12.0 * u, 1.0 * u, c.high);
            let keys_title = if is_admin {
                crate::i18n::t("settings.server.keys_card")
            } else {
                crate::i18n::t("settings.server.my_app_keys")
            };
            let keys_head =
                text.fit(keys_title, 15.0 * u, Face::Bold, kc.w - pad * 2.0 - 150.0 * u);
            text.draw(
                canvas,
                (kc.x + pad, kc.y + 30.0 * u),
                &keys_head,
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let new_k_lbl = crate::i18n::t("settings.server.add_app_key");
            let new_k_w = (text.width(new_k_lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(138.0 * u);
            let new_k = Rect::new(kc.x + kc.w - pad - new_k_w, kc.y + 12.0 * u, new_k_w, 30.0 * u);
            canvas.rounded(new_k, 8.0 * u, c.accent);
            draw_focus(canvas, new_k, 8.0 * u, focused_act == Some(ServerAction::CreateKey));
            text.draw_centred(
                canvas,
                (new_k.x + new_k.w * 0.5, new_k.y + new_k.h * 0.5 + 4.0 * u),
                new_k_lbl,
                12.0 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((new_k, Hit::ServerCreateKey));
            let mut ky = kc.y + 52.0 * u;
            if let Some(secret) = &info.last_created_key {
                let banner = Rect::new(kc.x + pad, ky, kc.w - pad * 2.0, 114.0 * u);
                let mut bg = ok_col;
                bg.3 = 28;
                canvas.rounded(banner, 10.0 * u, bg);
                canvas.outline(banner, 10.0 * u, 1.0 * u, ok_col);

                let qr_payload =
                    info.last_created_qr.as_deref().filter(|s| !s.is_empty()).unwrap_or(secret);
                let qr_box = Rect::new(banner.x + 10.0 * u, banner.y + 9.0 * u, 96.0 * u, 96.0 * u);
                if let Some(qr) = crate::qr::QrCode::encode(qr_payload, crate::qr::Ecc::M) {
                    crate::qr::draw_qr(canvas, qr_box, &qr, 2);
                    self.hits.push((qr_box, Hit::ServerOpenQr));
                }

                let tx = qr_box.x + qr_box.w + 14.0 * u;
                let tw = banner.x + banner.w - tx - 14.0 * u;
                let klabel = info.last_created_key_name.as_deref().unwrap_or("New Device Key");
                let kprof = info.last_created_key_profile.as_deref().unwrap_or("Admin");
                let head = format!("Scan to sign in:  {klabel}  ({kprof})");
                text.draw(
                    canvas,
                    (tx, banner.y + 24.0 * u),
                    &text.fit(&head, 13.0 * u, Face::Bold, tw),
                    13.0 * u,
                    Face::Bold,
                    ok_col,
                );
                let key_msg = text.fit(qr_payload, 11.0 * u, Face::Mono, tw);
                text.draw(
                    canvas,
                    (tx, banner.y + 46.0 * u),
                    &key_msg,
                    11.0 * u,
                    Face::Mono,
                    c.text,
                );
                text.draw(
                    canvas,
                    (tx, banner.y + 64.0 * u),
                    "Shown once. Scan it or keep it now.",
                    11.0 * u,
                    Face::Regular,
                    c.dim,
                );

                let enlarge = Rect::new(tx, banner.y + 76.0 * u, 112.0 * u, 28.0 * u);
                canvas.rounded(enlarge, 6.0 * u, ok_col);
                draw_focus(canvas, enlarge, 6.0 * u, focused_act == Some(ServerAction::OpenQr));
                text.draw_centred(
                    canvas,
                    (enlarge.x + enlarge.w * 0.5, enlarge.y + enlarge.h * 0.5 + 4.0 * u),
                    crate::i18n::t("settings.server.enlarge_qr"),
                    11.5 * u,
                    Face::Bold,
                    on_ok,
                );
                self.hits.push((enlarge, Hit::ServerOpenQr));

                let copy = Rect::new(
                    enlarge.x + enlarge.w + 8.0 * u,
                    banner.y + 76.0 * u,
                    92.0 * u,
                    28.0 * u,
                );
                canvas.rounded(copy, 6.0 * u, c.panel);
                canvas.outline(copy, 6.0 * u, 1.0 * u, ok_col);
                draw_focus(canvas, copy, 6.0 * u, focused_act == Some(ServerAction::CopyQr));
                text.draw_centred(
                    canvas,
                    (copy.x + copy.w * 0.5, copy.y + copy.h * 0.5 + 4.0 * u),
                    crate::i18n::t("common.copy"),
                    11.5 * u,
                    Face::Bold,
                    c.text,
                );
                self.hits.push((copy, Hit::ServerCopyQr));

                let dismiss =
                    Rect::new(copy.x + copy.w + 8.0 * u, banner.y + 76.0 * u, 88.0 * u, 28.0 * u);
                canvas.rounded(dismiss, 6.0 * u, c.panel);
                let dismiss_focused = focused_act == Some(ServerAction::DismissKey);
                draw_focus(canvas, dismiss, 6.0 * u, dismiss_focused);
                text.draw_centred(
                    canvas,
                    (dismiss.x + dismiss.w * 0.5, dismiss.y + dismiss.h * 0.5 + 4.0 * u),
                    crate::i18n::t("common.dismiss"),
                    11.5 * u,
                    Face::Bold,
                    if dismiss_focused { c.text } else { c.dim },
                );
                self.hits.push((dismiss, Hit::ServerDismissKey));

                ky += qr_banner_h;
            }
            if visible_keys.is_empty() {
                text.draw(
                    canvas,
                    (kc.x + pad, ky + 20.0 * u),
                    if is_admin {
                        "No profile or app keys created yet."
                    } else {
                        "No app keys created yet."
                    },
                    12.5 * u,
                    Face::Regular,
                    c.dim,
                );
            } else {
                for (i, k) in visible_keys {
                    let r = Rect::new(kc.x + pad, ky, kc.w - pad * 2.0, row_h);
                    let rv_focused = focused_act == Some(ServerAction::RevokeKey(i));
                    canvas.rounded(r, 8.0 * u, if rv_focused { c.high } else { c.raised });
                    if rv_focused {
                        canvas.outline(r, 8.0 * u, 1.2 * u, c.accent);
                    }
                    let prof = if k.profile.is_empty() { "Admin" } else { &k.profile };
                    let kind = if k.is_profile_key { "Profile Key" } else { "App Key" };
                    let scope = k.permissions.summary();
                    let state_tag = if k.state == "expired" { " · EXPIRED" } else { "" };
                    let label = format!(
                        "{}  [{} · {} · {}]  ({}){}",
                        k.name, kind, prof, scope, k.prefix, state_tag
                    );
                    let fit = text.fit(&label, 12.0 * u, Face::Mono, r.w - 102.0 * u);
                    text.draw(
                        canvas,
                        (r.x + 12.0 * u, r.y + r.h * 0.5 + 4.0 * u),
                        &fit,
                        12.0 * u,
                        Face::Mono,
                        if k.state == "expired" { warn_col } else { c.text },
                    );
                    let rv =
                        Rect::new(r.x + r.w - 82.0 * u, r.y + 5.0 * u, 74.0 * u, r.h - 10.0 * u);
                    canvas.rounded(rv, 6.0 * u, c.panel);
                    draw_focus(canvas, rv, 6.0 * u, rv_focused);
                    text.draw_centred(
                        canvas,
                        (rv.x + rv.w * 0.5, rv.y + rv.h * 0.5 + 4.0 * u),
                        crate::i18n::t("settings.server.revoke"),
                        11.5 * u,
                        Face::Bold,
                        if rv_focused { c.text } else { c.dim },
                    );
                    self.hits.push((rv, Hit::ServerRevokeKey(i)));
                    ky += row_h + 6.0 * u;
                }
            }
            y += k_h + gap;
        }

        // 5. Read-Only ROM Folders Card (admin only)
        if connected && is_admin {
            let fc = Rect::new(area.x, y, area.w, f_h);
            canvas.rounded(fc, 12.0 * u, c.panel);
            canvas.outline(fc, 12.0 * u, 1.0 * u, c.high);
            text.draw(
                canvas,
                (fc.x + pad, fc.y + 30.0 * u),
                "Read-Only ROM Folders",
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let rescan_r =
                Rect::new(fc.x + fc.w - pad - 104.0 * u, fc.y + 12.0 * u, 104.0 * u, 30.0 * u);
            canvas.rounded(rescan_r, 8.0 * u, c.accent);
            draw_focus(canvas, rescan_r, 8.0 * u, focused_act == Some(ServerAction::Rescan));
            let rescan_lbl = if matches!(
                setup.facts.rescan_notice,
                Some(crate::meta_ui::RescanNotice::Running { .. })
            ) {
                crate::i18n::t("meta.scan.scanning")
            } else {
                crate::i18n::t("settings.library.rescan_library")
            };
            text.draw_centred(
                canvas,
                (rescan_r.x + rescan_r.w * 0.5, rescan_r.y + rescan_r.h * 0.5 + 4.0 * u),
                rescan_lbl,
                12.0 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((rescan_r, Hit::ServerRescan));
            let add_f_lbl = crate::i18n::t("settings.server.add_folder");
            let add_f_w = (text.width(add_f_lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(106.0 * u);
            let add_f =
                Rect::new(rescan_r.x - add_f_w - 8.0 * u, fc.y + 12.0 * u, add_f_w, 30.0 * u);
            canvas.rounded(add_f, 8.0 * u, c.raised);
            canvas.outline(add_f, 8.0 * u, 1.0 * u, c.high);
            draw_focus(canvas, add_f, 8.0 * u, focused_act == Some(ServerAction::AddFolder));
            text.draw_centred(
                canvas,
                (add_f.x + add_f.w * 0.5, add_f.y + add_f.h * 0.5 + 4.0 * u),
                add_f_lbl,
                12.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((add_f, Hit::ServerAddFolder));

            let mut fy = fc.y + 52.0 * u;
            if info.folders.is_empty() {
                text.draw(
                    canvas,
                    (fc.x + pad, fy + 20.0 * u),
                    "No ROM folders configured yet.",
                    12.5 * u,
                    Face::Regular,
                    c.dim,
                );
            } else {
                for (i, folder) in info.folders.iter().enumerate() {
                    let r = Rect::new(fc.x + pad, fy, fc.w - pad * 2.0, row_h);
                    let rm_focused = focused_act == Some(ServerAction::RemoveFolder(i));
                    canvas.rounded(r, 8.0 * u, if rm_focused { c.high } else { c.raised });
                    if rm_focused {
                        canvas.outline(r, 8.0 * u, 1.2 * u, c.accent);
                    }
                    let fit = text.fit(folder, 12.5 * u, Face::Mono, r.w - 102.0 * u);
                    text.draw(
                        canvas,
                        (r.x + 12.0 * u, r.y + r.h * 0.5 + 4.0 * u),
                        &fit,
                        12.5 * u,
                        Face::Mono,
                        c.text,
                    );
                    let rm =
                        Rect::new(r.x + r.w - 82.0 * u, r.y + 5.0 * u, 74.0 * u, r.h - 10.0 * u);
                    canvas.rounded(rm, 6.0 * u, c.panel);
                    draw_focus(canvas, rm, 6.0 * u, rm_focused);
                    text.draw_centred(
                        canvas,
                        (rm.x + rm.w * 0.5, rm.y + rm.h * 0.5 + 4.0 * u),
                        crate::i18n::t("common.remove"),
                        11.5 * u,
                        Face::Bold,
                        if rm_focused { c.text } else { c.dim },
                    );
                    self.hits.push((rm, Hit::ServerRemoveFolder(i)));
                    fy += row_h + 6.0 * u;
                }
            }
            y += f_h + gap;
        }

        // 6. Metadata & Artwork Scraper Card (admin only)
        if connected && is_admin {
            let sc = Rect::new(area.x, y, area.w, sc_h);
            canvas.rounded(sc, 12.0 * u, c.panel);
            canvas.outline(sc, 12.0 * u, 1.0 * u, c.high);
            text.draw(
                canvas,
                (sc.x + pad, sc.y + 30.0 * u),
                "Metadata & Artwork Scraper",
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let scrape_txt = info.scrape_status.clone().unwrap_or_else(|| {
                format!(
                    "IGDB: {}   |   SteamGridDB: {}   |   REG-Vault: built-in",
                    if info.has_igdb { "configured" } else { "not set" },
                    if info.has_sgdb { "configured" } else { "not set" },
                )
            });
            let sfit = text.fit(&scrape_txt, 12.5 * u, Face::Regular, sc.w - pad * 2.0 - 270.0 * u);
            text.draw(
                canvas,
                (sc.x + pad, sc.y + 58.0 * u),
                &sfit,
                12.5 * u,
                Face::Regular,
                if info.scrape_status.is_some() { warn_col } else { c.dim },
            );
            let scrape_lbl = crate::i18n::t("settings.server.scrape_missing");
            let scrape_w = (text.width(scrape_lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(132.0 * u);
            let scrape_btn =
                Rect::new(sc.x + sc.w - pad - scrape_w, sc.y + 24.0 * u, scrape_w, 34.0 * u);
            canvas.rounded(scrape_btn, 8.0 * u, c.accent);
            draw_focus(
                canvas,
                scrape_btn,
                8.0 * u,
                focused_act == Some(ServerAction::ScrapeMissing),
            );
            text.draw_centred(
                canvas,
                (scrape_btn.x + scrape_btn.w * 0.5, scrape_btn.y + scrape_btn.h * 0.5 + 4.5 * u),
                scrape_lbl,
                12.0 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((scrape_btn, Hit::ServerScrapeMissing));
            let meta_btn =
                Rect::new(scrape_btn.x - 130.0 * u, sc.y + 24.0 * u, 120.0 * u, 34.0 * u);
            canvas.rounded(meta_btn, 8.0 * u, c.raised);
            canvas.outline(meta_btn, 8.0 * u, 1.0 * u, c.high);
            draw_focus(canvas, meta_btn, 8.0 * u, focused_act == Some(ServerAction::OpenMetadata));
            text.draw_centred(
                canvas,
                (meta_btn.x + meta_btn.w * 0.5, meta_btn.y + meta_btn.h * 0.5 + 4.5 * u),
                "Providers",
                12.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((meta_btn, Hit::ServerOpenMetadata));
            y += sc_h + gap;
        }

        // 7. Local Server Cache Card (always shown on native or whenever cache is non-empty so
        //    disconnected players can inspect and clean up cached server ROMs, cores, and art)
        if show_cache {
            let cc = Rect::new(area.x, y, area.w, cache_h);
            canvas.rounded(cc, 12.0 * u, c.panel);
            canvas.outline(cc, 12.0 * u, 1.0 * u, c.high);
            let title_room = (cc.w - pad * 2.0 - 134.0 * u).max(80.0 * u);
            let title_raw = if title_room >= 290.0 * u {
                crate::i18n::t("settings.server.local_cache_full")
            } else {
                crate::i18n::t("settings.server.local_cache")
            };
            let title_fit = text.fit(title_raw, 15.0 * u, Face::Bold, title_room);
            text.draw(
                canvas,
                (cc.x + pad, cc.y + 30.0 * u),
                &title_fit,
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let fmt = crate::saves::format_bytes;
            let cache_txt = if info.cache_entries == 0 && info.cache_bytes == 0 {
                crate::i18n::t("settings.server.cache_empty").into()
            } else {
                format!(
                    "{} items  ({})   |   ROMs: {}   |   Cores: {}   |   Art: {}",
                    crate::library::format_count(info.cache_entries),
                    fmt(info.cache_bytes),
                    fmt(info.cache_roms_bytes),
                    fmt(info.cache_cores_bytes),
                    fmt(info.cache_art_bytes),
                )
            };
            let cfit = text.fit(&cache_txt, 12.0 * u, Face::Regular, cc.w - pad * 2.0 - 134.0 * u);
            text.draw(canvas, (cc.x + pad, cc.y + 58.0 * u), &cfit, 12.0 * u, Face::Regular, c.dim);
            let clr_lbl = crate::i18n::t("settings.server.clear_cache");
            let clr_w = (text.width(clr_lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(116.0 * u);
            let clr_btn = Rect::new(cc.x + cc.w - pad - clr_w, cc.y + 24.0 * u, clr_w, 34.0 * u);
            canvas.rounded(clr_btn, 8.0 * u, c.raised);
            canvas.outline(clr_btn, 8.0 * u, 1.0 * u, c.high);
            draw_focus(canvas, clr_btn, 8.0 * u, focused_act == Some(ServerAction::ClearCache));
            text.draw_centred(
                canvas,
                (clr_btn.x + clr_btn.w * 0.5, clr_btn.y + clr_btn.h * 0.5 + 4.5 * u),
                clr_lbl,
                12.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((clr_btn, Hit::ServerClearCache));
            y += cache_h + gap;
        }

        // 7b. Live Rooms Card (when multiplayer is enabled)
        if connected && info.permissions.allow_multiplayer {
            let rc = Rect::new(area.x, y, area.w, rooms_h);
            canvas.rounded(rc, 12.0 * u, c.panel);
            canvas.outline(rc, 12.0 * u, 1.0 * u, c.high);
            let open = Rect::new(rc.x + rc.w - pad - 96.0 * u, rc.y + 24.0 * u, 96.0 * u, 36.0 * u);
            let room = open.x - rc.x - pad - 12.0 * u;
            let at = (rc.x + pad, rc.y + 34.0 * u);
            text.draw(
                canvas,
                at,
                crate::i18n::t("settings.server.live_rooms"),
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let says = match setup.live_rooms {
                0 => crate::i18n::t("settings.server.nobody_playing").to_owned(),
                1 => crate::i18n::t("home.one_live").to_owned(),
                n => crate::i18n::tf("home.n_live", &[("n", &n.to_string())]),
            };
            let says = text.fit(&says, 12.5 * u, Face::Regular, room);
            let at = (rc.x + pad, rc.y + 56.0 * u);
            text.draw(canvas, at, &says, 12.5 * u, Face::Regular, c.dim);
            canvas.rounded(open, 8.0 * u, c.raised);
            canvas.outline(open, 8.0 * u, 1.0 * u, c.high);
            draw_focus(canvas, open, 8.0 * u, focused_act == Some(ServerAction::LiveRooms));
            let at = (open.x + open.w * 0.5, open.y + open.h * 0.5 + 4.5 * u);
            text.draw_centred(
                canvas,
                at,
                crate::i18n::t("common.open"),
                12.5 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((open, Hit::LiveRooms));
            y += rooms_h + gap;
        }

        // 8. Sign-in & Reverse Proxy Card (admin only)
        if connected && is_admin {
            let sc = Rect::new(area.x, y, area.w, signin_h);
            canvas.rounded(sc, 12.0 * u, c.panel);
            canvas.outline(sc, 12.0 * u, 1.0 * u, c.high);
            text.draw(
                canvas,
                (sc.x + pad, sc.y + 30.0 * u),
                "Sign-in  (OIDC & Reverse Proxy)",
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let mut bx = sc.x + sc.w - pad;
            let btn = |canvas: &mut Canvas<'_>,
                       text: &mut Text,
                       bx: &mut f32,
                       y: f32,
                       w: f32,
                       label: &str,
                       focused: bool| {
                *bx -= w;
                let r = Rect::new(*bx, y, w, 28.0 * u);
                *bx -= 6.0 * u;
                canvas.rounded(r, 7.0 * u, c.raised);
                canvas.outline(r, 7.0 * u, 1.0 * u, c.high);
                draw_focus(canvas, r, 7.0 * u, focused);
                text.draw_centred(
                    canvas,
                    (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.0 * u),
                    label,
                    11.0 * u,
                    Face::Bold,
                    c.text,
                );
                r
            };
            let ref_btn = btn(
                canvas,
                text,
                &mut bx,
                sc.y + 14.0 * u,
                76.0 * u,
                "Refresh",
                focused_act == Some(ServerAction::RefreshSignIn),
            );
            self.hits.push((ref_btn, Hit::ServerRefreshSignIn));
            if let Some(si) = &info.signin {
                let tp_btn = btn(
                    canvas,
                    text,
                    &mut bx,
                    sc.y + 14.0 * u,
                    86.0 * u,
                    "Test Proxy",
                    focused_act == Some(ServerAction::TestProxy),
                );
                self.hits.push((tp_btn, Hit::ServerTestSignIn("proxy")));
                let to_btn = btn(
                    canvas,
                    text,
                    &mut bx,
                    sc.y + 14.0 * u,
                    82.0 * u,
                    "Test OIDC",
                    focused_act == Some(ServerAction::TestOidc),
                );
                self.hits.push((to_btn, Hit::ServerTestSignIn("oidc")));

                let mut sy = sc.y + 58.0 * u;
                let diag = [
                    format!(
                        "Reaching this server: peer={} ({})  client={}  https={}",
                        if si.peer.is_empty() { "-" } else { &si.peer },
                        if si.trusted { "trusted" } else { "untrusted" },
                        if si.client.is_empty() { "-" } else { &si.client },
                        if si.https { "yes" } else { "no" },
                    ),
                    format!(
                        "Public URL: {}   |   Trusted proxies: {}",
                        if si.public_url.is_empty() { "-" } else { &si.public_url },
                        if si.trusted_proxies.is_empty() { "none" } else { &si.trusted_proxies },
                    ),
                    format!(
                        "Server key sign-in: {}   |   Admins from provider: {}   |   Proxy check: {}{}",
                        if si.root_sign_in { "on" } else { "off (env)" },
                        if si.admins_from_provider { "yes" } else { "no" },
                        si.proxy_state,
                        if si.proxy_unchecked { " (unchecked)" } else { "" },
                    ),
                    format!("OIDC redirect: {}", si.oidc_redirect),
                    format!("Proxy check URL: {}", si.proxy_check_url),
                    si.status.clone().unwrap_or_else(|| si.proxy_detail.clone()),
                ];
                for line in &diag {
                    let fit = text.fit(line, 11.5 * u, Face::Regular, sc.w - pad * 2.0);
                    text.draw(canvas, (sc.x + pad, sy), &fit, 11.5 * u, Face::Regular, c.dim);
                    sy += 20.0 * u;
                }

                sy += 6.0 * u;
                text.draw(
                    canvas,
                    (sc.x + pad, sy + 10.0 * u),
                    "SETTINGS",
                    11.0 * u,
                    Face::Bold,
                    c.dim,
                );
                sy += 20.0 * u;
                for (s_idx, item) in si.settings.iter().enumerate() {
                    let row = Rect::new(sc.x + pad, sy, sc.w - pad * 2.0, row_h);
                    let row_focused = focused_act == Some(ServerAction::ToggleSignIn(s_idx))
                        || focused_act == Some(ServerAction::EditSignIn(s_idx));
                    canvas.rounded(row, 8.0 * u, if row_focused { c.high } else { c.raised });
                    if row_focused {
                        canvas.outline(row, 8.0 * u, 1.2 * u, c.accent);
                    }
                    let src_tag = if item.from == "page" { "page" } else { "env" };
                    let shown = if item.value.is_empty() { "-" } else { &item.value };
                    let line = format!("{}: {}  [{}]", item.label, shown, src_tag);
                    let fit = text.fit(&line, 11.5 * u, Face::Regular, row.w - 92.0 * u);
                    text.draw(
                        canvas,
                        (row.x + 10.0 * u, row.y + row.h * 0.5 + 4.0 * u),
                        &fit,
                        11.5 * u,
                        Face::Regular,
                        c.text,
                    );
                    if item.writable {
                        let act_btn = Rect::new(
                            row.x + row.w - 76.0 * u,
                            row.y + 4.0 * u,
                            70.0 * u,
                            row.h - 8.0 * u,
                        );
                        canvas.rounded(act_btn, 6.0 * u, c.panel);
                        canvas.outline(act_btn, 6.0 * u, 1.0 * u, c.high);
                        draw_focus(canvas, act_btn, 6.0 * u, row_focused);
                        let lbl = if item.is_bool {
                            if item.bool_val { "Turn Off" } else { "Turn On" }
                        } else {
                            "Edit"
                        };
                        text.draw_centred(
                            canvas,
                            (act_btn.x + act_btn.w * 0.5, act_btn.y + act_btn.h * 0.5 + 3.5 * u),
                            lbl,
                            10.5 * u,
                            Face::Bold,
                            c.text,
                        );
                        if item.is_bool {
                            self.hits.push((act_btn, Hit::ServerToggleSignIn(s_idx)));
                        } else {
                            self.hits.push((act_btn, Hit::ServerEditSignIn(s_idx)));
                        }
                    }
                    sy += row_h + 4.0 * u;
                }

                // Default policy row for newly auto-created external-auth users
                {
                    let row = Rect::new(sc.x + pad, sy, sc.w - pad * 2.0, row_h);
                    let row_focused = focused_act == Some(ServerAction::EditNewUserPolicy);
                    canvas.rounded(row, 8.0 * u, if row_focused { c.high } else { c.raised });
                    if row_focused {
                        canvas.outline(row, 8.0 * u, 1.2 * u, c.accent);
                    }
                    let src_tag = if si.new_user_policy_from == "page" { "page" } else { "env" };
                    let summary = crate::signin::policy_summary(&si.new_user_policy);
                    let line = format!("New User Default Policy: {summary}  [{src_tag}]");
                    let fit = text.fit(&line, 11.5 * u, Face::Regular, row.w - 92.0 * u);
                    text.draw(
                        canvas,
                        (row.x + 10.0 * u, row.y + row.h * 0.5 + 4.0 * u),
                        &fit,
                        11.5 * u,
                        Face::Regular,
                        c.text,
                    );
                    let act_btn = Rect::new(
                        row.x + row.w - 76.0 * u,
                        row.y + 4.0 * u,
                        70.0 * u,
                        row.h - 8.0 * u,
                    );
                    canvas.rounded(act_btn, 6.0 * u, c.panel);
                    canvas.outline(act_btn, 6.0 * u, 1.0 * u, c.high);
                    draw_focus(canvas, act_btn, 6.0 * u, row_focused);
                    text.draw_centred(
                        canvas,
                        (act_btn.x + act_btn.w * 0.5, act_btn.y + act_btn.h * 0.5 + 3.5 * u),
                        "Edit",
                        10.5 * u,
                        Face::Bold,
                        c.text,
                    );
                    self.hits.push((act_btn, Hit::ServerEditNewUserPolicy));
                    sy += row_h + 4.0 * u;
                }

                sy += 6.0 * u;
                text.draw(
                    canvas,
                    (sc.x + pad, sy + 10.0 * u),
                    "LOGINS",
                    11.0 * u,
                    Face::Bold,
                    c.dim,
                );
                sy += 20.0 * u;
                if si.logins.is_empty() {
                    text.draw(
                        canvas,
                        (sc.x + pad, sy + 22.0 * u),
                        "No provider or proxy logins yet.",
                        11.5 * u,
                        Face::Regular,
                        c.dim,
                    );
                } else {
                    for (idx, login) in si.logins.iter().enumerate() {
                        let row = Rect::new(sc.x + pad, sy, sc.w - pad * 2.0, login_row_h);
                        let dis_foc = focused_act
                            == Some(ServerAction::PatchProfile { index: idx, action: "disable" });
                        let adm_foc = focused_act
                            == Some(ServerAction::PatchProfile { index: idx, action: "admin" });
                        let ed_foc = focused_act == Some(ServerAction::EditLoginProfile(idx));
                        let unb_foc = focused_act
                            == Some(ServerAction::PatchProfile { index: idx, action: "unbind" });
                        let app_foc = focused_act
                            == Some(ServerAction::PatchProfile { index: idx, action: "approve" });
                        let row_focused = dis_foc || adm_foc || ed_foc || unb_foc || app_foc;
                        canvas.rounded(row, 8.0 * u, if row_focused { c.high } else { c.raised });
                        if row_focused {
                            canvas.outline(row, 8.0 * u, 1.2 * u, c.accent);
                        }
                        let mut tags = Vec::new();
                        if !login.via.is_empty() {
                            tags.push(login.via.as_str());
                        }
                        if login.bound {
                            tags.push("bound");
                        }
                        if login.held {
                            tags.push("held");
                        }
                        if login.disabled {
                            tags.push("disabled");
                        }
                        if login.is_admin || login.provider_admin {
                            tags.push("admin");
                        } else if login.role == crate::access::AccessRole::Kids {
                            tags.push("kids");
                        }
                        let desc = if tags.is_empty() {
                            login.login.clone()
                        } else {
                            format!("{}  ({})", login.login, tags.join(", "))
                        };
                        let (desc_w, desc_y, btn_y) = if narrow_login {
                            (row.w - 20.0 * u, row.y + 20.0 * u, row.y + row.h - 32.0 * u)
                        } else {
                            (row.w - 332.0 * u, row.y + row.h * 0.5 + 4.0 * u, row.y + 4.0 * u)
                        };
                        let fit = text.fit(&desc, 11.5 * u, Face::Regular, desc_w.max(60.0 * u));
                        text.draw(
                            canvas,
                            (row.x + 10.0 * u, desc_y),
                            &fit,
                            11.5 * u,
                            Face::Regular,
                            c.text,
                        );
                        let mut lx = row.x + row.w - 6.0 * u;
                        let dis_lbl = if login.disabled { "Enable" } else { "Disable" };
                        let db = btn(canvas, text, &mut lx, btn_y, 60.0 * u, dis_lbl, dis_foc);
                        self.hits
                            .push((db, Hit::ServerPatchProfile { index: idx, action: "disable" }));
                        let ab = btn(canvas, text, &mut lx, btn_y, 56.0 * u, "Admin", adm_foc);
                        self.hits
                            .push((ab, Hit::ServerPatchProfile { index: idx, action: "admin" }));
                        let eb = btn(canvas, text, &mut lx, btn_y, 48.0 * u, "Edit", ed_foc);
                        self.hits.push((eb, Hit::ServerEditLoginProfile(idx)));
                        if login.bound {
                            let ub = btn(canvas, text, &mut lx, btn_y, 58.0 * u, "Unbind", unb_foc);
                            self.hits.push((
                                ub,
                                Hit::ServerPatchProfile { index: idx, action: "unbind" },
                            ));
                        }
                        if login.held {
                            let ap =
                                btn(canvas, text, &mut lx, btn_y, 64.0 * u, "Approve", app_foc);
                            self.hits.push((
                                ap,
                                Hit::ServerPatchProfile { index: idx, action: "approve" },
                            ));
                        }
                        sy += login_row_h + 4.0 * u;
                    }
                }
            } else {
                text.draw(
                    canvas,
                    (sc.x + pad, sc.y + 58.0 * u),
                    "Select Refresh to load sign-in settings, arrival diagnostics, and logins.",
                    12.0 * u,
                    Face::Regular,
                    c.dim,
                );
            }
        }

        canvas.pop_clip();
        let top = area.y;
        let bot = area.y + area.h;
        let mut idx = hits_start;
        while idx < self.hits.len() {
            let r = &mut self.hits[idx].0;
            if touch && r.h < 44.0 * u {
                // A finger needs more than the button shows.
                r.y -= (44.0 * u - r.h) * 0.5;
                r.h = 44.0 * u;
            }
            let y0 = r.y.max(top);
            let y1 = (r.y + r.h).min(bot);
            if y1 <= y0 {
                self.hits.remove(idx);
            } else {
                r.y = y0;
                r.h = y1 - y0;
                idx += 1;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_server_pair_modal(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        size: (f32, f32),
        setup: &Setup,
        pair: &crate::setup::ServerPairPrompt,
    ) {
        self.hits.clear();
        let c = &theme.colours;
        let (w, h) = size;
        let vp = Rect::new(0.0, 0.0, w, h);
        canvas.fill(vp, Rgba(c.background.0, c.background.1, c.background.2, 224));
        self.hits.push((vp, Hit::Outside));

        let mw = (w - 28.0 * u).min(560.0 * u).max(280.0 * u);
        let pad = 20.0 * u;
        let inner_w = mw - pad * 2.0;
        let gap = 10.0 * u;
        let btn_h = if self.display.touch { 44.0 * u } else { 38.0 * u };

        let mut btn_labels: Vec<(&str, Hit, usize, bool)> = vec![
            (crate::i18n::t("common.paste"), Hit::ServerPairPaste, 0, false),
            (crate::i18n::t("common.cancel"), Hit::ServerPairCancel, 1, false),
            (
                if pair.busy {
                    crate::i18n::t("settings.server.signing_in")
                } else {
                    crate::i18n::t("settings.server.sign_in")
                },
                Hit::ServerPairSubmit,
                2,
                true,
            ),
        ];
        if setup.facts.android {
            btn_labels.insert(
                1,
                (crate::i18n::t("settings.server.scan_qr"), Hit::ServerPairScanQr, 3, false),
            );
        }
        let widths: Vec<f32> = btn_labels
            .iter()
            .map(|(lbl, _, _, _)| (text.width(lbl, 13.0 * u, Face::Bold) + 28.0 * u).max(84.0 * u))
            .collect();
        let left_count = if setup.facts.android { 2 } else { 1 };
        let (_, buttons_top_rel) =
            crate::style::dialog_buttons(&widths, left_count, (0.0, inner_w), 0.0, btn_h, gap);
        let buttons_h = -buttons_top_rel;

        let sub = "Enter your server address and server key (efr_... or efk_...), or paste a pairing link.";
        let sub_lines = text.wrap(sub, 12.5 * u, Face::Regular, inner_w, 2);
        let status_h = 34.0 * u;
        let mh = (pad
            + 30.0 * u
            + sub_lines.len() as f32 * 18.0 * u
            + 12.0 * u
            + 20.0 * u
            + 40.0 * u
            + 14.0 * u
            + 20.0 * u
            + 40.0 * u
            + 12.0 * u
            + status_h
            + 14.0 * u
            + buttons_h
            + pad)
            .min(h - 24.0 * u);

        let card = Rect::new((w - mw) * 0.5, (h - mh) * 0.45, mw, mh);
        canvas.rounded(card, 16.0 * u, c.panel);
        canvas.outline(card, 16.0 * u, 1.5 * u, c.accent);
        self.hits.push((card, Hit::Panel));

        let x = card.x + pad;
        let mut y = card.y + pad;
        text.draw(
            canvas,
            (x, y + 18.0 * u),
            &text.fit(
                crate::i18n::t("settings.server.modal_connect_title"),
                18.0 * u,
                Face::Bold,
                inner_w,
            ),
            18.0 * u,
            Face::Bold,
            c.text,
        );
        y += 30.0 * u;
        for line in &sub_lines {
            text.draw(canvas, (x, y + 12.0 * u), line, 12.5 * u, Face::Regular, c.dim);
            y += 18.0 * u;
        }
        y += 12.0 * u;

        // 1. Server Address input
        text.draw(
            canvas,
            (x, y + 12.0 * u),
            "Server Address (optional when key includes @host)",
            12.0 * u,
            Face::Bold,
            c.dim,
        );
        y += 20.0 * u;
        let url_rect = Rect::new(x, y, inner_w, 40.0 * u);
        let url_focused = !pair.busy && pair.field == Some(crate::setup::ServerPairField::Url);
        crate::draw::draw_text_input(
            canvas,
            text,
            url_rect,
            u,
            &pair.url,
            "http://192.168.1.50:8080",
            url_focused,
            13.5 * u,
            c,
        );
        self.hits.push((url_rect, Hit::ServerPairField(crate::setup::ServerPairField::Url)));
        y += 54.0 * u;

        // 2. Server Key input + Show/Hide toggle
        text.draw(
            canvas,
            (x, y + 12.0 * u),
            crate::i18n::t("settings.server.server_key"),
            12.0 * u,
            Face::Bold,
            c.dim,
        );
        y += 20.0 * u;
        let reveal_w = 68.0 * u;
        let key_rect = Rect::new(x, y, (inner_w - reveal_w - 8.0 * u).max(120.0 * u), 40.0 * u);
        let key_focused = !pair.busy && pair.field == Some(crate::setup::ServerPairField::Key);
        let shown_key: String = if pair.reveal_key || pair.key.is_empty() {
            pair.key.clone()
        } else {
            "\u{2022}".repeat(pair.key.chars().count().min(48))
        };
        crate::draw::draw_text_input(
            canvas,
            text,
            key_rect,
            u,
            &shown_key,
            "efr_... or efk_...@host",
            key_focused,
            13.5 * u,
            c,
        );
        self.hits.push((key_rect, Hit::ServerPairField(crate::setup::ServerPairField::Key)));

        let rev_rect = Rect::new(key_rect.x + key_rect.w + 8.0 * u, y, reveal_w, 40.0 * u);
        canvas.rounded(rev_rect, 8.0 * u, c.raised);
        canvas.outline(rev_rect, 8.0 * u, 1.0 * u, c.high);
        text.draw_centred(
            canvas,
            (rev_rect.x + rev_rect.w * 0.5, rev_rect.y + rev_rect.h * 0.5 + 4.5 * u),
            if pair.reveal_key {
                crate::i18n::t("common.hide")
            } else {
                crate::i18n::t("common.show")
            },
            12.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((rev_rect, Hit::ServerPairReveal));
        y += 52.0 * u;

        // 3. Loading spinner / status / inline error line
        if pair.busy {
            let spinner_r = 10.0 * u;
            crate::style::draw_spinner(
                canvas,
                (x + spinner_r + 2.0 * u, y + status_h * 0.5),
                spinner_r,
                pair.elapsed_secs(),
                c.accent,
            );
            let msg = pair.status.as_deref().unwrap_or("Signing in with server key...");
            let fit = text.fit(msg, 13.0 * u, Face::Bold, inner_w - spinner_r * 2.0 - 16.0 * u);
            text.draw(
                canvas,
                (x + spinner_r * 2.0 + 12.0 * u, y + status_h * 0.5 + 4.5 * u),
                &fit,
                13.0 * u,
                Face::Bold,
                c.accent,
            );
        } else if let Some(err) = &pair.error {
            let fit = text.fit(err, 12.5 * u, Face::Bold, inner_w);
            text.draw(
                canvas,
                (x, y + status_h * 0.5 + 4.0 * u),
                &fit,
                12.5 * u,
                Face::Bold,
                c.danger,
            );
        } else {
            let hint = "Type manually or press Paste · Enter signs in · Esc cancels";
            let fit = text.fit(hint, 12.0 * u, Face::Regular, inner_w);
            text.draw(
                canvas,
                (x, y + status_h * 0.5 + 4.0 * u),
                &fit,
                12.0 * u,
                Face::Regular,
                c.dim,
            );
        }

        // 4. Bottom action buttons
        let (places, _) = crate::style::dialog_buttons(
            &widths,
            left_count,
            (x, inner_w),
            card.y + card.h - pad,
            btn_h,
            gap,
        );
        for (rect, (label, hit, btn_idx, primary)) in places.into_iter().zip(btn_labels) {
            let focused = !pair.busy && pair.field.is_none() && pair.button == btn_idx;
            let fill = if (primary && !pair.busy) || focused { c.accent } else { c.raised };
            let fg = if fill == c.accent { c.on_accent } else { c.text };
            canvas.rounded(rect, 9.0 * u, fill);
            if focused {
                canvas.outline(rect, 9.0 * u, 2.0 * u, c.text);
            } else if !primary {
                canvas.outline(rect, 9.0 * u, 1.0 * u, c.high);
            }
            text.draw_centred(
                canvas,
                (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5 + 4.5 * u),
                label,
                13.0 * u,
                Face::Bold,
                fg,
            );
            if !pair.busy || hit == Hit::ServerPairCancel {
                self.hits.push((rect, hit));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_create_key_modal(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        size: (f32, f32),
        ck: &crate::setup::CreateKeyPrompt,
    ) {
        self.hits.clear();
        let c = &theme.colours;
        let (w, h) = size;
        let vp = Rect::new(0.0, 0.0, w, h);
        canvas.fill(vp, Rgba(c.background.0, c.background.1, c.background.2, 224));
        self.hits.push((vp, Hit::Outside));

        let mw = (w - 28.0 * u).min(580.0 * u).max(280.0 * u);
        let pad = 18.0 * u;
        let inner_w = mw - pad * 2.0;
        let is_kids = ck.role == crate::access::AccessRole::Kids;
        let show_profile_bar = !ck.profile_name.is_empty();

        let mut toggles: Vec<(&str, bool, usize)> = vec![
            ("Stream", ck.allow_stream, 0),
            ("Lib Download", ck.allow_download, 1),
            ("Co-op", ck.allow_multiplayer, 2),
            ("Save Sync", ck.allow_save_sync, 3),
            ("Web", ck.allow_web, 7),
            ("App", ck.allow_app, 8),
        ];
        if !is_kids && ck.policy_cap.as_ref().is_none_or(|cap| cap.can_issue_keys) {
            toggles.push(("Own Keys", ck.can_issue_keys, 6));
        }
        if is_kids {
            toggles.push(("Save States", ck.kids_allow_save_states, 9));
            toggles.push(("Save Delete", ck.kids_allow_save_delete, 10));
            toggles.push(("Edit Kids", ck.kids_allow_favorites_edit, 11));
            toggles.push(("Settings", ck.kids_allow_settings, 12));
        }
        let toggle_widths: Vec<f32> = toggles
            .iter()
            .map(|(lbl, on, _)| {
                let s = format!("{lbl}: {}", if *on { "On" } else { "Off" });
                text.width(&s, 11.5 * u, Face::Bold) + 18.0 * u
            })
            .collect();
        let (_, toggles_h) =
            crate::style::flow(&toggle_widths, (0.0, 0.0), inner_w, 28.0 * u, 6.0 * u);

        let err_h = if ck.error.is_some() { 22.0 * u } else { 0.0 };
        let btn_h = 36.0 * u;
        let content_h = 30.0 * u
            + if show_profile_bar { 38.0 * u } else { 0.0 }
            + 16.0 * u
            + 36.0 * u
            + 10.0 * u
            + 16.0 * u
            + 32.0 * u
            + 10.0 * u
            + 16.0 * u
            + 34.0 * u
            + 10.0 * u
            + toggles_h
            + 10.0 * u
            + err_h
            + btn_h;
        let mh = (pad * 2.0 + content_h).min(h - 20.0 * u);
        let card = Rect::new((w - mw) * 0.5, (h - mh) * 0.5, mw, mh);
        canvas.rounded(card, 16.0 * u, c.panel);
        canvas.outline(card, 16.0 * u, 1.5 * u, c.accent);
        self.hits.push((card, Hit::Panel));

        let x = card.x + pad;
        let mut y = card.y + pad;
        text.draw(
            canvas,
            (x, y + 17.0 * u),
            crate::i18n::t("settings.server.create_key_title"),
            17.5 * u,
            Face::Bold,
            c.text,
        );
        y += 30.0 * u;

        if show_profile_bar {
            let pr = Rect::new(x, y, inner_w, 30.0 * u);
            canvas.rounded(pr, 8.0 * u, c.raised);
            canvas.outline(pr, 8.0 * u, 1.0 * u, c.high);
            let ptxt =
                format!("For profile: {}   (scoped to your profile policy)", ck.profile_name);
            let fit = text.fit(&ptxt, 12.0 * u, Face::Bold, pr.w - 20.0 * u);
            text.draw(
                canvas,
                (pr.x + 10.0 * u, pr.y + pr.h * 0.5 + 4.0 * u),
                &fit,
                12.0 * u,
                Face::Bold,
                c.text,
            );
            y += 38.0 * u;
        }

        // Key label
        text.draw(
            canvas,
            (x, y + 11.0 * u),
            crate::i18n::t("settings.server.key_label"),
            11.5 * u,
            Face::Bold,
            c.dim,
        );
        y += 16.0 * u;
        let name_r = Rect::new(x, y, inner_w, 36.0 * u);
        crate::draw::draw_text_input(
            canvas,
            text,
            name_r,
            u,
            &ck.name,
            "Living Room TV, Kids Tablet, Cabinet...",
            ck.field == Some(crate::setup::CreateKeyField::Name),
            12.5 * u,
            c,
        );
        self.hits.push((name_r, Hit::CreateKeyField(crate::setup::CreateKeyField::Name)));
        y += 46.0 * u;

        // Role selector pills
        text.draw(
            canvas,
            (x, y + 11.0 * u),
            crate::i18n::t("settings.server.role_label"),
            11.5 * u,
            Face::Bold,
            c.dim,
        );
        y += 16.0 * u;
        let role_gap = 8.0 * u;
        let role_n = crate::access::AccessRole::ALL.len() as f32;
        let role_w = (inner_w - role_gap * (role_n - 1.0)) / role_n;
        for (i, role) in crate::access::AccessRole::ALL.into_iter().enumerate() {
            let r = Rect::new(x + i as f32 * (role_w + role_gap), y, role_w, 32.0 * u);
            let active = ck.role == role;
            let allowed = ck.allows_role(role);
            canvas.rounded(r, 8.0 * u, if active { c.accent } else { c.raised });
            if !active {
                canvas.outline(r, 8.0 * u, 1.0 * u, c.high);
            }
            text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.0 * u),
                role.label(),
                12.0 * u,
                Face::Bold,
                if active {
                    c.on_accent
                } else if allowed {
                    c.text
                } else {
                    c.dim
                },
            );
            if allowed {
                self.hits.push((r, Hit::CreateKeyRole(role)));
            }
        }
        y += 42.0 * u;

        // Allowed systems input
        text.draw(
            canvas,
            (x, y + 11.0 * u),
            &text.fit(
                crate::i18n::t("settings.server.allowed_systems"),
                11.0 * u,
                Face::Bold,
                inner_w,
            ),
            11.0 * u,
            Face::Bold,
            c.dim,
        );
        y += 16.0 * u;
        let sys_r = Rect::new(x, y, inner_w, 34.0 * u);
        crate::draw::draw_text_input(
            canvas,
            text,
            sys_r,
            u,
            &ck.systems,
            "All systems",
            ck.field == Some(crate::setup::CreateKeyField::Systems),
            12.0 * u,
            c,
        );
        self.hits.push((sys_r, Hit::CreateKeyField(crate::setup::CreateKeyField::Systems)));
        y += 44.0 * u;

        // Capability toggles
        let (places, used_h) =
            crate::style::flow(&toggle_widths, (x, y), inner_w, 28.0 * u, 6.0 * u);
        for (rect, (lbl, on, idx)) in places.into_iter().zip(toggles) {
            canvas.rounded(rect, 7.0 * u, if on { c.accent } else { c.raised });
            if !on {
                canvas.outline(rect, 7.0 * u, 1.0 * u, c.high);
            }
            let s = format!("{lbl}: {}", if on { "On" } else { "Off" });
            text.draw_centred(
                canvas,
                (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5 + 4.0 * u),
                &s,
                11.5 * u,
                Face::Bold,
                if on { c.on_accent } else { c.text },
            );
            self.hits.push((rect, Hit::CreateKeyToggle(idx)));
        }
        y += used_h + 10.0 * u;

        if let Some(err) = &ck.error {
            let efit = text.fit(err, 11.5 * u, Face::Bold, inner_w);
            text.draw(canvas, (x, y + 11.0 * u), &efit, 11.5 * u, Face::Bold, c.danger);
        }

        let gap = 10.0 * u;
        let bw = (inner_w - gap) * 0.5;
        let by = card.y + card.h - pad - btn_h;
        let cancel_r = Rect::new(x, by, bw, btn_h);
        let save_r = Rect::new(x + bw + gap, by, bw, btn_h);
        canvas.rounded(cancel_r, 8.0 * u, c.raised);
        canvas.outline(cancel_r, 8.0 * u, 1.0 * u, c.high);
        text.draw_centred(
            canvas,
            (cancel_r.x + cancel_r.w * 0.5, cancel_r.y + cancel_r.h * 0.5 + 4.5 * u),
            crate::i18n::t("common.cancel"),
            13.0 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((cancel_r, Hit::CreateKeyCancel));
        canvas.rounded(save_r, 8.0 * u, c.accent);
        text.draw_centred(
            canvas,
            (save_r.x + save_r.w * 0.5, save_r.y + save_r.h * 0.5 + 4.5 * u),
            crate::i18n::t("settings.server.create_key_btn"),
            13.0 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((save_r, Hit::CreateKeySubmit));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_profile_edit_modal(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        size: (f32, f32),
        pe: &crate::setup::ProfileEditPrompt,
    ) {
        self.hits.clear();
        let c = &theme.colours;
        let (w, h) = size;
        let vp = Rect::new(0.0, 0.0, w, h);
        canvas.fill(vp, Rgba(c.background.0, c.background.1, c.background.2, 224));
        self.hits.push((vp, Hit::Outside));

        let mw = (w - 28.0 * u).min(600.0 * u).max(280.0 * u);
        let pad = 18.0 * u;
        let inner_w = mw - pad * 2.0;
        let is_edit = pe.profile_id().is_some();
        let is_default_policy = pe.is_new_user_default();
        let is_kids = pe.role == crate::access::AccessRole::Kids;

        let mut toggles: Vec<(&str, bool, usize)> = vec![
            ("Own Keys", pe.can_issue_keys, 0),
            ("Web", pe.allow_web, 1),
            ("App", pe.allow_app, 2),
            ("Stream", pe.allow_stream, 3),
            ("Lib Download", pe.allow_download, 4),
            ("Co-op", pe.allow_multiplayer, 5),
            ("Save Sync", pe.allow_save_sync, 6),
        ];
        if is_kids {
            toggles.push(("Save States", pe.kids_allow_save_states, 9));
            toggles.push(("Save Delete", pe.kids_allow_save_delete, 10));
            toggles.push(("Edit Kids", pe.kids_allow_favorites_edit, 11));
            toggles.push(("Settings", pe.kids_allow_settings, 12));
        }
        let toggle_widths: Vec<f32> = toggles
            .iter()
            .map(|(lbl, on, _)| {
                let s = format!("{lbl}: {}", if *on { "On" } else { "Off" });
                text.width(&s, 11.5 * u, Face::Bold) + 18.0 * u
            })
            .collect();
        let (_, toggles_h) =
            crate::style::flow(&toggle_widths, (0.0, 0.0), inner_w, 28.0 * u, 6.0 * u);

        let note_h = if pe.is_builtin_admin || is_default_policy { 22.0 * u } else { 0.0 };
        let name_h = if is_default_policy { 0.0 } else { 16.0 * u + 36.0 * u + 10.0 * u };
        let err_h = if pe.error.is_some() { 22.0 * u } else { 0.0 };
        let btn_h = 36.0 * u;
        let content_h = 30.0 * u
            + note_h
            + name_h
            + 16.0 * u
            + 32.0 * u
            + 10.0 * u
            + 16.0 * u
            + 34.0 * u
            + 10.0 * u
            + toggles_h
            + 10.0 * u
            + err_h
            + btn_h;
        let mh = (pad * 2.0 + content_h).min(h - 20.0 * u);
        let card = Rect::new((w - mw) * 0.5, (h - mh) * 0.5, mw, mh);
        canvas.rounded(card, 16.0 * u, c.panel);
        canvas.outline(card, 16.0 * u, 1.5 * u, c.accent);
        self.hits.push((card, Hit::Panel));

        let x = card.x + pad;
        let mut y = card.y + pad;
        let title = if is_default_policy {
            "New User Default Policy"
        } else if is_edit {
            "Profile Settings"
        } else {
            "New Virtual-User Profile"
        };
        text.draw(canvas, (x, y + 17.0 * u), title, 17.5 * u, Face::Bold, c.text);
        y += 30.0 * u;

        if pe.is_builtin_admin {
            let note = text.fit(
                "Built-in Admin keeps full access; you can still rename it.",
                11.5 * u,
                Face::Regular,
                inner_w,
            );
            text.draw(canvas, (x, y + 11.0 * u), &note, 11.5 * u, Face::Regular, c.dim);
            y += 22.0 * u;
        } else if is_default_policy {
            let note = text.fit(
                "Applied to newly auto-created OIDC / proxy profiles (use Admin Group for admins).",
                11.5 * u,
                Face::Regular,
                inner_w,
            );
            text.draw(canvas, (x, y + 11.0 * u), &note, 11.5 * u, Face::Regular, c.dim);
            y += 22.0 * u;
        }

        // Profile Name (hidden when editing New User Default Policy)
        if !is_default_policy {
            text.draw(canvas, (x, y + 11.0 * u), "Profile Name", 11.5 * u, Face::Bold, c.dim);
            y += 16.0 * u;
            let name_r = Rect::new(x, y, inner_w, 36.0 * u);
            crate::draw::draw_text_input(
                canvas,
                text,
                name_r,
                u,
                &pe.name,
                "Kids, Living Room, Alex...",
                pe.field == Some(crate::setup::ProfileEditField::Name),
                12.5 * u,
                c,
            );
            self.hits.push((name_r, Hit::ProfileEditField(crate::setup::ProfileEditField::Name)));
            y += 46.0 * u;
        }

        // Role selector pills
        text.draw(
            canvas,
            (x, y + 11.0 * u),
            crate::i18n::t("settings.server.role_label"),
            11.5 * u,
            Face::Bold,
            c.dim,
        );
        y += 16.0 * u;
        let role_gap = 8.0 * u;
        let role_n = crate::access::AccessRole::ALL.len() as f32;
        let role_w = (inner_w - role_gap * (role_n - 1.0)) / role_n;
        for (i, role) in crate::access::AccessRole::ALL.into_iter().enumerate() {
            let r = Rect::new(x + i as f32 * (role_w + role_gap), y, role_w, 32.0 * u);
            let active = pe.role == role;
            let allowed = if pe.is_builtin_admin {
                role == crate::access::AccessRole::Admin
            } else if is_default_policy {
                role != crate::access::AccessRole::Admin
            } else {
                true
            };
            canvas.rounded(r, 8.0 * u, if active { c.accent } else { c.raised });
            if !active {
                canvas.outline(r, 8.0 * u, 1.0 * u, c.high);
            }
            text.draw_centred(
                canvas,
                (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.0 * u),
                role.label(),
                12.0 * u,
                Face::Bold,
                if active {
                    c.on_accent
                } else if allowed {
                    c.text
                } else {
                    c.dim
                },
            );
            if allowed {
                self.hits.push((r, Hit::ProfileEditRole(role)));
            }
        }
        y += 42.0 * u;

        // Allowed systems input
        text.draw(
            canvas,
            (x, y + 11.0 * u),
            &text.fit(
                crate::i18n::t("settings.server.allowed_systems"),
                11.0 * u,
                Face::Bold,
                inner_w,
            ),
            11.0 * u,
            Face::Bold,
            c.dim,
        );
        y += 16.0 * u;
        let sys_r = Rect::new(x, y, inner_w, 34.0 * u);
        crate::draw::draw_text_input(
            canvas,
            text,
            sys_r,
            u,
            &pe.systems,
            "All systems",
            pe.field == Some(crate::setup::ProfileEditField::Systems),
            12.0 * u,
            c,
        );
        if !pe.is_builtin_admin {
            self.hits.push((sys_r, Hit::ProfileEditField(crate::setup::ProfileEditField::Systems)));
        }
        y += 44.0 * u;

        // Capability toggles
        let (places, used_h) =
            crate::style::flow(&toggle_widths, (x, y), inner_w, 28.0 * u, 6.0 * u);
        for (rect, (lbl, on, idx)) in places.into_iter().zip(toggles) {
            canvas.rounded(rect, 7.0 * u, if on { c.accent } else { c.raised });
            if !on {
                canvas.outline(rect, 7.0 * u, 1.0 * u, c.high);
            }
            let s = format!("{lbl}: {}", if on { "On" } else { "Off" });
            text.draw_centred(
                canvas,
                (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5 + 4.0 * u),
                &s,
                11.5 * u,
                Face::Bold,
                if on { c.on_accent } else { c.text },
            );
            if !pe.is_builtin_admin {
                self.hits.push((rect, Hit::ProfileEditToggle(idx)));
            }
        }
        y += used_h + 10.0 * u;

        if let Some(err) = &pe.error {
            let efit = text.fit(err, 11.5 * u, Face::Bold, inner_w);
            text.draw(canvas, (x, y + 11.0 * u), &efit, 11.5 * u, Face::Bold, c.danger);
        }

        let gap = 8.0 * u;
        let by = card.y + card.h - pad - btn_h;
        let show_revoke = is_edit && pe.key_count > 0;
        let show_reset = is_default_policy && pe.can_reset_default;
        let submit_lbl = if is_default_policy {
            crate::i18n::t("settings.server.save_policy")
        } else if is_edit {
            crate::i18n::t("settings.server.save_profile")
        } else {
            crate::i18n::t("settings.server.new_profile_title")
        };
        if show_revoke || show_reset {
            let bw = (inner_w - gap * 2.0) / 3.0;
            let cancel_r = Rect::new(x, by, bw, btn_h);
            let mid_r = Rect::new(x + bw + gap, by, bw, btn_h);
            let save_r = Rect::new(x + (bw + gap) * 2.0, by, bw, btn_h);

            canvas.rounded(cancel_r, 8.0 * u, c.raised);
            canvas.outline(cancel_r, 8.0 * u, 1.0 * u, c.high);
            text.draw_centred(
                canvas,
                (cancel_r.x + cancel_r.w * 0.5, cancel_r.y + cancel_r.h * 0.5 + 4.5 * u),
                crate::i18n::t("common.cancel"),
                12.5 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((cancel_r, Hit::ProfileEditCancel));

            canvas.rounded(mid_r, 8.0 * u, c.raised);
            if show_revoke {
                canvas.outline(mid_r, 8.0 * u, 1.2 * u, c.danger);
                let rlbl = format!("Revoke Keys ({})", pe.key_count);
                let rfit = text.fit(&rlbl, 12.0 * u, Face::Bold, mid_r.w - 10.0 * u);
                text.draw_centred(
                    canvas,
                    (mid_r.x + mid_r.w * 0.5, mid_r.y + mid_r.h * 0.5 + 4.5 * u),
                    &rfit,
                    12.0 * u,
                    Face::Bold,
                    c.danger,
                );
                self.hits.push((mid_r, Hit::ProfileEditRevokeKeys));
            } else {
                canvas.outline(mid_r, 8.0 * u, 1.0 * u, c.high);
                let rfit = text.fit("Use Env Default", 11.5 * u, Face::Bold, mid_r.w - 10.0 * u);
                text.draw_centred(
                    canvas,
                    (mid_r.x + mid_r.w * 0.5, mid_r.y + mid_r.h * 0.5 + 4.5 * u),
                    &rfit,
                    11.5 * u,
                    Face::Bold,
                    c.text,
                );
                self.hits.push((mid_r, Hit::ProfileEditResetDefault));
            }

            canvas.rounded(save_r, 8.0 * u, c.accent);
            text.draw_centred(
                canvas,
                (save_r.x + save_r.w * 0.5, save_r.y + save_r.h * 0.5 + 4.5 * u),
                submit_lbl,
                12.5 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((save_r, Hit::ProfileEditSubmit));
        } else {
            let bw = (inner_w - gap) * 0.5;
            let cancel_r = Rect::new(x, by, bw, btn_h);
            let save_r = Rect::new(x + bw + gap, by, bw, btn_h);
            canvas.rounded(cancel_r, 8.0 * u, c.raised);
            canvas.outline(cancel_r, 8.0 * u, 1.0 * u, c.high);
            text.draw_centred(
                canvas,
                (cancel_r.x + cancel_r.w * 0.5, cancel_r.y + cancel_r.h * 0.5 + 4.5 * u),
                crate::i18n::t("common.cancel"),
                13.0 * u,
                Face::Bold,
                c.text,
            );
            self.hits.push((cancel_r, Hit::ProfileEditCancel));

            canvas.rounded(save_r, 8.0 * u, c.accent);
            text.draw_centred(
                canvas,
                (save_r.x + save_r.w * 0.5, save_r.y + save_r.h * 0.5 + 4.5 * u),
                submit_lbl,
                13.0 * u,
                Face::Bold,
                c.on_accent,
            );
            self.hits.push((save_r, Hit::ProfileEditSubmit));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_qr_modal(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        size: (f32, f32),
        setup: &Setup,
    ) {
        self.hits.clear();
        let c = &theme.colours;
        let info = &setup.facts.server_info;
        let (w, h) = size;
        canvas.fill(
            Rect::new(0.0, 0.0, w, h),
            Rgba(c.background.0, c.background.1, c.background.2, 224),
        );

        let mw = (w * 0.72).clamp(340.0 * u, 500.0 * u);
        let mh = (h * 0.84).clamp(430.0 * u, 560.0 * u);
        let card = Rect::new((w - mw) * 0.5, (h - mh) * 0.5, mw, mh);
        canvas.rounded(card, 18.0 * u, c.panel);
        canvas.outline(card, 18.0 * u, 1.5 * u, c.accent);

        let kname = info.last_created_key_name.as_deref().unwrap_or("New Device");
        let kprof = info.last_created_key_profile.as_deref().unwrap_or("Admin");
        text.draw_centred(
            canvas,
            (card.x + card.w * 0.5, card.y + 34.0 * u),
            &format!("Pair {kname}"),
            20.0 * u,
            Face::Bold,
            c.text,
        );
        text.draw_centred(
            canvas,
            (card.x + card.w * 0.5, card.y + 56.0 * u),
            &format!("Profile: {kprof}   ·   Shown once"),
            12.0 * u,
            Face::Regular,
            c.dim,
        );

        // Mode toggle: App Key (efk_...@url) | Browser Auto-Sign-In (url/#key=...)
        let tog = Rect::new(card.x + 28.0 * u, card.y + 72.0 * u, card.w - 56.0 * u, 34.0 * u);
        canvas.rounded(tog, 8.0 * u, c.raised);
        let half = (tog.w - 4.0 * u) * 0.5;
        let app_btn = Rect::new(tog.x + 2.0 * u, tog.y + 2.0 * u, half, tog.h - 4.0 * u);
        let web_btn = Rect::new(app_btn.x + half, tog.y + 2.0 * u, half, tog.h - 4.0 * u);
        canvas.rounded(
            app_btn,
            7.0 * u,
            if !setup.qr_browser_mode { c.accent } else { Rgba(0, 0, 0, 0) },
        );
        canvas.rounded(
            web_btn,
            7.0 * u,
            if setup.qr_browser_mode { c.accent } else { Rgba(0, 0, 0, 0) },
        );
        text.draw_centred(
            canvas,
            (app_btn.x + app_btn.w * 0.5, app_btn.y + app_btn.h * 0.5 + 4.0 * u),
            crate::i18n::t("settings.server.qr_for_app"),
            11.5 * u,
            Face::Bold,
            if !setup.qr_browser_mode { c.on_accent } else { c.dim },
        );
        text.draw_centred(
            canvas,
            (web_btn.x + web_btn.w * 0.5, web_btn.y + web_btn.h * 0.5 + 4.0 * u),
            crate::i18n::t("settings.server.qr_for_browser"),
            11.5 * u,
            Face::Bold,
            if setup.qr_browser_mode { c.on_accent } else { c.dim },
        );
        self.hits.push((app_btn, Hit::ServerQrMode(false)));
        self.hits.push((web_btn, Hit::ServerQrMode(true)));

        let payload = if setup.qr_browser_mode {
            info.last_created_browser_url
                .as_deref()
                .or(info.last_created_qr.as_deref())
                .or(info.last_created_key.as_deref())
                .unwrap_or("")
        } else {
            info.last_created_qr.as_deref().or(info.last_created_key.as_deref()).unwrap_or("")
        };

        let qr_side = (mw - 104.0 * u).min(mh - 230.0 * u).max(160.0 * u);
        let qr_box =
            Rect::new(card.x + (card.w - qr_side) * 0.5, card.y + 122.0 * u, qr_side, qr_side);
        if let Some(qr) = crate::qr::QrCode::encode(payload, crate::qr::Ecc::M) {
            crate::qr::draw_qr(canvas, qr_box, &qr, 3);
        }

        let pfit = text.fit(payload, 11.0 * u, Face::Mono, card.w - 48.0 * u);
        text.draw_centred(
            canvas,
            (card.x + card.w * 0.5, qr_box.y + qr_box.h + 26.0 * u),
            &pfit,
            11.0 * u,
            Face::Mono,
            c.dim,
        );

        let by = card.y + card.h - 56.0 * u;
        let save = Rect::new(card.x + 28.0 * u, by, (card.w - 80.0 * u) / 3.0, 38.0 * u);
        let copy = Rect::new(save.x + save.w + 12.0 * u, by, save.w, 38.0 * u);
        let close = Rect::new(copy.x + copy.w + 12.0 * u, by, copy.w, 38.0 * u);
        canvas.rounded(save, 9.0 * u, c.accent);
        text.draw_centred(
            canvas,
            (save.x + save.w * 0.5, save.y + save.h * 0.5 + 4.5 * u),
            crate::i18n::t("settings.server.save_image"),
            12.5 * u,
            Face::Bold,
            c.on_accent,
        );
        self.hits.push((save, Hit::ServerSaveQr));
        canvas.rounded(copy, 9.0 * u, c.raised);
        canvas.outline(copy, 9.0 * u, 1.0 * u, c.high);
        text.draw_centred(
            canvas,
            (copy.x + copy.w * 0.5, copy.y + copy.h * 0.5 + 4.5 * u),
            crate::i18n::t("settings.server.copy_text"),
            12.5 * u,
            Face::Bold,
            c.text,
        );
        canvas.rounded(close, 9.0 * u, c.raised);
        canvas.outline(close, 9.0 * u, 1.0 * u, c.high);
        text.draw_centred(
            canvas,
            (close.x + close.w * 0.5, close.y + close.h * 0.5 + 4.5 * u),
            crate::i18n::t("common.done"),
            12.5 * u,
            Face::Bold,
            c.text,
        );
        self.hits.push((copy, Hit::ServerCopyQr));
        self.hits.push((close, Hit::ServerCloseQr));
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_about(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
    ) {
        let c = &theme.colours;
        canvas.rounded(area, 12.0 * u, c.panel);
        canvas.outline(area, 12.0 * u, 1.0 * u, c.high);
        let pad = 22.0 * u;
        let mut y = area.y + 36.0 * u;
        text.draw(
            canvas,
            (area.x + pad, y),
            crate::i18n::t("settings.about.frontend_title"),
            22.0 * u,
            Face::Bold,
            c.text,
        );
        y += 26.0 * u;
        let lines = [
            crate::i18n::tf(
                "settings.about.version_cores",
                &[
                    ("version", env!("CARGO_PKG_VERSION")),
                    ("cores", &crate::cores::loaded_count().to_string()),
                ],
            ),
            crate::i18n::t("settings.about.help_line").into(),
            crate::i18n::t("settings.about.privacy_line").into(),
        ];
        for line in lines {
            for wrapped in text.wrap(&line, 14.0 * u, Face::Regular, area.w - pad * 2.0, 2) {
                text.draw(canvas, (area.x + pad, y), &wrapped, 14.0 * u, Face::Regular, c.dim);
                y += 20.0 * u;
            }
            y += 6.0 * u;
        }

        // Action links: GitHub Bug / Help / Contribute
        y += 4.0 * u;
        let mut bx = area.x + pad;
        for (li, (label, url, accent)) in [
            (
                crate::i18n::t("settings.about.report_github"),
                "https://github.com/emuforge/frontend/issues/new",
                true,
            ),
            (
                crate::i18n::t("settings.about.help_contribute"),
                "https://github.com/emuforge/harness",
                false,
            ),
            ("emuforge.org", "https://emuforge.org", false),
        ]
        .into_iter()
        .enumerate()
        {
            let bw = (text.width(label, 13.0 * u, Face::Bold) + 24.0 * u).min(area.w - pad * 2.0);
            if bx > area.x + pad && bx + bw > area.x + area.w - pad {
                bx = area.x + pad;
                y += 42.0 * u;
            }
            let r = Rect::new(bx, y, bw, 34.0 * u);
            let focused = !setup.sidebar_focus && setup.about_selected == li;
            canvas.rounded(
                r,
                8.0 * u,
                if accent {
                    c.accent
                } else if focused {
                    c.high
                } else {
                    c.raised
                },
            );
            if focused {
                canvas.outline(
                    Rect::new(r.x - 1.5 * u, r.y - 1.5 * u, r.w + 3.0 * u, r.h + 3.0 * u),
                    9.5 * u,
                    2.0 * u,
                    if accent { c.text } else { c.accent },
                );
            }
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, r.y + r.h * 0.65),
                &text.fit(label, 13.0 * u, Face::Bold, r.w - 12.0 * u),
                13.0 * u,
                Face::Bold,
                if accent { c.on_accent } else { c.text },
            );
            self.hits.push((r, Hit::OpenUrl(url)));
            bx += bw + 10.0 * u;
        }
        y += 46.0 * u;

        // Pending compatibility & bug reports saved during gameplay
        if !setup.facts.pending_reports.is_empty() {
            let rep_hdr = crate::i18n::tf(
                "settings.about.saved_reports_header",
                &[("count", &setup.facts.pending_reports.len().to_string())],
            );
            text.draw(canvas, (area.x + pad, y), &rep_hdr, 12.5 * u, Face::Bold, c.accent);
            y += 14.0 * u;
            for (idx, rep) in setup.facts.pending_reports.iter().enumerate() {
                let row = Rect::new(area.x + pad, y, area.w - pad * 2.0, 38.0 * u);
                if row.y + row.h > area.y + area.h - 48.0 * u {
                    break;
                }
                let focused = !setup.sidebar_focus && setup.about_selected == 3 + idx;
                canvas.rounded(row, 8.0 * u, if focused { c.high } else { c.raised });
                if focused {
                    canvas.outline(row, 8.0 * u, 1.5 * u, c.accent);
                }
                let title =
                    format!("{} ({}) -> {}", rep.game_title, rep.emulator, rep.reported.label());
                let fit = text.fit(&title, 13.5 * u, Face::Bold, row.w - 150.0 * u);
                text.draw(
                    canvas,
                    (row.x + 12.0 * u, row.y + 24.0 * u),
                    &fit,
                    13.5 * u,
                    Face::Bold,
                    c.text,
                );
                let file_lbl = crate::i18n::t("settings.about.file_on_github");
                let fw = (text.width(file_lbl, 12.5 * u, Face::Bold) + 22.0 * u).max(122.0 * u);
                let fr =
                    Rect::new(row.x + row.w - fw - 6.0 * u, row.y + 5.0 * u, fw, row.h - 10.0 * u);
                canvas.rounded(fr, 6.0 * u, c.accent);
                text.draw_centred(
                    canvas,
                    (fr.x + fr.w / 2.0, fr.y + fr.h * 0.66),
                    file_lbl,
                    12.5 * u,
                    Face::Bold,
                    c.on_accent,
                );
                self.hits.push((fr, Hit::FilePendingReport(idx)));
                y += 42.0 * u;
            }
        }

        let credits = "Fonts & Icons: Noto Sans (SIL OFL 1.1), PromptFont (SIL OFL 1.1), Phosphor Icons (MIT). SQLite (public domain).";
        let fit = text.fit(credits, 12.5 * u, Face::Regular, area.w - pad * 2.0);
        text.draw(
            canvas,
            (area.x + pad, area.y + area.h - 18.0 * u),
            &fit,
            12.5 * u,
            Face::Regular,
            c.dim,
        );
    }

    fn draw_location(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        (left, top, width): (f32, f32, f32),
        browser: &crate::browse::Browser,
    ) -> f32 {
        let c = &theme.colours;
        let h = 44.0 * u;
        let bar = Rect::new(left, top, width, h);
        canvas.rounded(bar, 10.0 * u, c.panel);
        let by = bar.y + bar.h * 0.66;
        let mut right = bar.x + bar.w - 8.0 * u;
        for (label, hit, accent) in [
            (crate::i18n::t("settings.chrome.use_this_folder"), Hit::Use, true),
            (crate::i18n::t("settings.chrome.places"), Hit::Places, false),
        ] {
            let bw = text.width(label, 13.5 * u, Face::Bold) + 24.0 * u;
            let r = Rect::new(right - bw, bar.y + 6.0 * u, bw, bar.h - 12.0 * u);
            canvas.rounded(r, 7.0 * u, if accent { c.accent } else { c.raised });
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, by - 1.0 * u),
                label,
                13.5 * u,
                Face::Bold,
                if accent { c.on_accent } else { c.text },
            );
            self.hits.push((r, hit));
            right = r.x - 8.0 * u;
        }
        let loc_box = Rect::new(
            bar.x + 8.0 * u,
            bar.y + 5.0 * u,
            (right - bar.x - 16.0 * u).max(80.0 * u),
            h - 10.0 * u,
        );
        let placeholder = browser.at.as_ref().map_or_else(
            || "Places (type to filter or enter path...)".into(),
            |p| p.display().to_string(),
        );
        crate::draw::draw_text_input(
            canvas,
            text,
            loc_box,
            u,
            &browser.typed,
            &placeholder,
            true,
            14.0 * u,
            c,
        );
        top + h + 10.0 * u
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_rows(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        rows: &[Row],
        chosen: usize,
    ) {
        if theme.style == UiStyle::Forge01 {
            self.draw_rows_f01(canvas, text, theme, u, area, rows, chosen);
            return;
        }
        let c = &theme.colours;
        let height = |r: &Row| row_height(r, u);
        let (starts, whole) = rows_layout(theme, u, area.w, rows);
        if self.follow
            && let Some(&start) = starts.get(chosen)
        {
            let h = height(&rows[chosen]);
            if start < self.scrolled {
                self.scrolled = start;
            } else if start + h > self.scrolled + area.h {
                self.scrolled = start + h - area.h;
            }
        }
        self.max_scroll = (whole - area.h).max(0.0);
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);
        canvas.push_scroll_clip(area);
        let touch_min = if self.is_mobile_mode() { 36.0 * u } else { 1.0 };
        for (at, row) in rows.iter().enumerate() {
            let y = area.y + starts[at] - (self.scrolled + self.scroll_over.offset);
            let h = height(row);
            let vis_top = y.max(area.y);
            let vis_bot = (y + h).min(area.y + area.h);
            if vis_bot <= vis_top {
                continue;
            }
            let rect = Rect::new(area.x, y, area.w, h);
            if row.kind == Kind::Heading {
                text.draw(
                    canvas,
                    (rect.x + 6.0 * u, rect.y + 22.0 * u),
                    &row.label,
                    12.5 * u,
                    Face::Bold,
                    c.dim,
                );
                continue;
            }
            let sel = at == chosen;
            canvas.rounded(rect, 10.0 * u, if sel { c.raised } else { c.panel });
            if sel {
                if theme.style == UiStyle::Deck {
                    crate::style::draw_focus_ring(canvas, rect, 10.0 * u, c.accent, theme, u);
                } else {
                    canvas.outline(rect, 10.0 * u, 1.5 * u, c.accent);
                }
            }
            let by = rect.y + rect.h * 0.64;
            let mut lx = rect.x + 14.0 * u;
            if let Some(ic) = row.icon {
                text.draw(
                    canvas,
                    (lx, by),
                    ic,
                    17.0 * u,
                    Face::Icons,
                    if sel { c.accent } else { c.dim },
                );
                lx += 28.0 * u;
            }
            let mut rx = rect.x + rect.w - 14.0 * u;
            let mut row_hit_right = rect.x + rect.w;
            match row.kind {
                Kind::Switch(on) => {
                    let sw_w = 42.0 * u;
                    let sw_h = 22.0 * u;
                    let sw = Rect::new(rx - sw_w, rect.y + (rect.h - sw_h) / 2.0, sw_w, sw_h);
                    canvas.rounded(sw, sw_h / 2.0, if on { c.accent } else { c.high });
                    let kx = if on { sw.x + sw.w - sw_h / 2.0 } else { sw.x + sw_h / 2.0 };
                    canvas.circle((kx, sw.y + sw_h / 2.0), sw_h * 0.36, Rgba::hex(0xffffff));
                    rx = sw.x - 10.0 * u;
                }
                Kind::Opens => {
                    text.draw(
                        canvas,
                        (rx - 14.0 * u, by),
                        ui::CARET_RIGHT,
                        15.0 * u,
                        Face::Icons,
                        c.dim,
                    );
                    rx -= 22.0 * u;
                }
                Kind::Folder => {
                    let rm_lbl = crate::i18n::t("common.remove");
                    let rw = (text.width(rm_lbl, 13.0 * u, Face::Bold) + 22.0 * u).max(82.0 * u);
                    let rh = (rect.h - 10.0 * u).max(38.0 * u);
                    let rr = Rect::new(rx - rw, rect.y + (rect.h - rh) * 0.5, rw, rh);
                    canvas.rounded(rr, 7.0 * u, c.danger.alpha(35));
                    text.draw_centred(
                        canvas,
                        (rr.x + rr.w / 2.0, by - 1.0 * u),
                        rm_lbl,
                        13.0 * u,
                        Face::Bold,
                        c.danger,
                    );
                    let ry0 = rr.y.max(area.y);
                    let ry1 = (rr.y + rr.h).min(area.y + area.h);
                    if ry1 - ry0 >= touch_min {
                        self.hits.push((
                            Rect::new(rr.x, ry0, rr.w, ry1 - ry0),
                            Hit::Row(at, Part::Remove),
                        ));
                    }
                    row_hit_right = (rr.x - 4.0 * u).max(rect.x + 24.0 * u);
                    rx = rr.x - 10.0 * u;
                }
                Kind::Region(rank, held) => {
                    let bw = 36.0 * u;
                    let bh = (rect.h - 10.0 * u).max(36.0 * u);
                    let dn = Rect::new(rx - bw, rect.y + (rect.h - bh) * 0.5, bw, bh);
                    let up = Rect::new(dn.x - bw - 6.0 * u, rect.y + (rect.h - bh) * 0.5, bw, bh);
                    canvas.rounded(up, 6.0 * u, c.raised);
                    canvas.rounded(dn, 6.0 * u, c.raised);
                    text.draw_centred(
                        canvas,
                        (up.x + bw / 2.0, by - 1.0 * u),
                        "▲",
                        11.0 * u,
                        Face::Bold,
                        c.text,
                    );
                    text.draw_centred(
                        canvas,
                        (dn.x + bw / 2.0, by - 1.0 * u),
                        "▼",
                        11.0 * u,
                        Face::Bold,
                        c.text,
                    );
                    let uy0 = up.y.max(area.y);
                    let uy1 = (up.y + up.h).min(area.y + area.h);
                    if uy1 - uy0 >= touch_min {
                        self.hits
                            .push((Rect::new(up.x, uy0, up.w, uy1 - uy0), Hit::Row(at, Part::Up)));
                        self.hits.push((
                            Rect::new(dn.x, uy0, dn.w, uy1 - uy0),
                            Hit::Row(at, Part::Down),
                        ));
                    }
                    row_hit_right = (up.x - 4.0 * u).max(rect.x + 24.0 * u);
                    rx = up.x - 12.0 * u;
                    let badge = if held { format!("#{rank} (moving)") } else { format!("#{rank}") };
                    let bw2 = text.width(&badge, 13.0 * u, Face::Bold);
                    text.draw(
                        canvas,
                        (rx - bw2, by),
                        &badge,
                        13.0 * u,
                        Face::Bold,
                        if held { c.accent } else { c.dim },
                    );
                    rx -= bw2 + 12.0 * u;
                }
                _ => {}
            }
            if vis_bot - vis_top >= touch_min {
                self.hits.push((
                    Rect::new(
                        rect.x,
                        vis_top,
                        (row_hit_right - rect.x).max(24.0 * u),
                        vis_bot - vis_top,
                    ),
                    Hit::Row(at, Part::Row),
                ));
            }
            if !row.value.is_empty() {
                let vw = text.width(&row.value, 14.0 * u, Face::Regular);
                let val_fit =
                    text.fit(&row.value, 14.0 * u, Face::Regular, (rect.w * 0.42).max(80.0 * u));
                let fw = vw.min(rect.w * 0.42);
                text.draw(canvas, (rx - fw, by), &val_fit, 14.0 * u, Face::Regular, c.dim);
                rx -= fw + 14.0 * u;
            }
            let lbl = text.fit(&row.label, 15.5 * u, Face::Regular, (rx - lx).max(60.0 * u));
            text.draw(canvas, (lx, by), &lbl, 15.5 * u, Face::Regular, c.text);
        }
        canvas.pop_clip();
    }

    fn draw_confirm(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        size: (f32, f32),
        confirm: &crate::setup::Confirm,
    ) {
        let c = &theme.colours;
        let full = Rect::new(0.0, 0.0, size.0, size.1);
        canvas.fill(full, c.shade);
        self.hits.push((full, Hit::Outside));
        let w = (460.0 * u).min(size.0 - 32.0 * u);
        let detail = text.wrap(&confirm.detail, 14.5 * u, Face::Regular, w - 44.0 * u, 7);
        let h = (134.0 + 20.0 * detail.len().max(1) as f32) * u;
        let panel = Rect::new((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h);
        canvas.rounded(panel, 16.0 * u, c.panel);
        canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);
        self.hits.push((panel, Hit::Panel));

        let pad = 22.0 * u;
        let q = text.fit(&confirm.question, 19.0 * u, Face::Bold, w - pad * 2.0);
        text.draw(canvas, (panel.x + pad, panel.y + 42.0 * u), &q, 19.0 * u, Face::Bold, c.text);
        for (i, line) in detail.iter().enumerate() {
            let at = (panel.x + pad, panel.y + (74.0 + 20.0 * i as f32) * u);
            text.draw(canvas, at, line, 14.5 * u, Face::Regular, c.dim);
        }

        let bw = (w - pad * 2.0 - 12.0 * u) / 2.0;
        let by = panel.y + h - 54.0 * u;
        for (i, (label, yes, bg)) in [
            (confirm.no_label, false, if !confirm.yes { c.accent } else { c.raised }),
            (confirm.yes_label, true, if confirm.yes { c.danger } else { c.raised }),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::new(panel.x + pad + i as f32 * (bw + 12.0 * u), by, bw, 36.0 * u);
            canvas.rounded(r, 9.0 * u, bg);
            let fg = if (yes && confirm.yes) || (!yes && !confirm.yes) {
                Rgba::hex(0xffffff)
            } else {
                c.text
            };
            text.draw_centred(
                canvas,
                (r.x + r.w / 2.0, r.y + 23.0 * u),
                label,
                15.0 * u,
                Face::Bold,
                fg,
            );
            self.hits.push((r, Hit::Answer(yes)));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_core_settings(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        mobile: bool,
        setup: &Setup,
    ) {
        let mut scroll_pos = self.scrolled + self.scroll_over.offset;
        let touch_body = crate::core_settings_view::draw(
            canvas,
            text,
            theme,
            u,
            area,
            mobile,
            setup,
            &mut self.art,
            &mut self.core_summaries,
            &mut scroll_pos,
            self.follow,
            &mut self.max_scroll,
            &mut self.hits,
        );
        if self.follow {
            self.scrolled = scroll_pos.clamp(0.0, self.max_scroll);
        }
        if let Some(body) = touch_body {
            if body.rect.w > body.rect.h * 1.15 {
                self.draw_mobile_touch_editor_landscape(canvas, text, theme, u, body.rect, setup);
            } else {
                self.draw_mobile_touch_editor(canvas, text, theme, u, body.rect, setup);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// The saves on the server whose library is shown, and the list of one game's over them.
    fn draw_server_saves(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        setup: &Setup,
    ) {
        let mut scrolled = self.scrolled + self.scroll_over.offset;
        let chosen = (!setup.sidebar_focus).then_some(setup.saves.selected);
        let mut games = Vec::new();
        crate::save_picker::draw_games(
            canvas,
            text,
            theme,
            u,
            area,
            setup.saves.server.as_ref(),
            chosen,
            (&mut scrolled, self.follow, &mut self.max_scroll),
            &mut games,
        );
        if self.follow {
            self.scrolled = scrolled;
        }
        let hit = |(place, at)| (place, Hit::Saves(SavesHit::OpenServerGame(at)));
        self.hits.extend(games.into_iter().map(hit));
        if let Some(picker) = &setup.saves.picker {
            let mut found = Vec::new();
            crate::save_picker::draw(canvas, text, theme, u, area, picker, &mut found);
            let hit = |(place, hit)| (place, Hit::Saves(SavesHit::Picker(hit)));
            self.hits.extend(found.into_iter().map(hit));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_saves(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        mobile: bool,
        setup: &Setup,
    ) {
        if setup.uses_server_saves() {
            self.draw_server_saves(canvas, text, theme, u, area, setup);
            return;
        }
        let mut scroll_pos = self.scrolled + self.scroll_over.offset;
        crate::saves_view::draw(
            canvas,
            text,
            theme,
            u,
            area,
            mobile,
            setup,
            &mut self.state_thumbs,
            &mut scroll_pos,
            self.follow,
            &mut self.max_scroll,
            &mut self.hits,
        );
        if self.follow {
            self.scrolled = scroll_pos.clamp(0.0, self.max_scroll);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_docs(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        mobile: bool,
        setup: &Setup,
    ) {
        self.ensure_system_icons();
        self.docs_viewport_h = (area.h - 110.0 * u).max(160.0 * u);
        let mut scroll_pos = self.scrolled + self.scroll_over.offset;
        crate::docs_viewer::draw(
            canvas,
            text,
            theme,
            u,
            area,
            mobile,
            setup,
            &self.system_icons,
            &mut scroll_pos,
            self.follow,
            &mut self.max_scroll,
            &mut self.hits,
        );
        if self.follow {
            self.scrolled = scroll_pos.clamp(0.0, self.max_scroll);
        }
    }
}

/// FORGE-01 "Neo-Retro Workbench" palette for the Settings engineering deck, derived from the
/// active theme so emulator palettes and Light mode still apply.
#[derive(Clone, Copy)]
struct F01 {
    bg: Rgba,
    surface: Rgba,
    surface2: Rgba,
    border: Rgba,
    border_hi: Rgba,
    ink: Rgba,
    dim: Rgba,
    muted: Rgba,
    accent: Rgba,
    accent2: Rgba,
    on_accent: Rgba,
    danger: Rgba,
    ok: Rgba,
    light: bool,
}

impl F01 {
    fn of(theme: &Theme) -> Self {
        let c = &theme.colours;
        let light = crate::style::is_light(c.background);
        Self {
            bg: c.background,
            surface: c.panel,
            surface2: c.panel.lerp(c.raised, 0.5),
            border: c.panel.lerp(c.high, 0.62),
            border_hi: c.high.lerp(c.dim, 0.12),
            ink: c.text,
            dim: c.dim,
            muted: c.dim.lerp(c.background, 0.3),
            accent: c.accent,
            accent2: if light { Rgba::hex(0x02779e) } else { Rgba::hex(0x22d3ee) },
            on_accent: c.on_accent,
            danger: c.danger,
            ok: if light { Rgba::hex(0x15803d) } else { Rgba::hex(0x22c55e) },
            light,
        }
    }

    fn accent_soft(&self) -> Rgba {
        self.accent.alpha(if self.light { 30 } else { 36 })
    }
}

/// Module title and mono description shown in the FORGE-01 section head of each category.
fn f01_section(cat: Category) -> (&'static str, &'static str) {
    match cat {
        Category::Library => (
            "LIBRARY & ROM FOLDERS",
            "Game folders, per-system folders, region priority and rescans.",
        ),
        Category::Cores => (
            "EMULATOR CORES & LIBRETRO",
            "Native Rust emuforge cores, release channels and libretro cores.",
        ),
        Category::CoreSettings => (
            "CORE SETTINGS & OVERRIDES",
            "Default presets, named profiles and per-game configuration layers.",
        ),
        Category::Saves => (
            "BATTERY SAVES & SAVESTATES",
            "Battery save backups, import and export, and savestate slots per core.",
        ),
        Category::Metadata => (
            "METADATA & ARTWORK",
            "REG-Vault, IGDB and SteamGridDB providers for titles and artwork.",
        ),
        Category::Controllers => (
            "CONTROLLERS & HOTKEYS",
            "4-port controller mapping, analog telemetry, touch layouts and hotkeys.",
        ),
        Category::Appearance => {
            ("APPEARANCE & SHELL", "Interface shell, layout preset, palettes and custom colors.")
        }
        Category::Server => (
            "EMUSERVER ADMIN",
            "Read-only ROM folders, pairing keys, metadata scraping and session.",
        ),
        Category::Docs => (
            "SYSTEM DOCUMENTATION",
            "Architecture, hardware notes and how each emulator was made, fetched from GitHub.",
        ),
        Category::About => {
            ("ABOUT & DIAGNOSTICS", "Version, attributions, pending reports and project links.")
        }
    }
}

/// Two-digit module index (`01`..`08`, or `01`..`07` on mobile) of a category in sidebar order.
fn f01_index(cat: Category, mobile_bundled: bool) -> usize {
    Category::visible(mobile_bundled).iter().position(|&c| c == cat).unwrap_or(0) + 1
}

/// Text of the keyboard-style chip shown for a PromptFont glyph in the FORGE-01 footer.
fn f01_chip_text(glyph: &str) -> &'static str {
    match glyph {
        g if g == prompt::A => "A",
        g if g == prompt::B => "B",
        g if g == prompt::X => "X",
        g if g == prompt::Y => "Y",
        g if g == prompt::LB => "LB",
        g if g == prompt::RB => "RB",
        g if g == prompt::LT => "LT",
        g if g == prompt::RT => "RT",
        g if g == prompt::START => "START",
        g if g == prompt::SELECT => "SEL",
        _ => "D-PAD",
    }
}

/// FORGE-01 footer prompts: `(chip, label, accent)`.
fn f01_hints(setup: &Setup, settings: &Settings) -> Vec<(String, String, bool)> {
    use crate::i18n::t;
    let main = matches!(setup.page, Page::Main);
    if main && setup.sidebar_focus {
        return vec![
            ("B".into(), t("settings.chrome.back_to_library").to_uppercase(), true),
            (
                "A".into(),
                if setup.sidebar_restore_focus {
                    t("game_menu.restore_defaults").to_uppercase()
                } else {
                    t("settings.chrome.f01_open_module").to_owned()
                },
                false,
            ),
            ("LB/RB".into(), t("settings.chrome.f01_category").to_owned(), false),
        ];
    }
    let hints = bottom_hints(setup, settings);
    let mut out: Vec<(String, String, bool)> = Vec::with_capacity(hints.len());
    let mut i = 0;
    while i < hints.len() {
        let (g, l) = hints[i];
        // Merge "LB Prev X" + "RB Next X" into one "LB/RB X" chip.
        if g == prompt::LB
            && let Some(&(g2, l2)) = hints.get(i + 1)
            && g2 == prompt::RB
        {
            let noun = l2.strip_prefix("Next ").unwrap_or(l2);
            out.push(("LB/RB".into(), noun.to_uppercase(), false));
            i += 2;
            continue;
        }
        out.push((f01_chip_text(g).into(), l.to_uppercase(), g == prompt::B));
        i += 1;
    }
    out
}

/// Draws a FORGE-01 `hdr-btn` (machined 3px button, mono uppercase label).
#[allow(clippy::too_many_arguments)]
fn f01_button(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    f: &F01,
    r: Rect,
    label: &str,
    primary: bool,
    focused: bool,
    u: f32,
) {
    let rad = 3.0 * u;
    if primary {
        canvas.chamfered(r, (5.0 * u).min(r.h * 0.28), f.accent);
    } else {
        canvas.rounded(r, rad, f.surface2);
        canvas.outline(r, rad, 1.0, f.border_hi);
    }
    if focused {
        canvas.outline(r.inset(-3.0 * u), rad, (2.0 * u).max(1.5), f.accent);
    }
    let size = (r.h * 0.36).clamp(10.5 * u, 13.0 * u);
    let fit = text.fit(label, size, Face::MonoBold, r.w - 12.0 * u);
    text.draw_centred(
        canvas,
        (r.x + r.w * 0.5, r.y + r.h * 0.5 + size * 0.36),
        &fit,
        size,
        Face::MonoBold,
        if primary { f.on_accent } else { f.ink },
    );
}

/// Draws a mono keyboard-style chip (`[B]`) and returns its width.
fn f01_chip(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    f: &F01,
    (x, mid): (f32, f32),
    label: &str,
    accent: bool,
    u: f32,
) -> f32 {
    let size = 10.0 * u;
    let w = text.width(label, size, Face::MonoBold) + 10.0 * u;
    let h = 17.0 * u;
    let r = Rect::new(x, mid - h * 0.5, w, h);
    canvas.rounded(r, 2.0 * u, if accent { f.accent_soft() } else { f.surface2 });
    canvas.outline(r, 2.0 * u, 1.0, if accent { f.accent } else { f.border_hi });
    text.draw_centred(
        canvas,
        (r.x + r.w * 0.5, mid + size * 0.36),
        label,
        size,
        Face::MonoBold,
        if accent { f.accent } else { f.ink },
    );
    w
}

/// Face of an uppercase section heading inside a Settings module (mono in FORGE-01, FOLIO, KART).
pub(crate) fn section_face(theme: &Theme) -> Face {
    if matches!(theme.style, UiStyle::Forge01 | UiStyle::Folio | UiStyle::Kart) {
        Face::MonoBold
    } else {
        Face::Bold
    }
}

/// Colour of an uppercase section heading inside a Settings module.
pub(crate) fn section_col(theme: &Theme, normal: Rgba) -> Rgba {
    match theme.style {
        UiStyle::Forge01 => F01::of(theme).accent2,
        UiStyle::Kart => crate::style::kart_gold_ink(theme.colours.background),
        _ => normal,
    }
}

/// FORGE-01 industrial square toggle switch (44x22 at 1x, amber when on).
pub(crate) fn f01_toggle(canvas: &mut Canvas<'_>, theme: &Theme, r: Rect, on: bool, u: f32) {
    let f = F01::of(theme);
    let rad = 2.0 * u;
    canvas.rounded(r, rad, if on { f.accent_soft() } else { f.bg });
    canvas.outline(r, rad, 1.0, if on { f.accent } else { f.border_hi });
    let k = (r.h - 6.0 * u).max(4.0);
    let kx = if on { r.x + r.w - k - 3.0 * u } else { r.x + 3.0 * u };
    canvas.rounded(
        Rect::new(kx, r.y + (r.h - k) * 0.5, k, k),
        1.0 * u,
        if on { f.accent } else { f.muted },
    );
}

/// Draws a FORGE-01 square toggle or KART arcade hardware DIP-switch in place of a pill switch.
/// Returns `false` (drawing nothing) for DECK and FOLIO.
pub(crate) fn f01_toggle_if(
    canvas: &mut Canvas<'_>,
    theme: &Theme,
    r: Rect,
    on: bool,
    u: f32,
) -> bool {
    if theme.style == UiStyle::Kart {
        // Authentic Arcade Hardware DIP-Switch toggle (dark crimson/accent housing + ivory nub).
        let c = &theme.colours;
        let h = r.h.min(24.0 * u).max(18.0 * u);
        let w = (h * 2.0).min(r.w.max(h * 2.0));
        let sw = Rect::new(r.x + r.w - w, r.y + (r.h - h) * 0.5, w, h);
        let rad = 4.0 * u;
        let bg = if on {
            c.accent
        } else if crate::style::is_light(c.background) {
            Rgba::hex(0x6d3b42)
        } else {
            Rgba::hex(0x472025)
        };
        let border = if on { crate::style::kart_gold(c.background) } else { c.high };
        canvas.rounded(sw, rad, bg);
        canvas.outline(sw, rad, 1.5, border);
        let nub_h = (sw.h - 6.0 * u).max(6.0);
        let nub_w = (sw.w * 0.40).max(8.0);
        let nx = if on { sw.x + sw.w - nub_w - 3.0 * u } else { sw.x + 3.0 * u };
        let nub = Rect::new(nx, sw.y + (sw.h - nub_h) * 0.5, nub_w, nub_h);
        canvas.rounded_grad_v(nub, 2.0 * u, Rgba::hex(0xfffdf7), Rgba::hex(0xdcd4c2));
        return true;
    }
    if theme.style != UiStyle::Forge01 {
        return false;
    }
    // Normalise to the 2:1 industrial switch proportions, centred in the old pill's box.
    let h = r.h.min(24.0 * u).max(18.0 * u);
    let w = (h * 2.0).min(r.w.max(h * 2.0));
    let sw = Rect::new(r.x + r.w - w, r.y + (r.h - h) * 0.5, w, h);
    f01_toggle(canvas, theme, sw, on, u);
    true
}

impl SetupView {
    /// FORGE-01 desktop Settings: the 8-module "System Engineering Deck".
    #[allow(clippy::too_many_arguments)]
    fn draw_f01_desktop(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        setup: &Setup,
        settings: &Settings,
        u: f32,
    ) {
        let f = F01::of(theme);
        let size = canvas.size();

        // ---- Header bar ------------------------------------------------------------------
        let bar = Rect::new(0.0, 0.0, size.0, 60.0 * u);
        canvas.fill(bar, f.surface);
        canvas.fill(Rect::new(0.0, bar.h - 1.0, bar.w, 1.0), f.border);
        canvas.fill(Rect::new(0.0, 0.0, bar.w, (2.0 * u).max(2.0)), f.accent);
        self.hits.push((bar, Hit::TitleBarDrag));

        let main_page = matches!(setup.page, Page::Main);
        let back_label = if setup.in_submenu() {
            format!("<- {}", crate::i18n::t("common.back").to_uppercase())
        } else {
            format!("<- {}", crate::i18n::t("common.library").to_uppercase())
        };
        let btn_h = 32.0 * u;
        let back_w = text.width(&back_label, 11.5 * u, Face::MonoBold) + 26.0 * u;
        let back_r = Rect::new(16.0 * u, (bar.h - btn_h) * 0.5, back_w, btn_h);
        f01_button(canvas, text, &f, back_r, &back_label, false, false, u);
        self.hits.push((back_r, Hit::Back));

        let right_edge = if !setup.facts.is_fullscreen && !setup.facts.android && crate::OWN_WINDOW
        {
            let ([min_r, max_r, close_r], next_right) = crate::draw::draw_window_controls(
                canvas,
                text,
                bar,
                u,
                setup.facts.is_maximized,
                &theme.colours,
            );
            self.hits.push((min_r, Hit::WinMinimize));
            self.hits.push((max_r, Hit::WinMaximize));
            self.hits.push((close_r, Hit::WinClose));
            next_right
        } else {
            bar.w - 16.0 * u
        };
        let done_label = if setup.in_submenu() {
            format!("{} [B]", crate::i18n::t("common.back").to_uppercase())
        } else {
            format!("{} [B]", crate::i18n::t("common.done").to_uppercase())
        };
        let done_w = text.width(&done_label, 11.5 * u, Face::MonoBold) + 30.0 * u;
        let done_r = Rect::new(right_edge - done_w, (bar.h - btn_h) * 0.5, done_w, btn_h);
        f01_button(canvas, text, &f, done_r, &done_label, true, false, u);
        self.hits.push((done_r, Hit::Back));

        let tx = back_r.x + back_r.w + 16.0 * u;
        let title_room = (done_r.x - tx - 16.0 * u).max(60.0 * u);
        let title = if main_page {
            crate::i18n::t("settings.chrome.f01_deck_title").to_owned()
        } else {
            setup.title().to_uppercase()
        };
        let title_fit = text.fit(&title, 17.0 * u, Face::Bold, title_room);
        let tw = text.draw(canvas, (tx, bar.y + 28.0 * u), &title_fit, 17.0 * u, Face::Bold, f.ink);
        let mod_count = Category::visible_for(setup.facts.android, setup.facts.server_mode).len();
        let badge = format!("{mod_count} MODULES");
        let bw = text.width(&badge, 9.5 * u, Face::MonoBold) + 10.0 * u;
        if main_page && tw + bw + 10.0 * u <= title_room {
            let br = Rect::new(tx + tw + 9.0 * u, bar.y + 14.0 * u, bw, 17.0 * u);
            canvas.rounded(br, 2.0 * u, f.accent_soft());
            canvas.outline(br, 2.0 * u, 1.0, f.accent);
            text.draw_centred(
                canvas,
                (br.x + br.w * 0.5, br.y + br.h * 0.5 + 3.4 * u),
                &badge,
                9.5 * u,
                Face::MonoBold,
                f.accent,
            );
        }
        let tele = if main_page {
            "REAL-TIME CONFIGURATION \u{b7} AUTO-PERSISTED"
        } else {
            "SUBSYSTEM DETAIL \u{b7} AUTO-PERSISTED"
        };
        let tele_fit = text.fit(tele, 10.0 * u, Face::Mono, title_room);
        text.draw(canvas, (tx, bar.y + 46.0 * u), &tele_fit, 10.0 * u, Face::Mono, f.dim);

        // ---- Footer prompt bar -----------------------------------------------------------
        let foot_h = 30.0 * u;
        let foot = Rect::new(0.0, size.1 - foot_h, size.0, foot_h);
        self.draw_f01_footer(canvas, text, &f, setup, settings, foot, u);

        let body = Rect::new(0.0, bar.h, size.0, foot.y - bar.h);

        if main_page {
            // ---- Left subsystem nav ------------------------------------------------------
            let nav_w = (230.0 * u).min(body.w * 0.26);
            let nav = Rect::new(0.0, body.y, nav_w, body.h);
            self.draw_f01_nav(canvas, text, &f, setup, nav, u);

            // ---- Body: section head + module content -------------------------------------
            let pad_x = 22.0 * u;
            let x0 = nav.x + nav.w + pad_x;
            let w = (size.0 - x0 - pad_x).max(200.0 * u);
            let anim_settle =
                if canvas.is_gpu() { (1.0 - self.anim.panel_fade.eased()) * 8.0 * u } else { 0.0 };
            let mut y = body.y + 16.0 * u + anim_settle;
            let (head, desc) = f01_section(setup.category);
            let h2 = format!("{:02} // {}", f01_index(setup.category, setup.facts.android), head);
            let total_cats = Category::visible(setup.facts.android).len();
            let tag = format!(
                "MODULE {:02}/{:02}",
                f01_index(setup.category, setup.facts.android),
                total_cats
            );
            let tag_w = text.width(&tag, 10.0 * u, Face::MonoBold);
            let h2_fit = text.fit(&h2, 19.0 * u, Face::Bold, (w - tag_w - 16.0 * u).max(80.0 * u));
            text.draw(canvas, (x0, y + 20.0 * u), &h2_fit, 19.0 * u, Face::Bold, f.ink);
            text.draw(
                canvas,
                (x0 + w - tag_w, y + 20.0 * u),
                &tag,
                10.0 * u,
                Face::MonoBold,
                f.accent,
            );
            let desc_fit = text.fit(desc, 11.0 * u, Face::Mono, w);
            text.draw(canvas, (x0, y + 38.0 * u), &desc_fit, 11.0 * u, Face::Mono, f.dim);
            canvas.fill(Rect::new(x0, y + 48.0 * u, w, (2.0 * u).max(2.0)), f.border);
            y += 48.0 * u + 14.0 * u;

            if !setup.facts.restart_required.is_empty() {
                y = self.draw_f01_restart(
                    canvas,
                    text,
                    &f,
                    setup,
                    Rect::new(x0, y, w, 38.0 * u),
                    u,
                );
            }
            y += self.draw_background_notice(canvas, text, theme, u, (x0, y, w), setup);

            let main = Rect::new(x0, y, w, (body.y + body.h - 12.0 * u - y).max(160.0 * u));
            match setup.category {
                Category::Library => {
                    let rows = setup.rows(settings);
                    let sel = if setup.sidebar_focus { usize::MAX } else { setup.shown_chosen() };
                    self.draw_rows(canvas, text, theme, u, main, &rows, sel);
                }
                Category::Metadata => {
                    self.draw_metadata(canvas, text, theme, u, main, setup, settings);
                }
                Category::Controllers => {
                    self.draw_controllers(canvas, text, theme, u, main, setup, settings);
                }
                Category::Appearance => {
                    self.draw_appearance(canvas, text, theme, u, main, setup, settings);
                }
                Category::Cores => self.draw_cores(canvas, text, theme, u, main, setup, settings),
                Category::CoreSettings => {
                    self.draw_core_settings(canvas, text, theme, u, main, false, setup);
                }
                Category::Saves => {
                    self.draw_saves(canvas, text, theme, u, main, false, setup);
                }
                Category::Server => self.draw_server(canvas, text, theme, u, main, setup, settings),
                Category::Docs => {
                    self.draw_docs(canvas, text, theme, u, main, false, setup);
                }
                Category::About => self.draw_about(canvas, text, theme, u, main, setup),
            }
        } else {
            // Focused sub-page (Folders, Browser, Regions).
            let width = (body.w - 44.0 * u).min(900.0 * u);
            let left = (body.w - width) / 2.0;
            let mut top = body.y + 18.0 * u;
            let about = setup.about();
            if !about.is_empty() {
                for line in text.wrap(&about, 11.5 * u, Face::Mono, width, 2) {
                    top += 17.0 * u;
                    text.draw(canvas, (left, top), &line, 11.5 * u, Face::Mono, f.dim);
                }
                top += 12.0 * u;
            }
            if let Some(browser) = setup.browser() {
                top = self.draw_location(canvas, text, theme, u, (left, top, width), browser);
            }
            let area =
                Rect::new(left, top, width, (body.y + body.h - top - 12.0 * u).max(120.0 * u));
            let rows = setup.rows(settings);
            self.draw_rows(canvas, text, theme, u, area, &rows, setup.shown_chosen());
        }

        if let Some(confirm) = &setup.confirm {
            self.draw_confirm(canvas, text, theme, u, size, confirm);
        } else if let Some(pair) = &setup.server_pair {
            self.draw_server_pair_modal(canvas, text, theme, u, size, setup, pair);
        } else if let Some(ck) = &setup.create_key {
            self.draw_create_key_modal(canvas, text, theme, u, size, ck);
        } else if let Some(pe) = &setup.profile_edit {
            self.draw_profile_edit_modal(canvas, text, theme, u, size, pe);
        } else if setup.qr_open {
            self.draw_qr_modal(canvas, text, theme, u, size, setup);
        }
    }

    /// Draws active background notifications inside Settings (artwork/metadata scrape progress,
    /// library rescan/identification progress, or core update progress), matching main play.
    /// Returns the vertical height consumed (including spacing below the strip), or `0.0` when idle.
    fn draw_background_notice(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        span: (f32, f32, f32),
        setup: &Setup,
    ) -> f32 {
        let (x, y, w) = span;
        let bh = crate::meta_ui::SCAN_STRIP_H * u;
        let bar = Rect::new(x, y, w, bh);
        if let Some(notice) = &setup.facts.rescan_notice {
            canvas.push_region(
                forge_app::ui_inspect::UiRegionKind::Toast,
                "settings_bg_notice",
                "Library Rescan Status",
                bar,
            );
            crate::meta_ui::draw_rescan_strip(
                canvas,
                text,
                theme,
                u,
                bar,
                notice,
                setup.facts.rescan_phase_secs,
            );
            return bh + 10.0 * u;
        }
        if let Some(banner) = &setup.facts.scan_banner {
            canvas.push_region(
                forge_app::ui_inspect::UiRegionKind::Toast,
                "settings_bg_notice",
                "Background Activity",
                bar,
            );
            match banner {
                crate::meta_ui::ScanBanner::Scrape(progress) => {
                    let mut scan_hits = Vec::new();
                    crate::meta_ui::draw_scan_strip(
                        canvas,
                        text,
                        theme,
                        u,
                        bar,
                        progress,
                        &mut scan_hits,
                    );
                    self.hits.extend(scan_hits.into_iter().map(|(r, h)| (r, Hit::Scan(h))));
                }
                crate::meta_ui::ScanBanner::Identify(progress) => {
                    crate::meta_ui::draw_identify_strip(canvas, text, theme, u, bar, progress);
                }
            }
            return bh + 10.0 * u;
        }
        if setup.category != Category::Cores
            && matches!(setup.facts.core_snapshot.phase, crate::cores::UpdatePhase::Updating { .. })
        {
            canvas.push_region(
                forge_app::ui_inspect::UiRegionKind::Toast,
                "settings_bg_notice",
                "Core Update Activity",
                bar,
            );
            crate::meta_ui::draw_core_update_strip(
                canvas,
                text,
                theme,
                u,
                bar,
                &setup.facts.core_snapshot.phase,
            );
            return bh + 10.0 * u;
        }
        0.0
    }

    /// FORGE-01 "Restart required" strip; returns the next free `y`.
    fn draw_f01_restart(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        f: &F01,
        setup: &Setup,
        banner: Rect,
        u: f32,
    ) -> f32 {
        let warn = if f.light { Rgba::hex(0xa16207) } else { Rgba::hex(0xfacc15) };
        canvas.rounded(banner, 3.0 * u, warn.alpha(26));
        canvas.outline(banner, 3.0 * u, 1.0, warn);
        canvas.fill(Rect::new(banner.x, banner.y, 3.0 * u, banner.h), warn);
        let label = if setup.facts.android { "CLOSE TO RESTART" } else { "RESTART NOW" };
        let btn_w = text.width(label, 11.0 * u, Face::MonoBold) + 26.0 * u;
        let btn = Rect::new(
            banner.x + banner.w - btn_w - 5.0 * u,
            banner.y + 5.0 * u,
            btn_w,
            banner.h - 10.0 * u,
        );
        let msg = format!(
            "RESTART REQUIRED \u{b7} {}",
            setup.facts.restart_required.join(", ").to_uppercase()
        );
        let fit = text.fit(&msg, 11.0 * u, Face::MonoBold, (btn.x - banner.x - 24.0 * u).max(60.0));
        text.draw(
            canvas,
            (banner.x + 14.0 * u, banner.y + banner.h * 0.5 + 4.0 * u),
            &fit,
            11.0 * u,
            Face::MonoBold,
            warn,
        );
        canvas.rounded(btn, 2.0 * u, warn);
        text.draw_centred(
            canvas,
            (btn.x + btn.w * 0.5, btn.y + btn.h * 0.5 + 4.0 * u),
            label,
            11.0 * u,
            Face::MonoBold,
            Rgba::hex(0x0b0d10),
        );
        self.hits.push((btn, Hit::RestartApp));
        banner.y + banner.h + 12.0 * u
    }

    /// FORGE-01 left subsystem navigation (`SUBSYSTEMS 8/8`, `01`..`08`).
    fn draw_f01_nav(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        f: &F01,
        setup: &Setup,
        nav: Rect,
        u: f32,
    ) {
        canvas.fill(nav, f.surface);
        canvas.fill(Rect::new(nav.x + nav.w - 1.0, nav.y, 1.0, nav.h), f.border);
        let pad = 8.0 * u;
        let inner_x = nav.x + pad;
        let inner_w = nav.w - pad * 2.0;
        let head_y = nav.y + 10.0 * u;
        let hdr_col = if setup.sidebar_focus { f.accent } else { f.muted };
        text.draw(
            canvas,
            (inner_x + 8.0 * u, head_y + 15.0 * u),
            crate::i18n::t("settings.chrome.f01_subsystems"),
            10.0 * u,
            Face::MonoBold,
            hdr_col,
        );
        let cats = Category::visible(setup.facts.android);
        let cnt = format!("{}/{}", cats.len(), cats.len());
        let cw = text.width(&cnt, 10.0 * u, Face::MonoBold);
        text.draw(
            canvas,
            (inner_x + inner_w - 8.0 * u - cw, head_y + 15.0 * u),
            &cnt,
            10.0 * u,
            Face::MonoBold,
            f.muted,
        );
        canvas.fill(Rect::new(inner_x, head_y + 26.0 * u, inner_w, 1.0), f.border);

        let restore_focus = setup.sidebar_restore_focus;
        let rst_h = 34.0 * u;
        let top = head_y + 32.0 * u;
        let avail = nav.y + nav.h - pad - rst_h - 10.0 * u - top;
        let row_h = ((avail / cats.len() as f32) - 4.0 * u).clamp(30.0 * u, 40.0 * u);
        for (i, &cat) in cats.iter().enumerate() {
            let r = Rect::new(inner_x, top + i as f32 * (row_h + 4.0 * u), inner_w, row_h);
            let is_active = cat == setup.category && !restore_focus;
            if is_active {
                canvas.rounded(r, 3.0 * u, f.surface2);
                canvas.outline(r, 3.0 * u, 1.0, f.border_hi);
                canvas.fill(Rect::new(r.x, r.y, 3.0 * u, r.h), f.accent);
                if setup.sidebar_focus {
                    canvas.outline(r, 3.0 * u, (2.0 * u).max(1.5), f.accent);
                }
            }
            let by = r.y + r.h * 0.5 + 4.5 * u;
            text.draw(
                canvas,
                (r.x + 13.0 * u, by - 0.5 * u),
                &format!("{:02}", i + 1),
                10.0 * u,
                Face::Mono,
                if is_active { f.accent } else { f.muted },
            );
            let label = text.fit(cat.label(), 12.5 * u, Face::Bold, r.w - 48.0 * u);
            text.draw(
                canvas,
                (r.x + 38.0 * u, by),
                &label,
                12.5 * u,
                Face::Bold,
                if is_active { f.ink } else { f.dim },
            );
            self.hits.push((r, Hit::Category(cat)));
        }

        let last_bottom = top + cats.len() as f32 * (row_h + 4.0 * u);
        let rr = Rect::new(inner_x, nav.y + nav.h - pad - rst_h, inner_w, rst_h);
        if rr.y > last_bottom + 4.0 * u {
            let rst_foc = setup.sidebar_focus && restore_focus;
            canvas.rounded(rr, 3.0 * u, f.danger.alpha(if rst_foc { 52 } else { 20 }));
            canvas.outline(
                rr,
                3.0 * u,
                if rst_foc { (2.0 * u).max(1.5) } else { 1.0 },
                if rst_foc { f.accent } else { f.danger.alpha(150) },
            );
            let lbl_up = crate::i18n::t("settings.appearance.restore_defaults").to_uppercase();
            let lbl = text.fit(&lbl_up, 10.5 * u, Face::MonoBold, rr.w - 12.0 * u);
            text.draw_centred(
                canvas,
                (rr.x + rr.w * 0.5, rr.y + rr.h * 0.5 + 3.8 * u),
                &lbl,
                10.5 * u,
                Face::MonoBold,
                if rst_foc { f.ink } else { f.danger },
            );
            self.hits.push((rr, Hit::RestoreGeneralDefaults));
        }
    }

    /// FORGE-01 30px footer: kbd chip prompts left, config telemetry right (or a toast).
    #[allow(clippy::too_many_arguments)]
    fn draw_f01_footer(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        f: &F01,
        setup: &Setup,
        settings: &Settings,
        foot: Rect,
        u: f32,
    ) {
        canvas.fill(foot, f.surface);
        canvas.fill(Rect::new(foot.x, foot.y, foot.w, 1.0), f.border);
        let mid = foot.y + foot.h * 0.5;
        let mod_count = Category::visible_for(setup.facts.android, setup.facts.server_mode).len();
        let stat = format!("CONFIG SYNCED \u{b7} ALL {mod_count} SUBSYSTEMS READY");
        let sw = text.width(&stat, 10.0 * u, Face::MonoBold);
        let sx = foot.x + foot.w - 16.0 * u - sw;
        let mut x = foot.x + 16.0 * u;
        if let Some(said) = &setup.said {
            let said_up = said.to_uppercase();
            let fit = text.fit(&said_up, 10.5 * u, Face::MonoBold, sx - x - 40.0 * u);
            canvas.fill(Rect::new(x, mid - 4.0 * u, 8.0 * u, 8.0 * u), f.accent);
            text.draw(
                canvas,
                (x + 14.0 * u, mid + 3.8 * u),
                &fit,
                10.5 * u,
                Face::MonoBold,
                f.accent,
            );
        } else {
            for (chip, label, accent) in f01_hints(setup, settings) {
                let lw = text.width(&label, 10.0 * u, Face::Mono);
                let chip_w = text.width(&chip, 10.0 * u, Face::MonoBold) + 10.0 * u;
                if x + chip_w + 6.0 * u + lw > sx - 24.0 * u {
                    break;
                }
                let cw = f01_chip(canvas, text, f, (x, mid), &chip, accent, u);
                x += cw + 6.0 * u;
                text.draw(canvas, (x, mid + 3.6 * u), &label, 10.0 * u, Face::Mono, f.dim);
                x += lw + 18.0 * u;
            }
        }
        canvas.fill(Rect::new(sx - 13.0 * u, mid - 3.0 * u, 6.0 * u, 6.0 * u), f.ok);
        text.draw(canvas, (sx, mid + 3.6 * u), &stat, 10.0 * u, Face::MonoBold, f.muted);
    }

    /// FORGE-01 rows: grouped into machined panels with cyan mono titles and hairline rows.
    #[allow(clippy::too_many_arguments)]
    fn draw_rows_f01(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        rows: &[Row],
        chosen: usize,
    ) {
        let f = F01::of(theme);
        let row_h_of = |r: &Row| row_height_f01(r, u, area.w);
        let (head_h, pad_b) = (F01_HEAD_H * u, F01_PAD_B * u);
        let F01Rows { starts, panels, whole } = f01_layout(u, area.w, rows);
        if self.follow
            && let Some(&start) = starts.get(chosen)
        {
            let h =
                if rows[chosen].kind == Kind::Heading { head_h } else { row_h_of(&rows[chosen]) };
            // Keep the panel title visible when the first row of a panel is chosen.
            let top = if chosen > 0 && rows[chosen - 1].kind == Kind::Heading {
                starts[chosen - 1]
            } else {
                start
            };
            if top < self.scrolled {
                self.scrolled = top;
            } else if start + h + pad_b > self.scrolled + area.h {
                self.scrolled = start + h + pad_b - area.h;
            }
        }
        self.max_scroll = (whole - area.h).max(0.0);
        self.scrolled = self.scrolled.clamp(0.0, self.max_scroll);
        let off = area.y - (self.scrolled + self.scroll_over.offset);
        canvas.push_scroll_clip(area);
        for &(p0, p1, head) in &panels {
            let pr = Rect::new(area.x, off + p0, area.w, p1 - p0);
            if pr.y + pr.h < area.y || pr.y > area.y + area.h {
                continue;
            }
            canvas.rounded(pr, 3.0 * u, f.surface);
            canvas.outline(pr, 3.0 * u, 1.0, f.border);
            if let Some(hi) = head {
                let hy = pr.y + 22.0 * u;
                let title = rows[hi].label.to_uppercase();
                let fit = text.fit(&title, 10.5 * u, Face::MonoBold, pr.w - 28.0 * u);
                text.draw(canvas, (pr.x + 14.0 * u, hy), &fit, 10.5 * u, Face::MonoBold, f.accent2);
                // Row count on the right of the panel title.
                let n = rows[hi + 1..].iter().take_while(|r| r.kind != Kind::Heading).count();
                let cnt = format!("{n:02}");
                let cw = text.width(&cnt, 10.0 * u, Face::Mono);
                text.draw(
                    canvas,
                    (pr.x + pr.w - 14.0 * u - cw, hy),
                    &cnt,
                    10.0 * u,
                    Face::Mono,
                    f.muted,
                );
            }
        }
        let touch_min = if self.is_mobile_mode() { 36.0 * u } else { 1.0 };
        for (at, row) in rows.iter().enumerate() {
            if row.kind == Kind::Heading {
                continue;
            }
            let y = off + starts[at];
            let row_h = row_h_of(row);
            let hit_y0 = y.max(area.y);
            let hit_y1 = (y + row_h).min(area.y + area.h);
            if hit_y1 <= hit_y0 {
                continue;
            }
            let rect = Rect::new(area.x + 1.0, y, area.w - 2.0, row_h);
            let first_in_panel = at == 0 || rows[at - 1].kind == Kind::Heading;
            if !first_in_panel {
                canvas.fill(Rect::new(rect.x + 14.0 * u, rect.y, rect.w - 28.0 * u, 1.0), f.border);
            }
            let sel = at == chosen;
            if sel {
                let sr = Rect::new(
                    rect.x + 4.0 * u,
                    rect.y + 2.0 * u,
                    rect.w - 8.0 * u,
                    rect.h - 4.0 * u,
                );
                canvas.rounded(sr, 3.0 * u, f.surface2);
                canvas.outline(sr, 3.0 * u, (2.0 * u).max(1.5), f.accent);
                canvas.fill(Rect::new(sr.x, sr.y, 3.0 * u, sr.h), f.accent);
            }
            let by = rect.y + rect.h * 0.5 + 5.0 * u;
            let mut lx = rect.x + 16.0 * u;
            if let Some(ic) = row.icon {
                text.draw(
                    canvas,
                    (lx, by + 1.0 * u),
                    ic,
                    16.0 * u,
                    Face::Icons,
                    if sel { f.accent } else { f.muted },
                );
                lx += 28.0 * u;
            }
            let mut rx = rect.x + rect.w - 16.0 * u;
            let mut row_hit_right = rect.x + rect.w;
            match row.kind {
                Kind::Switch(on) => {
                    let sw = Rect::new(
                        rx - 44.0 * u,
                        rect.y + (rect.h - 22.0 * u) * 0.5,
                        44.0 * u,
                        22.0 * u,
                    );
                    f01_toggle(canvas, theme, sw, on, u);
                    let st = if on { "ON" } else { "OFF" };
                    let stw = text.width(st, 10.0 * u, Face::MonoBold);
                    text.draw(
                        canvas,
                        (sw.x - 8.0 * u - stw, by - 1.0 * u),
                        st,
                        10.0 * u,
                        Face::MonoBold,
                        if on { f.accent } else { f.muted },
                    );
                    rx = sw.x - stw - 20.0 * u;
                }
                Kind::Opens => {
                    text.draw(
                        canvas,
                        (rx - 12.0 * u, by),
                        ui::CARET_RIGHT,
                        14.0 * u,
                        Face::Icons,
                        f.dim,
                    );
                    rx -= 24.0 * u;
                }
                Kind::Choice => {
                    text.draw(
                        canvas,
                        (rx - 12.0 * u, by),
                        ui::CARET_RIGHT,
                        14.0 * u,
                        Face::Icons,
                        f.accent,
                    );
                    rx -= 24.0 * u;
                }
                Kind::Folder => {
                    let rw = 86.0 * u;
                    let rh = 38.0 * u;
                    let rr = Rect::new(rx - rw, rect.y + (rect.h - rh) * 0.5, rw, rh);
                    canvas.rounded(rr, 2.0 * u, f.danger.alpha(22));
                    canvas.outline(rr, 2.0 * u, 1.0, f.danger.alpha(170));
                    text.draw_centred(
                        canvas,
                        (rr.x + rr.w * 0.5, rr.y + rr.h * 0.5 + 3.8 * u),
                        "REMOVE",
                        10.5 * u,
                        Face::MonoBold,
                        f.danger,
                    );
                    let ry0 = rr.y.max(area.y);
                    let ry1 = (rr.y + rr.h).min(area.y + area.h);
                    if ry1 - ry0 >= touch_min {
                        self.hits.push((
                            Rect::new(rr.x, ry0, rr.w, ry1 - ry0),
                            Hit::Row(at, Part::Remove),
                        ));
                    }
                    row_hit_right = (rr.x - 4.0 * u).max(rect.x + 24.0 * u);
                    rx = rr.x - 12.0 * u;
                }
                Kind::Region(rank, held) => {
                    let bw = 32.0 * u;
                    let bh = rect.h - 14.0 * u;
                    let dn = Rect::new(rx - bw, rect.y + 7.0 * u, bw, bh);
                    let up = Rect::new(dn.x - bw - 4.0 * u, rect.y + 7.0 * u, bw, bh);
                    for (r, glyph) in [(up, "^"), (dn, "v")] {
                        canvas.rounded(r, 2.0 * u, f.surface2);
                        canvas.outline(r, 2.0 * u, 1.0, f.border_hi);
                        text.draw_centred(
                            canvas,
                            (r.x + r.w * 0.5, r.y + r.h * 0.5 + 4.0 * u),
                            glyph,
                            12.0 * u,
                            Face::MonoBold,
                            f.ink,
                        );
                    }
                    let uy0 = up.y.max(area.y);
                    let uy1 = (up.y + up.h).min(area.y + area.h);
                    if uy1 - uy0 >= touch_min {
                        self.hits
                            .push((Rect::new(up.x, uy0, up.w, uy1 - uy0), Hit::Row(at, Part::Up)));
                        self.hits.push((
                            Rect::new(dn.x, uy0, dn.w, uy1 - uy0),
                            Hit::Row(at, Part::Down),
                        ));
                    }
                    row_hit_right = (up.x - 4.0 * u).max(rect.x + 24.0 * u);
                    rx = up.x - 12.0 * u;
                    let badge = if held { format!("#{rank} MOVING") } else { format!("#{rank}") };
                    let bw2 = text.width(&badge, 11.0 * u, Face::MonoBold);
                    text.draw(
                        canvas,
                        (rx - bw2, by - 1.0 * u),
                        &badge,
                        11.0 * u,
                        Face::MonoBold,
                        if held { f.accent } else { f.dim },
                    );
                    rx -= bw2 + 12.0 * u;
                }
                _ => {}
            }
            if hit_y1 - hit_y0 >= touch_min {
                self.hits.push((
                    Rect::new(
                        rect.x,
                        hit_y0,
                        (row_hit_right - rect.x).max(24.0 * u),
                        hit_y1 - hit_y0,
                    ),
                    Hit::Row(at, Part::Row),
                ));
            }
            if area.w < 520.0 * u && !row.value.is_empty() {
                let top = rect.y + 25.0 * u;
                let lbl = text.fit(&row.label, 14.0 * u, Face::Bold, (rx - lx).max(60.0 * u));
                text.draw(canvas, (lx, top), &lbl, 14.0 * u, Face::Bold, f.ink);
                let val_fit = text.fit(&row.value, 11.0 * u, Face::Mono, (rx - lx).max(60.0 * u));
                text.draw(canvas, (lx, top + 18.0 * u), &val_fit, 11.0 * u, Face::Mono, f.dim);
                continue;
            }
            if !row.value.is_empty() {
                let max_w = (rect.w * 0.42).max(80.0 * u);
                let val_fit = text.fit(&row.value, 11.5 * u, Face::Mono, max_w);
                let fw = text.width(&val_fit, 11.5 * u, Face::Mono);
                text.draw(canvas, (rx - fw, by - 1.0 * u), &val_fit, 11.5 * u, Face::Mono, f.dim);
                rx -= fw + 14.0 * u;
            }
            let lbl = text.fit(&row.label, 14.0 * u, Face::Bold, (rx - lx).max(60.0 * u));
            text.draw(canvas, (lx, by), &lbl, 14.0 * u, Face::Bold, f.ink);
        }
        canvas.pop_clip();
    }
}

impl SetupView {
    /// FORGE-01 mobile header: square back key, deck title and mono telemetry.
    #[allow(clippy::too_many_arguments)]
    fn draw_f01_mobile_header(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        setup: &Setup,
        fm: crate::mobile::FrameMetrics,
        header_h: f32,
        compact: bool,
    ) -> (f32, f32) {
        let f = F01::of(theme);
        let (size, safe, u) = (fm.size, fm.safe, fm.u);
        let pad = 12.0 * u;
        let header_bottom = safe.y + header_h;
        canvas.fill(Rect::new(0.0, 0.0, size.0, header_bottom), f.surface);
        canvas.fill(Rect::new(0.0, header_bottom - 1.0, size.0, 1.0), f.border);
        canvas.fill(Rect::new(0.0, 0.0, size.0, (2.0 * u).max(2.0)), f.accent);
        if !setup.facts.is_fullscreen && !setup.facts.android && crate::OWN_WINDOW {
            self.hits.push((Rect::new(0.0, 0.0, size.0, header_bottom), Hit::TitleBarDrag));
        }
        let back_s = 44.0 * u;
        let back_r = Rect::new(safe.x + pad, safe.y + (header_h - back_s) * 0.5, back_s, back_s);
        canvas.rounded(back_r, 3.0 * u, f.surface2);
        canvas.outline(back_r, 3.0 * u, 1.0, f.border_hi);
        text.draw_centred(
            canvas,
            (back_r.x + back_r.w * 0.5, back_r.y + back_r.h * 0.5 + 6.0 * u),
            ui::ARROW_LEFT,
            17.0 * u,
            Face::Icons,
            f.ink,
        );
        self.hits.push((back_r, Hit::Back));

        let title_right = if !fm.portrait
            && !setup.facts.is_fullscreen
            && !setup.facts.android
            && crate::OWN_WINDOW
        {
            let ([min_r, max_r, close_r], next_right) = crate::draw::draw_window_controls(
                canvas,
                text,
                Rect::new(0.0, safe.y, size.0, header_h),
                u,
                setup.facts.is_maximized,
                &theme.colours,
            );
            self.hits.push((min_r, Hit::WinMinimize));
            self.hits.push((max_r, Hit::WinMaximize));
            self.hits.push((close_r, Hit::WinClose));
            next_right
        } else {
            safe.x + safe.w - pad
        };
        let main_page = matches!(setup.page, Page::Main);
        let tx = back_r.x + back_r.w + 12.0 * u;
        if compact && main_page {
            // Short landscape phones: the module rail lives in the header row itself.
            return (tx - 4.0 * u, title_right - 8.0 * u);
        }
        let title_w = (title_right - tx).max(80.0 * u);
        let title =
            if main_page { "SYSTEM ENGINEERING DECK".into() } else { setup.title().to_uppercase() };
        let fit = text.fit(&title, 15.0 * u, Face::Bold, title_w);
        text.draw(
            canvas,
            (tx, safe.y + header_h * 0.5 - 1.0 * u),
            &fit,
            15.0 * u,
            Face::Bold,
            f.ink,
        );
        let tele = if main_page {
            let total_cats = Category::visible(setup.facts.android).len();
            format!(
                "MODULE {:02}/{:02} \u{b7} AUTO-PERSISTED",
                f01_index(setup.category, setup.facts.android),
                total_cats
            )
        } else {
            "SUBSYSTEM DETAIL \u{b7} AUTO-PERSISTED".into()
        };
        let tfit = text.fit(&tele, 9.5 * u, Face::Mono, title_w);
        text.draw(
            canvas,
            (tx, safe.y + header_h * 0.5 + 14.0 * u),
            &tfit,
            9.5 * u,
            Face::Mono,
            if main_page { f.accent } else { f.dim },
        );
        (tx, title_right)
    }

    /// FORGE-01 mobile module rail: horizontally swipeable `01 Library` .. `08 About` keys.
    #[allow(clippy::too_many_arguments)]
    fn draw_f01_mobile_rail(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        strip: Rect,
        active: Category,
        sidebar_focus: bool,
        in_header: bool,
        mobile_bundled: bool,
    ) {
        let f = F01::of(theme);
        if !in_header {
            canvas.fill(Rect::new(0.0, strip.y, canvas.size().0, strip.h), f.surface);
            canvas.fill(Rect::new(0.0, strip.y + strip.h - 1.0, canvas.size().0, 1.0), f.border);
        }
        let pad = if in_header { 4.0 * u } else { 8.0 * u };
        let gap = 6.0 * u;
        let chip_h = 44.0 * u;
        let chip_y = strip.y + (strip.h - chip_h) * 0.5;
        let cats = Category::visible(mobile_bundled);
        let widths: Vec<f32> = cats
            .iter()
            .map(|cat| {
                text.width(cat.label(), 12.5 * u, Face::Bold)
                    + text.width("00", 10.0 * u, Face::Mono)
                    + 34.0 * u
            })
            .collect();
        let mut whole: f32 = widths.iter().map(|w| w + gap).sum::<f32>() - gap;
        let view_w = (strip.w - pad * 2.0).max(40.0 * u);
        // Wide handhelds: stretch the keys so the rail spans the whole row.
        let mut widths = widths;
        if whole < view_w {
            let extra = (view_w - whole) / cats.len() as f32;
            widths.iter_mut().for_each(|w| *w += extra);
            whole = view_w;
        }
        self.cat_max_scroll = (whole - view_w).max(0.0);
        if self.last_mobile_cat != Some(active) {
            self.last_mobile_cat = Some(active);
            let mut ax = 0.0f32;
            for (&cat, &w) in cats.iter().zip(&widths) {
                if cat == active {
                    if ax < self.cat_scroll {
                        self.cat_scroll = ax;
                    } else if ax + w > self.cat_scroll + view_w {
                        self.cat_scroll = ax + w - view_w;
                    }
                    break;
                }
                ax += w + gap;
            }
        }
        self.cat_scroll = self.cat_scroll.clamp(0.0, self.cat_max_scroll);
        let clip = if in_header {
            Rect::new(strip.x + pad, strip.y, view_w, strip.h)
        } else {
            Rect::new(0.0, strip.y, canvas.size().0, strip.h)
        };
        canvas.push_scroll_clip(clip);
        let clip_right = clip.x + clip.w;
        let mut x = strip.x + pad - (self.cat_scroll + self.cat_over.offset);
        for (i, (&cat, &w)) in cats.iter().zip(&widths).enumerate() {
            let key = Rect::new(x, chip_y, w, chip_h);
            if key.x + key.w >= clip.x && key.x <= clip_right {
                let is_active = cat == active;
                canvas.rounded(key, 3.0 * u, if is_active { f.surface2 } else { f.bg });
                canvas.outline(key, 3.0 * u, 1.0, if is_active { f.border_hi } else { f.border });
                if is_active {
                    canvas.fill(Rect::new(key.x, key.y, 3.0 * u, key.h), f.accent);
                    if sidebar_focus {
                        canvas.outline(key, 3.0 * u, (2.0 * u).max(1.5), f.accent);
                    }
                }
                let by = key.y + key.h * 0.5 + 4.5 * u;
                let idx = format!("{:02}", i + 1);
                let idx_x = key.x + 12.0 * u;
                let iw = text.draw(
                    canvas,
                    (idx_x, by - 0.5 * u),
                    &idx,
                    10.0 * u,
                    Face::Mono,
                    if is_active { f.accent } else { f.muted },
                );
                let lbl_x = idx_x + iw + 8.0 * u;
                let lbl_room = (key.x + key.w - lbl_x - 6.0 * u).max(16.0 * u);
                let lfit = text.fit(cat.label(), 12.5 * u, Face::Bold, lbl_room);
                text.draw(
                    canvas,
                    (lbl_x, by),
                    &lfit,
                    12.5 * u,
                    Face::Bold,
                    if is_active { f.ink } else { f.dim },
                );
                let x0 = key.x.max(strip.x);
                let x1 = (key.x + key.w).min(strip.x + strip.w);
                // Keys scrolled almost out of the rail stay visible but untappable slivers.
                if x1 - x0 >= 36.0 * u {
                    self.hits.push((Rect::new(x0, strip.y, x1 - x0, strip.h), Hit::Category(cat)));
                }
            }
            x += w + gap;
        }
        let fade_w = 22.0 * u;
        if self.cat_scroll > 1.0 {
            canvas.fade_h(Rect::new(clip.x, strip.y, fade_w, strip.h - 1.0), f.surface, true);
        }
        if self.cat_scroll < self.cat_max_scroll - 1.0 {
            canvas.fade_h(
                Rect::new(clip.x + clip.w - fade_w, strip.y, fade_w, strip.h - 1.0),
                f.surface,
                false,
            );
        }
        canvas.pop_clip();
    }

    /// FORGE-01 compact mobile section head (`01 // LIBRARY & ROM FOLDERS`); returns its height.
    #[allow(clippy::too_many_arguments)]
    fn draw_f01_mobile_head(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        (x, y, w): (f32, f32, f32),
        cat: Category,
        mobile_bundled: bool,
    ) -> f32 {
        let f = F01::of(theme);
        let (head, _) = f01_section(cat);
        let h2 = format!("{:02} // {}", f01_index(cat, mobile_bundled), head);
        let fit = text.fit(&h2, 14.0 * u, Face::Bold, w);
        text.draw(canvas, (x, y + 17.0 * u), &fit, 14.0 * u, Face::Bold, f.ink);
        canvas.fill(Rect::new(x, y + 26.0 * u, w, (2.0 * u).max(2.0)), f.border);
        36.0 * u
    }
}

/// Content-space `(top, bottom)` band of a [`ServerAction`] inside [`SetupView::draw_server`],
/// used to keep gamepad focus scrolled smoothly into view.
#[allow(clippy::too_many_arguments)]
fn server_action_y_band(
    act: ServerAction,
    heights: (f32, f32, f32, f32, f32, f32, f32, f32, f32, f32),
    gap: f32,
    row_h: f32,
    prof_row_h: f32,
    login_row_h: f32,
    u: f32,
    connected: bool,
    is_admin: bool,
    show_local: bool,
    _settings: &Settings,
    info: &crate::setup::ServerInfo,
) -> Option<(f32, f32)> {
    let (ov_h, client_h, src_h, prof_h, k_h, f_h, sc_h, cache_h, rooms_h, qr_banner_h) = heights;
    let mut y = 0.0;

    // 1. Overview card
    if matches!(act, ServerAction::SignOut) {
        return Some((y + 25.0 * u, y + 59.0 * u));
    }
    y += ov_h + gap;

    // 1b. Native Desktop & Mobile App card (web host only)
    if client_h > 0.0 {
        if matches!(act, ServerAction::DownloadClient) {
            return Some((y + 25.0 * u, y + 59.0 * u));
        }
        y += client_h + gap;
    }

    // 2. Saved sources card
    match act {
        ServerAction::PairServer => return Some((y + 12.0 * u, y + 42.0 * u)),
        ServerAction::UseLocal => {
            let sy = y + 52.0 * u;
            return Some((sy, sy + row_h));
        }
        ServerAction::SelectSaved(i) | ServerAction::RemoveSaved(i) => {
            let offset = usize::from(show_local) + i;
            let sy = y + 52.0 * u + offset as f32 * (row_h + 6.0 * u);
            return Some((sy, sy + row_h));
        }
        _ => {}
    }
    y += src_h + gap;

    // 3. Profiles card
    if prof_h > 0.0 {
        match act {
            ServerAction::CreateProfile => return Some((y + 12.0 * u, y + 42.0 * u)),
            ServerAction::RegenerateProfileKey(i)
            | ServerAction::EditProfile(i)
            | ServerAction::DeleteProfile(i) => {
                let py = y + 52.0 * u + i as f32 * (prof_row_h + 6.0 * u);
                return Some((py, py + prof_row_h));
            }
            _ => {}
        }
        y += prof_h + gap;
    }

    // 4. Keys card
    if k_h > 0.0 {
        match act {
            ServerAction::CreateKey => return Some((y + 12.0 * u, y + 42.0 * u)),
            ServerAction::OpenQr | ServerAction::CopyQr | ServerAction::DismissKey => {
                let ky = y + 52.0 * u;
                return Some((ky, ky + 114.0 * u));
            }
            ServerAction::RevokeKey(i) => {
                let vis_idx = info
                    .keys
                    .iter()
                    .enumerate()
                    .filter(|(_, k)| is_admin || !k.is_profile_key)
                    .position(|(idx, _)| idx == i)
                    .unwrap_or(0);
                let ky = y + 52.0 * u + qr_banner_h + vis_idx as f32 * (row_h + 6.0 * u);
                return Some((ky, ky + row_h));
            }
            _ => {}
        }
        y += k_h + gap;
    }

    // 5. Folders card
    if f_h > 0.0 {
        match act {
            ServerAction::AddFolder | ServerAction::Rescan => {
                return Some((y + 12.0 * u, y + 42.0 * u));
            }
            ServerAction::RemoveFolder(i) => {
                let fy = y + 52.0 * u + i as f32 * (row_h + 6.0 * u);
                return Some((fy, fy + row_h));
            }
            _ => {}
        }
        y += f_h + gap;
    }

    // 6. Scraper card
    if sc_h > 0.0 {
        if matches!(act, ServerAction::OpenMetadata | ServerAction::ScrapeMissing) {
            return Some((y + 24.0 * u, y + 58.0 * u));
        }
        y += sc_h + gap;
    }

    // 7. Cache card
    if cache_h > 0.0 {
        if matches!(act, ServerAction::ClearCache) {
            return Some((y + 24.0 * u, y + 58.0 * u));
        }
        y += cache_h + gap;
    }

    // 7b. Live Rooms card
    if rooms_h > 0.0 {
        if matches!(act, ServerAction::LiveRooms) {
            return Some((y + 24.0 * u, y + 60.0 * u));
        }
        y += rooms_h + gap;
    }

    // 8. Sign-in card
    if connected && is_admin {
        match act {
            ServerAction::RefreshSignIn | ServerAction::TestProxy | ServerAction::TestOidc => {
                return Some((y + 14.0 * u, y + 42.0 * u));
            }
            ServerAction::ToggleSignIn(s_idx) | ServerAction::EditSignIn(s_idx) => {
                let sy =
                    y + 58.0 * u + 6.0 * 20.0 * u + 26.0 * u + s_idx as f32 * (row_h + 4.0 * u);
                return Some((sy, sy + row_h));
            }
            ServerAction::EditNewUserPolicy => {
                let s_len = info.signin.as_ref().map_or(0, |si| si.settings.len());
                let sy =
                    y + 58.0 * u + 6.0 * 20.0 * u + 26.0 * u + s_len as f32 * (row_h + 4.0 * u);
                return Some((sy, sy + row_h));
            }
            ServerAction::EditLoginProfile(index) | ServerAction::PatchProfile { index, .. } => {
                let s_len = info.signin.as_ref().map_or(0, |si| si.settings.len() + 1);
                let sy = y
                    + 58.0 * u
                    + 6.0 * 20.0 * u
                    + 26.0 * u
                    + s_len as f32 * (row_h + 4.0 * u)
                    + 26.0 * u
                    + index as f32 * (login_row_h + 4.0 * u);
                return Some((sy, sy + login_row_h));
            }
            _ => {}
        }
    }

    None
}

/// Controller prompts shown in the Settings bottom bar for the current page, focus, and row.
fn bottom_hints(setup: &Setup, settings: &Settings) -> Vec<(&'static str, &'static str)> {
    use crate::i18n::t;
    if setup.confirm.is_some() {
        return vec![
            (prompt::DPAD, t("settings.chrome.choose")),
            (prompt::A, t("common.confirm")),
            (prompt::B, t("common.cancel")),
        ];
    }
    if setup.qr_open {
        return vec![
            (prompt::DPAD, t("settings.chrome.app_browser")),
            (prompt::X, t("common.copy")),
            (prompt::B, t("common.close")),
        ];
    }
    match setup.page {
        Page::Main if setup.sidebar_focus => {
            let enter = if setup.sidebar_restore_focus {
                t("game_menu.restore_defaults")
            } else {
                t("settings.chrome.enter")
            };
            vec![
                (prompt::DPAD, t("settings.chrome.categories")),
                (prompt::A, enter),
                (prompt::B, t("common.close")),
            ]
        }
        Page::Main if setup.category == Category::Library => {
            let rows = setup.rows(settings);
            let mut out = vec![(prompt::DPAD, t("settings.chrome.navigate"))];
            if let Some((is_x, label)) = rows.get(setup.chosen).and_then(Row::gamepad_hint) {
                out.push((if is_x { prompt::X } else { prompt::A }, label));
            }
            out.push((prompt::B, t("settings.chrome.sidebar")));
            out
        }
        Page::Main if setup.category == Category::Server => {
            let mut out = vec![(prompt::DPAD, t("settings.chrome.navigate"))];
            if let Some(act) = setup.focused_server_action(settings) {
                out.push((prompt::A, act.label()));
            }
            out.push((prompt::B, t("settings.chrome.sidebar")));
            out
        }
        Page::Main if setup.category == Category::Cores => {
            let mut out = vec![(prompt::DPAD, t("settings.chrome.navigate"))];
            if setup.cores_selected == 0 {
                if setup.chooses_cores() {
                    let lbl = if setup.cores_banner_col == 0 {
                        t("settings.cores.refresh")
                    } else {
                        t("settings.cores.check_updates")
                    };
                    out.push((prompt::A, lbl));
                }
            } else {
                let order = setup.ordered_core_indices();
                let can_switch = order
                    .get(setup.cores_selected - 1)
                    .and_then(|&i| SYSTEMS.get(i))
                    .and_then(|s| s.emulator_id())
                    .and_then(|id| crate::cores::choices(settings, id))
                    .is_some();
                if can_switch && setup.chooses_cores() {
                    out.push((prompt::A, t("settings.chrome.switch_channel")));
                }
            }
            out.push((prompt::B, t("settings.chrome.sidebar")));
            out
        }
        Page::Main if setup.category == Category::Metadata => {
            let mut out = vec![(prompt::DPAD, t("settings.chrome.navigate"))];
            if setup.meta_card.is_some() {
                out.push((prompt::A, t("common.select")));
            } else {
                let rows = setup.rows(settings);
                if let Some(row) = rows.get(setup.chosen) {
                    match row.kind {
                        Kind::Switch(_) => out.push((prompt::A, t("settings.chrome.toggle"))),
                        Kind::Choice => out.push((prompt::A, t("settings.chrome.change"))),
                        Kind::Action => out.push((prompt::A, t("common.select"))),
                        Kind::Opens => out.push((prompt::A, t("common.open"))),
                        _ => {}
                    }
                }
            }
            out.push((prompt::B, t("settings.chrome.sidebar")));
            out
        }
        Page::Main if setup.category == Category::CoreSettings => match &setup.core_settings.page {
            CoreSettingsPage::CoreList => {
                vec![
                    (prompt::DPAD, t("settings.chrome.select_core")),
                    (prompt::A, t("common.open")),
                    (prompt::B, t("settings.chrome.sidebar")),
                ]
            }
            CoreSettingsPage::CoreHub { .. } => vec![
                (prompt::DPAD, t("settings.chrome.row_action")),
                (prompt::A, t("common.select")),
                (prompt::Y, t("settings.chrome.new_profile")),
                (prompt::B, t("settings.chrome.all_cores")),
            ],
            CoreSettingsPage::Edit { tab: ProfileEditorTab::Controls, .. } => vec![
                (prompt::LB, t("settings.chrome.prev_tab")),
                (prompt::RB, t("settings.chrome.next_tab")),
                (prompt::A, t("settings.chrome.bind")),
                (prompt::X, t("common.reset")),
                (prompt::B, t("settings.core_settings.profiles")),
            ],
            CoreSettingsPage::Edit { .. } => vec![
                (prompt::LB, t("settings.chrome.prev_tab")),
                (prompt::RB, t("settings.chrome.next_tab")),
                (prompt::A, t("settings.chrome.change")),
                (prompt::Y, t("game_menu.restore_defaults")),
                (prompt::B, t("settings.core_settings.profiles")),
            ],
        },
        Page::Main if setup.category == Category::Saves && setup.uses_server_saves() => {
            if setup.saves.picker.is_some() {
                vec![
                    (prompt::A, t("settings.chrome.use_save")),
                    (prompt::X, t("common.delete")),
                    (prompt::B, t("common.close")),
                ]
            } else {
                vec![
                    (prompt::DPAD, t("settings.chrome.select_game")),
                    (prompt::A, t("settings.categories.saves")),
                    (prompt::B, t("settings.chrome.sidebar")),
                ]
            }
        }
        Page::Main if setup.category == Category::Saves => match &setup.saves.page {
            SavesPage::CoreList => {
                vec![
                    (prompt::DPAD, t("settings.chrome.select_core")),
                    (prompt::A, t("common.open")),
                    (prompt::B, t("settings.chrome.sidebar")),
                ]
            }
            SavesPage::CoreGames { .. } => {
                vec![
                    (prompt::DPAD, t("settings.chrome.select_game")),
                    (prompt::A, t("settings.chrome.manage")),
                    (prompt::B, t("settings.chrome.all_cores")),
                ]
            }
            SavesPage::GameDetail { .. } => vec![
                (prompt::LB, t("settings.chrome.saves_states")),
                (prompt::DPAD, t("settings.chrome.row_action")),
                (prompt::A, t("common.select")),
                (prompt::B, t("common.games")),
            ],
        },
        Page::Main if setup.category == Category::Docs => match &setup.docs.page {
            crate::docs_viewer::DocsPage::Systems => {
                vec![
                    (prompt::DPAD, t("settings.chrome.select_repo")),
                    (prompt::A, t("common.open")),
                    (prompt::B, t("settings.chrome.sidebar")),
                ]
            }
            crate::docs_viewer::DocsPage::Topics { .. } => vec![
                (prompt::DPAD, t("settings.chrome.select_doc")),
                (prompt::A, t("settings.chrome.read")),
                (prompt::X, t("common.refresh")),
                (prompt::B, t("common.systems")),
            ],
            crate::docs_viewer::DocsPage::Reader { .. } => vec![
                (prompt::DPAD, t("settings.chrome.scroll")),
                (prompt::LB, t("settings.chrome.page_up")),
                (prompt::RB, t("settings.chrome.page_down")),
                (prompt::X, t("common.refresh")),
                (prompt::B, t("settings.chrome.topics")),
            ],
        },
        Page::Main if setup.category == Category::Controllers => {
            if setup.controller_tab == ControllerTab::Navigation {
                let mut out = vec![
                    (prompt::LB, t("settings.chrome.prev_tab")),
                    (prompt::RB, t("settings.chrome.next_tab")),
                    (prompt::DPAD, t("settings.chrome.navigate")),
                ];
                if setup.nav_row < 4 {
                    out.push((prompt::A, t("settings.chrome.toggle")));
                } else {
                    out.push((prompt::A, t("settings.chrome.bind")));
                    out.push((prompt::X, t("settings.chrome.unbind")));
                }
                out.push((prompt::Y, t("common.reset")));
                out.push((prompt::B, t("settings.chrome.sidebar")));
                out
            } else {
                vec![
                    (prompt::LB, t("settings.chrome.prev_port")),
                    (prompt::RB, t("settings.chrome.next_port")),
                    (prompt::DPAD, t("settings.chrome.nav_adjust")),
                    (prompt::A, t("common.select")),
                    (prompt::B, t("settings.chrome.sidebar")),
                ]
            }
        }
        Page::Main if setup.category == Category::About => {
            vec![
                (prompt::DPAD, t("settings.chrome.navigate")),
                (prompt::A, t("common.open")),
                (prompt::B, t("settings.chrome.sidebar")),
            ]
        }
        Page::Main => {
            vec![
                (prompt::DPAD, t("settings.chrome.navigate")),
                (prompt::A, t("settings.chrome.select_change")),
                (prompt::B, t("settings.chrome.sidebar")),
            ]
        }
        Page::Browse(..) | Page::BrowseRoot(..) => vec![
            (prompt::A, t("common.open")),
            (prompt::X, t("settings.chrome.use_folder")),
            (prompt::Y, t("settings.chrome.places")),
            (prompt::B, t("common.back")),
        ],
        Page::Folders(_) => {
            let rows = setup.rows(settings);
            let mut out = vec![
                (prompt::LB, t("settings.chrome.prev_console")),
                (prompt::RB, t("settings.chrome.next_console")),
            ];
            if let Some((is_x, label)) = rows.get(setup.chosen).and_then(Row::gamepad_hint) {
                out.push((if is_x { prompt::X } else { prompt::A }, label));
            }
            out.push((prompt::B, t("common.back")));
            out
        }
        Page::Regions => {
            if setup.is_holding_region() {
                vec![
                    (prompt::DPAD, t("settings.chrome.move")),
                    (prompt::A, t("settings.chrome.place")),
                    (prompt::B, t("common.cancel")),
                ]
            } else {
                vec![
                    (prompt::DPAD, t("settings.chrome.navigate")),
                    (prompt::A, t("settings.chrome.pick_up")),
                    (prompt::B, t("common.back")),
                ]
            }
        }
    }
}

#[allow(dead_code)]
fn _unused_type_check(_: Type) {}

/// The heights of the Metadata page's cards, and the space after each.
const METER_H: f32 = 58.0;
const IGDB_H: f32 = 186.0;
const SGDB_H: f32 = 148.0;
const CARD_GAP: f32 = 12.0;

/// The height of SteamGridDB's card in a page of width `w`: a narrow one has a row more.
fn sgdb_height(u: f32, w: f32) -> f32 {
    (SGDB_H + if w < 470.0 * u { 38.0 } else { 0.0 }) * u
}

/// The height of a FORGE-01 panel's heading, and the space under its rows.
const F01_HEAD_H: f32 = 34.0;
const F01_PAD_B: f32 = 6.0;

/// The height of a row in a list.
fn row_height(row: &Row, u: f32) -> f32 {
    if row.kind == Kind::Heading { 30.0 * u } else { 48.0 * u }
}

/// The height of a row in a FORGE-01 panel of width `w`: a narrow (phone) panel has the value
/// under the label.
fn row_height_f01(row: &Row, u: f32, w: f32) -> f32 {
    if w < 520.0 * u && !row.value.is_empty() { 60.0 * u } else { 48.0 * u }
}

/// Where each row of a list starts, and the height of them all, as [`SetupView::draw_rows`] draws
/// them.
fn rows_layout(theme: &Theme, u: f32, w: f32, rows: &[Row]) -> (Vec<f32>, f32) {
    if theme.style == UiStyle::Forge01 {
        let F01Rows { starts, whole, .. } = f01_layout(u, w, rows);
        return (starts, whole);
    }
    let mut starts = Vec::with_capacity(rows.len());
    let mut y = 0.0;
    for row in rows {
        starts.push(y);
        y += row_height(row, u) + 4.0 * u;
    }
    (starts, y)
}

/// The places of the rows in FORGE-01's panels.
struct F01Rows {
    /// Where each row starts.
    starts: Vec<f32>,
    /// Each panel's start and end, and its heading's row.
    panels: Vec<(f32, f32, Option<usize>)>,
    /// The height of them all.
    whole: f32,
}

fn f01_layout(u: f32, w: f32, rows: &[Row]) -> F01Rows {
    let (head_h, pad_b, gap) = (F01_HEAD_H * u, F01_PAD_B * u, 14.0 * u);
    let mut starts = Vec::with_capacity(rows.len());
    let mut panels: Vec<(f32, f32, Option<usize>)> = Vec::new();
    let mut y = 0.0f32;
    for (i, row) in rows.iter().enumerate() {
        if row.kind == Kind::Heading || i == 0 {
            if let Some(last) = panels.last_mut() {
                last.1 = y + pad_b;
                y += pad_b + gap;
            }
            panels.push((y, y, (row.kind == Kind::Heading).then_some(i)));
        }
        starts.push(y);
        y += if row.kind == Kind::Heading { head_h } else { row_height_f01(row, u, w) };
    }
    if let Some(last) = panels.last_mut() {
        last.1 = y + pad_b;
        y += pad_b;
    }
    F01Rows { starts, panels, whole: y }
}
