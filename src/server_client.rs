//! Native HTTP client for connecting the desktop/mobile `emuforge` frontend to one or more
//! `emuserver` instances using sealskin-style `efk_<id>_<secret>` application keys.
//!
//! Covers auth verification, server overview, profiles, QR key creation/revocation, library &
//! artwork sync, settings/hotkeys sync, immutable versioned saves, play history, and HTTP byte
//! `Range` reads (`206 Partial Content`) ready for disc streaming.
#![allow(missing_docs)]

use std::io::Write;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::remote::RemoteGame;
use crate::setup::{ServerInfo, ServerKeyInfo, ServerProfileSummary};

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
}

/// One remote `.wasm` core entry from `GET /api/cores`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RemoteCore {
    pub id: String,
    pub url: String,
    pub size: u64,
}

/// One immutable save version from `GET /api/games/{id}/saves`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RemoteSave {
    pub id: i64,
    pub game_id: String,
    pub kind: String,
    #[serde(default)]
    pub note: String,
    pub size: u64,
    pub sha256: String,
    pub created_at: i64,
    /// The core that wrote it, and its build, where that is known.
    #[serde(default)]
    pub core: String,
    #[serde(default)]
    pub build: String,
}

/// One profile row from `GET /api/server/profiles`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RemoteProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub is_admin: bool,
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

/// Authenticated REST client targeting a single `emuserver` origin.
#[derive(Clone, Debug)]
pub struct ServerClient {
    base_url: String,
    bearer: String,
    agent: ureq::Agent,
}

impl ServerClient {
    /// Creates a client from a server base URL and key (`efk_...`, `efk_...@host`, or `efr_...`).
    pub fn new(base_url: &str, key: &str) -> Self {
        let clean_url = base_url.trim().trim_end_matches('/').to_owned();
        let clean_key = key.trim().split('@').next().unwrap_or(key).trim().to_owned();
        let config = ureq::Agent::config_builder()
            .user_agent(format!("emuforge-frontend/{}", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_global(Some(Duration::from_secs(60)))
            .build();
        Self { base_url: clean_url, bearer: clean_key, agent: config.into() }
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

    fn auth_header(&self) -> String {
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

    fn put_text_kv(&self, path: &str, text: &str) -> Result<(), String> {
        #[derive(Serialize)]
        struct Body<'a> {
            text: &'a str,
        }
        let payload = serde_json::to_vec(&Body { text }).map_err(|e| format!("encode {path}: {e}"))?;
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
                .map(|p| ServerProfileSummary { id: p.id, name: p.name, is_admin: p.is_admin })
                .collect(),
            keys: raw
                .keys
                .into_iter()
                .map(|k| ServerKeyInfo {
                    id: k.id,
                    name: k.name,
                    prefix: k.prefix,
                    profile: k.profile,
                    client: k.client,
                    created_at: k.created_at,
                    last_used: k.last_used,
                    expires_at: k.expires_at,
                    state: if k.state.is_empty() { "active".into() } else { k.state },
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

    /// Fetches persisted per-emulator core setting overrides for the active profile.
    pub fn get_core_settings(&self, emulator_id: &str) -> Result<serde_json::Value, String> {
        #[derive(Deserialize)]
        struct Body {
            #[serde(default)]
            values: serde_json::Value,
        }
        Ok(self.get_json::<Body>(&format!("/api/core-settings/{emulator_id}"))?.values)
    }

    /// Saves per-emulator core setting overrides for the active profile.
    pub fn put_core_settings(
        &self,
        emulator_id: &str,
        values: &serde_json::Value,
    ) -> Result<(), String> {
        let path = format!("/api/core-settings/{emulator_id}");
        let body = serde_json::json!({ "values": values });
        let payload = serde_json::to_vec(&body).map_err(|e| format!("encode {path}: {e}"))?;
        let resp = self
            .agent
            .put(&self.url(&path))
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
        let mut file = std::fs::File::create(&tmp)
            .map_err(|e| format!("create {}: {e}", tmp.display()))?;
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

    /// Lists immutable save versions for `game_id` belonging to the active profile.
    pub fn list_saves(&self, game_id: &str) -> Result<Vec<RemoteSave>, String> {
        self.get_json(&format!("/api/games/{game_id}/saves"))
    }

    /// Downloads the latest save bytes for `kind` (`None` when the server returns `204`/`404`).
    pub fn latest_save(&self, game_id: &str, kind: &str) -> Result<Option<Vec<u8>>, String> {
        let path = format!("/api/games/{game_id}/saves/latest?kind={kind}");
        let mut resp = self
            .agent
            .get(&self.url(&path))
            .header("Authorization", &self.auth_header())
            .call()
            .map_err(|e| format!("GET {path}: {e}"))?;
        let status = resp.status().as_u16();
        if status == 204 || status == 404 {
            return Ok(None);
        }
        if status >= 400 {
            return Err(format!("GET {path} returned HTTP {status}"));
        }
        resp.body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .read_to_vec()
            .map(Some)
            .map_err(|e| format!("read save {game_id}: {e}"))
    }

    /// Uploads a new immutable save version (`kind`: `"battery"`, `"state"`, or `"memcard"`).
    pub fn upload_save(
        &self,
        game_id: &str,
        kind: &str,
        note: &str,
        bytes: &[u8],
    ) -> Result<RemoteSave, String> {
        let path = format!("/api/games/{game_id}/saves?kind={kind}&note={}", urlencode(note));
        let mut resp = self
            .agent
            .post(&self.url(&path))
            .header("Authorization", &self.auth_header())
            .header("Content-Type", "application/octet-stream")
            .send(bytes)
            .map_err(|e| format!("POST {path}: {e}"))?;
        let status = resp.status().as_u16();
        if status >= 400 {
            return Err(format!("POST {path} returned HTTP {status}"));
        }
        let out = resp
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("read save upload: {e}"))?;
        serde_json::from_slice::<RemoteSave>(&out).map_err(|e| format!("decode save upload: {e}"))
    }

    /// Deletes a save version belonging to the active profile.
    pub fn delete_save(&self, game_id: &str, version_id: i64) -> Result<(), String> {
        let path = format!("/api/games/{game_id}/saves/{version_id}");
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

    /// Triggers a read-only library rescan on the server.
    pub fn rescan(&self) -> Result<usize, String> {
        #[derive(Deserialize)]
        struct Res {
            games: usize,
        }
        Ok(self.post_json::<_, Res>("/api/library/rescan", &serde_json::json!({}))?.games)
    }

    /// Mints a new scoped pairing/application key (admin only).
    pub fn create_key(
        &self,
        name: &str,
        profile_id: Option<&str>,
        expires_days: Option<i64>,
    ) -> Result<CreatedKey, String> {
        let body = serde_json::json!({
            "name": name,
            "profile_id": profile_id,
            "expires_days": expires_days,
        });
        self.post_json("/api/server/keys", &body)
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
        self.post_json("/api/server/profiles", &serde_json::json!({ "name": name }))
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
}
