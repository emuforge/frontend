//! **Multi-save (SRM / battery / memory card) backup profiles, import, and export.**
//!
//! Keeps multiple named backup snapshots alongside a core's active battery save (`saves/<id>/`),
//! and imports/exports standard raw emulator save formats (`.srm`, `.sav`, `.eep`, `.fla`, `.mcr`,
//! `.bin`), automatically handling common size padding (e.g. RetroArch `.srm` vs raw `.sav`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::SYSTEMS;
use crate::core_settings::{self, CoreProfileStore};

/// One saved backup profile for a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveBackup {
    /// Human-readable label (for example `"Backup 2026-12-12 14:30"`).
    pub name: String,
    /// Full path on disk.
    pub path: PathBuf,
    /// File size in bytes.
    pub bytes: u64,
    /// Last modification timestamp.
    pub modified: Option<SystemTime>,
}

/// Directory storing multi-save backup profiles for `(core_data_dir, game_id)`.
#[must_use]
pub fn backups_dir(core_data_dir: &Path, game_id: &str) -> PathBuf {
    core_data_dir.join("save_backups").join(game_id)
}

/// Default folder where exported `.srm`/`.sav` files are placed for easy user access.
#[must_use]
pub fn exports_dir(core_data_dir: &Path) -> PathBuf {
    core_data_dir.join("save_exports")
}

/// Lists all backup profiles for `(core_data_dir, game_id)`, newest first.
#[must_use]
pub fn list_backups(core_data_dir: &Path, game_id: &str) -> Vec<SaveBackup> {
    let dir = backups_dir(core_data_dir, game_id);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        let name =
            path.file_stem().map_or_else(|| "Backup".into(), |s| s.to_string_lossy().into_owned());
        out.push(SaveBackup { name, path, bytes: meta.len(), modified: meta.modified().ok() });
    }
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.name.cmp(&a.name)));
    out
}

/// Creates a new timestamped backup snapshot of `save_bytes`.
///
/// # Errors
/// Empty save bytes or file I/O failure.
pub fn create_backup(
    core_data_dir: &Path,
    game_id: &str,
    save_bytes: &[u8],
) -> Result<PathBuf, String> {
    if save_bytes.is_empty() {
        return Err("this game has no battery save RAM to back up".into());
    }
    let dir = backups_dir(core_data_dir, game_id);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create backup folder: {e}"))?;
    let secs = forge_app::clock::unix_secs();
    let path = dir.join(format!("backup-{secs}.srm"));
    std::fs::write(&path, save_bytes).map_err(|e| format!("cannot write backup: {e}"))?;
    Ok(path)
}

/// Deletes a backup profile from disk.
///
/// # Errors
/// File removal failure.
pub fn delete_backup(path: &Path) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|e| format!("cannot delete backup: {e}"))
}

/// Exports `save_bytes` to `<core_data_dir>/save_exports/<safe_title>.<ext>` (e.g. `.srm` or `.sav`).
///
/// # Errors
/// Empty save bytes or file I/O failure.
pub fn export_save(
    core_data_dir: &Path,
    game_title: &str,
    ext: &str,
    save_bytes: &[u8],
) -> Result<PathBuf, String> {
    if save_bytes.is_empty() {
        return Err("this game has no battery save RAM to export".into());
    }
    let dir = exports_dir(core_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create export folder: {e}"))?;
    let safe: String = game_title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '_' })
        .collect::<String>()
        .trim()
        .to_owned();
    let stem = if safe.is_empty() { "game" } else { &safe };
    let clean_ext = ext.trim_start_matches('.');
    let path = dir.join(format!("{stem}.{clean_ext}"));
    std::fs::write(&path, save_bytes).map_err(|e| format!("cannot export save: {e}"))?;
    Ok(path)
}

/// Lists importable save files (`.srm`, `.sav`, `.eep`, `.fla`, `.mcr`, `.bin`) in `exports_dir`.
#[must_use]
pub fn list_importable(core_data_dir: &Path) -> Vec<SaveBackup> {
    let dir = exports_dir(core_data_dir);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let exts = ["srm", "sav", "eep", "fla", "mcr", "bin"];
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ok_ext = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)));
        if !ok_ext {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        let name =
            path.file_name().map_or_else(|| "save".into(), |s| s.to_string_lossy().into_owned());
        out.push(SaveBackup { name, path, bytes: meta.len(), modified: meta.modified().ok() });
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// How a cabemu save starts. It has a part for each version of the game, so its size varies.
const CABEMU_SAVE: &[u8] = b"CABS";

/// Adapts imported save bytes to match `expected_len` (when known) by trimming trailing RetroArch
/// RTC trailers or zero-padding undersized raw dumps. A cabemu save stays as it is.
#[must_use]
pub fn normalize_import(raw: &[u8], expected_len: Option<usize>) -> Vec<u8> {
    if raw.starts_with(CABEMU_SAVE) {
        return raw.to_vec();
    }
    let Some(want) = expected_len.filter(|&n| n > 0) else {
        return raw.to_vec();
    };
    if raw.len() == want {
        return raw.to_vec();
    }
    if raw.len() > want {
        // Common case: RetroArch `.srm` appends 44-48 bytes of RTC state after battery RAM.
        return raw[..want].to_vec();
    }
    let mut padded = vec![0u8; want];
    padded[..raw.len()].copy_from_slice(raw);
    padded
}

/// Formats byte sizes cleanly (`8 KB`, `128 KB`, `2.0 MB`, `1.25 GB`).
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * 1024 * 1024;
    if bytes < KB {
        format!("{bytes} B")
    } else if bytes < MB {
        format!("{} KB", bytes / KB)
    } else if bytes < GB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    }
}

/// Formats a relative timestamp (`just now`, `5m ago`, `2h ago`, `4d ago`).
#[must_use]
pub fn format_age(modified: Option<SystemTime>) -> String {
    let Some(t) = modified else { return String::new() };
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let now = forge_app::clock::unix_secs();
    if now < secs {
        return "just now".into();
    }
    let el = std::time::Duration::from_secs(now - secs);
    let secs = el.as_secs();
    if secs < 60 {
        "just now".into()
    } else if secs < 3600 {
        format!("{}m ago", secs / 60)
    } else if secs < 86_400 {
        format!("{}h ago", secs / 3600)
    } else {
        format!("{}d ago", secs / 86_400)
    }
}

/// Summary of saves, backups, and savestates stored on disk for one emulator core.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreSavesSummary {
    /// Emulator identifier (`"nesemu"`, `"snesemu"`, ...).
    pub emulator: &'static str,
    /// Human-readable system name.
    pub display_name: &'static str,
    /// Matching index in [`SYSTEMS`].
    pub system_idx: usize,
    /// Core data directory containing `saves/`, `save_backups/`, `states/`.
    pub core_dir: PathBuf,
    /// Number of distinct games with any save, backup, or savestate.
    pub game_count: usize,
    /// Number of active battery save files.
    pub save_count: usize,
    /// Number of backup snapshots across all games.
    pub backup_count: usize,
    /// Number of savestate slots across all games.
    pub state_count: usize,
    /// Total bytes across active saves, backups, and savestate files.
    pub total_bytes: u64,
}

/// Summary of one game's saves, backups, and savestates under a core.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameSaveEntry {
    /// Canonical game id (file stem under `saves/` or folder name under `states/`).
    pub game_id: String,
    /// Resolved human-readable game title (falls back to `game_id`).
    pub title: String,
    /// Active battery save file path (`<core_dir>/saves/<game_id>.sav`) if present on disk.
    pub save_path: Option<PathBuf>,
    /// Size of active battery save in bytes (`0` if absent).
    pub save_bytes: u64,
    /// Last modification timestamp of the active battery save.
    pub save_modified: Option<SystemTime>,
    /// Number of backup snapshots under `save_backups/<game_id>/`.
    pub backup_count: usize,
    /// Number of occupied savestate slots under `states/<game_id>/`.
    pub state_count: usize,
    /// Total bytes across this game's save, backups, and savestates.
    pub total_bytes: u64,
    /// Most recent modification time across save, backups, and states.
    pub last_modified: Option<SystemTime>,
}

/// One occupied savestate slot for a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotSummary {
    /// Slot index (`0..10`).
    pub slot: usize,
    /// Path to `slot<N>.state`.
    pub state_path: PathBuf,
    /// Path to `slot<N>.bmp` thumbnail (may or may not exist).
    pub bmp_path: PathBuf,
    /// Combined size of `.state` + `.bmp` in bytes.
    pub bytes: u64,
    /// Last modification time of `.state`.
    pub modified: Option<SystemTime>,
}

fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else { return 0 };
    let mut total = 0u64;
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(meta) = std::fs::metadata(&p) {
            if meta.is_file() {
                total = total.saturating_add(meta.len());
            } else if meta.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            }
        }
    }
    total
}

fn newest_time(a: Option<SystemTime>, b: Option<SystemTime>) -> Option<SystemTime> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

/// Scans one core's data directory for all games that have battery saves, backups, or savestates.
#[must_use]
pub fn scan_core_games(
    frontend_data: &Path,
    android: bool,
    emulator: &str,
    known_titles: &HashMap<String, String>,
) -> Vec<GameSaveEntry> {
    let core_dir = core_settings::core_data_dir(frontend_data, android, emulator);
    scan_core_games_in_dir(&core_dir, frontend_data, emulator, known_titles)
}

/// Scans `core_dir` directly (useful for testing and `scan_cores`).
#[must_use]
pub fn scan_core_games_in_dir(
    core_dir: &Path,
    frontend_data: &Path,
    emulator: &str,
    known_titles: &HashMap<String, String>,
) -> Vec<GameSaveEntry> {
    let mut map: BTreeMap<String, GameSaveEntry> = BTreeMap::new();
    let store = CoreProfileStore::load(frontend_data, emulator);
    let resolve_title = |gid: &str| -> String {
        if let Some(t) = known_titles.get(gid)
            && !t.trim().is_empty()
        {
            return t.clone();
        }
        if let Some(e) = store.games.get(gid)
            && !e.title.trim().is_empty()
        {
            return e.title.clone();
        }
        gid.to_owned()
    };

    // 1. Active battery saves: `<core_dir>/saves/<game_id>.sav` (or `.srm`/`.eep`/`.fla`/`.mcr`)
    let saves_dir = core_dir.join("saves");
    if let Ok(entries) = std::fs::read_dir(&saves_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
            if stem.is_empty() || stem.starts_with('.') {
                continue;
            }
            let Ok(meta) = std::fs::metadata(&path) else { continue };
            let mtime = meta.modified().ok();
            let rec = map.entry(stem.to_owned()).or_insert_with(|| GameSaveEntry {
                game_id: stem.to_owned(),
                title: resolve_title(stem),
                save_path: None,
                save_bytes: 0,
                save_modified: None,
                backup_count: 0,
                state_count: 0,
                total_bytes: 0,
                last_modified: None,
            });
            rec.save_path = Some(path);
            rec.save_bytes = meta.len();
            rec.save_modified = mtime;
            rec.total_bytes = rec.total_bytes.saturating_add(meta.len());
            rec.last_modified = newest_time(rec.last_modified, mtime);
        }
    }

    // 2. Multi-save backup snapshots: `<core_dir>/save_backups/<game_id>/*`
    let bdir = core_dir.join("save_backups");
    if let Ok(entries) = std::fs::read_dir(&bdir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(gid) = path.file_name().and_then(|s| s.to_str()) else { continue };
            let backups = list_backups(core_dir, gid);
            if backups.is_empty() {
                continue;
            }
            let b_bytes: u64 = backups.iter().map(|b| b.bytes).sum();
            let b_mtime = backups.iter().filter_map(|b| b.modified).max();
            let rec = map.entry(gid.to_owned()).or_insert_with(|| GameSaveEntry {
                game_id: gid.to_owned(),
                title: resolve_title(gid),
                save_path: None,
                save_bytes: 0,
                save_modified: None,
                backup_count: 0,
                state_count: 0,
                total_bytes: 0,
                last_modified: None,
            });
            rec.backup_count = backups.len();
            rec.total_bytes = rec.total_bytes.saturating_add(b_bytes);
            rec.last_modified = newest_time(rec.last_modified, b_mtime);
        }
    }

    // 3. Savestate slots: `<core_dir>/states/<game_id>/slot<0..9>.state`
    let sdir = core_dir.join("states");
    if let Ok(entries) = std::fs::read_dir(&sdir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(gid) = path.file_name().and_then(|s| s.to_str()) else { continue };
            let slots = list_game_slots(core_dir, gid);
            if slots.is_empty() {
                continue;
            }
            let state_bytes = dir_size_bytes(&path);
            let s_mtime = slots.iter().filter_map(|s| s.modified).max();
            let rec = map.entry(gid.to_owned()).or_insert_with(|| GameSaveEntry {
                game_id: gid.to_owned(),
                title: resolve_title(gid),
                save_path: None,
                save_bytes: 0,
                save_modified: None,
                backup_count: 0,
                state_count: 0,
                total_bytes: 0,
                last_modified: None,
            });
            rec.state_count = slots.len();
            rec.total_bytes = rec.total_bytes.saturating_add(state_bytes);
            rec.last_modified = newest_time(rec.last_modified, s_mtime);
        }
    }

    let mut out: Vec<GameSaveEntry> = map.into_values().collect();
    out.sort_by(|a, b| {
        b.last_modified
            .cmp(&a.last_modified)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    out
}

/// Scans all known emuforge cores and returns summaries for cores that have any saves, backups, or
/// savestates on disk.
#[must_use]
pub fn scan_cores(
    frontend_data: &Path,
    android: bool,
    known_titles: &HashMap<String, String>,
) -> Vec<CoreSavesSummary> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (sys_idx, sys) in SYSTEMS.iter().enumerate() {
        let Some(emu) = sys.emulator_id() else { continue };
        if !seen.insert(emu) {
            continue;
        }
        let core_dir = core_settings::core_data_dir(frontend_data, android, emu);
        let games = scan_core_games_in_dir(&core_dir, frontend_data, emu, known_titles);
        if games.is_empty() {
            continue;
        }
        let save_count = games.iter().filter(|g| g.save_path.is_some()).count();
        let backup_count: usize = games.iter().map(|g| g.backup_count).sum();
        let state_count: usize = games.iter().map(|g| g.state_count).sum();
        let total_bytes: u64 = games.iter().map(|g| g.total_bytes).sum();
        out.push(CoreSavesSummary {
            emulator: emu,
            display_name: sys.name,
            system_idx: sys_idx,
            core_dir,
            game_count: games.len(),
            save_count,
            backup_count,
            state_count,
            total_bytes,
        });
    }
    out.sort_by(|a, b| {
        b.total_bytes.cmp(&a.total_bytes).then_with(|| a.display_name.cmp(b.display_name))
    });
    out
}

/// Lists all occupied savestate slots (`0..10`) for `(core_dir, game_id)`.
#[must_use]
pub fn list_game_slots(core_dir: &Path, game_id: &str) -> Vec<SlotSummary> {
    let dir = core_dir.join("states").join(game_id);
    let mut out = Vec::new();
    for slot in 0..forge_menu::SLOTS {
        let state_path = dir.join(format!("slot{slot}.state"));
        let Ok(meta) = std::fs::metadata(&state_path) else { continue };
        if !meta.is_file() {
            continue;
        }
        let bmp_path = dir.join(format!("slot{slot}.bmp"));
        let bmp_len = std::fs::metadata(&bmp_path).map_or(0, |m| m.len());
        out.push(SlotSummary {
            slot,
            state_path,
            bmp_path,
            bytes: meta.len().saturating_add(bmp_len),
            modified: meta.modified().ok(),
        });
    }
    out
}

/// Deletes a savestate slot via `forge_app::slots::Slots::delete` so `.state`, `.bmp`, `.needs`,
/// and orphaned sidecar files in `files/` are removed cleanly.
///
/// # Errors
/// Returns an error if removing any slot file fails.
pub fn delete_state_slot(
    core_dir: &Path,
    emulator: &'static str,
    game_id: &str,
    slot: usize,
) -> Result<(), String> {
    #[cfg(target_family = "wasm")]
    {
        let _ = (core_dir, emulator, game_id, slot);
        return Err("slot deletion is handled by emuserver in the browser".into());
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let slots = forge_app::slots::Slots::new(core_dir, emulator, game_id);
        slots.delete(slot).map_err(|e| format!("cannot delete slot {slot}: {e}"))
    }
}

/// Deletes every occupied savestate slot for `(core_dir, game_id)`.
///
/// # Errors
/// Returns an error if removing a slot fails.
pub fn clear_all_game_states(
    core_dir: &Path,
    emulator: &'static str,
    game_id: &str,
) -> Result<usize, String> {
    #[cfg(target_family = "wasm")]
    {
        let _ = (core_dir, emulator, game_id);
        return Ok(0);
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let slots = forge_app::slots::Slots::new(core_dir, emulator, game_id);
        let mut removed = 0usize;
        for slot in 0..forge_menu::SLOTS {
            if slots.is_used(slot) {
                slots.delete(slot).map_err(|e| format!("cannot delete slot {slot}: {e}"))?;
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// Exports a savestate `.state` file into `<core_dir>/save_exports/<safe_title>_slot<N>.state`.
///
/// # Errors
/// Returns an error if reading or writing fails.
pub fn export_state_slot(
    core_dir: &Path,
    game_title: &str,
    slot: usize,
    state_path: &Path,
) -> Result<PathBuf, String> {
    let bytes = std::fs::read(state_path).map_err(|e| format!("cannot read savestate: {e}"))?;
    let dir = exports_dir(core_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create export folder: {e}"))?;
    let safe: String = game_title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_') { c } else { '_' })
        .collect::<String>()
        .trim()
        .to_owned();
    let stem = if safe.is_empty() { "game" } else { &safe };
    let out = dir.join(format!("{stem}_slot{slot}.state"));
    std::fs::write(&out, bytes).map_err(|e| format!("cannot export savestate: {e}"))?;
    Ok(out)
}

/// Restores `backup_path` into the active battery save path for `(core_dir, game_id)`, creating an
/// automatic safety backup of any existing active save first.
///
/// # Errors
/// Returns an error on file I/O failure.
pub fn restore_backup_to_save(
    core_dir: &Path,
    game_id: &str,
    active_save_path: Option<&Path>,
    backup_path: &Path,
) -> Result<PathBuf, String> {
    let raw = std::fs::read(backup_path).map_err(|e| format!("cannot read backup: {e}"))?;
    let dest = active_save_path
        .map(Path::to_path_buf)
        .unwrap_or_else(|| core_dir.join("saves").join(format!("{game_id}.sav")));
    if dest.is_file()
        && let Ok(existing) = std::fs::read(&dest)
        && !existing.is_empty()
    {
        let _ = create_backup(core_dir, game_id, &existing);
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create saves folder: {e}"))?;
    }
    forge_app::files::replace(&dest, &raw).map_err(|e| format!("cannot write save: {e}"))?;
    Ok(dest)
}

/// Imports an external save file into `(core_dir, game_id)` (normalizing size against any existing
/// active save and taking a safety backup first).
///
/// # Errors
/// Returns an error on file I/O failure.
pub fn import_save_to_game(
    core_dir: &Path,
    game_id: &str,
    active_save_path: Option<&Path>,
    import_path: &Path,
) -> Result<PathBuf, String> {
    let raw = std::fs::read(import_path).map_err(|e| format!("cannot read import file: {e}"))?;
    if raw.is_empty() {
        return Err("import file is empty".into());
    }
    let dest = active_save_path
        .map(Path::to_path_buf)
        .unwrap_or_else(|| core_dir.join("saves").join(format!("{game_id}.sav")));
    let expected_len = if dest.is_file() {
        if let Ok(existing) = std::fs::read(&dest)
            && !existing.is_empty()
        {
            let _ = create_backup(core_dir, game_id, &existing);
            Some(existing.len())
        } else {
            None
        }
    } else {
        None
    };
    let normalized = normalize_import(&raw, expected_len);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create saves folder: {e}"))?;
    }
    forge_app::files::replace(&dest, &normalized).map_err(|e| format!("cannot write save: {e}"))?;
    Ok(dest)
}

/// Deletes an active battery save file from disk.
///
/// # Errors
/// Returns an error on file removal failure.
pub fn delete_active_save(save_path: &Path) -> Result<(), String> {
    std::fs::remove_file(save_path).map_err(|e| format!("cannot delete save: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_export_and_normalize_save_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let data = vec![0xAB; 8192];
        let b = create_backup(dir.path(), "game1", &data).unwrap();
        assert_eq!(list_backups(dir.path(), "game1").len(), 1);
        let exp = export_save(dir.path(), "Super Mario World!", "srm", &data).unwrap();
        assert!(exp.ends_with("Super Mario World_.srm"));
        assert_eq!(list_importable(dir.path()).len(), 1);
        // RetroArch 48-byte RTC trailer trimmed cleanly to 8192 bytes.
        let mut with_rtc = data.clone();
        with_rtc.extend_from_slice(&[0xFF; 48]);
        assert_eq!(normalize_import(&with_rtc, Some(8192)), data);

        let two_versions = [b"CABS\x02\x02".as_slice(), &[7; 298]].concat();
        assert_eq!(normalize_import(&two_versions, Some(154)), two_versions);
        assert_eq!(normalize_import(&two_versions, Some(500)), two_versions);
        delete_backup(&b).unwrap();
        assert!(list_backups(dir.path(), "game1").is_empty());
    }

    #[test]
    fn scan_and_manage_saves_and_states_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let core_dir = dir.path().join("snesemu");
        std::fs::create_dir_all(core_dir.join("saves")).unwrap();
        let sav = core_dir.join("saves").join("smw.sav");
        std::fs::write(&sav, vec![0x11; 8192]).unwrap();
        let slots = forge_app::slots::Slots::new(&core_dir, "snesemu", "smw");
        slots.save(2, &[1, 2, 3, 4], (2, 2), &[255; 16]).unwrap();

        let mut titles = HashMap::new();
        titles.insert("smw".into(), "Super Mario World".into());
        let games = scan_core_games_in_dir(&core_dir, dir.path(), "snesemu", &titles);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Super Mario World");
        assert_eq!(games[0].save_bytes, 8192);
        assert_eq!(games[0].state_count, 1);

        let exported =
            export_state_slot(&core_dir, "Super Mario World", 2, &slots.state_path(2)).unwrap();
        assert!(exported.is_file());

        delete_state_slot(&core_dir, "snesemu", "smw", 2).unwrap();
        assert!(list_game_slots(&core_dir, "smw").is_empty());

        let b = create_backup(&core_dir, "smw", &vec![0x22; 8192]).unwrap();
        restore_backup_to_save(&core_dir, "smw", Some(&sav), &b).unwrap();
        assert_eq!(std::fs::read(&sav).unwrap()[0], 0x22);

        delete_active_save(&sav).unwrap();
        assert!(!sav.exists());
    }
}
