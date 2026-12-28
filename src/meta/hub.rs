//! **The hub**: emuforge's own word on each title, from the compatibility databases. It publishes
//! one list for each emulator (forge's `api.rs`: `<emulator>/titles.json`), so the front end
//! fetches that list, once a day at most and only while games of its system are seen, asks with
//! the ETag of the one it has, and keeps it. A title is found by our id of it: a lab's `games.tsv`
//! id, or an Xbox title's id.

use std::collections::HashMap;

use serde::Deserialize;

use super::net::{self, Answer, HUB, Later};
use super::record::{Credit, How, Kind, Picture, Record, Stage};
use super::{Ask, Found, Game, Provider};
use crate::SYSTEMS;

/// The site, which has the hub's API, its pictures and the docs.
pub const SITE: &str = "https://emuforge.org";

/// The largest list that is read.
const MOST_BYTES: u64 = 16 << 20;

/// A title, as the hub lists it (forge's `api::Entry`; what is not read here is left out).
#[derive(Clone, Debug, Deserialize)]
struct Entry {
    id: String,
    name: String,
    #[serde(default)]
    publisher: String,
    stage: Option<Stage>,
    picture: Option<String>,
    /// Whether its pictures may be shown, when the hub says it.
    #[serde(default)]
    pictures: Option<bool>,
    /// When its newest run was, when the hub says it.
    #[serde(default)]
    date: Option<String>,
}

/// The hub.
#[derive(Default)]
pub struct Hub {
    /// Each emulator's titles, by id, and the day they were had.
    lists: HashMap<String, (i64, HashMap<String, Entry>)>,
}

/// The emulator of a system: its app's id.
pub fn emulator(system: usize) -> &'static str {
    SYSTEMS[system].desktop.id
}

impl Hub {
    /// An emulator's titles: the list that was kept, when it is from today; otherwise asked for
    /// again with its ETag. When the hub cannot be asked, the one that was kept is used.
    fn titles(
        &mut self,
        emulator: &str,
        ask: &mut Ask<'_>,
    ) -> Result<&HashMap<String, Entry>, Later> {
        let today = net::today();
        if self.lists.get(emulator).is_some_and(|(day, _)| *day == today) {
            return Ok(&self.lists[emulator].1);
        }
        let name = format!("hub/{emulator}");
        let kept = ask.store.list(&name);
        let body = match &kept {
            Some((_, body, day)) if *day == today => body.clone(),
            _ => {
                let url = format!("{SITE}/hub/api/v1/{emulator}/titles.json");
                let etag = kept.as_ref().and_then(|(etag, _, _)| etag.as_deref());
                match ask.net.get(HUB, ask.store, &url, etag, MOST_BYTES) {
                    Ok(Answer::Body(body, etag)) => {
                        ask.store.keep_list(&name, etag.as_deref(), &body, today);
                        body
                    }
                    Ok(Answer::Same) => {
                        ask.store.list_seen(&name, today);
                        kept.map(|(_, body, _)| body).unwrap_or_default()
                    }
                    Ok(Answer::Missing | Answer::Unauthorized(_)) => {
                        ask.store.keep_list(&name, None, b"[]", today);
                        b"[]".to_vec()
                    }
                    Err(later) => match kept {
                        Some((_, body, _)) => body,
                        None => return Err(later),
                    },
                }
            }
        };
        let entries: Vec<Entry> = serde_json::from_slice(&body).unwrap_or_else(|e| {
            log::warn!(target: "meta", "hub: {emulator}'s titles: {e}");
            Vec::new()
        });
        let titles = entries.into_iter().map(|e| (e.id.clone(), e)).collect();
        self.lists.insert(emulator.to_owned(), (today, titles));
        Ok(&self.lists[emulator].1)
    }
}

/// The record of a title that the hub lists.
fn record(emulator: &str, entry: &Entry, how: How) -> Record {
    let allowed = entry.pictures.unwrap_or(true);
    let mut record = Record {
        provider: "hub".into(),
        key: format!("{emulator}/{}", entry.id),
        how,
        credit: Credit {
            name: "emuforge".into(),
            link: format!("{SITE}/emulators/{emulator}/"),
            terms: "the compatibility database".into(),
        },
        link: Some(format!("{SITE}/emulators/{emulator}/compatibility/?game={}", entry.id)),
        stage: entry.stage,
        measured: entry.date.clone(),
        docs: Some(format!("{SITE}/emulators/{emulator}/docs/")),
        pictures_allowed: entry.pictures,
        ..Record::default()
    };
    record.titles.insert("en".into(), entry.name.clone());
    if !entry.publisher.is_empty() {
        record.publisher = Some(entry.publisher.clone());
    }
    if let Some(picture) = entry.picture.as_ref().filter(|_| allowed) {
        record.pictures.push(Picture { kind: Kind::Run, url: format!("{SITE}{picture}.webp") });
    }
    record
}

impl Provider for Hub {
    fn name(&self) -> &'static str {
        "hub"
    }

    fn look_up(
        &mut self,
        game: &Game,
        _known: &[Record],
        ask: &mut Ask<'_>,
    ) -> Result<Option<Found>, Later> {
        let system = game.first().system;
        // A title in our lists, an Xbox or Switch 2 title/program id, or a normalized title slug
        // fallback for other systems.
        let (at, id, how) = match game.versions.iter().position(|v| v.title.is_some()) {
            Some(at) => (at, game.versions[at].title.map(|t| t.id.to_owned()), How::Hash),
            None if matches!(SYSTEMS[system].folder, "xbox" | crate::identify::NX2_FOLDER) => {
                (0, Some(game.first().identity.id.clone()), How::SharedId)
            }
            None => {
                #[cfg(not(target_family = "wasm"))]
                let slug = crate::report::slugify_title(&game.first().name);
                #[cfg(target_family = "wasm")]
                let slug = String::new();
                (0, (!slug.is_empty()).then_some(slug), How::Name)
            }
        };
        let Some(id) = id else { return Ok(None) };
        let emulator = emulator(system);
        let titles = self.titles(emulator, ask)?;
        if SYSTEMS[system].folder == crate::identify::ARCADE_FOLDER {
            // It lists the arcade by its parent sets' names, which the id is made from.
            let own = &game.first().identity.id;
            let found = titles.values().find(|e| crate::identify::set_id(&e.id) == *own);
            return Ok(found.map(|entry| (record(emulator, entry, How::Hash), 0)));
        }
        Ok(titles.get(&id).map(|entry| (record(emulator, entry, how), at)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hub_entry_is_a_record_with_our_run_and_the_docs() {
        let entries: Vec<Entry> = serde_json::from_str(
            r#"[{"id": "metroid", "name": "Metroid", "stage": "in-game", "outcome": "running",
                 "broke": false, "picture": "/nesemu-compatibility/media/metroid-usa-1/0"},
                {"id": "adult", "name": "Adult", "stage": "picture", "pictures": false,
                 "date": "2026-11-30", "picture": "/x/0"}]"#,
        )
        .expect("entries");
        let metroid = record("nesemu", &entries[0], How::Hash);
        assert_eq!(metroid.stage, Some(Stage::InGame));
        assert_eq!(
            metroid.pictures[0].url,
            "https://emuforge.org/nesemu-compatibility/media/metroid-usa-1/0.webp"
        );
        assert_eq!(metroid.docs.as_deref(), Some("https://emuforge.org/emulators/nesemu/docs/"));
        let adult = record("xbemu", &entries[1], How::SharedId);
        assert!(adult.pictures.is_empty());
        assert_eq!(adult.pictures_allowed, Some(false));
        assert_eq!(adult.measured.as_deref(), Some("2026-11-30"));
    }
}
