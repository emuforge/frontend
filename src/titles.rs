//! **The titles that emuforge knows**, offline: each lab's `games.tsv`, built into the app, by our
//! own id of a game (forge-sweep's `games.rs` has the format). They are the releases that the
//! emulators are tested with, so a game that is in them has our results on the site.
//!
//! The Xbox has no list here: its discs say their own names, and its database is by title id.

use std::collections::HashMap;
use std::sync::OnceLock;

/// A title, as a lab's list has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Title {
    /// The title's id in the emulator's compatibility database.
    pub id: &'static str,
    /// What tells this release of it from others.
    pub release: &'static str,
    /// Its name.
    pub name: &'static str,
    /// Its publisher, or nothing.
    pub publisher: &'static str,
    /// Whether its pictures may be shown. A title for adults has none.
    pub pictures: bool,
}

/// Each system's list, by the system's folder.
const LISTS: [(&str, &str); 4] = [
    ("nes", include_str!("../../nesemu/apps/nesemu-lab/games.tsv")),
    ("snes", include_str!("../../snesemu/apps/snesemu-lab/games.tsv")),
    ("md", include_str!("../../mdemu/apps/mdemu-lab/games.tsv")),
    ("n64", include_str!("../../n64emu/apps/n64emu-lab/games.tsv")),
];

type Lists = HashMap<&'static str, HashMap<&'static str, Title>>;

/// The title of the game with this id, in a system's list.
pub fn find(system: &str, id: &str) -> Option<Title> {
    static ALL: OnceLock<Lists> = OnceLock::new();
    let all =
        ALL.get_or_init(|| LISTS.iter().map(|&(system, text)| (system, read(text))).collect());
    all.get(system)?.get(id).copied()
}

/// How many titles a system's list has.
pub fn count(system: &str) -> usize {
    LISTS.iter().find(|(s, _)| *s == system).map_or(0, |(_, text)| read(text).len())
}

fn read(text: &'static str) -> HashMap<&'static str, Title> {
    text.lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let key = fields.next()?;
            let (id, release, name) = (fields.next()?, fields.next()?, fields.next()?);
            let publisher = fields.next().unwrap_or("");
            let _aliases = fields.next();
            let pictures = fields.next() != Some("no-pictures");
            Some((key, Title { id, release, name, publisher, pictures }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_with_its_fields() {
        let list = read(
            "# a comment\nabc\tsome-game\tusa-abc\tSome Game\tMaker\t\t\nxyz\tadult\tjapan-xyz\tAdult\t\t\tno-pictures\n",
        );
        let game = list["abc"];
        assert_eq!(
            (game.id, game.release, game.name, game.publisher),
            ("some-game", "usa-abc", "Some Game", "Maker")
        );
        assert!(game.pictures);
        assert!(!list["xyz"].pictures);
    }

    #[test]
    fn the_built_in_lists_are_read() {
        assert!(count("nes") > 1000);
        assert!(count("md") > 1000);
        assert_eq!(count("xbox"), 0);
    }
}
