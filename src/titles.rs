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

/// A release in a system's offline title list, pairing its canonical SHA-1 with its [`Title`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TitleRecord {
    /// Canonical data SHA-1 (the key in `games.tsv`).
    pub sha1: &'static str,
    /// The title metadata.
    pub title: Title,
}

/// Each system's list, by the system's folder (synced from each emulator's `games.tsv` via
/// `./harness sync-titles`).
const LISTS: [(&str, &str); 22] = [
    ("nes", include_str!("../assets/titles/nes.tsv")),
    ("snes", include_str!("../assets/titles/snes.tsv")),
    ("md", include_str!("../assets/titles/md.tsv")),
    ("n64", include_str!("../assets/titles/n64.tsv")),
    ("psx", include_str!("../assets/titles/psx.tsv")),
    ("dc", include_str!("../assets/titles/dc.tsv")),
    ("gb", include_str!("../assets/titles/gb.tsv")),
    ("gba", include_str!("../assets/titles/gba.tsv")),
    ("nds", include_str!("../assets/titles/nds.tsv")),
    ("sms", include_str!("../assets/titles/sms.tsv")),
    ("sg1000", include_str!("../assets/titles/sg1000.tsv")),
    ("pcengine", include_str!("../assets/titles/pcengine.tsv")),
    ("neogeo", include_str!("../assets/titles/neogeo.tsv")),
    ("ngp", include_str!("../assets/titles/ngp.tsv")),
    ("wonderswan", include_str!("../assets/titles/wonderswan.tsv")),
    ("lynx", include_str!("../assets/titles/lynx.tsv")),
    ("atari2600", include_str!("../assets/titles/atari2600.tsv")),
    ("colecovision", include_str!("../assets/titles/colecovision.tsv")),
    ("intellivision", include_str!("../assets/titles/intellivision.tsv")),
    ("odyssey2", include_str!("../assets/titles/odyssey2.tsv")),
    ("vectrex", include_str!("../assets/titles/vectrex.tsv")),
    ("arcade", include_str!("../assets/titles/arcade.tsv")),
];

struct SystemIndex {
    by_id: HashMap<&'static str, Title>,
    by_name: HashMap<String, Vec<TitleRecord>>,
    /// Deduplicated per-`title.id` entries with normalized search keys for instant manual search.
    unique: Vec<(TitleRecord, Vec<String>)>,
}

type Lists = HashMap<&'static str, SystemIndex>;

fn index() -> &'static Lists {
    static ALL: OnceLock<Lists> = OnceLock::new();
    ALL.get_or_init(|| LISTS.iter().map(|&(system, text)| (system, build_index(text))).collect())
}

/// The title of the game with this id, in a system's list.
pub fn find(system: &str, id: &str) -> Option<Title> {
    index().get(system)?.by_id.get(id).copied()
}

/// How many titles a system's list has.
pub fn count(system: &str) -> usize {
    index().get(system).map_or(0, |s| s.by_id.len())
}

/// Tags indicating a dump that should skip fast name matching and go straight to deep hashing.
const NON_RETAIL_TAGS: [&str; 17] = [
    "beta",
    "proto",
    "demo",
    "sample",
    "pirate",
    "hack",
    "homebrew",
    "translation",
    "aftermarket",
    "bootleg",
    "unl",
    "program",
    "kiosk",
    "debug",
    "bios",
    "competition",
    "test",
];

/// Whether `tags` contains a non-retail marker that should fall back to deep content hashing.
#[must_use]
pub fn has_non_retail_tag(tags: &str) -> bool {
    let lower = tags.to_ascii_lowercase();
    lower.split([',', '(', ')', '[', ']']).any(|part| {
        let trimmed = part.trim();
        NON_RETAIL_TAGS.iter().any(|odd| {
            trimmed == *odd
                || trimmed.starts_with(&format!("{odd} "))
                || trimmed.ends_with(&format!(" {odd}"))
        })
    })
}

/// Produces normalized plain-name variants (original plus `"Foo, The"` <-> `"The Foo"` flips).
fn name_variants(raw: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(2);
    let base = crate::groups::plain(raw);
    if !base.is_empty() {
        out.push(base.clone());
    }
    let trimmed = raw.trim();
    for article in ["The", "A", "An"] {
        let suffix = format!(", {article}");
        if let Some(stem) = trimmed.strip_suffix(&suffix) {
            let flipped = crate::groups::plain(&format!("{article} {stem}"));
            if !flipped.is_empty() && !out.contains(&flipped) {
                out.push(flipped);
            }
        }
        let prefix = format!("{article} ");
        if trimmed.len() > prefix.len() && trimmed[..prefix.len()].eq_ignore_ascii_case(&prefix) {
            let rest = &trimmed[prefix.len()..];
            let flipped = crate::groups::plain(&format!("{rest}, {article}"));
            if !flipped.is_empty() && !out.contains(&flipped) {
                out.push(flipped);
            }
            let bare = crate::groups::plain(rest);
            if !bare.is_empty() && !out.contains(&bare) {
                out.push(bare);
            }
        }
    }
    out
}

/// Scores how well a release slug (e.g. `"usa-rev-1-d3471598"`) matches filename tags.
fn release_score(release: &str, tags_lower: &str) -> i32 {
    const REGIONS: [&str; 17] = [
        "world",
        "usa",
        "europe",
        "japan",
        "france",
        "germany",
        "spain",
        "italy",
        "australia",
        "brazil",
        "korea",
        "sweden",
        "canada",
        "china",
        "taiwan",
        "asia",
        "uk",
    ];
    let rel_tokens: Vec<&str> = release.split('-').collect();
    let tag_parts: Vec<&str> = tags_lower
        .split([',', '(', ')', '[', ']'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    let mut score = 0i32;
    let mut file_regions = 0i32;
    for &region in &REGIONS {
        let in_file =
            tag_parts.iter().any(|p| *p == region || p.split_whitespace().any(|w| w == region));
        let in_rel = rel_tokens.contains(&region);
        if in_file {
            file_regions += 1;
            if in_rel {
                score += 20;
            } else {
                score -= 10;
            }
        } else if in_rel {
            score -= 2;
        }
    }

    // Revision / version hints (`Rev 1`, `Rev A`, `v1.1`).
    for part in &tag_parts {
        let slug = part.replace([' ', '.'], "-");
        if (slug.starts_with("rev-") || slug.starts_with("v1-") || slug.starts_with("v2-"))
            && release.contains(&slug)
        {
            score += 12;
        }
    }

    // Prefer standard USA / World / Europe releases when the filename has no region tags.
    if file_regions == 0 {
        if rel_tokens.contains(&"usa") || rel_tokens.contains(&"world") {
            score += 4;
        } else if rel_tokens.contains(&"europe") {
            score += 2;
        } else if rel_tokens.contains(&"japan") {
            score += 1;
        }
    }
    score
}

/// Fast offline filename match against emuforge's built-in title lists (`nes`, `snes`, `md`, `n64`).
///
/// Returns `Some(TitleRecord)` only for clean, high-confidence retail matches. Ambiguous titles,
/// hacks, prototypes, and unrecognized names return `None` so they proceed to deep content hashing.
#[must_use]
pub fn match_by_name(system: &str, name: &str, tags: &str, is_disc: bool) -> Option<TitleRecord> {
    if name.trim().is_empty() || has_non_retail_tag(tags) {
        return None;
    }
    let sys = index().get(system)?;
    let variants = name_variants(name);
    let mut candidates: Vec<TitleRecord> = Vec::new();
    for key in &variants {
        if let Some(found) = sys.by_name.get(key) {
            for &rec in found {
                if system == "md" {
                    let mega_cd = rec.title.name.contains("(Mega CD)");
                    if mega_cd != is_disc {
                        continue;
                    }
                }
                if !candidates.iter().any(|c| c.sha1 == rec.sha1) {
                    candidates.push(rec);
                }
            }
            if !candidates.is_empty() {
                break;
            }
        }
    }
    if candidates.is_empty() {
        return None;
    }
    let tags_lower = tags.to_ascii_lowercase();
    let mut scored: Vec<(i32, TitleRecord)> = candidates
        .into_iter()
        .map(|rec| (release_score(rec.title.release, &tags_lower), rec))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.sha1.cmp(b.1.sha1)));

    let (best_score, best) = scored[0];
    // If multiple distinct `title.id`s match the exact same name (e.g. different games with the
    // same title), only accept when tags strictly disambiguate the top game.
    let same_title = scored.iter().all(|(_, rec)| rec.title.id == best.title.id);
    if !same_title {
        let second_other =
            scored.iter().find(|(_, rec)| rec.title.id != best.title.id).map(|(s, _)| *s);
        if second_other.is_some_and(|s| s >= best_score) {
            return None;
        }
    }
    Some(best)
}

/// Searches a system's offline title list by display name or alias, returning deduplicated
/// representative releases ordered by match closeness.
#[must_use]
pub fn search(system: &str, query: &str, limit: usize) -> Vec<TitleRecord> {
    let Some(sys) = index().get(system) else {
        return Vec::new();
    };
    let plain_q = crate::groups::plain(query);
    if plain_q.is_empty() {
        return sys.unique.iter().take(limit).map(|(rec, _)| *rec).collect();
    }
    let mut matches: Vec<(u8, u8, TitleRecord)> = sys
        .unique
        .iter()
        .filter_map(|(rec, keys)| {
            let mut best: Option<(u8, u8)> = None;
            for (ki, key) in keys.iter().enumerate() {
                if !crate::groups::matches_plain(key, &plain_q) {
                    continue;
                }
                let exact = u8::from(*key != plain_q);
                let close =
                    crate::groups::closeness_plain(key, &plain_q).saturating_add(u8::from(ki > 0));
                let rank = (exact, close);
                if best.is_none_or(|b| rank < b) {
                    best = Some(rank);
                }
            }
            best.map(|(e, c)| (e, c, *rec))
        })
        .collect();
    matches.sort_by(|a, b| {
        a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.title.name.cmp(b.2.title.name))
    });
    matches.into_iter().take(limit).map(|(_, _, rec)| rec).collect()
}

fn build_index(text: &'static str) -> SystemIndex {
    let mut by_id = HashMap::new();
    let mut by_name: HashMap<String, Vec<TitleRecord>> = HashMap::new();
    let mut best_by_title: HashMap<&'static str, (i32, TitleRecord, Vec<String>)> = HashMap::new();

    for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let mut fields = line.split('\t');
        let Some(key) = fields.next() else { continue };
        let (Some(id), Some(release), Some(name)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let publisher = fields.next().unwrap_or("");
        let aliases = fields.next().unwrap_or("");
        let pictures = fields.next() != Some("no-pictures");
        let title = Title { id, release, name, publisher, pictures };
        let rec = TitleRecord { sha1: key, title };
        by_id.insert(key, title);

        let mut search_keys = name_variants(name);
        for alias in aliases.split('|').map(str::trim).filter(|a| !a.is_empty()) {
            for variant in name_variants(alias) {
                if !search_keys.contains(&variant) {
                    search_keys.push(variant);
                }
            }
        }
        for k in &search_keys {
            by_name.entry(k.clone()).or_default().push(rec);
        }

        let pref = release_score(release, "");
        best_by_title
            .entry(id)
            .and_modify(|(best_pref, best_rec, keys)| {
                if pref > *best_pref {
                    *best_pref = pref;
                    *best_rec = rec;
                }
                for k in &search_keys {
                    if !keys.contains(k) {
                        keys.push(k.clone());
                    }
                }
            })
            .or_insert_with(|| (pref, rec, search_keys));
    }

    let mut unique: Vec<(TitleRecord, Vec<String>)> =
        best_by_title.into_values().map(|(_, rec, keys)| (rec, keys)).collect();
    unique.sort_by(|a, b| a.0.title.name.cmp(b.0.title.name));

    SystemIndex { by_id, by_name, unique }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_with_its_fields() {
        let idx = build_index(
            "# a comment\nabc\tsome-game\tusa-abc\tSome Game\tMaker\tAlt Name\t\nxyz\tadult\tjapan-xyz\tAdult\t\t\tno-pictures\n",
        );
        let game = idx.by_id["abc"];
        assert_eq!(
            (game.id, game.release, game.name, game.publisher),
            ("some-game", "usa-abc", "Some Game", "Maker")
        );
        assert!(game.pictures);
        assert!(!idx.by_id["xyz"].pictures);
        assert!(idx.by_name.contains_key("alt name"));
    }

    #[test]
    fn the_built_in_lists_are_read() {
        assert!(count("nes") > 1000);
        assert!(count("md") > 1000);
        assert!(count("gb") > 1000);
        assert!(count("gba") > 1000);
        assert!(count("nds") > 1000);
        assert!(count("psx") > 500);
        assert!(count("sms") > 100);
        assert!(count("pcengine") > 100);
        assert!(count("arcade") > 100);
        assert_eq!(count("xbox"), 0);
    }

    #[test]
    fn name_matching_picks_region_and_skips_non_retail_tags() {
        let usa = match_by_name("n64", "007 - The World Is Not Enough", "USA", false)
            .expect("USA N64 match");
        let eur = match_by_name("n64", "007 - The World Is Not Enough", "Europe", false)
            .expect("Europe N64 match");
        assert_eq!(usa.title.id, "007-the-world-is-not-enough");
        assert_eq!(eur.title.id, "007-the-world-is-not-enough");
        assert_ne!(usa.sha1, eur.sha1, "region tags select the matching release");

        // Beta / prototype / hack dumps skip fast name match so deep scan inspects them.
        assert!(
            match_by_name("n64", "007 - The World Is Not Enough", "USA, Beta", false).is_none()
        );
        assert!(
            match_by_name("n64", "007 - The World Is Not Enough", "USA, Proto", false).is_none()
        );

        // Search returns ranked matches.
        let found = search("n64", "world is not enough", 10);
        assert!(!found.is_empty());
        assert_eq!(found[0].title.id, "007-the-world-is-not-enough");
    }
}
