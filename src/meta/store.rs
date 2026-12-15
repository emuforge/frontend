//! **What the providers said, kept for good**, in the library's SQLite file, in tables of their
//! own (`meta_`): each record, the table of matches (which record is of which game, and how that
//! was found), the player's own changes, the pictures that were fetched, the hub's lists, and how
//! many requests each service got each day.
//!
//! A game is known here by its system's folder and our own id of it (`Identity::id`).

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use super::record::{How, Record};

/// How long an answer that a provider knows nothing of a game is kept before it is asked again,
/// in days: catalogs grow.
pub const ASK_AGAIN: i64 = 30;

/// A match in the table: a provider's record of a game, or that it has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    /// The provider.
    pub provider: String,
    /// Its key, or nothing when it knows nothing of the game.
    pub key: Option<String>,
    /// How it was made.
    pub how: How,
    /// When, in days since 1970.
    pub day: i64,
}

/// What a picture's address gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fetched {
    /// Its small copy, in the folder of pictures.
    File(String),
    /// It could not be had or read, and why.
    Failed(String),
}

/// The store.
pub struct Store {
    db: Connection,
}

fn how_text(how: How) -> &'static str {
    match how {
        How::Player => "player",
        How::Hash => "hash",
        How::Variant => "variant",
        How::SharedId => "shared-id",
        How::Name => "name",
    }
}

fn how_of(text: &str) -> How {
    match text {
        "player" => How::Player,
        "hash" => How::Hash,
        "variant" => How::Variant,
        "shared-id" => How::SharedId,
        _ => How::Name,
    }
}

impl Store {
    /// The store in the library's file.
    ///
    /// # Errors
    /// The file cannot be opened.
    pub fn open(file: &Path) -> Result<Self, String> {
        let db = Connection::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
        Self::with(db)
    }

    /// A store only in memory: for tests.
    ///
    /// # Errors
    /// SQLite cannot make it.
    pub fn in_memory() -> Result<Self, String> {
        Self::with(Connection::open_in_memory().map_err(|e| e.to_string())?)
    }

    fn with(db: Connection) -> Result<Self, String> {
        db.busy_timeout(std::time::Duration::from_secs(5)).map_err(|e| e.to_string())?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS meta_records (
                 provider TEXT NOT NULL, key TEXT NOT NULL, record TEXT NOT NULL,
                 day INTEGER NOT NULL, PRIMARY KEY (provider, key));
             CREATE TABLE IF NOT EXISTS meta_matches (
                 system TEXT NOT NULL, game TEXT NOT NULL, provider TEXT NOT NULL, key TEXT,
                 how TEXT NOT NULL, grp TEXT, day INTEGER NOT NULL,
                 PRIMARY KEY (system, game, provider));
             CREATE INDEX IF NOT EXISTS idx_meta_matches_grp
                 ON meta_matches(grp) WHERE grp IS NOT NULL;
             CREATE TABLE IF NOT EXISTS meta_player (
                 system TEXT NOT NULL, game TEXT NOT NULL, field TEXT NOT NULL, value TEXT NOT NULL,
                 PRIMARY KEY (system, game, field));
             CREATE TABLE IF NOT EXISTS meta_requests (
                 service TEXT NOT NULL, day INTEGER NOT NULL, count INTEGER NOT NULL,
                 PRIMARY KEY (service, day));
             CREATE TABLE IF NOT EXISTS meta_pictures (
                 url TEXT PRIMARY KEY, file TEXT, failed TEXT, day INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS meta_lists (
                 name TEXT PRIMARY KEY, etag TEXT, body BLOB NOT NULL, day INTEGER NOT NULL);",
        )
        .map_err(|e| e.to_string())?;
        Ok(Self { db })
    }

    /// How many requests a service got on a day.
    pub fn requests(&self, service: &str, day: i64) -> u32 {
        self.db
            .query_row(
                "SELECT count FROM meta_requests WHERE service = ?1 AND day = ?2",
                params![service, day],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or(0)
    }

    /// Counts a request to a service on a day.
    pub fn count(&self, service: &str, day: i64) {
        let counted = self.db.execute(
            "INSERT INTO meta_requests (service, day, count) VALUES (?1, ?2, 1)
             ON CONFLICT(service, day) DO UPDATE SET count = count + 1",
            params![service, day],
        );
        if let Err(e) = counted {
            log::warn!(target: "meta", "cannot count a request: {e}");
        }
    }

    /// Every service's requests, by day: for the log and for tests.
    pub fn all_requests(&self) -> Vec<(String, i64, u32)> {
        let Ok(mut query) =
            self.db.prepare("SELECT service, day, count FROM meta_requests ORDER BY day, service")
        else {
            return Vec::new();
        };
        query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// A provider's record, by its key.
    pub fn record(&self, provider: &str, key: &str) -> Option<Record> {
        let text: String = self
            .db
            .query_row(
                "SELECT record FROM meta_records WHERE provider = ?1 AND key = ?2",
                params![provider, key],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        serde_json::from_str(&text).ok()
    }

    /// Keeps a record.
    pub fn keep_record(&self, record: &Record, day: i64) {
        let Ok(text) = serde_json::to_string(record) else { return };
        let kept = self.db.execute(
            "INSERT OR REPLACE INTO meta_records (provider, key, record, day) VALUES (?1, ?2, ?3, ?4)",
            params![record.provider, record.key, text, day],
        );
        if let Err(e) = kept {
            log::warn!(target: "meta", "cannot keep a record: {e}");
        }
    }

    /// The matches of a game.
    pub fn matches(&self, system: &str, game: &str) -> Vec<Match> {
        let Ok(mut query) = self.db.prepare_cached(
            "SELECT provider, key, how, day FROM meta_matches WHERE system = ?1 AND game = ?2",
        ) else {
            return Vec::new();
        };
        query
            .query_map(params![system, game], |row| {
                Ok(Match {
                    provider: row.get(0)?,
                    key: row.get(1)?,
                    how: how_of(&row.get::<_, String>(2)?),
                    day: row.get(3)?,
                })
            })
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// Keeps a match, with the provider's group of the game's versions when the match is sure.
    pub fn keep_match(&self, system: &str, game: &str, found: &Match, group: Option<&str>) {
        let kept = self.db.execute(
            "INSERT OR REPLACE INTO meta_matches (system, game, provider, key, how, grp, day)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![system, game, found.provider, found.key, how_text(found.how), group, found.day],
        );
        if let Err(e) = kept {
            log::warn!(target: "meta", "cannot keep a match: {e}");
        }
    }

    /// Every game that a provider's group joins to others: its system, our id, and the group.
    pub fn groups(&self) -> Vec<(String, String, String)> {
        let Ok(mut query) =
            self.db.prepare("SELECT system, game, grp FROM meta_matches WHERE grp IS NOT NULL")
        else {
            return Vec::new();
        };
        query
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// **The player's own changes to a game**, as a record that wins over every other.
    pub fn player(&self, system: &str, game: &str) -> Option<Record> {
        let mut query = self
            .db
            .prepare_cached("SELECT field, value FROM meta_player WHERE system = ?1 AND game = ?2")
            .ok()?;
        let fields: Vec<(String, String)> = query
            .query_map(params![system, game], |row| Ok((row.get(0)?, row.get(1)?)))
            .ok()?
            .flatten()
            .collect();
        if fields.is_empty() {
            return None;
        }
        let mut record = Record {
            provider: "player".into(),
            key: game.into(),
            how: How::Player,
            ..Record::default()
        };
        for (field, value) in fields {
            match field.as_str() {
                "title" => drop(record.titles.insert("en".into(), value)),
                "description" => drop(record.descriptions.insert("en".into(), value)),
                "year" => record.year = value.parse().ok(),
                "publisher" => record.publisher = Some(value),
                "developer" => record.developer = Some(value),
                "genre" => record.genres = value.split(',').map(|g| g.trim().to_owned()).collect(),
                "players" => record.players = value.parse().ok(),
                "art_grid" => record
                    .pictures
                    .push(super::record::Picture { kind: super::record::Kind::Grid, url: value }),
                "art_hero" => record
                    .pictures
                    .push(super::record::Picture { kind: super::record::Kind::Hero, url: value }),
                "art_logo" => record
                    .pictures
                    .push(super::record::Picture { kind: super::record::Kind::Logo, url: value }),
                _ => {}
            }
        }
        Some(record)
    }

    /// Keeps a change of the player's to a game (`title`, `description`, `year`, `publisher`,
    /// `developer`, `genre`, `players`), or takes it away with `None`.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn set_player(
        &self,
        system: &str,
        game: &str,
        field: &str,
        value: Option<&str>,
    ) -> Result<(), String> {
        match value {
            Some(value) => self.db.execute(
                "INSERT OR REPLACE INTO meta_player (system, game, field, value)
                 VALUES (?1, ?2, ?3, ?4)",
                params![system, game, field, value],
            ),
            None => self.db.execute(
                "DELETE FROM meta_player WHERE system = ?1 AND game = ?2 AND field = ?3",
                params![system, game, field],
            ),
        }
        .map(drop)
        .map_err(|e| e.to_string())
    }

    /// Removes all player manual edits for a game so provider metadata is shown again.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn clear_player(&self, system: &str, game: &str) -> Result<(), String> {
        self.db
            .execute(
                "DELETE FROM meta_player WHERE system = ?1 AND game = ?2",
                params![system, game],
            )
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// Removes cached provider match entries for a game (or one provider) so a manual scrape or
    /// re-search queries the provider fresh.
    pub fn clear_match(&self, system: &str, game: &str, provider: Option<&str>) {
        let res = match provider {
            Some(p) => self.db.execute(
                "DELETE FROM meta_matches WHERE system = ?1 AND game = ?2 AND provider = ?3",
                params![system, game, p],
            ),
            None => self.db.execute(
                "DELETE FROM meta_matches WHERE system = ?1 AND game = ?2",
                params![system, game],
            ),
        };
        if let Err(e) = res {
            log::warn!(target: "meta", "cannot clear match: {e}");
        }
    }

    /// What a picture's address gave, if it was fetched.
    pub fn picture(&self, url: &str) -> Option<Fetched> {
        self.db
            .query_row("SELECT file, failed FROM meta_pictures WHERE url = ?1", [url], |row| {
                let file: Option<String> = row.get(0)?;
                let failed: Option<String> = row.get(1)?;
                Ok(file
                    .map(Fetched::File)
                    .unwrap_or_else(|| Fetched::Failed(failed.unwrap_or_else(|| "nothing".into()))))
            })
            .optional()
            .ok()
            .flatten()
    }

    /// Keeps what a picture's address gave.
    pub fn keep_picture(&self, url: &str, fetched: &Fetched, day: i64) {
        let (file, failed) = match fetched {
            Fetched::File(file) => (Some(file.as_str()), None),
            Fetched::Failed(why) => (None, Some(why.as_str())),
        };
        let kept = self.db.execute(
            "INSERT OR REPLACE INTO meta_pictures (url, file, failed, day) VALUES (?1, ?2, ?3, ?4)",
            params![url, file, failed, day],
        );
        if let Err(e) = kept {
            log::warn!(target: "meta", "cannot keep a picture: {e}");
        }
    }

    /// A list that was fetched whole (the hub's): its ETag, its body, and the day it was fetched
    /// or last found the same.
    pub fn list(&self, name: &str) -> Option<(Option<String>, Vec<u8>, i64)> {
        self.db
            .query_row("SELECT etag, body, day FROM meta_lists WHERE name = ?1", [name], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()
            .ok()
            .flatten()
    }

    /// Keeps a list.
    pub fn keep_list(&self, name: &str, etag: Option<&str>, body: &[u8], day: i64) {
        let kept = self.db.execute(
            "INSERT OR REPLACE INTO meta_lists (name, etag, body, day) VALUES (?1, ?2, ?3, ?4)",
            params![name, etag, body, day],
        );
        if let Err(e) = kept {
            log::warn!(target: "meta", "cannot keep a list: {e}");
        }
    }

    /// Notes that a list was found the same on a day.
    pub fn list_seen(&self, name: &str, day: i64) {
        let _ =
            self.db.execute("UPDATE meta_lists SET day = ?2 WHERE name = ?1", params![name, day]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_matches_and_the_players_changes_are_kept() {
        let store = Store::in_memory().expect("a store");
        let record = Record {
            provider: "regvault".into(),
            key: "abc".into(),
            how: How::Hash,
            year: Some(1986),
            ..Record::default()
        };
        store.keep_record(&record, 1);
        assert_eq!(store.record("regvault", "abc"), Some(record));
        let found =
            Match { provider: "regvault".into(), key: Some("abc".into()), how: How::Hash, day: 1 };
        store.keep_match("nes", "id", &found, Some("regvault:g"));
        assert_eq!(store.matches("nes", "id"), vec![found]);
        assert_eq!(store.groups(), vec![("nes".into(), "id".into(), "regvault:g".into())]);
        assert_eq!(store.player("nes", "id"), None);
        store.set_player("nes", "id", "year", Some("1987")).expect("kept");
        let own = store.player("nes", "id").expect("the player's");
        assert_eq!((own.how, own.year), (How::Player, Some(1987)));
        store.set_player("nes", "id", "year", None).expect("taken away");
        assert_eq!(store.player("nes", "id"), None);
    }

    #[test]
    fn requests_are_counted_by_service_and_day() {
        let store = Store::in_memory().expect("a store");
        store.count("regvault", 10);
        store.count("regvault", 10);
        store.count("hub", 10);
        assert_eq!(store.requests("regvault", 10), 2);
        assert_eq!(store.requests("regvault", 11), 0);
        assert_eq!(store.all_requests().len(), 2);
    }
}
