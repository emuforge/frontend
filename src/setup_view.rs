//! **How the settings screen is drawn**: [`crate::setup`]'s pages and rows, in a theme's colours,
//! sizes and places ([`crate::theme`]). It keeps only where things were drawn, for the mouse and
//! touch, and how far the rows are scrolled; what is shown is the screen's.

use crate::draw::{Canvas, Rect, Rgba, Text};
use crate::settings::Settings;
use crate::setup::{Kind, Part, Row, Setup};
use crate::theme::{Theme, Type};

/// What can be pointed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// A row, or a part of it.
    Row(usize, Part),
    /// "Back", at the top.
    Back,
    /// "Use this folder", in the browser.
    Use,
    /// "Places", in the browser.
    Places,
    /// The question's answer: `true` removes.
    Answer(bool),
    /// Outside of the question, which keeps the folder.
    Outside,
    /// The question's panel, which does nothing.
    Panel,
}

/// Where the screen was drawn, and how far its rows are scrolled.
#[derive(Debug, Default)]
pub struct SetupView {
    /// What can be pointed at, where it was last drawn: what was drawn last is over the rest.
    pub hits: Vec<(Rect, Hit)>,
    /// How far the rows are scrolled, in pixels.
    scrolled: f32,
    /// Whether the chosen row is kept in sight: not after the wheel or a drag moved the rows.
    follow: bool,
    /// The page that was drawn last, by its title: another page starts at its top.
    page: String,
}

impl SetupView {
    /// The chosen row is kept in sight again, as after a button.
    pub fn follow(&mut self) {
        self.follow = true;
    }

    /// The wheel or a finger moved the rows.
    pub fn scroll(&mut self, by: f32) {
        self.scrolled = (self.scrolled + by).max(0.0);
        self.follow = false;
    }

    /// What is at a point, if anything.
    pub fn hit(&self, at: (f32, f32)) -> Option<Hit> {
        self.hits.iter().rev().find(|(rect, _)| rect.contains(at)).map(|&(_, hit)| hit)
    }

    /// **Draws the screen.**
    pub fn draw(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        setup: &Setup,
        settings: &Settings,
    ) {
        let (c, s) = (&theme.colours, &theme.sizes);
        let size = canvas.size();
        let u = theme.unit(size);
        self.hits.clear();
        canvas.clear(c.background);
        let title = setup.title();
        if title != self.page {
            self.page = title.clone();
            self.scrolled = 0.0;
            self.follow = true;
        }

        // The top bar: the page's title, and Back.
        let bar = Rect::new(0.0, 0.0, size.0, s.top_bar * u);
        let gap = s.gap * u;
        let title_type = theme.types.title;
        let baseline = bar.y + bar.h / 2.0 + title_type.size * u * 0.35;
        draw_text(text, canvas, (gap * 1.5, baseline), &title, title_type, u, c.text);
        let back = if setup.browser().is_some() || !matches!(setup.page, crate::setup::Page::Main) {
            "Back"
        } else {
            "Back to the games"
        };
        let pill = self.pill(
            canvas,
            text,
            theme,
            u,
            (bar.w - gap * 1.25, bar.y + bar.h / 2.0),
            back,
            false,
        );
        self.hits.push((pill, Hit::Back));

        // The column of rows, not wider than the theme says.
        let width = (size.0 - 2.0 * gap).min(theme.places.column * u);
        let left = (size.0 - width) / 2.0;
        let bottom_bar = s.bottom_bar * u;
        let detail_type = theme.types.detail;
        let mut top = bar.h + gap * 0.5;
        let about = setup.about();
        if !about.is_empty() {
            let lines = text.wrap(&about, detail_type.size * u, detail_type.face, width, 2);
            for line in lines {
                top += detail_type.size * u * 1.4;
                draw_text(text, canvas, (left, top), &line, detail_type, u, c.dim);
            }
            top += gap * 0.75;
        }
        if let Some(browser) = setup.browser() {
            top = self.draw_location(canvas, text, theme, u, (left, top, width), browser);
        }
        // The chosen row's detail, over the bottom bar.
        let rows = setup.rows(settings);
        let chosen = setup.shown_chosen();
        let detail = rows.get(chosen).map(|r| r.detail.clone()).unwrap_or_default();
        let detail_h = detail_type.size * u * 2.6;
        let area = Rect::new(left, top, width, size.1 - top - bottom_bar - detail_h);
        self.draw_rows(canvas, text, theme, u, area, &rows, chosen);
        if !detail.is_empty() {
            let lines = text.wrap(&detail, detail_type.size * u, detail_type.face, width, 2);
            let mut y = area.y + area.h + detail_type.size * u * 1.3;
            for line in lines {
                draw_text(text, canvas, (left, y), &line, detail_type, u, c.dim);
                y += detail_type.size * u * 1.25;
            }
        }

        // The bottom bar: what the buttons do, or what was said.
        let bar = Rect::new(0.0, size.1 - bottom_bar, size.0, bottom_bar);
        canvas.fill(bar, c.panel);
        let hint = theme.types.hint;
        let baseline = bar.y + bar.h / 2.0 + hint.size * u * 0.35;
        let words = match &setup.said {
            Some(said) => said.clone(),
            None => setup
                .hints(settings)
                .iter()
                .map(|(button, what)| format!("{button}  {what}"))
                .collect::<Vec<_>>()
                .join("      "),
        };
        let words = text.fit(&words, hint.size * u, hint.face, bar.w - 3.0 * gap);
        draw_text(text, canvas, (gap * 1.5, baseline), &words, hint, u, c.dim);

        if let Some(confirm) = &setup.confirm {
            self.draw_confirm(canvas, text, theme, u, confirm);
        }
    }

    /// A pill with a label, its right edge at `x` and its middle at `y`, and where it is.
    #[allow(clippy::too_many_arguments)]
    fn pill(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        (right, middle): (f32, f32),
        label: &str,
        lit: bool,
    ) -> Rect {
        let kind = theme.types.button;
        let w = text.width(label, kind.size * u, kind.face) + 2.0 * theme.sizes.gap * u;
        let h = kind.size * u * 2.4;
        let pill = Rect::new(right - w, middle - h / 2.0, w, h);
        let (back, ink) = if lit {
            (theme.colours.accent, theme.colours.on_accent)
        } else {
            (theme.colours.raised, theme.colours.text)
        };
        canvas.rounded(pill, h / 2.0, back);
        let at = (pill.x + theme.sizes.gap * u, middle + kind.size * u * 0.35);
        draw_text(text, canvas, at, label, kind, u, ink);
        pill
    }

    /// The browser's location, what was typed, and its two buttons; says where the rows start.
    fn draw_location(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        (left, top, width): (f32, f32, f32),
        browser: &crate::browse::Browser,
    ) -> f32 {
        let (c, s) = (&theme.colours, &theme.sizes);
        let row = theme.types.row;
        let field = Rect::new(left, top, width, s.row * u * 0.85);
        canvas.rounded(field, s.radius * u, c.panel);
        let typing = !browser.typed.is_empty();
        if typing {
            canvas.outline(field, s.radius * u, s.line * u, c.accent);
        }
        let shown = if typing { browser.typed.clone() } else { browser.location() };
        let room = field.w - 2.0 * s.gap * u;
        // A long path shows its end, which is where the player is.
        let mut shown_text = shown.clone();
        while text.width(&shown_text, row.size * u, row.face) > room
            && shown_text.chars().count() > 1
        {
            shown_text = format!("…{}", shown_text.chars().skip(2).collect::<String>());
        }
        let baseline = field.y + field.h / 2.0 + row.size * u * 0.35;
        let x = field.x + s.gap * u;
        let drawn = draw_text(text, canvas, (x, baseline), &shown_text, row, u, c.text);
        if typing {
            let cursor =
                Rect::new(x + drawn + 2.0 * u, field.y + field.h * 0.25, s.line * u, field.h * 0.5);
            canvas.fill(cursor, c.accent);
        }
        let mut y = field.y + field.h + s.gap * u * 0.5;
        if let Some(error) = &browser.error {
            let kind = theme.types.detail;
            let error = text.fit(error, kind.size * u, kind.face, width);
            y += kind.size * u * 1.2;
            draw_text(text, canvas, (left, y), &error, kind, u, c.danger);
            y += kind.size * u * 0.6;
        }
        let middle = y + theme.types.button.size * u * 1.2;
        let right = left + width;
        if browser.at.is_some() {
            let pill = self.pill(canvas, text, theme, u, (right, middle), "Use this folder", true);
            self.hits.push((pill, Hit::Use));
            let places = self.pill(
                canvas,
                text,
                theme,
                u,
                (pill.x - s.gap * u * 0.5, middle),
                "Places",
                false,
            );
            self.hits.push((places, Hit::Places));
            let kind = theme.types.detail;
            let here = match browser.games_here {
                0 => "No games right here".to_owned(),
                1 => "1 game right here".to_owned(),
                n => format!("{n} games right here"),
            };
            draw_text(text, canvas, (left, middle + kind.size * u * 0.35), &here, kind, u, c.dim);
        }
        middle + theme.types.button.size * u * 1.2 + s.gap * u * 0.5
    }

    /// The rows, scrolled so that the chosen one is seen.
    #[allow(clippy::too_many_arguments)]
    fn draw_rows(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        area: Rect,
        rows: &[Row],
        chosen: usize,
    ) {
        let s = &theme.sizes;
        let heights: Vec<f32> = rows
            .iter()
            .map(|r| if r.kind == Kind::Heading { s.row * u * 0.75 } else { s.row * u })
            .collect();
        let tops: Vec<f32> = heights
            .iter()
            .scan(0.0, |y, h| {
                let top = *y;
                *y += h;
                Some(top)
            })
            .collect();
        let total: f32 = heights.iter().sum();
        if self.follow
            && let (Some(&top), Some(&h)) = (tops.get(chosen), heights.get(chosen))
        {
            // A heading just above the chosen row is seen with it.
            let above = if chosen > 0 && rows[chosen - 1].kind == Kind::Heading {
                heights[chosen - 1]
            } else {
                0.0
            };
            if top - above < self.scrolled {
                self.scrolled = top - above;
            } else if top + h > self.scrolled + area.h {
                self.scrolled = top + h - area.h;
            }
        }
        self.scrolled = self.scrolled.clamp(0.0, (total - area.h).max(0.0));
        canvas.clip(area);
        for (at, row) in rows.iter().enumerate() {
            let y = area.y + tops[at] - self.scrolled;
            if y + heights[at] < area.y || y > area.y + area.h {
                continue;
            }
            let place = Rect::new(area.x, y, area.w, heights[at]);
            self.draw_row(canvas, text, theme, u, place, row, at, at == chosen);
        }
        canvas.unclip();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        place: Rect,
        row: &Row,
        at: usize,
        chosen: bool,
    ) {
        let (c, s, types) = (&theme.colours, &theme.sizes, &theme.types);
        let gap = s.gap * u;
        if row.kind == Kind::Heading {
            let kind = types.heading;
            let baseline = place.y + place.h - kind.size * u * 0.45;
            draw_text(text, canvas, (place.x + gap * 0.25, baseline), &row.label, kind, u, c.dim);
            return;
        }
        let inner = Rect::new(place.x, place.y + 2.0 * u, place.w, place.h - 4.0 * u);
        if chosen {
            canvas.rounded(inner, s.radius * u, c.raised);
            let bar = Rect::new(inner.x, inner.y + inner.h * 0.2, 4.0 * u, inner.h * 0.6);
            canvas.rounded(bar, 2.0 * u, c.accent);
        }
        if let Kind::Region(_, true) = row.kind {
            canvas.outline(inner, s.radius * u, s.line * u, c.accent);
        }
        self.hits.push((inner, Hit::Row(at, Part::Row)));
        let middle = inner.y + inner.h / 2.0;
        let kind = types.row;
        let baseline = middle + kind.size * u * 0.35;
        let mut x = inner.x + gap;
        if let Kind::Region(number, _) = row.kind {
            let label = format!("{number}");
            draw_text(text, canvas, (x, baseline), &label, types.button, u, c.dim);
            x += gap * 2.0;
        }
        // What is on the right comes first, so the label is cut to the room that is left.
        let mut right = inner.x + inner.w - gap;
        let value_type = types.detail;
        let value_base = middle + value_type.size * u * 0.35;
        match &row.kind {
            Kind::Switch(on) => {
                let w = 44.0 * u;
                let h = 24.0 * u;
                let track = Rect::new(right - w, middle - h / 2.0, w, h);
                canvas.rounded(track, h / 2.0, if *on { c.accent } else { c.high });
                let knob = h - 6.0 * u;
                let kx = if *on { track.x + w - knob - 3.0 * u } else { track.x + 3.0 * u };
                canvas.rounded(
                    Rect::new(kx, middle - knob / 2.0, knob, knob),
                    knob / 2.0,
                    c.on_accent,
                );
                right = track.x - gap * 0.5;
                let words = if *on { "On" } else { "Off" };
                let w = text.width(words, value_type.size * u, value_type.face);
                draw_text(text, canvas, (right - w, value_base), words, value_type, u, c.dim);
                right -= w + gap;
            }
            Kind::Choice => {
                let words = format!("‹  {}  ›", row.value);
                let w = text.width(&words, kind.size * u, kind.face);
                draw_text(
                    text,
                    canvas,
                    (right - w, baseline),
                    &words,
                    kind,
                    u,
                    if chosen { c.text } else { c.dim },
                );
                right -= w + gap;
            }
            Kind::Folder => {
                let pill = self.pill(canvas, text, theme, u, (right, middle), "Remove", false);
                if chosen {
                    canvas.outline(pill, pill.h / 2.0, s.line * u * 0.75, c.danger);
                }
                self.hits.push((pill, Hit::Row(at, Part::Remove)));
                right = pill.x - gap;
            }
            Kind::Region(..) if chosen => {
                let down = self.pill(canvas, text, theme, u, (right, middle), "Down", false);
                self.hits.push((down, Hit::Row(at, Part::Down)));
                let up =
                    self.pill(canvas, text, theme, u, (down.x - gap * 0.5, middle), "Up", false);
                self.hits.push((up, Hit::Row(at, Part::Up)));
                right = up.x - gap;
            }
            Kind::Opens => {
                let w = text.width("›", kind.size * u, kind.face);
                draw_text(text, canvas, (right - w, baseline), "›", kind, u, c.dim);
                right -= w + gap * 0.75;
            }
            _ => {}
        }
        if !row.value.is_empty() && row.kind != Kind::Choice {
            let room = ((right - x) * 0.5).max(0.0);
            let value = text.fit(&row.value, value_type.size * u, value_type.face, room);
            let w = text.width(&value, value_type.size * u, value_type.face);
            draw_text(text, canvas, (right - w, value_base), &value, value_type, u, c.dim);
            right -= w + gap;
        }
        let ink = if row.kind == Kind::Fixed { c.dim } else { c.text };
        let label = text.fit(&row.label, kind.size * u, kind.face, (right - x).max(0.0));
        draw_text(text, canvas, (x, baseline), &label, kind, u, ink);
    }

    fn draw_confirm(
        &mut self,
        canvas: &mut Canvas<'_>,
        text: &mut Text,
        theme: &Theme,
        u: f32,
        confirm: &crate::setup::Confirm,
    ) {
        let (c, s) = (&theme.colours, &theme.sizes);
        let size = canvas.size();
        let all = Rect::new(0.0, 0.0, size.0, size.1);
        canvas.fill(all, c.shade);
        self.hits.push((all, Hit::Outside));
        let (share, least) = theme.places.dialog;
        let w = (size.0 * share).max(least * u).min(size.0 - 2.0 * s.gap * u);
        let gap = s.gap * u;
        let heading = theme.types.heading;
        let detail = theme.types.detail;
        let lines = text.wrap(&confirm.detail, detail.size * u, detail.face, w - 2.0 * gap, 3);
        let h = gap * 3.0
            + heading.size * u * 1.5
            + lines.len() as f32 * detail.size * u * 1.4
            + s.row * u;
        let panel = Rect::new((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h);
        canvas.rounded(panel, s.panel_radius * u, c.panel);
        canvas.outline(panel, s.panel_radius * u, 1.5 * u, c.high);
        // Only the buttons answer.
        self.hits.push((panel, Hit::Panel));
        let mut y = panel.y + gap + heading.size * u * 1.1;
        let question = text.fit(&confirm.question, heading.size * u, heading.face, w - 2.0 * gap);
        draw_text(text, canvas, (panel.x + gap, y), &question, heading, u, c.text);
        y += gap * 0.5;
        for line in lines {
            y += detail.size * u * 1.4;
            draw_text(text, canvas, (panel.x + gap, y), &line, detail, u, c.dim);
        }
        let middle = panel.y + panel.h - gap - s.row * u * 0.4;
        let right = panel.x + panel.w - gap;
        let remove = self.pill(canvas, text, theme, u, (right, middle), "Remove", confirm.yes);
        if confirm.yes {
            canvas.rounded(remove, remove.h / 2.0, c.danger);
            let kind = theme.types.button;
            let at = (remove.x + gap, middle + kind.size * u * 0.35);
            draw_text(text, canvas, at, "Remove", kind, u, c.on_accent);
        }
        self.hits.push((remove, Hit::Answer(true)));
        let keep =
            self.pill(canvas, text, theme, u, (remove.x - gap * 0.5, middle), "Keep", !confirm.yes);
        self.hits.push((keep, Hit::Answer(false)));
    }
}

/// Draws text of a kind at a size of the theme's, and says how wide it was.
fn draw_text(
    text: &mut Text,
    canvas: &mut Canvas<'_>,
    at: (f32, f32),
    words: &str,
    kind: Type,
    u: f32,
    colour: Rgba,
) -> f32 {
    text.draw(canvas, at, words, kind.size * u, kind.face, colour)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::Facts;
    use crate::theme::THEME;

    #[test]
    fn every_page_is_drawn_and_its_rows_can_be_pointed_at() {
        let settings = Settings::default();
        let setup = Setup::new(Facts { data: "/data".into(), ..Facts::default() });
        let mut view = SetupView::default();
        let mut pixels = vec![0u8; 960 * 720 * 4];
        let mut canvas = Canvas::new(&mut pixels, (960, 720));
        let mut text = Text::new();
        view.draw(&mut canvas, &mut text, THEME, &setup, &settings);
        assert!(view.hits.iter().any(|(_, h)| *h == Hit::Back));
        let rows = setup.rows(&settings);
        let row = view.hits.iter().find(|(_, h)| *h == Hit::Row(1, Part::Row)).expect("a row");
        let middle = (row.0.x + row.0.w / 2.0, row.0.y + row.0.h / 2.0);
        assert_eq!(view.hit(middle), Some(Hit::Row(1, Part::Row)));
        assert!(rows.len() > 8);
        assert!(pixels.chunks(4).any(|p| p[0] > 200), "text was drawn");
    }
}
