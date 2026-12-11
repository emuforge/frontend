//! **Metadata curation overlays and status bars** for the home screen:
//! - Floating right-click / action context menus for games and system tabs
//! - Manual Metadata Editor modal (persists to SQLite `meta_player`)
//! - Interactive Re-Search Picker modal (REG-Vault and IGDB candidate search)
//! - Persistent REG-Vault 1,000 calls/day quota bar and live batch scrape progress bar

use crate::draw::{Canvas, Face, Rect, Rgba, Text};
use crate::icons::{prompt, ui};
use crate::meta::{Candidate, Facts, PlayerEdit, ProviderChoice, ScrapeProgress};
use crate::theme::Theme;

/// One item in a floating context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextAction {
    /// Play the chosen game.
    Play,
    /// Scrape metadata for this single title with the active provider.
    ScrapeTitle,
    /// Open the interactive Re-search Metadata dialog.
    ResearchTitle,
    /// Open the Manual Metadata Editor dialog.
    EditMetadata,
    /// Open the Versions & Core picker.
    Versions,
    /// Clear manual player edits for this title.
    ResetEdits,
    /// Scrape missing metadata for one system (or all systems if `None`).
    ScrapeSystemMissing(Option<usize>),
    /// Re-scrape all titles for one system (or all systems if `None`).
    ScrapeSystemAll(Option<usize>),
}

/// Floating context menu state.
#[derive(Clone, Debug)]
pub struct ContextMenu {
    /// Anchor position in window pixels (clamped into viewport when drawn).
    pub at: (f32, f32),
    /// Menu heading (game title or system name).
    pub heading: String,
    /// Entries: `(icon, label, action, danger)`.
    pub items: Vec<(&'static str, String, ContextAction, bool)>,
    /// Highlighted row index for keyboard/gamepad navigation.
    pub chosen: usize,
}

impl ContextMenu {
    /// Context menu for a single game.
    pub fn for_game(
        at: (f32, f32),
        title: String,
        has_versions: bool,
        has_player_edits: bool,
    ) -> Self {
        let mut items = vec![
            (ui::PLAY, "Play".into(), ContextAction::Play, false),
            (ui::CLOUD_DOWN, "Scrape Metadata".into(), ContextAction::ScrapeTitle, false),
            (ui::SEARCH, "Re-search Metadata...".into(), ContextAction::ResearchTitle, false),
            (ui::EDIT, "Edit Metadata...".into(), ContextAction::EditMetadata, false),
        ];
        if has_versions {
            items.push((ui::SLIDERS, "Versions & Core...".into(), ContextAction::Versions, false));
        }
        if has_player_edits {
            items.push((ui::TRASH, "Reset Manual Edits".into(), ContextAction::ResetEdits, true));
        }
        Self { at, heading: title, items, chosen: 0 }
    }

    /// Context menu for a system tab (or All Games when `system` is `None`).
    pub fn for_system(at: (f32, f32), label: String, system: Option<usize>) -> Self {
        Self {
            at,
            heading: label,
            items: vec![
                (
                    ui::CLOUD_DOWN,
                    "Scrape Missing Metadata".into(),
                    ContextAction::ScrapeSystemMissing(system),
                    false,
                ),
                (
                    ui::REFRESH,
                    "Re-scrape All Titles".into(),
                    ContextAction::ScrapeSystemAll(system),
                    false,
                ),
            ],
            chosen: 0,
        }
    }
}

/// Hit targets inside the floating context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextHit {
    /// One menu row.
    Item(usize),
    /// Clicked outside the menu to dismiss.
    Outside,
}

/// Draws the floating context menu and appends hit rectangles.
pub fn draw_context_menu(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    viewport: Rect,
    menu: &ContextMenu,
    hits: &mut Vec<(Rect, ContextHit)>,
) {
    let c = &theme.colours;
    hits.push((viewport, ContextHit::Outside));
    let w = (280.0 * u).min(viewport.w - 24.0 * u);
    let row_h = 40.0 * u;
    let head_h = 34.0 * u;
    let pad = 8.0 * u;
    let h = head_h + menu.items.len() as f32 * row_h + pad * 2.0;
    let x = menu.at.0.clamp(viewport.x + 8.0 * u, (viewport.x + viewport.w - w - 8.0 * u).max(8.0));
    let y = menu.at.1.clamp(viewport.y + 8.0 * u, (viewport.y + viewport.h - h - 8.0 * u).max(8.0));
    let panel = Rect::new(x, y, w, h);
    // Drop shadow
    canvas.rounded(
        Rect::new(panel.x + 4.0 * u, panel.y + 6.0 * u, panel.w, panel.h),
        12.0 * u,
        Rgba(0, 0, 0, 120),
    );
    canvas.rounded(panel, 12.0 * u, c.panel);
    canvas.outline(panel, 12.0 * u, 1.5 * u, c.high);

    let head = text.fit(&menu.heading, 13.0 * u, Face::Bold, w - 28.0 * u);
    text.draw(canvas, (panel.x + 14.0 * u, panel.y + 23.0 * u), &head, 13.0 * u, Face::Bold, c.dim);
    canvas.fill(Rect::new(panel.x + 10.0 * u, panel.y + head_h, panel.w - 20.0 * u, 1.0), c.high);

    for (i, (icon, label, _, danger)) in menu.items.iter().enumerate() {
        let ry = panel.y + head_h + pad + i as f32 * row_h;
        let row = Rect::new(panel.x + 6.0 * u, ry, panel.w - 12.0 * u, row_h - 2.0 * u);
        if i == menu.chosen {
            canvas.rounded(row, 8.0 * u, if *danger { c.danger } else { c.accent });
        }
        let ink = if i == menu.chosen {
            c.on_accent
        } else if *danger {
            c.danger
        } else {
            c.text
        };
        let by = row.y + row.h * 0.66;
        text.draw(canvas, (row.x + 12.0 * u, by), icon, 17.0 * u, Face::Icons, ink);
        let fitted = text.fit(label, 15.0 * u, Face::Regular, row.w - 46.0 * u);
        text.draw(canvas, (row.x + 38.0 * u, by), &fitted, 15.0 * u, Face::Regular, ink);
        hits.push((row, ContextHit::Item(i)));
    }
}

/// Editable fields in the Manual Metadata Editor.
pub const EDIT_FIELDS: [&str; 7] =
    ["Title", "Year", "Developer", "Publisher", "Genres", "Players", "Description"];

/// State of the Manual Metadata Editor modal.
#[derive(Clone, Debug)]
pub struct EditModal {
    /// Game name shown in the dialog heading.
    pub original_name: String,
    /// Editable values (in [`EDIT_FIELDS`] order).
    pub edit: PlayerEdit,
    /// Focused field index (0..7).
    pub field: usize,
}

impl EditModal {
    /// Creates an editor pre-populated with current facts / name.
    pub fn new(display_name: &str, facts: Option<&Facts>, list_publisher: Option<&str>) -> Self {
        let edit = PlayerEdit {
            title: facts
                .and_then(|f| f.title.as_ref())
                .map(|t| t.value.clone())
                .unwrap_or_else(|| display_name.to_owned()),
            year: facts
                .and_then(|f| f.year.as_ref())
                .map(|y| y.value.to_string())
                .unwrap_or_default(),
            developer: facts
                .and_then(|f| f.developer.as_ref())
                .map(|d| d.value.clone())
                .unwrap_or_default(),
            publisher: facts
                .and_then(|f| f.publisher.as_ref())
                .map(|p| p.value.clone())
                .or_else(|| list_publisher.map(str::to_owned))
                .unwrap_or_default(),
            genres: facts
                .and_then(|f| f.genres.as_ref())
                .map(|g| g.value.join(", "))
                .unwrap_or_default(),
            players: facts
                .and_then(|f| f.players.as_ref())
                .map(|p| p.value.to_string())
                .unwrap_or_default(),
            description: facts
                .and_then(|f| f.description.as_ref())
                .map(|d| d.value.clone())
                .unwrap_or_default(),
        };
        Self { original_name: display_name.to_owned(), edit, field: 0 }
    }

    /// Mutable access to the currently focused field string.
    pub fn active_mut(&mut self) -> &mut String {
        match self.field {
            0 => &mut self.edit.title,
            1 => &mut self.edit.year,
            2 => &mut self.edit.developer,
            3 => &mut self.edit.publisher,
            4 => &mut self.edit.genres,
            5 => &mut self.edit.players,
            _ => &mut self.edit.description,
        }
    }

    /// Read access to field `i`.
    pub fn value(&self, i: usize) -> &str {
        match i {
            0 => &self.edit.title,
            1 => &self.edit.year,
            2 => &self.edit.developer,
            3 => &self.edit.publisher,
            4 => &self.edit.genres,
            5 => &self.edit.players,
            _ => &self.edit.description,
        }
    }

    /// Appends typed text to the active field (numeric-only for Year and Players).
    pub fn push_str(&mut self, text: &str) {
        let numeric = matches!(self.field, 1 | 5);
        let limit = if self.field == 6 {
            600
        } else if numeric {
            4
        } else {
            120
        };
        let s = self.active_mut();
        for ch in text.chars() {
            if numeric && !ch.is_ascii_digit() {
                continue;
            }
            if s.chars().count() < limit {
                s.push(ch);
            }
        }
    }
}

/// Hit targets inside the Manual Metadata Editor modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditHit {
    /// Focus field `i`.
    Field(usize),
    /// Save changes.
    Save,
    /// Reset all manual edits to provider defaults.
    Reset,
    /// Close without saving.
    Cancel,
    /// Clicked backdrop.
    Outside,
}

/// Draws the Manual Metadata Editor modal.
pub fn draw_edit_modal(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    modal: &EditModal,
    hits: &mut Vec<(Rect, EditHit)>,
) {
    let c = &theme.colours;
    canvas.fill(area, c.shade);
    hits.push((area, EditHit::Outside));

    let w = (area.w * 0.72).clamp(520.0 * u, 760.0 * u).min(area.w - 32.0 * u);
    let h = (530.0 * u).min(area.h - 28.0 * u);
    let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
    canvas.rounded(panel, 16.0 * u, c.panel);
    canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);

    let pad = 22.0 * u;
    text.draw(
        canvas,
        (panel.x + pad, panel.y + 38.0 * u),
        ui::EDIT,
        22.0 * u,
        Face::Icons,
        c.accent,
    );
    let heading = text.fit(
        &format!("Edit Metadata  -  {}", modal.original_name),
        20.0 * u,
        Face::Bold,
        w - pad * 2.0 - 34.0 * u,
    );
    text.draw(
        canvas,
        (panel.x + pad + 30.0 * u, panel.y + 38.0 * u),
        &heading,
        20.0 * u,
        Face::Bold,
        c.text,
    );

    let label_w = 115.0 * u;
    let mut y = panel.y + 62.0 * u;
    for (i, label) in EDIT_FIELDS.iter().enumerate() {
        let is_desc = i == 6;
        let box_h = if is_desc { 88.0 * u } else { 38.0 * u };
        let focused = modal.field == i;
        text.draw(
            canvas,
            (panel.x + pad, y + 25.0 * u),
            label,
            15.0 * u,
            Face::Bold,
            if focused { c.accent } else { c.dim },
        );
        let field_rect = Rect::new(panel.x + pad + label_w, y, w - pad * 2.0 - label_w, box_h);
        canvas.rounded(field_rect, 8.0 * u, c.raised);
        canvas.outline(
            field_rect,
            8.0 * u,
            if focused { 2.0 * u } else { 1.0 * u },
            if focused { c.accent } else { c.high },
        );
        let val = modal.value(i);
        if is_desc {
            let lines = text.wrap(val, 14.0 * u, Face::Regular, field_rect.w - 20.0 * u, 3);
            for (li, line) in lines.iter().enumerate() {
                text.draw(
                    canvas,
                    (field_rect.x + 10.0 * u, field_rect.y + 22.0 * u + li as f32 * 20.0 * u),
                    line,
                    14.0 * u,
                    Face::Regular,
                    c.text,
                );
            }
            if focused {
                let last_y =
                    field_rect.y + 22.0 * u + lines.len().saturating_sub(1) as f32 * 20.0 * u;
                let last_w = lines.last().map_or(0.0, |l| text.width(l, 14.0 * u, Face::Regular));
                canvas.fill(
                    Rect::new(
                        field_rect.x + 12.0 * u + last_w,
                        last_y - 13.0 * u,
                        2.0 * u,
                        16.0 * u,
                    ),
                    c.accent,
                );
            }
        } else {
            let shown = text.fit(val, 15.0 * u, Face::Regular, field_rect.w - 24.0 * u);
            let tw = text.draw(
                canvas,
                (field_rect.x + 12.0 * u, field_rect.y + 24.0 * u),
                &shown,
                15.0 * u,
                Face::Regular,
                c.text,
            );
            if focused {
                canvas.fill(
                    Rect::new(
                        field_rect.x + 14.0 * u + tw,
                        field_rect.y + 9.0 * u,
                        2.0 * u,
                        20.0 * u,
                    ),
                    c.accent,
                );
            }
        }
        hits.push((field_rect, EditHit::Field(i)));
        y += box_h + 10.0 * u;
    }

    // Bottom action buttons: Reset on left, Cancel + Save on right.
    let btn_y = panel.y + panel.h - 54.0 * u;
    let btn_h = 36.0 * u;
    let draw_btn = |canvas: &mut Canvas<'_>,
                    text: &mut Text,
                    rect: Rect,
                    icon: &str,
                    label: &str,
                    bg: Rgba,
                    fg: Rgba| {
        canvas.rounded(rect, 9.0 * u, bg);
        let iw = text.width(icon, 16.0 * u, Face::Icons);
        let lw = text.width(label, 15.0 * u, Face::Bold);
        let total = iw + 7.0 * u + lw;
        let sx = rect.x + (rect.w - total) / 2.0;
        let by = rect.y + rect.h * 0.66;
        text.draw(canvas, (sx, by), icon, 16.0 * u, Face::Icons, fg);
        text.draw(canvas, (sx + iw + 7.0 * u, by), label, 15.0 * u, Face::Bold, fg);
    };
    let reset_r = Rect::new(panel.x + pad, btn_y, 168.0 * u, btn_h);
    draw_btn(canvas, text, reset_r, ui::TRASH, "Reset Edits", c.raised, c.danger);
    hits.push((reset_r, EditHit::Reset));

    let save_r = Rect::new(panel.x + panel.w - pad - 118.0 * u, btn_y, 118.0 * u, btn_h);
    draw_btn(canvas, text, save_r, ui::CHECK, "Save", c.accent, c.on_accent);
    hits.push((save_r, EditHit::Save));

    let cancel_r = Rect::new(save_r.x - 108.0 * u, btn_y, 98.0 * u, btn_h);
    draw_btn(canvas, text, cancel_r, ui::CLOSE, "Cancel", c.raised, c.text);
    hits.push((cancel_r, EditHit::Cancel));
}

/// State of the Interactive Re-Search Metadata modal.
#[derive(Clone, Debug)]
pub struct ResearchModal {
    /// Title of the game being matched.
    pub game_name: String,
    /// Editable search query.
    pub query: String,
    /// Selected provider to query.
    pub provider: ProviderChoice,
    /// Whether a search request is currently in flight.
    pub loading: bool,
    /// Returned candidates.
    pub results: Vec<Candidate>,
    /// Error message, if the search failed.
    pub error: Option<String>,
    /// Selected candidate row.
    pub chosen: usize,
    /// Whether the query input box is focused for typing.
    pub typing: bool,
}

impl ResearchModal {
    /// Creates a new Re-Search modal prefilled with the game's base name.
    pub fn new(game_name: String, provider: ProviderChoice) -> Self {
        Self {
            query: game_name.clone(),
            game_name,
            provider,
            loading: true,
            results: Vec::new(),
            error: None,
            chosen: 0,
            typing: false,
        }
    }
}

/// Hit targets inside the Interactive Re-Search modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResearchHit {
    /// Focus the query input box.
    QueryBox,
    /// Switch provider.
    Provider(ProviderChoice),
    /// Run search now.
    SearchNow,
    /// Pick candidate `i`.
    Candidate(usize),
    /// Close dialog.
    Close,
    /// Backdrop click.
    Outside,
}

/// Draws the Interactive Re-Search Picker modal.
pub fn draw_research_modal(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    modal: &ResearchModal,
    hits: &mut Vec<(Rect, ResearchHit)>,
) {
    let c = &theme.colours;
    canvas.fill(area, c.shade);
    hits.push((area, ResearchHit::Outside));

    let w = (area.w * 0.74).clamp(540.0 * u, 780.0 * u).min(area.w - 32.0 * u);
    let h = (520.0 * u).min(area.h - 28.0 * u);
    let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
    canvas.rounded(panel, 16.0 * u, c.panel);
    canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);

    let pad = 22.0 * u;
    text.draw(
        canvas,
        (panel.x + pad, panel.y + 38.0 * u),
        ui::SEARCH,
        21.0 * u,
        Face::Icons,
        c.accent,
    );
    let title = text.fit(
        &format!("Re-search Metadata  -  {}", modal.game_name),
        20.0 * u,
        Face::Bold,
        w - pad * 2.0 - 70.0 * u,
    );
    text.draw(
        canvas,
        (panel.x + pad + 30.0 * u, panel.y + 38.0 * u),
        &title,
        20.0 * u,
        Face::Bold,
        c.text,
    );
    let close_r =
        Rect::new(panel.x + panel.w - pad - 32.0 * u, panel.y + 16.0 * u, 32.0 * u, 32.0 * u);
    canvas.rounded(close_r, 8.0 * u, c.raised);
    text.draw_centred(
        canvas,
        (close_r.x + close_r.w / 2.0, close_r.y + 22.0 * u),
        ui::CLOSE,
        16.0 * u,
        Face::Icons,
        c.text,
    );
    hits.push((close_r, ResearchHit::Close));

    // Query row + Search button
    let qy = panel.y + 58.0 * u;
    let search_btn_w = 104.0 * u;
    let qbox = Rect::new(panel.x + pad, qy, w - pad * 2.0 - search_btn_w - 10.0 * u, 40.0 * u);
    canvas.rounded(qbox, 9.0 * u, c.raised);
    canvas.outline(
        qbox,
        9.0 * u,
        if modal.typing { 2.0 * u } else { 1.0 * u },
        if modal.typing { c.accent } else { c.high },
    );
    let shown = text.fit(&modal.query, 16.0 * u, Face::Regular, qbox.w - 24.0 * u);
    let tw = text.draw(
        canvas,
        (qbox.x + 12.0 * u, qbox.y + 26.0 * u),
        &shown,
        16.0 * u,
        Face::Regular,
        c.text,
    );
    if modal.typing {
        canvas.fill(
            Rect::new(qbox.x + 14.0 * u + tw, qbox.y + 10.0 * u, 2.0 * u, 20.0 * u),
            c.accent,
        );
    }
    hits.push((qbox, ResearchHit::QueryBox));

    let sbtn = Rect::new(qbox.x + qbox.w + 10.0 * u, qy, search_btn_w, 40.0 * u);
    canvas.rounded(sbtn, 9.0 * u, c.accent);
    text.draw_centred(
        canvas,
        (sbtn.x + sbtn.w / 2.0, sbtn.y + 26.0 * u),
        "Search",
        15.0 * u,
        Face::Bold,
        c.on_accent,
    );
    hits.push((sbtn, ResearchHit::SearchNow));

    // Provider selector pills
    let py = qy + 50.0 * u;
    let mut px = panel.x + pad;
    text.draw(canvas, (px, py + 21.0 * u), "Provider:", 14.0 * u, Face::Bold, c.dim);
    px += 78.0 * u;
    for prov in [ProviderChoice::RegVault, ProviderChoice::Igdb] {
        let label = prov.label();
        let pw = text.width(label, 14.0 * u, Face::Bold) + 26.0 * u;
        let pr = Rect::new(px, py, pw, 30.0 * u);
        let active = modal.provider == prov;
        canvas.rounded(pr, 8.0 * u, if active { c.accent } else { c.raised });
        text.draw_centred(
            canvas,
            (pr.x + pr.w / 2.0, pr.y + 20.0 * u),
            label,
            14.0 * u,
            Face::Bold,
            if active { c.on_accent } else { c.text },
        );
        hits.push((pr, ResearchHit::Provider(prov)));
        px += pw + 10.0 * u;
    }

    // Results area
    let list = Rect::new(
        panel.x + pad,
        py + 42.0 * u,
        w - pad * 2.0,
        panel.y + panel.h - (py + 42.0 * u) - 38.0 * u,
    );
    canvas.rounded(list, 10.0 * u, c.background);
    if modal.loading {
        text.draw_centred(
            canvas,
            (list.x + list.w / 2.0, list.y + list.h * 0.45),
            &format!("Searching {}...", modal.provider.label()),
            17.0 * u,
            Face::Regular,
            c.dim,
        );
    } else if let Some(err) = &modal.error {
        let lines = text.wrap(err, 15.0 * u, Face::Regular, list.w - 32.0 * u, 3);
        for (i, line) in lines.iter().enumerate() {
            text.draw_centred(
                canvas,
                (list.x + list.w / 2.0, list.y + list.h * 0.42 + i as f32 * 22.0 * u),
                line,
                15.0 * u,
                Face::Regular,
                c.danger,
            );
        }
    } else if modal.results.is_empty() {
        text.draw_centred(
            canvas,
            (list.x + list.w / 2.0, list.y + list.h * 0.45),
            "No matches found. Edit the search text or try another provider.",
            15.0 * u,
            Face::Regular,
            c.dim,
        );
    } else {
        let row_h = 54.0 * u;
        let max_rows = (list.h / row_h).floor().max(1.0) as usize;
        let first = modal.chosen.saturating_sub(max_rows.saturating_sub(1));
        canvas.clip(list);
        for (idx, cand) in modal.results.iter().enumerate().skip(first).take(max_rows) {
            let ry = list.y + 6.0 * u + (idx - first) as f32 * row_h;
            let row = Rect::new(list.x + 8.0 * u, ry, list.w - 16.0 * u, row_h - 4.0 * u);
            let sel = idx == modal.chosen;
            if sel {
                canvas.rounded(row, 8.0 * u, c.high);
            }
            let year_str = cand.year.map(|y| format!(" ({y})")).unwrap_or_default();
            let head = text.fit(
                &format!("{}{year_str}", cand.title),
                16.0 * u,
                Face::Bold,
                row.w - 24.0 * u,
            );
            text.draw(
                canvas,
                (row.x + 12.0 * u, row.y + 22.0 * u),
                &head,
                16.0 * u,
                Face::Bold,
                c.text,
            );
            if !cand.subtitle.is_empty() {
                let sub = text.fit(&cand.subtitle, 13.0 * u, Face::Regular, row.w - 24.0 * u);
                text.draw(
                    canvas,
                    (row.x + 12.0 * u, row.y + 40.0 * u),
                    &sub,
                    13.0 * u,
                    Face::Regular,
                    c.dim,
                );
            }
            hits.push((row, ResearchHit::Candidate(idx)));
        }
        canvas.unclip();
    }

    // Bottom hint inside modal
    let hy = panel.y + panel.h - 14.0 * u;
    let mut hx = panel.x + pad;
    hx += text.draw(canvas, (hx, hy), prompt::A, 15.0 * u, Face::Prompts, c.accent);
    hx += text.draw(canvas, (hx + 4.0 * u, hy), " Apply Match    ", 13.0 * u, Face::Regular, c.dim)
        + 4.0 * u;
    hx += text.draw(canvas, (hx, hy), prompt::B, 15.0 * u, Face::Prompts, c.dim);
    text.draw(canvas, (hx + 4.0 * u, hy), " Close", 13.0 * u, Face::Regular, c.dim);
}

/// Hit targets inside the REG-Vault quota / scrape status bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaBarHit {
    /// Trigger manual scrape of the current tab/system.
    ScrapeCurrent,
    /// Cancel active scrape batch.
    CancelScrape,
    /// Jump to Settings -> Metadata to link IGDB.
    OpenMetaSettings,
}

/// Draws the persistent **REG-Vault 1,000 calls/day** status bar (and/or active batch scrape
/// progress bar) right below the top bar.
#[allow(clippy::too_many_arguments)]
pub fn draw_quota_bar(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    bar: Rect,
    provider: ProviderChoice,
    used: u32,
    limit: u32,
    progress: Option<&ScrapeProgress>,
    scrape_label: &str,
    hits: &mut Vec<(Rect, QuotaBarHit)>,
) {
    let c = &theme.colours;
    canvas.rounded(bar, 10.0 * u, c.panel);
    canvas.outline(bar, 10.0 * u, 1.0 * u, c.high);
    let by = bar.y + bar.h * 0.66;

    // Right side: either Cancel button (while scraping) or "Scrape <System>" + "Providers" buttons.
    let mut right = bar.x + bar.w - 10.0 * u;
    if progress.is_some_and(|p| p.active) {
        let cw = 90.0 * u;
        let cancel_r = Rect::new(right - cw, bar.y + 6.0 * u, cw, bar.h - 12.0 * u);
        canvas.rounded(cancel_r, 7.0 * u, c.danger);
        text.draw_centred(
            canvas,
            (cancel_r.x + cancel_r.w / 2.0, by - 1.0 * u),
            "Cancel",
            13.0 * u,
            Face::Bold,
            c.on_accent,
        );
        hits.push((cancel_r, QuotaBarHit::CancelScrape));
        right = cancel_r.x - 10.0 * u;
    } else {
        let prov_txt = if provider == ProviderChoice::RegVault { "Link IGDB" } else { "Providers" };
        let pw = text.width(prov_txt, 13.0 * u, Face::Bold) + 22.0 * u;
        let pr = Rect::new(right - pw, bar.y + 6.0 * u, pw, bar.h - 12.0 * u);
        canvas.rounded(pr, 7.0 * u, c.raised);
        text.draw_centred(
            canvas,
            (pr.x + pr.w / 2.0, by - 1.0 * u),
            prov_txt,
            13.0 * u,
            Face::Bold,
            c.text,
        );
        hits.push((pr, QuotaBarHit::OpenMetaSettings));
        right = pr.x - 8.0 * u;

        let slabel = format!("Scrape {scrape_label}");
        let sw = text.width(&slabel, 13.0 * u, Face::Bold) + 38.0 * u;
        let sr = Rect::new(right - sw, bar.y + 6.0 * u, sw, bar.h - 12.0 * u);
        canvas.rounded(sr, 7.0 * u, c.accent);
        text.draw(
            canvas,
            (sr.x + 10.0 * u, by - 1.0 * u),
            ui::CLOUD_DOWN,
            14.0 * u,
            Face::Icons,
            c.on_accent,
        );
        text.draw(
            canvas,
            (sr.x + 28.0 * u, by - 1.0 * u),
            &slabel,
            13.0 * u,
            Face::Bold,
            c.on_accent,
        );
        hits.push((sr, QuotaBarHit::ScrapeCurrent));
        right = sr.x - 12.0 * u;
    }

    // Left side: active scrape progress while running, otherwise persistent REG-Vault 1,000/day bar.
    let mut x = bar.x + 12.0 * u;
    if let Some(p) = progress.filter(|p| p.active) {
        let icon = if p.active { ui::CLOUD_DOWN } else { ui::CHECK_CIRCLE };
        let tint = if p.active { c.accent } else { Rgba::hex(0x2f8f50) };
        x += text.draw(canvas, (x, by), icon, 16.0 * u, Face::Icons, tint) + 8.0 * u;
        let msg = if p.active {
            format!(
                "Scraping {}: {} / {}  ({} matched, {} missed)",
                p.label, p.done, p.total, p.matched, p.missed
            )
        } else {
            p.note.clone().unwrap_or_default()
        };
        let avail = (right - x - 110.0 * u).max(120.0 * u);
        let msg = text.fit(&msg, 13.5 * u, Face::Regular, avail);
        x += text.draw(canvas, (x, by), &msg, 13.5 * u, Face::Regular, c.text) + 12.0 * u;
        if p.total > 0 && right - x > 70.0 * u {
            let mw = (right - x).min(130.0 * u);
            let meter = Rect::new(x, bar.y + bar.h / 2.0 - 4.0 * u, mw, 8.0 * u);
            canvas.rounded(meter, 4.0 * u, c.raised);
            let frac = (p.done as f32 / p.total as f32).clamp(0.0, 1.0);
            if frac > 0.0 {
                canvas.rounded(Rect::new(meter.x, meter.y, meter.w * frac, meter.h), 4.0 * u, tint);
            }
        }
    } else if provider == ProviderChoice::RegVault {
        let frac = (used as f32 / limit.max(1) as f32).clamp(0.0, 1.0);
        let bar_color = if frac >= 0.95 {
            c.danger
        } else if frac >= 0.75 {
            Rgba::hex(0xd99b26)
        } else {
            c.accent
        };
        x += text.draw(canvas, (x, by), ui::INFO, 16.0 * u, Face::Icons, bar_color) + 8.0 * u;
        let label = format!("REG-Vault (default): limited to {limit} calls/day");
        let label = text.fit(&label, 13.5 * u, Face::Bold, (right - x - 180.0 * u).max(140.0 * u));
        x += text.draw(canvas, (x, by), &label, 13.5 * u, Face::Bold, c.text) + 12.0 * u;
        let meter_w = 96.0 * u;
        if x + meter_w + 90.0 * u < right {
            let meter = Rect::new(x, bar.y + bar.h / 2.0 - 4.0 * u, meter_w, 8.0 * u);
            canvas.rounded(meter, 4.0 * u, c.raised);
            if frac > 0.0 {
                canvas.rounded(
                    Rect::new(meter.x, meter.y, (meter.w * frac).max(6.0 * u), meter.h),
                    4.0 * u,
                    bar_color,
                );
            }
            x += meter_w + 10.0 * u;
        }
        let count_str = format!("{used} / {limit} today");
        let count_str = text.fit(&count_str, 13.0 * u, Face::Regular, (right - x).max(40.0 * u));
        text.draw(canvas, (x, by), &count_str, 13.0 * u, Face::Regular, c.dim);
    } else {
        x += text.draw(canvas, (x, by), ui::LINK, 16.0 * u, Face::Icons, Rgba::hex(0x2f8f50))
            + 8.0 * u;
        let txt = "IGDB active (manual scrape mode: right-click any game or click Scrape)";
        let txt = text.fit(txt, 13.5 * u, Face::Regular, (right - x).max(80.0 * u));
        text.draw(canvas, (x, by), &txt, 13.5 * u, Face::Regular, c.dim);
    }
}
