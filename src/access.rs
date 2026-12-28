//! Shared access-control, key permission, kiosk mode, and kids mode schema matching `emuserver`.
//!
//! Used by the native `ServerClient`, `Front`, `Home`, and `Setup` (as well as `emuserver-web` on
//! WebAssembly) so server-enforced roles (`admin`, `user`, `kids`, `kiosk`), per-system
//! visibility, streaming/download flags, kiosk launch tiers, and passkey-protected kids catalogs
//! behave consistently across desktop, mobile, and browser clients.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::SYSTEMS;
use crate::home::favorite_key;

/// Access role assigned to a server key, pairing key, or active session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessRole {
    /// Full administrative access (server key `efr_...` or admin profile/session).
    #[default]
    Admin,
    /// Standard player profile with configurable streaming, download, and system visibility.
    User,
    /// Kid-safe curated library with optional passkey protection.
    Kids,
    /// Locked-down arcade/cabinet kiosk mode with configurable launch tiers.
    Kiosk,
}

impl AccessRole {
    /// All selectable roles in UI cycling order.
    pub const ALL: [Self; 4] = [Self::Admin, Self::User, Self::Kids, Self::Kiosk];

    /// Canonical lowercase wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::User => "user",
            Self::Kids => "kids",
            Self::Kiosk => "kiosk",
        }
    }

    /// Human-readable label for UI badges and selectors.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Admin => "Admin",
            Self::User => "User",
            Self::Kids => "Kids",
            Self::Kiosk => "Kiosk",
        }
    }

    /// Parses a role name case-insensitively.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "admin" => Some(Self::Admin),
            "user" | "player" => Some(Self::User),
            "kids" | "kid" => Some(Self::Kids),
            "kiosk" => Some(Self::Kiosk),
            _ => None,
        }
    }

    /// Steps to the next role in UI order.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Admin => Self::User,
            Self::User => Self::Kids,
            Self::Kids => Self::Kiosk,
            Self::Kiosk => Self::Admin,
        }
    }
}

/// Configurable launch scope tier for [`AccessRole::Kiosk`] sessions and keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KioskTier {
    /// Only `allowed_games[0]` is visible and launchable (single-cabinet / attract mode).
    SingleGame,
    /// Only games listed in `allowed_games` (intersected with `allowed_systems`) can launch.
    Curated,
    /// All games in `allowed_systems` (or all systems when `None`) in a locked-down kiosk shell.
    #[default]
    Systems,
    /// Full library (still respecting `allowed_systems` when set) in a locked-down kiosk shell.
    Full,
}

impl KioskTier {
    /// All tiers in UI cycling order.
    pub const ALL: [Self; 4] = [Self::SingleGame, Self::Curated, Self::Systems, Self::Full];

    /// Canonical lowercase wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SingleGame => "single_game",
            Self::Curated => "curated",
            Self::Systems => "systems",
            Self::Full => "full",
        }
    }

    /// Human-readable label for UI badges and key creation.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SingleGame => "Single Game",
            Self::Curated => "Curated List",
            Self::Systems => "Selected Systems",
            Self::Full => "Full Library",
        }
    }

    /// Steps to the next kiosk tier.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::SingleGame => Self::Curated,
            Self::Curated => Self::Systems,
            Self::Systems => Self::Full,
            Self::Full => Self::SingleGame,
        }
    }
}

/// Kiosk configuration attached when `role == AccessRole::Kiosk`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KioskConfig {
    /// Launch scope tier.
    pub tier: KioskTier,
    /// Allowed game identifiers (server `game_id`, `save_key`, or canonical `<system>:<title>`).
    pub allowed_games: Vec<String>,
    /// Whether savestates are permitted during kiosk play.
    pub allow_save_states: bool,
    /// Whether Settings access is permitted during kiosk play.
    pub allow_settings: bool,
    /// Whether `SingleGame` tier auto-launches its title immediately.
    pub auto_launch: bool,
}

/// Kids mode configuration attached when `role == AccessRole::Kids`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KidsConfig {
    /// Whether a parental passkey is currently configured on the server.
    pub passkey_configured: bool,
    /// Whether a kids session is permitted to edit its own favorites list.
    pub allow_favorites_edit: bool,
    /// Whether a kids session is permitted to delete saves.
    pub allow_save_delete: bool,
}

fn default_true() -> bool {
    true
}

/// Effective permissions for an active session or scoped key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyPermissions {
    /// Role (`admin`, `user`, `kids`, `kiosk`).
    pub role: AccessRole,
    /// Whether browser sign-in is permitted.
    #[serde(default = "default_true")]
    pub allow_web: bool,
    /// Whether native app (`Bearer efk_...`) sign-in is permitted.
    #[serde(default = "default_true")]
    pub allow_app: bool,
    /// Whether server-side game streaming is permitted.
    #[serde(default = "default_true")]
    pub allow_stream: bool,
    /// Whether downloading ROMs/files locally is permitted.
    #[serde(default = "default_true")]
    pub allow_download: bool,
    /// Whether multiplayer rooms and co-op are permitted.
    #[serde(default = "default_true")]
    pub allow_multiplayer: bool,
    /// Optional whitelist of canonical `SYSTEMS[i].folder` IDs (`None` = all systems allowed).
    pub allowed_systems: Option<Vec<String>>,
    /// Kiosk configuration when `role == AccessRole::Kiosk`.
    pub kiosk: Option<KioskConfig>,
    /// Kids configuration when `role == AccessRole::Kids`.
    pub kids: Option<KidsConfig>,
}

impl Default for KeyPermissions {
    fn default() -> Self {
        Self {
            role: AccessRole::Admin,
            allow_web: true,
            allow_app: true,
            allow_stream: true,
            allow_download: true,
            allow_multiplayer: true,
            allowed_systems: None,
            kiosk: None,
            kids: None,
        }
    }
}

impl KeyPermissions {
    /// Unrestricted admin permissions.
    #[must_use]
    pub fn unrestricted() -> Self {
        Self::default()
    }

    /// Standard non-admin user permissions.
    #[must_use]
    pub fn standard_user() -> Self {
        Self { role: AccessRole::User, ..Self::default() }
    }

    /// Default scoped Kids permissions.
    #[must_use]
    pub fn kids_default(passkey_configured: bool) -> Self {
        Self {
            role: AccessRole::Kids,
            allow_download: false,
            allow_multiplayer: false,
            kids: Some(KidsConfig {
                passkey_configured,
                allow_favorites_edit: false,
                allow_save_delete: false,
            }),
            ..Self::default()
        }
    }

    /// Default scoped Kiosk permissions for the given `tier`.
    #[must_use]
    pub fn kiosk_default(tier: KioskTier) -> Self {
        Self {
            role: AccessRole::Kiosk,
            allow_download: false,
            allow_multiplayer: false,
            kiosk: Some(KioskConfig {
                tier,
                allowed_games: Vec::new(),
                allow_save_states: false,
                allow_settings: false,
                auto_launch: tier == KioskTier::SingleGame,
            }),
            ..Self::default()
        }
    }

    /// Whether this permission set represents an active Kiosk session.
    #[must_use]
    pub const fn is_kiosk(&self) -> bool {
        matches!(self.role, AccessRole::Kiosk)
    }

    /// Whether this permission set represents a server-enforced Kids session.
    #[must_use]
    pub const fn is_kids(&self) -> bool {
        matches!(self.role, AccessRole::Kids)
    }

    /// Whether Settings access is permitted by these permissions.
    #[must_use]
    pub fn allows_settings(&self) -> bool {
        match self.role {
            AccessRole::Kiosk => self.kiosk.as_ref().is_some_and(|k| k.allow_settings),
            AccessRole::Kids => false,
            AccessRole::Admin | AccessRole::User => true,
        }
    }

    /// Whether savestate actions are permitted by these permissions.
    #[must_use]
    pub fn allows_save_states(&self) -> bool {
        match self.role {
            AccessRole::Kiosk => self.kiosk.as_ref().is_some_and(|k| k.allow_save_states),
            _ => true,
        }
    }

    /// Whether save deletion is permitted by these permissions.
    #[must_use]
    pub fn allows_save_delete(&self) -> bool {
        match self.role {
            AccessRole::Kiosk => false,
            AccessRole::Kids => self.kids.as_ref().is_some_and(|k| k.allow_save_delete),
            AccessRole::Admin | AccessRole::User => true,
        }
    }

    /// Whether editing favorites is permitted by these permissions.
    #[must_use]
    pub fn allows_favorites_edit(&self) -> bool {
        match self.role {
            AccessRole::Kiosk => false,
            AccessRole::Kids => self.kids.as_ref().is_some_and(|k| k.allow_favorites_edit),
            AccessRole::Admin | AccessRole::User => true,
        }
    }

    /// Whether metadata editing/scraping/artwork curation is permitted.
    #[must_use]
    pub fn allows_library_curation(&self) -> bool {
        matches!(self.role, AccessRole::Admin | AccessRole::User)
    }

    /// Whether system index `system` (in [`SYSTEMS`]) is allowed by `allowed_systems`.
    #[must_use]
    pub fn allows_system(&self, system: usize) -> bool {
        let Some(allowed) = &self.allowed_systems else {
            return true;
        };
        let Some(folder) = SYSTEMS.get(system).map(|s| s.folder) else {
            return false;
        };
        allowed.iter().any(|s| s.eq_ignore_ascii_case(folder))
    }

    /// Whether a game with `(system, plain_title, remote_id, identity_id)` is allowed to be shown
    /// and launched under kiosk rules (caller checks `allowed_systems` and kids catalog too).
    #[must_use]
    pub fn allows_kiosk_game(
        &self,
        system: usize,
        plain_title: &str,
        remote_id: Option<&str>,
        identity_id: Option<&str>,
    ) -> bool {
        if !self.allows_system(system) {
            return false;
        }
        if !self.is_kiosk() {
            return true;
        }
        let Some(kiosk) = &self.kiosk else {
            return true;
        };
        match kiosk.tier {
            KioskTier::Full | KioskTier::Systems => true,
            KioskTier::SingleGame => kiosk.allowed_games.first().is_some_and(|allowed| {
                matches_game_key(allowed, system, plain_title, remote_id, identity_id)
            }),
            KioskTier::Curated => kiosk.allowed_games.iter().any(|allowed| {
                matches_game_key(allowed, system, plain_title, remote_id, identity_id)
            }),
        }
    }

    /// Short human-readable summary of non-default restrictions for key rows and badges.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = vec![self.role.label().to_owned()];
        if let Some(kiosk) = &self.kiosk
            && self.is_kiosk()
        {
            parts.push(kiosk.tier.label().to_owned());
        }
        if let Some(sys) = &self.allowed_systems {
            if sys.is_empty() {
                parts.push("no systems".into());
            } else if sys.len() <= 3 {
                parts.push(sys.join(","));
            } else {
                parts.push(format!("{} systems", sys.len()));
            }
        }
        if !self.allow_stream {
            parts.push("no stream".into());
        }
        if !self.allow_download {
            parts.push("no dl".into());
        }
        if !self.allow_multiplayer {
            parts.push("no co-op".into());
        }
        parts.join(" · ")
    }
}

/// Checks whether a catalog entry (`game_id`, `save_key`, or canonical `<system>:<title>`) matches
/// a game in the frontend library.
#[must_use]
pub fn matches_game_key(
    candidate: &str,
    system: usize,
    plain_title: &str,
    remote_id: Option<&str>,
    identity_id: Option<&str>,
) -> bool {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return false;
    }
    if remote_id.is_some_and(|id| id == trimmed) {
        return true;
    }
    if identity_id.is_some_and(|id| id.eq_ignore_ascii_case(trimmed)) {
        return true;
    }
    let canonical = favorite_key(system, plain_title);
    trimmed.eq_ignore_ascii_case(&canonical)
}

/// Response from `GET /api/kids/config`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KidsConfigReply {
    /// Whether a server-side kids passkey is set.
    pub passkey_configured: bool,
    /// Whether the active key/session is locked to kids mode.
    pub kids_mode_enforced: bool,
    /// Whether the active key/session can add/remove kids games and manage passkey.
    pub can_manage: bool,
    /// Canonical game keys in the active kids catalog.
    pub games: Vec<String>,
}

/// One game entry returned by `GET /api/kids/games`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KidsGameEntry {
    /// Canonical key (`"<system>:<lowercase_title>"` or game ID).
    pub key: String,
    /// Optional server game ID.
    pub game_id: Option<String>,
    /// System folder ID.
    pub system: String,
    /// Display title.
    pub title: String,
    /// Unix timestamp when added.
    pub added_at: i64,
}

/// Response from `GET /api/kids/games`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KidsGamesReply {
    /// Detailed entries.
    pub games: Vec<KidsGameEntry>,
    /// Canonical key list.
    pub keys: Vec<String>,
}

/// Response from `POST /api/kids/games`, `DELETE /api/kids/games`, or `PUT /api/kids/games`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KidsMutateReply {
    /// Whether the update succeeded.
    pub ok: bool,
    /// Canonical key added (on `POST`), if any.
    pub key: Option<String>,
    /// Updated canonical kids catalog keys.
    pub keys: Vec<String>,
}

/// Response from `PUT /api/kids/passkey`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KidsPasskeySetReply {
    /// Whether the passkey update succeeded.
    pub ok: bool,
    /// Whether a passkey is now configured.
    pub passkey_configured: bool,
}

/// Response from `POST /api/kids/passkey/verify`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KidsPasskeyVerifyReply {
    /// Whether the request succeeded.
    pub ok: bool,
    /// Whether the supplied passkey matched.
    pub valid: bool,
    /// Optional error message on rejection.
    pub error: Option<String>,
}

/// Request payload for `POST /api/server/keys` with full Lane 1 permission scoping.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateKeyRequest {
    /// Human-readable label for the key.
    pub name: String,
    /// Target profile ID (`None` = active profile).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// Optional client hint (`"app"`, `"web"`, `"desktop"`, `"mobile"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// Optional expiration in days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_days: Option<i64>,
    /// Key role (`admin`, `user`, `kids`, `kiosk`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<AccessRole>,
    /// Whether browser sign-in is allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_web: Option<bool>,
    /// Whether native app sign-in is allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_app: Option<bool>,
    /// Whether streaming is allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_stream: Option<bool>,
    /// Whether downloading is allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_download: Option<bool>,
    /// Whether multiplayer rooms are allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_multiplayer: Option<bool>,
    /// Optional per-system whitelist (`Some(None)` = all systems).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_systems: Option<Option<Vec<String>>>,
    /// Optional kiosk configuration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kiosk: Option<KioskConfig>,
    /// Optional kids configuration.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kids: Option<KidsConfig>,
}

/// Request payload for `PATCH /api/server/keys/{id}` to edit permissions in place.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchKeyRequest {
    /// Optional new display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional new role.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<AccessRole>,
    /// Optional `allow_web` toggle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_web: Option<bool>,
    /// Optional `allow_app` toggle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_app: Option<bool>,
    /// Optional `allow_stream` toggle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_stream: Option<bool>,
    /// Optional `allow_download` toggle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_download: Option<bool>,
    /// Optional `allow_multiplayer` toggle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_multiplayer: Option<bool>,
    /// Optional per-system whitelist update.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_systems: Option<Option<Vec<String>>>,
    /// Optional kiosk config update.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kiosk: Option<KioskConfig>,
    /// Optional kids config update.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kids: Option<KidsConfig>,
    /// Optional new expiry in days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_days: Option<i64>,
}

/// Computes a deterministic salted SHA-256 digest for storing a local Kids Mode passkey in
/// `settings.txt` without storing plaintext.
#[must_use]
pub fn hash_local_passkey(passkey: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"emuforge-kids-passkey-v1:");
    hasher.update(passkey.trim().as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
    }
    hex
}

/// Verifies `candidate` against a stored local passkey hash (constant-time byte comparison).
#[must_use]
pub fn verify_local_passkey(stored_hash: &str, candidate: &str) -> bool {
    let expected = stored_hash.trim();
    if expected.is_empty() {
        return true;
    }
    let got = hash_local_passkey(candidate);
    if got.len() != expected.len() {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in got.bytes().zip(expected.bytes()) {
        diff |= a ^ b;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_shared_key_permissions_contract() {
        let raw = r#"{
            "role": "kiosk",
            "allow_web": false,
            "allow_app": true,
            "allow_stream": true,
            "allow_download": false,
            "allow_multiplayer": false,
            "allowed_systems": ["nes", "snes"],
            "kiosk": {
                "tier": "curated",
                "allowed_games": ["nes:super mario bros", "g-42"],
                "allow_save_states": false,
                "allow_settings": false,
                "auto_launch": false
            },
            "kids": null
        }"#;
        let perms: KeyPermissions = serde_json::from_str(raw).unwrap();
        assert_eq!(perms.role, AccessRole::Kiosk);
        assert!(!perms.allow_web);
        assert!(perms.allow_app);
        assert!(perms.allow_stream);
        assert!(!perms.allow_download);
        assert!(!perms.allow_multiplayer);
        assert!(!perms.allows_settings());
        assert!(!perms.allows_save_states());
        assert!(!perms.allows_save_delete());

        let nes = crate::system("nes").unwrap();
        let md = crate::system("md").unwrap();
        assert!(perms.allows_system(nes));
        assert!(!perms.allows_system(md));
        assert!(perms.allows_kiosk_game(nes, "super mario bros", None, None));
        assert!(perms.allows_kiosk_game(nes, "other game", Some("g-42"), None));
        assert!(!perms.allows_kiosk_game(nes, "metroid", Some("g-99"), None));
    }

    #[test]
    fn kiosk_single_game_tier_restricts_to_first_allowed_entry() {
        let mut perms = KeyPermissions::kiosk_default(KioskTier::SingleGame);
        perms.kiosk.as_mut().unwrap().allowed_games =
            vec!["nes:super mario bros".into(), "nes:metroid".into()];
        let nes = crate::system("nes").unwrap();
        assert!(perms.allows_kiosk_game(nes, "super mario bros", None, None));
        assert!(!perms.allows_kiosk_game(nes, "metroid", None, None));
    }

    #[test]
    fn local_passkey_hashing_and_verification_roundtrip() {
        let h = hash_local_passkey("1234");
        assert_ne!(h, "1234");
        assert!(verify_local_passkey(&h, "1234"));
        assert!(!verify_local_passkey(&h, "4321"));
        assert!(verify_local_passkey("", "anything"));
    }
}
