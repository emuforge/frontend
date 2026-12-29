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
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
    /// The lit sign at the top of an arcade game's cabinet.
    Marquee,
    /// An arcade game's cabinet.
    Cabinet,
    /// The title screen of an arcade game.
    TitleScreen,
}

/// Which picture is an arcade game's banner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArcadeBanner {
    /// Wide art that was made for it, where a provider has some, or else its marquee.
    #[default]
    Best,
    /// Its marquee.
    Marquee,
    /// The game itself, with its marquee as the logo.
    Gameplay,
    /// Its title screen.
    TitleScreen,
}

/// Which picture is an arcade game's cover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArcadeCover {
    /// Its flyer.
    #[default]
    Flyer,
    /// Its cabinet.
    Cabinet,
    /// Its title screen.
    TitleScreen,
    /// The game itself.
    Gameplay,
}

/// Declares the choices of a setting: each value's name in `settings.txt` and its label.
macro_rules! choices {
    ($kind:ty, $($value:ident = $name:literal, $label:literal;)+) => {
        impl $kind {
            /// Every choice, in the order of the settings screen.
            pub const ALL: &[Self] = &[$(Self::$value),+];

            /// Its name in `settings.txt`.
            pub fn name(self) -> &'static str {
                match self { $(Self::$value => $name),+ }
            }

            /// Its label.
            pub fn label(self) -> &'static str {
                match self { $(Self::$value => crate::i18n::t($label)),+ }
            }

            /// Reads it from `settings.txt`.
            pub fn parse(text: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|c| c.name() == text.trim())
            }

            /// The one after it (`by` 1) or before it (-1), and round again.
            #[must_use]
            pub fn step(self, by: isize) -> Self {
                let at = Self::ALL.iter().position(|c| *c == self).unwrap_or(0) as isize;
                Self::ALL[(at + by).rem_euclid(Self::ALL.len() as isize) as usize]
            }
        }
    };
}

choices! { ArcadeBanner,
    Best = "best", "settings.metadata.banner_best";
    Marquee = "marquee", "settings.metadata.banner_marquee";
    Gameplay = "gameplay", "settings.metadata.banner_gameplay";
    TitleScreen = "title", "settings.metadata.banner_title";
}
choices! { ArcadeCover,
    Flyer = "flyer", "settings.metadata.cover_flyer";
    Cabinet = "cabinet", "settings.metadata.cover_cabinet";
    TitleScreen = "title", "settings.metadata.banner_title";
    Gameplay = "gameplay", "settings.metadata.cover_gameplay";
}

/// Which pictures stand for an arcade game, which has no box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArcadeArt {
    /// Its banner.
    pub banner: ArcadeBanner,
    /// Its cover.
    pub cover: ArcadeCover,
}

/// Sentinel URL stored in `meta_player` when the player explicitly hides an artwork slot.
pub const HIDE_ART_URL: &str = "emuforge:none";

/// Prefix for locally imported artwork files stored inside `data/pictures/`.
pub const LOCAL_ART_PREFIX: &str = "local:";

/// Which classes of SteamGridDB's artwork are fetched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SgdbOptions {
    /// Fetch widescreen Hero banners (`Kind::Hero`).
    pub heroes: bool,
    /// Fetch transparent game title wordmarks (`Kind::Logo`).
    pub logos: bool,
    /// Fetch uniform 2:3 vertical Grids (`Kind::Grid`).
    pub grids: bool,
}

impl Default for SgdbOptions {
    fn default() -> Self {
        Self { heroes: true, logos: true, grids: false }
    }
}

impl SgdbOptions {
    /// Whether any artwork class is enabled.
    #[must_use]
    pub const fn any(self) -> bool {
        self.heroes || self.logos || self.grids
    }
}

/// Which visual artwork slot the player is browsing or overriding for a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ArtSlot {
    /// Portrait box cover / 2:3 grid poster.
    Cover,
    /// Widescreen 16:9 Hero backdrop banner.
    Hero,
    /// Transparent game title wordmark logo.
    Logo,
}

impl ArtSlot {
    /// All selectable artwork slots in tab order.
    pub const ALL: [Self; 3] = [Self::Cover, Self::Hero, Self::Logo];

    /// Short tab label.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Cover => crate::i18n::t("meta.art_cover"),
            Self::Hero => crate::i18n::t("meta.art_hero"),
            Self::Logo => crate::i18n::t("meta.art_logo"),
        }
    }

    /// Key stored in `meta_player.field`.
    #[must_use]
    pub const fn player_field(self) -> &'static str {
        match self {
            Self::Cover => "art_grid",
            Self::Hero => "art_hero",
            Self::Logo => "art_logo",
        }
    }

    /// Corresponding [`Kind`].
    #[must_use]
    pub const fn kind(self) -> Kind {
        match self {
            Self::Cover => Kind::Grid,
            Self::Hero => Kind::Hero,
            Self::Logo => Kind::Logo,
        }
    }
}

/// Action requested when the player updates a single artwork slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtChoice {
    /// Pin a specific candidate URL (remote CDN or existing `local:` asset).
    Url(String),
    /// Import a local image file from disk into `data/pictures/` and pin it.
    LocalFile(std::path::PathBuf),
    /// Import an image whose bytes are at hand, as from a browser's file picker, and pin it.
    Image(Vec<u8>),
    /// Explicitly hide this artwork slot (falls back to cartridge art or title text).
    Hide,
    /// Remove the player override for this slot and restore auto-scraped art.
    Reset,
}

/// One SteamGridDB game match selectable inside the artwork picker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtGameMatch {
    /// SteamGridDB numeric game ID.
    pub id: u64,
    /// Matched title on SteamGridDB.
    pub name: String,
    /// Optional release year.
    pub year: Option<u16>,
}

/// One candidate image shown in the Change Artwork thumbnail gallery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtCandidate {
    /// Short provider badge (`SGDB`, `REG-Vault`, `IGDB`, `Hub`, `Local`).
    pub source: String,
    /// Secondary caption (dimensions, score, or kind).
    pub label: String,
    /// Full-resolution image URL (or `local:<file>`).
    pub url: String,
    /// Lightweight thumbnail URL to preview quickly in the modal.
    pub thumb_url: String,
    /// Whether this candidate is currently active for the game.
    pub is_current: bool,
}

/// Results returned by the metadata worker when opening or switching tabs in the artwork picker.
#[derive(Clone, Debug)]
pub struct ArtBrowseOutcome {
    /// Game key `(system_idx, identity_id)`.
    pub game_key: (usize, String),
    /// Slot that was queried.
    pub slot: ArtSlot,
    /// SteamGridDB autocomplete matches for switching game IDs.
    pub sgdb_matches: Vec<ArtGameMatch>,
    /// Currently selected SteamGridDB game ID, if any.
    pub selected_sgdb_id: Option<u64>,
    /// Ordered candidate images for this slot.
    pub candidates: Vec<ArtCandidate>,
    /// Whether the player currently has a pinned override on this slot.
    pub has_player_override: bool,
    /// Whether this slot is currently explicitly hidden by the player.
    pub is_hidden: bool,
    /// Optional status note (e.g. offline, missing SteamGridDB key, error).
    pub note: Option<String>,
}

/// A picture that a provider has of a game.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Picture {
    /// What it shows.
    pub kind: Kind,
    /// Its whole address.
    pub url: String,
}

/// How far a game gets in our core, as the compatibility database says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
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
    let player_pic = |kind: Kind| -> Option<&Picture> {
        sorted
            .iter()
            .find(|r| r.how == How::Player)
            .and_then(|r| r.pictures.iter().find(|p| p.kind == kind))
    };
    let player_cover = player_pic(Kind::Grid);
    let picture = if !allowed {
        None
    } else if let Some(p) = player_cover {
        (p.url != HIDE_ART_URL).then(|| p.clone())
    } else {
        CARD.iter()
            .find_map(|kind| {
                sorted.iter().find_map(|r| {
                    r.pictures.iter().find(|p| p.kind == *kind && p.url != HIDE_ART_URL)
                })
            })
            .cloned()
    };
    let grid = if !allowed {
        None
    } else if let Some(p) = player_cover {
        (p.url != HIDE_ART_URL).then(|| p.clone())
    } else {
        sorted
            .iter()
            .find_map(|r| r.pictures.iter().find(|p| p.kind == Kind::Grid && p.url != HIDE_ART_URL))
            .cloned()
    };
    let hero = if !allowed {
        None
    } else if let Some(p) = player_pic(Kind::Hero) {
        (p.url != HIDE_ART_URL).then(|| p.clone())
    } else {
        [Kind::Hero, Kind::Fanart]
            .iter()
            .find_map(|kind| {
                sorted.iter().find_map(|r| {
                    r.pictures.iter().find(|p| p.kind == *kind && p.url != HIDE_ART_URL)
                })
            })
            .cloned()
    };
    let logo = if !allowed {
        None
    } else if let Some(p) = player_pic(Kind::Logo) {
        (p.url != HIDE_ART_URL).then(|| p.clone())
    } else {
        sorted
            .iter()
            .find_map(|r| r.pictures.iter().find(|p| p.kind == Kind::Logo && p.url != HIDE_ART_URL))
            .cloned()
    };
    let hub = records.iter().find(|r| r.stage.is_some() || r.docs.is_some());
    let lang = crate::i18n::current().meta_code();
    Facts {
        title: pick(&sorted, |r| r.titles.get(lang).or_else(|| r.titles.get("en")).cloned()),
        description: pick(&sorted, |r| {
            r.descriptions.get(lang).or_else(|| r.descriptions.get("en")).cloned()
        }),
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

/// **Joins the records of an arcade game**: as [`join`] does, with the pictures that the player
/// chose to stand for one. What they chose for this game alone wins.
pub fn join_arcade(records: &[Record], art: ArcadeArt) -> Facts {
    let mut facts = join(records);
    if records.iter().any(|r| r.pictures_allowed == Some(false)) {
        return facts;
    }
    let chosen = |kind: Kind| {
        records.iter().any(|r| r.how == How::Player && r.pictures.iter().any(|p| p.kind == kind))
    };
    let first = |kinds: &[Kind]| {
        kinds.iter().find_map(|kind| {
            records.iter().flat_map(|r| &r.pictures).find(|p| p.kind == *kind).cloned()
        })
    };
    if !chosen(Kind::Grid) {
        let wanted = match art.cover {
            ArcadeCover::Flyer => None,
            ArcadeCover::Cabinet => first(&[Kind::Cabinet]),
            ArcadeCover::TitleScreen => first(&[Kind::TitleScreen]),
            ArcadeCover::Gameplay => first(&[Kind::Screenshot]),
        };
        if wanted.is_some() {
            (facts.picture, facts.grid) = (wanted, None);
        } else if facts.picture.as_ref().is_none_or(|p| p.kind == Kind::Screenshot) {
            facts.picture =
                first(&[Kind::BoxFront, Kind::Cabinet, Kind::TitleScreen]).or(facts.picture);
        }
    }
    if !chosen(Kind::Hero) {
        let marquee = [Kind::Marquee, Kind::Screenshot, Kind::TitleScreen];
        let game = [Kind::Screenshot, Kind::TitleScreen, Kind::Marquee];
        facts.hero = match art.banner {
            ArcadeBanner::Best => facts.hero.or_else(|| first(&marquee)),
            ArcadeBanner::Marquee => first(&marquee),
            ArcadeBanner::Gameplay => first(&game),
            ArcadeBanner::TitleScreen => first(&[Kind::TitleScreen, Kind::Screenshot]),
        };
    }
    // A marquee has the game's name on it, so it is the logo over a banner that does not.
    if !chosen(Kind::Logo) {
        match facts.hero.as_ref().map(|p| p.kind) {
            Some(Kind::Marquee) => facts.logo = None,
            Some(Kind::TitleScreen) => {}
            _ => facts.logo = facts.logo.or_else(|| first(&[Kind::Marquee])),
        }
    }
    facts
}

/// One search result candidate returned by a provider for interactive re-search.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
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

    fn arcade() -> Record {
        let mut all = record("arcadedb", How::SharedId, 1981);
        for (kind, url) in [
            (Kind::BoxFront, "flyer"),
            (Kind::Marquee, "marquee"),
            (Kind::Cabinet, "cabinet"),
            (Kind::TitleScreen, "title"),
            (Kind::Screenshot, "game"),
        ] {
            all.pictures.push(Picture { kind, url: url.into() });
        }
        all
    }

    #[test]
    fn an_arcade_game_shows_the_pictures_that_were_chosen() {
        let shown = |records: &[Record], banner, cover| {
            let facts = join_arcade(records, ArcadeArt { banner, cover });
            [facts.picture, facts.hero, facts.logo].map(|p| p.map_or(String::new(), |p| p.url))
        };
        let own = [arcade()];
        let (best, flyer) = (ArcadeBanner::Best, ArcadeCover::Flyer);
        assert_eq!(shown(&own, best, flyer), ["flyer", "marquee", ""]);
        assert_eq!(shown(&own, ArcadeBanner::Marquee, flyer), ["flyer", "marquee", ""]);
        assert_eq!(shown(&own, ArcadeBanner::TitleScreen, flyer), ["flyer", "title", ""]);
        assert_eq!(
            shown(&own, ArcadeBanner::Gameplay, ArcadeCover::Cabinet),
            ["cabinet", "game", "marquee"]
        );
        // A banner that was made for the game comes first.
        let mut sgdb = record("steamgriddb", How::Name, 1981);
        sgdb.pictures.push(Picture { kind: Kind::Hero, url: "wide".into() });
        let both = [arcade(), sgdb];
        assert_eq!(shown(&both, best, flyer), ["flyer", "wide", "marquee"]);
        assert_eq!(shown(&both, ArcadeBanner::Marquee, flyer), ["flyer", "marquee", ""]);
        // A game without a marquee, and one whose pictures are never shown.
        let mut plain = arcade();
        plain.pictures.retain(|p| p.kind != Kind::Marquee);
        assert_eq!(shown(&[plain], best, flyer), ["flyer", "game", ""]);
        let lists = Record { pictures_allowed: Some(false), ..Record::default() };
        assert_eq!(shown(&[arcade(), lists], best, flyer), ["", "", ""]);
    }

    #[test]
    fn only_a_sure_match_groups_versions() {
        let mut named = record("regvault", How::Name, 1990);
        named.group = Some("g".into());
        assert_eq!(join(&[named.clone()]).group, None);
        named.how = How::Hash;
        assert_eq!(join(&[named]).group.as_deref(), Some("regvault:g"));
    }

    #[test]
    fn player_artwork_override_and_hide_win_over_providers() {
        let mut sgdb = record("steamgriddb", How::Name, 1994);
        sgdb.pictures
            .push(Picture { kind: Kind::Grid, url: "https://cdn2.steamgriddb.com/g1.png".into() });
        sgdb.pictures
            .push(Picture { kind: Kind::Hero, url: "https://cdn2.steamgriddb.com/h1.png".into() });
        sgdb.pictures
            .push(Picture { kind: Kind::Logo, url: "https://cdn2.steamgriddb.com/l1.png".into() });

        let mut player = record("player", How::Player, 1994);
        player
            .pictures
            .push(Picture { kind: Kind::Hero, url: "https://cdn2.steamgriddb.com/h2.png".into() });
        player.pictures.push(Picture { kind: Kind::Logo, url: HIDE_ART_URL.into() });

        let joined = join(&[sgdb, player]);
        assert_eq!(
            joined.grid.map(|p| p.url).as_deref(),
            Some("https://cdn2.steamgriddb.com/g1.png")
        );
        assert_eq!(
            joined.hero.map(|p| p.url).as_deref(),
            Some("https://cdn2.steamgriddb.com/h2.png")
        );
        assert_eq!(joined.logo, None, "HIDE_ART_URL must hide Logo without affecting Hero or Grid");
    }
}
