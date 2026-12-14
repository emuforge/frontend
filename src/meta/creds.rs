//! **User-owned API credentials**, kept in `credentials.toml` in the app's data folder
//! (separate from `settings.txt` so secrets are never shared in bug reports, and written with
//! owner-only permissions on Unix). Secrets are never printed by [`std::fmt::Debug`].

use std::fmt;
use std::path::Path;

/// The credentials file, in the data folder.
pub const FILE: &str = "credentials.toml";

/// User-owned credentials for metadata providers (IGDB via Twitch OAuth2, and optional
/// SteamGridDB API v2 artwork enhancement).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Credentials {
    /// Twitch application Client ID for IGDB.
    pub igdb_client_id: String,
    /// Twitch application Client Secret for IGDB.
    pub igdb_client_secret: String,
    /// Cached Twitch App Access Token (Bearer).
    pub igdb_token: String,
    /// Unix timestamp (seconds) when `igdb_token` expires.
    pub igdb_expires_at: i64,
    /// Personal SteamGridDB API v2 Bearer key for Heroes, Logos, and Grids.
    pub steamgriddb_api_key: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("igdb_client_id", &mask(&self.igdb_client_id))
            .field(
                "igdb_client_secret",
                &if self.igdb_client_secret.is_empty() { "" } else { "***" },
            )
            .field("igdb_token", &if self.igdb_token.is_empty() { "" } else { "***" })
            .field("igdb_expires_at", &self.igdb_expires_at)
            .field("steamgriddb_api_key", &mask(&self.steamgriddb_api_key))
            .finish()
    }
}

/// Masks a secret or token for safe UI display.
pub fn mask(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    if chars.len() <= 8 {
        return "*".repeat(chars.len());
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}....{tail}")
}

impl Credentials {
    /// Reads credentials from `data/credentials.toml`, returning empty defaults when absent.
    pub fn read(data: &Path) -> Self {
        match std::fs::read_to_string(data.join(FILE)) {
            Ok(text) => Self::parse(&text),
            Err(_) => Self::default(),
        }
    }

    /// Parses credentials from key/value lines (accepting optional TOML quotes).
    pub fn parse(text: &str) -> Self {
        let mut creds = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = unquote(value.trim());
            match key.trim() {
                "igdb_client_id" | "ID" => creds.igdb_client_id = value,
                "igdb_client_secret" | "SECRET" => creds.igdb_client_secret = value,
                "igdb_token" => creds.igdb_token = value,
                "igdb_expires_at" => creds.igdb_expires_at = value.parse().unwrap_or(0),
                "steamgriddb_api_key" => creds.steamgriddb_api_key = value,
                _ => {}
            }
        }
        creds
    }

    /// Serializes credentials cleanly in TOML key/value format.
    pub fn text(&self) -> String {
        let mut out = String::from(
            "# emuforge user API credentials (keep private; not part of settings.txt).\n",
        );
        if !self.igdb_client_id.is_empty() {
            out.push_str(&format!("igdb_client_id = {}\n", quote(&self.igdb_client_id)));
        }
        if !self.igdb_client_secret.is_empty() {
            out.push_str(&format!("igdb_client_secret = {}\n", quote(&self.igdb_client_secret)));
        }
        if !self.igdb_token.is_empty() {
            out.push_str(&format!("igdb_token = {}\n", quote(&self.igdb_token)));
            out.push_str(&format!("igdb_expires_at = {}\n", self.igdb_expires_at));
        }
        if !self.steamgriddb_api_key.is_empty() {
            out.push_str(&format!(
                "steamgriddb_api_key = {}\n",
                quote(&self.steamgriddb_api_key)
            ));
        }
        out
    }

    /// Writes credentials atomically with mode `0600` on Unix.
    ///
    /// # Errors
    /// Returns any filesystem error.
    pub fn write(&self, data: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(data)?;
        let tmp = data.join(format!("{FILE}.new"));
        std::fs::write(&tmp, self.text())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(tmp, data.join(FILE))
    }

    /// Whether IGDB Client ID and Client Secret are both filled in.
    pub fn has_igdb(&self) -> bool {
        !self.igdb_client_id.trim().is_empty() && !self.igdb_client_secret.trim().is_empty()
    }

    /// Whether a SteamGridDB API v2 personal key is configured.
    pub fn has_steamgriddb(&self) -> bool {
        !self.steamgriddb_api_key.trim().is_empty()
    }

    /// Whether a cached IGDB Bearer token is still valid (with a 5-minute safety margin).
    pub fn igdb_token_valid(&self, now_secs: i64) -> bool {
        !self.igdb_token.is_empty() && self.igdb_expires_at > now_secs + 300
    }
}

fn quote(s: &str) -> String {
    let escaped = s.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

fn unquote(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        s[1..s.len() - 1].replace("\\\"", "\"").replace("\\\\", "\\")
    } else if s.len() >= 2 && s.starts_with('\'') && s.ends_with('\'') {
        s[1..s.len() - 1].to_owned()
    } else {
        s.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_round_trip_and_redact_debug() {
        let dir = tempfile::tempdir().expect("tempdir");
        let creds = Credentials {
            igdb_client_id: "client123456".into(),
            igdb_client_secret: "supersecretvalue".into(),
            igdb_token: "tok_abcdef123456".into(),
            igdb_expires_at: 2_000_000_000,
            steamgriddb_api_key: "sgdb_key_secret_9876".into(),
        };
        creds.write(dir.path()).expect("written");
        let loaded = Credentials::read(dir.path());
        assert_eq!(loaded, creds);
        let dbg = format!("{loaded:?}");
        assert!(!dbg.contains("supersecretvalue"));
        assert!(!dbg.contains("tok_abcdef123456"));
        assert!(!dbg.contains("sgdb_key_secret_9876"));
    }

    #[test]
    fn mask_hides_middle_characters() {
        assert_eq!(mask(""), "");
        assert_eq!(mask("short"), "*****");
        assert_eq!(mask("abcdefghijkl"), "abcd....ijkl");
    }
}
