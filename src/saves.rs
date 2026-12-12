//! **Multi-save (SRM / battery / memory card) backup profiles, import, and export.**
//!
//! Keeps multiple named backup snapshots alongside a core's active battery save (`saves/<id>/`),
//! and imports/exports standard raw emulator save formats (`.srm`, `.sav`, `.eep`, `.fla`, `.mcr`,
//! `.bin`), automatically handling common size padding (e.g. RetroArch `.srm` vs raw `.sav`).

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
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

/// Adapts imported save bytes to match `expected_len` (when known) by trimming trailing RetroArch
/// RTC trailers or zero-padding undersized raw dumps.
#[must_use]
pub fn normalize_import(raw: &[u8], expected_len: Option<usize>) -> Vec<u8> {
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

/// Formats byte sizes cleanly (`8 KB`, `128 KB`, `2.0 MB`).
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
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
        delete_backup(&b).unwrap();
        assert!(list_backups(dir.path(), "game1").is_empty());
    }
}
