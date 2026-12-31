//! **Frontend-owned categorized settings, core profiles & isolated per-game overrides.**
//!
//! Per emuforge Commandment 5, cores expose one flat list of settings as data without embedding UI
//! categories. This module owns:
//! - Player-friendly grouping (`Video`, `Audio`, `System`, `Enhancements`, `Input & Accessories`)
//!   and short help descriptions across all 21 emulators.
//! - Per-core profile storage (`<frontend_data>/core_settings/<emulator>.json`) holding the core's
//!   `Default` profile, user-named reusable profiles, and per-game profile assignments / isolated
//!   `"Custom"` overrides (covering settings, controller bindings, and mobile touch layouts).
//! - Schema extraction from any loaded `forge-c` core without launching a game, plus value parsing,
//!   formatting, and launch resolution (`Core Built-in Defaults` -> `Default` -> `Named Profile` ->
//!   `Per-Game Custom`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use forge_app::standalone::{Emulator, Setting};
use forge_app::touch_controls::TouchLayout;
use forge_menu::{Files, Values};
use serde::{Deserialize, Serialize};

/// Canonical label for the core-wide default profile.
pub const DEFAULT_PROFILE: &str = "Default";

/// Canonical label shown when a game has isolated per-game overrides.
pub const CUSTOM_PROFILE: &str = "Custom";

/// Maximum length of a user-created profile name (in characters).
pub const MAX_PROFILE_NAME_LEN: usize = 48;

const STORE_VERSION: u32 = 1;

const fn default_store_version() -> u32 {
    STORE_VERSION
}

/// Shared app-level settings indices matching `forge-app`'s `standalone::settings` layout.
const APP_SETTINGS: [(&str, &str, Values, i32); 6] = [
    ("fullscreen", "Fullscreen", Values::Toggle, 0),
    ("aspect", "Aspect", Values::Choice(&["4:3", "Console", "Stretch", "16:9"]), 0),
    ("integer_scale", "Integer scaling", Values::Toggle, 0),
    ("vsync", "VSync", Values::Toggle, 0),
    ("show_fps", "Show FPS", Values::Toggle, 0),
    ("volume", "Volume", Values::Range(0, 100, 5, "%"), 100),
];

/// Streaming settings persisted per-core and per-game inside [`CoreProfileStore`], driving
/// `emuserver-session` on launch and `selkies-web-core` live via its `window.postMessage` bus.
pub const STREAM_SETTINGS: [(&str, &str, Values, i32); 15] = [
    ("stream_transport", "Transport", Values::Choice(&["WebSockets", "WebTransport"]), 0),
    ("stream_stats_overlay", "Stats overlay", Values::Choice(&["Off", "Compact", "Detailed"]), 0),
    ("stream_antialiasing", "Anti-aliasing", Values::Toggle, 0),
    ("stream_scale", "Stream scaling", Values::Choice(forge_app::stream::SCALE_CHOICES), 0),
    ("stream_encoder", "Video encoder", Values::Choice(&["H.264", "H.265", "VP9", "AV1"]), 0),
    ("stream_fullcolor", "Full color (4:4:4)", Values::Toggle, 0),
    ("stream_rate_control", "Rate control", Values::Choice(&["CBR", "CRF"]), 0),
    ("stream_bitrate", "Video bitrate", Values::Choice(forge_app::stream::BITRATE_CHOICES), 0),
    ("stream_crf", "Video quality (CRF)", Values::Range(14, 36, 1, ""), 22),
    ("stream_paint_over", "Paint-over quality", Values::Toggle, 0),
    ("stream_turbo", "Turbo mode", Values::Toggle, 0),
    ("stream_use_cpu", "CPU encoding", Values::Toggle, 0),
    ("stream_cpu_threads", "Multithreaded CPU encoding", Values::Toggle, 1),
    (
        "stream_audio_bitrate",
        "Audio bitrate",
        Values::Choice(&["64 kbps", "96 kbps", "128 kbps", "192 kbps", "256 kbps", "320 kbps"]),
        2,
    ),
    ("stream_volume", "Stream volume", Values::Range(0, 100, 5, "%"), 100),
];

/// Streaming setting definitions for `emulator`; the size and bitrate default to `Auto`, which
/// the session works out per stream (`forge_app::stream`).
#[must_use]
pub fn stream_settings_for_emulator(emulator: &str) -> Vec<CoreSettingItem> {
    STREAM_SETTINGS
        .iter()
        .enumerate()
        .map(|(i, &(name, label, values, default))| CoreSettingItem {
            index: i,
            name: name.to_owned(),
            label: label.to_owned(),
            values: SettingValues::from_menu(values, None),
            default,
            at_reset: false,
            on_controls: false,
            category: SettingCategory::Streaming,
            description: description_for(emulator, name),
        })
        .collect()
}

/// Resolves every streaming setting for `emulator` by layering `profile` over console defaults.
#[must_use]
pub fn resolve_stream_settings(emulator: &str, profile: &ProfileData) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for item in stream_settings_for_emulator(emulator) {
        let val = profile
            .settings
            .get(&item.name)
            .and_then(|raw| item.values.parse(raw))
            .unwrap_or(item.default);
        out.insert(item.name, item.values.format_persisted(val));
    }
    // What this player cannot decode is not asked of the server: the encoder falls back down the
    // ladder, and full color is off where the decoder has no 4:4:4.
    let decodes = stream_decodes();
    if let Some(chosen) = out.get("stream_encoder").cloned() {
        let encoder = decodes.encoder(&chosen);
        if !decodes.full_color(encoder) {
            out.insert("stream_fullcolor".to_owned(), "0".to_owned());
        }
        out.insert("stream_encoder".to_owned(), encoder.to_owned());
    }
    if !stream_webtransport_available() {
        out.insert("stream_transport".to_owned(), "WebSockets".to_owned());
    }
    out
}

/// Whether both the connected server and this client passed the WebTransport (UDP) smoke test.
static STREAM_WEBTRANSPORT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// **Records whether WebTransport (UDP) passed the smoke test** for this server and client.
/// Only when `true` is the `Transport` option offered in the Streaming menu.
pub fn set_stream_webtransport_available(available: bool) {
    STREAM_WEBTRANSPORT.store(available, std::sync::atomic::Ordering::Release);
}

/// Whether WebTransport (UDP) is currently available for this client and server.
#[must_use]
pub fn stream_webtransport_available() -> bool {
    STREAM_WEBTRANSPORT.load(std::sync::atomic::Ordering::Acquire)
}

/// What this player's video decoder takes ([`forge_stream::caps`]): the app's decoder, or what a
/// page's `VideoDecoder` answered. Everything until it is said.
static STREAM_DECODES: std::sync::RwLock<Option<forge_stream::caps::Decodes>> =
    std::sync::RwLock::new(None);

/// **Says what this player's video decoder takes**, which the stream's settings are held to.
pub fn set_stream_decodes(decodes: forge_stream::caps::Decodes) {
    *STREAM_DECODES.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(decodes);
}

/// Finds what the app's decoders take, once, on a thread of its own: until that is known, H.264.
#[cfg(not(target_family = "wasm"))]
pub fn find_stream_decodes() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("stream-decodes".into()).spawn(|| {
            let found = forge_stream::native::auto::decodes();
            log::info!(target: "stream", "this device decodes {}", found.encoders().join(", "));
            set_stream_decodes(found);
        });
    });
}

/// What this player's video decoder takes ([`set_stream_decodes`]).
#[must_use]
pub fn stream_decodes() -> forge_stream::caps::Decodes {
    STREAM_DECODES.read().unwrap_or_else(std::sync::PoisonError::into_inner).unwrap_or_default()
}

/// Whether a streaming setting is about this device alone. The others change the stream for everyone
/// in the room, and are its host's.
#[must_use]
pub fn stream_setting_is_own(id: &str) -> bool {
    matches!(
        id,
        "stream_transport" | "stream_stats_overlay" | "stream_antialiasing" | "stream_volume"
    )
}

/// Whether a streaming setting is active given the currently resolved streaming values.
///
/// Conditional dependencies keep the Streaming menu clean:
/// - `stream_bitrate` is active only in `CBR` mode.
/// - `stream_crf` and `stream_paint_over` are active only in `CRF` mode.
/// - `stream_cpu_threads` is active only when `stream_use_cpu` is enabled.
/// - `stream_fullcolor` is active for `H.265`, `VP9`, or software `H.264` (`stream_use_cpu` on),
///   where this player decodes that encoder's 4:4:4 ([`stream_decodes`]).
#[must_use]
pub fn stream_setting_active(id: &str, resolved: &BTreeMap<String, String>) -> bool {
    let is_on = |key: &str| {
        resolved.get(key).is_some_and(|v| matches!(v.as_str(), "1" | "on" | "On" | "true" | "True"))
    };
    let rate = resolved.get("stream_rate_control").map(String::as_str).unwrap_or("CBR");
    let encoder = resolved.get("stream_encoder").map(String::as_str).unwrap_or("H.264");
    match id {
        "stream_transport" => stream_webtransport_available(),
        "stream_bitrate" => rate.eq_ignore_ascii_case("CBR"),
        "stream_crf" | "stream_paint_over" => rate.eq_ignore_ascii_case("CRF"),
        "stream_cpu_threads" => is_on("stream_use_cpu"),
        "stream_fullcolor" => {
            (matches!(encoder, "H.265" | "VP9") || (encoder == "H.264" && is_on("stream_use_cpu")))
                && stream_decodes().full_color(encoder)
        }
        _ => true,
    }
}

/// Filters `defs` to items visible in `category` for `emulator` given `profile`.
#[must_use]
pub fn visible_items_for_category(
    emulator: &str,
    defs: &[CoreSettingItem],
    category: SettingCategory,
    profile: &ProfileData,
) -> Vec<CoreSettingItem> {
    if category == SettingCategory::Streaming {
        let resolved = resolve_stream_settings(emulator, profile);
        return defs
            .iter()
            .filter(|s| s.category == category && stream_setting_active(&s.name, &resolved))
            .cloned()
            .collect();
    }
    defs.iter().filter(|s| s.category == category).cloned().collect()
}

/// One profile payload: setting overrides, optional `controls.txt` text, and optional mobile
/// `TouchLayout` text.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileData {
    /// Setting overrides keyed by canonical setting id (`"aspect"`, `"region"`, ...).
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
    /// Optional console controller bindings (`controls.txt` format).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub controls: Option<String>,
    /// Optional mobile touch controller layout (`TouchLayout::to_text()` format).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touch_layout: Option<String>,
}

impl ProfileData {
    /// Whether this profile contains no setting, control, or touch overrides.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.settings.is_empty() && self.controls.is_none() && self.touch_layout.is_none()
    }

    /// Number of distinct customized items (setting overrides + custom controls + custom touch).
    #[must_use]
    pub fn override_count(&self) -> usize {
        self.settings.len()
            + usize::from(self.controls.is_some())
            + usize::from(self.touch_layout.is_some())
    }

    /// Short human-readable summary of what this profile customizes.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if !self.settings.is_empty() {
            let n = self.settings.len();
            parts.push(if n == 1 { "1 setting".into() } else { format!("{n} settings") });
        }
        if self.controls.is_some() {
            parts.push("Custom controls".into());
        }
        if self.touch_layout.is_some() {
            parts.push("Custom touch".into());
        }
        if parts.is_empty() { "Defaults".into() } else { parts.join(" · ") }
    }

    /// Layers `over` on top of `self`, returning the combined profile.
    #[must_use]
    pub fn overlay(&self, over: &Self) -> Self {
        let mut out = self.clone();
        for (k, v) in &over.settings {
            out.settings.insert(k.clone(), v.clone());
        }
        if let Some(ctrl) = &over.controls {
            out.controls = Some(ctrl.clone());
        }
        if let Some(touch) = &over.touch_layout {
            out.touch_layout = Some(touch.clone());
        }
        out
    }
}

/// Per-game profile link and isolated `"Custom"` overrides.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameProfileEntry {
    /// Cached display title so Global Settings lists customized games cleanly.
    #[serde(default)]
    pub title: String,
    /// Assigned named profile (`None` = core `Default` profile).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Isolated per-game overrides (settings, controls, and/or touch layout).
    /// When non-empty, the game's active profile displays as `"Custom"`.
    #[serde(default)]
    pub custom: ProfileData,
}

impl GameProfileEntry {
    /// Whether this game has neither a named profile nor custom overrides.
    #[must_use]
    pub fn is_default(&self) -> bool {
        self.profile.is_none() && self.custom.is_empty()
    }
}

/// Which profile or game entry is being edited in Global Settings -> Core Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileTarget {
    /// Core-wide `Default` profile.
    Default,
    /// User-named profile for this core.
    Named(String),
    /// One game's isolated custom settings/controls/touch overrides.
    Game {
        /// Canonical `game_id` key.
        game_id: String,
        /// Display title of the game.
        title: String,
    },
}

impl ProfileTarget {
    /// Short heading label for this target.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Default => "Default (Core-Wide)".into(),
            Self::Named(name) => name.clone(),
            Self::Game { title, game_id } => {
                if title.is_empty() {
                    game_id.clone()
                } else {
                    title.clone()
                }
            }
        }
    }
}

/// Persisted profile and per-game override store for one emulator core
/// (`<frontend_data>/core_settings/<emulator>.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreProfileStore {
    /// Store schema version.
    #[serde(default = "default_store_version")]
    pub version: u32,
    /// Core-wide default profile used by every game unless assigned or customized.
    #[serde(default)]
    pub default: ProfileData,
    /// Named reusable profiles for this core (`"CRT 4:3"`, `"N64 FPS"`, ...).
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileData>,
    /// Per-game profile assignments and isolated `"Custom"` overrides keyed by `game_id`.
    #[serde(default)]
    pub games: BTreeMap<String, GameProfileEntry>,
}

impl Default for CoreProfileStore {
    fn default() -> Self {
        Self {
            version: STORE_VERSION,
            default: ProfileData::default(),
            profiles: BTreeMap::new(),
            games: BTreeMap::new(),
        }
    }
}

/// Validates and normalizes a user-chosen profile name.
///
/// # Errors
/// Returns a player-facing message if the name is empty, too long, or reserved.
pub fn validate_profile_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Profile name cannot be empty.".into());
    }
    if trimmed.chars().count() > MAX_PROFILE_NAME_LEN {
        return Err(format!("Profile name must be at most {MAX_PROFILE_NAME_LEN} characters."));
    }
    if trimmed.eq_ignore_ascii_case(DEFAULT_PROFILE) || trimmed.eq_ignore_ascii_case(CUSTOM_PROFILE)
    {
        return Err(format!("'{trimmed}' is reserved; choose another name."));
    }
    Ok(trimmed.to_owned())
}

impl CoreProfileStore {
    /// File path for one emulator's profile store inside the frontend data directory.
    #[must_use]
    pub fn path(frontend_data: &Path, emulator: &str) -> PathBuf {
        frontend_data.join("core_settings").join(format!("{emulator}.json"))
    }

    /// Loads the profile store for `emulator`, returning an empty default store if absent or
    /// unreadable.
    #[must_use]
    pub fn load(frontend_data: &Path, emulator: &str) -> Self {
        let path = Self::path(frontend_data, emulator);
        let Some(raw) = forge_app::texts::read(&path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    /// Saves the profile store atomically to `<frontend_data>/core_settings/<emulator>.json`.
    ///
    /// # Errors
    /// Returns an I/O or serialization error if writing fails.
    pub fn save(&self, frontend_data: &Path, emulator: &str) -> std::io::Result<()> {
        let path = Self::path(frontend_data, emulator);
        let json =
            serde_json::to_string_pretty(self).map_err(|e| std::io::Error::other(e.to_string()))?;
        forge_app::texts::write(&path, &json)
    }

    /// Sorted list of custom named profile names for this core.
    #[must_use]
    pub fn profile_names(&self) -> Vec<String> {
        self.profiles.keys().cloned().collect()
    }

    /// Number of games currently linked to named profile `name`.
    #[must_use]
    pub fn games_using_profile(&self, name: &str) -> usize {
        self.games.values().filter(|g| g.profile.as_deref() == Some(name)).count()
    }

    /// Creates a new named profile, optionally seeded from `initial`.
    ///
    /// # Errors
    /// Returns an error if the name is invalid or already exists (case-insensitively).
    pub fn create_profile(
        &mut self,
        raw_name: &str,
        initial: Option<ProfileData>,
    ) -> Result<String, String> {
        let name = validate_profile_name(raw_name)?;
        if self.profiles.keys().any(|k| k.eq_ignore_ascii_case(&name)) {
            return Err(format!("Profile '{name}' already exists."));
        }
        self.profiles.insert(name.clone(), initial.unwrap_or_default());
        Ok(name)
    }

    /// Duplicates `source` (`None` = `Default`, `Some(name)` = named profile) under `new_name`.
    ///
    /// # Errors
    /// Returns an error if `new_name` is invalid/taken or `source` does not exist.
    pub fn duplicate_profile(
        &mut self,
        source: Option<&str>,
        new_name: &str,
    ) -> Result<String, String> {
        let data = match source {
            None => self.default.clone(),
            Some(src) => self
                .profiles
                .get(src)
                .cloned()
                .ok_or_else(|| format!("Profile '{src}' was not found."))?,
        };
        self.create_profile(new_name, Some(data))
    }

    /// Renames profile `old` to `new_raw`, updating every linked game entry.
    ///
    /// # Errors
    /// Returns an error if `old` is missing or `new_raw` is invalid/taken.
    pub fn rename_profile(&mut self, old: &str, new_raw: &str) -> Result<String, String> {
        let new_name = validate_profile_name(new_raw)?;
        if !self.profiles.contains_key(old) {
            return Err(format!("Profile '{old}' was not found."));
        }
        if !old.eq_ignore_ascii_case(&new_name)
            && self.profiles.keys().any(|k| k.eq_ignore_ascii_case(&new_name))
        {
            return Err(format!("Profile '{new_name}' already exists."));
        }
        if let Some(data) = self.profiles.remove(old) {
            self.profiles.insert(new_name.clone(), data);
            for entry in self.games.values_mut() {
                if entry.profile.as_deref() == Some(old) {
                    entry.profile = Some(new_name.clone());
                }
            }
        }
        Ok(new_name)
    }

    /// Deletes named profile `name`, resetting any game pointing to it back to `Default`
    /// (preserving isolated `custom` overrides if present).
    pub fn delete_profile(&mut self, name: &str) -> bool {
        if self.profiles.remove(name).is_none() {
            return false;
        }
        let mut prune = Vec::new();
        for (gid, entry) in &mut self.games {
            if entry.profile.as_deref() == Some(name) {
                entry.profile = None;
                if entry.is_default() {
                    prune.push(gid.clone());
                }
            }
        }
        for gid in prune {
            self.games.remove(&gid);
        }
        true
    }

    /// Resets the core-wide `Default` profile back to factory defaults.
    pub fn reset_default(&mut self) {
        self.default = ProfileData::default();
    }

    /// Active profile display label for `game_id`: `"Custom"`, a named profile, or `"Default"`.
    #[must_use]
    pub fn game_profile_label(&self, game_id: &str) -> String {
        let Some(entry) = self.games.get(game_id) else {
            return DEFAULT_PROFILE.into();
        };
        if !entry.custom.is_empty() {
            return CUSTOM_PROFILE.into();
        }
        if let Some(name) = &entry.profile
            && self.profiles.contains_key(name)
        {
            return name.clone();
        }
        DEFAULT_PROFILE.into()
    }

    /// Whether `game_id` currently has isolated per-game `"Custom"` overrides.
    #[must_use]
    pub fn is_game_custom(&self, game_id: &str) -> bool {
        self.games.get(game_id).is_some_and(|e| !e.custom.is_empty())
    }

    /// Whether `setting_key` is explicitly overridden in `game_id`'s isolated custom layer.
    #[must_use]
    pub fn is_game_setting_overridden(&self, game_id: &str, setting_key: &str) -> bool {
        self.games.get(game_id).is_some_and(|e| e.custom.settings.contains_key(setting_key))
    }

    /// Resolves the effective profile for a profile name (`None` = `Default`, `Some(name)` =
    /// `Default` overlaid with `profiles[name]`).
    #[must_use]
    pub fn resolve_for_profile(&self, profile: Option<&str>) -> ProfileData {
        match profile.and_then(|name| self.profiles.get(name)) {
            Some(p) => self.default.overlay(p),
            None => self.default.clone(),
        }
    }

    /// Resolves the effective profile for `game_id`:
    /// `Default` -> `Assigned Named Profile` (if any) -> `Game Custom Overrides`.
    #[must_use]
    pub fn resolve_for_game(&self, game_id: &str) -> ProfileData {
        let Some(entry) = self.games.get(game_id) else {
            return self.default.clone();
        };
        let base = self.resolve_for_profile(entry.profile.as_deref());
        base.overlay(&entry.custom)
    }

    /// Assigns `game_id` to `Default` (`None`) or a named profile (`Some(name)`), clearing any
    /// isolated `"Custom"` overrides. Prunes the game entry when reset back to `Default`.
    pub fn assign_game_profile(&mut self, game_id: &str, title: &str, profile: Option<&str>) {
        let valid_profile =
            profile.filter(|name| self.profiles.contains_key(*name)).map(str::to_owned);
        if valid_profile.is_none() {
            self.games.remove(game_id);
            return;
        }
        let entry = self.games.entry(game_id.to_owned()).or_default();
        if !title.is_empty() {
            entry.title = title.to_owned();
        }
        entry.profile = valid_profile;
        entry.custom = ProfileData::default();
    }

    /// Records a single isolated setting override for `game_id`, automatically placing the game
    /// into `"Custom"` mode without altering `Default` or any named profile.
    pub fn set_game_setting_override(
        &mut self,
        game_id: &str,
        title: &str,
        setting_key: &str,
        value: &str,
    ) {
        let entry = self.games.entry(game_id.to_owned()).or_default();
        if !title.is_empty() {
            entry.title = title.to_owned();
        }
        entry.custom.settings.insert(setting_key.to_owned(), value.to_owned());
    }

    /// Records isolated controller bindings (`controls.txt` text) for `game_id`, placing the game
    /// into `"Custom"` mode without altering `Default` or any named profile.
    pub fn set_game_controls_override(
        &mut self,
        game_id: &str,
        title: &str,
        controls: Option<String>,
    ) {
        if let Some(text) = controls {
            let entry = self.games.entry(game_id.to_owned()).or_default();
            if !title.is_empty() {
                entry.title = title.to_owned();
            }
            entry.custom.controls = Some(text);
        } else if let Some(entry) = self.games.get_mut(game_id) {
            entry.custom.controls = None;
            if entry.is_default() {
                self.games.remove(game_id);
            }
        }
    }

    /// Records an isolated mobile touch layout for `game_id`, placing the game into `"Custom"`
    /// mode without altering `Default` or any named profile.
    pub fn set_game_touch_override(
        &mut self,
        game_id: &str,
        title: &str,
        touch_layout: Option<String>,
    ) {
        if let Some(text) = touch_layout {
            let entry = self.games.entry(game_id.to_owned()).or_default();
            if !title.is_empty() {
                entry.title = title.to_owned();
            }
            entry.custom.touch_layout = Some(text);
        } else if let Some(entry) = self.games.get_mut(game_id) {
            entry.custom.touch_layout = None;
            if entry.is_default() {
                self.games.remove(game_id);
            }
        }
    }

    /// Promotes `game_id`'s current effective settings, controls, and touch layout into a new
    /// named profile (storing only the layer above `Default`), assigns `game_id` to that profile,
    /// and clears `game_id`'s `"Custom"` overrides.
    ///
    /// # Errors
    /// Returns an error if `raw_name` is invalid or already exists.
    pub fn promote_game_to_profile(
        &mut self,
        game_id: &str,
        title: &str,
        raw_name: &str,
    ) -> Result<String, String> {
        let name = validate_profile_name(raw_name)?;
        if self.profiles.keys().any(|k| k.eq_ignore_ascii_case(&name)) {
            return Err(format!("Profile '{name}' already exists."));
        }
        let resolved = self.resolve_for_game(game_id);
        let mut diff = ProfileData::default();
        for (k, v) in &resolved.settings {
            if self.default.settings.get(k) != Some(v) {
                diff.settings.insert(k.clone(), v.clone());
            }
        }
        if resolved.controls != self.default.controls {
            diff.controls = resolved.controls;
        }
        if resolved.touch_layout != self.default.touch_layout {
            diff.touch_layout = resolved.touch_layout;
        }
        self.profiles.insert(name.clone(), diff);
        self.assign_game_profile(game_id, title, Some(&name));
        Ok(name)
    }

    /// Clears `game_id` completely back to the core's `Default` profile.
    pub fn clear_game(&mut self, game_id: &str) {
        self.games.remove(game_id);
    }

    /// Clears one isolated setting override for `game_id`, pruning the entry if now default.
    pub fn clear_game_setting_override(&mut self, game_id: &str, setting_key: &str) {
        if let Some(entry) = self.games.get_mut(game_id) {
            entry.custom.settings.remove(setting_key);
            if entry.is_default() {
                self.games.remove(game_id);
            }
        }
    }

    /// Mutable access to the `ProfileData` edited by `target`.
    pub fn target_data_mut(&mut self, target: &ProfileTarget) -> Option<&mut ProfileData> {
        match target {
            ProfileTarget::Default => Some(&mut self.default),
            ProfileTarget::Named(name) => self.profiles.get_mut(name),
            ProfileTarget::Game { game_id, title } => {
                let entry = self.games.entry(game_id.clone()).or_default();
                if !title.is_empty() {
                    entry.title = title.clone();
                }
                Some(&mut entry.custom)
            }
        }
    }

    /// Resolves the effective `ProfileData` shown while editing `target`.
    #[must_use]
    pub fn resolve_for_target(&self, target: &ProfileTarget) -> ProfileData {
        match target {
            ProfileTarget::Default => self.default.clone(),
            ProfileTarget::Named(name) => self.resolve_for_profile(Some(name)),
            ProfileTarget::Game { game_id, .. } => self.resolve_for_game(game_id),
        }
    }

    /// Whether `setting_key` is explicitly set directly inside `target`'s own layer.
    #[must_use]
    pub fn is_target_setting_explicit(&self, target: &ProfileTarget, setting_key: &str) -> bool {
        match target {
            ProfileTarget::Default => self.default.settings.contains_key(setting_key),
            ProfileTarget::Named(name) => {
                self.profiles.get(name).is_some_and(|p| p.settings.contains_key(setting_key))
            }
            ProfileTarget::Game { game_id, .. } => {
                self.games.get(game_id).is_some_and(|g| g.custom.settings.contains_key(setting_key))
            }
        }
    }

    /// What `target` has without its own layer: the profile under it, and nothing under `Default`,
    /// where each setting has its own default.
    #[must_use]
    pub fn under(&self, target: &ProfileTarget) -> ProfileData {
        match target {
            ProfileTarget::Default => ProfileData::default(),
            ProfileTarget::Named(_) => self.default.clone(),
            ProfileTarget::Game { game_id, .. } => {
                let profile = self.games.get(game_id).and_then(|entry| entry.profile.as_deref());
                self.resolve_for_profile(profile)
            }
        }
    }

    /// Drops each setting of `target`'s own layer that is the same as without it, so that a game
    /// that is like its profile has that profile and no `"Custom"` one. `defaults` has the id, the
    /// label and the default of each setting. Returns whether it dropped any.
    pub fn settle<'a>(
        &mut self,
        target: &ProfileTarget,
        defaults: impl IntoIterator<Item = (&'a str, &'a str, String)>,
    ) -> bool {
        let under = self.under(target);
        let own = match target {
            ProfileTarget::Default => Some(&mut self.default),
            ProfileTarget::Named(name) => self.profiles.get_mut(name),
            ProfileTarget::Game { game_id, .. } => {
                self.games.get_mut(game_id).map(|g| &mut g.custom)
            }
        };
        let Some(own) = own else { return false };
        let before = own.settings.len();
        for (id, label, default) in defaults {
            // The menu over a game once kept them by their labels.
            let of = |data: &ProfileData| {
                data.settings.get(id).or_else(|| data.settings.get(label)).cloned()
            };
            if of(own).is_some_and(|now| now == of(&under).unwrap_or(default)) {
                own.settings.remove(id);
                own.settings.remove(label);
            }
        }
        let dropped = own.settings.len() != before;
        if let ProfileTarget::Game { game_id, .. } = target {
            self.prune_game_if_default(game_id);
        }
        dropped
    }

    /// Prunes a `Game` entry if it is now back to `Default` (no named profile and no custom data).
    pub fn prune_game_if_default(&mut self, game_id: &str) {
        if self.games.get(game_id).is_some_and(GameProfileEntry::is_default) {
            self.games.remove(game_id);
        }
    }

    /// Resets all overrides (settings, controller bindings, and touch layout) for `target` back to
    /// inherited defaults (factory defaults for `Default`, core `Default` for a named profile or
    /// game).
    pub fn reset_target(&mut self, target: &ProfileTarget) {
        match target {
            ProfileTarget::Default => self.default = ProfileData::default(),
            ProfileTarget::Named(name) => {
                if let Some(p) = self.profiles.get_mut(name) {
                    *p = ProfileData::default();
                }
            }
            ProfileTarget::Game { game_id, .. } => {
                if let Some(entry) = self.games.get_mut(game_id) {
                    entry.custom = ProfileData::default();
                }
                self.prune_game_if_default(game_id);
            }
        }
    }

    /// Whether `target`'s own layer currently has zero overrides.
    #[must_use]
    pub fn is_target_empty(&self, target: &ProfileTarget) -> bool {
        match target {
            ProfileTarget::Default => self.default.is_empty(),
            ProfileTarget::Named(name) => self.profiles.get(name).is_none_or(ProfileData::is_empty),
            ProfileTarget::Game { game_id, .. } => {
                self.games.get(game_id).is_none_or(|g| g.custom.is_empty())
            }
        }
    }
}

/// Removes all persisted per-core profile stores (`<frontend_data>/core_settings/*.json`) so every
/// core and game returns to factory defaults.
pub fn clear_all_stores(frontend_data: &Path) {
    let dir = frontend_data.join("core_settings");
    for path in forge_app::texts::list(&dir) {
        if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("json")) {
            let _ = forge_app::texts::remove(&path);
        }
    }
}

/// Owned representation of a setting's allowed values (safe to inspect without launching a game).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingValues {
    /// Off (`0`) or On (`1`).
    Toggle,
    /// Named discrete choices (`0..choices.len()`).
    Choice(Vec<String>),
    /// Bounded integer range with step and unit suffix.
    Range {
        /// Minimum value (inclusive).
        min: i32,
        /// Maximum value (inclusive).
        max: i32,
        /// Step delta.
        step: i32,
        /// Display unit suffix (e.g. `"%"`).
        unit: String,
    },
}

impl SettingValues {
    /// Builds from a `forge_menu::Values` definition, optionally scanning `core_data_dir` for
    /// user files when `Values::Files` is used.
    #[must_use]
    pub fn from_menu(values: Values, core_data_dir: Option<&Path>) -> Self {
        match values {
            Values::Toggle => Self::Toggle,
            Values::Choice(names) => Self::Choice(names.iter().map(|s| (*s).to_owned()).collect()),
            Values::Range(min, max, step, unit) => {
                Self::Range { min, max, step: step.max(1), unit: unit.to_owned() }
            }
            Values::Files(Files { choices, folder, found }) => {
                let mut all: Vec<String> = choices.iter().map(|s| (*s).to_owned()).collect();
                if !found.is_empty() {
                    all.extend(found.iter().map(|s| (*s).to_owned()));
                } else if let Some(dir) = core_data_dir
                    && !folder.is_empty()
                {
                    let sub = dir.join(folder);
                    if let Ok(entries) = std::fs::read_dir(&sub) {
                        let mut names: Vec<String> = entries
                            .flatten()
                            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                            .filter_map(|e| e.file_name().into_string().ok())
                            .filter(|n| !n.starts_with('.'))
                            .collect();
                        names.sort_by_key(|n| (n.to_lowercase(), n.clone()));
                        names.truncate(256);
                        all.extend(names);
                    }
                }
                Self::Choice(all)
            }
        }
    }

    /// Parses a persisted string value into its integer slot index/value.
    #[must_use]
    pub fn parse(&self, raw: &str) -> Option<i32> {
        let raw = raw.trim();
        match self {
            Self::Toggle => match raw.to_ascii_lowercase().as_str() {
                "1" | "on" | "true" | "yes" => Some(1),
                "0" | "off" | "false" | "no" => Some(0),
                _ => None,
            },
            Self::Choice(names) => {
                let normalized = if raw == "Square" { "Console" } else { raw };
                names
                    .iter()
                    .position(|n| n == normalized || n.eq_ignore_ascii_case(normalized))
                    .map(|i| i as i32)
            }
            Self::Range { min, max, .. } => {
                raw.parse::<i32>().ok().filter(|n| (*min..=*max).contains(n))
            }
        }
    }

    /// Where a volume is, from 0 to 1, or nothing for another setting.
    #[must_use]
    pub fn slide(&self, name: &str, value: i32) -> Option<f32> {
        match self {
            Self::Range { min, max, .. } if name == "volume" || name.ends_with("_volume") => {
                Some((value - min) as f32 / (max - min).max(1) as f32)
            }
            _ => None,
        }
    }

    /// The value of a volume that is slid to `at`, from 0 to 1.
    #[must_use]
    pub fn slid(&self, name: &str, at: f32) -> Option<i32> {
        let Self::Range { min, max, step, .. } = self else { return None };
        let by = if name == "volume" { 1 } else { *step };
        let steps = (max - min) as f32 / by as f32;
        self.slide(name, *min)?;
        Some((min + (at.clamp(0.0, 1.0) * steps).round() as i32 * by).min(*max))
    }

    /// Formats an integer value into its canonical persisted string.
    #[must_use]
    pub fn format_persisted(&self, value: i32) -> String {
        match self {
            Self::Toggle => if value != 0 { "1" } else { "0" }.into(),
            Self::Choice(names) => names.get(value.max(0) as usize).cloned().unwrap_or_default(),
            Self::Range { .. } => value.to_string(),
        }
    }

    /// Formats an integer value for player-facing display (localized in the active UI language).
    #[must_use]
    pub fn format_display(&self, value: i32) -> String {
        match self {
            Self::Toggle => crate::i18n::t(if value != 0 {
                "core_setting.value.on"
            } else {
                "core_setting.value.off"
            })
            .into(),
            Self::Choice(names) => {
                let raw = names.get(value.max(0) as usize).map_or("", String::as_str);
                localized_value(raw).into_owned()
            }
            Self::Range { unit, .. } => format!("{value}{unit}"),
        }
    }

    /// Steps a value up or down by one increment.
    #[must_use]
    pub fn step(&self, current: i32, up: bool, wrap: bool) -> i32 {
        match self {
            Self::Toggle => i32::from(current == 0),
            Self::Choice(names) => {
                let len = names.len() as i32;
                if len <= 1 {
                    return 0;
                }
                let next = current + if up { 1 } else { -1 };
                if wrap { next.rem_euclid(len) } else { next.clamp(0, len - 1) }
            }
            Self::Range { min, max, step, .. } => {
                let past = (current - min).rem_euclid(*step);
                let next = match (up, past) {
                    (true, past) => current - past + step,
                    (false, 0) => current - step,
                    (false, past) => current - past,
                };
                if wrap {
                    if next > *max {
                        *min
                    } else if next < *min {
                        *max
                    } else {
                        next
                    }
                } else {
                    next.clamp(*min, *max)
                }
            }
        }
    }
}

/// Extracted metadata for one setting of a loaded core (available without booting a game).
#[derive(Clone, Debug)]
pub struct CoreSettingItem {
    /// Exact index into `forge-app`'s setting table (`0..6` app settings, `6..` core settings,
    /// trailing `rumble`).
    pub index: usize,
    /// Canonical setting id (`"aspect"`, `"region"`, ...).
    pub name: String,
    /// Player-facing label.
    pub label: String,
    /// Allowed values & formatting rules.
    pub values: SettingValues,
    /// Built-in factory default integer value.
    pub default: i32,
    /// Whether changing this setting takes effect only after restarting the game.
    pub at_reset: bool,
    /// Whether this setting belongs under input/controls.
    pub on_controls: bool,
    /// Player-facing UI category.
    pub category: SettingCategory,
    /// Short help description.
    pub description: &'static str,
}

/// Extracts the full ordered list of settings for `emulator` without launching a game.
///
/// Indices match `forge_app::standalone::settings::all(emulator.settings)` 1-to-1 so resolved
/// `(index, value)` pairs can be passed directly into `forge_app::shell::Game::with_settings`.
#[must_use]
pub fn settings_for_emulator(
    emulator: &'static Emulator,
    core_data_dir: Option<&Path>,
) -> Vec<CoreSettingItem> {
    let mut out = Vec::with_capacity(APP_SETTINGS.len() + emulator.settings.len() + 1);
    for (index, &(name, label, values, default)) in APP_SETTINGS.iter().enumerate() {
        // xbemu runs by itself, and starts in the shape of its own picture.
        let own_shape = emulator.own_screen || emulator.name == "xbemu";
        let default = if index == 1 && own_shape { 1 } else { default };
        let (category, description) = classify(emulator.name, name, false);
        out.push(CoreSettingItem {
            index,
            name: name.to_owned(),
            label: label.to_owned(),
            values: SettingValues::from_menu(values, core_data_dir),
            default,
            at_reset: false,
            on_controls: false,
            category,
            description,
        });
    }
    let own_offset = APP_SETTINGS.len();
    for (i, s) in emulator.settings.iter().enumerate() {
        let (category, description) = classify(emulator.name, s.name, s.on_controls);
        out.push(CoreSettingItem {
            index: own_offset + i,
            name: s.name.to_owned(),
            label: s.label.to_owned(),
            values: SettingValues::from_menu(s.values, core_data_dir),
            default: s.default,
            at_reset: s.at_reset,
            on_controls: s.on_controls,
            category,
            description,
        });
    }
    let rumble_idx = own_offset + emulator.settings.len();
    let (category, description) = classify(emulator.name, "rumble", false);
    out.push(CoreSettingItem {
        index: rumble_idx,
        name: "rumble".to_owned(),
        label: "Rumble".to_owned(),
        values: SettingValues::Toggle,
        default: 1,
        at_reset: false,
        on_controls: false,
        category,
        description,
    });
    // A page cannot start with its whole screen taken: a browser wants a press for that.
    let page = cfg!(target_family = "wasm");
    // A page's browser, and a phone, have the whole screen their own way.
    let whole = page || cfg!(any(target_os = "android", target_os = "ios"));
    out.retain(|setting| is_here(&setting.name) && !(whole && setting.name == "fullscreen"));
    // Append per-core streaming settings so players can tune codec, bitrate/CRF, audio bitrate,
    // and stats HUD per console or per game in Core Settings.
    let stream_offset = out.len() + 1000;
    for mut item in stream_settings_for_emulator(emulator.name) {
        item.index += stream_offset;
        out.push(item);
    }
    out
}

/// The id, the label and the default of each setting, for [`CoreProfileStore::settle`].
pub fn defaults_of(
    settings: &[CoreSettingItem],
) -> impl Iterator<Item = (&str, &str, String)> + '_ {
    settings.iter().map(|s| (&*s.name, &*s.label, s.values.format_persisted(s.default)))
}

/// Formats a live [`forge_app::session::SettingNow`] value into its canonical persisted string.
#[must_use]
pub fn format_setting_now_value(values: Values, value: i32) -> String {
    SettingValues::from_menu(values, None).format_persisted(value)
}

/// Parses a persisted string into an integer value for a live [`forge_menu::Values`].
#[must_use]
pub fn parse_setting_now_value(values: Values, raw: &str) -> Option<i32> {
    SettingValues::from_menu(values, None).parse(raw)
}

/// Resolves a [`ProfileData`] into `(index, value)` pairs ready for
/// [`forge_app::shell::Game::with_settings`].
#[must_use]
pub fn resolve_launch_settings(
    emulator: &'static Emulator,
    core_data_dir: Option<&Path>,
    profile: &ProfileData,
) -> Vec<(usize, i32)> {
    let defs = settings_for_emulator(emulator, core_data_dir);
    let mut out = Vec::new();
    for item in &defs {
        if item.category == SettingCategory::Streaming {
            continue;
        }
        // The menu over a game once kept them by their labels.
        let chosen = profile.settings.get(&item.name).or_else(|| profile.settings.get(&item.label));
        if let Some(raw) = chosen
            && let Some(val) = item.values.parse(raw)
        {
            out.push((item.index, val));
        }
    }
    out
}

/// Resolves the initial `controls.txt` text for launch: uses the profile's stored controls if
/// set, otherwise gracefully falls back to any legacy `<core_data_dir>/controls.txt` on disk.
#[must_use]
pub fn resolve_launch_controls(
    profile: &ProfileData,
    core_data_dir: Option<&Path>,
) -> Option<String> {
    if let Some(text) = &profile.controls {
        return Some(text.clone());
    }
    core_data_dir.and_then(|dir| forge_app::texts::read(&dir.join("controls.txt")))
}

/// Resolves the initial mobile [`TouchLayout`] for launch: uses the profile's stored layout if
/// set, otherwise falls back to `<frontend_data>/touch/<sys_folder>.txt` (or system defaults).
#[must_use]
pub fn resolve_launch_touch(
    profile: &ProfileData,
    frontend_data: &Path,
    sys_folder: &str,
) -> TouchLayout {
    match &profile.touch_layout {
        Some(text) => TouchLayout::parse(sys_folder, text),
        None => TouchLayout::read(frontend_data, sys_folder),
    }
}

/// Convenience helper returning the per-core data directory for `emulator_id`.
#[must_use]
pub fn core_data_dir(frontend_data: &Path, android: bool, emulator_id: &str) -> PathBuf {
    if android && !frontend_data.as_os_str().is_empty() {
        frontend_data.join(emulator_id)
    } else {
        forge_app::files::default_data_dir(emulator_id)
            .unwrap_or_else(|| frontend_data.join(emulator_id))
    }
}

/// Lists all loaded emuforge cores sorted alphabetically by system display name, returning
/// `(emulator_id, display_name, system_idx, &'static Emulator)`.
#[must_use]
pub fn available_cores() -> Vec<(String, String, usize, &'static Emulator)> {
    let mut out = Vec::new();
    let mut seen: Vec<&'static str> = Vec::new();
    for (sys_idx, sys) in crate::SYSTEMS.iter().enumerate() {
        let Some(entry) = crate::cores::by_folder(sys.folder) else { continue };
        if seen.contains(&entry.emulator_id) {
            continue;
        }
        {
            let Some(found) = crate::cores::loaded(entry.emulator_id) else { continue };
            let Ok(core) = found.core() else { continue };
            seen.push(entry.emulator_id);
            out.push((entry.emulator_id.to_owned(), entry.name.to_owned(), sys_idx, core.emulator));
        }
    }
    out.sort_by(|a, b| {
        a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase()).then_with(|| a.0.cmp(&b.0))
    });
    out
}

/// Helper to check whether a [`Setting`] slice has a setting by name (used in tests).
#[allow(dead_code)]
fn has_setting(own: &[Setting], name: &str) -> bool {
    own.iter().any(|s| s.name == name)
}

/// Player-facing category tab inside the Settings submenu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SettingCategory {
    /// Resolution, aspect ratio, integer scale, VSync, palettes, LCD/NTSC/overscan, widescreen.
    Video,
    /// Master volume, FM/PSG/CD-DA mix, audio filters, DSP, HRTF.
    Audio,
    /// Hardware model, region, CPU/GPU backend, BIOS/disc speed, RTC, memory expansions.
    System,
    /// Overclocking, sprite limit removal, HD texture packs, fast load, autofire/macros, cheats.
    Enhancements,
    /// Controller ports, accessories, deadzones, rumble, lightgun crosshair, touch/keypad opacity.
    Input,
    /// Server-side video streaming codec, rate control, bitrate/CRF, audio bitrate, and stats HUD.
    Streaming,
}

impl SettingCategory {
    /// All categories in menu display order.
    pub const ALL: [Self; 6] =
        [Self::Video, Self::Audio, Self::System, Self::Enhancements, Self::Input, Self::Streaming];

    /// Short title shown in category list and breadcrumb headers.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Video => crate::i18n::t("core_setting.category.video"),
            Self::Audio => crate::i18n::t("core_setting.category.audio"),
            Self::System => crate::i18n::t("core_setting.category.system"),
            Self::Enhancements => crate::i18n::t("core_setting.category.enhancements"),
            Self::Input => crate::i18n::t("core_setting.category.input"),
            Self::Streaming => crate::i18n::t("core_setting.category.streaming"),
        }
    }

    /// Short one-line subtitle for the category row.
    #[must_use]
    pub fn subtitle(self) -> &'static str {
        match self {
            Self::Video => crate::i18n::t("core_setting.category_sub.video"),
            Self::Audio => crate::i18n::t("core_setting.category_sub.audio"),
            Self::System => crate::i18n::t("core_setting.category_sub.system"),
            Self::Enhancements => crate::i18n::t("core_setting.category_sub.enhancements"),
            Self::Input => crate::i18n::t("core_setting.category_sub.input"),
            Self::Streaming => crate::i18n::t("core_setting.category_sub.streaming"),
        }
    }

    /// Alias for [`Self::subtitle`].
    #[must_use]
    pub fn summary(self) -> &'static str {
        self.subtitle()
    }
}

/// Categories that have at least one setting in `settings`.
#[must_use]
pub fn present_categories(
    emulator: &str,
    settings: &[forge_app::session::SettingNow],
) -> Vec<SettingCategory> {
    SettingCategory::ALL
        .into_iter()
        // The menu's first page has the volume, so it needs no page for itself.
        .filter(|&cat| in_category(emulator, settings, cat).iter().any(|s| s.id != "volume"))
        .collect()
}

/// Whether a setting does something here: a page has
/// its browser's own timing, no counter, and does not make gamepads rumble.
fn is_here(setting_id: &str) -> bool {
    !(cfg!(target_family = "wasm") && matches!(setting_id, "vsync" | "show_fps" | "rumble"))
}

/// Settings belonging to `category` for `emulator`.
#[must_use]
pub fn in_category<'a>(
    emulator: &str,
    settings: &'a [forge_app::session::SettingNow],
    category: SettingCategory,
) -> Vec<&'a forge_app::session::SettingNow> {
    let of_it = |s: &&forge_app::session::SettingNow| {
        is_here(s.id) && classify(emulator, s.id, s.on_controls).0 == category
    };
    settings.iter().filter(of_it).collect()
}

/// Short player-facing description for a setting name, or `""`.
#[must_use]
pub fn description(setting_id: &str) -> &'static str {
    description_for("", setting_id)
}

/// Reads all per-game setting overrides stored for `(core_data_dir, game_id)`.
#[must_use]
pub fn read_game_overrides(core_data_dir: &Path, game_id: &str) -> BTreeMap<String, String> {
    read_kv(&game_override_path(core_data_dir, game_id))
}

/// Maps any core or app setting id into a [`SettingCategory`] and helpful player description.
///
/// Explicit entries cover every setting across all 21 emuforge emulators; unknown future settings
/// fall back gracefully by keyword matching so new emulator options always land in a sensible tab.
#[must_use]
pub fn classify(
    emulator: &str,
    setting_id: &str,
    on_controls: bool,
) -> (SettingCategory, &'static str) {
    if on_controls {
        return (SettingCategory::Input, description_for(emulator, setting_id));
    }
    let cat = match setting_id {
        // App-owned global display & audio settings
        "fullscreen" | "aspect" | "integer_scale" | "vsync" | "show_fps" => SettingCategory::Video,
        "volume" => SettingCategory::Audio,
        "rumble" => SettingCategory::Input,
        "stream_transport"
        | "stream_stats_overlay"
        | "stream_antialiasing"
        | "stream_scale"
        | "stream_encoder"
        | "stream_fullcolor"
        | "stream_rate_control"
        | "stream_bitrate"
        | "stream_crf"
        | "stream_paint_over"
        | "stream_turbo"
        | "stream_use_cpu"
        | "stream_cpu_threads"
        | "stream_audio_bitrate"
        | "stream_volume" => SettingCategory::Streaming,

        // Video & display settings across all 22 cores
        "render_scale"
        | "widescreen"
        | "fxaa"
        | "anti_aliasing"
        | "anisotropy"
        | "tex_filter"
        | "texture_filter"
        | "deinterlace"
        | "dots"
        | "palette"
        | "shades"
        | "mono_palette"
        | "f18a_palette"
        | "overscan"
        | "crop_overscan"
        | "hide_left_bar"
        | "ntsc_filter"
        | "ntsc_blend"
        | "hires_blend"
        | "interlace_mode"
        | "color_correction"
        | "colour_correction"
        | "monochrome_colours"
        | "frame_blending"
        | "lcd_ghosting"
        | "dark_filter"
        | "phosphor"
        | "frame_mix"
        | "gg_extended"
        | "glasses_3d"
        | "one_eye"
        | "tv_type"
        | "av_pack"
        | "pal60"
        | "progressive_scan"
        | "screen_layout"
        | "screen_rotation"
        | "screen_gap"
        | "swap_screens"
        | "rotation"
        | "overlay"
        | "vmu_overlay"
        | "vector_glow"
        | "vector_width"
        | "line_width"
        | "brightness"
        | "bg_layers"
        | "vi_filter"
        | "vi_aa"
        | "texture_compression" => SettingCategory::Video,

        // Audio settings across all 21 cores
        "audio_enhance" | "audio_filter" | "audio_lowpass" | "audio_high_pass" | "audio_hum"
        | "audio_stereo" | "audio_output" | "audio_mode" | "audio_channels" | "audio_dsp"
        | "sound_output" | "fm_chip" | "fm_sound" | "fm_volume" | "psg_volume" | "cdda_volume"
        | "adpcm_volume" | "hrtf" | "md_plus" | "msu1" => SettingCategory::Audio,

        // Enhancements / Extras across all 21 cores
        "cpu_overclock" | "cpu_speed" | "no_sprite_limit" | "hd_packs" | "hd_textures"
        | "tex_upscale" | "turbo_rate" | "turbo_i" | "turbo_ii" | "turbo_cross"
        | "turbo_circle" | "button_macros" | "fds_fast_load" | "cd_speed" | "disc_speed"
        | "f18a_enhanced" | "force_60hz" | "hiscores" | "cache_shaders" | "performance"
        | "fast_forward" | "fps_limit" | "async_shaders" => SettingCategory::Enhancements,

        // Input & Accessories
        "controllers"
        | "port_1"
        | "port_2"
        | "port_a"
        | "port_b"
        | "port_a_vmu"
        | "port_b_vmu"
        | "slot_a_card"
        | "slot_b_card"
        | "analog_mode"
        | "multitap"
        | "zapper_crosshair"
        | "phaser_crosshair"
        | "swap_controllers"
        | "keypad_opacity"
        | "dual_stick"
        | "spinners"
        | "spinner_sensitivity"
        | "paddle_sensitivity"
        | "stick_deadzone"
        | "rotate_input"
        | "gbp_rumble"
        | "artificial_rumble"
        | "disable_soft_reset"
        | "solar_sensor"
        | "pak" => SettingCategory::Input,

        // System / Hardware
        "region" | "system" | "console" | "model" | "machine" | "language" | "favorite_color"
        | "cable" | "broadcast" | "cpu" | "gpu" | "rsp" | "dsp" | "mapper" | "ram_power_state"
        | "disk_side" | "disc-32x" | "ram-cartridge" | "cd_bram" | "tmss" | "cd_model"
        | "cd_card" | "arcade_card" | "psg_revision" | "hucard_bram" | "memcard" | "nvram_save"
        | "free_play" | "difficulty" | "blood_violence" | "left_difficulty"
        | "right_difficulty" | "savekey" | "xm_7800" | "sgm" | "intellivoice" | "rtc"
        | "rtc_mode" | "docked" | "memory_use" => SettingCategory::System,

        // Smart keyword fallback for newly added settings
        other => {
            if other.contains("audio") || other.contains("sound") || other.contains("vol") {
                SettingCategory::Audio
            } else if other.contains("video")
                || other.contains("screen")
                || other.contains("palet")
                || other.contains("lcd")
                || other.contains("ntsc")
                || other.contains("filter")
                || other.contains("scale")
            {
                SettingCategory::Video
            } else if other.contains("overclock")
                || other.contains("turbo")
                || other.contains("sprite")
                || other.contains("hd")
                || other.contains("fast")
            {
                SettingCategory::Enhancements
            } else if other.contains("port")
                || other.contains("pad")
                || other.contains("stick")
                || other.contains("gun")
                || other.contains("rumble")
                || other.contains("key")
            {
                SettingCategory::Input
            } else {
                SettingCategory::System
            }
        }
    };
    (cat, description_for(emulator, setting_id))
}

/// Returns the localized player-facing label for a core or app setting ID, falling back to the
/// core's English `fallback` label when English is active or when the ID is not yet in the
/// frontend i18n catalog.
#[must_use]
pub fn localized_label<'a>(setting_id: &str, fallback: &'a str) -> &'a str {
    if crate::i18n::current() == crate::i18n::Locale::En {
        return fallback;
    }
    let key = format!("core_setting.label.{setting_id}");
    crate::i18n::t_or(&key, fallback)
}

/// Returns the localized player-facing display string for common core setting choice values
/// (`On`, `Off`, `Auto`, `Console`, `Stretch`, `High`, `Side-by-Side`, etc.), leaving hardware
/// tokens and numeric values (such as `4:3`, `16:9`, `H.264`, `75%`, `128 kbps`) unchanged.
#[must_use]
pub fn localized_value(raw: &str) -> std::borrow::Cow<'_, str> {
    let key = match raw {
        "On" => "core_setting.value.on",
        "Off" => "core_setting.value.off",
        "Auto" => "core_setting.value.auto",
        "Automatic" => "core_setting.value.automatic",
        "Default" => "core_setting.value.default",
        "None" => "core_setting.value.none",
        "Console" => "core_setting.value.console",
        "Stretch" => "core_setting.value.stretch",
        "Compact" => "core_setting.value.compact",
        "Detailed" => "core_setting.value.detailed",
        "Normal" => "core_setting.value.normal",
        "Standard" => "core_setting.value.standard",
        "Native" => "core_setting.value.native",
        "Low" => "core_setting.value.low",
        "Medium" => "core_setting.value.medium",
        "High" => "core_setting.value.high",
        "Fast" => "core_setting.value.fast",
        "Accurate" => "core_setting.value.accurate",
        "Authentic" => "core_setting.value.authentic",
        "Always" => "core_setting.value.always",
        "Nearest" => "core_setting.value.nearest",
        "Bilinear" => "core_setting.value.bilinear",
        "Linear" => "core_setting.value.linear",
        "Cubic" => "core_setting.value.cubic",
        "Software" => "core_setting.value.software",
        "Horizontal" => "core_setting.value.horizontal",
        "Vertical" => "core_setting.value.vertical",
        "Side-by-Side" => "core_setting.value.side_by_side",
        "Top only" => "core_setting.value.top_only",
        "Bottom only" => "core_setting.value.bottom_only",
        "Landscape" => "core_setting.value.landscape",
        "Left" => "core_setting.value.left",
        "Right" => "core_setting.value.right",
        "Mono" => "core_setting.value.mono",
        "Stereo" => "core_setting.value.stereo",
        "Color" => "core_setting.value.color",
        "Grayscale" | "Greyscale" => "core_setting.value.grayscale",
        "Random" => "core_setting.value.random",
        "Shared" => "core_setting.value.shared",
        "Per-Game" => "core_setting.value.per_game",
        "Ejected" => "core_setting.value.ejected",
        "Analog" => "core_setting.value.analog",
        "Digital" => "core_setting.value.digital",
        "Force Analog" => "core_setting.value.force_analog",
        "Force Digital" => "core_setting.value.force_digital",
        "Force On" => "core_setting.value.force_on",
        "Unfiltered" => "core_setting.value.unfiltered",
        "Vibrant" => "core_setting.value.vibrant",
        "Blend" => "core_setting.value.blend",
        "Blur" => "core_setting.value.blur",
        "Light" => "core_setting.value.light",
        "Strong" => "core_setting.value.strong",
        "Interpreter" => "core_setting.value.interpreter",
        "Controller" => "core_setting.value.controller",
        "Mouse" => "core_setting.value.mouse",
        "Keyboard" => "core_setting.value.keyboard",
        "Light Gun" | "Light gun" => "core_setting.value.light_gun",
        "Paddle" => "core_setting.value.paddle",
        "Wheel" => "core_setting.value.wheel",
        "Europe" => "core_setting.value.europe",
        "Japan" => "core_setting.value.japan",
        "North America" => "core_setting.value.north_america",
        "Americas" => "core_setting.value.americas",
        "Rest of World" => "core_setting.value.rest_of_world",
        "Square" => "core_setting.value.square",
        "Game" => "core_setting.value.game",
        "English" => "core_setting.value.english",
        "French" => "core_setting.value.french",
        "German" => "core_setting.value.german",
        "Italian" => "core_setting.value.italian",
        "Spanish" => "core_setting.value.spanish",
        "Dutch" => "core_setting.value.dutch",
        "Japanese" => "core_setting.value.japanese",
        "Korean" => "core_setting.value.korean",
        _ => return std::borrow::Cow::Borrowed(raw),
    };
    std::borrow::Cow::Borrowed(crate::i18n::t(key))
}

fn description_for(_emulator: &str, id: &str) -> &'static str {
    let key = match id {
        "fullscreen" => "core_setting.desc.fullscreen",
        "aspect" => "core_setting.desc.aspect",
        "integer_scale" => "core_setting.desc.integer_scale",
        "vsync" => "core_setting.desc.vsync",
        "show_fps" => "core_setting.desc.show_fps",
        "volume" => "core_setting.desc.volume",
        "rumble" => "core_setting.desc.rumble",
        "render_scale" => "core_setting.desc.render_scale",
        "widescreen" => "core_setting.desc.widescreen",
        "fxaa" | "anti_aliasing" | "aa" => "core_setting.desc.fxaa",
        "anisotropy" => "core_setting.desc.anisotropy",
        "tex_filter" | "texture_filter" => "core_setting.desc.tex_filter",
        "deinterlace" => "core_setting.desc.deinterlace",
        "port1_card" | "port2_card" => "core_setting.desc.port1_card",
        "port_a_vmu" | "port_b_vmu" => "core_setting.desc.port_a_vmu",
        "slot_a_card" | "slot_b_card" => "core_setting.desc.slot_a_card",
        "progressive_scan" => "core_setting.desc.progressive_scan",
        "pal60" => "core_setting.desc.pal60",
        "dsp" => "core_setting.desc.dsp",
        "cable" => "core_setting.desc.cable",
        "broadcast" => "core_setting.desc.broadcast",
        "vmu_overlay" => "core_setting.desc.vmu_overlay",
        "tex_upscale" => "core_setting.desc.tex_upscale",
        "palette" | "shades" | "mono_palette" | "f18a_palette" => "core_setting.desc.palette",
        "overscan" | "crop_overscan" | "hide_left_bar" => "core_setting.desc.overscan",
        "ntsc_filter" | "ntsc_blend" | "hires_blend" => "core_setting.desc.ntsc_filter",
        "color_correction" | "colour_correction" => "core_setting.desc.color_correction",
        "frame_blending" | "lcd_ghosting" | "phosphor" | "frame_mix" => {
            "core_setting.desc.frame_blending"
        }
        "no_sprite_limit" => "core_setting.desc.no_sprite_limit",
        "cpu_overclock" | "cpu_speed" => "core_setting.desc.cpu_overclock",
        "hd_packs" | "hd_textures" => "core_setting.desc.hd_packs",
        "region" => "core_setting.desc.region",
        "screen_layout" => "core_setting.desc.screen_layout",
        "screen_rotation" | "rotation" => "core_setting.desc.screen_rotation",
        "swap_screens" => "core_setting.desc.swap_screens",
        "cd_speed" | "disc_speed" | "fds_fast_load" => "core_setting.desc.cd_speed",
        "keypad_opacity" => "core_setting.desc.keypad_opacity",
        "zapper_crosshair" | "phaser_crosshair" | "crosshair" => {
            "core_setting.desc.zapper_crosshair"
        }
        "cpu" => "core_setting.desc.cpu",
        "gpu" => "core_setting.desc.gpu",
        "hrtf" => "core_setting.desc.hrtf",
        "analog_mode" => "core_setting.desc.analog_mode",
        "turbo_cross" | "turbo_circle" => "core_setting.desc.turbo_cross",
        "cache_shaders" => "core_setting.desc.cache_shaders",
        "docked" => "core_setting.desc.docked",
        "fps_limit" => "core_setting.desc.fps_limit",
        "texture_compression" => "core_setting.desc.texture_compression",
        "memory_use" => "core_setting.desc.memory_use",
        "async_shaders" => "core_setting.desc.async_shaders",
        "stream_transport" => "core_setting.desc.stream_transport",
        "stream_stats_overlay" => "core_setting.desc.stream_stats_overlay",
        "stream_encoder" => "core_setting.desc.stream_encoder",
        "stream_fullcolor" => "core_setting.desc.stream_fullcolor",
        "stream_rate_control" => "core_setting.desc.stream_rate_control",
        "stream_bitrate" => "core_setting.desc.stream_bitrate",
        "stream_crf" => "core_setting.desc.stream_crf",
        "stream_paint_over" => "core_setting.desc.stream_paint_over",
        "stream_turbo" => "core_setting.desc.stream_turbo",
        "stream_use_cpu" => "core_setting.desc.stream_use_cpu",
        "stream_cpu_threads" => "core_setting.desc.stream_cpu_threads",
        "stream_audio_bitrate" => "core_setting.desc.stream_audio_bitrate",
        "stream_volume" => "core_setting.desc.stream_volume",
        "stream_antialiasing" => "core_setting.desc.stream_antialiasing",
        "stream_scale" => "core_setting.desc.stream_scale",
        _ => return "",
    };
    crate::i18n::t(key)
}

/// Per-game override file path inside a core's data directory (`<core_data>/games/<game_id>.txt`).
#[must_use]
pub fn game_override_path(core_data_dir: &Path, game_id: &str) -> PathBuf {
    core_data_dir.join("games").join(format!("{game_id}.txt"))
}

/// Reads key-value `name = value` pairs from a settings or per-game override file.
#[must_use]
pub fn read_kv(path: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let Some(text) = forge_app::texts::read(path) else {
        return map;
    };
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some((k, v)) = line.split_once('=') {
            let (k, v) = (k.trim(), v.trim());
            if !k.is_empty() {
                map.insert(k.to_owned(), v.to_owned());
            }
        }
    }
    map
}

/// Writes key-value `name = value` pairs atomically to `path`.
///
/// # Errors
/// Parent directories cannot be created or the file cannot be written.
pub fn write_kv(path: &Path, map: &BTreeMap<String, String>) -> std::io::Result<()> {
    let mut out = String::new();
    for (k, v) in map {
        out.push_str(k);
        out.push_str(" = ");
        out.push_str(v);
        out.push('\n');
    }
    forge_app::texts::write(path, &out)
}

/// Saves a single setting override for `game_id`.
///
/// # Errors
/// File I/O failure.
pub fn save_game_override(
    core_data_dir: &Path,
    game_id: &str,
    setting_id: &str,
    value: &str,
) -> std::io::Result<()> {
    let path = game_override_path(core_data_dir, game_id);
    let mut map = read_kv(&path);
    map.insert(setting_id.to_owned(), value.to_owned());
    write_kv(&path, &map)
}

/// Removes one setting override for `game_id` (falling back to the core default).
///
/// # Errors
/// File I/O failure.
pub fn clear_game_override(
    core_data_dir: &Path,
    game_id: &str,
    setting_id: &str,
) -> std::io::Result<()> {
    let path = game_override_path(core_data_dir, game_id);
    let mut map = read_kv(&path);
    map.remove(setting_id);
    if map.is_empty() {
        return forge_app::texts::remove(&path);
    }
    write_kv(&path, &map)
}

/// Clears every per-game override for `game_id`.
///
/// # Errors
/// File I/O failure.
pub fn clear_all_game_overrides(core_data_dir: &Path, game_id: &str) -> std::io::Result<()> {
    let path = game_override_path(core_data_dir, game_id);
    forge_app::texts::remove(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_core_settings_across_all_categories() {
        assert_eq!(classify("xbemu", "render_scale", false).0, SettingCategory::Video);
        assert_eq!(classify("xbemu", "hrtf", false).0, SettingCategory::Audio);
        assert_eq!(classify("nesemu", "region", false).0, SettingCategory::System);
        assert_eq!(classify("nesemu", "hd_packs", false).0, SettingCategory::Enhancements);
        assert_eq!(classify("mdemu", "port_1", true).0, SettingCategory::Input);
        assert_eq!(classify("dsemu", "screen_layout", false).0, SettingCategory::Video);
        assert_eq!(classify("ps1emu", "ntsc_blend", false).0, SettingCategory::Video);
        assert_eq!(classify("ps1emu", "analog_mode", false).0, SettingCategory::Input);
        assert_eq!(classify("ps1emu", "turbo_cross", false).0, SettingCategory::Enhancements);
        assert_eq!(classify("ps1emu", "turbo_circle", true).0, SettingCategory::Input);
        assert_eq!(classify("nx2emu", "texture_compression", false).0, SettingCategory::Video);
        assert_eq!(classify("nx2emu", "docked", false).0, SettingCategory::System);
        assert_eq!(classify("nx2emu", "memory_use", false).0, SettingCategory::System);
        assert_eq!(classify("nx2emu", "fps_limit", false).0, SettingCategory::Enhancements);
        assert_eq!(classify("nx2emu", "async_shaders", false).0, SettingCategory::Enhancements);
        assert!(!description("docked").is_empty());
        assert!(!description("async_shaders").is_empty());
        assert!(!description("ntsc_blend").is_empty());
        assert!(!description("analog_mode").is_empty());
        assert!(!description("turbo_cross").is_empty());
        assert!(!description("turbo_circle").is_empty());
    }

    #[test]
    fn game_overrides_round_trip_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        save_game_override(dir.path(), "abc123", "aspect", "16:9").unwrap();
        save_game_override(dir.path(), "abc123", "overscan", "Crop").unwrap();
        let kv = read_kv(&game_override_path(dir.path(), "abc123"));
        assert_eq!(kv.get("aspect").map(String::as_str), Some("16:9"));
        clear_game_override(dir.path(), "abc123", "aspect").unwrap();
        let kv2 = read_kv(&game_override_path(dir.path(), "abc123"));
        assert!(!kv2.contains_key("aspect"));
        assert!(kv2.contains_key("overscan"));
        clear_all_game_overrides(dir.path(), "abc123").unwrap();
        assert!(!game_override_path(dir.path(), "abc123").exists());
    }

    #[test]
    fn core_profile_store_layers_default_named_and_custom_with_controls_and_touch() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = CoreProfileStore::default();
        store.default.settings.insert("aspect".into(), "4:3".into());
        store.default.settings.insert("vsync".into(), "1".into());
        store.default.controls = Some("A = south\n".into());

        // Reserved names are rejected.
        assert!(store.create_profile("Default", None).is_err());
        assert!(store.create_profile("custom", None).is_err());
        assert!(store.create_profile("   ", None).is_err());

        // Create a named profile overriding aspect and touch layout.
        let mut fps = ProfileData::default();
        fps.settings.insert("aspect".into(), "16:9".into());
        fps.touch_layout = Some("mode = bezel\n".into());
        store.create_profile("N64 FPS", Some(fps)).unwrap();
        assert!(store.create_profile("n64 fps", None).is_err());

        // Assign GoldenEye to N64 FPS.
        store.assign_game_profile("goldeneye", "GoldenEye 007", Some("N64 FPS"));
        assert_eq!(store.game_profile_label("goldeneye"), "N64 FPS");
        assert!(!store.is_game_custom("goldeneye"));
        let res = store.resolve_for_game("goldeneye");
        assert_eq!(res.settings.get("aspect").map(String::as_str), Some("16:9"));
        assert_eq!(res.settings.get("vsync").map(String::as_str), Some("1"));
        assert_eq!(res.controls.as_deref(), Some("A = south\n"));
        assert_eq!(res.touch_layout.as_deref(), Some("mode = bezel\n"));

        // Tweaking a setting in-game switches the game to Custom without altering N64 FPS or Default.
        store.set_game_setting_override("goldeneye", "GoldenEye 007", "show_fps", "1");
        assert_eq!(store.game_profile_label("goldeneye"), CUSTOM_PROFILE);
        assert!(store.is_game_custom("goldeneye"));
        assert!(!store.profiles["N64 FPS"].settings.contains_key("show_fps"));
        assert!(!store.default.settings.contains_key("show_fps"));

        // Promoting Custom to a new named profile preserves the diff and switches the game to it.
        let promoted =
            store.promote_game_to_profile("goldeneye", "GoldenEye 007", "GoldenEye 60").unwrap();
        assert_eq!(promoted, "GoldenEye 60");
        assert_eq!(store.game_profile_label("goldeneye"), "GoldenEye 60");
        assert!(!store.is_game_custom("goldeneye"));
        assert_eq!(
            store.profiles["GoldenEye 60"].settings.get("show_fps").map(String::as_str),
            Some("1")
        );

        // Renaming a profile re-links assigned games.
        store.rename_profile("GoldenEye 60", "GE Pro").unwrap();
        assert_eq!(store.game_profile_label("goldeneye"), "GE Pro");

        // Persistence round-trip.
        store.save(dir.path(), "n64emu").unwrap();
        let reloaded = CoreProfileStore::load(dir.path(), "n64emu");
        assert_eq!(reloaded, store);

        // Deleting a profile resets assigned games back to Default and prunes empty entries.
        let mut store2 = reloaded;
        assert!(store2.delete_profile("GE Pro"));
        assert_eq!(store2.game_profile_label("goldeneye"), DEFAULT_PROFILE);
        assert!(!store2.games.contains_key("goldeneye"));
    }

    #[test]
    fn setting_values_parse_format_and_step() {
        assert_eq!(SettingValues::Toggle.parse("1"), Some(1));
        assert_eq!(SettingValues::Toggle.parse("Off"), Some(0));
        assert_eq!(SettingValues::Toggle.format_display(1), "On");
        assert_eq!(SettingValues::Toggle.step(0, true, true), 1);

        let choices = SettingValues::Choice(vec!["4:3".into(), "Console".into(), "16:9".into()]);
        assert_eq!(choices.parse("Square"), Some(1));
        assert_eq!(choices.format_persisted(2), "16:9");
        assert_eq!(choices.step(2, true, true), 0);

        let range = SettingValues::Range { min: 0, max: 100, step: 5, unit: "%".into() };
        assert_eq!(range.parse("75"), Some(75));
        assert_eq!(range.parse("120"), None);
        assert_eq!(range.format_display(75), "75%");
        assert_eq!(range.step(100, true, false), 100);
    }

    #[test]
    fn core_settings_localize_labels_descriptions_categories_and_values() {
        crate::i18n::set_locale(crate::i18n::Locale::Es);
        assert_eq!(SettingCategory::Video.label(), "Vídeo");
        assert_eq!(SettingCategory::Enhancements.label(), "Mejoras");
        assert_eq!(localized_label("render_scale", "Internal resolution"), "Resolución interna");
        assert_eq!(localized_label("widescreen", "Widescreen (16:9)"), "Pantalla ancha (16:9)");
        assert_eq!(localized_label("future_unseen_opt", "Future Option"), "Future Option");
        assert_eq!(SettingValues::Toggle.format_display(1), "Activado");
        assert_eq!(SettingValues::Toggle.format_display(0), "Desactivado");
        assert_eq!(localized_value("Stretch"), "Estirar");
        assert_eq!(localized_value("16:9"), "16:9");
        assert!(
            description("render_scale").contains("Resolución")
                || description("render_scale").contains("resolución")
        );

        crate::i18n::set_locale(crate::i18n::Locale::Ja);
        assert_eq!(SettingCategory::Audio.label(), "オーディオ");
        assert_eq!(localized_label("render_scale", "Internal resolution"), "内部解像度");
        assert_eq!(SettingValues::Toggle.format_display(1), "オン");
        assert_eq!(localized_value("Compact"), "コンパクト");

        crate::i18n::set_locale(crate::i18n::Locale::En);
    }
}
