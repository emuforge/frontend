//! **In-app compatibility reporting, bug reporting, and getting help.**
//!
//! Compatibility updates follow the emuforge harness format (`schema: 2` batch JSON under
//! `results/` in `emuforge/<emulator>-compatibility`, matching `gbemu-compatibility/pull/1`).
//! Bug reports pre-fill an issue on `emuforge/<emulator>`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Hub API root for fetching a title's current compatibility status.
pub const HUB_API_BASE: &str = "https://emuforge.org/hub/api/v1";

/// Canonical emuforge compatibility stages, matching `forge-lab::report::Stage` and `emuforge.org`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CompatStage {
    /// No report recorded yet.
    #[default]
    Untested,
    /// Shows no picture / black screen.
    Nothing,
    /// Shows a picture.
    Picture,
    /// Responds to controls (for example in menus).
    Responds,
    /// Reached gameplay and responds to controls.
    InGame,
    /// Played to its ending.
    Playable,
}

impl CompatStage {
    /// What the database says of a game.
    pub fn of(stage: crate::meta::Stage) -> Self {
        use crate::meta::Stage;
        match stage {
            Stage::Nothing => Self::Nothing,
            Stage::Picture => Self::Picture,
            Stage::Responds => Self::Responds,
            Stage::InGame => Self::InGame,
            Stage::Playable => Self::Playable,
        }
    }

    /// All selectable stages for updating compatibility, best first.
    pub const SELECTABLE: [Self; 5] =
        [Self::Playable, Self::InGame, Self::Responds, Self::Picture, Self::Nothing];

    /// Human-readable label matching emuforge.org and harness PR tables.
    #[must_use]
    pub fn label(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Playable => t("compat.playable"),
            Self::InGame => t("compat.in_game"),
            Self::Responds => t("compat.responds"),
            Self::Picture => t("compat.picture"),
            Self::Nothing => t("compat.nothing"),
            Self::Untested => t("compat.untested"),
        }
    }

    /// Plain description of what each stage means for players.
    #[must_use]
    pub fn detail(self) -> &'static str {
        use crate::i18n::t;
        match self {
            Self::Playable => t("compat.playable_desc"),
            Self::InGame => t("compat.in_game_desc"),
            Self::Responds => t("compat.responds_desc"),
            Self::Picture => t("compat.picture_desc"),
            Self::Nothing => t("compat.nothing_desc"),
            Self::Untested => t("compat.untested_desc"),
        }
    }

    /// Canonical `schema: 2` JSON stage slug (`forge-lab::report::Stage::name`).
    #[must_use]
    pub const fn api_name(self) -> &'static str {
        match self {
            Self::Playable => "playable",
            Self::InGame => "in-game",
            Self::Responds => "responds",
            Self::Picture => "picture",
            Self::Nothing | Self::Untested => "nothing",
        }
    }

    /// Parses a stage string from the hub API JSON (`"playable"`, `"in-game"`, ...).
    #[must_use]
    pub fn from_api(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "playable" => Self::Playable,
            "in-game" | "in_game" | "ingame" => Self::InGame,
            "responds" => Self::Responds,
            "picture" | "starts" => Self::Picture,
            "nothing" | "none" | "no-picture" => Self::Nothing,
            _ => Self::Untested,
        }
    }
}

/// Kind of report being queued or filed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportKind {
    /// Updating a game's compatibility status in `<emulator>-compatibility`.
    Compatibility,
    /// Filing a bug report in `<emulator>`.
    Bug,
}

/// A saved report waiting to be filed on GitHub (or filed immediately).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PendingReport {
    /// Compatibility update vs bug report.
    pub kind: ReportKind,
    /// Emulator repository id (`"nesemu"`, `"gbemu"`, ...).
    pub emulator: String,
    /// Core version string (`"0.0.1"`).
    pub version: String,
    /// Build commit hash (12+ hex chars when known).
    #[serde(default)]
    pub commit: String,
    /// Display title of the game.
    pub game_title: String,
    /// Canonical emuforge title slug (`emuforge_identify`).
    pub game_id: String,
    /// Canonical emuforge release slug (`emuforge_identify`, e.g. `usa-europe-dd6e952b`).
    #[serde(default)]
    pub release: String,
    /// Session duration in seconds, rounded to tenths.
    #[serde(default)]
    pub seconds: f64,
    /// Previously known status from the hub.
    pub previous: CompatStage,
    /// New status reported by the player.
    pub reported: CompatStage,
    /// Optional short player note.
    #[serde(default)]
    pub note: String,
}

/// Fetches a game's current recorded compatibility status from the hub API.
/// Returns `CompatStage::Untested` when offline or not yet in the database.
#[must_use]
pub fn fetch_current_status(emulator: &str, game_id: &str) -> CompatStage {
    #[cfg(target_family = "wasm")]
    {
        let _ = (emulator, game_id);
        return CompatStage::Untested;
    }
    #[cfg(not(target_family = "wasm"))]
    {
        if emulator.is_empty() || game_id.is_empty() {
            return CompatStage::Untested;
        }
        let url = format!("{HUB_API_BASE}/{emulator}/titles/{game_id}.json");
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(std::time::Duration::from_secs(4)))
            .build()
            .new_agent();
        let Ok(mut resp) = agent.get(&url).header("User-Agent", "emuforge-frontend/0.1").call()
        else {
            return CompatStage::Untested;
        };
        let Ok(text) = resp.body_mut().read_to_string() else {
            return CompatStage::Untested;
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) else {
            return CompatStage::Untested;
        };
        val["entry"]["stage"].as_str().map(CompatStage::from_api).unwrap_or(CompatStage::Untested)
    }
}

/// Path where saved/queued reports are stored (`<data_dir>/pending_reports.json`).
#[must_use]
pub fn pending_path(data_dir: &Path) -> PathBuf {
    data_dir.join("pending_reports.json")
}

/// Loads all saved reports queued for filing later.
#[must_use]
pub fn load_pending(data_dir: &Path) -> Vec<PendingReport> {
    let Some(text) = forge_app::texts::read(&pending_path(data_dir)) else {
        return Vec::new();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

/// Saves a report into `<data_dir>/pending_reports.json` so the player can keep playing and file later.
///
/// # Errors
/// File I/O failure.
pub fn save_pending(data_dir: &Path, report: PendingReport) -> std::io::Result<usize> {
    let mut all = load_pending(data_dir);
    all.retain(|r| {
        !(r.emulator == report.emulator
            && r.game_id == report.game_id
            && r.release == report.release
            && r.kind == report.kind)
    });
    all.push(report);
    let count = all.len();
    let json = serde_json::to_string_pretty(&all).unwrap_or_else(|_| "[]".into());
    forge_app::texts::write(&pending_path(data_dir), &json)?;
    Ok(count)
}

/// Removes a report by index after filing it.
///
/// # Errors
/// File I/O failure.
pub fn remove_pending(data_dir: &Path, index: usize) -> std::io::Result<()> {
    let mut all = load_pending(data_dir);
    if index < all.len() {
        all.remove(index);
        let json = serde_json::to_string_pretty(&all).unwrap_or_else(|_| "[]".into());
        forge_app::texts::write(&pending_path(data_dir), &json)?;
    }
    Ok(())
}

/// Converts a game title (with or without trailing `(World)` / `(USA)` / `[!]` tags) into the
/// canonical lowercase hyphenated compatibility database slug (e.g. `"Golden Axe (World)"` ->
/// `"golden-axe"`).
#[must_use]
pub fn slugify_title(raw: &str) -> String {
    let base = raw.split(['(', '[']).next().unwrap_or(raw).trim();
    slugify_word(base, raw)
}

/// Builds the pre-filled GitHub new-issue URL for a compatibility report (on
/// `emuforge/<emulator>-compatibility/issues/new`) or a bug report (on
/// `emuforge/<emulator>/issues/new`).
#[must_use]
pub fn github_issue_url(report: &PendingReport) -> String {
    match report.kind {
        ReportKind::Compatibility => github_compat_issue_url(report),
        ReportKind::Bug => github_bug_url(report),
    }
}

fn github_compat_issue_url(report: &PendingReport) -> String {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let cpu = host_cpu();
    let title_slug = slugify_word(&report.game_id, &slugify_title(&report.game_title));
    let release = if report.release.is_empty() {
        "unknown".to_owned()
    } else {
        slugify_word(&report.release, "unknown")
    };
    let clean_name =
        report.game_title.split(['(', '[']).next().unwrap_or(&report.game_title).trim();
    let display_name = if clean_name.is_empty() { report.game_title.as_str() } else { clean_name };
    let build = if !report.commit.is_empty() {
        format!("{} ({})", report.version, report.commit)
    } else {
        report.version.clone()
    };
    let secs = ((report.seconds.clamp(1.0, 86_400.0)) * 10.0).round() / 10.0;
    let secs_whole = secs.round() as u64;
    let title = format!(
        "Compatibility: {display_name} ({} -> {})",
        report.previous.label(),
        report.reported.label()
    );
    let arrow = if report.reported > report.previous {
        " (up)"
    } else if report.reported < report.previous && report.previous != CompatStage::Untested {
        " (down)"
    } else {
        ""
    };
    let compat_link = format!(
        "https://emuforge.org/emulators/{}/compatibility/?game={title_slug}",
        report.emulator
    );
    let mut body = format!(
        "Played by a person on `{}` `{build}` in emuforge.\n\n\
         | Game | Title ID | Release | Played | Before | Now |\n\
         |---|---|---|---|---|---|\n\
         | [{display_name}]({compat_link}) | `{title_slug}` | `{release}` | {secs_whole} s | {} | **{}**{arrow} |\n\n\
         ### Machine\n\
         - **OS / Arch:** `{os}/{arch}`\n\
         - **CPU:** {cpu}\n",
        report.emulator,
        report.previous.label(),
        report.reported.label(),
    );
    if !report.note.trim().is_empty() {
        let _ = write!(body, "\n### Notes\n{}\n", report.note.trim());
    } else {
        body.push_str(
            "\n### Notes (optional)\n<!-- Add any details about glitches, menus, or how far you played. -->\n",
        );
    }
    let structured = serde_json::json!({
        "emulator": report.emulator,
        "version": report.version,
        "commit": report.commit,
        "title": title_slug,
        "release": release,
        "stage": report.reported.api_name(),
        "seconds": secs,
        "host": { "os": os, "arch": arch, "cpu": cpu },
    });
    let _ = write!(
        body,
        "\n<details>\n<summary>Structured report data</summary>\n\n```json\n{}\n```\n\n</details>\n",
        serde_json::to_string_pretty(&structured).unwrap_or_default()
    );
    format!(
        "https://github.com/emuforge/{}-compatibility/issues/new?labels=compatibility&title={}&body={}",
        encode_query(&report.emulator),
        encode_query(&title),
        encode_query(&body),
    )
}

fn github_bug_url(report: &PendingReport) -> String {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let title = format!("Bug: {} ({})", report.game_title, report.emulator);
    let build = if report.commit.is_empty() {
        report.version.clone()
    } else {
        format!("{} ({})", report.version, &report.commit[..report.commit.len().min(12)])
    };
    let release = if report.release.is_empty() { "unknown" } else { report.release.as_str() };
    let mut body = format!(
        "### Game\n\
         - **Title:** {}\n\
         - **Title ID:** `{}`\n\
         - **Release:** `{release}`\n\
         - **Build:** `{}` `{build}`\n\
         - **Machine:** `{os}/{arch}`\n\
         - **Current compatibility:** {}\n\n\
         ### What happened\n",
        report.game_title,
        report.game_id,
        report.emulator,
        report.previous.label(),
    );
    if !report.note.trim().is_empty() {
        body.push_str(report.note.trim());
        body.push('\n');
    } else {
        body.push_str(
            "Describe what you did step by step, what you expected, and what happened:\n",
        );
    }
    format!(
        "https://github.com/emuforge/{}/issues/new?labels=bug&title={}&body={}",
        encode_query(&report.emulator),
        encode_query(&title),
        encode_query(&body),
    )
}

/// Direct URL for getting help and learning how to contribute.
#[must_use]
pub const fn help_url() -> &'static str {
    "https://github.com/emuforge/harness#readme"
}

/// Direct URL for opening a general frontend issue on GitHub.
#[must_use]
pub const fn frontend_issues_url() -> &'static str {
    "https://github.com/emuforge/frontend/issues/new"
}

/// Opens an HTTPS URL in the user's default web browser.
///
/// # Errors
/// The URL is not HTTPS or the platform opener command failed to launch.
pub fn open_browser(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("refusing to open non-HTTPS URL".into());
    }
    #[cfg(target_os = "linux")]
    let status = std::process::Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(target_os = "android")]
    let status: std::io::Result<std::process::Child> =
        Err(std::io::Error::other("open the URL from your browser on Android"));
    #[cfg(target_os = "ios")]
    let status: std::io::Result<std::process::Child> =
        Err(std::io::Error::other("open the URL from Safari on iOS"));
    #[cfg(target_family = "wasm")]
    let status: std::io::Result<std::process::Child> =
        Err(std::io::Error::other("opening links is handled by the browser"));
    status.map(|_| ()).map_err(|e| format!("could not open browser: {e}"))
}

fn slugify_word(primary: &str, fallback: &str) -> String {
    let clean = |s: &str| -> String {
        let mut out = String::new();
        let mut dash = false;
        for c in s.chars() {
            if c.is_ascii_alphanumeric() {
                out.push(c.to_ascii_lowercase());
                dash = false;
            } else if c == '_' {
                out.push('_');
                dash = false;
            } else if !out.is_empty() && !dash {
                out.push('-');
                dash = true;
            }
            if out.len() >= 64 {
                break;
            }
        }
        out.trim_end_matches('-').to_owned()
    };
    let a = clean(primary);
    if !a.is_empty() {
        return a;
    }
    let b = clean(fallback);
    if !b.is_empty() { b } else { "unknown".to_owned() }
}

fn host_cpu() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(info) = std::fs::read_to_string("/proc/cpuinfo")
        && let Some(line) = info.lines().find(|l| l.starts_with("model name"))
        && let Some((_, name)) = line.split_once(':')
    {
        return name.trim().chars().take(80).collect();
    }
    "unknown".to_owned()
}

fn encode_query(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else if b == b' ' {
            out.push_str("%20");
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compat_url_targets_compatibility_repo_issues_and_strips_region_tags() {
        assert_eq!(slugify_title("Golden Axe (World)"), "golden-axe");
        assert_eq!(
            slugify_title("007 - The World Is Not Enough (USA)"),
            "007-the-world-is-not-enough"
        );
        let report = PendingReport {
            kind: ReportKind::Compatibility,
            emulator: "mdemu".into(),
            version: "0.0.1".into(),
            commit: "744a541".into(),
            game_title: "Golden Axe (World)".into(),
            game_id: "golden-axe".into(),
            release: "world-564e51f6".into(),
            seconds: 112.3,
            previous: CompatStage::InGame,
            reported: CompatStage::Playable,
            note: String::new(),
        };
        let url = github_issue_url(&report);
        assert!(url.starts_with(
            "https://github.com/emuforge/mdemu-compatibility/issues/new?labels=compatibility&title="
        ));
        assert!(url.contains("golden-axe"));
        assert!(url.contains("world-564e51f6"));
        assert!(url.contains("744a541"));
        assert!(!url.contains("744a54100000"));
        assert!(url.contains("Golden%20Axe"));
    }

    #[test]
    fn bug_url_targets_emulator_repo_issues() {
        let report = PendingReport {
            kind: ReportKind::Bug,
            emulator: "nesemu".into(),
            version: "0.0.1".into(),
            commit: "9f4520b12345".into(),
            game_title: "Super Mario Bros.".into(),
            game_id: "super-mario-bros".into(),
            release: "world-01234567".into(),
            seconds: 12.0,
            previous: CompatStage::Playable,
            reported: CompatStage::Playable,
            note: "Audio pops on title screen".into(),
        };
        let url = github_issue_url(&report);
        assert!(url.starts_with("https://github.com/emuforge/nesemu/issues/new?labels=bug"));
    }

    #[test]
    fn pending_reports_save_load_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let report = PendingReport {
            kind: ReportKind::Compatibility,
            emulator: "snesemu".into(),
            version: "0.0.1".into(),
            commit: "be60a9401234".into(),
            game_title: "Chrono Trigger".into(),
            game_id: "chrono-trigger".into(),
            release: "usa-deadbeef".into(),
            seconds: 42.3,
            previous: CompatStage::Untested,
            reported: CompatStage::InGame,
            note: String::new(),
        };
        assert_eq!(save_pending(dir.path(), report.clone()).unwrap(), 1);
        assert_eq!(load_pending(dir.path()), vec![report]);
        remove_pending(dir.path(), 0).unwrap();
        assert!(load_pending(dir.path()).is_empty());
    }
}
