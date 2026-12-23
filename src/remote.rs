//! **A game of a library that is on a server**, as the server lists it and as a front end shows
//! it: one format for the server, the browser and the app.

use forge_menu::SLOTS;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::SYSTEMS;
use crate::identify::{ARCADE_FOLDER, Identity};
use crate::library::Entry;
use crate::titles;

/// Where the library has the games of a server: no folder of this computer.
const ROOT: &str = "/server";

/// A game's file on a server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RemoteGame {
    /// What the server knows the file by.
    pub id: String,
    /// Its system's folder.
    pub system: String,
    /// The file's name.
    pub file: String,
    /// Its size, in bytes.
    pub size: u64,
    /// When it last changed, in seconds since 1970.
    pub modified: i64,
    /// What it is, once the server found that out. Its hashes stay on the server.
    pub game: Option<Identity>,
    /// Why the server could not find that out.
    pub failed: Option<String>,
    /// How many times this person played it.
    pub plays: u32,
    /// When they last did, in seconds since 1970.
    pub played: Option<i64>,
}

impl RemoteGame {
    /// The entry of a server's library, as it is listed for a person.
    pub fn of(id: String, entry: &Entry, plays: u32, played: Option<i64>) -> Self {
        Self {
            id,
            system: SYSTEMS[entry.system].folder.into(),
            file: entry.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            size: entry.size,
            modified: entry.modified,
            game: entry.identity.as_ref().map(|game| Identity {
                file: None,
                data: None,
                ..game.clone()
            }),
            failed: entry.failed.clone(),
            plays,
            played,
        }
    }

    /// It in a front end's library. `None`: this front end does not have its system.
    pub fn entry(&self) -> Option<Entry> {
        let system = crate::system(&self.system)?;
        Some(Entry {
            system,
            path: self.path(),
            size: self.size,
            modified: self.modified,
            title: self.game.as_ref().and_then(|game| titles::find(&self.system, &game.id)),
            id_kind: if self.game.is_some() {
                crate::library::IdKind::Hash
            } else {
                crate::library::IdKind::None
            },
            identity: self.game.clone(),
            failed: self.failed.clone(),
            plays: self.plays,
            played: self.played,
        })
    }

    /// The path that a front end's library has it by. It is no file.
    pub fn path(&self) -> PathBuf {
        Path::new(ROOT).join(&self.id).join(&self.file)
    }
}

/// **The sets that an arcade set can need**: those of the same parent. A clone's ZIP often has only
/// the chips that differ, and the core looks for the others in the ZIPs beside it.
pub fn sets_beside<'a>(games: &'a [RemoteGame], game: &RemoteGame) -> Vec<&'a RemoteGame> {
    let Some(what) = game.game.as_ref().filter(|_| game.system == ARCADE_FOLDER) else {
        return Vec::new();
    };
    let mut beside: Vec<&RemoteGame> = (games.iter())
        .filter(|other| other.system == game.system && other.file != game.file)
        .filter(|other| other.game.as_ref().is_some_and(|its| its.id == what.id))
        .collect();
    beside.sort_by(|a, b| a.file.cmp(&b.file));
    beside.dedup_by(|a, b| a.file == b.file);
    beside
}

/// A save of a person's on a server.
///
/// Of a game's own save (what its battery, its memory card or its disk keeps) there is one **in
/// use**, which every device plays on with. The others are kept, and can be taken into use again.
/// Savestates are each their own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Save {
    /// Its number.
    pub id: i64,
    /// `battery`, `memcard`, `files` or `state`.
    pub kind: String,
    /// What its maker says of it.
    pub note: String,
    /// Its size, in bytes.
    pub size: u64,
    /// Its SHA-256.
    pub sha256: String,
    /// When it was last written, in seconds since 1970.
    pub at: i64,
    /// The device that wrote it, as a person knows it.
    pub device: String,
    /// The core that wrote it, and its build, where that is known.
    pub core: String,
    /// See `core`.
    pub build: String,
    /// Whether it is the one in use.
    pub in_use: bool,
    /// Whether there is a picture of it.
    pub picture: bool,
}

impl Save {
    /// Whether it is a savestate, of which there can be many.
    pub fn is_state(&self) -> bool {
        self.kind == "state"
    }

    /// The slot that a savestate is in. One without is kept beside them.
    pub fn slot(&self) -> Option<usize> {
        self.is_state().then(|| slot_of(&self.note)).flatten()
    }
}

/// The note of the savestate in a slot.
pub fn slot_note(slot: usize) -> String {
    format!("slot-{slot}")
}

/// The slot that a savestate's note says.
pub fn slot_of(note: &str) -> Option<usize> {
    (0..SLOTS).find(|&slot| note == slot_note(slot))
}

/// A game, or a memory card, that a person has saves of on a server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedGame {
    /// The server's id of a file of it, if it is still there.
    pub file: Option<String>,
    /// Its system's folder.
    pub system: String,
    /// Its name.
    pub name: String,
    /// Its saves, the last one first.
    pub saves: Vec<Save>,
}

/// The server's id of the file that the library has by this path, if it is one of a server's.
pub fn id_of(path: &Path) -> Option<&str> {
    match path.strip_prefix(ROOT).ok()?.components().next()? {
        Component::Normal(id) => id.to_str(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identify::Hashes;

    #[test]
    fn an_arcade_set_comes_with_those_of_its_parent() {
        let set = |id: &str, system: &str, file: &str, parent: &str| RemoteGame {
            id: id.into(),
            system: system.into(),
            file: file.into(),
            game: Some(Identity { id: parent.into(), ..Default::default() }),
            ..Default::default()
        };
        let games = [
            set("1", "arcade", "puckman.zip", "p"),
            set("2", "arcade", "pacman.zip", "p"),
            set("3", "arcade", "digdug.zip", "d"),
            set("4", "nes", "a.zip", "p"),
            set("5", "arcade", "mspacman.zip", "p"),
            set("6", "arcade", "puckman.zip", "p"),
        ];
        let files = |at: usize| -> Vec<&str> {
            sets_beside(&games, &games[at]).iter().map(|g| g.file.as_str()).collect()
        };
        assert_eq!(files(1), ["mspacman.zip", "puckman.zip"]);
        assert!(files(2).is_empty() && files(3).is_empty());
    }

    #[test]
    fn a_game_is_the_same_on_both_sides() {
        let nes = crate::system("nes").expect("the NES");
        let known = include_str!("../assets/titles/nes.tsv")
            .lines()
            .find(|line| !line.starts_with('#') && !line.trim().is_empty())
            .and_then(|line| line.split('\t').next())
            .expect("a title");
        let there = Entry {
            system: nes,
            path: "/srv/roms/nes/A Game (USA) (Rev 1).nes".into(),
            size: 40976,
            modified: 12,
            identity: Some(Identity {
                id: known.into(),
                file: Some(Hashes::of(b"x")),
                region: Some("USA".into()),
                ..Identity::default()
            }),
            id_kind: crate::library::IdKind::Hash,
            failed: None,
            title: titles::find("nes", known),
            plays: 0,
            played: None,
        };
        let row = RemoteGame::of("f1".into(), &there, 3, Some(99));
        let text = serde_json::to_string(&row).expect("JSON");
        assert!(!text.contains("/srv/") && !text.contains("md5"), "{text}");
        let row: RemoteGame = serde_json::from_str(&text).expect("what was written");
        let here = row.entry().expect("an entry");
        assert_eq!((here.name(), here.tags()), (there.name(), there.tags()));
        assert_eq!(here.title, there.title);
        assert_eq!((here.plays, here.played), (3, Some(99)));
        assert_eq!(id_of(&here.path), Some("f1"));
        assert_eq!(id_of(Path::new("/home/me/a.nes")), None);
    }

    #[test]
    fn a_system_that_is_not_here_is_left_out() {
        assert!(RemoteGame { system: "unknown".into(), ..RemoteGame::default() }.entry().is_none());
    }
}
