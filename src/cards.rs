//! **What is known of a game, drawn**: its picture on its card, the label of how far it gets in
//! our core, its facts and its description with whom it is from. What is shown comes from the
//! library and [`crate::meta`] ([`lines`] makes it data first); how it looks comes from the
//! [`Theme`], so another layout draws the same things its own way.

use crate::draw::{Canvas, Image, Rect, Text};
use crate::meta::{Facts, Stage};
use crate::theme::Theme;

/// **Draws a picture on a card**, as large as fits, in the middle, on the panel's colour.
pub fn picture(canvas: &mut Canvas<'_>, card: Rect, image: &Image, theme: &Theme, u: f32) {
    canvas.rounded(card, theme.cards.radius * u, theme.colours.raised);
    let shape = image.shape();
    let (mut w, mut h) = (card.w, card.w / shape);
    if h > card.h {
        (w, h) = (card.h * shape, card.h);
    }
    let place = Rect::new(card.x + (card.w - w) / 2.0, card.y + (card.h - h) / 2.0, w, h);
    canvas.image(place, image, 1.0);
}

/// **Draws how far a game gets in our core**, as a label at the bottom left of its card.
pub fn stage(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    card: Rect,
    stage: Stage,
    theme: &Theme,
    u: f32,
) {
    let kind = theme.cards.label;
    let words = stage.words();
    let size = kind.size * u;
    let w = text.width(words, size, kind.face) + 14.0 * u;
    let h = size * 1.7;
    let place = Rect::new(card.x + 6.0 * u, card.y + card.h - h - 6.0 * u, w, h);
    canvas.rounded(place, h / 2.0, theme.colours.stages[stage.at()]);
    let at = (place.x + 7.0 * u, place.y + h / 2.0 + size * 0.36);
    text.draw(canvas, at, words, size, kind.face, theme.colours.on_accent);
}

/// An address without its scheme, as it is shown.
fn shown(url: &str) -> &str {
    url.split_once("://").map_or(url, |(_, rest)| rest)
}

/// **The facts of a game that providers gave**, as labels and values, in the order they are
/// shown: how far it gets in our core, the year, the developer, the publisher (when the lists
/// have none), genres, players, and the emulator's docs. Only what is known is there.
pub fn lines(facts: &Facts, publisher_known: bool) -> Vec<(&'static str, String)> {
    let mut lines = Vec::new();
    if let Some((stage, date)) = &facts.stage {
        let when = date.as_ref().map(|d| format!(", {d}")).unwrap_or_default();
        lines.push(("In our core", format!("{}{when}", stage.words())));
    }
    if let Some(year) = &facts.year {
        lines.push(("Year", year.value.to_string()));
    }
    if let Some(developer) = &facts.developer {
        lines.push(("Developer", developer.value.clone()));
    }
    if let Some(publisher) = facts.publisher.as_ref().filter(|_| !publisher_known) {
        lines.push(("Publisher", publisher.value.clone()));
    }
    if let Some(genres) = &facts.genres {
        lines.push(("Genre", genres.value.join(", ")));
    }
    if let Some(players) = &facts.players {
        lines.push(("Players", players.value.to_string()));
    }
    if let Some(docs) = &facts.docs {
        lines.push(("Docs", shown(docs).trim_end_matches('/').to_owned()));
    }
    lines
}

/// The line that credits a description: its source's name and link.
pub fn credit(facts: &Facts) -> Option<String> {
    let from = facts.description.as_ref()?;
    let link = if from.credit.link.is_empty() {
        String::new()
    } else {
        format!(", {}", shown(&from.credit.link))
    };
    Some(format!("From {}{link}", from.credit.name))
}

/// **Draws a description and its credit** from `(x, y)`, no wider than `width` and no lower than
/// `bottom`, and says where it ended. Nothing is drawn when it has none, or no room.
pub fn description(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    (x, y): (f32, f32),
    (width, bottom): (f32, f32),
    facts: &Facts,
    theme: &Theme,
    u: f32,
) -> f32 {
    let (Some(from), Some(credit)) = (&facts.description, credit(facts)) else { return y };
    let kind = theme.details.description;
    let size = kind.size * u;
    let line_h = size * 1.4;
    let credit_kind = theme.details.credit;
    let credit_h = credit_kind.size * u * 1.6;
    let room = ((bottom - y - credit_h) / line_h).floor().max(0.0) as usize;
    let most = room.min(theme.details.description_lines);
    if most == 0 {
        return y;
    }
    let mut y = y;
    for line in text.wrap(&from.value, size, kind.face, width, most) {
        text.draw(canvas, (x, y), &line, size, kind.face, theme.colours.text);
        y += line_h;
    }
    let credit = text.fit(&credit, credit_kind.size * u, credit_kind.face, width);
    text.draw(canvas, (x, y), &credit, credit_kind.size * u, credit_kind.face, theme.colours.dim);
    y + credit_h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::How;
    use crate::meta::record::{Credit, Sourced};

    #[test]
    fn only_what_is_known_is_a_line_and_a_description_names_its_source() {
        assert!(lines(&Facts::default(), false).is_empty());
        let credit = Credit {
            name: "REG-Vault".into(),
            link: "https://regvault.org/game/nes/metroid".into(),
            terms: String::new(),
        };
        let from = |value: String| Sourced {
            value,
            provider: "regvault".into(),
            credit: credit.clone(),
            how: How::Hash,
        };
        let facts = Facts {
            year: Some(Sourced {
                value: 1986,
                provider: "regvault".into(),
                credit: credit.clone(),
                how: How::Hash,
            }),
            publisher: Some(from("Nintendo".into())),
            description: Some(from("A planet.".into())),
            stage: Some((Stage::InGame, None)),
            docs: Some("https://emuforge.org/emulators/nesemu/docs/".into()),
            ..Facts::default()
        };
        let lines = lines(&facts, true);
        assert_eq!(lines[0], ("In our core", "In game".to_owned()));
        assert_eq!(lines[1], ("Year", "1986".to_owned()));
        assert!(!lines.iter().any(|(label, _)| *label == "Publisher"), "the lists' publisher");
        assert_eq!(lines.last().map(|l| l.1.as_str()), Some("emuforge.org/emulators/nesemu/docs"));
        assert_eq!(
            super::credit(&facts).as_deref(),
            Some("From REG-Vault, regvault.org/game/nes/metroid")
        );
    }
}
