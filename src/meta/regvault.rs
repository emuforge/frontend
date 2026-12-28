//! **regvault** (`regvault.org`), the default provider of what is shown: descriptions in several
//! languages, box art and screenshots, the year, developer, publisher, genres and players, and
//! its group of a game's versions (`game_group`).
//!
//! - A cartridge is asked for by the MD5 of its file, then of its data without a header; a game's
//!   other versions are tried too, up to [`VERSIONS`]. A record that one of them gives is the
//!   game's (by its data, or by another version).
//! - What no hash finds, and every disc, is looked for by its name in its system, which is the
//!   least sure: only a name that is the same, made plain, is taken.
//!
//! **Its terms:** personal, non-commercial use; nothing of it is mirrored, republished or put in
//! this repository; its API allows 1,000 requests a day for each address, so the app asks for at
//! most [`super::net::REGVAULT`]'s; descriptions credit "REG-Vault" with a link.

use serde_json::Value;

use super::net::{Answer, Later, Net, REGVAULT};
use super::record::{Candidate, Credit, How, Kind, Picture, Record};
use super::store::Store;
use super::{Ask, Found, Game, Provider};
use crate::SYSTEMS;
use crate::groups::plain;

/// Its API, and its pictures.
pub const API: &str = "https://api.regvault.org";

/// The most versions of a game whose hashes are tried.
pub const VERSIONS: usize = 3;

/// The largest answer that is read.
const MOST_BYTES: u64 = 1 << 20;

/// The languages whose names and descriptions are kept.
const LANGUAGES: [&str; 13] =
    ["en", "fr", "es", "pt", "de", "it", "ja", "zh", "ko", "ru", "pl", "hi", "th"];

/// regvault.
#[derive(Default)]
pub struct RegVault;

/// regvault's systems for one of ours: a Mega Drive folder has cartridges of the Mega Drive and
/// the 32X, and Mega CD discs.
pub fn systems_for(folder: &str, disc: bool, is_32x: bool, in_list: bool) -> Vec<&'static str> {
    match folder {
        "nes" => vec!["nes"],
        "snes" => vec!["snes"],
        "n64" => vec!["n64"],
        "xbox" => vec!["xbox"],
        "psx" => vec!["psx"],
        "ps2" => vec!["ps2"],
        "dc" | "dreamcast" => vec!["dreamcast"],
        "gc" | "gamecube" => vec!["gamecube"],
        // Switch 2 is not on REG-Vault and uses IGDB name-matching.
        "nx2" => Vec::new(),
        "sg1000" => vec!["sg1000"],
        "sms" => vec!["mastersystem", "gamegear"],
        "gg" | "gamegear" => vec!["gamegear"],
        "gb" => vec!["gb", "gbc"],
        "gba" => vec!["gba"],
        "ds" | "nds" => vec!["nds"],
        "pce" | "pcengine" => vec!["pcengine"],
        // It has none of the Neo Geo's.
        "ng" | "neogeo" => Vec::new(),
        "ngp" => vec!["ngpc", "ngp"],
        "lynx" => vec!["lynx"],
        "ws" | "wonderswan" => vec!["wonderswan", "wonderswancolor"],
        "cv" | "colecovision" => vec!["colecovision"],
        "a2600" | "atari2600" => vec!["atari2600"],
        "iv" | "intellivision" => vec!["intellivision"],
        "od" | "odyssey2" => vec!["odyssey2"],
        "vex" | "vectrex" => vec!["vectrex"],
        "md" if disc => vec!["segacd"],
        "md" if is_32x => vec!["sega32x"],
        "md" if in_list => vec!["megadrive"],
        "md" => vec!["megadrive", "sega32x"],
        _ => Vec::new(),
    }
}

fn systems(game: &Game) -> Vec<&'static str> {
    let first = game.first();
    systems_for(
        SYSTEMS[first.system].folder,
        first.disc,
        game.title().is_some_and(|t| t.name.ends_with("(32X)")),
        game.title().is_some(),
    )
}

/// The credit that its terms ask for.
fn credit() -> Credit {
    Credit {
        name: "REG-Vault".into(),
        link: "https://regvault.org".into(),
        terms: "personal, non-commercial use".into(),
    }
}

/// Text from a provider, as plain text: no control characters, and single spaces.
pub fn plain_text(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// A name without what is in brackets at its end ("Knuckles' Chaotix (32X)").
pub(crate) fn bare(name: &str) -> &str {
    let mut name = name.trim();
    while name.ends_with(')')
        && let Some(open) = name.rfind('(')
    {
        name = name[..open].trim_end();
    }
    name
}

/// **A record of regvault's game**, in the one format.
pub fn record(system: &str, game: &Value, how: How) -> Option<Record> {
    let key = game.get("rom_hash")?.as_str()?.to_owned();
    let text = |name: &str| {
        game.get(name).and_then(Value::as_str).map(plain_text).filter(|t| !t.is_empty())
    };
    let mut record = Record {
        provider: "regvault".into(),
        key: key.clone(),
        how,
        confidence: game.get("confidence").and_then(Value::as_f64).unwrap_or(0.0) as f32,
        credit: credit(),
        year: game.get("year").and_then(Value::as_u64).and_then(|y| u16::try_from(y).ok()),
        publisher: text("publisher"),
        developer: text("developer"),
        players: game.get("players_max").and_then(Value::as_u64).and_then(|p| u8::try_from(p).ok()),
        group: text("game_group"),
        ..Record::default()
    };
    for language in LANGUAGES {
        if let Some(title) = text(&format!("title_{language}")) {
            record.titles.insert(language.into(), title);
        }
        if let Some(description) = text(&format!("description_{language}")) {
            record.descriptions.insert(language.into(), description);
        }
    }
    for genre in game.get("genre").and_then(Value::as_array).into_iter().flatten() {
        for genre in genre.as_str().unwrap_or_default().split(',') {
            let genre = plain_text(genre);
            if !genre.is_empty() && !record.genres.contains(&genre) {
                record.genres.push(genre);
            }
        }
    }
    let slug = text("canonical_slug").or_else(|| text("slug"));
    let link = match slug {
        Some(slug) => format!("https://regvault.org/game/{system}/{slug}"),
        None => "https://regvault.org".into(),
    };
    // Its credit links to the game's page.
    record.credit.link.clone_from(&link);
    record.link = Some(link);
    if let Some(assets) = game.get("assets") {
        let mut add = |kind: Kind, path: Option<&str>| {
            // Only its own pictures, by a path on its own host.
            if let Some(path) = path.filter(|p| p.starts_with('/') && !p.starts_with("//")) {
                record.pictures.push(Picture { kind, url: format!("{API}{path}") });
            }
        };
        add(Kind::BoxFront, assets.get("box_front").and_then(Value::as_str));
        for shot in assets.get("screenshots").and_then(Value::as_array).into_iter().flatten() {
            add(Kind::Screenshot, shot.as_str());
        }
        add(Kind::Fanart, assets.get("fanart").and_then(Value::as_str));
        add(Kind::Wheel, assets.get("wheel").and_then(Value::as_str));
        add(Kind::Logo, assets.get("clearlogo").and_then(Value::as_str));
        add(Kind::Bezel, assets.get("bezel").and_then(Value::as_str));
    }
    Some(record)
}

/// Percent-encodes a query's value.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// What a name is looked for by: its start, before a subtitle, so that "Super Mario World 2 -
/// Yoshi's Island" finds "Super Mario World 2: Yoshi's Island".
fn search_words(name: &str) -> String {
    let name = bare(name);
    let end =
        [" - ", ": ", " ("].iter().filter_map(|cut| name.find(cut)).min().unwrap_or(name.len());
    name[..end].trim().to_owned()
}

/// The names in a name: a disc's file has both of a game that has two ("A ~ B").
pub(crate) fn each_name(names: &mut Vec<String>) {
    *names = (names.iter())
        .flat_map(|name| {
            bare(name).split(" ~ ").map(|name| name.trim().to_owned()).collect::<Vec<_>>()
        })
        .filter(|name| !name.is_empty())
        .collect();
    let mut seen = Vec::new();
    names.retain(|name| {
        let name = plain(name);
        let new = !seen.contains(&name);
        seen.push(name);
        new
    });
}

/// A name, made plain, with "The" and the like where they are and without them.
fn same_name(a: &str, b: &str) -> bool {
    let strip = |name: &str| {
        let plain = plain(bare(name));
        let plain = plain.strip_prefix("the ").unwrap_or(&plain);
        plain.strip_suffix(" the").unwrap_or(plain).to_owned()
    };
    !a.is_empty() && strip(a) == strip(b)
}

impl RegVault {
    /// Asks for a game by its hash; its record, or nothing.
    fn by_hash(
        &self,
        system: &str,
        hash: &str,
        how: How,
        ask: &mut Ask<'_>,
    ) -> Result<Option<Record>, Later> {
        let url = format!("{API}/api/v1/game/{system}/{hash}");
        match ask.net.get(REGVAULT, ask.store, &url, None, MOST_BYTES)? {
            Answer::Body(body, _) => {
                let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                Ok(record(system, &value, how))
            }
            _ => Ok(None),
        }
    }

    /// Looks for a game by its name in a system; the record of the one that has the same name.
    fn by_name(
        &self,
        system: &str,
        name: &str,
        ask: &mut Ask<'_>,
    ) -> Result<Option<Record>, Later> {
        let words = search_words(name);
        if words.is_empty() {
            return Ok(None);
        }
        let url =
            format!("{API}/api/v1/browse?system={system}&q={}&page=1&limit=20", encode(&words));
        let Answer::Body(body, _) = ask.net.get(REGVAULT, ask.store, &url, None, MOST_BYTES)?
        else {
            return Ok(None);
        };
        let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let games = value.get("games").and_then(Value::as_array).cloned().unwrap_or_default();
        let same = games.iter().find(|game| {
            ["title_en", "title_fr"].iter().any(|field| {
                game.get(field).and_then(Value::as_str).is_some_and(|t| same_name(t, name))
            })
        });
        let Some(hash) = same.and_then(|g| g.get("rom_hash")).and_then(Value::as_str) else {
            return Ok(None);
        };
        self.by_hash(system, hash, How::Name, ask)
    }

    /// Interactive search on REG-Vault for the re-search picker.
    ///
    /// # Errors
    /// Returns a human error if offline, rate-limited, or network failed.
    pub fn search(
        folder: &str,
        disc: bool,
        query: &str,
        net: &mut Net,
        store: &Store,
    ) -> Result<Vec<Candidate>, String> {
        let words = bare(query).trim();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let sys_list = systems_for(folder, disc, false, false);
        let Some(&system) = sys_list.first() else {
            return Ok(Vec::new());
        };
        let url =
            format!("{API}/api/v1/browse?system={system}&q={}&page=1&limit=20", encode(words));
        let body = match net.get(REGVAULT, store, &url, None, MOST_BYTES) {
            Ok(Answer::Body(body, _)) => body,
            Ok(_) => return Ok(Vec::new()),
            Err(Later::Off) => return Err("Online lookups are turned off".into()),
            Err(Later::Waiting) => {
                return Err("REG-Vault daily limit (1,000 calls/day) reached or unreachable".into());
            }
        };
        let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let games = value.get("games").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut out = Vec::new();
        for g in games {
            let Some(hash) = g.get("rom_hash").and_then(Value::as_str) else { continue };
            let title = g
                .get("title_en")
                .or_else(|| g.get("title_fr"))
                .and_then(Value::as_str)
                .map(plain_text)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| hash.to_owned());
            let year = g.get("year").and_then(Value::as_u64).and_then(|y| u16::try_from(y).ok());
            let mut parts: Vec<String> = Vec::new();
            if let Some(dev) =
                g.get("developer").and_then(Value::as_str).map(plain_text).filter(|s| !s.is_empty())
            {
                parts.push(dev);
            } else if let Some(pub_) =
                g.get("publisher").and_then(Value::as_str).map(plain_text).filter(|s| !s.is_empty())
            {
                parts.push(pub_);
            }
            parts.push(system.to_owned());
            out.push(Candidate {
                provider: "regvault".into(),
                key: hash.to_owned(),
                system_key: system.to_owned(),
                title,
                year,
                subtitle: parts.join("  -  "),
                record: None,
            });
        }
        Ok(out)
    }

    /// Fetches a full REG-Vault record for a candidate selected by the user.
    ///
    /// # Errors
    /// Returns a human error if rate-limited or unreachable.
    pub fn fetch_candidate(
        system: &str,
        key: &str,
        net: &mut Net,
        store: &Store,
    ) -> Result<Option<Record>, String> {
        let mut ask = Ask { net, store };
        match Self.by_hash(system, key, How::Player, &mut ask) {
            Ok(rec) => Ok(rec),
            Err(Later::Off) => Err("Online lookups are turned off".into()),
            Err(Later::Waiting) => Err("REG-Vault daily limit reached or unreachable".into()),
        }
    }
}

impl Provider for RegVault {
    fn name(&self) -> &'static str {
        "regvault"
    }

    fn look_up(
        &mut self,
        game: &Game,
        known: &[Record],
        ask: &mut Ask<'_>,
    ) -> Result<Option<Found>, Later> {
        let systems = systems(game);
        for system in &systems {
            for (at, version) in game.versions.iter().enumerate().take(VERSIONS) {
                if version.disc {
                    continue;
                }
                for md5 in version.md5s() {
                    if let Some(record) = self.by_hash(system, md5, How::Hash, ask)? {
                        return Ok(Some((record, at)));
                    }
                }
            }
        }
        // The name: our list's, a provider's (Hasheous has the dump's), the disc's or the file's.
        let first = game.first();
        let mut names: Vec<String> = Vec::new();
        names.extend(game.title().map(|t| t.name.to_owned()));
        names.extend(known.iter().filter_map(|r| r.titles.get("en").cloned()));
        names.push(first.name.clone());
        names.extend(first.identity.label.clone().filter(|_| first.disc));
        each_name(&mut names);
        let Some(system) = systems.first() else { return Ok(None) };
        for name in names.iter().take(3) {
            if let Some(record) = self.by_name(system, name, ask)? {
                return Ok(Some((record, 0)));
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_of_regvault_is_a_record() {
        let game: Value = serde_json::from_str(
            r#"{"rom_hash": "397d10e475266ad28144a5fa6ec3c466", "system": "nes",
                "game_group": "b67c", "title_en": "Metroid", "title_ja": null,
                "description_en": "Words of  a test\nonly.", "genre": ["Action Adventure,Sci-Fi"],
                "year": 1986, "publisher": null, "developer": "Nintendo", "players_max": null,
                "confidence": 0.5, "canonical_slug": "metroid",
                "assets": {"box_front": "/assets/images/nes/397d/box_front.png",
                           "screenshots": ["/assets/images/nes/397d/screenshot_01.png"],
                           "fanart": "https://elsewhere.example/x.jpg", "bezel": null}}"#,
        )
        .expect("JSON");
        let record = record("nes", &game, How::Hash).expect("a record");
        assert_eq!(record.titles["en"], "Metroid");
        assert!(!record.titles.contains_key("ja"));
        assert_eq!(record.descriptions["en"], "Words of a test only.");
        assert_eq!(record.genres, ["Action Adventure", "Sci-Fi"]);
        assert_eq!((record.year, record.publisher.as_deref()), (Some(1986), None));
        assert_eq!(record.group.as_deref(), Some("b67c"));
        assert_eq!(record.link.as_deref(), Some("https://regvault.org/game/nes/metroid"));
        assert_eq!(record.pictures.len(), 2, "only pictures on its own host");
        assert_eq!(record.pictures[0].url, format!("{API}/assets/images/nes/397d/box_front.png"));
        assert!((record.sureness() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn names_are_looked_for_by_their_start_and_taken_only_when_the_same() {
        assert_eq!(search_words("Super Mario World 2 - Yoshi's Island"), "Super Mario World 2");
        assert_eq!(search_words("Knuckles' Chaotix (32X)"), "Knuckles' Chaotix");
        assert!(same_name(
            "Super Mario World 2: Yoshi's Island",
            "Super Mario World 2 - Yoshi's Island"
        ));
        assert!(same_name("Legend of Zelda, The", "The Legend of Zelda"));
        assert!(!same_name("Yoshi's Cookie", "Yoshi's Safari"));
        assert_eq!(encode("Yoshi's Island"), "Yoshi%27s%20Island");
    }
}
