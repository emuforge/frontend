//! **Renderer for Global Settings -> Saves** (battery saves, multi-save backups, import/export,
//! and savestate slot inspection/cleanup across all emuforge cores).

use std::collections::HashMap;
use std::path::PathBuf;

use crate::draw::{Canvas, Face, Image, Rect, Rgba, Text};
use crate::icons::{prompt, ui};
use crate::saves::{self, CoreSavesSummary, GameSaveEntry};
use crate::setup::{SavesHit, SavesPage, SavesTab, Setup};
use crate::setup_view::Hit;
use crate::theme::Theme;

const LIVE_OK: Rgba = Rgba::hex(0x34c759);

/// Maximum decoded `.bmp` savestate thumbnails kept resident in Settings -> Saves.
const MAX_STATE_THUMBS: usize = 64;

/// Cache of decoded `.bmp` savestate slot thumbnails and filesystem scan results for `Saves`,
/// eliminating recursive directory walks on every render frame.
#[derive(Default)]
pub struct StateThumbCache {
    cache: HashMap<PathBuf, Option<Image>>,
    cores_scan: Option<Vec<CoreSavesSummary>>,
    core_games: HashMap<(PathBuf, String), Vec<GameSaveEntry>>,
    game_slots: HashMap<(PathBuf, String), Vec<saves::SlotSummary>>,
    backups: HashMap<(PathBuf, String), Vec<saves::SaveBackup>>,
    imports: HashMap<PathBuf, Vec<saves::SaveBackup>>,
}

impl StateThumbCache {
    /// Clears cached thumbnails and directory scans (e.g. after deleting/importing/restoring).
    pub fn clear(&mut self) {
        self.cache.clear();
        self.cores_scan = None;
        self.core_games.clear();
        self.game_slots.clear();
        self.backups.clear();
        self.imports.clear();
    }

    fn cores(&mut self, setup: &Setup) -> &[CoreSavesSummary] {
        self.cores_scan.get_or_insert_with(|| {
            saves::scan_cores(&setup.facts.data, setup.facts.android, &setup.facts.game_titles)
        })
    }

    fn games_for(
        &mut self,
        core_dir: &std::path::Path,
        emulator: &str,
        setup: &Setup,
    ) -> &[GameSaveEntry] {
        let key = (core_dir.to_path_buf(), emulator.to_owned());
        self.core_games.entry(key).or_insert_with(|| {
            saves::scan_core_games_in_dir(
                core_dir,
                &setup.facts.data,
                emulator,
                &setup.facts.game_titles,
            )
        })
    }

    fn slots_for(&mut self, core_dir: &std::path::Path, game_id: &str) -> &[saves::SlotSummary] {
        let key = (core_dir.to_path_buf(), game_id.to_owned());
        self.game_slots.entry(key).or_insert_with(|| saves::list_game_slots(core_dir, game_id))
    }

    fn backups_for(&mut self, core_dir: &std::path::Path, game_id: &str) -> &[saves::SaveBackup] {
        let key = (core_dir.to_path_buf(), game_id.to_owned());
        self.backups.entry(key).or_insert_with(|| saves::list_backups(core_dir, game_id))
    }

    fn imports_for(&mut self, core_dir: &std::path::Path) -> &[saves::SaveBackup] {
        self.imports
            .entry(core_dir.to_path_buf())
            .or_insert_with(|| saves::list_importable(core_dir))
    }

    fn get(&mut self, bmp_path: &PathBuf) -> Option<&Image> {
        if !self.cache.contains_key(bmp_path) {
            if self.cache.len() >= MAX_STATE_THUMBS {
                self.cache.clear();
            }
            let loaded = std::fs::read(bmp_path)
                .ok()
                .and_then(|bytes| forge_app::files::read_bmp(&bytes))
                .map(|(size, rgba)| Image::new(rgba, size));
            self.cache.insert(bmp_path.clone(), loaded);
        }
        self.cache.get(bmp_path).and_then(Option::as_ref)
    }
}

/// Draws the Global Settings -> `Saves` category (Overview/Cores, Core Games, or Game Detail).
#[allow(clippy::too_many_arguments)]
pub fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    setup: &Setup,
    thumbs: &mut StateThumbCache,
    scrolled: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    match &setup.saves.page {
        SavesPage::CoreList => {
            draw_core_list(
                canvas, text, theme, u, area, mobile, setup, thumbs, scrolled, follow, max_scroll,
                hits,
            );
        }
        SavesPage::CoreGames { emulator, display_name, core_dir, .. } => {
            draw_core_games(
                canvas,
                text,
                theme,
                u,
                area,
                mobile,
                emulator,
                display_name,
                core_dir,
                setup,
                thumbs,
                scrolled,
                follow,
                max_scroll,
                hits,
            );
        }
        SavesPage::GameDetail { emulator, display_name, core_dir, game_id, title, tab, .. } => {
            draw_game_detail(
                canvas,
                text,
                theme,
                u,
                area,
                mobile,
                emulator,
                display_name,
                core_dir,
                game_id,
                title,
                *tab,
                setup,
                thumbs,
                scrolled,
                follow,
                max_scroll,
                hits,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_core_list(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    setup: &Setup,
    thumbs: &mut StateThumbCache,
    scrolled: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    let cores: Vec<CoreSavesSummary> = thumbs.cores(setup).to_vec();
    let mut y = area.y;

    // Top storage summary card
    let sum_h = 68.0 * u;
    let sum_r = Rect::new(area.x, y, area.w, sum_h);
    let open_foc = !setup.sidebar_focus && !mobile && setup.saves.selected == 0;
    canvas.rounded(sum_r, 12.0 * u, c.panel);
    canvas.outline(
        sum_r,
        12.0 * u,
        if open_foc { 1.5 * u } else { 1.0 * u },
        if open_foc { c.accent } else { c.high },
    );

    let total_bytes: u64 = cores.iter().map(|s| s.total_bytes).sum();
    let total_saves: usize = cores.iter().map(|s| s.save_count).sum();
    let total_backups: usize = cores.iter().map(|s| s.backup_count).sum();
    let total_states: usize = cores.iter().map(|s| s.state_count).sum();

    let mut right_edge = sum_r.x + sum_r.w - 14.0 * u;
    if !setup.facts.android {
        let open_lbl = crate::i18n::t("settings.saves.open_folder");
        let btn_w = (text.width(open_lbl, 12.5 * u, Face::Bold) + 28.0 * u).max(132.0 * u);
        let btn_h = 38.0 * u;
        let btn_r = Rect::new(right_edge - btn_w, sum_r.y + (sum_h - btn_h) * 0.5, btn_w, btn_h);
        canvas.rounded(btn_r, 8.0 * u, c.raised);
        if open_foc {
            canvas.outline(btn_r, 8.0 * u, 2.0 * u, c.accent);
        }
        text.draw_centred(
            canvas,
            (btn_r.x + btn_r.w * 0.5, btn_r.y + btn_r.h * 0.65),
            open_lbl,
            12.5 * u,
            Face::Bold,
            c.text,
        );
        hits.push((btn_r, Hit::Saves(SavesHit::OpenDataFolder)));
        right_edge = btn_r.x - 12.0 * u;
    }

    let text_max = (right_edge - sum_r.x - 16.0 * u).max(100.0 * u);
    let hdr_txt = crate::i18n::tf(
        "settings.saves.header_size",
        &[("size", &saves::format_bytes(total_bytes))],
    );
    text.draw(
        canvas,
        (sum_r.x + 16.0 * u, sum_r.y + 26.0 * u),
        &text.fit(&hdr_txt, 15.5 * u, Face::Bold, text_max),
        15.5 * u,
        Face::Bold,
        c.text,
    );
    let sub = crate::i18n::tf(
        "settings.saves.summary",
        &[
            ("saves", &total_saves.to_string()),
            ("backups", &total_backups.to_string()),
            ("states", &total_states.to_string()),
            ("cores", &cores.len().to_string()),
        ],
    );
    text.draw(
        canvas,
        (sum_r.x + 16.0 * u, sum_r.y + 48.0 * u),
        &text.fit(&sub, 12.5 * u, Face::Regular, text_max),
        12.5 * u,
        Face::Regular,
        c.dim,
    );
    y += sum_h + 14.0 * u;

    text.draw(
        canvas,
        (area.x, y + 14.0 * u),
        crate::i18n::t("settings.saves.by_system"),
        12.0 * u,
        crate::setup_view::section_face(theme),
        crate::setup_view::section_col(theme, c.dim),
    );
    y += 22.0 * u;

    if cores.is_empty() {
        let card = Rect::new(area.x, y, area.w, 84.0 * u);
        canvas.rounded(card, 12.0 * u, c.panel);
        text.draw(
            canvas,
            (card.x + 16.0 * u, card.y + 34.0 * u),
            crate::i18n::t("settings.saves.none_yet"),
            15.0 * u,
            Face::Bold,
            c.text,
        );
        text.draw(
            canvas,
            (card.x + 16.0 * u, card.y + 58.0 * u),
            &text.fit(
                crate::i18n::t("settings.saves.none_hint"),
                12.5 * u,
                Face::Regular,
                card.w - 32.0 * u,
            ),
            12.5 * u,
            Face::Regular,
            c.dim,
        );
        *max_scroll = 0.0;
        return;
    }

    let list_area = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(80.0 * u));
    let row_h = 58.0 * u;
    let gap = 8.0 * u;
    let base_idx = usize::from(!setup.facts.android);
    let content_h = cores.len() as f32 * (row_h + gap);
    *max_scroll = (content_h - list_area.h).max(0.0);
    if follow && !setup.sidebar_focus && setup.saves.selected >= base_idx {
        let sel_y = (setup.saves.selected - base_idx) as f32 * (row_h + gap);
        if sel_y < *scrolled {
            *scrolled = sel_y;
        } else if sel_y + row_h > *scrolled + list_area.h {
            *scrolled = sel_y + row_h - list_area.h;
        }
    }
    let scroll = scrolled.clamp(0.0, *max_scroll);

    canvas.clip(list_area);
    let mut ry = list_area.y - scroll;
    for (idx, item) in cores.iter().enumerate() {
        let r = Rect::new(list_area.x, ry, list_area.w, row_h);
        if r.y + r.h >= list_area.y && r.y <= list_area.y + list_area.h {
            let sel = !setup.sidebar_focus && setup.saves.selected == idx + base_idx;
            canvas.rounded(r, 10.0 * u, if sel { c.high } else { c.panel });
            if sel {
                canvas.outline(r, 10.0 * u, 1.5 * u, c.accent);
            }
            let dot = Rect::new(r.x + 14.0 * u, r.y + (r.h - 10.0 * u) * 0.5, 10.0 * u, 10.0 * u);
            canvas.rounded(dot, 5.0 * u, c.system(item.system_idx));

            let size_lbl = saves::format_bytes(item.total_bytes);
            let sz_w = text.width(&size_lbl, 13.0 * u, Face::Bold) + 18.0 * u;
            let sz_r = Rect::new(r.x + r.w - 36.0 * u - sz_w, r.y + 15.0 * u, sz_w, 28.0 * u);
            canvas.rounded(sz_r, 7.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (sz_r.x + sz_r.w * 0.5, sz_r.y + sz_r.h * 0.66),
                &size_lbl,
                12.5 * u,
                Face::Bold,
                c.accent,
            );

            let tx = r.x + 34.0 * u;
            let max_w = (sz_r.x - tx - 14.0 * u).max(80.0 * u);
            let title = format!("{} ({})", item.display_name, item.emulator);
            let games_lbl = if item.game_count == 1 {
                "1 game".into()
            } else {
                format!("{} games", item.game_count)
            };
            let detail = format!(
                "{games_lbl} · {} saves · {} backups · {} states",
                item.save_count, item.backup_count, item.state_count
            );
            text.draw(
                canvas,
                (tx, r.y + 24.0 * u),
                &text.fit(&title, 14.5 * u, Face::Bold, max_w),
                14.5 * u,
                Face::Bold,
                c.text,
            );
            text.draw(
                canvas,
                (tx, r.y + 44.0 * u),
                &text.fit(&detail, 12.0 * u, Face::Regular, max_w),
                12.0 * u,
                Face::Regular,
                c.dim,
            );
            text.draw_centred(
                canvas,
                (r.x + r.w - 20.0 * u, r.y + r.h * 0.56),
                ui::CARET_RIGHT,
                16.0 * u,
                Face::Icons,
                c.dim,
            );
            push_clipped(hits, list_area, r, Hit::Saves(SavesHit::OpenCore(idx)));
        }
        ry += row_h + gap;
    }
    canvas.unclip();
}

#[allow(clippy::too_many_arguments)]
fn draw_core_games(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    emulator: &str,
    display_name: &str,
    core_dir: &std::path::Path,
    setup: &Setup,
    thumbs: &mut StateThumbCache,
    scrolled: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    let mut y = area.y;

    // Header row: <- All Cores + Core Title + Open Core Folder
    let hdr_h = 36.0 * u;
    let back_lbl = crate::i18n::t("settings.chrome.all_cores");
    let back_w = (text.width(back_lbl, 13.0 * u, Face::Bold) + 40.0 * u).max(112.0 * u);
    let back_r = Rect::new(area.x, y, back_w, hdr_h);
    canvas.rounded(back_r, 8.0 * u, c.raised);
    text.draw(
        canvas,
        (back_r.x + 10.0 * u, back_r.y + back_r.h * 0.65),
        ui::ARROW_LEFT,
        14.0 * u,
        Face::Icons,
        c.text,
    );
    text.draw(
        canvas,
        (back_r.x + 28.0 * u, back_r.y + back_r.h * 0.65),
        back_lbl,
        13.0 * u,
        Face::Bold,
        c.text,
    );
    hits.push((back_r, Hit::Saves(SavesHit::Back)));

    let mut right_edge = area.x + area.w;
    if !setup.facts.android {
        let open_lbl = crate::i18n::t("settings.saves.open_folder");
        let open_w = (text.width(open_lbl, 12.5 * u, Face::Bold) + 28.0 * u).max(128.0 * u);
        let open_r = Rect::new(right_edge - open_w, y, open_w, hdr_h);
        let open_foc = !setup.sidebar_focus && !mobile && setup.saves.selected == 0;
        canvas.rounded(open_r, 8.0 * u, c.raised);
        if open_foc {
            canvas.outline(open_r, 8.0 * u, 2.0 * u, c.accent);
        }
        text.draw_centred(
            canvas,
            (open_r.x + open_r.w * 0.5, open_r.y + open_r.h * 0.65),
            open_lbl,
            12.5 * u,
            Face::Bold,
            c.text,
        );
        hits.push((open_r, Hit::Saves(SavesHit::OpenCoreFolder)));
        right_edge = open_r.x - 10.0 * u;
    }

    let title = format!("{display_name} ({emulator})");
    text.draw(
        canvas,
        (back_r.x + back_r.w + 12.0 * u, y + hdr_h * 0.67),
        &text.fit(
            &title,
            15.5 * u,
            Face::Bold,
            (right_edge - (back_r.x + back_r.w) - 18.0 * u).max(60.0 * u),
        ),
        15.5 * u,
        Face::Bold,
        c.text,
    );
    y += hdr_h + 12.0 * u;

    let games: Vec<GameSaveEntry> = thumbs.games_for(core_dir, emulator, setup).to_vec();
    if games.is_empty() {
        let card = Rect::new(area.x, y, area.w, 64.0 * u);
        canvas.rounded(card, 10.0 * u, c.panel);
        text.draw(
            canvas,
            (card.x + 16.0 * u, card.y + 38.0 * u),
            crate::i18n::t("settings.saves.no_saves_core"),
            13.5 * u,
            Face::Regular,
            c.dim,
        );
        *max_scroll = 0.0;
        return;
    }

    let list_area = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(80.0 * u));
    let row_h = 58.0 * u;
    let gap = 8.0 * u;
    let base_idx = usize::from(!setup.facts.android);
    let content_h = games.len() as f32 * (row_h + gap);
    *max_scroll = (content_h - list_area.h).max(0.0);
    if follow && !setup.sidebar_focus && setup.saves.selected >= base_idx {
        let sel_y = (setup.saves.selected - base_idx) as f32 * (row_h + gap);
        if sel_y < *scrolled {
            *scrolled = sel_y;
        } else if sel_y + row_h > *scrolled + list_area.h {
            *scrolled = sel_y + row_h - list_area.h;
        }
    }
    let scroll = scrolled.clamp(0.0, *max_scroll);

    canvas.clip(list_area);
    let mut ry = list_area.y - scroll;
    for (idx, g) in games.iter().enumerate() {
        let r = Rect::new(list_area.x, ry, list_area.w, row_h);
        if r.y + r.h >= list_area.y && r.y <= list_area.y + list_area.h {
            let sel = !setup.sidebar_focus && setup.saves.selected == idx + base_idx;
            canvas.rounded(r, 10.0 * u, if sel { c.high } else { c.panel });
            if sel {
                canvas.outline(r, 10.0 * u, 1.5 * u, c.accent);
            }

            let size_lbl = saves::format_bytes(g.total_bytes);
            let sz_w = text.width(&size_lbl, 12.5 * u, Face::Bold) + 18.0 * u;
            let sz_r = Rect::new(r.x + r.w - 36.0 * u - sz_w, r.y + 15.0 * u, sz_w, 28.0 * u);
            canvas.rounded(sz_r, 7.0 * u, c.raised);
            text.draw_centred(
                canvas,
                (sz_r.x + sz_r.w * 0.5, sz_r.y + sz_r.h * 0.66),
                &size_lbl,
                12.5 * u,
                Face::Bold,
                c.accent,
            );

            let mut parts: Vec<String> = Vec::new();
            if g.save_path.is_some() {
                parts.push(format!("Save {}", saves::format_bytes(g.save_bytes)));
            }
            if g.backup_count > 0 {
                parts.push(if g.backup_count == 1 {
                    "1 backup".into()
                } else {
                    format!("{} backups", g.backup_count)
                });
            }
            if g.state_count > 0 {
                parts.push(if g.state_count == 1 {
                    "1 savestate".into()
                } else {
                    format!("{} savestates", g.state_count)
                });
            }
            let age = saves::format_age(g.last_modified);
            if !age.is_empty() {
                parts.push(age);
            }
            let sub = parts.join(" · ");

            let tx = r.x + 14.0 * u;
            let max_w = (sz_r.x - tx - 14.0 * u).max(80.0 * u);
            text.draw(
                canvas,
                (tx, r.y + 24.0 * u),
                &text.fit(&g.title, 14.5 * u, Face::Bold, max_w),
                14.5 * u,
                Face::Bold,
                c.text,
            );
            text.draw(
                canvas,
                (tx, r.y + 44.0 * u),
                &text.fit(&sub, 12.0 * u, Face::Regular, max_w),
                12.0 * u,
                Face::Regular,
                c.dim,
            );
            text.draw_centred(
                canvas,
                (r.x + r.w - 20.0 * u, r.y + r.h * 0.56),
                ui::CARET_RIGHT,
                16.0 * u,
                Face::Icons,
                c.dim,
            );
            push_clipped(hits, list_area, r, Hit::Saves(SavesHit::OpenGame(idx)));
        }
        ry += row_h + gap;
    }
    canvas.unclip();
}

#[allow(clippy::too_many_arguments)]
fn draw_game_detail(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    emulator: &str,
    display_name: &str,
    core_dir: &std::path::Path,
    game_id: &str,
    title: &str,
    tab: SavesTab,
    setup: &Setup,
    thumbs: &mut StateThumbCache,
    scrolled: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    let mut y = area.y;

    // Header row: <- Games + Game Title
    let hdr_h = 34.0 * u;
    let games_lbl = crate::i18n::t("common.games");
    let back_w = (text.width(games_lbl, 13.0 * u, Face::Bold) + 40.0 * u).max(98.0 * u);
    let back_r = Rect::new(area.x, y, back_w, hdr_h);
    canvas.rounded(back_r, 8.0 * u, c.raised);
    text.draw(
        canvas,
        (back_r.x + 10.0 * u, back_r.y + back_r.h * 0.65),
        ui::ARROW_LEFT,
        14.0 * u,
        Face::Icons,
        c.text,
    );
    text.draw(
        canvas,
        (back_r.x + 28.0 * u, back_r.y + back_r.h * 0.65),
        games_lbl,
        13.0 * u,
        Face::Bold,
        c.text,
    );
    hits.push((back_r, Hit::Saves(SavesHit::Back)));

    let head = format!("{title} · {display_name}");
    text.draw(
        canvas,
        (back_r.x + back_r.w + 12.0 * u, y + hdr_h * 0.66),
        &text.fit(&head, 15.0 * u, Face::Bold, (area.w - back_w - 16.0 * u).max(80.0 * u)),
        15.0 * u,
        Face::Bold,
        c.text,
    );
    y += hdr_h + 10.0 * u;

    // Sub-tabs with LB / RB hints: Battery Saves | Save States
    let tab_h = 32.0 * u;
    let mut tx = area.x;
    if !mobile {
        let lb_w = text.width(prompt::LB, 15.0 * u, Face::Prompts);
        text.draw(canvas, (tx, y + tab_h * 0.68), prompt::LB, 15.0 * u, Face::Prompts, c.dim);
        tx += lb_w + 6.0 * u;
    }
    for t in [SavesTab::BatterySaves, SavesTab::SaveStates] {
        let lbl = t.label();
        let tw = text.width(lbl, 13.0 * u, Face::Bold) + 24.0 * u;
        let tr = Rect::new(tx, y, tw, tab_h);
        let active = tab == t;
        canvas.rounded(tr, 8.0 * u, if active { c.accent } else { c.raised });
        text.draw_centred(
            canvas,
            (tr.x + tr.w * 0.5, tr.y + tr.h * 0.65),
            lbl,
            13.0 * u,
            Face::Bold,
            if active { c.on_accent } else { c.text },
        );
        hits.push((tr, Hit::Saves(SavesHit::Tab(t))));
        tx += tw + 8.0 * u;
    }
    if !mobile {
        text.draw(canvas, (tx, y + tab_h * 0.68), prompt::RB, 15.0 * u, Face::Prompts, c.dim);
    }

    let slots = thumbs.slots_for(core_dir, game_id).to_vec();
    if tab == SavesTab::SaveStates && !slots.is_empty() {
        let cw = 136.0 * u;
        let cr = Rect::new(area.x + area.w - cw, y, cw, tab_h);
        let clear_foc = !setup.sidebar_focus && setup.saves.selected == 0;
        canvas.rounded(
            cr,
            8.0 * u,
            if clear_foc { c.danger.alpha(65) } else { c.danger.alpha(35) },
        );
        if clear_foc {
            canvas.outline(cr, 8.0 * u, 2.0 * u, c.text);
        }
        text.draw_centred(
            canvas,
            (cr.x + cr.w * 0.5, cr.y + cr.h * 0.65),
            &text.fit(
                crate::i18n::t("settings.saves.clear_all_states"),
                12.0 * u,
                Face::Bold,
                cr.w - 10.0 * u,
            ),
            12.0 * u,
            Face::Bold,
            c.danger,
        );
        hits.push((cr, Hit::Saves(SavesHit::ClearAllStates)));
    }
    y += tab_h + 12.0 * u;

    let body = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(100.0 * u));
    match tab {
        SavesTab::BatterySaves => {
            draw_battery_saves_tab(
                canvas, text, theme, u, body, emulator, core_dir, game_id, setup, thumbs, scrolled,
                follow, max_scroll, hits,
            );
        }
        SavesTab::SaveStates => {
            draw_save_states_tab(
                canvas, text, theme, u, body, &slots, setup, thumbs, scrolled, follow, max_scroll,
                hits,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_battery_saves_tab(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    body: Rect,
    emulator: &str,
    core_dir: &std::path::Path,
    game_id: &str,
    setup: &Setup,
    thumbs: &mut StateThumbCache,
    scrolled: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    let game_entry =
        thumbs.games_for(core_dir, emulator, setup).iter().find(|g| g.game_id == game_id).cloned();
    let backups = thumbs.backups_for(core_dir, game_id).to_vec();
    let imports = thumbs.imports_for(core_dir).to_vec();

    let active_h = 74.0 * u;
    let row_h = 52.0 * u;
    let gap = 8.0 * u;
    let total_h = active_h
        + 16.0 * u
        + 24.0 * u
        + backups.len().max(1) as f32 * (row_h + gap)
        + 14.0 * u
        + 24.0 * u
        + imports.len().max(1) as f32 * (row_h + gap)
        + 24.0 * u;
    *max_scroll = (total_h - body.h).max(0.0);
    if follow && !setup.sidebar_focus {
        let sel = setup.saves.selected;
        let sel_y = if sel == 0 {
            0.0
        } else if sel <= backups.len() {
            active_h + 40.0 * u + (sel - 1) as f32 * (row_h + gap)
        } else {
            let ii = sel - 1 - backups.len();
            active_h
                + 40.0 * u
                + backups.len().max(1) as f32 * (row_h + gap)
                + 38.0 * u
                + ii as f32 * (row_h + gap)
        };
        if sel_y < *scrolled {
            *scrolled = sel_y;
        } else if sel_y + row_h > *scrolled + body.h {
            *scrolled = sel_y + row_h - body.h;
        }
    }
    let scroll = scrolled.clamp(0.0, *max_scroll);

    canvas.clip(body);
    let mut ry = body.y - scroll;

    // Row 0: Active battery save card
    let card = Rect::new(body.x, ry, body.w, active_h);
    let has_save = game_entry.as_ref().is_some_and(|g| g.save_path.is_some());
    let sel0 = !setup.sidebar_focus && setup.saves.selected == 0;
    let col = setup.saves.action_col;
    canvas.rounded(card, 12.0 * u, if sel0 { c.high } else { c.panel });
    canvas.outline(
        card,
        12.0 * u,
        if sel0 { 1.5 * u } else { 1.0 * u },
        if sel0 { c.accent } else { c.high },
    );

    let mut rx = card.x + card.w - 12.0 * u;
    let btn_h = 32.0 * u;
    let by = card.y + (card.h - btn_h) * 0.5;
    if has_save {
        let del_lbl = crate::i18n::t("common.delete");
        let dw = (text.width(del_lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(68.0 * u);
        let dr = Rect::new(rx - dw, by, dw, btn_h);
        canvas.rounded(dr, 7.0 * u, c.danger.alpha(35));
        if sel0 && col == 2 {
            canvas.outline(dr, 7.0 * u, 2.0 * u, c.text);
        }
        text.draw_centred(
            canvas,
            (dr.x + dr.w * 0.5, dr.y + dr.h * 0.66),
            del_lbl,
            12.0 * u,
            Face::Bold,
            c.danger,
        );
        push_clipped(hits, body, dr, Hit::Saves(SavesHit::DeleteActiveSave));
        rx = dr.x - 6.0 * u;

        let exp_lbl = crate::i18n::t("settings.saves.export_srm");
        let ew = (text.width(exp_lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(86.0 * u);
        let er = Rect::new(rx - ew, by, ew, btn_h);
        canvas.rounded(er, 7.0 * u, c.raised);
        if sel0 && col == 1 {
            canvas.outline(er, 7.0 * u, 2.0 * u, c.accent);
        }
        text.draw_centred(
            canvas,
            (er.x + er.w * 0.5, er.y + er.h * 0.66),
            exp_lbl,
            12.0 * u,
            Face::Bold,
            c.text,
        );
        push_clipped(hits, body, er, Hit::Saves(SavesHit::ExportActiveSave));
        rx = er.x - 6.0 * u;

        let bkp_lbl = crate::i18n::t("settings.saves.create_backup");
        let bw = (text.width(bkp_lbl, 12.0 * u, Face::Bold) + 24.0 * u).max(112.0 * u);
        let br = Rect::new(rx - bw, by, bw, btn_h);
        canvas.rounded(br, 7.0 * u, c.accent);
        if sel0 && col == 0 {
            canvas.outline(br, 7.0 * u, 2.0 * u, c.text);
        }
        text.draw_centred(
            canvas,
            (br.x + br.w * 0.5, br.y + br.h * 0.66),
            bkp_lbl,
            12.0 * u,
            Face::Bold,
            c.on_accent,
        );
        push_clipped(hits, body, br, Hit::Saves(SavesHit::CreateBackup));
        rx = br.x - 12.0 * u;
    }

    let text_max = (rx - card.x - 16.0 * u).max(100.0 * u);
    text.draw(
        canvas,
        (card.x + 14.0 * u, card.y + 28.0 * u),
        &text.fit(
            crate::i18n::t("settings.saves.active_battery_save"),
            14.0 * u,
            Face::Bold,
            text_max,
        ),
        14.0 * u,
        Face::Bold,
        c.text,
    );
    let save_sub = match &game_entry {
        Some(g) if g.save_path.is_some() => {
            let age = saves::format_age(g.save_modified);
            if age.is_empty() {
                saves::format_bytes(g.save_bytes)
            } else {
                format!("{} · {age}", saves::format_bytes(g.save_bytes))
            }
        }
        _ => crate::i18n::t("settings.saves.no_active_save").into(),
    };
    text.draw(
        canvas,
        (card.x + 14.0 * u, card.y + 50.0 * u),
        &text.fit(&save_sub, 12.0 * u, Face::Regular, text_max),
        12.0 * u,
        Face::Regular,
        c.dim,
    );
    ry += active_h + 16.0 * u;

    // Backups section
    let backups_hdr =
        crate::i18n::tf("settings.saves.backups_count", &[("count", &backups.len().to_string())]);
    text.draw(
        canvas,
        (body.x, ry + 14.0 * u),
        &backups_hdr,
        12.0 * u,
        crate::setup_view::section_face(theme),
        crate::setup_view::section_col(theme, c.dim),
    );
    ry += 22.0 * u;
    if backups.is_empty() {
        let empty = Rect::new(body.x, ry, body.w, row_h);
        if empty.y + empty.h >= body.y && empty.y <= body.y + body.h {
            canvas.rounded(empty, 10.0 * u, c.panel);
            text.draw(
                canvas,
                (empty.x + 14.0 * u, empty.y + 31.0 * u),
                &text.fit(
                    crate::i18n::t("settings.saves.no_backups_yet"),
                    12.5 * u,
                    Face::Regular,
                    empty.w - 28.0 * u,
                ),
                12.5 * u,
                Face::Regular,
                c.dim,
            );
        }
        ry += row_h + gap;
    } else {
        for (idx, b) in backups.iter().enumerate() {
            let r = Rect::new(body.x, ry, body.w, row_h);
            if r.y + r.h >= body.y && r.y <= body.y + body.h {
                let sel = !setup.sidebar_focus && setup.saves.selected == 1 + idx;
                canvas.rounded(r, 10.0 * u, if sel { c.high } else { c.panel });
                if sel {
                    canvas.outline(r, 10.0 * u, 1.5 * u, c.accent);
                }
                let bh = 30.0 * u;
                let by = r.y + (r.h - bh) * 0.5;
                let del_lbl = crate::i18n::t("common.delete");
                let dw = (text.width(del_lbl, 11.5 * u, Face::Bold) + 20.0 * u).max(62.0 * u);
                let dr = Rect::new(r.x + r.w - 10.0 * u - dw, by, dw, bh);
                canvas.rounded(dr, 7.0 * u, c.danger.alpha(35));
                if sel && col == 1 {
                    canvas.outline(dr, 7.0 * u, 2.0 * u, c.text);
                }
                text.draw_centred(
                    canvas,
                    (dr.x + dr.w * 0.5, dr.y + dr.h * 0.67),
                    del_lbl,
                    11.5 * u,
                    Face::Bold,
                    c.danger,
                );
                push_clipped(hits, body, dr, Hit::Saves(SavesHit::DeleteBackup(idx)));

                let rest_lbl = crate::i18n::t("common.restore");
                let rw = (text.width(rest_lbl, 11.5 * u, Face::Bold) + 20.0 * u).max(74.0 * u);
                let rr = Rect::new(dr.x - 6.0 * u - rw, by, rw, bh);
                canvas.rounded(rr, 7.0 * u, LIVE_OK.alpha(42));
                if sel && col == 0 {
                    canvas.outline(rr, 7.0 * u, 2.0 * u, c.text);
                }
                text.draw_centred(
                    canvas,
                    (rr.x + rr.w * 0.5, rr.y + rr.h * 0.67),
                    rest_lbl,
                    11.5 * u,
                    Face::Bold,
                    LIVE_OK,
                );
                push_clipped(hits, body, rr, Hit::Saves(SavesHit::RestoreBackup(idx)));

                let max_w = (rr.x - r.x - 24.0 * u).max(80.0 * u);
                text.draw(
                    canvas,
                    (r.x + 14.0 * u, r.y + 22.0 * u),
                    &text.fit(&b.name, 13.5 * u, Face::Bold, max_w),
                    13.5 * u,
                    Face::Bold,
                    c.text,
                );
                let age = saves::format_age(b.modified);
                let info = if age.is_empty() {
                    saves::format_bytes(b.bytes)
                } else {
                    format!("{} · {age}", saves::format_bytes(b.bytes))
                };
                text.draw(
                    canvas,
                    (r.x + 14.0 * u, r.y + 40.0 * u),
                    &text.fit(&info, 11.5 * u, Face::Regular, max_w),
                    11.5 * u,
                    Face::Regular,
                    c.dim,
                );
            }
            ry += row_h + gap;
        }
    }

    ry += 10.0 * u;
    let imp_hdr =
        crate::i18n::tf("settings.saves.import_heading", &[("count", &imports.len().to_string())]);
    text.draw(
        canvas,
        (body.x, ry + 14.0 * u),
        &imp_hdr,
        12.0 * u,
        crate::setup_view::section_face(theme),
        crate::setup_view::section_col(theme, c.dim),
    );
    ry += 22.0 * u;
    if imports.is_empty() {
        let empty = Rect::new(body.x, ry, body.w, row_h);
        if empty.y + empty.h >= body.y && empty.y <= body.y + body.h {
            canvas.rounded(empty, 10.0 * u, c.panel);
            let msg = format!(
                "Place .srm / .sav / .eep / .fla / .mcr files in {} to import.",
                saves::exports_dir(core_dir).display()
            );
            text.draw(
                canvas,
                (empty.x + 14.0 * u, empty.y + 31.0 * u),
                &text.fit(&msg, 12.0 * u, Face::Regular, empty.w - 28.0 * u),
                12.0 * u,
                Face::Regular,
                c.dim,
            );
        }
    } else {
        let base = 1 + backups.len();
        for (idx, imp) in imports.iter().enumerate() {
            let r = Rect::new(body.x, ry, body.w, row_h);
            if r.y + r.h >= body.y && r.y <= body.y + body.h {
                let sel = !setup.sidebar_focus && setup.saves.selected == base + idx;
                canvas.rounded(r, 10.0 * u, if sel { c.high } else { c.panel });
                if sel {
                    canvas.outline(r, 10.0 * u, 1.5 * u, c.accent);
                }
                let bh = 30.0 * u;
                let by = r.y + (r.h - bh) * 0.5;
                let iw = 76.0 * u;
                let ir = Rect::new(r.x + r.w - 10.0 * u - iw, by, iw, bh);
                canvas.rounded(ir, 7.0 * u, c.accent);
                if sel {
                    canvas.outline(ir, 7.0 * u, 2.0 * u, c.text);
                }
                text.draw_centred(
                    canvas,
                    (ir.x + ir.w * 0.5, ir.y + ir.h * 0.67),
                    crate::i18n::t("settings.saves.import"),
                    12.0 * u,
                    Face::Bold,
                    c.on_accent,
                );
                push_clipped(hits, body, ir, Hit::Saves(SavesHit::ImportSave(idx)));

                let max_w = (ir.x - r.x - 24.0 * u).max(80.0 * u);
                text.draw(
                    canvas,
                    (r.x + 14.0 * u, r.y + 22.0 * u),
                    &text.fit(&imp.name, 13.5 * u, Face::Bold, max_w),
                    13.5 * u,
                    Face::Bold,
                    c.text,
                );
                text.draw(
                    canvas,
                    (r.x + 14.0 * u, r.y + 40.0 * u),
                    &saves::format_bytes(imp.bytes),
                    11.5 * u,
                    Face::Regular,
                    c.dim,
                );
            }
            ry += row_h + gap;
        }
    }
    canvas.unclip();
}

#[allow(clippy::too_many_arguments)]
fn draw_save_states_tab(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    body: Rect,
    slots: &[saves::SlotSummary],
    setup: &Setup,
    thumbs: &mut StateThumbCache,
    scrolled: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    if slots.is_empty() {
        let card = Rect::new(body.x, body.y, body.w, 64.0 * u);
        canvas.rounded(card, 10.0 * u, c.panel);
        text.draw(
            canvas,
            (card.x + 16.0 * u, card.y + 38.0 * u),
            crate::i18n::t("settings.saves.no_states_game"),
            13.5 * u,
            Face::Regular,
            c.dim,
        );
        *max_scroll = 0.0;
        return;
    }

    let row_h = 74.0 * u;
    let gap = 8.0 * u;
    let content_h = slots.len() as f32 * (row_h + gap);
    *max_scroll = (content_h - body.h).max(0.0);
    if follow && !setup.sidebar_focus && setup.saves.selected > 0 {
        let sel_y = (setup.saves.selected - 1) as f32 * (row_h + gap);
        if sel_y < *scrolled {
            *scrolled = sel_y;
        } else if sel_y + row_h > *scrolled + body.h {
            *scrolled = sel_y + row_h - body.h;
        }
    }
    let scroll = scrolled.clamp(0.0, *max_scroll);

    canvas.clip(body);
    let mut ry = body.y - scroll;
    for (idx, s) in slots.iter().enumerate() {
        let r = Rect::new(body.x, ry, body.w, row_h);
        if r.y + r.h >= body.y && r.y <= body.y + body.h {
            let sel = !setup.sidebar_focus && setup.saves.selected == idx + 1;
            let col = setup.saves.action_col;
            canvas.rounded(r, 10.0 * u, if sel { c.high } else { c.panel });
            if sel {
                canvas.outline(r, 10.0 * u, 1.5 * u, c.accent);
            }

            // Thumbnail box on left
            let tw = 84.0 * u;
            let th = row_h - 14.0 * u;
            let tr = Rect::new(r.x + 10.0 * u, r.y + 7.0 * u, tw, th);
            canvas.rounded(tr, 6.0 * u, c.background);
            if let Some(img) = thumbs.get(&s.bmp_path) {
                canvas.image(tr, img, 1.0);
            } else {
                text.draw_centred(
                    canvas,
                    (tr.x + tr.w * 0.5, tr.y + tr.h * 0.62),
                    ui::IMAGE,
                    20.0 * u,
                    Face::Icons,
                    c.dim,
                );
            }
            canvas.outline(tr, 6.0 * u, 1.0 * u, c.high);

            // Right action buttons: Export | Delete
            let bh = 30.0 * u;
            let by = r.y + (r.h - bh) * 0.5;
            let del_lbl = crate::i18n::t("common.delete");
            let dw = (text.width(del_lbl, 12.0 * u, Face::Bold) + 20.0 * u).max(66.0 * u);
            let dr = Rect::new(r.x + r.w - 12.0 * u - dw, by, dw, bh);
            canvas.rounded(dr, 7.0 * u, c.danger.alpha(35));
            if sel && col == 1 {
                canvas.outline(dr, 7.0 * u, 2.0 * u, c.text);
            }
            text.draw_centred(
                canvas,
                (dr.x + dr.w * 0.5, dr.y + dr.h * 0.66),
                del_lbl,
                12.0 * u,
                Face::Bold,
                c.danger,
            );
            push_clipped(hits, body, dr, Hit::Saves(SavesHit::DeleteState(s.slot)));

            let exp_lbl = crate::i18n::t("settings.saves.export");
            let ew = (text.width(exp_lbl, 12.0 * u, Face::Bold) + 20.0 * u).max(72.0 * u);
            let er = Rect::new(dr.x - 6.0 * u - ew, by, ew, bh);
            canvas.rounded(er, 7.0 * u, c.raised);
            if sel && col == 0 {
                canvas.outline(er, 7.0 * u, 2.0 * u, c.accent);
            }
            text.draw_centred(
                canvas,
                (er.x + er.w * 0.5, er.y + er.h * 0.66),
                exp_lbl,
                12.0 * u,
                Face::Bold,
                c.text,
            );
            push_clipped(hits, body, er, Hit::Saves(SavesHit::ExportState(s.slot)));

            let tx = tr.x + tr.w + 14.0 * u;
            let max_w = (er.x - tx - 14.0 * u).max(80.0 * u);
            let slot_lbl = crate::i18n::tf("settings.saves.slot", &[("n", &s.slot.to_string())]);
            text.draw(
                canvas,
                (tx, r.y + 30.0 * u),
                &text.fit(&slot_lbl, 15.0 * u, Face::Bold, max_w),
                15.0 * u,
                Face::Bold,
                c.text,
            );
            let age = saves::format_age(s.modified);
            let sub = if age.is_empty() {
                saves::format_bytes(s.bytes)
            } else {
                format!("{} · saved {age}", saves::format_bytes(s.bytes))
            };
            text.draw(
                canvas,
                (tx, r.y + 52.0 * u),
                &text.fit(&sub, 12.0 * u, Face::Regular, max_w),
                12.0 * u,
                Face::Regular,
                c.dim,
            );
        }
        ry += row_h + gap;
    }
    canvas.unclip();
}

fn push_clipped(hits: &mut Vec<(Rect, Hit)>, clip: Rect, r: Rect, hit: Hit) {
    let y0 = r.y.max(clip.y);
    let y1 = (r.y + r.h).min(clip.y + clip.h);
    if y1 > y0 {
        hits.push((Rect::new(r.x, y0, r.w, y1 - y0), hit));
    }
}
