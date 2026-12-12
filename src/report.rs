//! **In-app compatibility reporting, bug reporting, and getting help.**
//!
//! Lowers the barrier for players to update game compatibility or report bugs:
//! - Queries the hub compatibility API (`https://emuforge.org/hub/api/v1/<emulator>/titles/<id>.json`)
//!   to show the game's current recorded status (`Playable`, `In game`, `Responds`, ...).
//! - Lets players update compatibility right from the Pause Menu or Game Details screen, choosing
//!   either **"Save this report and keep playing"** (queued in `<data_dir>/pending_reports.json`)
//!   or **"File now on GitHub"**.
//! - Opens the system browser straight to a pre-filled GitHub new-issue URL with the game title,
//!   canonical ID, emulator version/commit, OS/arch, and compatibility change already populated,
//!   inviting players to get a GitHub account and bring their AI agent (Google Gemini / Anthropic
//!   Claude) to help improve emuforge.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Hub API root for fetching a title's current compatibility status.
pub const HUB_API_BASE: &str = "https://emuforge.org/hub/api/v1";

/// Standard emuforge compatibility stages, matching `emuforge.org`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompatStage {
    /// Run to its end by a movie or player.
    Playable,
    /// Reached gameplay and responds to controls.
    InGame,
    /// Responds to controls (for example in menus).
    Responds,
    /// Shows a picture and keeps running.
    Starts,
    /// Shows a picture then stops early / crashes.
    StopsEarly,
    /// Shows no picture / black screen.
    NoPicture,
    /// No report recorded yet.
    #[default]
    Untested,
}

impl CompatStage {
    /// All selectable stages for updating compatibility, best first.
    pub const SELECTABLE: [Self; 6] = [
        Self::Playable,
        Self::InGame,
        Self::Responds,
        Self::Starts,
        Self::StopsEarly,
        Self::NoPicture,
    ];

    /// Human-readable label shown in the UI and GitHub issue body.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Playable => "Playable",
            Self::InGame => "In game",
            Self::Responds => "Responds (Menus)",
            Self::Starts => "Starts (Intro)",
            Self::StopsEarly => "Stops early",
            Self::NoPicture => "No picture",
            Self::Untested => "Untested",
        }
    }

    /// Parses a stage string from the hub API JSON (`"playable"`, `"in-game"`, ...).
    #[must_use]
    pub fn from_api(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "playable" => Self::Playable,
            "in-game" | "in_game" | "ingame" => Self::InGame,
            "responds" => Self::Responds,
            "starts" => Self::Starts,
            "stops" | "stops-early" => Self::StopsEarly,
            "none" | "nothing" | "no-picture" => Self::NoPicture,
            _ => Self::Untested,
        }
    }
}

/// Kind of report being queued or filed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReportKind {
    /// Updating a game's compatibility status.
    Compatibility,
    /// Filing a bug or visual/audio glitch report.
    Bug,
}

/// A saved report waiting to be filed on GitHub (or filed immediately).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingReport {
    /// Compatibility update vs bug report.
    pub kind: ReportKind,
    /// Emulator repository id (`"nesemu"`, `"xbemu"`, ...).
    pub emulator: String,
    /// Core version & commit string.
    pub version: String,
    /// Game title.
    pub game_title: String,
    /// Canonical emuforge game id.
    pub game_id: String,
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
    if emulator.is_empty() || game_id.is_empty() {
        return CompatStage::Untested;
    }
    let url = format!("{HUB_API_BASE}/{emulator}/titles/{game_id}.json");
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(4)))
        .build()
        .new_agent();
    let Ok(mut resp) = agent.get(&url).header("User-Agent", "emuforge-frontend/0.1").call() else {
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

/// Path where saved/queued reports are stored (`<data_dir>/pending_reports.json`).
#[must_use]
pub fn pending_path(data_dir: &Path) -> PathBuf {
    data_dir.join("pending_reports.json")
}

/// Loads all saved reports queued for filing later.
#[must_use]
pub fn load_pending(data_dir: &Path) -> Vec<PendingReport> {
    let Ok(text) = std::fs::read_to_string(pending_path(data_dir)) else {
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
        !(r.emulator == report.emulator && r.game_id == report.game_id && r.kind == report.kind)
    });
    all.push(report);
    let count = all.len();
    let json = serde_json::to_string_pretty(&all).unwrap_or_else(|_| "[]".into());
    std::fs::create_dir_all(data_dir)?;
    std::fs::write(pending_path(data_dir), json)?;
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
        std::fs::write(pending_path(data_dir), json)?;
    }
    Ok(())
}

/// Builds a pre-filled GitHub new-issue URL for a compatibility update or bug report.
#[must_use]
pub fn github_issue_url(report: &PendingReport) -> String {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let (labels, title, body) = match report.kind {
        ReportKind::Compatibility => {
            let title = format!(
                "Compatibility: {} ({} -> {})",
                report.game_title,
                report.previous.label(),
                report.reported.label()
            );
            let mut body = format!(
                "### Compatibility Report (submitted from emuforge)\n\n\
                 - **Game:** {}\n\
                 - **Game ID:** `{}`\n\
                 - **Core:** `{}` ({})\n\
                 - **Platform:** `{os}/{arch}`\n\
                 - **Previous status:** {}\n\
                 - **Reported status:** {}\n",
                report.game_title,
                report.game_id,
                report.emulator,
                report.version,
                report.previous.label(),
                report.reported.label(),
            );
            if !report.note.trim().is_empty() {
                let _ = write!(body, "\n### Notes\n{}\n", report.note.trim());
            } else {
                body.push_str("\n### Notes (optional)\n<!-- Add any extra details or screenshots if you like. -->\n");
            }
            body.push_str(
                "\n---\n*Want to help fix this game? Clone [emuforge/harness](https://github.com/emuforge/harness) and point your AI agent (Google Gemini or Anthropic Claude) at this issue!*\n",
            );
            ("compatibility", title, body)
        }
        ReportKind::Bug => {
            let title = format!("Bug: {} ({})", report.game_title, report.emulator);
            let mut body = format!(
                "### Bug Report (submitted from emuforge)\n\n\
                 - **Game:** {}\n\
                 - **Game ID:** `{}`\n\
                 - **Core:** `{}` ({})\n\
                 - **Platform:** `{os}/{arch}`\n\
                 - **Current compatibility status:** {}\n\n\
                 ### What happened\n",
                report.game_title,
                report.game_id,
                report.emulator,
                report.version,
                report.previous.label(),
            );
            if !report.note.trim().is_empty() {
                body.push_str(report.note.trim());
                body.push('\n');
            } else {
                body.push_str("Describe the bug, glitch, or crash you saw:\n");
            }
            body.push_str(
                "\n---\n*Want to help fix this issue? Clone [emuforge/harness](https://github.com/emuforge/harness) and run it with Google Gemini or Anthropic Claude!*\n",
            );
            ("bug", title, body)
        }
    };

    format!(
        "https://github.com/emuforge/{}/issues/new?labels={}&title={}&body={}",
        encode_query(&report.emulator),
        encode_query(labels),
        encode_query(&title),
        encode_query(&body),
    )
}

/// Direct URL for getting help and learning how to contribute with an AI agent.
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
    status.map(|_| ()).map_err(|e| format!("could not open browser: {e}"))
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
    fn github_url_prefills_game_and_compatibility_transition() {
        let report = PendingReport {
            kind: ReportKind::Compatibility,
            emulator: "nesemu".into(),
            version: "0.0.1".into(),
            game_title: "Super Mario Bros.".into(),
            game_id: "0123456789abcdef".into(),
            previous: CompatStage::Starts,
            reported: CompatStage::Playable,
            note: "Played through World 8-4 with zero glitches".into(),
        };
        let url = github_issue_url(&report);
        assert!(url.starts_with("https://github.com/emuforge/nesemu/issues/new?"));
        assert!(url.contains("labels=compatibility"));
        assert!(url.contains("Super%20Mario%20Bros."));
        assert!(url.contains("0123456789abcdef"));
        assert!(url.contains("Playable"));
    }

    #[test]
    fn pending_reports_save_load_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let report = PendingReport {
            kind: ReportKind::Compatibility,
            emulator: "snesemu".into(),
            version: "0.0.1".into(),
            game_title: "Chrono Trigger".into(),
            game_id: "deadbeef".into(),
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
