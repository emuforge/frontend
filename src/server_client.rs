//! Native HTTP client for connecting the desktop/mobile `emuforge` frontend to one or more
//! `emuserver` instances with `efk_<id>_<secret>` pairing keys.
//!
//! Covers auth verification, server overview, profiles, QR key creation/revocation, library &
//! artwork sync, settings/hotkeys sync, immutable versioned saves, play history, and HTTP byte
//! `Range` reads (`206 Partial Content`) ready for disc streaming.
#![allow(missing_docs)]

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::access::{
    AccessRole, CreateKeyRequest, CreateProfileRequest, KeyPermissions, KidsConfigReply,
    KidsGamesReply, KidsMutateReply, KidsPasskeySetReply, KidsPasskeyVerifyReply, PatchKeyRequest,
    UpdateProfileRequest,
};
use crate::remote::{RemoteGame, Save, SavedGame};
use crate::setup::{ServerInfo, ServerKeyInfo, ServerProfileSummary};
use crate::signin::SignInView;

/// Result of `GET /api/me`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct MeReply {
    pub authenticated: bool,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub is_admin: bool,
    #[serde(default)]
    pub role: Option<AccessRole>,
    #[serde(default)]
    pub can_issue_keys: bool,
    #[serde(default)]
    pub permissions: Option<KeyPermissions>,
    #[serde(default)]
    pub key_id: Option<String>,
    #[serde(default)]
    pub key_name: Option<String>,
    #[serde(default)]
    pub shut_out: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

impl MeReply {
    /// Resolves the effective access role, preserving backwards compatibility with older servers.
    #[must_use]
    pub fn effective_role(&self) -> AccessRole {
        self.role
            .or_else(|| self.permissions.as_ref().map(|p| p.role))
            .unwrap_or(if self.is_admin { AccessRole::Admin } else { AccessRole::User })
    }

    /// Resolves the effective permission block, defaulting safely on older servers.
    #[must_use]
    pub fn effective_permissions(&self) -> KeyPermissions {
        if let Some(perms) = &self.permissions {
            perms.clone()
        } else if self.is_admin {
            KeyPermissions::unrestricted()
        } else {
            KeyPermissions::standard_user()
        }
    }
}

/// One remote `.wasm` core entry from `GET /api/cores`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RemoteCore {
    pub id: String,
    /// What it is, for its address: another one has another version.
    pub version: String,
    /// Its size, as it runs.
    pub size: u64,
}

/// A file of a game on a server, from `GET /api/games/{id}/files`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RemoteFile {
    /// Its name beside the game.
    pub name: String,
    /// Its size, in bytes.
    pub size: u64,
}

/// A save that this device brings to a server.
#[derive(Clone, Copy, Debug)]
pub struct NewSave<'a> {
    /// `battery`, `memcard`, `files` or `state`.
    pub kind: &'a str,
    /// Which memory card, from 1.
    pub slot: usize,
    pub note: &'a str,
    /// This device's name.
    pub device: &'a str,
    pub core: &'a str,
    pub build: &'a str,
    /// The time of play that it is from: what comes again from one is one save.
    pub session: &'a str,
    /// When it was written, in seconds since 1970.
    pub at: i64,
    /// Whether it is in use from now on.
    pub use_it: bool,
    /// The save that it is written over, by its number: the last one in a savestate's slot.
    pub replaces: Option<i64>,
}

/// One profile row from `GET /api/server/profiles`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RemoteProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub is_admin: bool,
    #[serde(default)]
    pub role: Option<AccessRole>,
    #[serde(default)]
    pub can_issue_keys: bool,
    #[serde(default)]
    pub permissions: Option<KeyPermissions>,
    #[serde(default)]
    pub key_count: usize,
}

#[derive(Deserialize)]
struct ApiKeyRow {
    id: String,
    name: String,
    prefix: String,
    #[serde(default)]
    profile: String,
    #[serde(default)]
    client: String,
    created_at: i64,
    #[serde(default)]
    last_used: Option<i64>,
    #[serde(default)]
    expires_at: Option<i64>,
    #[serde(default)]
    state: String,
    #[serde(default)]
    role: Option<AccessRole>,
    #[serde(default)]
    can_issue_keys: bool,
    #[serde(default)]
    permissions: Option<KeyPermissions>,
}

#[derive(Deserialize)]
struct ApiServerInfo {
    #[serde(default)]
    version: String,
    #[serde(default)]
    public_url: String,
    #[serde(default)]
    current_profile: String,
    #[serde(default)]
    current_profile_name: String,
    #[serde(default)]
    is_admin: bool,
    #[serde(default)]
    role: Option<AccessRole>,
    #[serde(default)]
    can_issue_keys: bool,
    #[serde(default)]
    permissions: Option<KeyPermissions>,
    #[serde(default)]
    kids_passkey_configured: bool,
    #[serde(default)]
    kids_games: Vec<String>,
    #[serde(default)]
    games: usize,
    #[serde(default)]
    cores: usize,
    #[serde(default)]
    folders: Vec<String>,
    #[serde(default)]
    profiles: Vec<RemoteProfile>,
    #[serde(default)]
    keys: Vec<ApiKeyRow>,
    #[serde(default)]
    has_igdb: bool,
    #[serde(default)]
    has_sgdb: bool,
}

/// Response from `POST /api/server/keys`.
#[derive(Clone, Debug, Deserialize)]
pub struct CreatedKey {
    pub key: String,
    pub pairing_string: String,
    pub browser_url: String,
    pub public_url: String,
    #[serde(default)]
    pub info: Option<CreatedKeyMeta>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CreatedKeyMeta {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub profile: String,
}

/// The largest save that is taken, in bytes.
const MOST_SAVED: u64 = 64 << 20;

/// Authenticated REST client targeting a single `emuserver` origin.
#[derive(Clone, Debug)]
pub struct ServerClient {
    base_url: String,
    bearer: String,
    /// The certificate that the player accepted for it, if any.
    accepted: Option<String>,
    agent: ureq::Agent,
    unknown: crate::server_tls::Unknown,
}

impl ServerClient {
    /// Creates a client from a server base URL and key (`efk_...`, `efk_...@host`, or `efr_...`).
    pub fn new(base_url: &str, key: &str) -> Self {
        // What the player accepted is after the address.
        let (url, accepted) = crate::server_tls::split(base_url.trim());
        let clean_url = url.trim_end_matches('/').to_owned();
        let clean_key = key.trim().split('@').next().unwrap_or(key).trim().to_owned();
        let config = ureq::Agent::config_builder()
            .user_agent(format!("emuforge-frontend/{}", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(60)))
            .build();
        let (agent, unknown) =
            crate::server_tls::agent(config.clone(), accepted).unwrap_or_else(|e| {
                log::error!(target: "server", "{e}");
                (config.into(), Default::default())
            });
        let accepted = accepted.map(str::to_owned);
        Self { base_url: clean_url, bearer: clean_key, accepted, agent, unknown }
    }

    /// The certificate that the server showed and that nobody vouches for: the player is asked.
    pub fn unknown_certificate(&self) -> Option<String> {
        self.unknown.lock().ok()?.clone()
    }

    /// Creates a client directly from any supported QR pairing string.
    pub fn from_pairing(raw: &str) -> Result<(Self, crate::qr::PairingSpec), String> {
        let spec = crate::qr::parse_pairing(raw)?;
        let client = Self::new(&spec.url, &spec.key);
        Ok((client, spec))
    }

    /// Normalized base URL.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url)
    }

    /// Starts a game on the server in a room that this device hosts: `{"room": id, "stream": ...}`.
    ///
    /// # Errors
    /// The server refused, or could not start it.
    pub fn open_room(
        &self,
        game_id: &str,
        listed: bool,
        stream_settings: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        let body = serde_json::json!({
            "game_id": game_id,
            "listed": listed,
            "stream_settings": stream_settings,
        });
        self.post_json("/api/rooms", &body)
    }
}

impl ServerClient {
    /// Whether the server streams games, and the emulators that it streams.
    ///
    /// # Errors
    /// The server did not say.
    pub fn stream_capabilities(&self) -> Result<(bool, Vec<String>), String> {
        let caps: serde_json::Value = self.get_json("/api/streams/capabilities")?;
        let cores = caps["native_cores"].as_array().into_iter().flatten();
        let cores = cores.filter_map(serde_json::Value::as_str).map(str::to_owned).collect();
        Ok((caps["streaming_available"].as_bool().unwrap_or(false), cores))
    }

    /// The state of a room's game as it is now, for its host.
    ///
    /// # Errors
    /// The server could not save it.
    pub fn room_state(&self, room: &str) -> Result<Vec<u8>, String> {
        let path = format!("/api/rooms/{room}/state");
        let mut resp = (self.agent.get(&self.url(&path)))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| format!("GET {path}: {e}"))?;
        if resp.status().as_u16() >= 400 {
            return Err(format!("the server did not save it (HTTP {})", resp.status().as_u16()));
        }
        resp.body_mut().with_config().limit(1 << 30).read_to_vec().map_err(|e| e.to_string())
    }

    /// A room's game goes on from a state, for its host.
    ///
    /// # Errors
    /// The server could not load it.
    pub fn load_room_state(&self, room: &str, state: &[u8]) -> Result<(), String> {
        let path = format!("/api/rooms/{room}/state");
        let resp = (self.agent.put(&self.url(&path)))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/octet-stream")
            .send(state)
            .map_err(|e| format!("PUT {path}: {e}"))?;
        if resp.status().as_u16() >= 400 {
            return Err(format!("the server did not load it (HTTP {})", resp.status().as_u16()));
        }
        Ok(())
    }

    /// The certificate that the player accepted for the server, if any.
    pub fn accepted(&self) -> Option<&str> {
        self.accepted.as_deref()
    }

    /// Whether this device has a key of the server. A guest who comes by a link has none.
    pub fn has_key(&self) -> bool {
        !self.bearer.is_empty()
    }

    /// Fetches a markdown documentation file served and cached by `emuserver` via
    /// `GET /api/docs/{repo}/{path}` (with optional `?refresh=1` to bypass server cache).
    ///
    /// Returns `(markdown, cache_header)` where `cache_header` is the lowercase `X-Docs-Cache`
    /// header (`"hit"`, `"miss"`, `"stale"`, or `""`).
    ///
    /// # Errors
    /// Returns a human-readable error if the path is invalid, the server is unreachable,
    /// returns a non-200 status, or sends invalid UTF-8.
    pub fn get_doc(
        &self,
        repo: &str,
        rel_path: &str,
        refresh: bool,
    ) -> Result<(String, String), String> {
        if repo.is_empty()
            || !repo.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("Invalid documentation repository".to_owned());
        }
        let clean = crate::docs_viewer::sanitize_doc_path(rel_path)
            .ok_or_else(|| "Invalid documentation path".to_owned())?;
        let qs = if refresh { "?refresh=1" } else { "" };
        let path = format!("/api/docs/{repo}/{clean}{qs}");
        let mut resp = self
            .agent
            .get(&self.url(&path))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| format!("Could not reach emuserver ({e})"))?;
        let status = resp.status().as_u16();
        let cache_header = resp
            .headers()
            .get("x-docs-cache")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(1 << 20)
            .read_to_vec()
            .map_err(|e| format!("Failed reading document from server: {e}"))?;
        if status == 404 {
            return Err("Document not found on server (HTTP 404)".to_owned());
        }
        if status != 200 {
            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes)
                && let Some(err) = val.get("error").and_then(serde_json::Value::as_str)
                && !err.trim().is_empty()
            {
                return Err(format!("{err} (HTTP {status})"));
            }
            return Err(format!("Server returned HTTP {status}"));
        }
        let text = String::from_utf8(bytes)
            .map_err(|_| "Document from server was not valid UTF-8 text".to_owned())?;
        Ok((text, cache_header))
    }

    /// The `Authorization` header that the server knows this device by.
    pub fn auth_header(&self) -> String {
        format!("Bearer {}", self.bearer)
    }

    fn get_json<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<T, String> {
        let mut resp = self
            .agent
            .get(&self.url(path))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| format!("GET {path}: {e}"))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("GET {path} returned HTTP {status}"));
        }
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("read {path}: {e}"))?;
        serde_json::from_slice::<T>(&bytes).map_err(|e| format!("decode {path}: {e}"))
    }

    fn post_json<B: Serialize, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, String> {
        let payload = serde_json::to_vec(body).map_err(|e| format!("encode {path}: {e}"))?;
        let mut resp = self
            .agent
            .post(&self.url(path))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/json")
            .send(payload.as_slice())
            .map_err(|e| format!("POST {path}: {e}"))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("POST {path} returned HTTP {status}"));
        }
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("read {path}: {e}"))?;
        serde_json::from_slice::<T>(&bytes).map_err(|e| format!("decode {path}: {e}"))
    }

    fn put_json<B: Serialize, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, String> {
        let payload = serde_json::to_vec(body).map_err(|e| format!("encode {path}: {e}"))?;
        let mut resp = self
            .agent
            .put(&self.url(path))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/json")
            .send(payload.as_slice())
            .map_err(|e| format!("PUT {path}: {e}"))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("PUT {path} returned HTTP {status}"));
        }
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("read {path}: {e}"))?;
        serde_json::from_slice::<T>(&bytes).map_err(|e| format!("decode {path}: {e}"))
    }

    fn patch_json<B: Serialize, T: for<'de> Deserialize<'de>>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, String> {
        let payload = serde_json::to_vec(body).map_err(|e| format!("encode {path}: {e}"))?;
        let mut resp = self
            .agent
            .patch(&self.url(path))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/json")
            .send(payload.as_slice())
            .map_err(|e| format!("PATCH {path}: {e}"))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("PATCH {path} returned HTTP {status}"));
        }
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("read {path}: {e}"))?;
        serde_json::from_slice::<T>(&bytes).map_err(|e| format!("decode {path}: {e}"))
    }

    fn put_text_kv(&self, path: &str, text: &str) -> Result<(), String> {
        #[derive(Serialize)]
        struct Body<'a> {
            text: &'a str,
        }
        let payload =
            serde_json::to_vec(&Body { text }).map_err(|e| format!("encode {path}: {e}"))?;
        let resp = self
            .agent
            .put(&self.url(path))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/json")
            .send(payload.as_slice())
            .map_err(|e| format!("PUT {path}: {e}"))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("PUT {path} returned HTTP {status}"));
        }
        Ok(())
    }

    fn get_text_kv(&self, path: &str) -> Result<String, String> {
        #[derive(Deserialize)]
        struct Body {
            #[serde(default)]
            text: String,
        }
        Ok(self.get_json::<Body>(path)?.text)
    }

    /// What happens on the server, as it does: server-sent events, until the connection ends.
    pub fn events(&self) -> Result<impl std::io::BufRead + use<>, String> {
        let answer = self
            .agent
            .get(&self.url("/api/events"))
            .header("Authorization", &self.auth_header())
            .config()
            .timeout_global(None)
            .build()
            .call()
            .map_err(|e| format!("events: {e}"))?;
        match answer.status().as_u16() {
            200 => Ok(std::io::BufReader::new(answer.into_body().into_reader())),
            status => Err(format!("events: HTTP {status}")),
        }
    }

    /// Asks the server's metadata worker. It answers with events.
    pub fn ask(&self, client: &str, asks: &[crate::meta::link::Ask]) -> Result<(), String> {
        let body = serde_json::to_vec(asks).map_err(|e| e.to_string())?;
        let answer = self
            .agent
            .post(&self.url(&format!("/api/meta/ask?client={client}")))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/json")
            .send(body.as_slice())
            .map_err(|e| e.to_string())?;
        match answer.status().as_u16() {
            200..300 => Ok(()),
            status => Err(format!("HTTP {status}")),
        }
    }

    /// Takes a folder of games from the server's list (admin only). No file is touched.
    pub fn remove_folder(&self, path: &str) -> Result<(), String> {
        let answer = self
            .agent
            .delete(&self.url("/api/server/folders"))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/json")
            .force_send_body()
            .send(serde_json::json!({ "path": path }).to_string())
            .map_err(|e| e.to_string())?;
        match answer.status().as_u16() {
            200..300 => Ok(()),
            status => Err(format!("HTTP {status}")),
        }
    }

    /// Verifies authentication and returns active profile & role.
    pub fn me(&self) -> Result<MeReply, String> {
        self.get_json("/api/me")
    }

    /// Fetches live server overview converted straight into [`ServerInfo`] for Settings -> Server.
    pub fn server_info(&self) -> Result<ServerInfo, String> {
        let raw: ApiServerInfo = self.get_json("/api/server/info")?;
        let mut permissions = raw.permissions.unwrap_or_else(|| {
            if raw.is_admin {
                KeyPermissions::unrestricted()
            } else {
                KeyPermissions::standard_user()
            }
        });
        let can_issue_keys = raw.can_issue_keys || permissions.can_issue_keys || raw.is_admin;
        permissions.can_issue_keys = can_issue_keys;
        let role = raw.role.unwrap_or(permissions.role);
        Ok(ServerInfo {
            version: raw.version,
            public_url: raw.public_url,
            current_profile: raw.current_profile,
            current_profile_name: raw.current_profile_name,
            is_admin: raw.is_admin,
            games: raw.games,
            cores: raw.cores,
            folders: raw.folders,
            profiles: raw
                .profiles
                .into_iter()
                .map(|p| {
                    let mut p_perms = p.permissions.unwrap_or_else(|| {
                        if p.is_admin {
                            KeyPermissions::unrestricted()
                        } else {
                            KeyPermissions {
                                role: p.role.unwrap_or(AccessRole::User),
                                can_issue_keys: p.can_issue_keys,
                                ..KeyPermissions::standard_user()
                            }
                        }
                    });
                    let p_can_issue = p.can_issue_keys || p_perms.can_issue_keys || p.is_admin;
                    p_perms.can_issue_keys = p_can_issue;
                    let p_role = p.role.unwrap_or(p_perms.role);
                    ServerProfileSummary {
                        id: p.id,
                        name: p.name,
                        is_admin: p.is_admin,
                        role: p_role,
                        can_issue_keys: p_can_issue,
                        permissions: p_perms,
                        key_count: p.key_count,
                    }
                })
                .collect(),
            keys: raw
                .keys
                .into_iter()
                .map(|k| {
                    let mut k_perms = k.permissions.unwrap_or_else(|| KeyPermissions {
                        role: k.role.unwrap_or(AccessRole::User),
                        can_issue_keys: k.can_issue_keys,
                        ..KeyPermissions::standard_user()
                    });
                    let k_can_issue = k.can_issue_keys || k_perms.can_issue_keys;
                    k_perms.can_issue_keys = k_can_issue;
                    let k_role = k.role.unwrap_or(k_perms.role);
                    ServerKeyInfo {
                        id: k.id,
                        name: k.name,
                        prefix: k.prefix,
                        profile: k.profile,
                        client: k.client,
                        created_at: k.created_at,
                        last_used: k.last_used,
                        expires_at: k.expires_at,
                        state: if k.state.is_empty() { "active".into() } else { k.state },
                        role: k_role,
                        can_issue_keys: k_can_issue,
                        permissions: k_perms,
                    }
                })
                .collect(),
            last_created_key: None,
            last_created_qr: None,
            last_created_browser_url: None,
            last_created_key_name: None,
            last_created_key_profile: None,
            scrape_status: None,
            has_igdb: raw.has_igdb,
            has_sgdb: raw.has_sgdb,
            cache_entries: 0,
            cache_bytes: 0,
            cache_cores_bytes: 0,
            cache_roms_bytes: 0,
            cache_art_bytes: 0,
            signin: None,
            role,
            can_issue_keys,
            permissions,
            kids_passkey_configured: raw.kids_passkey_configured,
            kids_games: raw.kids_games,
        })
    }

    /// Lists all games indexed on the server.
    pub fn list_games(&self) -> Result<Vec<RemoteGame>, String> {
        self.get_json("/api/games")
    }

    /// Lists available cores on the server.
    pub fn list_cores(&self) -> Result<Vec<RemoteCore>, String> {
        self.get_json("/api/cores")
    }

    /// Fetches persisted `settings.txt` for the active profile.
    pub fn get_settings(&self) -> Result<String, String> {
        self.get_text_kv("/api/settings")
    }

    /// Saves `settings.txt` for the active profile.
    pub fn put_settings(&self, text: &str) -> Result<(), String> {
        self.put_text_kv("/api/settings", text)
    }

    /// Fetches persisted `hotkeys.txt` for the active profile.
    pub fn get_hotkeys(&self) -> Result<String, String> {
        self.get_text_kv("/api/hotkeys")
    }

    /// Saves `hotkeys.txt` for the active profile.
    pub fn put_hotkeys(&self, text: &str) -> Result<(), String> {
        self.put_text_kv("/api/hotkeys", text)
    }

    /// The person's small files that a page keeps on the server: profiles of the cores, controls and
    /// layouts.
    pub fn files(&self) -> Result<std::collections::BTreeMap<String, String>, String> {
        self.get_json("/api/files")
    }

    /// Downloads artwork bytes for `key`.
    pub fn fetch_art(&self, key: &str) -> Result<Vec<u8>, String> {
        let mut resp = self
            .agent
            .get(&self.url(&format!("/api/art/{key}")))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| format!("GET art {key}: {e}"))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("GET art {key} returned HTTP {status}"));
        }
        resp.body_mut()
            .with_config()
            .limit(16 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("read art {key}: {e}"))
    }

    /// Streams a game ROM straight to `dest` without buffering the whole file in RAM.
    pub fn download_rom(&self, game_id: &str, dest: &Path) -> Result<u64, String> {
        self.download_rom_told(game_id, dest, &mut |_| true)
    }

    /// The same, and says how much is there as it comes. It stops when `told` says `false`.
    pub fn download_rom_told(
        &self,
        game_id: &str,
        dest: &Path,
        told: &mut dyn FnMut(u64) -> bool,
    ) -> Result<u64, String> {
        let path = format!("/api/games/{game_id}/rom");
        let mut resp = self
            .agent
            .get(&self.url(&path))
            .header("Authorization", &self.auth_header())
            .config()
            .timeout_global(None)
            .build()
            .call()
            .map_err(|e| format!("GET {path}: {e}"))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("GET {path} returned HTTP {status}"));
        }
        let length: Option<u64> = resp
            .headers()
            .get("content-length")
            .and_then(|l| l.to_str().ok())
            .and_then(|l| l.parse().ok());
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = dest.with_extension("part");
        let mut file =
            std::fs::File::create(&tmp).map_err(|e| format!("create {}: {e}", tmp.display()))?;
        let mut reader = resp.body_mut().as_reader();
        let mut written = 0;
        let mut part = vec![0; 256 << 10];
        loop {
            let count = std::io::Read::read(&mut reader, &mut part)
                .map_err(|e| format!("stream rom {game_id}: {e}"))?;
            if count == 0 {
                break;
            }
            file.write_all(&part[..count]).map_err(|e| format!("{}: {e}", tmp.display()))?;
            written += count as u64;
            if !told(written) {
                let _ = std::fs::remove_file(&tmp);
                return Err("cancelled".into());
            }
        }
        if length.is_some_and(|length| length != written) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("the connection ended after {written} bytes"));
        }
        file.flush().map_err(|e| format!("flush {}: {e}", tmp.display()))?;
        drop(file);
        std::fs::rename(&tmp, dest).map_err(|e| format!("rename {}: {e}", dest.display()))?;
        Ok(written)
    }

    /// Reads an exact byte slice via HTTP `Range` (`206 Partial Content`) for disc streaming.
    pub fn fetch_rom_range(&self, game_id: &str, start: u64, len: u64) -> Result<Vec<u8>, String> {
        if len == 0 {
            return Ok(Vec::new());
        }
        let end = start.saturating_add(len - 1);
        let path = format!("/api/games/{game_id}/rom");
        let mut resp = self
            .agent
            .get(&self.url(&path))
            .header("Authorization", &self.auth_header())
            .header("Range", &format!("bytes={start}-{end}"))
            .call()
            .map_err(|e| format!("GET range {path}: {e}"))?;
        let status = resp.status().as_u16();
        if status != 206 && status != 200 {
            return Err(format!("GET range {path} returned HTTP {status}"));
        }
        resp.body_mut()
            .with_config()
            .limit(len.max(64 * 1024) + 1024)
            .read_to_vec()
            .map_err(|e| format!("read range {game_id}: {e}"))
    }

    /// How large a file is that is beside a game on the server, or the game's own; `None` when
    /// there is none.
    pub fn file_size(&self, game_id: &str, name: &str) -> Result<Option<u64>, String> {
        let answer = self
            .agent
            .head(&self.url(&format!("/api/games/{game_id}/files/{}", urlencode(name))))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| e.to_string())?;
        match answer.status().as_u16() {
            200 => answer
                .headers()
                .get("content-length")
                .and_then(|l| l.to_str().ok()?.parse().ok())
                .map(Some)
                .ok_or_else(|| "the server does not say how large it is".into()),
            404 => Ok(None),
            status => Err(format!("{name}: HTTP {status}")),
        }
    }

    /// The files that a game is of, its own first: a disc's tracks, a playlist's discs.
    pub fn game_files(&self, game_id: &str) -> Result<Vec<RemoteFile>, String> {
        self.get_json(&format!("/api/games/{game_id}/files"))
    }

    /// A part of such a file.
    pub fn file_part(
        &self,
        game_id: &str,
        name: &str,
        from: u64,
        length: u64,
    ) -> Result<Vec<u8>, String> {
        let mut answer = self
            .agent
            .get(&self.url(&format!("/api/games/{game_id}/files/{}", urlencode(name))))
            .header("Authorization", &self.auth_header())
            .header("Range", &format!("bytes={from}-{}", from + length - 1))
            .call()
            .map_err(|e| e.to_string())?;
        match answer.status().as_u16() {
            206 => answer
                .body_mut()
                .with_config()
                .limit(length + 1)
                .read_to_vec()
                .map_err(|e| e.to_string()),
            status => Err(format!("{name}: HTTP {status}")),
        }
    }

    /// This person's saves of a game, and of its system's memory cards.
    pub fn saves(&self, game_id: &str) -> Result<Vec<Save>, String> {
        self.get_json(&format!("/api/games/{game_id}/saves"))
    }

    /// All of this person's saves, by game.
    pub fn all_saves(&self) -> Result<Vec<SavedGame>, String> {
        self.get_json("/api/saves")
    }

    /// The save of a kind that is in use, if there is one.
    pub fn save_in_use(
        &self,
        game_id: &str,
        kind: &str,
        slot: usize,
    ) -> Result<Option<(Save, Vec<u8>)>, String> {
        let path = format!("/api/games/{game_id}/saves/latest?kind={kind}&slot={slot}");
        let mut answer = self
            .agent
            .get(&self.url(&path))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| e.to_string())?;
        match answer.status().as_u16() {
            204 => return Ok(None),
            200 => {}
            status => return Err(format!("the save in use: HTTP {status}")),
        }
        let about = answer.headers().get("x-save").and_then(|about| about.to_str().ok());
        let save = serde_json::from_str(about.unwrap_or("")).map_err(|e| e.to_string())?;
        let bytes = answer
            .body_mut()
            .with_config()
            .limit(MOST_SAVED)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        Ok(Some((save, bytes)))
    }

    /// Brings a save.
    pub fn bring_save(
        &self,
        game_id: &str,
        new: &NewSave<'_>,
        bytes: &[u8],
    ) -> Result<Save, String> {
        let path = format!(
            "/api/games/{game_id}/saves?kind={}&slot={}&note={}&device={}&core={}&build={}\
             &session={}&at={}&use_it={}&replaces={}",
            new.kind,
            new.slot,
            urlencode(new.note),
            urlencode(new.device),
            urlencode(new.core),
            urlencode(new.build),
            urlencode(new.session),
            new.at,
            new.use_it,
            new.replaces.unwrap_or(0)
        );
        let mut answer = self
            .agent
            .post(&self.url(&path))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/octet-stream")
            .send(bytes)
            .map_err(|e| e.to_string())?;
        if answer.status().as_u16() >= 400 {
            return Err(format!("bringing a save: HTTP {}", answer.status().as_u16()));
        }
        let kept = answer.body_mut().read_to_vec().map_err(|e| e.to_string())?;
        serde_json::from_slice(&kept).map_err(|e| e.to_string())
    }

    /// A save's bytes.
    pub fn save_bytes(&self, id: i64) -> Result<Vec<u8>, String> {
        let mut answer = self
            .agent
            .get(&self.url(&format!("/api/saves/{id}")))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| e.to_string())?;
        if answer.status().as_u16() != 200 {
            return Err(format!("the save: HTTP {}", answer.status().as_u16()));
        }
        answer.body_mut().with_config().limit(MOST_SAVED).read_to_vec().map_err(|e| e.to_string())
    }

    /// The picture of a savestate, if it has one.
    pub fn save_picture(&self, id: i64) -> Result<Vec<u8>, String> {
        let mut answer = self
            .agent
            .get(&self.url(&format!("/api/saves/{id}/picture")))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| e.to_string())?;
        if answer.status().as_u16() != 200 {
            return Err(format!("its picture: HTTP {}", answer.status().as_u16()));
        }
        answer.body_mut().with_config().limit(8 << 20).read_to_vec().map_err(|e| e.to_string())
    }

    /// Gives a savestate its picture.
    pub fn bring_picture(&self, id: i64, picture: &[u8]) -> Result<(), String> {
        let answer = self
            .agent
            .put(&self.url(&format!("/api/saves/{id}/picture")))
            .header("Authorization", &self.auth_header())
            .send(picture)
            .map_err(|e| e.to_string())?;
        match answer.status().as_u16() {
            200..300 => Ok(()),
            status => Err(format!("its picture: HTTP {status}")),
        }
    }

    /// Every device plays on with this save.
    pub fn use_save(&self, id: i64) -> Result<(), String> {
        let _: serde_json::Value =
            self.post_json(&format!("/api/saves/{id}/use"), &serde_json::json!({}))?;
        Ok(())
    }

    /// Deletes a save.
    pub fn delete_save(&self, id: i64) -> Result<(), String> {
        let answer = self
            .agent
            .delete(&self.url(&format!("/api/saves/{id}")))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| e.to_string())?;
        match answer.status().as_u16() {
            200..300 => Ok(()),
            status => Err(format!("HTTP {status}")),
        }
    }

    /// Records a play count increment for the active profile.
    pub fn record_play(&self, game_id: &str) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Ack {
            #[allow(dead_code)]
            ok: bool,
        }
        let _: Ack = self.post_json(&format!("/api/plays/{game_id}"), &serde_json::json!({}))?;
        Ok(())
    }
}

/// Outcome returned by `POST /api/library/rescan` (or `/api/server/rescan`).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct RescanResult {
    /// Whether the server completed the rescan without error.
    #[serde(default)]
    pub ok: bool,
    /// Legacy total game count field (`games`).
    #[serde(default)]
    pub games: usize,
    /// Total game count field (`total`, falls back to `games` when 0).
    #[serde(default)]
    pub total: usize,
    /// Number of games added during this rescan.
    #[serde(default)]
    pub added: usize,
    /// Number of games removed during this rescan.
    #[serde(default)]
    pub removed: usize,
    /// Human-readable server summary message if provided.
    #[serde(default)]
    pub message: Option<String>,
    /// Server error text if `ok == false`.
    #[serde(default)]
    pub error: Option<String>,
}

impl RescanResult {
    /// Formats a consistent completion summary using server counts or message.
    #[must_use]
    pub fn format_message(&self) -> String {
        if let Some(msg) = self.message.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
            return msg.to_owned();
        }
        let total = if self.total > 0 { self.total } else { self.games };
        crate::library::RescanSummary {
            total,
            added: self.added,
            removed: self.removed,
            warnings: Vec::new(),
        }
        .format_message()
    }
}

impl ServerClient {
    /// Triggers a read-only library rescan on the server and returns counts/status.
    pub fn rescan(&self) -> Result<RescanResult, String> {
        let res: RescanResult = self.post_json("/api/library/rescan", &serde_json::json!({}))?;
        if let Some(err) = res.error.as_deref().filter(|e| !res.ok && !e.is_empty()) {
            return Err(err.to_owned());
        }
        Ok(res)
    }

    /// Mints a new scoped pairing/application key (admin only).
    pub fn create_key(
        &self,
        name: &str,
        profile_id: Option<&str>,
        expires_days: Option<i64>,
    ) -> Result<CreatedKey, String> {
        self.create_key_with(&CreateKeyRequest {
            name: name.to_owned(),
            profile_id: profile_id.map(str::to_owned),
            expires_days,
            ..CreateKeyRequest::default()
        })
    }

    /// Mints a new scoped pairing/application key with full role/permission/kiosk/kids options.
    pub fn create_key_with(&self, req: &CreateKeyRequest) -> Result<CreatedKey, String> {
        self.post_json("/api/server/keys", req)
    }

    /// Updates an existing key's name, role, permissions, kiosk/kids config, or expiry in place.
    pub fn patch_key(&self, id: &str, req: &PatchKeyRequest) -> Result<serde_json::Value, String> {
        self.patch_json(&format!("/api/server/keys/{id}"), req)
    }

    /// Fetches Kids Mode configuration, enforcement state, and active Kids catalog keys.
    pub fn kids_config(&self) -> Result<KidsConfigReply, String> {
        self.get_json("/api/kids/config")
    }

    /// Sets or clears (`None`) the server-side Kids Mode passkey (admin only).
    pub fn set_kids_passkey(
        &self,
        passkey: Option<&str>,
        current_passkey: Option<&str>,
    ) -> Result<KidsPasskeySetReply, String> {
        let mut body = serde_json::json!({ "passkey": passkey });
        if let Some(cur) = current_passkey {
            body["current_passkey"] = serde_json::json!(cur);
        }
        self.put_json("/api/kids/passkey", &body)
    }

    /// Verifies a Kids Mode passkey (`POST /api/kids/passkey/verify`).
    pub fn verify_kids_passkey(&self, passkey: &str) -> Result<KidsPasskeyVerifyReply, String> {
        let path = "/api/kids/passkey/verify";
        let payload = serde_json::to_vec(&serde_json::json!({ "passkey": passkey }))
            .map_err(|e| format!("encode {path}: {e}"))?;
        let mut resp = self
            .agent
            .post(&self.url(path))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/json")
            .send(payload.as_slice())
            .map_err(|e| format!("POST {path}: {e}"))?;
        let status = resp.status().as_u16();
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("read {path}: {e}"))?;
        if status == 200 || status == 403 {
            return serde_json::from_slice::<KidsPasskeyVerifyReply>(&bytes)
                .map_err(|e| format!("decode {path}: {e}"));
        }
        Err(format!("POST {path} returned HTTP {status}"))
    }

    /// Lists games currently in the Kids catalog (`GET /api/kids/games`).
    pub fn list_kids_games(&self, profile_id: Option<&str>) -> Result<KidsGamesReply, String> {
        let path = match profile_id {
            Some(pid) if !pid.is_empty() => {
                format!("/api/kids/games?profile_id={}", urlencode(pid))
            }
            _ => "/api/kids/games".to_owned(),
        };
        self.get_json(&path)
    }

    /// Adds a game to the Kids catalog (`POST /api/kids/games`, admin only).
    pub fn add_kids_game(
        &self,
        key: Option<&str>,
        game_id: Option<&str>,
        system: Option<&str>,
        title: Option<&str>,
        profile_id: Option<&str>,
    ) -> Result<KidsMutateReply, String> {
        let mut body = serde_json::Map::new();
        if let Some(k) = key {
            body.insert("key".into(), serde_json::json!(k));
        }
        if let Some(g) = game_id {
            body.insert("game_id".into(), serde_json::json!(g));
        }
        if let Some(s) = system {
            body.insert("system".into(), serde_json::json!(s));
        }
        if let Some(t) = title {
            body.insert("title".into(), serde_json::json!(t));
        }
        if let Some(p) = profile_id {
            body.insert("profile_id".into(), serde_json::json!(p));
        }
        self.post_json("/api/kids/games", &body)
    }

    /// Removes a game from the Kids catalog (`DELETE /api/kids/games`, admin only).
    pub fn remove_kids_game(
        &self,
        key: Option<&str>,
        game_id: Option<&str>,
        profile_id: Option<&str>,
    ) -> Result<KidsMutateReply, String> {
        let mut body = serde_json::Map::new();
        if let Some(k) = key {
            body.insert("key".into(), serde_json::json!(k));
        }
        if let Some(g) = game_id {
            body.insert("game_id".into(), serde_json::json!(g));
        }
        if let Some(p) = profile_id {
            body.insert("profile_id".into(), serde_json::json!(p));
        }
        let payload = serde_json::to_vec(&body).map_err(|e| format!("encode DELETE kids: {e}"))?;
        let mut resp = self
            .agent
            .delete(&self.url("/api/kids/games"))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/json")
            .force_send_body()
            .send(payload.as_slice())
            .map_err(|e| format!("DELETE /api/kids/games: {e}"))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("DELETE /api/kids/games returned HTTP {status}"));
        }
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(4 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("read DELETE /api/kids/games: {e}"))?;
        serde_json::from_slice::<KidsMutateReply>(&bytes)
            .map_err(|e| format!("decode DELETE /api/kids/games: {e}"))
    }

    /// Replaces the entire Kids catalog key list (`PUT /api/kids/games`, admin only).
    pub fn set_kids_games(
        &self,
        keys: &[String],
        profile_id: Option<&str>,
    ) -> Result<KidsMutateReply, String> {
        let mut body = serde_json::json!({ "keys": keys });
        if let Some(p) = profile_id {
            body["profile_id"] = serde_json::json!(p);
        }
        self.put_json("/api/kids/games", &body)
    }

    /// Revokes a pairing/application key (admin only).
    pub fn revoke_key(&self, id: &str) -> Result<(), String> {
        let path = format!("/api/server/keys/{id}");
        let resp = self
            .agent
            .delete(&self.url(&path))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| format!("DELETE {path}: {e}"))?;
        if resp.status().as_u16() >= 400 {
            return Err(format!("DELETE {path} returned HTTP {}", resp.status().as_u16()));
        }
        Ok(())
    }

    /// Creates a household/player profile (admin only).
    pub fn create_profile(&self, name: &str) -> Result<RemoteProfile, String> {
        self.create_profile_with(&CreateProfileRequest {
            name: name.to_owned(),
            ..CreateProfileRequest::default()
        })
    }

    /// Creates a virtual-user profile with baseline role, permissions, kiosk, and kids policies (admin only).
    pub fn create_profile_with(&self, req: &CreateProfileRequest) -> Result<RemoteProfile, String> {
        self.post_json("/api/server/profiles", req)
    }

    /// Updates a virtual-user profile's baseline policy (`PATCH /api/server/profiles/{id}`, admin only).
    pub fn update_profile_policy(
        &self,
        id: &str,
        req: &UpdateProfileRequest,
    ) -> Result<serde_json::Value, String> {
        self.patch_json(&format!("/api/server/profiles/{id}"), req)
    }

    /// Revokes all active keys bound to profile `id` (`DELETE /api/server/profiles/{id}/keys`).
    pub fn revoke_profile_keys(&self, id: &str) -> Result<usize, String> {
        #[derive(Deserialize)]
        struct Reply {
            #[serde(default)]
            revoked: usize,
        }
        let path = format!("/api/server/profiles/{id}/keys");
        let mut resp = self
            .agent
            .delete(&self.url(&path))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| format!("DELETE {path}: {e}"))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("DELETE {path} returned HTTP {status}"));
        }
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("read {path}: {e}"))?;
        Ok(serde_json::from_slice::<Reply>(&bytes).map_or(0, |r| r.revoked))
    }

    /// Deletes a non-admin profile (admin only).
    pub fn delete_profile(&self, id: &str) -> Result<(), String> {
        let path = format!("/api/server/profiles/{id}");
        let resp = self
            .agent
            .delete(&self.url(&path))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| format!("DELETE {path}: {e}"))?;
        if resp.status().as_u16() >= 400 {
            return Err(format!("DELETE {path} returned HTTP {}", resp.status().as_u16()));
        }
        Ok(())
    }

    /// Reads the server's sign-in settings, arrival diagnostics, proxy check, and logins.
    pub fn signin(&self) -> Result<SignInView, String> {
        self.get_json("/api/server/signin")
    }

    /// Writes editable sign-in overrides (omit keys to keep, send `""` or `null` to revert to env).
    pub fn save_signin(
        &self,
        changes: &serde_json::Map<String, serde_json::Value>,
    ) -> Result<SignInView, String> {
        self.put_json("/api/server/signin", changes)
    }

    /// Tests `"oidc"` discovery or runs a fresh `"proxy"` header check.
    pub fn test_signin(&self, mode: &str) -> Result<serde_json::Value, String> {
        self.post_json("/api/server/signin/test", &serde_json::json!({ "mode": mode }))
    }

    /// Updates a profile's login/admin state (`PATCH /api/server/profiles/{id}`).
    pub fn patch_profile(
        &self,
        id: &str,
        patch: &ProfilePatch,
    ) -> Result<serde_json::Value, String> {
        self.patch_json(&format!("/api/server/profiles/{id}"), patch)
    }
}

/// Request body for `PATCH /api/server/profiles/{id}`.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ProfilePatch {
    /// Optional login name update (`Some(None)` removes login).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login: Option<Option<String>>,
    /// Approve a held login.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub approve: bool,
    /// Disable or enable the login.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    /// Clear the bound OIDC subject.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unbind: bool,
    /// Toggle admin privilege on the profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_admin: Option<bool>,
}

fn urlencode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(char::from(b));
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn client_strips_host_suffix_and_reads_range_206() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let n = sock.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            assert!(req.contains("authorization: bearer efk_abc_secret"), "got: {req}");
            assert!(req.contains("range: bytes=4-7"), "got: {req}");
            let resp = "HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\n\r\nWXYZ";
            sock.write_all(resp.as_bytes()).unwrap();
        });
        let (client, spec) =
            ServerClient::from_pairing(&format!("efk_abc_secret@http://{addr}")).unwrap();
        assert_eq!(spec.key, "efk_abc_secret");
        let chunk = client.fetch_rom_range("g1", 4, 4).unwrap();
        assert_eq!(chunk, b"WXYZ");
        handle.join().unwrap();
    }

    #[test]
    fn client_decodes_permissions_and_handles_kids_passkey_403() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            for i in 0..3 {
                let (mut sock, _) = listener.accept().unwrap();
                let mut raw = Vec::new();
                let mut buf = [0u8; 2048];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let n = sock.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if header_end.is_none()
                        && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        let end = pos + 4;
                        header_end = Some(end);
                        let headers = String::from_utf8_lossy(&raw[..pos]);
                        for line in headers.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(end) = header_end
                        && raw.len() >= end + content_len
                    {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&raw);
                let (status, body) = match i {
                    0 => {
                        assert!(req.starts_with("GET /api/me "), "got: {req}");
                        (
                            "200 OK",
                            r#"{"authenticated":true,"user":"Kid","profile_id":"p2","is_admin":false,"role":"kids","permissions":{"role":"kids","allow_web":true,"allow_app":true,"allow_stream":true,"allow_download":false,"allow_multiplayer":false,"allowed_systems":["nes"],"kiosk":null,"kids":{"passkey_configured":true,"allow_favorites_edit":false,"allow_save_delete":false}}}"#,
                        )
                    }
                    1 => {
                        assert!(req.starts_with("POST /api/kids/passkey/verify "), "got: {req}");
                        ("403 Forbidden", r#"{"ok":false,"valid":false,"error":"invalid passkey"}"#)
                    }
                    _ => {
                        assert!(req.starts_with("POST /api/kids/passkey/verify "), "got: {req}");
                        ("200 OK", r#"{"ok":true,"valid":true}"#)
                    }
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                let _ = sock.flush();
                let _ = sock.shutdown(std::net::Shutdown::Write);
            }
        });
        let client = ServerClient::new(&format!("http://{addr}"), "efk_kid_secret");
        let me = client.me().unwrap();
        assert!(me.authenticated);
        assert_eq!(me.effective_role(), AccessRole::Kids);
        let perms = me.effective_permissions();
        assert!(!perms.allow_download);
        assert!(!perms.allow_multiplayer);
        assert_eq!(perms.allowed_systems.as_deref(), Some(&["nes".to_owned()][..]));
        assert!(perms.kids.as_ref().is_some_and(|k| k.passkey_configured));

        let bad = client.verify_kids_passkey("0000").unwrap();
        assert!(!bad.valid);
        assert_eq!(bad.error.as_deref(), Some("invalid passkey"));

        let ok = client.verify_kids_passkey("1234").unwrap();
        assert!(ok.valid);
        handle.join().unwrap();
    }

    #[test]
    fn rescan_result_decodes_v2_and_legacy_payloads() {
        let v2: RescanResult = serde_json::from_str(
            r#"{"ok":true,"games":1435,"total":1435,"added":3,"removed":1,"message":"Rescan complete: 1,435 games (3 added, 1 removed)"}"#,
        )
        .unwrap();
        assert!(v2.ok);
        assert_eq!(v2.total, 1435);
        assert_eq!(v2.added, 3);
        assert_eq!(v2.removed, 1);
        assert_eq!(v2.format_message(), "Rescan complete: 1,435 games (3 added, 1 removed)");

        let counts_only: RescanResult =
            serde_json::from_str(r#"{"ok":true,"total":12,"added":2,"removed":0}"#).unwrap();
        assert_eq!(counts_only.format_message(), "Rescan complete: 12 games (2 added, 0 removed)");

        let legacy: RescanResult = serde_json::from_str(r#"{"games":1}"#).unwrap();
        assert_eq!(legacy.format_message(), "Rescan complete: 1 game (no changes)");
    }

    #[test]
    fn client_fetches_docs_from_server_with_refresh_and_cache_header() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            for i in 0..2 {
                let (mut sock, _) = listener.accept().unwrap();
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(
                    req.to_ascii_lowercase().contains("authorization: bearer efk_docs_secret"),
                    "missing bearer header: {req}"
                );
                let resp = if i == 0 {
                    assert!(req.starts_with("GET /api/docs/at00emu/hw/tia.md "), "got: {req}");
                    let body = "# TIA\n\nVideo and audio chip.";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/markdown; charset=utf-8\r\nX-Docs-Cache: hit\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                } else {
                    assert!(
                        req.starts_with("GET /api/docs/at00emu/SUMMARY.md?refresh=1 "),
                        "got: {req}"
                    );
                    let body = r#"{"error":"upstream timeout"}"#;
                    format!(
                        "HTTP/1.1 502 Bad Gateway\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    )
                };
                sock.write_all(resp.as_bytes()).unwrap();
                let _ = sock.flush();
                let _ = sock.shutdown(std::net::Shutdown::Write);
            }
        });
        let client = ServerClient::new(&format!("http://{addr}"), "efk_docs_secret");
        let (md, cache) = client.get_doc("at00emu", "hw/tia.md", false).unwrap();
        assert!(md.contains("Video and audio chip."));
        assert_eq!(cache, "hit");

        let err = client.get_doc("at00emu", "SUMMARY.md", true).unwrap_err();
        assert!(err.contains("upstream timeout"), "got: {err}");
        assert!(client.get_doc("at00emu", "../secret.md", false).is_err());
        handle.join().unwrap();
    }

    #[test]
    fn client_creates_updates_and_revokes_profile_key_chain() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            for i in 0..3 {
                let (mut sock, _) = listener.accept().unwrap();
                let mut raw = Vec::new();
                let mut buf = [0u8; 2048];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let n = sock.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                    if header_end.is_none()
                        && let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        let end = pos + 4;
                        header_end = Some(end);
                        let headers = String::from_utf8_lossy(&raw[..pos]);
                        for line in headers.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(end) = header_end
                        && raw.len() >= end + content_len
                    {
                        break;
                    }
                }
                let req = String::from_utf8_lossy(&raw);
                let (status, body) = match i {
                    0 => {
                        assert!(req.starts_with("POST /api/server/profiles "), "got: {req}");
                        (
                            "201 Created",
                            r#"{"id":"p_kids","name":"Kids","is_admin":false,"role":"kids","can_issue_keys":false,"key_count":0}"#,
                        )
                    }
                    1 => {
                        assert!(
                            req.starts_with("PATCH /api/server/profiles/p_kids "),
                            "got: {req}"
                        );
                        ("200 OK", r#"{"ok":true}"#)
                    }
                    _ => {
                        assert!(
                            req.starts_with("DELETE /api/server/profiles/p_kids/keys "),
                            "got: {req}"
                        );
                        ("200 OK", r#"{"ok":true,"revoked":3}"#)
                    }
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                );
                sock.write_all(resp.as_bytes()).unwrap();
                let _ = sock.flush();
                let _ = sock.shutdown(std::net::Shutdown::Write);
            }
        });
        let client = ServerClient::new(&format!("http://{addr}"), "efr_admin_secret");
        let prof = client
            .create_profile_with(&CreateProfileRequest {
                name: "Kids".into(),
                role: Some(AccessRole::Kids),
                allow_multiplayer: Some(true),
                ..CreateProfileRequest::default()
            })
            .unwrap();
        assert_eq!(prof.id, "p_kids");
        assert_eq!(prof.role, Some(AccessRole::Kids));

        client
            .update_profile_policy(
                "p_kids",
                &UpdateProfileRequest {
                    can_issue_keys: Some(true),
                    ..UpdateProfileRequest::default()
                },
            )
            .unwrap();
        let revoked = client.revoke_profile_keys("p_kids").unwrap();
        assert_eq!(revoked, 3);
        handle.join().unwrap();
    }
}
