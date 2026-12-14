//! **Metadata curation overlays and status bars** for the home screen:
//! - Floating right-click / action context menus for games and system tabs
//! - Manual Metadata Editor modal (persists to SQLite `meta_player`)
//! - Interactive Re-Search Picker modal (REG-Vault and IGDB candidate search)
//! - Persistent REG-Vault 1,000 calls/day quota bar and live batch scrape progress bar

use std::collections::HashMap;
use std::sync::Arc;

use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::icons::{prompt, ui};
use crate::meta::{
    ArtBrowseOutcome, ArtCandidate, ArtGameMatch, ArtSlot, Candidate, Facts, PlayerEdit,
    ProviderChoice, ScrapeProgress,
};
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
    /// Open the Change Artwork gallery picker (SteamGridDB + provider + local image).
    ChangeArtwork,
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
            (ui::IMAGE, "Change Artwork...".into(), ContextAction::ChangeArtwork, false),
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
    /// Focused bottom action button (`0=Reset, 1=Artwork, 2=Cancel, 3=Save`), or `None` when editing a field.
    pub button: Option<usize>,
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
        Self { original_name: display_name.to_owned(), edit, field: 0, button: None }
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
    /// Open the Change Artwork gallery picker for this game.
    ChangeArtwork,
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
        let focused = modal.button.is_none() && modal.field == i;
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
                    fg: Rgba,
                    focused: bool| {
        if focused && canvas.is_gpu() {
            canvas.focus_glow(rect, 9.0 * u, 10.0 * u, c.accent.alpha(145));
        }
        canvas.rounded(rect, 9.0 * u, bg);
        if focused {
            canvas.outline(rect, 9.0 * u, 2.4 * u, if bg == c.accent { c.text } else { c.accent });
        }
        let iw = text.width(icon, 16.0 * u, Face::Icons);
        let lw = text.width(label, 15.0 * u, Face::Bold);
        let total = iw + 7.0 * u + lw;
        let sx = rect.x + (rect.w - total) / 2.0;
        let by = rect.y + rect.h * 0.66;
        text.draw(canvas, (sx, by), icon, 16.0 * u, Face::Icons, fg);
        text.draw(canvas, (sx + iw + 7.0 * u, by), label, 15.0 * u, Face::Bold, fg);
    };
    let reset_r = Rect::new(panel.x + pad, btn_y, 148.0 * u, btn_h);
    draw_btn(
        canvas,
        text,
        reset_r,
        ui::TRASH,
        "Reset Edits",
        c.raised,
        c.danger,
        modal.button == Some(0),
    );
    hits.push((reset_r, EditHit::Reset));

    let art_r = Rect::new(reset_r.x + reset_r.w + 10.0 * u, btn_y, 134.0 * u, btn_h);
    if art_r.x + art_r.w < panel.x + panel.w - pad - 236.0 * u {
        draw_btn(
            canvas,
            text,
            art_r,
            ui::IMAGE,
            "Artwork...",
            c.raised,
            c.text,
            modal.button == Some(1),
        );
        hits.push((art_r, EditHit::ChangeArtwork));
    }

    let save_r = Rect::new(panel.x + panel.w - pad - 118.0 * u, btn_y, 118.0 * u, btn_h);
    draw_btn(
        canvas,
        text,
        save_r,
        ui::CHECK,
        "Save",
        c.accent,
        c.on_accent,
        modal.button == Some(3),
    );
    hits.push((save_r, EditHit::Save));

    let cancel_r = Rect::new(save_r.x - 108.0 * u, btn_y, 98.0 * u, btn_h);
    draw_btn(
        canvas,
        text,
        cancel_r,
        ui::CLOSE,
        "Cancel",
        c.raised,
        c.text,
        modal.button == Some(2),
    );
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
    crate::draw::draw_text_input(
        canvas,
        text,
        qbox,
        u,
        &modal.query,
        "Type game title to search...",
        modal.typing,
        16.0 * u,
        c,
    );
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

/// State of the **Change Artwork** picker modal (Cover / Grid, Hero Banner, Title Logo).
#[derive(Clone)]
pub struct ArtModal {
    /// Display name of the game being customized.
    pub game_name: String,
    /// Active artwork slot tab.
    pub slot: ArtSlot,
    /// Whether the worker is currently loading candidates for `slot`.
    pub loading: bool,
    /// SteamGridDB autocomplete matches so the player can switch game IDs if needed.
    pub sgdb_matches: Vec<ArtGameMatch>,
    /// Currently selected SteamGridDB game ID.
    pub selected_sgdb_id: Option<u64>,
    /// Ordered candidate images for the active slot.
    pub candidates: Vec<ArtCandidate>,
    /// Decoded lightweight preview thumbnails keyed by `thumb_url`.
    pub thumbs: HashMap<String, Arc<Image>>,
    /// Highlighted candidate index in `candidates`.
    pub chosen: usize,
    /// Number of columns rendered on the last draw pass (for D-pad up/down movement).
    pub cols: usize,
    /// Top visible grid row for scrolling.
    pub scroll_row: usize,
    /// Whether the active slot currently has a pinned player override in `meta_player`.
    pub has_player_override: bool,
    /// Whether the active slot is currently explicitly hidden.
    pub is_hidden: bool,
    /// Optional informational note (offline, missing SGDB key, no match, etc.).
    pub note: Option<String>,
    /// Optional inline local image file path editor (`Some(path_text)` when open).
    pub local_path: Option<String>,
    /// Focused footer button (`0=Local, 1=Hide, 2=Reset, 3=Apply, 4=Close`) when navigating footer
    /// with a controller, or `None` when navigating the thumbnail grid.
    pub footer_btn: Option<usize>,
}

impl ArtModal {
    /// Creates a new Change Artwork modal starting on `slot`.
    #[must_use]
    pub fn new(game_name: String, slot: ArtSlot) -> Self {
        Self {
            game_name,
            slot,
            loading: true,
            sgdb_matches: Vec::new(),
            selected_sgdb_id: None,
            candidates: Vec::new(),
            thumbs: HashMap::new(),
            chosen: 0,
            cols: 4,
            scroll_row: 0,
            has_player_override: false,
            is_hidden: false,
            note: None,
            local_path: None,
            footer_btn: None,
        }
    }

    /// Applies a completed [`ArtBrowseOutcome`] from the metadata worker.
    pub fn apply_outcome(&mut self, outcome: ArtBrowseOutcome) {
        self.slot = outcome.slot;
        self.loading = false;
        self.sgdb_matches = outcome.sgdb_matches;
        self.selected_sgdb_id = outcome.selected_sgdb_id;
        self.has_player_override = outcome.has_player_override;
        self.is_hidden = outcome.is_hidden;
        self.note = outcome.note;
        self.chosen = outcome.candidates.iter().position(|c| c.is_current).unwrap_or(0);
        self.scroll_row = 0;
        self.footer_btn = outcome.candidates.is_empty().then_some(0);
        self.candidates = outcome.candidates;
    }

    /// Ensures `scroll_row` keeps `chosen` visible for `visible_rows`.
    pub fn keep_chosen_visible(&mut self, visible_rows: usize) {
        let cols = self.cols.max(1);
        let row = self.chosen / cols;
        let vis = visible_rows.max(1);
        if row < self.scroll_row {
            self.scroll_row = row;
        } else if row >= self.scroll_row + vis {
            self.scroll_row = row + 1 - vis;
        }
    }
}

/// Hit targets inside the Change Artwork picker modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtHit {
    /// Switch active artwork slot tab.
    Tab(ArtSlot),
    /// Step SteamGridDB game match (`-1` or `+1`).
    MatchStep(isize),
    /// Pick and apply candidate `i`.
    Candidate(usize),
    /// Apply the currently highlighted candidate.
    ApplySelected,
    /// Toggle the inline local image path input.
    LocalToggle,
    /// Focus the inline local image path input.
    LocalInput,
    /// Import and apply the typed local image path.
    LocalApply,
    /// Hide this artwork slot.
    Hide,
    /// Restore automatic scraped artwork for this slot.
    Reset,
    /// Close the modal.
    Close,
    /// Clicked the dim backdrop outside the modal.
    Outside,
}

/// Draws the **Change Artwork** multi-provider gallery picker modal (desktop & mobile adaptive).
pub fn draw_art_modal(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    modal: &mut ArtModal,
    hits: &mut Vec<(Rect, ArtHit)>,
) {
    let c = &theme.colours;
    let light = crate::style::is_light(c.background);
    let gpu = canvas.is_gpu();
    let narrow = area.w < 640.0 * u;

    canvas.fill(area, c.shade);
    hits.push((area, ArtHit::Outside));

    let pad = if narrow { 14.0 * u } else { 22.0 * u };
    let w = if narrow {
        (area.w - 16.0 * u).max(260.0 * u)
    } else {
        (area.w * 0.84).clamp(640.0 * u, 960.0 * u).min(area.w - 32.0 * u)
    };
    let h = if narrow {
        (area.h - 24.0 * u).max(320.0 * u)
    } else {
        (area.h * 0.86).clamp(460.0 * u, 680.0 * u).min(area.h - 28.0 * u)
    };
    let panel = Rect::new(area.x + (area.w - w) * 0.5, area.y + (area.h - h) * 0.5, w, h);
    let rad = 18.0 * u;
    if gpu {
        canvas.shadow(panel, rad, 18.0 * u, 6.0 * u, Rgba(0, 0, 0, 130));
    }
    let panel_bg = if light { Rgba(255, 255, 255, 248) } else { Rgba(13, 20, 36, 248) };
    let border = if light { c.high } else { Rgba(255, 255, 255, 38) };
    canvas.rounded(panel, rad, panel_bg);
    canvas.outline(panel, rad, 1.2, border);

    // 1. Header: icon + title + close circle
    let mut y = panel.y + pad;
    let close_s = 32.0 * u;
    let close_r = Rect::new(panel.x + panel.w - pad - close_s, y - 2.0 * u, close_s, close_s);
    canvas.rounded(close_r, close_s * 0.5, c.raised);
    canvas.outline(close_r, close_s * 0.5, 1.0, border);
    text.draw_centred(
        canvas,
        (close_r.x + close_s * 0.5, close_r.y + close_s * 0.5 + 4.8 * u),
        ui::CLOSE,
        14.0 * u,
        Face::Icons,
        c.text,
    );
    hits.push((close_r, ArtHit::Close));

    let hdr_baseline = y + 18.0 * u;
    text.draw(canvas, (panel.x + pad, hdr_baseline), ui::IMAGE, 19.0 * u, Face::Icons, c.accent);
    let heading = text.fit(
        &format!("Change Artwork  -  {}", modal.game_name),
        if narrow { 16.0 * u } else { 19.0 * u },
        Face::Bold,
        (close_r.x - (panel.x + pad + 28.0 * u) - 10.0 * u).max(80.0 * u),
    );
    text.draw(
        canvas,
        (panel.x + pad + 26.0 * u, hdr_baseline),
        &heading,
        if narrow { 16.0 * u } else { 19.0 * u },
        Face::Bold,
        c.text,
    );
    y += 38.0 * u;

    // 2. Slot Tabs (`Cover / Grid` | `Hero Banner` | `Title Logo`) + LB/RB hints
    let tab_h = 34.0 * u;
    let inner_w = panel.w - pad * 2.0;
    let tab_gap = 8.0 * u;
    let tab_w = (inner_w - tab_gap * 2.0) / 3.0;
    for (i, slot) in ArtSlot::ALL.into_iter().enumerate() {
        let tr = Rect::new(panel.x + pad + i as f32 * (tab_w + tab_gap), y, tab_w, tab_h);
        let active = modal.slot == slot;
        if active && gpu {
            canvas.focus_glow(tr, tab_h * 0.5, 10.0 * u, c.accent.alpha(120));
        }
        canvas.rounded(tr, tab_h * 0.5, if active { c.accent } else { c.raised });
        if !active {
            canvas.outline(tr, tab_h * 0.5, 1.0, border);
        }
        let lbl = text.fit(
            slot.label(),
            if narrow { 12.0 * u } else { 13.5 * u },
            Face::Bold,
            (tr.w - 14.0 * u).max(30.0 * u),
        );
        text.draw_centred(
            canvas,
            (tr.x + tr.w * 0.5, tr.y + tab_h * 0.5 + 4.5 * u),
            &lbl,
            if narrow { 12.0 * u } else { 13.5 * u },
            Face::Bold,
            if active { c.on_accent } else { c.text },
        );
        hits.push((tr, ArtHit::Tab(slot)));
    }
    y += tab_h + 10.0 * u;

    // 3. Optional SteamGridDB Game Match Switcher (`< Super Metroid (1994) [1/6] >`)
    if modal.sgdb_matches.len() > 1 {
        let mh = 32.0 * u;
        let mr = Rect::new(panel.x + pad, y, inner_w, mh);
        canvas.rounded(mr, 10.0 * u, c.raised.alpha(170));
        canvas.outline(mr, 10.0 * u, 1.0, border);

        let cur_idx = modal
            .selected_sgdb_id
            .and_then(|id| modal.sgdb_matches.iter().position(|m| m.id == id))
            .unwrap_or(0);
        let cur_match = &modal.sgdb_matches[cur_idx];
        let year_txt = cur_match.year.map(|yr| format!(" ({yr})")).unwrap_or_default();
        let match_lbl = format!(
            "SteamGridDB Match: {}{}  [{}/{}]",
            cur_match.name,
            year_txt,
            cur_idx + 1,
            modal.sgdb_matches.len()
        );

        let arr_w = 30.0 * u;
        let prev_r = Rect::new(mr.x + 4.0 * u, mr.y + 3.0 * u, arr_w, mh - 6.0 * u);
        let next_r = Rect::new(mr.x + mr.w - arr_w - 4.0 * u, mr.y + 3.0 * u, arr_w, mh - 6.0 * u);
        for (ar, ic, delta) in
            [(prev_r, ui::CARET_LEFT, -1isize), (next_r, ui::CARET_RIGHT, 1isize)]
        {
            canvas.rounded(ar, 7.0 * u, c.panel);
            text.draw_centred(
                canvas,
                (ar.x + ar.w * 0.5, ar.y + ar.h * 0.5 + 4.5 * u),
                ic,
                13.0 * u,
                Face::Icons,
                c.text,
            );
            hits.push((ar, ArtHit::MatchStep(delta)));
        }
        let mfit =
            text.fit(&match_lbl, 12.5 * u, Face::Bold, (mr.w - arr_w * 2.0 - 24.0 * u).max(60.0));
        text.draw_centred(
            canvas,
            (mr.x + mr.w * 0.5, mr.y + mh * 0.5 + 4.2 * u),
            &mfit,
            12.5 * u,
            Face::Bold,
            c.text,
        );
        y += mh + 8.0 * u;
    }

    // 4. Optional Inline Local Image Import Row
    if let Some(local_str) = modal.local_path.as_deref() {
        let lh = 38.0 * u;
        let import_w = 104.0 * u;
        let ibox = Rect::new(panel.x + pad, y, (inner_w - import_w - 8.0 * u).max(100.0 * u), lh);
        crate::draw::draw_text_input(
            canvas,
            text,
            ibox,
            u,
            local_str,
            "Path to PNG / JPG / WebP (Ctrl+V to paste, Enter to import)...",
            true,
            13.5 * u,
            c,
        );
        hits.push((ibox, ArtHit::LocalInput));

        let imp_r = Rect::new(ibox.x + ibox.w + 8.0 * u, y, import_w, lh);
        canvas.rounded(imp_r, 9.0 * u, c.accent);
        text.draw_centred(
            canvas,
            (imp_r.x + imp_r.w * 0.5, imp_r.y + lh * 0.5 + 4.5 * u),
            "Import",
            13.5 * u,
            Face::Bold,
            c.on_accent,
        );
        hits.push((imp_r, ArtHit::LocalApply));
        y += lh + 10.0 * u;
    }

    // 5. Bottom Footer Actions & Note Reserve
    let footer_h = if narrow { 82.0 * u } else { 44.0 * u };
    let note_h = if modal.note.is_some() || modal.is_hidden { 22.0 * u } else { 0.0 };
    let footer_y = panel.y + panel.h - pad - footer_h;
    let note_y = footer_y - note_h - if note_h > 0.0 { 6.0 * u } else { 0.0 };

    // 6. Scrollable Candidate Thumbnail Gallery
    let grid_rect = Rect::new(panel.x + pad, y, inner_w, (note_y - 8.0 * u - y).max(110.0 * u));
    let cols = match (modal.slot, narrow) {
        (ArtSlot::Cover, true) => 2,
        (ArtSlot::Cover, false) => 4,
        (ArtSlot::Hero | ArtSlot::Logo, true) => 2,
        (ArtSlot::Hero | ArtSlot::Logo, false) => 3,
    };
    modal.cols = cols;

    if modal.loading {
        text.draw_centred(
            canvas,
            (grid_rect.x + grid_rect.w * 0.5, grid_rect.y + grid_rect.h * 0.48),
            "Loading artwork options...",
            15.5 * u,
            Face::Bold,
            c.dim,
        );
    } else if modal.candidates.is_empty() {
        let msg = if modal.is_hidden {
            format!("{} is currently hidden for this game", modal.slot.label())
        } else {
            format!("No {} options found yet", modal.slot.label())
        };
        text.draw_centred(
            canvas,
            (grid_rect.x + grid_rect.w * 0.5, grid_rect.y + grid_rect.h * 0.44),
            &msg,
            15.5 * u,
            Face::Bold,
            c.dim,
        );
        text.draw_centred(
            canvas,
            (grid_rect.x + grid_rect.w * 0.5, grid_rect.y + grid_rect.h * 0.44 + 24.0 * u),
            "Use Local Image to pick a custom file, or add a SteamGridDB API key in Settings",
            12.5 * u,
            Face::Regular,
            c.dim,
        );
    } else {
        let gap = 12.0 * u;
        let card_w = (grid_rect.w - gap * (cols - 1) as f32) / cols as f32;
        let cap_h = 26.0 * u;
        let art_h = match modal.slot {
            ArtSlot::Cover => (card_w * 1.38).min(210.0 * u),
            ArtSlot::Hero => (card_w * 0.42).clamp(84.0 * u, 132.0 * u),
            ArtSlot::Logo => (card_w * 0.46).clamp(86.0 * u, 128.0 * u),
        };
        let cell_h = art_h + cap_h;
        let step_y = cell_h + gap;
        let vis_rows = ((grid_rect.h + gap) / step_y).floor().max(1.0) as usize;
        let total_rows = modal.candidates.len().div_ceil(cols);
        let max_scroll = total_rows.saturating_sub(vis_rows);
        modal.scroll_row = modal.scroll_row.min(max_scroll);

        canvas.clip(Rect::new(
            (grid_rect.x - 10.0 * u).max(panel.x + 4.0 * u),
            grid_rect.y - 6.0 * u,
            (grid_rect.w + 20.0 * u).min(panel.w - 8.0 * u),
            grid_rect.h + 12.0 * u,
        ));
        let start_idx = modal.scroll_row * cols;
        for (idx, cand) in
            modal.candidates.iter().enumerate().skip(start_idx).take((vis_rows + 1) * cols)
        {
            let vis = idx - start_idx;
            let row = vis / cols;
            let col = vis % cols;
            let x = grid_rect.x + col as f32 * (card_w + gap);
            let cy = grid_rect.y + row as f32 * step_y;
            let cell = Rect::new(x, cy, card_w, cell_h);
            if cell.y >= grid_rect.y + grid_rect.h {
                break;
            }
            let art_r = Rect::new(cell.x, cell.y, card_w, art_h);
            let focused = modal.footer_btn.is_none() && idx == modal.chosen;
            let cr = 12.0 * u;

            if focused && gpu {
                canvas.focus_glow(cell, cr, 12.0 * u, c.accent.alpha(135));
            }
            canvas.rounded(cell, cr, c.raised);

            // Preview image area (dark backdrop for transparent Logos so white/dark logos pop)
            let preview_bg =
                if modal.slot == ArtSlot::Logo { Rgba(18, 26, 44, 255) } else { c.background };
            canvas.rounded(art_r, cr, preview_bg);
            if let Some(img) = modal.thumbs.get(&cand.thumb_url) {
                if modal.slot == ArtSlot::Logo {
                    canvas.image_contain(art_r.inset(10.0 * u), img, 1.0);
                } else {
                    canvas.image_rounded(art_r, cr, img, 1.0, true);
                }
            } else {
                text.draw_centred(
                    canvas,
                    (art_r.x + art_r.w * 0.5, art_r.y + art_r.h * 0.5 + 4.0 * u),
                    "Loading...",
                    11.5 * u,
                    Face::Regular,
                    c.dim,
                );
            }

            // Top-left provider badge
            let sw = text.width(&cand.source, 9.8 * u, Face::Bold) + 12.0 * u;
            let sr = Rect::new(art_r.x + 6.0 * u, art_r.y + 6.0 * u, sw, 18.0 * u);
            canvas.rounded(sr, 6.0 * u, Rgba(8, 12, 22, 212));
            text.draw_centred(
                canvas,
                (sr.x + sr.w * 0.5, sr.y + 12.5 * u),
                &cand.source,
                9.8 * u,
                Face::Bold,
                Rgba::hex(0xf8fafc),
            );

            // Top-right ACTIVE badge when this candidate is currently applied
            if cand.is_current && !modal.is_hidden {
                let aw = text.width("ACTIVE", 9.5 * u, Face::Bold) + 12.0 * u;
                let ar =
                    Rect::new(art_r.x + art_r.w - aw - 6.0 * u, art_r.y + 6.0 * u, aw, 18.0 * u);
                canvas.rounded(ar, 6.0 * u, Rgba::hex(0x16a34a));
                text.draw_centred(
                    canvas,
                    (ar.x + ar.w * 0.5, ar.y + 12.5 * u),
                    "ACTIVE",
                    9.5 * u,
                    Face::Bold,
                    Rgba::hex(0xffffff),
                );
            }

            // Bottom caption line (`600x900 · alternate`)
            let lfit = text.fit(&cand.label, 11.0 * u, Face::Regular, card_w - 14.0 * u);
            text.draw(
                canvas,
                (cell.x + 7.0 * u, art_r.y + art_r.h + 17.0 * u),
                &lfit,
                11.0 * u,
                Face::Regular,
                if focused { c.text } else { c.dim },
            );

            canvas.outline(
                cell,
                cr,
                if focused { 2.4 * u } else { 1.0 },
                if focused { c.accent } else { border },
            );

            let y0 = cell.y.max(grid_rect.y);
            let y1 = (cell.y + cell.h).min(grid_rect.y + grid_rect.h);
            if y1 > y0 {
                hits.push((Rect::new(cell.x, y0, cell.w, y1 - y0), ArtHit::Candidate(idx)));
            }
        }
        canvas.unclip();
    }

    // Status note line
    if note_h > 0.0 {
        let txt = if modal.is_hidden {
            format!(
                "{} is currently hidden (click Reset to restore scraped art)",
                modal.slot.label()
            )
        } else {
            modal.note.clone().unwrap_or_default()
        };
        let nfit = text.fit(&txt, 12.0 * u, Face::Regular, inner_w);
        text.draw(
            canvas,
            (panel.x + pad, note_y + 15.0 * u),
            &nfit,
            12.0 * u,
            Face::Regular,
            c.dim,
        );
    }

    // Footer Buttons
    let btn_h = 36.0 * u;
    let draw_pill = |canvas: &mut Canvas<'_>,
                     text: &mut Text,
                     rect: Rect,
                     icon: &str,
                     label: &str,
                     bg: Rgba,
                     fg: Rgba,
                     focused: bool| {
        if focused && gpu {
            canvas.focus_glow(rect, 10.0 * u, 10.0 * u, c.accent.alpha(145));
        }
        canvas.rounded(rect, 10.0 * u, bg);
        if focused {
            canvas.outline(rect, 10.0 * u, 2.4 * u, if bg == c.accent { c.text } else { c.accent });
        }
        let iw = text.width(icon, 14.0 * u, Face::Icons);
        let lw = text.width(label, 13.0 * u, Face::Bold);
        let sx = rect.x + (rect.w - (iw + 6.0 * u + lw)) * 0.5;
        let by = rect.y + rect.h * 0.5 + 4.5 * u;
        text.draw(canvas, (sx, by), icon, 14.0 * u, Face::Icons, fg);
        text.draw(canvas, (sx + iw + 6.0 * u, by), label, 13.0 * u, Face::Bold, fg);
    };

    if narrow {
        // 2-row compact mobile footer
        let half = (inner_w - 8.0 * u) * 0.5;
        let hide_r = Rect::new(panel.x + pad, footer_y, half, btn_h);
        draw_pill(
            canvas,
            text,
            hide_r,
            ui::EYE_SLASH,
            "Hide Slot",
            c.raised,
            c.text,
            modal.footer_btn == Some(1),
        );
        hits.push((hide_r, ArtHit::Hide));

        let reset_r = Rect::new(hide_r.x + half + 8.0 * u, footer_y, half, btn_h);
        draw_pill(
            canvas,
            text,
            reset_r,
            ui::REFRESH,
            "Reset Slot",
            c.raised,
            if modal.has_player_override { c.danger } else { c.dim },
            modal.footer_btn == Some(2),
        );
        hits.push((reset_r, ArtHit::Reset));

        let row2_y = footer_y + btn_h + 8.0 * u;
        let apply_r = Rect::new(panel.x + pad, row2_y, half, btn_h);
        draw_pill(
            canvas,
            text,
            apply_r,
            ui::CHECK,
            "Apply",
            if modal.candidates.is_empty() { c.raised } else { c.accent },
            if modal.candidates.is_empty() { c.dim } else { c.on_accent },
            modal.footer_btn == Some(3),
        );
        if !modal.candidates.is_empty() {
            hits.push((apply_r, ArtHit::ApplySelected));
        }

        let close_btn = Rect::new(apply_r.x + half + 8.0 * u, row2_y, half, btn_h);
        draw_pill(
            canvas,
            text,
            close_btn,
            ui::CLOSE,
            "Close",
            c.raised,
            c.text,
            modal.footer_btn == Some(4),
        );
        hits.push((close_btn, ArtHit::Close));
    } else {
        let mut lx = panel.x + pad;
        if !cfg!(target_os = "android") {
            let lw = 136.0 * u;
            let lr = Rect::new(lx, footer_y + 4.0 * u, lw, btn_h);
            draw_pill(
                canvas,
                text,
                lr,
                ui::FOLDER_OPEN,
                "Local Image",
                if modal.local_path.is_some() { c.accent.alpha(42) } else { c.raised },
                if modal.local_path.is_some() { c.accent } else { c.text },
                modal.footer_btn == Some(0),
            );
            hits.push((lr, ArtHit::LocalToggle));
            lx += lw + 8.0 * u;
        }
        let hw = 108.0 * u;
        let hr = Rect::new(lx, footer_y + 4.0 * u, hw, btn_h);
        draw_pill(
            canvas,
            text,
            hr,
            ui::EYE_SLASH,
            "Hide Slot",
            c.raised,
            c.text,
            modal.footer_btn == Some(1),
        );
        hits.push((hr, ArtHit::Hide));
        lx += hw + 8.0 * u;

        let rw = 116.0 * u;
        let rr = Rect::new(lx, footer_y + 4.0 * u, rw, btn_h);
        draw_pill(
            canvas,
            text,
            rr,
            ui::REFRESH,
            "Reset Slot",
            c.raised,
            if modal.has_player_override { c.danger } else { c.dim },
            modal.footer_btn == Some(2),
        );
        hits.push((rr, ArtHit::Reset));

        let close_w = 96.0 * u;
        let close_btn =
            Rect::new(panel.x + panel.w - pad - close_w, footer_y + 4.0 * u, close_w, btn_h);
        draw_pill(
            canvas,
            text,
            close_btn,
            ui::CLOSE,
            "Close",
            c.raised,
            c.text,
            modal.footer_btn == Some(4),
        );
        hits.push((close_btn, ArtHit::Close));

        let apply_w = 138.0 * u;
        let apply_r =
            Rect::new(close_btn.x - apply_w - 10.0 * u, footer_y + 4.0 * u, apply_w, btn_h);
        draw_pill(
            canvas,
            text,
            apply_r,
            ui::CHECK,
            "Apply Selected",
            if modal.candidates.is_empty() { c.raised } else { c.accent },
            if modal.candidates.is_empty() { c.dim } else { c.on_accent },
            modal.footer_btn == Some(3),
        );
        if !modal.candidates.is_empty() {
            hits.push((apply_r, ArtHit::ApplySelected));
        }
    }
}
