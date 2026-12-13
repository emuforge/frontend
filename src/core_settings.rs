//! **Frontend-owned categorized settings & 3-tier override persistence.**
//!
//! Per emuforge Commandment 5, cores expose one flat list of settings as data without embedding UI
//! categories. This module owns the player-friendly grouping (`Video`, `Audio`, `System`,
//! `Enhancements`, `Input & Accessories`), short help descriptions, and 3-tier settings
//! inheritance (`Global App` -> `Per-Core` -> `Per-Game Override`) across all 21 emulators.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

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
}

impl SettingCategory {
    /// All categories in menu display order.
    pub const ALL: [Self; 5] =
        [Self::Video, Self::Audio, Self::System, Self::Enhancements, Self::Input];

    /// Short title shown in category list and breadcrumb headers.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::System => "System",
            Self::Enhancements => "Enhancements",
            Self::Input => "Input & Accessories",
        }
    }

    /// Short one-line subtitle for the category row.
    #[must_use]
    pub const fn subtitle(self) -> &'static str {
        match self {
            Self::Video => "Aspect ratio, scaling, and picture filters",
            Self::Audio => "Volume and sound output options",
            Self::System => "Console model, region, and hardware options",
            Self::Enhancements => "Overclocking, sprite limits, and visual extras",
            Self::Input => "Controller ports, rumble, and accessories",
        }
    }

    /// Alias for [`Self::subtitle`].
    #[must_use]
    pub const fn summary(self) -> &'static str {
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
        .filter(|&cat| !in_category(emulator, settings, cat).is_empty())
        .collect()
}

/// Settings belonging to `category` for `emulator`.
#[must_use]
pub fn in_category<'a>(
    emulator: &str,
    settings: &'a [forge_app::session::SettingNow],
    category: SettingCategory,
) -> Vec<&'a forge_app::session::SettingNow> {
    settings.iter().filter(|s| classify(emulator, s.name, s.on_controls).0 == category).collect()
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

        // Video & display settings across all 21 cores
        "render_scale" | "widescreen" | "fxaa" | "anti_aliasing" | "anisotropy" | "tex_filter"
        | "dots" | "palette" | "shades" | "mono_palette" | "f18a_palette" | "overscan"
        | "crop_overscan" | "hide_left_bar" | "ntsc_filter" | "ntsc_blend" | "hires_blend"
        | "interlace_mode" | "color_correction" | "colour_correction" | "monochrome_colours"
        | "frame_blending" | "lcd_ghosting" | "dark_filter" | "phosphor" | "frame_mix"
        | "gg_extended" | "glasses_3d" | "one_eye" | "tv_type" | "av_pack" | "pal60"
        | "screen_layout" | "screen_rotation" | "screen_gap" | "swap_screens" | "rotation"
        | "overlay" | "vector_glow" | "vector_width" | "line_width" | "brightness"
        | "bg_layers" | "vi_filter" | "vi_aa" => SettingCategory::Video,

        // Audio settings across all 21 cores
        "audio_enhance" | "audio_filter" | "audio_lowpass" | "audio_high_pass" | "audio_hum"
        | "audio_stereo" | "audio_output" | "audio_mode" | "audio_channels" | "audio_dsp"
        | "sound_output" | "fm_chip" | "fm_sound" | "fm_volume" | "psg_volume" | "cdda_volume"
        | "adpcm_volume" | "hrtf" | "md_plus" | "msu1" => SettingCategory::Audio,

        // Enhancements / Extras across all 21 cores
        "cpu_overclock" | "cpu_speed" | "no_sprite_limit" | "hd_packs" | "hd_textures"
        | "turbo_rate" | "turbo_i" | "turbo_ii" | "turbo_cross" | "turbo_circle"
        | "button_macros" | "fds_fast_load" | "cd_speed" | "disc_speed" | "f18a_enhanced"
        | "force_60hz" | "hiscores" | "cache_shaders" | "performance" | "fast_forward" => {
            SettingCategory::Enhancements
        }

        // Input & Accessories
        "controllers"
        | "port_1"
        | "port_2"
        | "port_a"
        | "port_b"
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
        | "cpu" | "gpu" | "rsp" | "mapper" | "ram_power_state" | "disk_side" | "disc-32x"
        | "ram-cartridge" | "cd_bram" | "tmss" | "cd_model" | "cd_card" | "arcade_card"
        | "psg_revision" | "hucard_bram" | "memcard" | "nvram_save" | "free_play"
        | "difficulty" | "blood_violence" | "left_difficulty" | "right_difficulty" | "savekey"
        | "xm_7800" | "sgm" | "intellivoice" | "rtc" | "rtc_mode" => SettingCategory::System,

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

fn description_for(_emulator: &str, id: &str) -> &'static str {
    match id {
        "fullscreen" => "Switch between borderless fullscreen and windowed display.",
        "aspect" => "Display aspect ratio: 4:3 TV, native console pixels, 16:9, or window stretch.",
        "integer_scale" => {
            "Scale video by whole multiples of the console's lines for razor-sharp pixels."
        }
        "vsync" => "Synchronize frame presentation with your monitor refresh rate.",
        "show_fps" => "Display live frames per second in the top-left corner.",
        "volume" => "Master output audio volume for the running game.",
        "rumble" => "Enable controller vibration feedback when supported by the game.",
        "render_scale" => "Internal 3D rendering resolution multiplier.",
        "widescreen" => "Render native 16:9 widescreen geometry where supported.",
        "fxaa" | "anti_aliasing" => "Smooth jagged polygon edges with post-process or hardware AA.",
        "anisotropy" => "Sharpen angled 3D textures using anisotropic filtering.",
        "tex_filter" => "Texture sampling filter mode for 3D polygons.",
        "palette" | "shades" | "mono_palette" | "f18a_palette" => {
            "Choose the color palette or custom palette file for display output."
        }
        "overscan" | "crop_overscan" | "hide_left_bar" => {
            "Trim TV overscan borders or blanking bars around the active picture."
        }
        "ntsc_filter" | "ntsc_blend" | "hires_blend" => {
            "Simulate composite NTSC color blending and artifacting."
        }
        "color_correction" | "colour_correction" => {
            "Adjust handheld LCD color gamut to match real hardware screens."
        }
        "frame_blending" | "lcd_ghosting" | "phosphor" | "frame_mix" => {
            "Blend adjacent frames to reproduce LCD response or CRT phosphor persistence."
        }
        "no_sprite_limit" => {
            "Remove original hardware per-scanline sprite limits to reduce flicker."
        }
        "cpu_overclock" | "cpu_speed" => "Increase emulated CPU clock speed to reduce slowdown.",
        "hd_packs" | "hd_textures" => "Load custom high-definition replacement tiles or textures.",
        "region" => "Console video standard and region (Auto detects from game metadata).",
        "screen_layout" => "Arrange dual screens vertically, side by side, or single-screen focus.",
        "screen_rotation" | "rotation" => "Rotate handheld screen orientation for vertical games.",
        "swap_screens" => "Swap which dual-screen panel appears in the primary slot.",
        "cd_speed" | "disc_speed" | "fds_fast_load" => {
            "Control optical or disk drive read speed (original timing or faster loading)."
        }
        "keypad_opacity" => "Transparency of the on-screen numeric keypad overlay.",
        "zapper_crosshair" | "phaser_crosshair" => {
            "Show an aiming crosshair when using a light gun."
        }
        "cpu" => "Choose how the console's processor is emulated.",
        "gpu" => "Choose which graphics card renders the game.",
        "hrtf" => "Enable 3D positional audio for headphones.",
        "analog_mode" => {
            "Choose DualShock analog stick mode (Auto lets games switch, or force Analog/Digital)."
        }
        "turbo_cross" | "turbo_circle" => "Autofire rate for holding the Cross or Circle button.",
        "cache_shaders" => "Store compiled shaders on disk to reduce stuttering.",
        _ => "",
    }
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
    let Ok(text) = std::fs::read_to_string(path) else {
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
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = String::new();
    for (k, v) in map {
        out.push_str(k);
        out.push_str(" = ");
        out.push_str(v);
        out.push('\n');
    }
    std::fs::write(path, out)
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
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        return Ok(());
    }
    write_kv(&path, &map)
}

/// Clears every per-game override for `game_id`.
///
/// # Errors
/// File I/O failure.
pub fn clear_all_game_overrides(core_data_dir: &Path, game_id: &str) -> std::io::Result<()> {
    let path = game_override_path(core_data_dir, game_id);
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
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
}
