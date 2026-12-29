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
    /// Open the Identify Game modal (manual title match or deep hash scan).
    IdentifyGame,
    /// Run a deep content-hash / core identification scan on this single file.
    DeepScanFile,
    /// Scrape metadata for this single title with the active provider.
    ScrapeTitle,
    /// Open the interactive Re-search Metadata dialog.
    ResearchTitle,
    /// Open the Change Artwork gallery picker (SteamGridDB + provider + local image).
    ChangeArtwork,
    /// Edit metadata manually.
    EditMetadata,
    /// Copy the game's display title to the clipboard.
    CopyTitle,
    /// Copy the game's description text to the clipboard.
    CopyDescription,
    /// Copy the game's full title, metadata, and description summary to the clipboard.
    CopyInfo,
    /// Open the Versions & Core picker.
    Versions,
    /// Open the list of the game's saves on the server.
    Saves,
    /// Download the game to the own library, or stop doing so.
    Download,
    /// Add or remove this game from the Kids Mode catalog.
    ToggleKids,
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
    /// Context menu for a single game. `download` is for one of a server's: whether a download to the
    /// own library is going on.
    #[allow(clippy::too_many_arguments)]
    pub fn for_game(
        at: (f32, f32),
        title: String,
        has_versions: bool,
        has_player_edits: bool,
        has_saves: bool,
        has_description: bool,
        download: Option<bool>,
    ) -> Self {
        let mut items = vec![
            (ui::PLAY, crate::i18n::t("common.play").into(), ContextAction::Play, false),
            (
                ui::DATABASE,
                crate::i18n::t("meta.ctx.identify").into(),
                ContextAction::IdentifyGame,
                false,
            ),
            (
                ui::REFRESH,
                crate::i18n::t("meta.ctx.deep_scan").into(),
                ContextAction::DeepScanFile,
                false,
            ),
            (
                ui::CLOUD_DOWN,
                crate::i18n::t("meta.ctx.scrape").into(),
                ContextAction::ScrapeTitle,
                false,
            ),
            (
                ui::SEARCH,
                crate::i18n::t("meta.ctx.research").into(),
                ContextAction::ResearchTitle,
                false,
            ),
            (
                ui::IMAGE,
                crate::i18n::t("meta.ctx.artwork").into(),
                ContextAction::ChangeArtwork,
                false,
            ),
            (ui::EDIT, crate::i18n::t("meta.ctx.edit").into(), ContextAction::EditMetadata, false),
            (
                ui::PASTE,
                crate::i18n::t("meta.ctx.copy_title").into(),
                ContextAction::CopyTitle,
                false,
            ),
            (
                ui::PASTE,
                crate::i18n::t("meta.ctx.copy_info").into(),
                ContextAction::CopyInfo,
                false,
            ),
        ];
        if has_description {
            items.insert(
                8,
                (
                    ui::PASTE,
                    crate::i18n::t("meta.ctx.copy_desc").into(),
                    ContextAction::CopyDescription,
                    false,
                ),
            );
        }
        if has_saves {
            items.insert(
                1,
                (
                    ui::DATABASE,
                    crate::i18n::t("meta.ctx.saves").into(),
                    ContextAction::Saves,
                    false,
                ),
            );
        }
        match download {
            Some(false) => {
                let label = crate::i18n::t("meta.ctx.download_local").into();
                items.insert(2, (ui::CLOUD_DOWN, label, ContextAction::Download, false));
            }
            Some(true) => {
                items.insert(
                    2,
                    (
                        ui::CLOSE,
                        crate::i18n::t("meta.ctx.cancel_download").into(),
                        ContextAction::Download,
                        true,
                    ),
                );
            }
            None => {}
        }
        // Server games are identified by the server, not locally on disk.
        if download.is_some() {
            items.retain(|item| {
                !matches!(item.2, ContextAction::IdentifyGame | ContextAction::DeepScanFile)
            });
        }
        if has_versions {
            items.push((
                ui::SLIDERS,
                crate::i18n::t("meta.ctx.versions_core").into(),
                ContextAction::Versions,
                false,
            ));
        }
        if has_player_edits {
            items.push((
                ui::TRASH,
                crate::i18n::t("meta.ctx.reset_edits").into(),
                ContextAction::ResetEdits,
                true,
            ));
        }
        Self { at, heading: title, items, chosen: 0 }
    }

    /// Applies role/kids access restrictions and optional "Add to Kids" toggle to a game menu.
    #[must_use]
    pub fn with_access(mut self, allow_curation: bool, kids_state: Option<bool>) -> Self {
        if !allow_curation {
            self.items.retain(|item| {
                !matches!(
                    item.2,
                    ContextAction::IdentifyGame
                        | ContextAction::DeepScanFile
                        | ContextAction::ScrapeTitle
                        | ContextAction::ResearchTitle
                        | ContextAction::ChangeArtwork
                        | ContextAction::EditMetadata
                        | ContextAction::ResetEdits
                )
            });
        }
        if let Some(in_kids) = kids_state {
            let label = if in_kids {
                crate::i18n::t("home.remove_from_kids")
            } else {
                crate::i18n::t("home.add_to_kids")
            };
            let insert_at = self.items.len().min(1);
            self.items
                .insert(insert_at, (ui::STAR, label.into(), ContextAction::ToggleKids, false));
        }
        self
    }

    /// Context menu for a system tab (or All Games when `system` is `None`).
    pub fn for_system(at: (f32, f32), label: String, system: Option<usize>) -> Self {
        Self {
            at,
            heading: label,
            items: vec![
                (
                    ui::CLOUD_DOWN,
                    crate::i18n::t("meta.ctx.scrape_missing").into(),
                    ContextAction::ScrapeSystemMissing(system),
                    false,
                ),
                (
                    ui::REFRESH,
                    crate::i18n::t("meta.ctx.rescrape_all").into(),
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
#[allow(clippy::too_many_arguments)]
pub fn draw_context_menu(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    viewport: Rect,
    menu: &ContextMenu,
    // The part of a touch screen that is free of its edges.
    touch: Option<Rect>,
    hits: &mut Vec<(Rect, ContextHit)>,
) {
    let c = &theme.colours;
    hits.push((viewport, ContextHit::Outside));
    let viewport = touch.unwrap_or(viewport);
    let head_h = 34.0 * u;
    let pad = 8.0 * u;
    let (columns, row_h) = if touch.is_some() {
        let room = viewport.h - 16.0 * u - head_h - pad * 2.0;
        crate::mobile::menu_rows(menu.items.len(), room, u)
    } else {
        let room = viewport.h - 16.0 * u - head_h - pad * 2.0;
        let row_h = 38.0 * u;
        let max_rows = (room / row_h).floor().max(1.0) as usize;
        let cols = if menu.items.len() > max_rows { 2 } else { 1 };
        (cols, row_h)
    };
    let rows = menu.items.len().div_ceil(columns);
    let w = (280.0 * u * columns as f32).min(viewport.w - 24.0 * u);
    let h = head_h + rows as f32 * row_h + pad * 2.0;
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
        let ry = panel.y + head_h + pad + (i % rows) as f32 * row_h;
        let col_w = (panel.w - 12.0 * u) / columns as f32;
        let rx = panel.x + 6.0 * u + (i / rows) as f32 * col_w;
        let row = Rect::new(rx, ry, col_w, row_h - 2.0 * u);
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
        let by = row.y + row.h * 0.5 + 6.0 * u;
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
    let heading_raw = crate::i18n::tf("meta.edit.title", &[("name", &modal.original_name)]);
    let heading = text.fit(&heading_raw, 20.0 * u, Face::Bold, w - pad * 2.0 - 34.0 * u);
    text.draw(
        canvas,
        (panel.x + pad + 30.0 * u, panel.y + 38.0 * u),
        &heading,
        20.0 * u,
        Face::Bold,
        c.text,
    );

    // Reset and Artwork on the left, Cancel and Save on the right, or in more rows.
    let edit_btn_labels = [
        crate::i18n::t("meta.edit.reset_btn"),
        crate::i18n::t("meta.edit.artwork_btn"),
        crate::i18n::t("common.cancel"),
        crate::i18n::t("common.save"),
    ];
    let edit_btn_widths: Vec<f32> = edit_btn_labels
        .iter()
        .map(|l| (text.width(l, 15.0 * u, Face::Bold) + 46.0 * u).max(98.0 * u))
        .collect();
    let btn_h = 36.0 * u;
    let (btns, btn_top) = crate::style::dialog_buttons(
        &edit_btn_widths,
        2,
        (panel.x + pad, w - pad * 2.0),
        panel.y + panel.h - 18.0 * u,
        btn_h,
        10.0 * u,
    );

    // The fields are what is over the buttons. Where that is too low for all of them, they move
    // with the focused one, so that it and the next one are seen.
    let edit_field_labels = [
        crate::i18n::t("meta.edit.field_title"),
        crate::i18n::t("home.year"),
        crate::i18n::t("home.developer"),
        crate::i18n::t("home.publisher"),
        crate::i18n::t("meta.edit.field_genres"),
        crate::i18n::t("home.players"),
        crate::i18n::t("meta.edit.field_description"),
    ];
    let label_w = edit_field_labels
        .iter()
        .map(|l| text.width(l, 15.0 * u, Face::Bold) + 14.0 * u)
        .fold(115.0 * u, f32::max)
        .min(165.0 * u);
    let box_h_of = |i: usize| if i == 6 { 88.0 * u } else { 38.0 * u };
    let end_of = |i: usize| (0..=i.min(6)).map(|f| box_h_of(f) + 10.0 * u).sum::<f32>();
    let fields =
        Rect::new(panel.x, panel.y + 60.0 * u, w, (btn_top - panel.y - 68.0 * u).max(48.0 * u));
    let focused_field = if modal.button.is_some() { 6 } else { modal.field };
    let most = (end_of(6) - fields.h).max(0.0);
    let moved = (end_of(focused_field + 1) - fields.h)
        .min(end_of(focused_field) - box_h_of(focused_field) - 10.0 * u)
        .clamp(0.0, most);
    let mut y = fields.y + 2.0 * u - moved;
    canvas.push_scroll_clip(fields);
    for (i, label) in edit_field_labels.iter().enumerate() {
        let is_desc = i == 6;
        let box_h = box_h_of(i);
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
        let (y0, y1) =
            (field_rect.y.max(fields.y), (field_rect.y + box_h).min(fields.y + fields.h));
        if y1 > y0 {
            hits.push((Rect::new(field_rect.x, y0, field_rect.w, y1 - y0), EditHit::Field(i)));
        }
        y += box_h + 10.0 * u;
    }
    canvas.pop_clip();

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
    for (i, (icon, label, bg, fg, hit)) in [
        (ui::TRASH, edit_btn_labels[0], c.raised, c.danger, EditHit::Reset),
        (ui::IMAGE, edit_btn_labels[1], c.raised, c.text, EditHit::ChangeArtwork),
        (ui::CLOSE, edit_btn_labels[2], c.raised, c.text, EditHit::Cancel),
        (ui::CHECK, edit_btn_labels[3], c.accent, c.on_accent, EditHit::Save),
    ]
    .into_iter()
    .enumerate()
    {
        draw_btn(canvas, text, btns[i], icon, label, bg, fg, modal.button == Some(i));
        hits.push((btns[i], hit));
    }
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
    /// The providers that know games of its system.
    pub providers: &'static [ProviderChoice],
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
    pub fn new(
        game_name: String,
        provider: ProviderChoice,
        providers: &'static [ProviderChoice],
    ) -> Self {
        Self {
            query: game_name.clone(),
            game_name,
            provider,
            providers,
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
    let title_raw = crate::i18n::tf("meta.research.title", &[("name", &modal.game_name)]);
    let title = text.fit(&title_raw, 20.0 * u, Face::Bold, w - pad * 2.0 - 70.0 * u);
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
    let search_lbl = crate::i18n::t("common.search");
    let search_btn_w = (text.width(search_lbl, 15.0 * u, Face::Bold) + 28.0 * u).max(104.0 * u);
    let qbox = Rect::new(panel.x + pad, qy, w - pad * 2.0 - search_btn_w - 10.0 * u, 40.0 * u);
    crate::draw::draw_text_input(
        canvas,
        text,
        qbox,
        u,
        &modal.query,
        crate::i18n::t("meta.research.placeholder"),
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
        search_lbl,
        15.0 * u,
        Face::Bold,
        c.on_accent,
    );
    hits.push((sbtn, ResearchHit::SearchNow));

    // Provider selector pills
    let py = qy + 50.0 * u;
    let mut px = panel.x + pad;
    let prov_lbl = crate::i18n::t("meta.research.provider");
    px += text.draw(canvas, (px, py + 21.0 * u), prov_lbl, 14.0 * u, Face::Bold, c.dim) + 12.0 * u;
    let widths: Vec<f32> = modal
        .providers
        .iter()
        .map(|p| text.width(p.label(), 14.0 * u, Face::Bold) + 26.0 * u)
        .collect();
    let room = panel.x + panel.w - pad - px;
    let (places, pills_h) = crate::style::flow(&widths, (px, py), room, 30.0 * u, 10.0 * u);
    for (&prov, pr) in modal.providers.iter().zip(places) {
        let active = modal.provider == prov;
        canvas.rounded(pr, 8.0 * u, if active { c.accent } else { c.raised });
        let label = text.fit(prov.label(), 14.0 * u, Face::Bold, pr.w - 12.0 * u);
        text.draw_centred(
            canvas,
            (pr.x + pr.w / 2.0, pr.y + 20.0 * u),
            &label,
            14.0 * u,
            Face::Bold,
            if active { c.on_accent } else { c.text },
        );
        hits.push((pr, ResearchHit::Provider(prov)));
    }
    let py = py + pills_h - 30.0 * u;

    // Results area
    let list = Rect::new(
        panel.x + pad,
        py + 42.0 * u,
        w - pad * 2.0,
        panel.y + panel.h - (py + 42.0 * u) - 38.0 * u,
    );
    canvas.rounded(list, 10.0 * u, c.background);
    if modal.loading {
        let searching =
            crate::i18n::tf("meta.research.searching", &[("provider", modal.provider.label())]);
        text.draw_centred(
            canvas,
            (list.x + list.w / 2.0, list.y + list.h * 0.45),
            &searching,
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
        let empty = text.fit(
            crate::i18n::t("meta.research.no_matches"),
            15.0 * u,
            Face::Regular,
            list.w - 24.0 * u,
        );
        text.draw_centred(
            canvas,
            (list.x + list.w / 2.0, list.y + list.h * 0.45),
            &empty,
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
            let head_raw = format!("{}{year_str}", cand.title);
            let head = text.fit(&head_raw, 16.0 * u, Face::Bold, row.w - 24.0 * u);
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
    let apply_hint = format!(" {}    ", crate::i18n::t("meta.research.apply_match"));
    hx += text.draw(canvas, (hx + 4.0 * u, hy), &apply_hint, 13.0 * u, Face::Regular, c.dim)
        + 4.0 * u;
    hx += text.draw(canvas, (hx, hy), prompt::B, 15.0 * u, Face::Prompts, c.dim);
    let close_hint = format!(" {}", crate::i18n::t("common.close"));
    text.draw(canvas, (hx + 4.0 * u, hy), &close_hint, 13.0 * u, Face::Regular, c.dim);
}

/// One candidate canonical title shown in the **Identify Game** modal.
#[derive(Clone, Debug)]
pub struct IdentifyCandidate {
    /// Canonical ID to assign (data SHA-1 from `games.tsv`, Neo Geo set ID, or hub slug).
    pub id: String,
    /// Display title name.
    pub name: String,
    /// Subtitle showing release/region/publisher or source catalog.
    pub subtitle: String,
    /// Offline [`crate::titles::Title`] record when matched from `assets/titles/*.tsv`.
    pub title: Option<crate::titles::Title>,
}

/// State of the **Identify Game** modal (manual title match + single-file deep hash scan).
#[derive(Clone, Debug)]
pub struct IdentifyModal {
    /// Path to the file being identified.
    pub path: std::path::PathBuf,
    /// System index in [`crate::SYSTEMS`].
    pub system: usize,
    /// ROM file name displayed in the modal header.
    pub file_name: String,
    /// Formatted ROM file size.
    pub file_size: String,
    /// Current identification state before changes.
    pub current_kind: crate::library::IdKind,
    /// Current matched label, if any.
    pub current_label: Option<String>,
    /// Live search query text.
    pub query: String,
    /// Whether keyboard text input is focused on the search box.
    pub typing: bool,
    /// Matching titles for [`Self::query`].
    pub results: Vec<IdentifyCandidate>,
    /// Selected candidate row index.
    pub chosen: usize,
    /// Focused footer button (`0=Deep Scan`, `1=Clear Match` when shown, last=`Close`), or `None`
    /// when navigating the candidate list.
    pub footer_btn: Option<usize>,
}

impl IdentifyModal {
    /// Whether the Clear Match button is shown in the modal footer.
    #[must_use]
    pub fn can_clear(&self) -> bool {
        self.current_kind.is_identified()
    }

    /// Number of footer action buttons (`2` when unidentified, `3` when already identified).
    #[must_use]
    pub fn footer_count(&self) -> usize {
        if self.can_clear() { 3 } else { 2 }
    }
}

/// Hit targets inside the **Identify Game** modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentifyHit {
    /// Clicked the search box.
    QueryBox,
    /// Clicked a candidate title row.
    Candidate(usize),
    /// Clicked the Deep Scan File button.
    DeepScan,
    /// Clicked the Clear Match button.
    Clear,
    /// Clicked Close.
    Close,
    /// Clicked the backdrop outside the modal.
    Outside,
}

/// Draws the **Identify Game** modal for manual title matching and single-file deep scanning.
#[allow(clippy::too_many_arguments)]
pub fn draw_identify_modal(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    modal: &IdentifyModal,
    identifying: bool,
    hits: &mut Vec<(Rect, IdentifyHit)>,
) {
    let c = &theme.colours;
    canvas.fill(area, c.shade);
    hits.push((area, IdentifyHit::Outside));

    let w = (area.w * 0.72).clamp(480.0 * u, 740.0 * u).min(area.w - 24.0 * u);
    let h = (area.h * 0.80).clamp(360.0 * u, 580.0 * u).min(area.h - 24.0 * u);
    let panel = Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h);
    canvas.rounded(panel, 16.0 * u, c.panel);
    canvas.outline(panel, 16.0 * u, 1.5 * u, c.high);

    let pad = 20.0 * u;
    let inner_w = w - pad * 2.0;

    // Header: icon + title + system pill + status badge + close button
    let close_r =
        Rect::new(panel.x + panel.w - pad - 32.0 * u, panel.y + 14.0 * u, 32.0 * u, 32.0 * u);
    canvas.rounded(close_r, 8.0 * u, c.raised);
    text.draw_centred(
        canvas,
        (close_r.x + close_r.w * 0.5, close_r.y + 21.0 * u),
        ui::CLOSE,
        16.0 * u,
        Face::Icons,
        c.text,
    );
    hits.push((close_r, IdentifyHit::Close));

    let mut hx = panel.x + pad;
    let hy = panel.y + 35.0 * u;
    hx += text.draw(canvas, (hx, hy), ui::DATABASE, 20.0 * u, Face::Icons, c.accent) + 9.0 * u;
    hx += text.draw(
        canvas,
        (hx, hy),
        crate::i18n::t("meta.identify.title"),
        19.0 * u,
        Face::Bold,
        c.text,
    ) + 10.0 * u;

    let sys_lbl = crate::SYSTEMS.get(modal.system).map_or("", |s| s.label);
    if !sys_lbl.is_empty() && hx + 60.0 * u < close_r.x {
        let sw = text.width(sys_lbl, 11.0 * u, Face::Bold) + 14.0 * u;
        let sr = Rect::new(hx, panel.y + 20.0 * u, sw, 20.0 * u);
        canvas.rounded(sr, 5.0 * u, c.system(modal.system));
        text.draw_centred(
            canvas,
            (sr.x + sr.w * 0.5, sr.y + 14.0 * u),
            sys_lbl,
            11.0 * u,
            Face::Bold,
            Rgba::hex(0xffffff),
        );
        hx += sw + 8.0 * u;
    }
    let badge_room = (close_r.x - hx - 8.0 * u).max(0.0);
    if badge_room > 50.0 * u {
        let _ = crate::shells::draw_id_badge(
            canvas,
            text,
            hx,
            panel.y + 30.0 * u,
            badge_room,
            modal.current_kind,
            identifying,
            theme,
            u,
        );
    }

    // Sub-header: ROM filename + current match
    let sub_raw = match &modal.current_label {
        Some(lbl) if modal.current_kind.is_identified() => {
            let matched = crate::i18n::tf("meta.identify.matched", &[("label", lbl)]);
            format!("{} ({})  \u{00b7}  {matched}", modal.file_name, modal.file_size)
        }
        _ => format!("{} ({})", modal.file_name, modal.file_size),
    };
    let sub_fit = text.fit(&sub_raw, 12.5 * u, Face::Regular, inner_w);
    text.draw(
        canvas,
        (panel.x + pad, panel.y + 56.0 * u),
        &sub_fit,
        12.5 * u,
        Face::Regular,
        c.dim,
    );

    // Search input box
    let qy = panel.y + 68.0 * u;
    let qbox = Rect::new(panel.x + pad, qy, inner_w, 38.0 * u);
    crate::draw::draw_text_input(
        canvas,
        text,
        qbox,
        u,
        &modal.query,
        crate::i18n::t("meta.identify.placeholder"),
        modal.typing,
        15.0 * u,
        c,
    );
    hits.push((qbox, IdentifyHit::QueryBox));

    // Footer action buttons (allocated from bottom up via style::dialog_buttons so nothing clips)
    let btn_h = 36.0 * u;
    let mut actions: Vec<(&str, &str, IdentifyHit, bool)> = vec![(
        ui::REFRESH,
        crate::i18n::t("meta.ctx.deep_scan"),
        IdentifyHit::DeepScan,
        !modal.current_kind.is_identified() || modal.results.is_empty(),
    )];
    if modal.can_clear() {
        actions.push((
            ui::TRASH,
            crate::i18n::t("meta.identify.clear_match"),
            IdentifyHit::Clear,
            false,
        ));
    }
    actions.push((ui::CLOSE, crate::i18n::t("common.close"), IdentifyHit::Close, false));
    let widths: Vec<f32> = actions
        .iter()
        .map(|(ic, lbl, _, _)| {
            text.width(ic, 14.0 * u, Face::Icons) + text.width(lbl, 13.0 * u, Face::Bold) + 26.0 * u
        })
        .collect();
    let (places, footer_y) = crate::style::dialog_buttons(
        &widths,
        actions.len(),
        (panel.x + pad, inner_w),
        panel.y + panel.h - pad,
        btn_h,
        8.0 * u,
    );

    // Scrollable candidate list
    let list_y = qy + 46.0 * u;
    let list_h = (footer_y - 10.0 * u - list_y).max(80.0 * u);
    let list = Rect::new(panel.x + pad, list_y, inner_w, list_h);
    canvas.rounded(list, 10.0 * u, c.background);
    if modal.results.is_empty() {
        let msg = text.wrap(
            crate::i18n::t("meta.identify.no_matches"),
            14.0 * u,
            Face::Regular,
            list.w - 28.0 * u,
            3,
        );
        for (i, line) in msg.iter().enumerate() {
            text.draw_centred(
                canvas,
                (list.x + list.w * 0.5, list.y + list.h * 0.42 + i as f32 * 20.0 * u),
                line,
                14.0 * u,
                Face::Regular,
                c.dim,
            );
        }
    } else {
        let row_h = 50.0 * u;
        let max_rows = (list.h / row_h).floor().max(1.0) as usize;
        let first = modal.chosen.saturating_sub(max_rows.saturating_sub(1));
        canvas.clip(list);
        for (idx, cand) in modal.results.iter().enumerate().skip(first).take(max_rows) {
            let ry = list.y + 4.0 * u + (idx - first) as f32 * row_h;
            let row = Rect::new(list.x + 6.0 * u, ry, list.w - 12.0 * u, row_h - 4.0 * u);
            let sel = modal.footer_btn.is_none() && idx == modal.chosen;
            if sel {
                canvas.rounded(row, 8.0 * u, c.high);
            }
            let head = text.fit(&cand.name, 15.0 * u, Face::Bold, row.w - 20.0 * u);
            text.draw(
                canvas,
                (row.x + 10.0 * u, row.y + 20.0 * u),
                &head,
                15.0 * u,
                Face::Bold,
                c.text,
            );
            if !cand.subtitle.is_empty() {
                let sub = text.fit(&cand.subtitle, 12.5 * u, Face::Regular, row.w - 20.0 * u);
                text.draw(
                    canvas,
                    (row.x + 10.0 * u, row.y + 37.0 * u),
                    &sub,
                    12.5 * u,
                    Face::Regular,
                    c.dim,
                );
            }
            hits.push((row, IdentifyHit::Candidate(idx)));
        }
        canvas.unclip();
    }

    // Paint footer buttons
    for (i, ((icon, label, hit, primary), r)) in actions.iter().zip(places).enumerate() {
        let focused = modal.footer_btn == Some(i);
        let bg = if focused || *primary { c.accent } else { c.raised };
        let fg = if focused || *primary { c.on_accent } else { c.text };
        canvas.rounded(r, 8.0 * u, bg);
        if focused {
            canvas.outline(r, 8.0 * u, 2.0 * u, c.text);
        }
        let icw = text.width(icon, 14.0 * u, Face::Icons);
        let start = r.x + (r.w - widths[i]) * 0.5 + 10.0 * u;
        let ty = r.y + r.h * 0.65;
        text.draw(canvas, (start, ty), icon, 14.0 * u, Face::Icons, fg);
        text.draw(canvas, (start + icw + 6.0 * u, ty), label, 13.0 * u, Face::Bold, fg);
        hits.push((r, *hit));
    }
}

/// Live status of a user-triggered library rescan (local or server), displayed inside Settings
/// so rescan triggers always show immediate scanning feedback and a clear completion summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RescanNotice {
    /// Rescan is actively running (animated spinner + status text).
    Running {
        /// Status message while scanning (e.g. `"Scanning game folders..."`).
        label: String,
    },
    /// Rescan completed (or failed) with a concrete summary shown for several seconds.
    Done {
        /// Completion summary or error message.
        message: String,
        /// `true` when the rescan failed or reported unreadable folder warnings.
        is_error: bool,
    },
}

/// Draws a live status strip for user-triggered library rescans (active spinner while scanning,
/// check/warning icon with concrete counts upon completion).
pub fn draw_rescan_strip(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    bar: Rect,
    notice: &RescanNotice,
    phase_secs: f32,
) {
    let c = &theme.colours;
    let r = 10.0 * u;
    let (tint, bg_tint) = match notice {
        RescanNotice::Running { .. } => (c.accent, c.accent.alpha(34)),
        RescanNotice::Done { is_error: false, .. } => {
            let ok = crate::style::ok_ink(c.panel);
            (ok, ok.alpha(34))
        }
        RescanNotice::Done { is_error: true, .. } => (c.danger, c.danger.alpha(36)),
    };
    canvas.rounded(bar, r, c.panel);
    canvas.rounded(bar, r, bg_tint);
    canvas.outline(bar, r, 1.5 * u, tint);

    let by = bar.y + bar.h * 0.5 + 4.6 * u;
    match notice {
        RescanNotice::Running { label } => {
            // Animated 8-dot radial spinner on the left side of the strip.
            let cx = bar.x + 20.0 * u;
            let cy = bar.y + bar.h * 0.5;
            let rad = 6.5 * u;
            let step = ((phase_secs * 10.0) as i32).rem_euclid(8);
            for i in 0..8 {
                let angle = (i as f32) * std::f32::consts::TAU / 8.0;
                let dist = (step - i).rem_euclid(8);
                let alpha = match dist {
                    0 => 255,
                    1 => 200,
                    2 => 145,
                    3 => 95,
                    _ => 48,
                };
                let px = cx + angle.cos() * rad;
                let py = cy + angle.sin() * rad;
                canvas.circle((px, py), 1.8 * u, tint.alpha(alpha));
            }
            let badge = crate::i18n::t("meta.scan.scanning");
            let bw = text.width(badge, 12.0 * u, Face::MonoBold) + 18.0 * u;
            let pill =
                Rect::new(bar.x + bar.w - bw - 6.0 * u, bar.y + 6.0 * u, bw, bar.h - 12.0 * u);
            canvas.rounded(pill, 7.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (pill.x + pill.w * 0.5, bar.y + bar.h * 0.5 + 4.2 * u),
                badge,
                12.0 * u,
                Face::MonoBold,
                c.text,
            );
            let x = bar.x + 36.0 * u;
            let max_w = (pill.x - x - 10.0 * u).max(20.0 * u);
            let fit = text.fit(label, 13.5 * u, Face::Bold, max_w);
            text.draw(canvas, (x, by), &fit, 13.5 * u, Face::Bold, c.text);
        }
        RescanNotice::Done { message, is_error } => {
            let icon = if *is_error { ui::WARNING } else { ui::CHECK };
            let x = bar.x + 12.0 * u;
            let x = x
                + text.draw(canvas, (x, by + 1.0 * u), icon, 16.0 * u, Face::Icons, tint)
                + 8.0 * u;
            let max_w = (bar.x + bar.w - x - 12.0 * u).max(20.0 * u);
            let fit = text.fit(message, 13.5 * u, Face::Bold, max_w);
            text.draw(canvas, (x, by), &fit, 13.5 * u, Face::Bold, c.text);
        }
    }
}

/// Active top progress strip: either a user-triggered metadata/artwork scrape or background
/// library rescan / identification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanBanner {
    /// Active or recently stopped metadata/artwork scrape progress.
    Scrape(ScrapeProgress),
    /// Active background library identification / rescan progress.
    Identify(crate::library::IdentifyProgress),
}

/// Hit targets in the strip of a scan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanHit {
    /// End the scan, or put away a strip that says why it stopped.
    Close,
    /// Scan again for what is missing.
    Again,
}

/// The height of a scan's strip.
pub const SCAN_STRIP_H: f32 = 42.0;

/// **Draws the strip of a scan** ([`ScrapeProgress::shown`]), which fills as it goes on. One that
/// stopped says why, and can be started again.
pub fn draw_scan_strip(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    bar: Rect,
    progress: &ScrapeProgress,
    hits: &mut Vec<(Rect, ScanHit)>,
) {
    let c = &theme.colours;
    let r = 10.0 * u;
    let tint = if progress.active { c.accent } else { c.danger };
    canvas.rounded(bar, r, c.panel);
    let filled = bar.w * progress.share();
    if filled > 0.0 {
        canvas.push_clip(Rect::new(bar.x, bar.y, filled, bar.h));
        canvas.rounded(bar, r, tint.alpha(70));
        canvas.pop_clip();
    }
    canvas.outline(bar, r, 1.5 * u, tint);

    let buttons: &[(&str, ScanHit, Rgba, Rgba)] = if progress.active {
        &[(crate::i18n::t("common.cancel"), ScanHit::Close, c.raised, c.text)]
    } else {
        &[
            (crate::i18n::t("common.close"), ScanHit::Close, c.raised, c.text),
            (crate::i18n::t("common.try_again"), ScanHit::Again, c.accent, c.on_accent),
        ]
    };
    let by = bar.y + bar.h * 0.5 + 4.6 * u;
    let mut right = bar.x + bar.w - 3.0 * u;
    for &(label, hit, bg, fg) in buttons {
        let w = text.width(label, 12.5 * u, Face::Bold) + 22.0 * u;
        let place = Rect::new(right - w, bar.y + 3.0 * u, w, bar.h - 6.0 * u);
        canvas.rounded(place, 8.0 * u, bg);
        let at = (place.x + place.w * 0.5, by);
        text.draw_centred(canvas, at, label, 12.5 * u, Face::Bold, fg);
        hits.push((place, hit));
        right = place.x - 6.0 * u;
    }

    let icon = if progress.active { ui::CLOUD_DOWN } else { ui::WARNING };
    let x = bar.x + 12.0 * u;
    let x = x + text.draw(canvas, (x, by + 1.0 * u), icon, 16.0 * u, Face::Icons, tint) + 8.0 * u;
    let says = progress.says();
    let says = text.fit(&says, 13.5 * u, Face::Bold, (right - x - 6.0 * u).max(20.0 * u));
    text.draw(canvas, (x, by), &says, 13.5 * u, Face::Bold, c.text);
}

/// **Draws the strip for background library identification** ([`crate::library::IdentifyProgress`]),
/// filling as files are hashed and identified so large folder scans are visible across all shells.
pub fn draw_identify_strip(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    bar: Rect,
    progress: &crate::library::IdentifyProgress,
) {
    let c = &theme.colours;
    let r = 10.0 * u;
    let tint = c.accent;
    canvas.rounded(bar, r, c.panel);
    let filled = bar.w * progress.share();
    if filled > 0.0 {
        canvas.push_clip(Rect::new(bar.x, bar.y, filled, bar.h));
        canvas.rounded(bar, r, tint.alpha(70));
        canvas.pop_clip();
    }
    canvas.outline(bar, r, 1.5 * u, tint);

    let by = bar.y + bar.h * 0.5 + 4.6 * u;
    let pct = format!("{}%", (progress.share() * 100.0).round() as u32);
    let pw = text.width(&pct, 12.0 * u, Face::MonoBold) + 18.0 * u;
    let pill = Rect::new(bar.x + bar.w - pw - 6.0 * u, bar.y + 6.0 * u, pw, bar.h - 12.0 * u);
    canvas.rounded(pill, 7.0 * u, c.raised);
    text.draw_centred(
        canvas,
        (pill.x + pill.w * 0.5, bar.y + bar.h * 0.5 + 4.2 * u),
        &pct,
        12.0 * u,
        Face::MonoBold,
        c.text,
    );
    let right = pill.x - 8.0 * u;

    let x = bar.x + 12.0 * u;
    let x = x
        + text.draw(canvas, (x, by + 1.0 * u), ui::DATABASE, 16.0 * u, Face::Icons, tint)
        + 8.0 * u;
    let says = progress.says();
    let says = text.fit(&says, 13.5 * u, Face::Bold, (right - x - 6.0 * u).max(20.0 * u));
    text.draw(canvas, (x, by), &says, 13.5 * u, Face::Bold, c.text);
}

/// Draws a live progress strip for background core updates inside Settings (when not already on
/// the `Cores` tab), matching the visual style of library identification and artwork scrape bars.
pub fn draw_core_update_strip(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    bar: Rect,
    phase: &crate::cores::UpdatePhase,
) {
    let c = &theme.colours;
    let r = 10.0 * u;
    let tint = c.accent;
    let (icon, says, share) = match phase {
        crate::cores::UpdatePhase::Checking => {
            (ui::REFRESH, "Checking emuforge.org for core updates...".into(), 0.0)
        }
        crate::cores::UpdatePhase::Updating { current, done, total } => {
            let pct =
                if *total == 0 { 0.0 } else { (*done as f32 / *total as f32).clamp(0.0, 1.0) };
            (ui::CLOUD_DOWN, format!("Updating {current} ({} of {total})...", done + 1), pct)
        }
        _ => return,
    };
    canvas.rounded(bar, r, c.panel);
    let filled = bar.w * share;
    if filled > 0.0 {
        canvas.push_clip(Rect::new(bar.x, bar.y, filled, bar.h));
        canvas.rounded(bar, r, tint.alpha(70));
        canvas.pop_clip();
    }
    canvas.outline(bar, r, 1.5 * u, tint);
    let by = bar.y + bar.h * 0.5 + 4.6 * u;
    let x = bar.x + 12.0 * u;
    let x = x + text.draw(canvas, (x, by + 1.0 * u), icon, 16.0 * u, Face::Icons, tint) + 8.0 * u;
    let fit = text.fit(&says, 13.5 * u, Face::Bold, (bar.x + bar.w - x - 12.0 * u).max(20.0 * u));
    text.draw(canvas, (x, by), &fit, 13.5 * u, Face::Bold, c.text);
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
    let heading_raw = crate::i18n::tf("meta.artwork.title", &[("name", &modal.game_name)]);
    let heading = text.fit(
        &heading_raw,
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
            "{} {}{}  [{}/{}]",
            crate::i18n::t("meta.artwork.sgdb_match"),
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
            crate::i18n::t("common.import"),
            13.5 * u,
            Face::Bold,
            c.on_accent,
        );
        hits.push((imp_r, ArtHit::LocalApply));
        y += lh + 10.0 * u;
    }

    // 5. Bottom Footer Actions & Note Reserve
    // Local Image needs a path to a file, which a phone does not have.
    let local = !cfg!(any(target_os = "android", target_os = "ios"));
    let btn_h = 36.0 * u;
    let art_btn_labels = [
        crate::i18n::t("meta.artwork.local_image"),
        crate::i18n::t("meta.artwork.hide_slot"),
        crate::i18n::t("meta.artwork.reset_slot"),
        crate::i18n::t("meta.artwork.apply_selected"),
        crate::i18n::t("common.close"),
    ];
    let all_widths: Vec<f32> = art_btn_labels
        .iter()
        .map(|l| (text.width(l, 13.0 * u, Face::Bold) + 40.0 * u).max(96.0 * u))
        .collect();
    let widths = if local { &all_widths[..] } else { &all_widths[1..] };
    let footer_end = panel.y + panel.h - pad;
    let (mut footer, footer_y) = crate::style::dialog_buttons(
        widths,
        widths.len() - 2,
        (panel.x + pad, inner_w),
        footer_end,
        btn_h,
        8.0 * u,
    );
    let note_h = if modal.note.is_some() || modal.is_hidden { 22.0 * u } else { 0.0 };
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
            crate::i18n::t("meta.artwork.loading"),
            15.5 * u,
            Face::Bold,
            c.dim,
        );
    } else if modal.candidates.is_empty() {
        let msg = if modal.is_hidden {
            crate::i18n::tf("meta.artwork.slot_hidden", &[("slot", modal.slot.label())])
        } else {
            crate::i18n::tf("meta.artwork.no_options", &[("slot", modal.slot.label())])
        };
        text.draw_centred(
            canvas,
            (grid_rect.x + grid_rect.w * 0.5, grid_rect.y + grid_rect.h * 0.44),
            &msg,
            15.5 * u,
            Face::Bold,
            c.dim,
        );
        let hint_fit = text.fit(
            crate::i18n::t("meta.artwork.empty_hint"),
            12.5 * u,
            Face::Regular,
            grid_rect.w - 20.0 * u,
        );
        text.draw_centred(
            canvas,
            (grid_rect.x + grid_rect.w * 0.5, grid_rect.y + grid_rect.h * 0.44 + 24.0 * u),
            &hint_fit,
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
                    crate::i18n::t("common.loading"),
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
                let active_lbl = crate::i18n::t("common.active");
                let aw = text.width(active_lbl, 9.5 * u, Face::Bold) + 12.0 * u;
                let ar =
                    Rect::new(art_r.x + art_r.w - aw - 6.0 * u, art_r.y + 6.0 * u, aw, 18.0 * u);
                canvas.rounded(ar, 6.0 * u, Rgba::hex(0x16a34a));
                text.draw_centred(
                    canvas,
                    (ar.x + ar.w * 0.5, ar.y + 12.5 * u),
                    active_lbl,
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
            crate::i18n::tf("meta.artwork.hidden_restore_hint", &[("slot", modal.slot.label())])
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

    let (apply_bg, apply_fg) =
        if modal.candidates.is_empty() { (c.raised, c.dim) } else { (c.accent, c.on_accent) };
    let (local_bg, local_fg) = if modal.local_path.is_some() {
        (c.accent.alpha(42), c.accent)
    } else {
        (c.raised, c.text)
    };
    let reset_fg = if modal.has_player_override { c.danger } else { c.dim };
    if !local {
        footer.insert(0, Rect::new(0.0, 0.0, 0.0, 0.0));
    }
    for (i, (icon, label, bg, fg, hit)) in [
        (ui::FOLDER_OPEN, art_btn_labels[0], local_bg, local_fg, ArtHit::LocalToggle),
        (ui::EYE_SLASH, art_btn_labels[1], c.raised, c.text, ArtHit::Hide),
        (ui::REFRESH, art_btn_labels[2], c.raised, reset_fg, ArtHit::Reset),
        (ui::CHECK, art_btn_labels[3], apply_bg, apply_fg, ArtHit::ApplySelected),
        (ui::CLOSE, art_btn_labels[4], c.raised, c.text, ArtHit::Close),
    ]
    .into_iter()
    .enumerate()
    .skip(usize::from(!local))
    {
        draw_pill(canvas, text, footer[i], icon, label, bg, fg, modal.footer_btn == Some(i));
        if hit != ArtHit::ApplySelected || !modal.candidates.is_empty() {
            hits.push((footer[i], hit));
        }
    }
}
