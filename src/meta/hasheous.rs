//! **Hasheous** (`hasheous.org`): which dump a hash is, from the DAT files of No-Intro, Redump,
//! TOSEC and others: its name, regions, year and publisher, and the ids that other catalogs give
//! the game. It is asked only about a cartridge that emuforge's lists do not know, once for each,
//! and its answer is kept. Its name then finds the game in the next provider.
//!
//! **Its terms:** keep its limits and never get around them, and credit what it passes on from
//! others to their source, with a link. Only its own signatures and the others' ids are kept here;
//! no metadata of others is passed on.

use std::collections::BTreeMap;

use serde_json::Value;

use super::net::{Answer, HASHEOUS, Later};
use super::record::{Credit, How, Record};
use super::regvault::plain_text;
use super::{Ask, Found, Game, Provider};

/// Its API.
const API: &str = "https://hasheous.org/api/v1/Lookup/ByHash";

/// The largest answer that is read.
const MOST_BYTES: u64 = 1 << 20;

/// Hasheous.
#[derive(Default)]
pub struct Hasheous;

/// **A record of what Hasheous said of a hash.**
pub fn record(value: &Value) -> Option<Record> {
    let id = match value.get("id")? {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => return None,
    };
    let signature = value.get("signature");
    let game = signature.and_then(|s| s.get("game"));
    let rom = signature.and_then(|s| s.get("rom"));
    let text = |from: Option<&Value>, name: &str| {
        from.and_then(|v| v.get(name))
            .and_then(Value::as_str)
            .map(plain_text)
            .filter(|t| !t.is_empty())
    };
    let source = text(rom, "signatureSource").unwrap_or_else(|| "DAT files".into());
    let mut record = Record {
        provider: "hasheous".into(),
        key: id,
        how: How::Hash,
        credit: Credit {
            name: "Hasheous".into(),
            link: "https://hasheous.org".into(),
            terms: format!("signatures from {source}"),
        },
        year: text(game, "year").and_then(|y| y.parse().ok()),
        publisher: text(game, "publisher"),
        ..Record::default()
    };
    if let Some(name) = text(Some(value), "name").or_else(|| text(game, "name")) {
        record.titles.insert("en".into(), name);
    }
    let countries: Vec<String> = game
        .and_then(|g| g.get("countries"))
        .and_then(Value::as_object)
        .map(|c| c.values().filter_map(Value::as_str).map(plain_text).collect())
        .unwrap_or_default();
    if !countries.is_empty() {
        record.region = Some(countries.join(", "));
    }
    let mut ids = BTreeMap::new();
    for link in value.get("metadata").and_then(Value::as_array).into_iter().flatten() {
        let mapped = link.get("status").and_then(Value::as_str) == Some("Mapped");
        let source = link.get("source").and_then(Value::as_str);
        let id = link.get("id").and_then(Value::as_str).filter(|id| !id.is_empty());
        if let (true, Some(source), Some(id)) = (mapped, source, id) {
            ids.insert(source.to_lowercase(), id.to_owned());
        }
    }
    record.ids = ids;
    Some(record)
}

impl Provider for Hasheous {
    fn name(&self) -> &'static str {
        "hasheous"
    }

    /// A cartridge with standard hashes that our lists do not know.
    fn wants(&self, game: &Game, _known: &[Record]) -> bool {
        let first = game.first();
        !first.disc
            && first.folder() != crate::identify::NX2_FOLDER
            && !first.md5s().is_empty()
            && game.title().is_none()
            && !super::arcade::is_arcade(game)
    }

    fn look_up(
        &mut self,
        game: &Game,
        _known: &[Record],
        ask: &mut Ask<'_>,
    ) -> Result<Option<Found>, Later> {
        for md5 in game.first().md5s() {
            let url = format!("{API}/md5/{md5}");
            if let Answer::Body(body, _) =
                ask.net.get(HASHEOUS, ask.store, &url, None, MOST_BYTES)?
            {
                let value: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                if let Some(record) = record(&value) {
                    return Ok(Some((record, 0)));
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_hasheous_says_is_a_record() {
        let value: Value = serde_json::from_str(
            r#"{"id": 671240, "name": "Metroid",
                "signature": {"game": {"countries": {"US": "United States"}, "year": "1986",
                                       "publisher": "Nintendo", "name": "Metroid"},
                              "rom": {"name": "Metroid (USA).nes", "signatureSource": "libretro"}},
                "metadata": [{"source": "IGDB", "status": "Mapped", "id": "1234"},
                             {"source": "GOG", "status": "NotMapped", "id": ""}]}"#,
        )
        .expect("JSON");
        let record = record(&value).expect("a record");
        assert_eq!(record.key, "671240");
        assert_eq!(record.titles["en"], "Metroid");
        assert_eq!((record.year, record.region.as_deref()), (Some(1986), Some("United States")));
        assert_eq!(record.ids.get("igdb").map(String::as_str), Some("1234"));
        assert_eq!(record.ids.len(), 1);
        assert_eq!(record.credit.terms, "signatures from libretro");
    }
}
