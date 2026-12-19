//! **Arcade Database** (`adb.arcadeitalia.net`, by motoschifo), the provider of arcade games:
//! their history, year, maker, genre and players, and pictures of the flyer, the marquee, the
//! cabinet, the title screen and the game.
//!
//! - A game is asked for by its **set name** ([`crate::identify::set_name`]), which is its key
//!   there too, so a match is exact. A clone that it does not know is asked for by no other name.
//! - **Its terms:** no key, one connection at a time, one set in each request, and its source,
//!   authors and copyrights named. The history is Arcade History's, whose copyright line has to
//!   be shown with it, so it is the end of the description.
//! - Nothing of it is in this repository: its tests have a made-up game.

use std::collections::HashSet;
use std::sync::OnceLock;

use serde_json::Value;

use super::net::{ARCADE, Answer, Later, Net};
use super::record::{Candidate, Credit, How, Kind, Picture, Record};
use super::regvault::plain_text;
use super::store::Store;
use super::{Ask, Found, Game};
use crate::SYSTEMS;
use crate::identify::{ARCADE_FOLDER, NEOGEO_FOLDER, neogeo_set_named, set_id};

/// The provider's name, in the table of matches.
pub const NAME: &str = "arcadedb";

/// Its site, which has its API and its pictures.
pub const SITE: &str = "https://adb.arcadeitalia.net";

/// The largest answer that is read.
const MOST_BYTES: u64 = 1 << 20;

/// Whether a game is an arcade game, which this provider is asked about first: a cartridge of the
/// Neo Geo is one too.
pub fn is_arcade(game: &Game) -> bool {
    let first = game.first();
    match SYSTEMS[first.system].folder {
        ARCADE_FOLDER => true,
        NEOGEO_FOLDER => !first.disc && first.set.is_some(),
        _ => false,
    }
}

/// Whether the pictures of the set with this id are never shown: it is, or could be, for adults.
pub fn no_pictures(id: &str) -> bool {
    static IDS: OnceLock<HashSet<String>> = OnceLock::new();
    IDS.get_or_init(|| {
        include_str!("../../assets/titles/arcade-no-pictures.txt")
            .lines()
            .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
            .map(|name| set_id(name.trim()))
            .collect()
    })
    .contains(id)
}

/// Whether `name` can be a set's name, so that nothing else is ever sent as one.
fn is_set_name(name: &str) -> bool {
    (1..=24).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// What a game's history says of the game itself: without its first lines, which only repeat its
/// name, year and maker, and without the parts after it ("- TECHNICAL -", "- TRIVIA -").
fn story(history: &str) -> String {
    let heading = |line: &str| {
        line.len() > 4
            && line.starts_with("- ")
            && line.ends_with(" -")
            && !line.bytes().any(|b| b.is_ascii_lowercase())
    };
    let lines: Vec<&str> =
        history.lines().map(str::trim).take_while(|line| !heading(line)).collect();
    let mut rest = &lines[..];
    let skip_blank = |rest: &mut &[&str]| {
        while rest.first().is_some_and(|line| line.is_empty()) {
            *rest = &rest[1..];
        }
    };
    skip_blank(&mut rest);
    if rest.first().is_some_and(|line| line.contains(" published ") && line.ends_with(" ago:")) {
        rest = &rest[1..];
        skip_blank(&mut rest);
        if rest.first().is_some_and(|line| line.contains("(c) ")) {
            rest = &rest[1..];
        }
    }
    plain_text(&rest.join(" "))
}

/// **A record of its game**, in the one format.
pub fn record(game: &Value, how: How) -> Option<Record> {
    let text = |name: &str| {
        game.get(name).and_then(Value::as_str).map(plain_text).filter(|t| !t.is_empty())
    };
    let key = text("game_name")?;
    let link = format!("{SITE}/?mame={key}");
    let mut record = Record {
        provider: NAME.into(),
        key,
        how,
        credit: Credit {
            name: "Arcade Database by motoschifo".into(),
            link: link.clone(),
            terms: text("history_copyright_short").unwrap_or_default(),
        },
        link: Some(link),
        // A year that is not sure ("19??") is none.
        year: text("year").and_then(|y| y.parse().ok()),
        players: game
            .get("players")
            .and_then(Value::as_u64)
            .and_then(|p| u8::try_from(p).ok())
            .filter(|&p| p > 0),
        publisher: text("manufacturer"),
        // "Namco (Midway license)" is Namco's.
        developer: text("manufacturer").map(|m| super::regvault::bare(&m).to_owned()),
        ..Record::default()
    };
    if let Some(title) = text("short_title").or_else(|| text("title")) {
        record.titles.insert("en".into(), title);
    }
    let story = game.get("history").and_then(Value::as_str).map(story).unwrap_or_default();
    if !story.is_empty() {
        let end = text("history_copyright_short").map(|c| format!(" {c}")).unwrap_or_default();
        record.descriptions.insert("en".into(), format!("{story}{end}"));
    }
    for genre in text("genre").unwrap_or_default().split(" / ") {
        if !genre.is_empty() {
            record.genres.push(genre.to_owned());
        }
    }
    for (kind, field) in [
        (Kind::BoxFront, "url_image_flyer"),
        (Kind::Marquee, "url_image_marquee"),
        (Kind::Cabinet, "url_image_cabinet"),
        (Kind::TitleScreen, "url_image_title"),
        (Kind::Screenshot, "url_image_ingame"),
    ] {
        // Only its own pictures. A game without one has an empty address.
        if let Some(url) = game.get(field).and_then(Value::as_str)
            && url.starts_with(&format!("{SITE}/"))
        {
            record.pictures.push(Picture { kind, url: url.to_owned() });
        }
    }
    Some(record)
}

/// Asks for the set with this name.
fn by_set(name: &str, how: How, net: &mut Net, store: &Store) -> Result<Option<Record>, Later> {
    if !is_set_name(name) {
        return Ok(None);
    }
    let url = format!("{SITE}/service_scraper.php?ajax=query_mame&lang=en&game_name={name}");
    match net.get(ARCADE, store, &url, None, MOST_BYTES)? {
        Answer::Body(body, _) => {
            let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let games = value.get("result").and_then(Value::as_array);
            Ok(games.and_then(|games| games.first()).and_then(|game| record(game, how)))
        }
        _ => Ok(None),
    }
}

/// **What it knows of a game**: of the version that is played, or else of another one.
///
/// # Errors
/// [`Later`]: it could not be asked now.
pub fn look_up(game: &Game, ask: &mut Ask<'_>) -> Result<Option<Found>, Later> {
    let mut tried: Vec<&str> = Vec::new();
    for (at, version) in game.versions.iter().enumerate() {
        let Some(name) = version.set.as_deref() else { continue };
        if tried.contains(&name) {
            continue;
        }
        // Of a disc, it is the cartridge with the same name.
        let how = if version.disc { How::Name } else { How::SharedId };
        if let Some(record) = by_set(name, how, ask.net, ask.store)? {
            return Ok(Some((record, at)));
        }
        tried.push(name);
        if tried.len() >= super::regvault::VERSIONS {
            break;
        }
    }
    Ok(None)
}

/// For the search of a player: the set that they typed the name of, or else the game's own.
///
/// # Errors
/// It could not be asked, in words.
pub fn search(
    game: &Game,
    query: &str,
    net: &mut Net,
    store: &Store,
) -> Result<Vec<Candidate>, String> {
    let own = game.first().set.clone().unwrap_or_default();
    let typed = query.trim().to_ascii_lowercase();
    // A Neo Geo's game is found by its name as well.
    let neogeo = SYSTEMS[game.first().system].folder == NEOGEO_FOLDER;
    let named = neogeo.then(|| neogeo_set_named(query)).flatten().unwrap_or_default().to_owned();
    let mut found = Vec::new();
    for name in [typed, named, own] {
        if found.iter().any(|c: &Candidate| c.key == name) {
            continue;
        }
        match by_set(&name, How::Player, net, store) {
            Ok(Some(record)) => found.push(candidate(record)),
            Ok(None) => {}
            Err(Later::Off) => return Err("Online lookups are turned off".into()),
            Err(Later::Waiting) => return Err("Arcade Italia cannot be reached now".into()),
        }
    }
    Ok(found)
}

fn candidate(record: Record) -> Candidate {
    let maker = record.publisher.clone().unwrap_or_default();
    Candidate {
        provider: NAME.into(),
        key: record.key.clone(),
        system_key: ARCADE_FOLDER.into(),
        title: record.titles.get("en").cloned().unwrap_or_else(|| record.key.clone()),
        year: record.year,
        subtitle: format!("{maker}  -  {}  -  Arcade Italia", record.key),
        record: Some(record),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HISTORY: &str = "Arcade Video game published 40 years ago:\r\n\r\nTest Game (c) 1986 Maker.\r\n\r\nA ship flies.\r\n\r\nIt lands.\r\n\r\n- TECHNICAL -\r\n\r\nA board.\r\n";

    fn game() -> Value {
        serde_json::json!({
            "game_name": "testgame", "title": "Test Game (World)", "short_title": "Test Game",
            "manufacturer": "Maker (Seller license)", "year": "1986", "players": 2,
            "genre": "Shooter / Gallery", "history": HISTORY,
            "history_copyright_short": "(C) example.com",
            "url_image_flyer": format!("{SITE}/media/mame/machines/testgame/flyer"),
            "url_image_marquee": "",
            "url_image_title": "https://elsewhere.invalid/title",
        })
    }

    #[test]
    fn a_game_is_a_record_with_its_copyright() {
        let record = record(&game(), How::SharedId).expect("a record");
        assert_eq!(
            (record.key.as_str(), record.year, record.players),
            ("testgame", Some(1986), Some(2))
        );
        assert_eq!(record.titles["en"], "Test Game");
        assert_eq!(record.descriptions["en"], "A ship flies. It lands. (C) example.com");
        assert_eq!(record.developer.as_deref(), Some("Maker"));
        assert_eq!(record.publisher.as_deref(), Some("Maker (Seller license)"));
        assert_eq!(record.genres, ["Shooter", "Gallery"]);
        // One without an address, and one of another site, are left out.
        assert_eq!(record.pictures.iter().map(|p| p.kind).collect::<Vec<_>>(), [Kind::BoxFront]);
    }

    #[test]
    fn a_year_that_is_not_sure_is_none() {
        let mut game = game();
        game["year"] = "19??".into();
        assert_eq!(record(&game, How::SharedId).expect("a record").year, None);
    }

    #[test]
    fn a_story_without_the_usual_first_lines_is_kept() {
        assert_eq!(story("A game.\n\n- TRIVIA -\n\nMore."), "A game.");
        assert_eq!(story(""), "");
    }

    #[test]
    fn only_a_set_name_is_ever_sent() {
        assert!(is_set_name("1942") && is_set_name("sf2ce"));
        assert!(!is_set_name("") && !is_set_name("a&b=c") && !is_set_name("Street Fighter II"));
    }

    #[test]
    fn a_set_for_adults_and_its_clones_have_no_pictures() {
        assert!(no_pictures(&set_id("fantasia")));
        assert!(!no_pictures(&set_id("galaga")));
    }
}
