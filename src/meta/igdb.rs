//! **IGDB** (`igdb.com`), authenticated via user-owned Twitch OAuth2 client credentials
//! (`credentials.toml`).
//!
//! - Exact lookup by IGDB id when Hasheous already mapped the ROM's hash (`ids["igdb"]`).
//! - Otherwise, platform-scoped Apicalypse `search` by cleaned title.
//! - Interactive `search()` returns ranked candidates with full records so the player can pick
//!   the exact match in the re-search picker.
//! - Rate limited to under 4 requests/second (`net::IGDB`). Credits IGDB with a link to the game.

use std::path::Path;

use serde_json::Value;

use super::creds::Credentials;
use super::net::{self, Answer, IGDB, Later, Net};
use super::record::{Candidate, Credit, How, Kind, Picture, Record};
use super::regvault::{bare, plain_text};
use super::store::Store;
use super::{Ask, Found, Game};
use crate::SYSTEMS;
use crate::groups::plain;

/// Twitch OAuth2 token endpoint.
const TOKEN_URL: &str = "https://id.twitch.tv/oauth2/token";

/// IGDB v4 games endpoint.
pub const GAMES_URL: &str = "https://api.igdb.com/v4/games";

/// IGDB image CDN base.
pub const IMAGES_BASE: &str = "https://images.igdb.com/igdb/image/upload";

/// Maximum response payload read (1 MiB).
const MOST_BYTES: u64 = 1 << 20;

/// Fields requested from IGDB v4 for game metadata.
const FIELDS: &str = "fields id,name,summary,first_release_date,url,\
    game_type,version_parent,total_rating_count,\
    genres.name,\
    involved_companies.developer,involved_companies.publisher,involved_companies.company.name,\
    cover.image_id,screenshots.image_id,artworks.image_id,\
    multiplayer_modes.offlinemax,platforms.name;";

/// IGDB platform IDs corresponding to an emuforge system folder.
pub fn platform_ids(folder: &str, disc: bool) -> &'static [u32] {
    match folder {
        "nes" => &[18, 99],
        "snes" => &[19, 58],
        "md" if disc => &[78],
        "md" => &[29, 30, 78],
        "n64" => &[4],
        "xbox" => &[11],
        "psx" => &[7],
        "ps2" => &[8],
        "dc" | "dreamcast" => &[23],
        "gc" | "gamecube" => &[21],
        "nx2" | "switch2" => &[508],
        "sms" => &[64, 35],
        "sg1000" => &[84],
        "gb" => &[33, 22],
        "gba" => &[24],
        "ds" | "nds" => &[20],
        "pce" => &[86, 150],
        "ng" | "neogeo" => &[80, 136],
        "ngp" => &[119, 120],
        "lynx" => &[61],
        "ws" => &[57, 123],
        "cv" | "colecovision" => &[68],
        "a2600" | "atari2600" => &[59, 60, 66],
        "iv" | "intellivision" => &[67],
        "od" | "odyssey2" => &[133],
        "vex" | "vectrex" => &[70],
        "arcade" => &[52],
        _ => &[],
    }
}

/// Percent-encodes a form field value for `application/x-www-form-urlencoded`.
fn form_encode(s: &str) -> String {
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

/// Escapes a query string for Apicalypse double-quoted literals.
fn escape_apicalypse(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Converts a Unix timestamp (seconds, possibly negative for pre-1970) to a calendar year.
pub fn unix_year(secs: i64) -> Option<u16> {
    let days = secs.div_euclid(86_400);
    // Howard Hinnant's civil-from-days algorithm (exact Gregorian calendar).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    u16::try_from(year).ok().filter(|&yr| (1970..=2100).contains(&yr))
}

/// Converts one IGDB v4 game JSON object into emuforge's unified [`Record`].
pub fn record(game: &Value, how: How) -> Option<Record> {
    let id = game.get("id")?.as_u64()?;
    let name =
        game.get("name").and_then(Value::as_str).map(plain_text).filter(|s| !s.is_empty())?;
    let url = game
        .get("url")
        .and_then(Value::as_str)
        .filter(|u| u.starts_with("https://"))
        .map(str::to_owned);
    let link = url.clone().unwrap_or_else(|| "https://www.igdb.com".into());
    let mut rec = Record {
        provider: "igdb".into(),
        key: id.to_string(),
        how,
        confidence: match how {
            How::Player | How::Hash => 1.0,
            How::SharedId => 0.95,
            How::Variant => 0.85,
            How::Name => 0.75,
        },
        credit: Credit { name: "IGDB".into(), link: link.clone(), terms: "IGDB API".into() },
        link: Some(link),
        year: game.get("first_release_date").and_then(Value::as_i64).and_then(unix_year),
        ..Record::default()
    };
    rec.titles.insert("en".into(), name);
    rec.ids.insert("igdb".into(), id.to_string());
    if let Some(summary) =
        game.get("summary").and_then(Value::as_str).map(plain_text).filter(|s| !s.is_empty())
    {
        rec.descriptions.insert("en".into(), summary);
    }
    for genre in game.get("genres").and_then(Value::as_array).into_iter().flatten() {
        if let Some(g) = genre.get("name").and_then(Value::as_str).map(plain_text)
            && !g.is_empty()
            && !rec.genres.contains(&g)
        {
            rec.genres.push(g);
        }
    }
    for inv in game.get("involved_companies").and_then(Value::as_array).into_iter().flatten() {
        let Some(cname) = inv
            .get("company")
            .and_then(|c| c.get("name"))
            .and_then(Value::as_str)
            .map(plain_text)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if inv.get("developer").and_then(Value::as_bool) == Some(true) && rec.developer.is_none() {
            rec.developer = Some(cname.clone());
        }
        if inv.get("publisher").and_then(Value::as_bool) == Some(true) && rec.publisher.is_none() {
            rec.publisher = Some(cname);
        }
    }
    let mut max_players: Option<u8> = None;
    for mode in game.get("multiplayer_modes").and_then(Value::as_array).into_iter().flatten() {
        if let Some(n) =
            mode.get("offlinemax").and_then(Value::as_u64).and_then(|v| u8::try_from(v).ok())
            && n > 0
        {
            max_players = Some(max_players.map_or(n, |cur| cur.max(n)));
        }
    }
    rec.players = max_players;
    if let Some(img) = game
        .get("cover")
        .and_then(|c| c.get("image_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        rec.pictures.push(Picture {
            kind: Kind::BoxFront,
            url: format!("{IMAGES_BASE}/t_cover_big/{img}.jpg"),
        });
    }
    for shot in game.get("screenshots").and_then(Value::as_array).into_iter().flatten().take(3) {
        if let Some(img) = shot.get("image_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            rec.pictures.push(Picture {
                kind: Kind::Screenshot,
                url: format!("{IMAGES_BASE}/t_screenshot_big/{img}.jpg"),
            });
        }
    }
    for art in game.get("artworks").and_then(Value::as_array).into_iter().flatten().take(1) {
        if let Some(img) = art.get("image_id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            rec.pictures.push(Picture {
                kind: Kind::Fanart,
                url: format!("{IMAGES_BASE}/t_720p/{img}.jpg"),
            });
        }
    }
    Some(rec)
}

/// Converts a parsed IGDB game JSON object into a [`Candidate`] for the interactive re-search UI.
fn candidate(game: &Value) -> Option<Candidate> {
    let rec = record(game, How::Player)?;
    let title = rec.titles.get("en").cloned().unwrap_or_default();
    let mut parts: Vec<String> = Vec::new();
    if let Some(dev) = &rec.developer {
        parts.push(dev.clone());
    } else if let Some(pub_) = &rec.publisher {
        parts.push(pub_.clone());
    }
    let plats: Vec<&str> = game
        .get("platforms")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| p.get("name").and_then(Value::as_str))
        .take(3)
        .collect();
    if !plats.is_empty() {
        parts.push(plats.join(", "));
    }
    Some(Candidate {
        provider: "igdb".into(),
        key: rec.key.clone(),
        system_key: String::new(),
        title,
        year: rec.year,
        subtitle: parts.join("  -  "),
        record: Some(rec),
    })
}

/// Exchanges Twitch Client ID & Secret for an App Access Token (Bearer).
fn fetch_token(
    client_id: &str,
    client_secret: &str,
    net: &mut Net,
    store: &Store,
) -> Result<(String, i64), String> {
    let body = format!(
        "client_id={}&client_secret={}&grant_type=client_credentials",
        form_encode(client_id.trim()),
        form_encode(client_secret.trim())
    );
    match net.post_form(IGDB, store, TOKEN_URL, &body, MOST_BYTES) {
        Ok(Answer::Body(bytes, _)) => {
            let val: Value =
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid Twitch JSON: {e}"))?;
            let token = val
                .get("access_token")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Twitch response did not contain an access token".to_owned())?
                .to_owned();
            let expires_in = val.get("expires_in").and_then(Value::as_i64).unwrap_or(3600);
            Ok((token, net::now_secs() + expires_in))
        }
        Ok(Answer::Unauthorized(_) | Answer::Missing) => {
            Err("Invalid Twitch Client ID or Client Secret".into())
        }
        Ok(Answer::Same) => Err("Unexpected 304 from Twitch OAuth".into()),
        Err(Later::Off) => Err("Online lookups are turned off".into()),
        Err(Later::Waiting) => {
            Err("Could not reach id.twitch.tv (network error or rate limit)".into())
        }
    }
}

/// Ensures `creds` holds a fresh IGDB Bearer token, writing `credentials.toml` when renewed.
fn ensure_token(
    creds: &mut Credentials,
    data: &Path,
    net: &mut Net,
    store: &Store,
    force: bool,
) -> Result<(), String> {
    if !creds.has_igdb() {
        return Err("IGDB Client ID and Client Secret are not configured".into());
    }
    if !force && creds.igdb_token_valid(net::now_secs()) {
        return Ok(());
    }
    let (token, expires_at) =
        fetch_token(&creds.igdb_client_id, &creds.igdb_client_secret, net, store)?;
    creds.igdb_token = token;
    creds.igdb_expires_at = expires_at;
    let _ = creds.write(data);
    Ok(())
}

/// Runs an Apicalypse query against `api.igdb.com/v4/games`, auto-refreshing token once on 401.
fn query_games(
    query: &str,
    creds: &mut Credentials,
    data: &Path,
    net: &mut Net,
    store: &Store,
) -> Result<Vec<Value>, String> {
    ensure_token(creds, data, net, store, false)?;
    for attempt in 0..2 {
        match net.post_igdb(
            store,
            GAMES_URL,
            &creds.igdb_client_id,
            &creds.igdb_token,
            query,
            MOST_BYTES,
        ) {
            Ok(Answer::Body(bytes, _)) => {
                let val: Value = serde_json::from_slice(&bytes)
                    .map_err(|e| format!("Invalid IGDB JSON: {e}"))?;
                return Ok(val.as_array().cloned().unwrap_or_default());
            }
            Ok(Answer::Unauthorized(_)) if attempt == 0 => {
                ensure_token(creds, data, net, store, true)?;
            }
            Ok(Answer::Unauthorized(code)) => {
                return Err(format!("IGDB rejected credentials (HTTP {code})"));
            }
            Ok(Answer::Missing | Answer::Same) => return Ok(Vec::new()),
            Err(Later::Off) => return Err("Online lookups are turned off".into()),
            Err(Later::Waiting) => {
                return Err("IGDB rate-limited or unreachable; try again shortly".into());
            }
        }
    }
    Err("IGDB authentication failed".into())
}

/// **Tests IGDB credentials live**: exchanges Client ID + Secret for a Twitch Bearer token, runs a
/// 1-row IGDB v4 query, saves the credentials & token on success, and returns a human status line.
///
/// # Errors
/// Returns a clear error string describing what failed.
pub fn test_connection(
    client_id: &str,
    client_secret: &str,
    data: &Path,
    net: &mut Net,
    store: &Store,
) -> Result<(String, Credentials), String> {
    if client_id.trim().is_empty() || client_secret.trim().is_empty() {
        return Err("Enter both Twitch Client ID and Client Secret first".into());
    }
    let existing = Credentials::read(data);
    let mut creds = Credentials {
        igdb_client_id: client_id.trim().to_owned(),
        igdb_client_secret: client_secret.trim().to_owned(),
        igdb_token: String::new(),
        igdb_expires_at: 0,
        steamgriddb_api_key: existing.steamgriddb_api_key,
    };
    ensure_token(&mut creds, data, net, store, true)?;
    let rows = query_games("fields id,name; limit 1;", &mut creds, data, net, store)?;
    if rows.is_empty() {
        return Err("IGDB returned an empty response".into());
    }
    creds.write(data).map_err(|e| format!("Connected, but failed to save credentials: {e}"))?;
    let days = ((creds.igdb_expires_at - net::now_secs()).max(0)) / 86_400;
    Ok((format!("Connected to IGDB (token valid for ~{days} days)"), creds))
}

/// Interactive search against IGDB for one system and query string.
///
/// # Errors
/// Returns an error string when auth or network fails.
pub fn search(
    folder: &str,
    disc: bool,
    query: &str,
    creds: &mut Credentials,
    data: &Path,
    net: &mut Net,
    store: &Store,
) -> Result<Vec<Candidate>, String> {
    // What is prefilled can be both names of a game that has two.
    let clean = bare(query).split(" ~ ").next().unwrap_or_default().trim();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    let escaped = escape_apicalypse(clean);
    let plats = platform_ids(folder, disc);
    let ap = if plats.is_empty() {
        format!("search \"{escaped}\"; {FIELDS} limit 15;")
    } else {
        let list = plats.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        format!("search \"{escaped}\"; {FIELDS} where platforms = ({list}); limit 15;")
    };
    let mut rows = query_games(&ap, creds, data, net, store)?;
    // If platform-scoped search returned nothing, retry unscoped so obscure variants can still be picked.
    if rows.is_empty() && !plats.is_empty() {
        let fallback = format!("search \"{escaped}\"; {FIELDS} limit 15;");
        rows = query_games(&fallback, creds, data, net, store)?;
    }
    let clean_norm = normalize_search_title(clean);
    rows.sort_by_key(|a| std::cmp::Reverse(score_candidate(a, &clean_norm)));
    Ok(rows.iter().filter_map(candidate).collect())
}

/// Looks up one game on IGDB: exact ID via Hasheous first, then platform-scoped name search.
///
/// # Errors
/// [`Later`]: offline, unconfigured, or temporarily rate-limited/unreachable.
pub fn look_up(
    game: &Game,
    known: &[Record],
    creds: &mut Credentials,
    data: &Path,
    ask: &mut Ask<'_>,
) -> Result<Option<Found>, Later> {
    if !creds.has_igdb() {
        return Err(Later::Off);
    }
    // 1. Exact ID lookup when Hasheous (or an earlier record) already mapped an IGDB id.
    if let Some(id) = known.iter().find_map(|r| r.ids.get("igdb"))
        && id.chars().all(|c| c.is_ascii_digit())
    {
        let q = format!("{FIELDS} where id = {id}; limit 1;");
        if let Ok(rows) = query_games(&q, creds, data, ask.net, ask.store)
            && let Some(rec) = rows.first().and_then(|v| record(v, How::SharedId))
        {
            return Ok(Some((rec, 0)));
        }
    }
    // 2. Platform-scoped name search, preferring an exact normalized title match.
    let first = game.first();
    let folder = SYSTEMS[first.system].folder;
    let names = candidate_names(game, known);
    let plats = platform_ids(folder, first.disc);
    let plat_clause = if plats.is_empty() {
        String::new()
    } else {
        let list = plats.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        format!(" where platforms = ({list});")
    };
    for name in names.iter().take(3) {
        let cleaned = normalize_search_title(name);
        let escaped = escape_apicalypse(&cleaned);
        let q = format!("search \"{escaped}\"; {FIELDS}{plat_clause} limit 10;");
        let rows = match query_games(&q, creds, data, ask.net, ask.store) {
            Ok(rows) => rows,
            Err(_) => return Err(Later::Waiting),
        };
        if let Some(best) = pick_best(&rows, &cleaned)
            && let Some(rec) = record(best, How::Name)
        {
            return Ok(Some((rec, 0)));
        }
        // Switch 2 editions and backward-compatible Switch titles may only carry platform 130 on
        // IGDB; allow a Switch fallback when the normalized title is an exact match.
        if folder == crate::identify::NX2_FOLDER {
            let sw = format!("search \"{escaped}\"; {FIELDS} where platforms = (130); limit 10;");
            let rows = match query_games(&sw, creds, data, ask.net, ask.store) {
                Ok(rows) => rows,
                Err(_) => return Err(Later::Waiting),
            };
            if let Some(best) = pick_best(&rows, &cleaned)
                && score_candidate(best, &cleaned) >= 10_000
                && let Some(rec) = record(best, How::Name)
            {
                return Ok(Some((rec, 0)));
            }
        }
    }
    Ok(None)
}

/// Builds deduplicated search names for IGDB name-matching, including internal container labels
/// (such as Switch 2 NACP titles) alongside catalog titles and cleaned filenames.
fn candidate_names(game: &Game, known: &[Record]) -> Vec<String> {
    let first = game.first();
    let mut names: Vec<String> = Vec::new();
    names.extend(game.title().map(|t| t.name.to_owned()));
    if first.folder() == crate::identify::NX2_FOLDER {
        names.extend(first.identity.label.clone());
    }
    names.extend(known.iter().filter_map(|r| r.titles.get("en").cloned()));
    names.push(first.name.clone());
    if first.folder() != crate::identify::NX2_FOLDER {
        names.extend(first.identity.label.clone());
    }
    super::regvault::each_name(&mut names);
    names
}

/// Turns No-Intro trailing articles (`Legend of Zelda, The`) into natural search titles
/// (`The Legend of Zelda`) so IGDB search ranks the canonical game first.
fn normalize_search_title(name: &str) -> String {
    let base = bare(name).trim();
    for article in [", The", ", A", ", An"] {
        if let Some(prefix) = base.strip_suffix(article) {
            return format!("{} {}", &article[2..], prefix.trim());
        }
    }
    if let Some((head, tail)) = base.split_once(", The - ") {
        return format!("The {head} - {tail}");
    }
    base.to_owned()
}

fn score_candidate(g: &Value, wanted: &str) -> i64 {
    let target = strip_article(&plain(wanted));
    let name = g.get("name").and_then(Value::as_str).unwrap_or_default();
    let cand = strip_article(&plain(name));
    let mut score: i64 = 0;
    if !target.is_empty() && cand == target {
        score += 10_000;
    } else if !target.is_empty() && (cand.starts_with(&target) || target.starts_with(&cand)) {
        score += 2_000;
    }
    // Prefer original main games (game_type == 0, no version_parent) over mods/hacks/editions.
    let is_main = g.get("game_type").and_then(Value::as_u64).unwrap_or(0) == 0;
    let has_parent = g.get("version_parent").is_some_and(|v| !v.is_null());
    if is_main && !has_parent {
        score += 1_500;
    } else if !is_main {
        score -= 3_000;
    }
    let ratings =
        g.get("total_rating_count").and_then(Value::as_u64).unwrap_or(0).min(1_000) as i64;
    score + ratings
}

fn pick_best<'a>(rows: &'a [Value], wanted: &str) -> Option<&'a Value> {
    rows.iter().max_by_key(|g| score_candidate(g, wanted))
}

fn strip_article(s: &str) -> String {
    s.strip_prefix("the ").unwrap_or(s).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn igdb_game_json_parses_into_unified_record() {
        let json: Value = serde_json::from_str(
            r#"{
                "id": 1074,
                "name": "Super Mario 64",
                "summary": "Mario explores Princess Peach's castle.",
                "first_release_date": 835488000,
                "url": "https://www.igdb.com/games/super-mario-64",
                "genres": [{"name": "Platform"}, {"name": "Adventure"}],
                "involved_companies": [
                    {"developer": true, "publisher": false, "company": {"name": "Nintendo EAD"}},
                    {"developer": false, "publisher": true, "company": {"name": "Nintendo"}}
                ],
                "cover": {"image_id": "co7210"},
                "screenshots": [{"image_id": "sc1234"}],
                "artworks": [{"image_id": "ar5678"}],
                "multiplayer_modes": [{"offlinemax": 1}]
            }"#,
        )
        .expect("json");
        let rec = record(&json, How::SharedId).expect("record");
        assert_eq!(rec.provider, "igdb");
        assert_eq!(rec.key, "1074");
        assert_eq!(rec.titles["en"], "Super Mario 64");
        assert_eq!(rec.year, Some(1996));
        assert_eq!(rec.developer.as_deref(), Some("Nintendo EAD"));
        assert_eq!(rec.publisher.as_deref(), Some("Nintendo"));
        assert_eq!(rec.genres, ["Platform", "Adventure"]);
        assert_eq!(rec.players, Some(1));
        assert_eq!(rec.pictures.len(), 3);
        assert_eq!(rec.pictures[0].kind, Kind::BoxFront);
        assert_eq!(
            rec.pictures[0].url,
            "https://images.igdb.com/igdb/image/upload/t_cover_big/co7210.jpg"
        );
    }

    #[test]
    fn trailing_articles_normalize_for_search() {
        assert_eq!(normalize_search_title("Legend of Zelda, The"), "The Legend of Zelda");
        assert_eq!(
            normalize_search_title("Legend of Zelda, The - Ocarina of Time"),
            "The Legend of Zelda - Ocarina of Time"
        );
    }

    #[test]
    fn unix_year_handles_classic_console_dates() {
        assert_eq!(unix_year(835_488_000), Some(1996));
        assert_eq!(unix_year(504_921_600), Some(1986));
    }

    #[test]
    fn switch2_and_atari_platforms_map_for_igdb() {
        assert_eq!(platform_ids("nx2", false), &[508]);
        assert_eq!(platform_ids("switch2", false), &[508]);
        assert_eq!(platform_ids("atari2600", false), &[59, 60, 66]);
    }
}
