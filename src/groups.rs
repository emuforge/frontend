//! **One entry for each game**, with its versions in it: the releases for each region, its
//! revisions and the other dumps of it. A game in emuforge's lists is grouped by its title's id;
//! another by its system and its name, made plain; and versions whose names differ by region
//! ("Super Mario - Yoshi Island" and "Super Mario World 2 - Yoshi's Island") by a provider's group
//! of a game's versions, where a sure match gave one ([`group_by`], [`crate::meta`]).
//!
//! The version that is played unless the player chooses is the one they played last, or else
//! the first of these: one for the whole world, the USA, Europe, Japan, any other, or the
//! regions in the order that the player chose (`crate::settings`); and among those, a sold game
//! before a prototype, a demo or a hack, and a first disc before the others.

use std::collections::HashMap;

use crate::library::Entry;

/// A game, with its versions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// Its system, by its place in `SYSTEMS`.
    pub system: usize,
    /// Its versions, by their places in the library, the one to play first.
    pub versions: Vec<usize>,
    /// Its name, made plain, for a search.
    pub plain: String,
}

impl Group {
    /// The version that is played unless the player chooses.
    pub fn chosen(&self) -> usize {
        self.versions[0]
    }
}

/// A name, made plain: lower case, ASCII letters and digits, and single spaces.
pub fn plain(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars().map(fold) {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with(' ') && !out.is_empty() && c != '\'' {
            out.push(' ');
        }
    }
    out.trim_end().to_owned()
}

/// A letter without its accent, where it has one.
fn fold(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        c => c,
    }
}

/// Whether a plain name has every word of a search, each at the start of one of its words.
pub fn matches(plain_name: &str, search: &str) -> bool {
    if search.trim().is_empty() {
        return true;
    }
    let query = plain(search);
    matches_plain(plain_name, &query)
}

/// Like [`matches`], taking an already-normalized [`plain`] search query so callers scanning a
/// large library normalize the query once instead of once per game.
pub fn matches_plain(plain_name: &str, plain_search: &str) -> bool {
    if plain_search.is_empty() {
        return true;
    }
    plain_search.split(' ').filter(|w| !w.is_empty()).all(|wanted| {
        plain_name.split(' ').any(|word| word.starts_with(wanted))
            // "mario 3" finds "super mario bros 3", and "smb" does not need to.
            || (wanted.len() > 3 && plain_name.contains(wanted))
    })
}

/// The usual order of regions, for a player who chose none.
pub const USUAL_REGIONS: [&str; 4] = ["world", "usa", "europe", "japan"];

/// How much a version is wanted first: less is more. Its region is the best of those that it
/// has, by their place in `regions`; a region that is not there comes after them.
fn rank(entry: &Entry, regions: &[impl AsRef<str>]) -> (u8, usize, usize, u32) {
    let tags = entry.tags().to_lowercase();
    let region = tags
        .split([',', '(', ')'])
        .filter_map(|tag| regions.iter().position(|r| r.as_ref() == tag.trim()))
        .min()
        .unwrap_or(regions.len());
    // An arcade set that names no region is the usual one ("Pac-Man (Midway)").
    let region = if entry.is_arcade() && region == regions.len() && !tags.contains("japan") {
        regions.iter().position(|r| r.as_ref() == "world").unwrap_or(region)
    } else {
        region
    };
    let odd =
        ["beta", "proto", "demo", "sample", "pirate", "hack", "program", "aftermarket", "bootleg"];
    let kind = u8::from(odd.iter().any(|word| tags.contains(word)));
    let disc = crate::library::disc_of(&tags)
        .and_then(|(disc, _)| disc.split_whitespace().next()?.parse().ok())
        .unwrap_or(0);
    (kind, region, tags.len(), disc)
}

/// **The games of a library**, in its order, each with its versions. Two versions are one game
/// when they have the same title in emuforge's lists, or the same name, from the list or from
/// their files (a version that is not in the lists has only its file's).
pub fn group(games: &[Entry]) -> Vec<Group> {
    group_by(games, &USUAL_REGIONS)
}

/// The same, with the regions in the player's order ([`crate::settings::Settings::regions`]).
pub fn group_by(games: &[Entry], regions: &[impl AsRef<str>]) -> Vec<Group> {
    group_with(games, regions, |_| None)
}

/// The same, and two versions are one game too when `joined` gives them the same group: a
/// provider's group of a game's versions ([`crate::meta`]).
pub fn group_with(
    games: &[Entry],
    regions: &[impl AsRef<str>],
    joined: impl Fn(&Entry) -> Option<String>,
) -> Vec<Group> {
    // Each version joins the first one that it shares a key with.
    let mut parent: Vec<usize> = (0..games.len()).collect();
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while parent[at] != at {
            parent[at] = parent[parent[at]];
            at = parent[at];
        }
        at
    }
    let mut first: HashMap<(usize, &'static str, String), usize> = HashMap::new();
    for (at, entry) in games.iter().enumerate() {
        let sub_id = entry.subsystem().id;
        let mut keys = vec![format!("name:{}", plain(&entry.name()))];
        let (file, _) = crate::library::file_name_parts(&entry.path);
        if !file.is_empty() {
            keys.push(format!("name:{}", plain(&file)));
        }
        if let Some(title) = entry.title {
            keys.push(format!("id:{}", title.id));
        }
        // An arcade set's id is its parent's, so its clones are the same game.
        if entry.is_arcade()
            && let Some(identity) = &entry.identity
        {
            keys.push(format!("set:{}", identity.id));
        }
        if let Some(group) = joined(entry) {
            keys.push(format!("group:{group}"));
        }
        for key in keys {
            match first.get(&(entry.system, sub_id, key.clone())) {
                Some(&other) => {
                    let (a, b) = (root(&mut parent, at), root(&mut parent, other));
                    // The earlier one stays the root, so the groups keep the library's order.
                    parent[a.max(b)] = a.min(b);
                }
                None => {
                    first.insert((entry.system, sub_id, key), at);
                }
            }
        }
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut of_root: HashMap<usize, usize> = HashMap::new();
    for at in 0..games.len() {
        let top = root(&mut parent, at);
        match of_root.get(&top) {
            Some(&group) => groups[group].versions.push(at),
            None => {
                of_root.insert(top, groups.len());
                let plain = plain(&games[top].name());
                groups.push(Group { system: games[top].system, versions: vec![at], plain });
            }
        }
    }
    for group in &mut groups {
        group.versions.sort_by_key(|&at| {
            let entry = &games[at];
            // The one played last comes first.
            (std::cmp::Reverse(entry.played.unwrap_or(0)), rank(entry, regions), entry.path.clone())
        });
    }
    groups
}

/// How well a plain name answers a search: less is better. A name that starts with it comes
/// first, then one that has it as it was typed, then one that has all of its words.
pub fn closeness(plain_name: &str, search: &str) -> u8 {
    closeness_plain(plain_name, &plain(search))
}

/// Like [`closeness`], taking an already-normalized [`plain`] search query.
pub fn closeness_plain(plain_name: &str, plain_search: &str) -> u8 {
    if plain_name.starts_with(plain_search) {
        0
    } else if plain_name.contains(plain_search) {
        1
    } else {
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn entry(system: usize, file: &str, played: Option<i64>) -> Entry {
        Entry {
            system,
            path: PathBuf::from(file),
            size: 0,
            modified: 0,
            identity: None,
            id_kind: crate::library::IdKind::None,
            failed: None,
            title: None,
            plays: u32::from(played.is_some()),
            played,
        }
    }

    #[test]
    fn names_are_made_plain() {
        assert_eq!(plain("Pokémon - Blue Version!"), "pokemon blue version");
        assert_eq!(plain("Mario's Time Machine"), "marios time machine");
    }

    #[test]
    fn a_search_finds_words_by_their_starts() {
        assert!(matches("super mario bros 3", "mario 3"));
        assert!(matches("super mario bros 3", "SUPER mar"));
        assert!(!matches("super mario bros 3", "zelda"));
        assert!(matches("the legend of zelda", "legend zel"));
        assert!(matches("anything", ""));
        assert!(
            closeness("super mario world", "super mar")
                < closeness("marvel super heroes", "super mar")
        );
    }

    #[test]
    fn versions_are_one_game_and_the_usual_one_comes_first() {
        let games = [
            entry(0, "Game (Japan).nes", None),
            entry(0, "Game (USA).nes", None),
            entry(0, "Game (USA) (Beta).nes", None),
            entry(1, "Game (USA).sfc", None),
            entry(0, "Other (Europe).nes", None),
        ];
        let groups = group(&games);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].versions, vec![1, 0, 2]);
        assert_eq!(groups[1].versions, vec![3]);
        // A version that is in the lists has the list's name, and still joins the others.
        let mut games = games.to_vec();
        games.push(entry(0, "Game (Europe).nes", None));
        assert_eq!(group(&games)[0].versions.len(), 4);
        games[0].played = Some(100);
        assert_eq!(group(&games)[0].chosen(), 0, "the one played last");
    }

    #[test]
    fn the_player_s_order_of_regions_chooses_the_usual_version() {
        let games = [
            entry(0, "Game (USA).nes", None),
            entry(0, "Game (Japan).nes", None),
            entry(0, "Game (USA, Europe).nes", None),
        ];
        assert_eq!(group(&games)[0].chosen(), 0);
        assert_eq!(group_by(&games, &["japan", "usa"])[0].chosen(), 1);
        assert_eq!(group_by(&games, &["europe"])[0].chosen(), 2, "one of its regions");
    }

    #[test]
    fn a_game_starts_with_its_first_disc_and_goes_on_with_the_last_one_played() {
        // A server's files have paths that say nothing of their order.
        let mut games = [
            entry(0, "a/Game (USA) (Disc 3).nes", None),
            entry(0, "b/Game (USA) (Disc 1).nes", None),
            entry(0, "c/Game (USA) (Disc 2).nes", None),
        ];
        assert_eq!(group(&games)[0].versions, vec![1, 2, 0]);
        games[2].played = Some(100);
        assert_eq!(group(&games)[0].chosen(), 2);
    }

    #[test]
    fn a_providers_group_joins_names_that_differ_by_region() {
        let games = [
            entry(1, "Super Mario - Yoshi Island (Japan).sfc", None),
            entry(1, "Super Mario World 2 - Yoshi's Island (USA).sfc", None),
            entry(1, "Yoshi's Safari (USA).sfc", None),
        ];
        assert_eq!(group(&games).len(), 3);
        // The provider has both Yoshi's Islands in one group, and Yoshi's Safari in none.
        let joined = |e: &Entry| {
            (!e.tags().is_empty() && e.name().contains("Island")).then(|| "c553".into())
        };
        let groups = group_with(&games, &USUAL_REGIONS, joined);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].versions, vec![1, 0], "the USA's first");
    }

    #[test]
    fn games_on_different_subsystems_stay_in_separate_groups() {
        let atari = crate::system("atari2600").expect("atari2600");
        let gb = crate::system("gb").expect("gb");
        let games = [
            entry(atari, "/roms/atari2600/Pac-Man (USA).a26", None),
            entry(atari, "/roms/atari5200/Pac-Man (USA).a52", None),
            entry(atari, "/roms/atari5200/Pac-Man (Europe).a52", None),
            entry(atari, "/roms/atari7800/Pac-Man (USA).a78", None),
            entry(gb, "/roms/gb/Aladdin (USA).gb", None),
            entry(gb, "/roms/gbc/Aladdin (USA).gbc", None),
        ];
        let groups = group(&games);
        assert_eq!(groups.len(), 5, "each subsystem keeps its own group, while 5200 regions merge");
        assert_eq!(groups[1].versions, vec![1, 2]);
    }
}
