//! Shared access-control, key permission, and Kids profile schema matching `emuserver`.
//!
//! Used by the native `ServerClient`, `Front`, `Home`, and `Setup` (as well as `emuserver-web` on
//! WebAssembly) so server-enforced roles (`admin`, `user`, `kids`), per-system visibility,
//! streaming/download/co-op flags, and Kids profile capabilities behave consistently across
//! desktop, mobile, and browser clients.

use serde::{Deserialize, Serialize};

use crate::SYSTEMS;
use crate::home::favorite_key;

/// Access role assigned to a server key, profile, or scoped app key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccessRole {
    /// Full administrative access (server key `efr_...` or admin profile/session).
    #[default]
    Admin,
    /// Standard player profile with configurable streaming, download, and system visibility.
    User,
    /// Kid-safe profile scoped strictly to games tagged Kids plus configurable capabilities.
    Kids,
}

impl AccessRole {
    /// All selectable roles in UI cycling order.
    pub const ALL: [Self; 3] = [Self::Admin, Self::User, Self::Kids];

    /// Canonical lowercase wire string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::User => "user",
            Self::Kids => "kids",
        }
    }

    /// Human-readable label for UI badges and selectors.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Admin => crate::i18n::t("common.role_admin"),
            Self::User => crate::i18n::t("common.role_user"),
            Self::Kids => crate::i18n::t("common.role_kids"),
        }
    }

    /// Parses a role name case-insensitively.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "admin" => Some(Self::Admin),
            "user" | "player" => Some(Self::User),
            "kids" | "kid" => Some(Self::Kids),
            _ => None,
        }
    }

    /// Steps to the next role in UI order.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Admin => Self::User,
            Self::User => Self::Kids,
            Self::Kids => Self::Admin,
        }
    }
}

/// Kids profile capability settings attached when `role == AccessRole::Kids`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KidsConfig {
    /// Whether a kids session is permitted to edit the Kids game list.
    pub allow_favorites_edit: bool,
    /// Whether a kids session is permitted to delete saves.
    pub allow_save_delete: bool,
    /// Whether a kids session is permitted to create/load savestates.
    #[serde(default = "default_true")]
    pub allow_save_states: bool,
    /// Whether a kids session is permitted to open Settings.
    pub allow_settings: bool,
}

impl Default for KidsConfig {
    fn default() -> Self {
        Self {
            allow_favorites_edit: false,
            allow_save_delete: false,
            allow_save_states: true,
            allow_settings: false,
        }
    }
}

fn default_true() -> bool {
    true
}

/// Effective permissions for an active session, virtual-user profile, or scoped app key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyPermissions {
    /// Role (`admin`, `user`, `kids`).
    pub role: AccessRole,
    /// Whether this profile/key may create, list, edit, and revoke child app keys for its own profile.
    #[serde(default)]
    pub can_issue_keys: bool,
    /// Whether browser sign-in is permitted.
    #[serde(default = "default_true")]
    pub allow_web: bool,
    /// Whether native app (`Bearer efk_...`) sign-in is permitted.
    #[serde(default = "default_true")]
    pub allow_app: bool,
    /// Whether server-side game streaming is permitted.
    #[serde(default = "default_true")]
    pub allow_stream: bool,
    /// Whether library ROM downloads (`Download to Local Library`) are permitted.
    #[serde(default = "default_true")]
    pub allow_download: bool,
    /// Whether multiplayer rooms and co-op are permitted.
    #[serde(default = "default_true")]
    pub allow_multiplayer: bool,
    /// Whether syncing saves and savestates with the server is permitted (`false` = local device only).
    #[serde(default = "default_true")]
    pub allow_save_sync: bool,
    /// Optional whitelist of canonical `SYSTEMS[i].folder` IDs (`None` = all systems allowed).
    pub allowed_systems: Option<Vec<String>>,
    /// Kids capability settings when `role == AccessRole::Kids`.
    pub kids: Option<KidsConfig>,
}

impl Default for KeyPermissions {
    fn default() -> Self {
        Self {
            role: AccessRole::Admin,
            can_issue_keys: false,
            allow_web: true,
            allow_app: true,
            allow_stream: true,
            allow_download: true,
            allow_multiplayer: true,
            allow_save_sync: true,
            allowed_systems: None,
            kids: None,
        }
    }
}

impl KeyPermissions {
    /// Unrestricted admin permissions.
    #[must_use]
    pub fn unrestricted() -> Self {
        Self { can_issue_keys: true, ..Self::default() }
    }

    /// Standard non-admin user permissions.
    #[must_use]
    pub fn standard_user() -> Self {
        Self { role: AccessRole::User, can_issue_keys: false, ..Self::default() }
    }

    /// Default scoped Kids profile permissions.
    #[must_use]
    pub fn kids_default() -> Self {
        Self {
            role: AccessRole::Kids,
            can_issue_keys: false,
            allow_download: false,
            allow_multiplayer: false,
            kids: Some(KidsConfig::default()),
            ..Self::default()
        }
    }

    /// Strictly intersects a parent policy (such as a profile policy or issuing key) with a child
    /// app key policy so child keys can never escalate above their parent.
    #[must_use]
    pub fn intersect(&self, child: &Self) -> Self {
        let role = match self.role {
            AccessRole::Admin => child.role,
            AccessRole::User => match child.role {
                AccessRole::Admin => AccessRole::User,
                other => other,
            },
            AccessRole::Kids => AccessRole::Kids,
        };
        let allowed_systems = match (&self.allowed_systems, &child.allowed_systems) {
            (None, None) => None,
            (Some(a), None) => Some(a.clone()),
            (None, Some(b)) => Some(b.clone()),
            (Some(a), Some(b)) => Some(
                a.iter().filter(|s| b.iter().any(|o| o.eq_ignore_ascii_case(s))).cloned().collect(),
            ),
        };
        let kids = (role == AccessRole::Kids).then(|| match (&self.kids, &child.kids) {
            (Some(a), Some(b)) => KidsConfig {
                allow_favorites_edit: a.allow_favorites_edit && b.allow_favorites_edit,
                allow_save_delete: a.allow_save_delete && b.allow_save_delete,
                allow_save_states: a.allow_save_states && b.allow_save_states,
                allow_settings: a.allow_settings && b.allow_settings,
            },
            (Some(a), None) => a.clone(),
            (None, Some(b)) => b.clone(),
            (None, None) => KidsConfig::default(),
        });
        Self {
            role,
            can_issue_keys: self.can_issue_keys && child.can_issue_keys,
            allow_web: self.allow_web && child.allow_web,
            allow_app: self.allow_app && child.allow_app,
            allow_stream: self.allow_stream && child.allow_stream,
            allow_download: self.allow_download && child.allow_download,
            allow_multiplayer: self.allow_multiplayer && child.allow_multiplayer,
            allow_save_sync: self.allow_save_sync && child.allow_save_sync,
            allowed_systems,
            kids,
        }
    }

    /// Whether this permission set permits issuing a child app key with `role`.
    #[must_use]
    pub const fn allows_role(&self, role: AccessRole) -> bool {
        match self.role {
            AccessRole::Admin => true,
            AccessRole::User => !matches!(role, AccessRole::Admin),
            AccessRole::Kids => matches!(role, AccessRole::Kids),
        }
    }

    /// Whether this permission set represents a Kids profile/key session.
    #[must_use]
    pub const fn is_kids(&self) -> bool {
        matches!(self.role, AccessRole::Kids)
    }

    /// Whether Settings access is permitted by these permissions.
    #[must_use]
    pub fn allows_settings(&self) -> bool {
        match self.role {
            AccessRole::Kids => self.kids.as_ref().is_some_and(|k| k.allow_settings),
            AccessRole::Admin | AccessRole::User => true,
        }
    }

    /// Whether savestate actions are permitted by these permissions.
    #[must_use]
    pub fn allows_save_states(&self) -> bool {
        match self.role {
            AccessRole::Kids => self.kids.as_ref().is_none_or(|k| k.allow_save_states),
            AccessRole::Admin | AccessRole::User => true,
        }
    }

    /// Whether save deletion is permitted by these permissions.
    #[must_use]
    pub fn allows_save_delete(&self) -> bool {
        match self.role {
            AccessRole::Kids => self.kids.as_ref().is_some_and(|k| k.allow_save_delete),
            AccessRole::Admin | AccessRole::User => true,
        }
    }

    /// Whether editing favorites / Kids list is permitted by these permissions.
    #[must_use]
    pub fn allows_favorites_edit(&self) -> bool {
        match self.role {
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

    /// Short human-readable summary of non-default restrictions for key rows and badges.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut parts = vec![self.role.label().to_owned()];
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
        if !self.allow_save_sync {
            parts.push("local saves".into());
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
    /// Whether the active key/session is a Kids profile.
    pub kids_mode_enforced: bool,
    /// Whether the active key/session can add/remove Kids games.
    pub can_manage: bool,
    /// Canonical game keys in the Kids catalog.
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

/// Request payload for `POST /api/server/keys` with scoped Level 2 App Key permissions.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateKeyRequest {
    /// Human-readable label for the app key.
    pub name: String,
    /// Target profile ID (`None` = currently signed-in profile).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    /// Optional client hint (`"app"`, `"web"`, `"desktop"`, `"mobile"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// Optional expiration in days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_days: Option<i64>,
    /// Key role (`admin`, `user`, `kids`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<AccessRole>,
    /// Whether the created key may issue/revoke child keys for its own profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_issue_keys: Option<bool>,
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
    /// Whether server save/savestate syncing is allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_save_sync: Option<bool>,
    /// Optional per-system whitelist (`Some(None)` = all systems).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_systems: Option<Option<Vec<String>>>,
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
    /// Optional `can_issue_keys` toggle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_issue_keys: Option<bool>,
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
    /// Optional `allow_save_sync` toggle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_save_sync: Option<bool>,
    /// Optional per-system whitelist update.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_systems: Option<Option<Vec<String>>>,
    /// Optional kids config update.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kids: Option<KidsConfig>,
    /// Optional new expiry in days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_days: Option<i64>,
}

/// Request payload for `POST /api/server/profiles` (admin only).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateProfileRequest {
    /// Virtual user display name.
    pub name: String,
    /// Baseline access role (`admin`, `user`, `kids`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<AccessRole>,
    /// Whether this virtual user has admin privileges.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_admin: Option<bool>,
    /// Whether keys signed in as this profile can issue/revoke their own child app keys.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_issue_keys: Option<bool>,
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
    /// Whether multiplayer / co-op sessions are allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_multiplayer: Option<bool>,
    /// Whether server save/savestate syncing is allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_save_sync: Option<bool>,
    /// Optional per-system whitelist (`Some(None)` = all systems).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_systems: Option<Option<Vec<String>>>,
    /// Optional kids capability settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kids: Option<KidsConfig>,
}

/// Request payload for `PATCH /api/server/profiles/{id}` policy updates (admin only).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateProfileRequest {
    /// Optional new display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional new baseline role.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<AccessRole>,
    /// Optional admin flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_admin: Option<bool>,
    /// Optional `can_issue_keys` flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_issue_keys: Option<bool>,
    /// Optional `allow_web` flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_web: Option<bool>,
    /// Optional `allow_app` flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_app: Option<bool>,
    /// Optional `allow_stream` flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_stream: Option<bool>,
    /// Optional `allow_download` flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_download: Option<bool>,
    /// Optional `allow_multiplayer` flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_multiplayer: Option<bool>,
    /// Optional `allow_save_sync` flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_save_sync: Option<bool>,
    /// Optional per-system whitelist (`Some(None)` = all systems).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_systems: Option<Option<Vec<String>>>,
    /// Optional kids capability settings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kids: Option<KidsConfig>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deserializes_shared_key_permissions_contract() {
        let raw = r#"{
            "role": "kids",
            "can_issue_keys": false,
            "allow_web": false,
            "allow_app": true,
            "allow_stream": true,
            "allow_download": false,
            "allow_multiplayer": true,
            "allowed_systems": ["nes", "snes"],
            "kids": {
                "allow_favorites_edit": false,
                "allow_save_delete": false,
                "allow_save_states": true,
                "allow_settings": false
            }
        }"#;
        let perms: KeyPermissions = serde_json::from_str(raw).unwrap();
        assert_eq!(perms.role, AccessRole::Kids);
        assert!(!perms.allow_web);
        assert!(perms.allow_app);
        assert!(perms.allow_stream);
        assert!(!perms.allow_download);
        assert!(perms.allow_multiplayer);
        assert!(perms.allow_save_sync, "allow_save_sync defaults to true when omitted");
        assert!(!perms.allows_settings());
        assert!(perms.allows_save_states());
        assert!(!perms.allows_save_delete());

        let nes = crate::system("nes").unwrap();
        let md = crate::system("md").unwrap();
        assert!(perms.allows_system(nes));
        assert!(!perms.allows_system(md));
        assert!(matches_game_key("nes:super mario bros", nes, "super mario bros", None, None));
        assert!(matches_game_key("g-42", nes, "other game", Some("g-42"), None));
        assert!(!matches_game_key("g-99", nes, "metroid", Some("g-42"), None));
    }

    #[test]
    fn policy_intersection_caps_role_capabilities_and_kids_flags() {
        let parent = KeyPermissions {
            role: AccessRole::Kids,
            can_issue_keys: false,
            allow_web: true,
            allow_app: true,
            allow_stream: true,
            allow_download: false,
            allow_multiplayer: true,
            allow_save_sync: false,
            allowed_systems: Some(vec!["nes".into(), "snes".into()]),
            kids: Some(KidsConfig {
                allow_favorites_edit: false,
                allow_save_delete: false,
                allow_save_states: true,
                allow_settings: false,
            }),
        };
        let escalated_child = KeyPermissions {
            role: AccessRole::Admin,
            can_issue_keys: true,
            allow_web: true,
            allow_app: true,
            allow_stream: true,
            allow_download: true,
            allow_multiplayer: true,
            allow_save_sync: true,
            allowed_systems: Some(vec!["snes".into(), "md".into()]),
            kids: Some(KidsConfig {
                allow_favorites_edit: true,
                allow_save_delete: true,
                allow_save_states: false,
                allow_settings: true,
            }),
        };
        let eff = parent.intersect(&escalated_child);
        assert_eq!(eff.role, AccessRole::Kids);
        assert!(!eff.can_issue_keys);
        assert!(!eff.allow_download);
        assert!(eff.allow_multiplayer);
        assert!(!eff.allow_save_sync, "child key must not re-enable save sync");
        assert!(eff.summary().contains("local saves"));
        assert_eq!(eff.allowed_systems.as_deref(), Some(&["snes".to_owned()][..]));
        assert!(!eff.allows_save_states());
        assert!(!eff.allows_save_delete());
        assert!(!eff.allows_settings());
        assert!(!eff.allows_favorites_edit());
    }
}
