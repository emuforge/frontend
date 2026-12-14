//! **One format for what every provider says of a game**, with where each part comes from, how
//! sure it is, and the credit that its source asks for; and how the records of a game are joined
//! into what is shown.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How a record was matched to a game, from the surest to the least sure.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum How {
    /// The player chose it, or wrote it.
    Player,
    /// One of the game's hashes is the provider's key (our own id is one).
    Hash,
    /// Another version of the same game is: by the provider's group of a game's versions, or by
    /// emuforge's own lists.
    Variant,
    /// An id that both sides have, such as a disc's title id or serial.
    SharedId,
    /// The name, the system and the region: the least sure.
    #[default]
    Name,
}

impl How {
    /// How sure a match of this kind is, from 0 to 1.
    pub fn sureness(self) -> f32 {
        match self {
            Self::Player | Self::Hash => 1.0,
            Self::Variant => 0.9,
            Self::SharedId => 0.8,
            Self::Name => 0.5,
        }
    }

    /// In words, for the details panel.
    pub fn words(self) -> &'static str {
        match self {
            Self::Player => "chosen by you",
            Self::Hash => "by its data",
            Self::Variant => "by another version",
            Self::SharedId => "by its id",
            Self::Name => "by its name",
        }
    }
}

/// Whom a record is from, and what its source asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credit {
    /// The name that it is credited by ("REG-Vault").
    pub name: String,
    /// The link that goes with the credit.
    pub link: String,
    /// The terms that what it gave is under, in a few words.
    pub terms: String,
}

/// What a picture shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// The front of its box.
    BoxFront,
    /// A picture of our own run of it, from the compatibility database.
    Run,
    /// A screenshot.
    Screenshot,
    /// Its logo, cut out.
    Logo,
    /// Widescreen hero banner artwork (e.g. SteamGridDB 1920x620 / 3840x1240).
    Hero,
    /// Uniform 2:3 vertical grid poster (e.g. SteamGridDB 600x900).
    Grid,
    /// Its name as a wheel's picture.
    Wheel,
    /// Art from it, for behind things.
    Fanart,
    /// A frame for around the game.
    Bezel,
}

/// A picture that a provider has of a game.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    /// What it shows.
    pub kind: Kind,
    /// Its whole address.
    pub url: String,
}

/// How far a game gets in our core, as the compatibility database says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stage {
    /// No picture.
    Nothing,
    /// It shows a picture.
    Picture,
    /// Input changes the picture.
    Responds,
    /// Its game was reached.
    InGame,
    /// It was run to its end.
    Playable,
}

impl Stage {
    /// Its place, from 0 for [`Stage::Nothing`].
    pub fn at(self) -> usize {
        self as usize
    }

    /// Its label.
    pub fn words(self) -> &'static str {
        match self {
            Self::Nothing => "No picture",
            Self::Picture => "Picture",
            Self::Responds => "Responds",
            Self::InGame => "In game",
            Self::Playable => "Playable",
        }
    }
}

/// **What one provider says of one game**, in the format that all of them share. Every field
/// that it does not know is empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// The provider (`regvault`, `hub`, `hasheous`, `lists`, `player`).
    pub provider: String,
    /// Its key there.
    pub key: String,
    /// How it was matched to the game.
    pub how: How,
    /// How sure the provider itself is of what it says, from 0 to 1.
    pub confidence: f32,
    /// Its credit.
    pub credit: Credit,
    /// Its page of the game, where it has one.
    pub link: Option<String>,
    /// Its names, by language (`en`).
    pub titles: BTreeMap<String, String>,
    /// Its descriptions, as plain text, by language.
    pub descriptions: BTreeMap<String, String>,
    /// The year it came out.
    pub year: Option<u16>,
    /// Its publisher.
    pub publisher: Option<String>,
    /// Its developer.
    pub developer: Option<String>,
    /// Its genres.
    pub genres: Vec<String>,
    /// How many can play at once.
    pub players: Option<u8>,
    /// Its regions, as the provider says them.
    pub region: Option<String>,
    /// The provider's group of a game's versions (regvault's `game_group`).
    pub group: Option<String>,
    /// Ids that others know it by (`igdb`).
    pub ids: BTreeMap<String, String>,
    /// Its pictures.
    pub pictures: Vec<Picture>,
    /// How far it gets in our core (the hub).
    pub stage: Option<Stage>,
    /// When that was last measured (the hub).
    pub measured: Option<String>,
    /// The emulator's documentation (the hub).
    pub docs: Option<String>,
    /// Whether its pictures may be shown: off for a title for adults.
    pub pictures_allowed: Option<bool>,
}

impl Record {
    /// How sure what it says is: its match and the provider's own word.
    pub fn sureness(&self) -> f32 {
        let own = if self.confidence > 0.0 { self.confidence } else { 1.0 };
        self.how.sureness() * own
    }
}

/// A value, and whom it is from.
#[derive(Clone, Debug, PartialEq)]
pub struct Sourced<T> {
    /// The value.
    pub value: T,
    /// The provider.
    pub provider: String,
    /// Its credit.
    pub credit: Credit,
    /// How it was matched.
    pub how: How,
}

/// **What is shown of a game**: the surest value of each field, from all its records. It is data,
/// apart from how it is drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// A custom or provider-supplied display title (only overrides the list/file name when the
    /// player edited it).
    pub title: Option<Sourced<String>>,
    /// A description, as plain text.
    pub description: Option<Sourced<String>>,
    /// The year it came out.
    pub year: Option<Sourced<u16>>,
    /// Its developer.
    pub developer: Option<Sourced<String>>,
    /// Its publisher.
    pub publisher: Option<Sourced<String>>,
    /// Its genres.
    pub genres: Option<Sourced<Vec<String>>>,
    /// How many can play at once.
    pub players: Option<Sourced<u8>>,
    /// How far it gets in our core, and when that was measured.
    pub stage: Option<(Stage, Option<String>)>,
    /// The emulator's documentation.
    pub docs: Option<String>,
    /// The picture for its card, unless its pictures may not be shown.
    pub picture: Option<Picture>,
    /// Widescreen hero banner (SteamGridDB hero or fanart), unless pictures are disallowed.
    pub hero: Option<Picture>,
    /// Transparent cut-out game title wordmark logo, unless pictures are disallowed.
    pub logo: Option<Picture>,
    /// Uniform 2:3 grid cover poster, unless pictures are disallowed.
    pub grid: Option<Picture>,
    /// The provider's group of its versions, from a sure match.
    pub group: Option<String>,
    /// Each provider that knows it, and how it was matched.
    pub matched: Vec<(String, How)>,
}

/// The order of the kinds of pictures for a card: a box, then our own run, then a screenshot.
const CARD: [Kind; 3] = [Kind::BoxFront, Kind::Run, Kind::Screenshot];

/// **Joins the records of a game.** The player's own wins; otherwise the surest record that has a
/// field gives it. No picture is chosen when any record says that its pictures may not be shown.
pub fn join(records: &[Record]) -> Facts {
    let mut sorted: Vec<&Record> = records.iter().collect();
    sorted.sort_by(|a, b| {
        (a.how != How::Player)
            .cmp(&(b.how != How::Player))
            .then(b.sureness().total_cmp(&a.sureness()))
            .then(a.provider.cmp(&b.provider))
    });
    fn pick<T: Clone>(
        sorted: &[&Record],
        get: impl Fn(&Record) -> Option<T>,
    ) -> Option<Sourced<T>> {
        sorted.iter().find_map(|r| {
            get(r).map(|value| Sourced {
                value,
                provider: r.provider.clone(),
                credit: r.credit.clone(),
                how: r.how,
            })
        })
    }
    let allowed = !records.iter().any(|r| r.pictures_allowed == Some(false));
    let picture = allowed
        .then(|| {
            CARD.iter().find_map(|kind| {
                sorted.iter().find_map(|r| r.pictures.iter().find(|p| p.kind == *kind)).cloned()
            })
        })
        .flatten();
    let hero = allowed
        .then(|| {
            [Kind::Hero, Kind::Fanart].iter().find_map(|kind| {
                sorted.iter().find_map(|r| r.pictures.iter().find(|p| p.kind == *kind)).cloned()
            })
        })
        .flatten();
    let logo = allowed
        .then(|| {
            sorted.iter().find_map(|r| r.pictures.iter().find(|p| p.kind == Kind::Logo)).cloned()
        })
        .flatten();
    let grid = allowed
        .then(|| {
            sorted.iter().find_map(|r| r.pictures.iter().find(|p| p.kind == Kind::Grid)).cloned()
        })
        .flatten();
    let hub = records.iter().find(|r| r.stage.is_some() || r.docs.is_some());
    Facts {
        title: pick(&sorted, |r| r.titles.get("en").cloned()),
        description: pick(&sorted, |r| r.descriptions.get("en").cloned()),
        year: pick(&sorted, |r| r.year),
        developer: pick(&sorted, |r| r.developer.clone()),
        publisher: pick(&sorted, |r| r.publisher.clone()),
        genres: pick(&sorted, |r| (!r.genres.is_empty()).then(|| r.genres.clone())),
        players: pick(&sorted, |r| r.players),
        stage: hub.and_then(|r| r.stage.map(|s| (s, r.measured.clone()))),
        docs: hub.and_then(|r| r.docs.clone()),
        picture,
        hero,
        logo,
        grid,
        // A group joins versions only when the match is sure: a name can be wrong.
        group: sorted
            .iter()
            .filter(|r| r.how <= How::Variant)
            .find_map(|r| r.group.as_ref().map(|g| format!("{}:{g}", r.provider))),
        matched: sorted.iter().map(|r| (r.provider.clone(), r.how)).collect(),
    }
}

/// One search result candidate returned by a provider for interactive re-search.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// The provider name (`regvault` or `igdb`).
    pub provider: String,
    /// Provider-side unique key or ID.
    pub key: String,
    /// Provider-side system slug (used by REG-Vault to fetch the full record).
    pub system_key: String,
    /// Display title.
    pub title: String,
    /// Release year, when known.
    pub year: Option<u16>,
    /// Secondary line (developer / publisher / region / platform summary).
    pub subtitle: String,
    /// Full record if already returned by the search endpoint (e.g. IGDB).
    pub record: Option<Record>,
}

/// Editable fields written to the `meta_player` table (always wins over every provider).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlayerEdit {
    /// Display title.
    pub title: String,
    /// Release year (decimal digits, or empty).
    pub year: String,
    /// Developer name.
    pub developer: String,
    /// Publisher name.
    pub publisher: String,
    /// Comma-separated genres.
    pub genres: String,
    /// Max players (decimal digits, or empty).
    pub players: String,
    /// Plain-text description.
    pub description: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(provider: &str, how: How, year: u16) -> Record {
        Record { provider: provider.into(), how, year: Some(year), ..Record::default() }
    }

    #[test]
    fn the_player_wins_and_then_the_surest() {
        let records = [
            record("regvault", How::Name, 1990),
            record("hasheous", How::Hash, 1991),
            record("player", How::Player, 1992),
        ];
        assert_eq!(join(&records).year.map(|y| y.value), Some(1992));
        assert_eq!(join(&records[..2]).year.map(|y| y.value), Some(1991));
    }

    #[test]
    fn a_title_that_shows_no_pictures_has_none() {
        let picture = Picture { kind: Kind::BoxFront, url: "https://x/box.png".into() };
        let mut regvault = record("regvault", How::Hash, 1990);
        regvault.pictures.push(picture.clone());
        let lists =
            Record { provider: "lists".into(), pictures_allowed: Some(false), ..Record::default() };
        assert_eq!(join(&[regvault.clone()]).picture, Some(picture));
        assert_eq!(join(&[regvault, lists]).picture, None);
    }

    #[test]
    fn a_box_comes_before_our_run_and_a_screenshot() {
        let mut a = record("hub", How::Hash, 1990);
        a.pictures.push(Picture { kind: Kind::Run, url: "run".into() });
        let mut b = record("regvault", How::Name, 1990);
        b.pictures.push(Picture { kind: Kind::Screenshot, url: "shot".into() });
        b.pictures.push(Picture { kind: Kind::BoxFront, url: "box".into() });
        assert_eq!(join(&[a.clone(), b]).picture.map(|p| p.url), Some("box".into()));
        assert_eq!(join(&[a]).picture.map(|p| p.url), Some("run".into()));
    }

    #[test]
    fn only_a_sure_match_groups_versions() {
        let mut named = record("regvault", How::Name, 1990);
        named.group = Some("g".into());
        assert_eq!(join(&[named.clone()]).group, None);
        named.how = How::Hash;
        assert_eq!(join(&[named]).group.as_deref(), Some("regvault:g"));
    }
}
