//! A server's sign-in settings and logins, as `GET /api/server/signin` gives them to an admin, and as
//! the settings screen shows them, in the app and in the browser.

use serde::Deserialize;

use crate::setup::{
    ServerProfileSummary, ServerSignInInfo, ServerSignInLogin, ServerSignInSetting,
};

const ORDER: &[&str] = &[
    "oidc_issuer",
    "oidc_client_id",
    "oidc_client_secret",
    "oidc_scopes",
    "oidc_label",
    "username_claim",
    "groups_claim",
    "admin_group",
    "create_users",
    "hold_new_users",
    "sign_in_hours",
    "auto_sign_in",
    "proxy_auth_user_header",
    "proxy_auth_groups_header",
    "proxy_auth_logout_url",
];

/// What a setting is called on the page.
pub fn label(key: &str) -> &'static str {
    use crate::i18n::t;
    match key {
        "oidc_issuer" => t("signin.oidc_issuer"),
        "oidc_client_id" => t("signin.oidc_client_id"),
        "oidc_client_secret" => t("signin.oidc_client_secret"),
        "oidc_scopes" => t("signin.oidc_scopes"),
        "oidc_label" => t("signin.oidc_label"),
        "username_claim" => t("signin.username_claim"),
        "groups_claim" => t("signin.groups_claim"),
        "admin_group" => t("signin.admin_group"),
        "create_users" => t("signin.create_users"),
        "hold_new_users" => t("signin.hold_new_users"),
        "new_user_policy" => t("signin.new_user_policy"),
        "sign_in_hours" => t("signin.sign_in_hours"),
        "auto_sign_in" => t("signin.auto_sign_in"),
        "proxy_auth_user_header" => t("signin.proxy_user_header"),
        "proxy_auth_groups_header" => t("signin.proxy_groups_header"),
        "proxy_auth_logout_url" => t("signin.proxy_logout_url"),
        _ => t("signin.setting"),
    }
}

/// One setting entry from `GET /api/server/signin`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SignInSetting {
    /// Effective value (boolean only for secrets).
    #[serde(default)]
    pub value: serde_json::Value,
    /// Value from environment (boolean only for secrets).
    #[serde(default)]
    pub environment: serde_json::Value,
    /// `"page"` or `"environment"`.
    #[serde(default)]
    pub from: String,
    /// Whether this setting can be written via `PUT /api/server/signin`.
    #[serde(default)]
    pub writable: bool,
    /// Whether this setting is a write-only secret.
    #[serde(default)]
    pub secret: bool,
    /// Environment variable name (`EMUSERVER_...`).
    #[serde(default)]
    pub variable: String,
}

/// One provider/proxy login entry from `GET /api/server/signin`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SignInLogin {
    /// Profile identifier.
    #[serde(default)]
    pub profile_id: String,
    /// Login name from the provider or proxy.
    #[serde(default)]
    pub login: String,
    /// `"oidc"`, `"proxy"`, or `""`.
    #[serde(default)]
    pub via: String,
    /// Whether an OIDC subject is bound.
    #[serde(default)]
    pub bound: bool,
    /// Provider groups from the last sign-in.
    #[serde(default)]
    pub groups: Vec<String>,
    /// Whether the provider granted admin at the last sign-in.
    #[serde(default)]
    pub provider_admin: bool,
    /// Whether waiting for admin approval.
    #[serde(default)]
    pub held: bool,
    /// Whether disabled by an admin.
    #[serde(default)]
    pub disabled: bool,
    /// Creation timestamp (Unix seconds).
    #[serde(default)]
    pub created_at: i64,
    /// Last sign-in timestamp (Unix seconds).
    #[serde(default)]
    pub last_sign_in: Option<i64>,
    /// Sign-in expiry timestamp (Unix seconds).
    #[serde(default)]
    pub sign_in_until: Option<i64>,
}

/// Arrival diagnostics from `GET /api/server/signin`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SignInArrival {
    /// Peer socket IP as seen by the listener.
    #[serde(default)]
    pub peer: Option<String>,
    /// Whether the peer is in `EMUSERVER_TRUSTED_PROXIES`.
    #[serde(default)]
    pub trusted: bool,
    /// Resolved client IP.
    #[serde(default)]
    pub client: Option<String>,
    /// Whether the request arrived over HTTPS.
    #[serde(default)]
    pub https: bool,
    /// Request URL derived from host/proto/prefix.
    #[serde(default)]
    pub request_url: String,
    /// Effective public URL.
    #[serde(default)]
    pub public_url: String,
    /// Whether `EMUSERVER_PUBLIC_URL` is explicitly set.
    #[serde(default)]
    pub public_url_set: bool,
}

/// Last proxy header check outcome.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SignInProxyResult {
    /// `"guarded"`, `"open"`, or `"unreachable"`.
    #[serde(default)]
    pub state: String,
    /// Human-readable explanation.
    #[serde(default)]
    pub detail: String,
    /// Timestamp (Unix seconds).
    #[serde(default)]
    pub at: i64,
}

/// Proxy auth check state from `GET /api/server/signin`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SignInProxy {
    /// Whether a proxy user header is configured.
    #[serde(default)]
    pub enabled: bool,
    /// Normalized `EMUSERVER_TRUSTED_PROXIES`.
    #[serde(default)]
    pub trusted_proxies: String,
    /// Whether `EMUSERVER_PROXY_AUTH_UNCHECKED` is enabled.
    #[serde(default)]
    pub unchecked: bool,
    /// Latest probe result, if any.
    #[serde(default)]
    pub result: Option<SignInProxyResult>,
    /// Headers that arrived forged from a browser.
    #[serde(default)]
    pub forged_from_browser: Vec<String>,
}

/// Callback and check URLs from `GET /api/server/signin`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SignInUrls {
    /// OIDC redirect URI to register with the provider.
    #[serde(default)]
    pub oidc_redirect: String,
    /// Proxy check URL.
    #[serde(default)]
    pub proxy_check: String,
}

/// Full response of `GET /api/server/signin` and `PUT /api/server/signin`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SignInView {
    /// Settings map keyed by setting name.
    #[serde(default)]
    pub settings: std::collections::BTreeMap<String, SignInSetting>,
    /// Configured logins.
    #[serde(default)]
    pub logins: Vec<SignInLogin>,
    /// Whether server key sign-in is enabled.
    #[serde(default, alias = "server_key_sign_in")]
    pub root_sign_in: bool,
    /// Whether an admin group is configured.
    #[serde(default)]
    pub admins_from_provider: bool,
    /// Normalized trusted proxy list.
    #[serde(default)]
    pub trusted_proxies: String,
    /// Arrival diagnostics for this request.
    #[serde(default)]
    pub arrival: SignInArrival,
    /// Proxy auth self-check state.
    #[serde(default)]
    pub proxy: SignInProxy,
    /// Provider callback and check URLs.
    #[serde(default)]
    pub urls: SignInUrls,
}

/// Short human-readable summary of a baseline new-user policy shown on the Sign-in card.
#[must_use]
pub fn policy_summary(policy: &crate::access::KeyPermissions) -> String {
    let mut parts = vec![policy.role.label().to_owned()];
    if let Some(sys) = &policy.allowed_systems {
        if sys.is_empty() {
            parts.push("no systems".into());
        } else if sys.len() <= 3 {
            parts.push(sys.join(", "));
        } else {
            parts.push(format!("{} systems", sys.len()));
        }
    } else {
        parts.push("all systems".into());
    }
    if policy.can_issue_keys {
        parts.push("own keys".into());
    }
    if !policy.allow_stream {
        parts.push("no stream".into());
    }
    if !policy.allow_download {
        parts.push("no download".into());
    }
    if !policy.allow_multiplayer {
        parts.push("no co-op".into());
    }
    if !policy.allow_save_sync {
        parts.push("local saves".into());
    }
    parts.join(" · ")
}

impl SignInView {
    /// The view as the settings screen shows it.
    pub fn shown(self, profiles: &[ServerProfileSummary]) -> ServerSignInInfo {
        let mut settings = Vec::new();
        for &key in ORDER {
            let Some(entry) = self.settings.get(key) else { continue };
            let is_bool = entry.value.is_boolean() && !entry.secret;
            let bool_val = entry.value.as_bool().unwrap_or(false);
            let value = if entry.secret {
                if entry.value.as_bool() == Some(true) { "set".into() } else { "not set".into() }
            } else if is_bool {
                if bool_val { "on".into() } else { "off".into() }
            } else if let Some(s) = entry.value.as_str() {
                s.to_owned()
            } else if entry.value.is_null() {
                String::new()
            } else {
                entry.value.to_string()
            };
            settings.push(ServerSignInSetting {
                key: key.to_owned(),
                label: label(key).to_owned(),
                value,
                is_bool,
                bool_val,
                from: entry.from.clone(),
                writable: entry.writable,
                secret: entry.secret,
            });
        }
        let (new_user_policy, new_user_policy_from) =
            if let Some(entry) = self.settings.get("new_user_policy") {
                let mut parsed =
                    serde_json::from_value::<crate::access::KeyPermissions>(entry.value.clone())
                        .unwrap_or_else(|_| crate::access::KeyPermissions::standard_user());
                if parsed.role == crate::access::AccessRole::Admin {
                    parsed.role = crate::access::AccessRole::User;
                }
                (parsed, entry.from.clone())
            } else {
                (crate::access::KeyPermissions::standard_user(), "environment".into())
            };
        let logins = self
            .logins
            .into_iter()
            .map(|l| {
                let prof = profiles.iter().find(|p| p.id == l.profile_id);
                let is_admin = prof.is_some_and(|p| p.is_admin);
                let role = if is_admin || l.provider_admin {
                    crate::access::AccessRole::Admin
                } else {
                    prof.map_or(crate::access::AccessRole::User, |p| p.role)
                };
                ServerSignInLogin {
                    profile_id: l.profile_id,
                    login: l.login,
                    via: l.via,
                    bound: l.bound,
                    held: l.held,
                    disabled: l.disabled,
                    provider_admin: l.provider_admin,
                    is_admin,
                    role,
                }
            })
            .collect();
        let (proxy_state, proxy_detail) = if !self.proxy.enabled {
            ("off".into(), String::new())
        } else if let Some(res) = self.proxy.result {
            (res.state, res.detail)
        } else {
            ("unchecked".into(), String::new())
        };
        ServerSignInInfo {
            root_sign_in: self.root_sign_in,
            admins_from_provider: self.admins_from_provider,
            trusted_proxies: self.trusted_proxies,
            peer: self.arrival.peer.unwrap_or_default(),
            trusted: self.arrival.trusted,
            client: self.arrival.client.unwrap_or_default(),
            https: self.arrival.https,
            public_url: self.arrival.public_url,
            oidc_redirect: self.urls.oidc_redirect,
            proxy_check_url: self.urls.proxy_check,
            proxy_state,
            proxy_detail,
            proxy_unchecked: self.proxy.unchecked,
            status: None,
            new_user_policy,
            new_user_policy_from,
            settings,
            logins,
        }
    }
}
