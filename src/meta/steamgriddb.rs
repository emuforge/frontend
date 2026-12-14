//! **SteamGridDB API v2** (`steamgriddb.com`), an optional artwork enhancement layer using the
//! player's personal Bearer API key (`credentials.toml`).
//!
//! SteamGridDB provides clean UI-ready art classes that complement REG-Vault and IGDB:
//! - **Heroes** (`1920x620` / `3840x1240` widescreen banners for Showcase, ambient backgrounds, and
//!   Details headers)
//! - **Logos** (transparent cut-out game title wordmarks composited over Hero banners)
//! - **Grids** (uniform `600x900` 2:3 vertical posters)
//!
//! Only static (`types=static`), non-NSFW/non-humor/non-epilepsy assets are requested so the
//! frontend stays zero-CPU-when-idle and respects emuforge's adult-title policy.

use serde_json::Value;

use super::net::{Answer, Later, Net, STEAMGRIDDB};
use super::record::{ArtCandidate, ArtGameMatch, ArtSlot, Credit, How, Kind, Picture, Record};
use super::regvault::bare;
use super::store::Store;
use super::{Ask, Found, Game};
use crate::groups::plain;

/// SteamGridDB API v2 base URL.
pub const API: &str = "https://www.steamgriddb.com/api/v2";

/// Allowed SteamGridDB image CDN prefixes.
pub const CDN_PREFIXES: [&str; 2] =
    ["https://cdn2.steamgriddb.com/", "https://cdn.steamgriddb.com/"];

/// Maximum JSON response size read from SteamGridDB API v2 (512 KiB).
const MOST_BYTES: u64 = 512 << 10;

/// User preferences controlling which SteamGridDB artwork classes are fetched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Fetch widescreen Hero banners (`Kind::Hero`).
    pub heroes: bool,
    /// Fetch transparent game title wordmarks (`Kind::Logo`).
    pub logos: bool,
    /// Fetch uniform 2:3 vertical Grids (`Kind::Grid`).
    pub grids: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { heroes: true, logos: true, grids: false }
    }
}

impl Options {
    /// Whether any artwork class is enabled.
    #[must_use]
    pub const fn any(self) -> bool {
        self.heroes || self.logos || self.grids
    }
}

/// Whether `url` belongs to SteamGridDB's image CDN.
#[must_use]
pub fn is_cdn_url(url: &str) -> bool {
    CDN_PREFIXES.iter().any(|prefix| url.starts_with(prefix))
}

/// Percent-encodes a URL path segment for SteamGridDB autocomplete search.
fn path_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Picks the best-matching SteamGridDB game ID from an autocomplete response JSON.
#[must_use]
pub fn pick_best_game(
    body: &Value,
    target_title: &str,
    target_year: Option<u16>,
) -> Option<(u64, String)> {
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let data = body.get("data")?.as_array()?;
    let want = plain(bare(target_title));
    if want.is_empty() {
        return None;
    }
    let mut best: Option<(i32, u64, String)> = None;
    for entry in data {
        let Some(id) = entry.get("id").and_then(Value::as_u64) else { continue };
        let Some(name) = entry.get("name").and_then(Value::as_str) else { continue };
        let cand = plain(bare(name));
        let mut score = if cand == want {
            100
        } else if cand.starts_with(&want) || want.starts_with(&cand) {
            70
        } else if cand.contains(&want) || want.contains(&cand) {
            45
        } else {
            10
        };
        if entry.get("verified").and_then(Value::as_bool) == Some(true) {
            score += 8;
        }
        if let (Some(want_y), Some(ts)) =
            (target_year, entry.get("release_date").and_then(Value::as_i64))
            && let Some(cand_y) = super::igdb::unix_year(ts)
        {
            let diff = want_y.abs_diff(cand_y);
            if diff == 0 {
                score += 20;
            } else if diff <= 1 {
                score += 10;
            } else if diff >= 8 {
                score -= 15;
            }
        }
        if best.as_ref().is_none_or(|(b, _, _)| score > *b) {
            best = Some((score, id, name.to_owned()));
        }
    }
    best.filter(|(score, _, _)| *score >= 45).map(|(_, id, name)| (id, name))
}

/// Extracts the highest-scoring static CDN image URL from a SteamGridDB media list response.
#[must_use]
pub fn pick_best_asset(body: &Value) -> Option<String> {
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let data = body.get("data")?.as_array()?;
    let mut best: Option<(i64, String)> = None;
    for item in data {
        if item.get("nsfw").and_then(Value::as_bool) == Some(true)
            || item.get("humor").and_then(Value::as_bool) == Some(true)
            || item.get("epilepsy").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let Some(url) = item.get("url").and_then(Value::as_str) else { continue };
        if !is_cdn_url(url) {
            continue;
        }
        let score = item.get("score").and_then(Value::as_i64).unwrap_or(0)
            + item.get("upvotes").and_then(Value::as_i64).unwrap_or(0)
            - item.get("downvotes").and_then(Value::as_i64).unwrap_or(0);
        if best.as_ref().is_none_or(|(b, _)| score > *b) {
            best = Some((score, url.to_owned()));
        }
    }
    best.map(|(_, url)| url)
}

/// Extracts up to `limit` sorted SteamGridDB game matches from an autocomplete JSON response.
#[must_use]
pub fn parse_game_matches(
    body: &Value,
    target_title: &str,
    target_year: Option<u16>,
    limit: usize,
) -> Vec<ArtGameMatch> {
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        return Vec::new();
    }
    let Some(data) = body.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let want = plain(bare(target_title));
    let mut scored: Vec<(i32, ArtGameMatch)> = Vec::new();
    for entry in data {
        let Some(id) = entry.get("id").and_then(Value::as_u64) else { continue };
        let Some(name) = entry.get("name").and_then(Value::as_str) else { continue };
        let cand = plain(bare(name));
        let mut score = if !want.is_empty() && cand == want {
            100
        } else if !want.is_empty() && (cand.starts_with(&want) || want.starts_with(&cand)) {
            70
        } else if !want.is_empty() && (cand.contains(&want) || want.contains(&cand)) {
            45
        } else {
            10
        };
        if entry.get("verified").and_then(Value::as_bool) == Some(true) {
            score += 8;
        }
        let year =
            entry.get("release_date").and_then(Value::as_i64).and_then(super::igdb::unix_year);
        if let (Some(want_y), Some(cand_y)) = (target_year, year) {
            let diff = want_y.abs_diff(cand_y);
            if diff == 0 {
                score += 20;
            } else if diff <= 1 {
                score += 10;
            } else if diff >= 8 {
                score -= 15;
            }
        }
        scored.push((score, ArtGameMatch { id, name: name.to_owned(), year }));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    scored.into_iter().take(limit).map(|(_, m)| m).collect()
}

/// Extracts up to `limit` static, safe-for-work CDN artwork candidates sorted by community score.
#[must_use]
pub fn parse_asset_list(body: &Value, limit: usize) -> Vec<ArtCandidate> {
    if body.get("success").and_then(Value::as_bool) != Some(true) {
        return Vec::new();
    }
    let Some(data) = body.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut scored: Vec<(i64, ArtCandidate)> = Vec::new();
    for item in data {
        if item.get("nsfw").and_then(Value::as_bool) == Some(true)
            || item.get("humor").and_then(Value::as_bool) == Some(true)
            || item.get("epilepsy").and_then(Value::as_bool) == Some(true)
        {
            continue;
        }
        let Some(url) = item.get("url").and_then(Value::as_str) else { continue };
        if !is_cdn_url(url) {
            continue;
        }
        let thumb_url = item
            .get("thumb")
            .and_then(Value::as_str)
            .filter(|u| is_cdn_url(u))
            .unwrap_or(url)
            .to_owned();
        let score = item.get("score").and_then(Value::as_i64).unwrap_or(0)
            + item.get("upvotes").and_then(Value::as_i64).unwrap_or(0)
            - item.get("downvotes").and_then(Value::as_i64).unwrap_or(0);
        let w = item.get("width").and_then(Value::as_u64).unwrap_or(0);
        let h = item.get("height").and_then(Value::as_u64).unwrap_or(0);
        let style = item.get("style").and_then(Value::as_str).unwrap_or("");
        let label = if w > 0 && h > 0 {
            if !style.is_empty() { format!("{w}x{h} · {style}") } else { format!("{w}x{h}") }
        } else if !style.is_empty() {
            style.to_owned()
        } else {
            "SteamGridDB".to_owned()
        };
        scored.push((
            score,
            ArtCandidate {
                source: "SGDB".into(),
                label,
                url: url.to_owned(),
                thumb_url,
                is_current: false,
            },
        ));
    }
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    scored.into_iter().take(limit).map(|(_, c)| c).collect()
}

/// Queries SteamGridDB autocomplete for matching games (used by the Change Artwork picker).
///
/// # Errors
/// Returns a concise reason when the API key is missing, invalid, offline, or unreachable.
pub fn search_games(
    query: &str,
    target_year: Option<u16>,
    api_key: &str,
    net: &mut Net,
    store: &Store,
) -> Result<Vec<ArtGameMatch>, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("No SteamGridDB API key configured in Settings -> Metadata".into());
    }
    let clean = bare(query).trim().to_owned();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    let url = format!("{API}/search/autocomplete/{}", path_encode(&clean));
    match net.get_bearer(STEAMGRIDDB, store, &url, key, MOST_BYTES) {
        Ok(Answer::Body(bytes, _)) => {
            let val: Value = serde_json::from_slice(&bytes)
                .map_err(|_| "Unexpected response from SteamGridDB".to_owned())?;
            Ok(parse_game_matches(&val, &clean, target_year, 10))
        }
        Ok(Answer::Unauthorized(_)) => Err("Invalid SteamGridDB API key (HTTP 401/403)".into()),
        Ok(Answer::Missing | Answer::Same) => Ok(Vec::new()),
        Err(Later::Off) => Err("Online lookups are turned off".into()),
        Err(Later::Waiting) => Err("SteamGridDB is currently rate-limited or unreachable".into()),
    }
}

/// Lists up to 16 safe, static SteamGridDB artwork options for `sgdb_id` and `slot`.
///
/// # Errors
/// Returns a concise reason when the API key is missing, invalid, offline, or unreachable.
pub fn list_assets(
    sgdb_id: u64,
    slot: ArtSlot,
    api_key: &str,
    net: &mut Net,
    store: &Store,
) -> Result<Vec<ArtCandidate>, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("No SteamGridDB API key configured in Settings -> Metadata".into());
    }
    let filter = "types=static&nsfw=false&humor=false&epilepsy=false";
    let primary_url = match slot {
        ArtSlot::Cover => format!("{API}/grids/game/{sgdb_id}?dimensions=600x900&{filter}"),
        ArtSlot::Hero => format!("{API}/heroes/game/{sgdb_id}?{filter}"),
        ArtSlot::Logo => format!("{API}/logos/game/{sgdb_id}?{filter}"),
    };
    let fetch = |url: &str, net: &mut Net| -> Result<Vec<ArtCandidate>, String> {
        match net.get_bearer(STEAMGRIDDB, store, url, key, MOST_BYTES) {
            Ok(Answer::Body(bytes, _)) => {
                let val: Value = serde_json::from_slice(&bytes)
                    .map_err(|_| "Unexpected response from SteamGridDB".to_owned())?;
                Ok(parse_asset_list(&val, 16))
            }
            Ok(Answer::Unauthorized(_)) => Err("Invalid SteamGridDB API key (HTTP 401/403)".into()),
            Ok(Answer::Missing | Answer::Same) => Ok(Vec::new()),
            Err(Later::Off) => Err("Online lookups are turned off".into()),
            Err(Later::Waiting) => {
                Err("SteamGridDB is currently rate-limited or unreachable".into())
            }
        }
    };
    let list = fetch(&primary_url, net)?;
    if list.is_empty() && slot == ArtSlot::Cover {
        // Fall back to any static grid dimensions (e.g., 600x600 square retro covers) when no
        // 600x900 poster exists for this title.
        let fallback_url = format!("{API}/grids/game/{sgdb_id}?{filter}");
        return fetch(&fallback_url, net);
    }
    Ok(list)
}

/// Live-verifies a SteamGridDB API v2 personal key via a lightweight autocomplete call.
///
/// # Errors
/// Returns a concise human-readable reason when the key is empty, rejected, or unreachable.
pub fn test_key(api_key: &str, net: &mut Net, store: &Store) -> Result<String, String> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err("Enter your SteamGridDB API key first".into());
    }
    let url = format!("{API}/search/autocomplete/mario");
    match net.get_bearer(STEAMGRIDDB, store, &url, key, MOST_BYTES) {
        Ok(Answer::Body(bytes, _)) => {
            let val: Value = serde_json::from_slice(&bytes)
                .map_err(|_| "Unexpected response from SteamGridDB".to_owned())?;
            if val.get("success").and_then(Value::as_bool) == Some(true) {
                Ok("SteamGridDB API v2 connected".into())
            } else {
                Err("SteamGridDB rejected the request".into())
            }
        }
        Ok(Answer::Unauthorized(_)) => Err("Invalid SteamGridDB API key (HTTP 401/403)".into()),
        Ok(Answer::Missing | Answer::Same) => Err("SteamGridDB endpoint unavailable".into()),
        Err(Later::Off) => Err("Online lookups are turned off".into()),
        Err(Later::Waiting) => Err("Could not reach SteamGridDB (check connection)".into()),
    }
}

/// Fetches optional SteamGridDB Heroes, transparent Logos, and Grids for `game`.
///
/// Respects adult-title restrictions (`pictures_allowed == Some(false)` returns `Ok(None)`).
///
/// # Errors
/// [`Later`] when offline, throttled, or unreachable.
pub fn look_up(
    game: &Game,
    known: &[Record],
    api_key: &str,
    opts: Options,
    ask: &mut Ask<'_>,
) -> Result<Option<Found>, Later> {
    let key = api_key.trim();
    if key.is_empty() || !opts.any() {
        return Ok(None);
    }
    if known.iter().any(|r| r.pictures_allowed == Some(false)) {
        return Ok(None);
    }

    // Prefer the canonical title from already-known records, falling back to the ROM's title.
    let title = known
        .iter()
        .find_map(|r| r.titles.get("en").cloned())
        .unwrap_or_else(|| game.first().name.clone());
    let clean = bare(&title).trim().to_owned();
    if clean.is_empty() {
        return Ok(None);
    }
    let year = known.iter().find_map(|r| r.year);

    let search_url = format!("{API}/search/autocomplete/{}", path_encode(&clean));
    let body = match ask.net.get_bearer(STEAMGRIDDB, ask.store, &search_url, key, MOST_BYTES)? {
        Answer::Body(bytes, _) => match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) => v,
            Err(_) => return Ok(None),
        },
        Answer::Unauthorized(_) | Answer::Missing | Answer::Same => return Ok(None),
    };

    let Some((sgdb_id, matched_name)) = pick_best_game(&body, &clean, year) else {
        return Ok(None);
    };

    let mut pictures = Vec::new();
    let filter = "types=static&nsfw=false&humor=false&epilepsy=false";

    if opts.heroes {
        let url = format!("{API}/heroes/game/{sgdb_id}?{filter}");
        if let Ok(Answer::Body(bytes, _)) =
            ask.net.get_bearer(STEAMGRIDDB, ask.store, &url, key, MOST_BYTES)
            && let Ok(val) = serde_json::from_slice::<Value>(&bytes)
            && let Some(img_url) = pick_best_asset(&val)
        {
            pictures.push(Picture { kind: Kind::Hero, url: img_url });
        }
    }

    if opts.logos {
        let url = format!("{API}/logos/game/{sgdb_id}?{filter}");
        if let Ok(Answer::Body(bytes, _)) =
            ask.net.get_bearer(STEAMGRIDDB, ask.store, &url, key, MOST_BYTES)
            && let Ok(val) = serde_json::from_slice::<Value>(&bytes)
            && let Some(img_url) = pick_best_asset(&val)
        {
            pictures.push(Picture { kind: Kind::Logo, url: img_url });
        }
    }

    if opts.grids {
        let url = format!("{API}/grids/game/{sgdb_id}?dimensions=600x900&{filter}");
        if let Ok(Answer::Body(bytes, _)) =
            ask.net.get_bearer(STEAMGRIDDB, ask.store, &url, key, MOST_BYTES)
            && let Ok(val) = serde_json::from_slice::<Value>(&bytes)
            && let Some(img_url) = pick_best_asset(&val)
        {
            pictures.push(Picture { kind: Kind::Grid, url: img_url });
        }
    }

    if pictures.is_empty() {
        return Ok(None);
    }

    let link = format!("https://www.steamgriddb.com/game/{sgdb_id}");
    let mut rec = Record {
        provider: "steamgriddb".into(),
        key: sgdb_id.to_string(),
        how: How::Name,
        confidence: 0.85,
        credit: Credit {
            name: "SteamGridDB".into(),
            link: link.clone(),
            terms: "SteamGridDB API v2".into(),
        },
        link: Some(link),
        pictures,
        ..Record::default()
    };
    rec.ids.insert("steamgriddb".into(), sgdb_id.to_string());
    rec.titles.insert("en".into(), matched_name);
    Ok(Some((rec, 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_exact_game_with_matching_year() {
        let json: Value = serde_json::from_str(
            r#"{
                "success": true,
                "data": [
                    { "id": 10, "name": "Super Metroid Remake", "release_date": 1609459200, "verified": true },
                    { "id": 42, "name": "Super Metroid", "release_date": 764035200, "verified": true }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(
            pick_best_game(&json, "Super Metroid (USA)", Some(1994)),
            Some((42, "Super Metroid".into()))
        );
    }

    #[test]
    fn picks_highest_scored_safe_static_asset_and_skips_nsfw() {
        let json: Value = serde_json::from_str(
            r#"{
                "success": true,
                "data": [
                    { "url": "https://cdn2.steamgriddb.com/hero/bad.png", "score": 99, "nsfw": true },
                    { "url": "https://cdn2.steamgriddb.com/hero/ok.png", "score": 3, "upvotes": 2, "downvotes": 0 },
                    { "url": "https://cdn2.steamgriddb.com/hero/best.png", "score": 12, "upvotes": 5, "downvotes": 1 }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(
            pick_best_asset(&json).as_deref(),
            Some("https://cdn2.steamgriddb.com/hero/best.png")
        );
        assert!(is_cdn_url("https://cdn2.steamgriddb.com/logo/x.png"));
        assert!(!is_cdn_url("https://evil.example/x.png"));
    }

    #[test]
    fn parses_multi_game_matches_and_sorted_asset_gallery() {
        let games_json: Value = serde_json::from_str(
            r#"{
                "success": true,
                "data": [
                    { "id": 10, "name": "Super Metroid Remake", "release_date": 1609459200, "verified": true },
                    { "id": 42, "name": "Super Metroid", "release_date": 764035200, "verified": true }
                ]
            }"#,
        )
        .unwrap();
        let matches = parse_game_matches(&games_json, "Super Metroid", Some(1994), 5);
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].id, 42);
        assert_eq!(matches[0].year, Some(1994));

        let assets_json: Value = serde_json::from_str(
            r#"{
                "success": true,
                "data": [
                    { "url": "https://cdn2.steamgriddb.com/grid/nsfw.png", "thumb": "https://cdn2.steamgriddb.com/thumb/nsfw.png", "score": 99, "nsfw": true },
                    { "url": "https://cdn2.steamgriddb.com/grid/a.png", "thumb": "https://cdn2.steamgriddb.com/thumb/a.png", "score": 4, "width": 600, "height": 900, "style": "alternate" },
                    { "url": "https://cdn2.steamgriddb.com/grid/b.png", "thumb": "https://cdn2.steamgriddb.com/thumb/b.png", "score": 15, "width": 600, "height": 900, "style": "no_logo" }
                ]
            }"#,
        )
        .unwrap();
        let gallery = parse_asset_list(&assets_json, 10);
        assert_eq!(gallery.len(), 2);
        assert_eq!(gallery[0].url, "https://cdn2.steamgriddb.com/grid/b.png");
        assert_eq!(gallery[0].thumb_url, "https://cdn2.steamgriddb.com/thumb/b.png");
        assert_eq!(gallery[0].label, "600x900 · no_logo");
        assert_eq!(gallery[1].url, "https://cdn2.steamgriddb.com/grid/a.png");
    }
}
