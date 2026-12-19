//! **A person's saves of a game on a server**, to choose from: each with the device and the time
//! that it is from, and which one is in use. The same over the home screen and over the settings'
//! page of saves, in the app and in a browser.

use serde::Serialize;

use crate::draw::{Canvas, Face, Rect, Rgba, Text};
use crate::icons::ui;
use crate::remote::{Save, SavedGame};
use crate::theme::Theme;
use forge_app::shell::Button;

/// What the saves screens ask of the server.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum SaveAsk {
    /// All saves, by game.
    All,
    /// Those of the game of this file.
    Of {
        /// The server's id of the file.
        file: String,
    },
    /// That every device plays on with this one.
    Use {
        /// See `Of`.
        file: String,
        /// The save.
        id: i64,
    },
    /// That this one is deleted.
    Delete {
        /// See `Of`.
        file: String,
        /// The save.
        id: i64,
    },
}

/// What is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveHit {
    /// A save, by its place in the list.
    Row(usize),
    /// Use it.
    Use,
    /// Delete it, or, when that was pressed, do so.
    Delete,
    /// Do not delete it.
    Keep,
    /// Close the list.
    Close,
    /// Beside the list.
    Outside,
    /// The list itself.
    Panel,
}

/// What comes of a press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SaveFlow {
    /// The list stays.
    Stay,
    /// It closes.
    Close,
    /// It stays, and the server is asked this.
    Ask(SaveAsk),
}

/// The list that is open.
#[derive(Clone, Debug)]
pub struct SavePicker {
    /// The server's id of the game's file.
    pub file: String,
    /// The game's name.
    pub title: String,
    /// The saves, once they came.
    pub saves: Option<Vec<Save>>,
    /// Why they did not.
    pub error: Option<String>,
    /// The one that is chosen.
    pub chosen: usize,
    /// Whether the player is asked if they mean to delete it.
    pub deleting: bool,
}

impl SavePicker {
    /// The list of a game. Its saves are asked for with [`SavePicker::ask`].
    pub fn new(file: String, title: String) -> Self {
        Self { file, title, saves: None, error: None, chosen: 0, deleting: false }
    }

    /// What it asks the server for.
    pub fn ask(&self) -> SaveAsk {
        SaveAsk::Of { file: self.file.clone() }
    }

    /// The saves came, or why they did not.
    pub fn came(&mut self, saves: Result<Vec<Save>, String>) {
        let before = self.current().map(|save| save.id);
        match saves {
            Ok(mut saves) => {
                saves.sort_by_key(|s| (s.is_state(), !s.in_use, std::cmp::Reverse(s.at)));
                self.chosen = before
                    .and_then(|id| saves.iter().position(|save| save.id == id))
                    .unwrap_or_else(|| self.chosen.min(saves.len().saturating_sub(1)));
                (self.saves, self.error) = (Some(saves), None);
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn current(&self) -> Option<&Save> {
        self.saves.as_ref()?.get(self.chosen)
    }

    fn use_it(&self) -> SaveFlow {
        match self.current() {
            Some(save) if !save.is_state() && !save.in_use => {
                SaveFlow::Ask(SaveAsk::Use { file: self.file.clone(), id: save.id })
            }
            _ => SaveFlow::Stay,
        }
    }

    fn delete(&mut self) -> SaveFlow {
        if !std::mem::replace(&mut self.deleting, true) {
            self.deleting = self.current().is_some();
            return SaveFlow::Stay;
        }
        self.deleting = false;
        self.current().map_or(SaveFlow::Stay, |save| {
            SaveFlow::Ask(SaveAsk::Delete { file: self.file.clone(), id: save.id })
        })
    }

    /// A button of a gamepad, or its key.
    pub fn press(&mut self, button: Button) -> SaveFlow {
        let count = self.saves.as_ref().map_or(0, Vec::len);
        match button {
            Button::South if self.deleting => return self.delete(),
            Button::South => return self.use_it(),
            Button::West => return self.delete(),
            Button::East if self.deleting => self.deleting = false,
            Button::East | Button::Start => return SaveFlow::Close,
            Button::Up if count > 0 => {
                (self.chosen, self.deleting) = ((self.chosen + count - 1) % count, false);
            }
            Button::Down if count > 0 => {
                (self.chosen, self.deleting) = ((self.chosen + 1) % count, false);
            }
            _ => {}
        }
        SaveFlow::Stay
    }

    /// A click or a tap.
    pub fn hit(&mut self, hit: SaveHit) -> SaveFlow {
        match hit {
            SaveHit::Row(at) => (self.chosen, self.deleting) = (at, false),
            SaveHit::Use => return self.use_it(),
            SaveHit::Delete => return self.delete(),
            SaveHit::Keep => self.deleting = false,
            SaveHit::Close | SaveHit::Outside => return SaveFlow::Close,
            SaveHit::Panel => {}
        }
        SaveFlow::Stay
    }
}

/// What a save is, in a word.
fn kind(save: &Save) -> &'static str {
    match save.kind.as_str() {
        "memcard" => "Memory card",
        "files" => "Saved games",
        "state" => "Savestate",
        _ => "Save",
    }
}

/// When something was, in words, and its day once that is longer ago.
pub fn when(at: i64, now: i64) -> String {
    let ago = (now - at).max(0);
    match ago {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", ago / 60),
        3600..86_400 => format!("{} h ago", ago / 3600),
        _ => {
            let days = ago / 86_400;
            let some = if days == 1 { "yesterday".into() } else { format!("{days} days ago") };
            format!("{some}, {}", day(at))
        }
    }
}

/// The day of a time in seconds since 1970 (UTC), as `19 Dec 2026`.
fn day(at: i64) -> String {
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    // Days since 1 March of the year 0, in cycles of 400 years.
    let days = at.div_euclid(86_400) + 719_468;
    let (cycle, of) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (of - of / 1460 + of / 36_524 - of / 146_096) / 365;
    let of = of - (365 * year + year / 4 - year / 100);
    let month = (5 * of + 2) / 153;
    let date = of - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + cycle * 400 + i64::from(month <= 2);
    format!("{date} {} {year}", MONTHS[month as usize - 1])
}

fn about(save: &Save) -> String {
    let mut parts = Vec::new();
    if !save.device.is_empty() {
        parts.push(save.device.clone());
    }
    parts.push(crate::home::bytes(save.size));
    if save.is_state() {
        parts.push(format!("{} {}", save.core, save.build).trim().to_owned());
        parts.push(save.note.clone());
    }
    parts.retain(|part| !part.is_empty());
    parts.join("  ·  ")
}

/// Draws the list over `area`.
pub fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    picker: &SavePicker,
    hits: &mut Vec<(Rect, SaveHit)>,
) {
    let c = &theme.colours;
    let now = forge_app::clock::unix_secs() as i64;
    canvas.fill(area, c.shade);
    hits.push((area, SaveHit::Outside));
    let count = picker.saves.as_ref().map_or(0, Vec::len);
    let (row_h, head_h, foot_h) = (58.0 * u, 70.0 * u, 64.0 * u);
    let w = (area.w * 0.7).clamp(460.0 * u, 720.0 * u).min(area.w - 24.0 * u);
    let body = (count.max(2) as f32 * row_h).min(area.h - 48.0 * u - head_h - foot_h).max(row_h);
    let h = head_h + body + foot_h;
    let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
    canvas.rounded(panel, 16.0 * u, c.panel);
    canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);
    hits.push((panel, SaveHit::Panel));

    let pad = 22.0 * u;
    let (x, inner) = (panel.x + pad, w - pad * 2.0);
    text.draw(canvas, (x, panel.y + 36.0 * u), ui::DATABASE, 20.0 * u, Face::Icons, c.accent);
    let title = format!("Saves  -  {}", picker.title);
    let title = text.fit(&title, 19.0 * u, Face::Bold, inner - 76.0 * u);
    text.draw(canvas, (x + 30.0 * u, panel.y + 36.0 * u), &title, 19.0 * u, Face::Bold, c.text);
    let close = Rect::new(panel.x + w - pad - 32.0 * u, panel.y + 14.0 * u, 32.0 * u, 32.0 * u);
    canvas.rounded(close, 8.0 * u, c.raised);
    let middle = |r: Rect, drop: f32| (r.x + r.w / 2.0, r.y + r.h / 2.0 + drop * u);
    text.draw_centred(canvas, middle(close, 6.0), ui::CLOSE, 16.0 * u, Face::Icons, c.text);
    hits.push((close, SaveHit::Close));
    let says = "Every device plays on with the one in use";
    let says = text.fit(says, 12.5 * u, Face::Regular, inner - 76.0 * u);
    text.draw(canvas, (x + 30.0 * u, panel.y + 55.0 * u), &says, 12.5 * u, Face::Regular, c.dim);

    let list = Rect::new(x, panel.y + head_h, inner, body);
    let note = match (&picker.error, &picker.saves) {
        (Some(e), _) => Some(format!("The saves did not come: {e}")),
        (None, None) => Some("Getting the saves...".into()),
        (None, Some(saves)) if saves.is_empty() => {
            Some("There are none yet. They come here when you play.".into())
        }
        _ => None,
    };
    if let Some(note) = note {
        let note = text.fit(&note, 14.0 * u, Face::Regular, inner);
        text.draw_centred(canvas, middle(list, 5.0), &note, 14.0 * u, Face::Regular, c.dim);
    }
    let room = (body / row_h).floor().max(1.0) as usize;
    let first = picker.chosen.saturating_sub(room - 1);
    for (at, save) in picker.saves.iter().flatten().enumerate().skip(first).take(room) {
        let y = list.y + (at - first) as f32 * row_h;
        let row = Rect::new(list.x, y, list.w, row_h - 6.0 * u);
        canvas.rounded(row, 10.0 * u, if at == picker.chosen { c.high } else { c.background });
        if at == picker.chosen {
            canvas.outline(row, 10.0 * u, 1.5 * u, c.accent);
        }
        let mut room = row.w - 28.0 * u;
        if save.in_use {
            let label = "IN USE";
            let width = text.width(label, 11.0 * u, Face::Bold) + 18.0 * u;
            let badge =
                Rect::new(row.x + row.w - width - 12.0 * u, row.y + 14.0 * u, width, 24.0 * u);
            canvas.rounded(badge, 8.0 * u, c.accent);
            let at = middle(badge, 4.0);
            text.draw_centred(canvas, at, label, 11.0 * u, Face::Bold, c.on_accent);
            room -= width + 12.0 * u;
        }
        let line = format!("{}  ·  {}", kind(save), when(save.at, now));
        let line = text.fit(&line, 15.0 * u, Face::Bold, room);
        let left = row.x + 14.0 * u;
        text.draw(canvas, (left, row.y + 22.0 * u), &line, 15.0 * u, Face::Bold, c.text);
        let under = about(save);
        let under = text.fit(&under, 12.5 * u, Face::Regular, room);
        text.draw(canvas, (left, row.y + 41.0 * u), &under, 12.5 * u, Face::Regular, c.dim);
        hits.push((row, SaveHit::Row(at)));
    }

    let Some(save) = picker.current() else { return };
    let foot = panel.y + h - foot_h + 14.0 * u;
    let mut right = panel.x + w - pad;
    let mut button = |label: &str, back: Rgba, front: Rgba, hit: SaveHit| {
        let width = text.width(label, 13.5 * u, Face::Bold) + 32.0 * u;
        let place = Rect::new(right - width, foot, width, 36.0 * u);
        canvas.rounded(place, 9.0 * u, back);
        text.draw_centred(canvas, middle(place, 5.0), label, 13.5 * u, Face::Bold, front);
        hits.push((place, hit));
        right -= width + 10.0 * u;
    };
    if picker.deleting {
        button("Delete for Good", c.danger, Rgba::hex(0xffffff), SaveHit::Delete);
        button("Keep It", c.raised, c.text, SaveHit::Keep);
        return;
    }
    if !save.is_state() && !save.in_use {
        button("Use This Save", c.accent, c.on_accent, SaveHit::Use);
    }
    button("Delete...", c.raised, c.danger, SaveHit::Delete);
}

/// Draws a server's saves by game, as the settings' page of them. A game that is pressed gives its
/// place in `games`.
#[allow(clippy::too_many_arguments)]
pub fn draw_games(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    games: Option<&Result<Vec<SavedGame>, String>>,
    chosen: Option<usize>,
    (scrolled, follow, most): (&mut f32, bool, &mut f32),
    hits: &mut Vec<(Rect, usize)>,
) {
    let c = &theme.colours;
    let now = forge_app::clock::unix_secs() as i64;
    let games = match games {
        Some(Ok(games)) if !games.is_empty() => games,
        other => {
            let (head, says) = match other {
                None => ("Saves on the server", "Getting them..."),
                Some(Err(e)) => ("The saves did not come", e.as_str()),
                Some(Ok(_)) => {
                    ("No saves yet", "They are kept on the server when you play, for every device.")
                }
            };
            let card = Rect::new(area.x, area.y, area.w, 74.0 * u);
            canvas.rounded(card, 10.0 * u, c.panel);
            let x = card.x + 16.0 * u;
            text.draw(canvas, (x, card.y + 30.0 * u), head, 15.0 * u, Face::Bold, c.text);
            let says = text.fit(says, 12.5 * u, Face::Regular, card.w - 32.0 * u);
            text.draw(canvas, (x, card.y + 52.0 * u), &says, 12.5 * u, Face::Regular, c.dim);
            *most = 0.0;
            return;
        }
    };
    let (row_h, step) = (60.0 * u, 68.0 * u);
    *most = (games.len() as f32 * step - area.h).max(0.0);
    if let Some(at) = chosen.filter(|_| follow) {
        let top = at as f32 * step;
        *scrolled = scrolled.clamp(top + row_h - area.h, top.max(0.0));
    }
    *scrolled = scrolled.clamp(0.0, *most);
    canvas.clip(area);
    for (at, game) in games.iter().enumerate() {
        let row = Rect::new(area.x, area.y + at as f32 * step - *scrolled, area.w, row_h);
        if row.y + row.h < area.y || row.y > area.y + area.h {
            continue;
        }
        canvas.rounded(row, 10.0 * u, c.panel);
        if chosen == Some(at) {
            canvas.outline(row, 10.0 * u, 2.0 * u, c.accent);
        }
        let label = crate::system(&game.system).map_or("", |at| crate::SYSTEMS[at].label);
        let side = text.width(label, 12.0 * u, Face::Regular) + 30.0 * u;
        let x = row.x + 16.0 * u;
        let name = text.fit(&game.name, 15.0 * u, Face::Bold, row.w - side - 16.0 * u);
        text.draw(canvas, (x, row.y + 25.0 * u), &name, 15.0 * u, Face::Bold, c.text);
        let end = (row.x + row.w - side + 14.0 * u, row.y + 25.0 * u);
        text.draw(canvas, end, label, 12.0 * u, Face::Regular, c.dim);
        let states = game.saves.iter().filter(|save| save.is_state()).count();
        let mut parts = Vec::new();
        if let Some(used) = game.saves.iter().find(|save| save.in_use) {
            parts.push(format!("in use: {}, {}", used.device, when(used.at, now)));
        }
        let some = |count: usize, one: &str| match count {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {one}s")),
        };
        parts.extend(some(game.saves.len() - states, "save"));
        parts.extend(some(states, "savestate"));
        let under = parts.join("  ·  ");
        let under = text.fit(&under, 12.5 * u, Face::Regular, row.w - 32.0 * u);
        text.draw(canvas, (x, row.y + 46.0 * u), &under, 12.5 * u, Face::Regular, c.dim);
        let (top, bottom) = (row.y.max(area.y), (row.y + row.h).min(area.y + area.h));
        hits.push((Rect::new(row.x, top, row.w, bottom - top), at));
    }
    canvas.unclip();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saves() -> Vec<Save> {
        let save = |id, kind: &str, at, in_use| Save {
            id,
            kind: kind.into(),
            at,
            in_use,
            ..Save::default()
        };
        vec![
            save(1, "state", 900, false),
            save(2, "battery", 500, false),
            save(3, "battery", 100, true),
        ]
    }

    #[test]
    fn another_save_is_taken_into_use_and_a_state_never_is() {
        let mut picker = SavePicker::new("f1".into(), "Game".into());
        assert_eq!(picker.press(Button::South), SaveFlow::Stay, "nothing came yet");
        assert_eq!(picker.press(Button::Down), SaveFlow::Stay);
        picker.came(Ok(saves()));
        let order: Vec<i64> = picker.saves.iter().flatten().map(|save| save.id).collect();
        assert_eq!(order, [3, 2, 1], "the one in use, the others, and then the states");
        assert_eq!(picker.press(Button::South), SaveFlow::Stay, "it is in use already");
        picker.press(Button::Down);
        let ask = SaveAsk::Use { file: "f1".into(), id: 2 };
        assert_eq!(picker.press(Button::South), SaveFlow::Ask(ask));
        picker.press(Button::Down);
        assert_eq!(picker.press(Button::South), SaveFlow::Stay);
        assert_eq!(picker.press(Button::East), SaveFlow::Close);
    }

    #[test]
    fn a_save_is_deleted_only_when_it_is_meant() {
        let mut picker = SavePicker::new("f1".into(), "Game".into());
        picker.came(Ok(saves()));
        assert_eq!(picker.hit(SaveHit::Delete), SaveFlow::Stay);
        assert!(picker.deleting);
        // To go to another one, or back, is not to mean it.
        picker.press(Button::Down);
        assert!(!picker.deleting);
        picker.press(Button::West);
        assert_eq!(picker.press(Button::East), SaveFlow::Stay);
        assert!(!picker.deleting);
        picker.press(Button::West);
        let ask = SaveAsk::Delete { file: "f1".into(), id: 2 };
        assert_eq!(picker.press(Button::West), SaveFlow::Ask(ask));
        // The choice stays where it was when the list comes again.
        picker.came(Ok(saves().into_iter().filter(|save| save.id != 2).collect()));
        assert_eq!(picker.current().map(|save| save.id), Some(1));
        picker.came(Ok(Vec::new()));
        assert_eq!(picker.press(Button::West), SaveFlow::Stay);
        assert!(!picker.deleting);
    }

    #[test]
    fn a_time_is_in_words_with_its_day() {
        assert_eq!(when(1000, 1010), "just now");
        assert_eq!(when(1000, 900), "just now", "another device's clock can be ahead");
        assert_eq!(when(0, 7300), "2 h ago");
        assert_eq!(when(1_797_638_400, 1_797_638_400 + 86_400), "yesterday, 19 Dec 2026");
        for (at, is) in [
            (0, "1 Jan 1970"),
            (951_782_400, "29 Feb 2000"),
            (1_709_164_800, "29 Feb 2024"),
            (1_735_603_200, "31 Dec 2024"),
        ] {
            assert_eq!(day(at), is);
        }
    }
}
