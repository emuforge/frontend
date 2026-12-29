//! **Renderer for Global Settings -> Core Settings** (per-core Default profile, custom named
//! profiles, and per-game profile assignments / isolated `"Custom"` overrides).

use crate::controllers_view::{self, ControllerArt, CtrlHit};
use crate::core_settings::{self, CUSTOM_PROFILE, CoreProfileStore, ProfileTarget};
use crate::draw::{Canvas, Face, Rect, Rgba, Text};
use crate::icons::{prompt, ui};
use crate::setup::{
    CoreSettingsHit, CoreSettingsPage, PROMPT_OSK_ROWS, ProfileEditorTab, ProfileNamePrompt, Setup,
};
use crate::setup_view::Hit;
use crate::theme::Theme;

const LIVE_OK: Rgba = Rgba::hex(0x34c759);

/// Result returned when drawing the `Edit` header so `SetupView` can render the embedded `Touch`
/// editor directly in the remaining body rect.
pub struct EditBody {
    /// Body rectangle below the breadcrumb header and 7 sub-tabs.
    pub rect: Rect,
}

/// Draws the `Core Settings` category content (Core List, Core Hub, or Profile/Game Editor).
///
/// Returns `Some(EditBody)` when the active sub-tab is [`ProfileEditorTab::Touch`] so
/// [`crate::setup_view::SetupView`] can draw its interactive WYSIWYG touch layout editor inside
/// that body rect.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    setup: &Setup,
    art: &mut ControllerArt,
    summaries: &mut std::collections::HashMap<String, String>,
    scrolled: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) -> Option<EditBody> {
    let touch_body = match &setup.core_settings.page {
        CoreSettingsPage::CoreList => {
            draw_core_list(
                canvas, text, theme, u, area, setup, summaries, scrolled, follow, max_scroll, hits,
            );
            None
        }
        CoreSettingsPage::CoreHub { emulator, display_name, .. } => {
            draw_core_hub(
                canvas,
                text,
                theme,
                u,
                area,
                mobile,
                emulator,
                display_name,
                setup,
                scrolled,
                follow,
                max_scroll,
                hits,
            );
            None
        }
        CoreSettingsPage::Edit { emulator, display_name, target, tab, .. } => draw_profile_editor(
            canvas,
            text,
            theme,
            u,
            area,
            mobile,
            emulator,
            display_name,
            target,
            *tab,
            setup,
            art,
            scrolled,
            follow,
            max_scroll,
            hits,
        ),
    };
    if let Some(prompt) = &setup.core_settings.prompt {
        draw_prompt_overlay(canvas, text, theme, u, area, mobile, prompt, hits);
    }
    touch_body
}

#[allow(clippy::too_many_arguments)]
fn draw_core_list(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    setup: &Setup,
    summaries: &mut std::collections::HashMap<String, String>,
    scrolled: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    let cores = core_settings::available_cores();
    let mut y = area.y;

    text.draw(
        canvas,
        (area.x, y + 18.0 * u),
        crate::i18n::t("settings.core_settings.section"),
        12.0 * u,
        crate::setup_view::section_face(theme),
        crate::setup_view::section_col(theme, c.dim),
    );
    y += 26.0 * u;
    let hint =
        text.fit(crate::i18n::t("settings.core_settings.intro"), 12.5 * u, Face::Regular, area.w);
    text.draw(canvas, (area.x, y + 14.0 * u), &hint, 12.5 * u, Face::Regular, c.dim);
    y += 28.0 * u;

    if cores.is_empty() {
        let card = Rect::new(area.x, y, area.w, 84.0 * u);
        canvas.rounded(card, 12.0 * u, c.panel);
        text.draw(
            canvas,
            (card.x + 16.0 * u, card.y + 34.0 * u),
            crate::i18n::t("settings.core_settings.none_installed"),
            15.0 * u,
            Face::Bold,
            c.text,
        );
        text.draw(
            canvas,
            (card.x + 16.0 * u, card.y + 58.0 * u),
            &text.fit(
                crate::i18n::t("settings.core_settings.visit_cores"),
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
    let content_h = cores.len() as f32 * (row_h + gap);
    *max_scroll = (content_h - list_area.h).max(0.0);
    if follow && !setup.sidebar_focus {
        let sel_y = setup.core_settings.selected as f32 * (row_h + gap);
        if sel_y < *scrolled {
            *scrolled = sel_y;
        } else if sel_y + row_h > *scrolled + list_area.h {
            *scrolled = sel_y + row_h - list_area.h;
        }
    }
    let scroll = scrolled.clamp(0.0, *max_scroll);

    canvas.clip(list_area);
    let mut ry = list_area.y - scroll;
    for (idx, (emu_id, display_name, sys_idx, _)) in cores.iter().enumerate() {
        let r = Rect::new(list_area.x, ry, list_area.w, row_h);
        if r.y + r.h >= list_area.y && r.y <= list_area.y + list_area.h {
            let selected = !setup.sidebar_focus && setup.core_settings.selected == idx;
            canvas.rounded(r, 10.0 * u, if selected { c.high } else { c.panel });
            if selected {
                canvas.outline(r, 10.0 * u, 1.5 * u, c.accent);
            }
            let dot = Rect::new(r.x + 14.0 * u, r.y + (r.h - 10.0 * u) * 0.5, 10.0 * u, 10.0 * u);
            canvas.rounded(dot, 5.0 * u, c.system(*sys_idx));

            let sub = summaries.entry((*emu_id).to_owned()).or_insert_with(|| {
                let store = CoreProfileStore::load(&setup.facts.data, emu_id);
                let prof_n = store.profiles.len();
                let game_n = store.games.len();
                let mut sub_parts = vec![format!("Default: {}", store.default.summary())];
                if prof_n > 0 {
                    sub_parts.push(if prof_n == 1 {
                        "1 profile".into()
                    } else {
                        format!("{prof_n} profiles")
                    });
                }
                if game_n > 0 {
                    sub_parts.push(if game_n == 1 {
                        "1 custom game".into()
                    } else {
                        format!("{game_n} custom games")
                    });
                }
                sub_parts.join(" · ")
            });

            let tx = r.x + 34.0 * u;
            let max_w = (r.w - 80.0 * u).max(80.0 * u);
            let title = format!("{display_name} ({emu_id})");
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
                &text.fit(sub, 12.0 * u, Face::Regular, max_w),
                12.0 * u,
                Face::Regular,
                c.dim,
            );
            text.draw_centred(
                canvas,
                (r.x + r.w - 22.0 * u, r.y + r.h * 0.56),
                ui::CARET_RIGHT,
                16.0 * u,
                Face::Icons,
                c.dim,
            );
            let hit_r = Rect::new(
                r.x,
                r.y.max(list_area.y),
                r.w,
                (r.y + r.h).min(list_area.y + list_area.h) - r.y.max(list_area.y),
            );
            if hit_r.h > 1.0 {
                hits.push((hit_r, Hit::CoreSettings(CoreSettingsHit::OpenCore(idx))));
            }
        }
        ry += row_h + gap;
    }
    canvas.unclip();
}

#[allow(clippy::too_many_arguments)]
fn draw_core_hub(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    emulator: &str,
    display_name: &str,
    setup: &Setup,
    scrolled: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    let store = &setup.core_settings.store;
    let mut y = area.y;

    // Breadcrumb header
    let hdr_h = 36.0 * u;
    let all_cores_lbl = crate::i18n::t("settings.chrome.all_cores");
    let back_w = (text.width(all_cores_lbl, 13.0 * u, Face::Bold) + 40.0 * u).max(112.0 * u);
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
        all_cores_lbl,
        13.0 * u,
        Face::Bold,
        c.text,
    );
    hits.push((back_r, Hit::CoreSettings(CoreSettingsHit::Back)));

    // + New Profile CTA (row 0 in controller navigation)
    let new_lbl = crate::i18n::t("settings.core_settings.new_profile_btn");
    let new_w = (text.width(new_lbl, 13.0 * u, Face::Bold) + 26.0 * u).max(132.0 * u);
    let title = format!("{display_name} ({emulator})");
    text.draw(
        canvas,
        (back_r.x + back_r.w + 12.0 * u, y + hdr_h * 0.67),
        &text.fit(&title, 16.0 * u, Face::Bold, (area.w - back_w - new_w - 24.0 * u).max(80.0 * u)),
        16.0 * u,
        Face::Bold,
        c.text,
    );

    let new_r = Rect::new(area.x + area.w - new_w, y, new_w, hdr_h);
    let new_sel = !setup.sidebar_focus && setup.core_settings.selected == 0;
    canvas.rounded(new_r, 8.0 * u, c.accent);
    if new_sel {
        canvas.outline(
            Rect::new(new_r.x - 2.0 * u, new_r.y - 2.0 * u, new_r.w + 4.0 * u, new_r.h + 4.0 * u),
            10.0 * u,
            2.0 * u,
            c.text,
        );
    }
    text.draw_centred(
        canvas,
        (new_r.x + new_r.w * 0.5, new_r.y + new_r.h * 0.65),
        new_lbl,
        13.0 * u,
        Face::Bold,
        c.on_accent,
    );
    hits.push((new_r, Hit::CoreSettings(CoreSettingsHit::NewProfile)));
    y += hdr_h + 12.0 * u;

    let body = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(80.0 * u));
    let profiles = store.profile_names();
    let games: Vec<(&String, &core_settings::GameProfileEntry)> = store.games.iter().collect();

    let row_h = if mobile { 66.0 * u } else { 58.0 * u };
    let gap = 8.0 * u;
    let total_h = 26.0 * u
        + (1 + profiles.len()) as f32 * (row_h + gap)
        + 42.0 * u
        + games.len().max(1) as f32 * (row_h + gap)
        + 24.0 * u;
    *max_scroll = (total_h - body.h).max(0.0);
    if follow && !setup.sidebar_focus && setup.core_settings.selected > 0 {
        let sel = setup.core_settings.selected;
        let sel_y = if sel == 1 {
            24.0 * u
        } else if sel < 2 + profiles.len() {
            24.0 * u + (sel - 1) as f32 * (row_h + gap)
        } else {
            let gi = sel - (2 + profiles.len());
            24.0 * u
                + (1 + profiles.len()) as f32 * (row_h + gap)
                + 36.0 * u
                + gi as f32 * (row_h + gap)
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

    // Section 1: Profiles
    text.draw(
        canvas,
        (body.x, ry + 16.0 * u),
        crate::i18n::t("settings.core_settings.profiles_heading"),
        12.0 * u,
        crate::setup_view::section_face(theme),
        crate::setup_view::section_col(theme, c.dim),
    );
    ry += 24.0 * u;

    // Default profile row (row 1)
    let def_r = Rect::new(body.x, ry, body.w, row_h);
    if def_r.y + def_r.h >= body.y && def_r.y <= body.y + body.h {
        let sel = !setup.sidebar_focus && setup.core_settings.selected == 1;
        let col = setup.core_settings.action_col;
        canvas.rounded(def_r, 10.0 * u, if sel { c.high } else { c.panel });
        if sel {
            canvas.outline(def_r, 10.0 * u, 1.5 * u, c.accent);
        }
        let btn_h = 30.0 * u;
        let by = def_r.y + (def_r.h - btn_h) * 0.5;
        let mut rx = def_r.x + def_r.w - 10.0 * u;

        if !store.default.is_empty() {
            let rst_lbl = crate::i18n::t("common.reset");
            let rw = (text.width(rst_lbl, 12.0 * u, Face::Bold) + 20.0 * u).max(64.0 * u);
            let rr = Rect::new(rx - rw, by, rw, btn_h);
            canvas.rounded(rr, 7.0 * u, c.danger.alpha(35));
            if sel && col == 2 {
                canvas.outline(rr, 7.0 * u, 2.0 * u, c.text);
            }
            text.draw_centred(
                canvas,
                (rr.x + rr.w * 0.5, rr.y + rr.h * 0.67),
                rst_lbl,
                12.0 * u,
                Face::Bold,
                c.danger,
            );
            push_clipped(hits, body, rr, Hit::CoreSettings(CoreSettingsHit::ResetDefault));
            rx = rr.x - 6.0 * u;
        }
        let cpy_lbl = crate::i18n::t("common.copy");
        let dw = (text.width(cpy_lbl, 12.0 * u, Face::Bold) + 20.0 * u).max(54.0 * u);
        let dr = Rect::new(rx - dw, by, dw, btn_h);
        canvas.rounded(dr, 7.0 * u, c.raised);
        if sel && col == 1 {
            canvas.outline(dr, 7.0 * u, 2.0 * u, c.accent);
        }
        text.draw_centred(
            canvas,
            (dr.x + dr.w * 0.5, dr.y + dr.h * 0.67),
            cpy_lbl,
            12.0 * u,
            Face::Bold,
            c.text,
        );
        push_clipped(hits, body, dr, Hit::CoreSettings(CoreSettingsHit::DuplicateProfile(None)));
        rx = dr.x - 6.0 * u;

        let edit_lbl = crate::i18n::t("common.edit");
        let ew = (text.width(edit_lbl, 12.0 * u, Face::Bold) + 20.0 * u).max(62.0 * u);
        let er = Rect::new(rx - ew, by, ew, btn_h);
        canvas.rounded(er, 7.0 * u, c.accent);
        if sel && col == 0 {
            canvas.outline(er, 7.0 * u, 2.0 * u, c.text);
        }
        text.draw_centred(
            canvas,
            (er.x + er.w * 0.5, er.y + er.h * 0.67),
            edit_lbl,
            12.0 * u,
            Face::Bold,
            c.on_accent,
        );
        push_clipped(hits, body, er, Hit::CoreSettings(CoreSettingsHit::EditDefault));

        let text_max = (er.x - def_r.x - 24.0 * u).max(80.0 * u);
        text.draw(
            canvas,
            (def_r.x + 14.0 * u, def_r.y + 24.0 * u),
            &text.fit(
                crate::i18n::t("settings.core_settings.default_core_wide"),
                14.5 * u,
                Face::Bold,
                text_max,
            ),
            14.5 * u,
            Face::Bold,
            c.text,
        );
        let sub = format!(
            "{} · {}",
            crate::i18n::t("settings.core_settings.default_used_by_all"),
            store.default.summary()
        );
        text.draw(
            canvas,
            (def_r.x + 14.0 * u, def_r.y + 44.0 * u),
            &text.fit(&sub, 12.0 * u, Face::Regular, text_max),
            12.0 * u,
            Face::Regular,
            c.dim,
        );
        let click_left = Rect::new(def_r.x, def_r.y, (er.x - def_r.x).max(0.0), def_r.h);
        push_clipped(hits, body, click_left, Hit::CoreSettings(CoreSettingsHit::EditDefault));
    }
    ry += row_h + gap;

    // Named profiles (rows 2..2+profiles.len())
    for (idx, name) in profiles.iter().enumerate() {
        let r = Rect::new(body.x, ry, body.w, row_h);
        if r.y + r.h >= body.y && r.y <= body.y + body.h {
            let sel = !setup.sidebar_focus && setup.core_settings.selected == idx + 2;
            let col = setup.core_settings.action_col;
            canvas.rounded(r, 10.0 * u, if sel { c.high } else { c.panel });
            if sel {
                canvas.outline(r, 10.0 * u, 1.5 * u, c.accent);
            }
            let btn_h = 30.0 * u;
            let by = r.y + (r.h - btn_h) * 0.5;
            let mut rx = r.x + r.w - 10.0 * u;

            let del_lbl = crate::i18n::t("common.delete");
            let del_w = (text.width(del_lbl, 11.5 * u, Face::Bold) + 20.0 * u).max(58.0 * u);
            let del_r = Rect::new(rx - del_w, by, del_w, btn_h);
            canvas.rounded(del_r, 7.0 * u, c.danger.alpha(35));
            if sel && col == if mobile { 1 } else { 2 } {
                canvas.outline(del_r, 7.0 * u, 2.0 * u, c.text);
            }
            text.draw_centred(
                canvas,
                (del_r.x + del_r.w * 0.5, del_r.y + del_r.h * 0.67),
                del_lbl,
                11.5 * u,
                Face::Bold,
                c.danger,
            );
            push_clipped(hits, body, del_r, Hit::CoreSettings(CoreSettingsHit::DeleteProfile(idx)));
            rx = del_r.x - 6.0 * u;

            if !mobile {
                let ren_lbl = crate::i18n::t("common.rename");
                let ren_w = (text.width(ren_lbl, 11.5 * u, Face::Bold) + 20.0 * u).max(68.0 * u);
                let ren_r = Rect::new(rx - ren_w, by, ren_w, btn_h);
                canvas.rounded(ren_r, 7.0 * u, c.raised);
                if sel && col == 1 {
                    canvas.outline(ren_r, 7.0 * u, 2.0 * u, c.accent);
                }
                text.draw_centred(
                    canvas,
                    (ren_r.x + ren_r.w * 0.5, ren_r.y + ren_r.h * 0.67),
                    ren_lbl,
                    11.5 * u,
                    Face::Bold,
                    c.text,
                );
                push_clipped(
                    hits,
                    body,
                    ren_r,
                    Hit::CoreSettings(CoreSettingsHit::RenameProfile(idx)),
                );
                rx = ren_r.x - 6.0 * u;
            }

            let edit_lbl = crate::i18n::t("common.edit");
            let ew = (text.width(edit_lbl, 12.0 * u, Face::Bold) + 20.0 * u).max(58.0 * u);
            let er = Rect::new(rx - ew, by, ew, btn_h);
            canvas.rounded(er, 7.0 * u, c.accent);
            if sel && col == 0 {
                canvas.outline(er, 7.0 * u, 2.0 * u, c.text);
            }
            text.draw_centred(
                canvas,
                (er.x + er.w * 0.5, er.y + er.h * 0.67),
                edit_lbl,
                12.0 * u,
                Face::Bold,
                c.on_accent,
            );
            push_clipped(hits, body, er, Hit::CoreSettings(CoreSettingsHit::EditProfile(idx)));

            let used = store.games_using_profile(name);
            let pdata = store.profiles.get(name);
            let summary = pdata.map_or_else(|| "Defaults".into(), |d| d.summary());
            let used_lbl = match used {
                0 => "0 games".into(),
                1 => "1 game".into(),
                n => format!("{n} games"),
            };
            let text_max = (er.x - r.x - 24.0 * u).max(80.0 * u);
            text.draw(
                canvas,
                (r.x + 14.0 * u, r.y + 24.0 * u),
                &text.fit(name, 14.5 * u, Face::Bold, text_max),
                14.5 * u,
                Face::Bold,
                c.text,
            );
            text.draw(
                canvas,
                (r.x + 14.0 * u, r.y + 44.0 * u),
                &text.fit(&format!("{summary} · {used_lbl}"), 12.0 * u, Face::Regular, text_max),
                12.0 * u,
                Face::Regular,
                c.dim,
            );
            let click_left = Rect::new(r.x, r.y, (er.x - r.x).max(0.0), r.h);
            push_clipped(
                hits,
                body,
                click_left,
                Hit::CoreSettings(CoreSettingsHit::EditProfile(idx)),
            );
        }
        ry += row_h + gap;
    }

    ry += 12.0 * u;
    text.draw(
        canvas,
        (body.x, ry + 16.0 * u),
        crate::i18n::t("settings.core_settings.game_overrides_heading"),
        12.0 * u,
        crate::setup_view::section_face(theme),
        crate::setup_view::section_col(theme, c.dim),
    );
    ry += 24.0 * u;

    if games.is_empty() {
        let empty = Rect::new(body.x, ry, body.w, 56.0 * u);
        if empty.y + empty.h >= body.y && empty.y <= body.y + body.h {
            canvas.rounded(empty, 10.0 * u, c.panel);
            let msg = text.fit(
                crate::i18n::t("settings.core_settings.no_games_customized"),
                12.5 * u,
                Face::Regular,
                empty.w - 28.0 * u,
            );
            text.draw(
                canvas,
                (empty.x + 14.0 * u, empty.y + 33.0 * u),
                &msg,
                12.5 * u,
                Face::Regular,
                c.dim,
            );
        }
    } else {
        let base_sel = 2 + profiles.len();
        for (idx, (gid, entry)) in games.iter().enumerate() {
            let r = Rect::new(body.x, ry, body.w, row_h);
            if r.y + r.h >= body.y && r.y <= body.y + body.h {
                let sel = !setup.sidebar_focus && setup.core_settings.selected == base_sel + idx;
                let col = setup.core_settings.action_col;
                canvas.rounded(r, 10.0 * u, if sel { c.high } else { c.panel });
                if sel {
                    canvas.outline(r, 10.0 * u, 1.5 * u, c.accent);
                }
                let btn_h = 30.0 * u;
                let by = r.y + (r.h - btn_h) * 0.5;
                let mut rx = r.x + r.w - 10.0 * u;

                let is_custom = !entry.custom.is_empty();
                let has_promote = is_custom && !mobile;

                let clr_lbl = crate::i18n::t("common.clear");
                let clr_w = (text.width(clr_lbl, 11.5 * u, Face::Bold) + 20.0 * u).max(56.0 * u);
                let clr_r = Rect::new(rx - clr_w, by, clr_w, btn_h);
                canvas.rounded(clr_r, 7.0 * u, c.danger.alpha(35));
                if sel && col == if has_promote { 3 } else { 2 } {
                    canvas.outline(clr_r, 7.0 * u, 2.0 * u, c.text);
                }
                text.draw_centred(
                    canvas,
                    (clr_r.x + clr_r.w * 0.5, clr_r.y + clr_r.h * 0.67),
                    clr_lbl,
                    11.5 * u,
                    Face::Bold,
                    c.danger,
                );
                push_clipped(hits, body, clr_r, Hit::CoreSettings(CoreSettingsHit::ClearGame(idx)));
                rx = clr_r.x - 6.0 * u;

                if has_promote {
                    let pr_lbl = crate::i18n::t("settings.core_settings.save_profile");
                    let pr_w = (text.width(pr_lbl, 11.5 * u, Face::Bold) + 20.0 * u).max(96.0 * u);
                    let pr_r = Rect::new(rx - pr_w, by, pr_w, btn_h);
                    canvas.rounded(pr_r, 7.0 * u, LIVE_OK.alpha(45));
                    if sel && col == 2 {
                        canvas.outline(pr_r, 7.0 * u, 2.0 * u, c.text);
                    }
                    text.draw_centred(
                        canvas,
                        (pr_r.x + pr_r.w * 0.5, pr_r.y + pr_r.h * 0.67),
                        pr_lbl,
                        11.5 * u,
                        Face::Bold,
                        LIVE_OK,
                    );
                    push_clipped(
                        hits,
                        body,
                        pr_r,
                        Hit::CoreSettings(CoreSettingsHit::PromoteGame(idx)),
                    );
                    rx = pr_r.x - 6.0 * u;
                }

                let edit_lbl = crate::i18n::t("common.edit");
                let ew = (text.width(edit_lbl, 12.0 * u, Face::Bold) + 20.0 * u).max(54.0 * u);
                let er = Rect::new(rx - ew, by, ew, btn_h);
                canvas.rounded(er, 7.0 * u, c.accent);
                if sel && col == 1 {
                    canvas.outline(er, 7.0 * u, 2.0 * u, c.text);
                }
                text.draw_centred(
                    canvas,
                    (er.x + er.w * 0.5, er.y + er.h * 0.67),
                    edit_lbl,
                    12.0 * u,
                    Face::Bold,
                    c.on_accent,
                );
                push_clipped(hits, body, er, Hit::CoreSettings(CoreSettingsHit::EditGame(idx)));
                rx = er.x - 6.0 * u;

                // Profile badge pill (clickable to cycle profiles)
                let label = store.game_profile_label(gid);
                let pw = (text.width(&label, 12.0 * u, Face::Bold) + 20.0 * u).min(126.0 * u);
                let pr = Rect::new(rx - pw, by, pw, btn_h);
                canvas.rounded(pr, 7.0 * u, if is_custom { c.accent.alpha(45) } else { c.raised });
                if sel && col == 0 {
                    canvas.outline(pr, 7.0 * u, 2.0 * u, c.accent);
                }
                text.draw_centred(
                    canvas,
                    (pr.x + pr.w * 0.5, pr.y + pr.h * 0.67),
                    &text.fit(&label, 12.0 * u, Face::Bold, pr.w - 10.0 * u),
                    12.0 * u,
                    Face::Bold,
                    if is_custom { c.accent } else { c.text },
                );
                push_clipped(
                    hits,
                    body,
                    pr,
                    Hit::CoreSettings(CoreSettingsHit::CycleGameProfile(idx, 1)),
                );

                let gtitle =
                    if entry.title.is_empty() { gid.as_str() } else { entry.title.as_str() };
                let sub = if is_custom {
                    format!("{CUSTOM_PROFILE} · {}", entry.custom.summary())
                } else {
                    crate::i18n::tf(
                        "settings.core_settings.linked_to_profile",
                        &[("label", &label)],
                    )
                };
                let text_max = (pr.x - r.x - 24.0 * u).max(80.0 * u);
                text.draw(
                    canvas,
                    (r.x + 14.0 * u, r.y + 24.0 * u),
                    &text.fit(gtitle, 14.0 * u, Face::Bold, text_max),
                    14.0 * u,
                    Face::Bold,
                    c.text,
                );
                text.draw(
                    canvas,
                    (r.x + 14.0 * u, r.y + 44.0 * u),
                    &text.fit(&sub, 12.0 * u, Face::Regular, text_max),
                    12.0 * u,
                    Face::Regular,
                    c.dim,
                );
                let click_left = Rect::new(r.x, r.y, (pr.x - r.x).max(0.0), r.h);
                push_clipped(
                    hits,
                    body,
                    click_left,
                    Hit::CoreSettings(CoreSettingsHit::EditGame(idx)),
                );
            }
            ry += row_h + gap;
        }
    }
    canvas.unclip();
}

#[allow(clippy::too_many_arguments)]
fn draw_profile_editor(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    emulator: &str,
    display_name: &str,
    target: &ProfileTarget,
    tab: ProfileEditorTab,
    setup: &Setup,
    art: &mut ControllerArt,
    scrolled: &mut f32,
    follow: bool,
    max_scroll: &mut f32,
    hits: &mut Vec<(Rect, Hit)>,
) -> Option<EditBody> {
    let c = &theme.colours;
    let mut y = area.y;

    // Header row: Back to Core Hub + Profile / Game Title
    let hdr_h = 34.0 * u;
    let prof_lbl = crate::i18n::t("settings.core_settings.profiles");
    let back_w = (text.width(prof_lbl, 13.0 * u, Face::Bold) + 40.0 * u).max(104.0 * u);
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
        prof_lbl,
        13.0 * u,
        Face::Bold,
        c.text,
    );
    hits.push((back_r, Hit::CoreSettings(CoreSettingsHit::Back)));

    // Right-aligned per-profile Restore Defaults button
    let rst_lbl = crate::i18n::t("game_menu.restore_defaults");
    let rst_w = (text.width(rst_lbl, 12.0 * u, Face::Bold) + 22.0 * u).max(if mobile {
        116.0 * u
    } else {
        134.0 * u
    });
    let rst_r = Rect::new(area.x + area.w - rst_w, y, rst_w, hdr_h);
    let has_overrides = !setup.core_settings.store.is_target_empty(target);
    canvas.rounded(
        rst_r,
        8.0 * u,
        if has_overrides { c.danger.alpha(34) } else { c.raised.alpha(180) },
    );
    canvas.outline(
        rst_r,
        8.0 * u,
        1.0 * u,
        if has_overrides { c.danger.alpha(140) } else { c.high },
    );
    text.draw_centred(
        canvas,
        (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.65),
        rst_lbl,
        12.0 * u,
        Face::Bold,
        if has_overrides { c.danger } else { c.dim },
    );
    hits.push((rst_r, Hit::CoreSettings(CoreSettingsHit::RestoreTargetDefaults)));

    let title = format!("{display_name} · {}", target.label());
    text.draw(
        canvas,
        (back_r.x + back_r.w + 12.0 * u, y + hdr_h * 0.66),
        &text.fit(
            &title,
            15.0 * u,
            Face::Bold,
            (rst_r.x - (back_r.x + back_r.w) - 22.0 * u).max(60.0 * u),
        ),
        15.0 * u,
        Face::Bold,
        c.text,
    );
    y += hdr_h + 10.0 * u;

    // 7 sub-tabs with L1 / R1 bumper hints: Video | Audio | System | Enhancements | Input | Controls | Touch
    let tab_h = if mobile { 32.0 * u } else { 30.0 * u };
    let mut tx = area.x;
    if !mobile {
        let l1_w = text.width(prompt::LB, 15.0 * u, Face::Prompts);
        text.draw(canvas, (tx, y + tab_h * 0.68), prompt::LB, 15.0 * u, Face::Prompts, c.dim);
        tx += l1_w + 6.0 * u;
    }
    for t in ProfileEditorTab::here() {
        let lbl = t.label();
        let tw = text.width(lbl, 12.0 * u, Face::Bold) + if mobile { 14.0 * u } else { 18.0 * u };
        if tx + tw > area.x + area.w - if mobile { 0.0 } else { 24.0 * u } {
            tx = area.x;
            y += tab_h + 6.0 * u;
        }
        let tr = Rect::new(tx, y, tw, tab_h);
        let active = tab == t;
        canvas.rounded(tr, 7.0 * u, if active { c.accent } else { c.raised });
        text.draw_centred(
            canvas,
            (tr.x + tr.w * 0.5, tr.y + tr.h * 0.66),
            lbl,
            12.0 * u,
            Face::Bold,
            if active { c.on_accent } else { c.text },
        );
        hits.push((tr, Hit::CoreSettings(CoreSettingsHit::EditorTab(t))));
        tx += tw + 6.0 * u;
    }
    if !mobile {
        text.draw(canvas, (tx, y + tab_h * 0.68), prompt::RB, 15.0 * u, Face::Prompts, c.dim);
    }
    y += tab_h + 10.0 * u;

    let body = Rect::new(area.x, y, area.w, (area.y + area.h - y).max(120.0 * u));

    if tab == ProfileEditorTab::Touch {
        *max_scroll = 0.0;
        return Some(EditBody { rect: body });
    }

    if tab == ProfileEditorTab::Controls {
        *max_scroll = 0.0;
        let mut ctrl_hits: Vec<(Rect, CtrlHit)> = Vec::new();
        controllers_view::draw_scoped(
            canvas,
            text,
            theme,
            u,
            body,
            &setup.live_pads,
            &setup.controller_editor,
            art,
            &mut ctrl_hits,
        );
        for (r, ch) in ctrl_hits {
            hits.push((r, Hit::Ctrl(ch)));
        }
        return None;
    }

    // Settings category tab (Video, Audio, System, Enhancements, Input)
    let cat = tab.setting_category()?;
    {
        let found = crate::cores::loaded(emulator)?;
        let Ok(core) = found.core() else { return None };
        let core_dir =
            core_settings::core_data_dir(&setup.facts.data, setup.facts.android, emulator);
        let defs = core_settings::settings_for_emulator(core.emulator, Some(&core_dir));
        let resolved = setup.core_settings.store.resolve_for_target(target);
        let items = core_settings::visible_items_for_category(emulator, &defs, cat, &resolved);

        if items.is_empty() {
            let card = Rect::new(body.x, body.y, body.w, 54.0 * u);
            canvas.rounded(card, 10.0 * u, c.panel);
            text.draw(
                canvas,
                (card.x + 14.0 * u, card.y + 32.0 * u),
                crate::i18n::t("settings.core_settings.no_settings_category"),
                13.0 * u,
                Face::Regular,
                c.dim,
            );
            *max_scroll = 0.0;
            return None;
        }
        let row_h = 60.0 * u;
        let gap = 8.0 * u;
        let content_h = items.len() as f32 * (row_h + gap);
        *max_scroll = (content_h - body.h).max(0.0);
        if follow && !setup.sidebar_focus {
            let sel_y = setup.core_settings.selected as f32 * (row_h + gap);
            if sel_y < *scrolled {
                *scrolled = sel_y;
            } else if sel_y + row_h > *scrolled + body.h {
                *scrolled = sel_y + row_h - body.h;
            }
        }
        let scroll = scrolled.clamp(0.0, *max_scroll);

        canvas.clip(body);
        let mut ry = body.y - scroll;
        for (idx, item) in items.iter().enumerate() {
            let r = Rect::new(body.x, ry, body.w, row_h);
            if r.y + r.h >= body.y && r.y <= body.y + body.h {
                let sel = !setup.sidebar_focus && setup.core_settings.selected == idx;
                let explicit =
                    setup.core_settings.store.is_target_setting_explicit(target, &item.name);
                canvas.rounded(r, 10.0 * u, if sel { c.high } else { c.panel });
                if sel {
                    canvas.outline(r, 10.0 * u, 1.5 * u, c.accent);
                }
                let cur_val = resolved
                    .settings
                    .get(&item.name)
                    .and_then(|raw| item.values.parse(raw))
                    .unwrap_or(item.default);
                let val_str = item.values.format_display(cur_val);

                let btn_h = 30.0 * u;
                let by = r.y + (r.h - btn_h) * 0.5;
                let mut rx = r.x + r.w - 10.0 * u;

                if explicit {
                    let rst_lbl = crate::i18n::t("common.reset");
                    let rst_w =
                        (text.width(rst_lbl, 11.5 * u, Face::Bold) + 20.0 * u).max(54.0 * u);
                    let rst_r = Rect::new(rx - rst_w, by, rst_w, btn_h);
                    canvas.rounded(rst_r, 7.0 * u, c.danger.alpha(35));
                    text.draw_centred(
                        canvas,
                        (rst_r.x + rst_r.w * 0.5, rst_r.y + rst_r.h * 0.67),
                        rst_lbl,
                        11.5 * u,
                        Face::Bold,
                        c.danger,
                    );
                    push_clipped(
                        hits,
                        body,
                        rst_r,
                        Hit::CoreSettings(CoreSettingsHit::ResetSetting(idx)),
                    );
                    rx = rst_r.x - 6.0 * u;
                }

                let slide = item.values.slide(&item.name, cur_val);
                let val_w = (text.width(&val_str, 13.0 * u, Face::Bold) + 24.0 * u)
                    .clamp(78.0 * u, 168.0 * u);
                let val_r = Rect::new(rx - val_w, by, val_w, btn_h);
                canvas.rounded(
                    val_r,
                    7.0 * u,
                    if explicit { c.accent.alpha(42) } else { c.raised },
                );
                text.draw_centred(
                    canvas,
                    (val_r.x + val_r.w * 0.5, val_r.y + val_r.h * 0.67),
                    &text.fit(&val_str, 13.0 * u, Face::Bold, val_r.w - 10.0 * u),
                    13.0 * u,
                    Face::Bold,
                    if explicit { c.accent } else { c.text },
                );
                let val_r = if let Some(at) = slide {
                    let w = (r.w * 0.34).min(320.0 * u);
                    let track = Rect::new(val_r.x - 14.0 * u - w, r.y, w, r.h);
                    crate::style::draw_slider(canvas, track, at, sel, theme, u);
                    push_clipped(
                        hits,
                        body,
                        track,
                        Hit::CoreSettings(CoreSettingsHit::SlideSetting(idx)),
                    );
                    track
                } else {
                    push_clipped(
                        hits,
                        body,
                        val_r,
                        Hit::CoreSettings(CoreSettingsHit::StepSetting(idx, true)),
                    );
                    val_r
                };

                let text_max = (val_r.x - r.x - 24.0 * u).max(80.0 * u);
                let mut label_full =
                    core_settings::localized_label(&item.name, &item.label).to_owned();
                if explicit {
                    label_full.push_str(&format!(
                        "  [{}]",
                        crate::i18n::t("settings.core_settings.modified_tag")
                    ));
                }
                if item.at_reset {
                    label_full.push_str(&format!(
                        "  ({})",
                        crate::i18n::t("settings.core_settings.restart_tag")
                    ));
                }
                text.draw(
                    canvas,
                    (r.x + 14.0 * u, r.y + 24.0 * u),
                    &text.fit(&label_full, 13.5 * u, Face::Bold, text_max),
                    13.5 * u,
                    Face::Bold,
                    c.text,
                );
                let desc = if item.description.is_empty() {
                    crate::i18n::tf(
                        "settings.core_settings.default_val",
                        &[("val", &item.values.format_display(item.default))],
                    )
                } else {
                    item.description.to_owned()
                };
                text.draw(
                    canvas,
                    (r.x + 14.0 * u, r.y + 44.0 * u),
                    &text.fit(&desc, 11.5 * u, Face::Regular, text_max),
                    11.5 * u,
                    Face::Regular,
                    c.dim,
                );
                let click_left = Rect::new(r.x, r.y, (val_r.x - r.x).max(0.0), r.h);
                if slide.is_none() {
                    push_clipped(
                        hits,
                        body,
                        click_left,
                        Hit::CoreSettings(CoreSettingsHit::StepSetting(idx, true)),
                    );
                }
            }
            ry += row_h + gap;
        }
        canvas.unclip();
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_prompt_overlay(
    canvas: &mut Canvas<'_>,
    text: &mut Text,
    theme: &Theme,
    u: f32,
    area: Rect,
    mobile: bool,
    prompt: &ProfileNamePrompt,
    hits: &mut Vec<(Rect, Hit)>,
) {
    let c = &theme.colours;
    canvas.fill(area, Rgba::hex(0x000000).alpha(165));
    hits.push((area, Hit::CoreSettings(CoreSettingsHit::PromptSubmit(false))));

    let show_osk = mobile || prompt.osk_cursor.is_some();
    let kb_h = if show_osk { 190.0 * u } else { 0.0 };
    let modal_w = (area.w - 32.0 * u).min(480.0 * u);
    let modal_h = 188.0 * u + kb_h;
    let modal = Rect::new(
        area.x + (area.w - modal_w) * 0.5,
        area.y + (area.h - modal_h) * 0.42,
        modal_w,
        modal_h,
    );
    canvas.rounded(modal, 14.0 * u, c.panel);
    canvas.outline(modal, 14.0 * u, 1.5 * u, c.accent);
    hits.push((modal, Hit::Panel));

    let mut y = modal.y + 18.0 * u;
    text.draw(
        canvas,
        (modal.x + 18.0 * u, y + 14.0 * u),
        &text.fit(&prompt.title(), 15.5 * u, Face::Bold, modal.w - 36.0 * u),
        15.5 * u,
        Face::Bold,
        c.text,
    );
    y += 30.0 * u;

    // Input box with browser-style focus ring and blinking caret
    let inp = Rect::new(modal.x + 18.0 * u, y, modal.w - 36.0 * u, 40.0 * u);
    crate::draw::draw_text_input(
        canvas,
        text,
        inp,
        u,
        &prompt.text,
        crate::i18n::t("settings.core_settings.type_profile_name"),
        true,
        14.5 * u,
        c,
    );
    y += 48.0 * u;

    if let Some(err) = &prompt.error {
        text.draw(
            canvas,
            (modal.x + 18.0 * u, y + 12.0 * u),
            &text.fit(err, 12.0 * u, Face::Bold, modal.w - 36.0 * u),
            12.0 * u,
            Face::Bold,
            c.danger,
        );
    } else {
        let hint = if show_osk {
            "Type on keyboard or use D-Pad + A · X deletes · Start saves · B cancels"
        } else {
            "Type to name · Enter saves · Esc cancels · D-Pad opens on-screen keyboard"
        };
        text.draw(
            canvas,
            (modal.x + 18.0 * u, y + 12.0 * u),
            &text.fit(hint, 11.5 * u, Face::Regular, modal.w - 36.0 * u),
            11.5 * u,
            Face::Regular,
            c.dim,
        );
    }
    y += 26.0 * u;

    // Action buttons
    let btn_h = 36.0 * u;
    let btn_w = (modal.w - 46.0 * u) * 0.5;
    let cancel_r = Rect::new(modal.x + 18.0 * u, y, btn_w, btn_h);
    let save_r = Rect::new(cancel_r.x + btn_w + 10.0 * u, y, btn_w, btn_h);
    canvas.rounded(cancel_r, 8.0 * u, c.raised);
    text.draw_centred(
        canvas,
        (cancel_r.x + cancel_r.w * 0.5, cancel_r.y + cancel_r.h * 0.65),
        crate::i18n::t("common.cancel"),
        13.5 * u,
        Face::Bold,
        c.text,
    );
    hits.push((cancel_r, Hit::CoreSettings(CoreSettingsHit::PromptSubmit(false))));

    canvas.rounded(save_r, 8.0 * u, c.accent);
    text.draw_centred(
        canvas,
        (save_r.x + save_r.w * 0.5, save_r.y + save_r.h * 0.65),
        crate::i18n::t("settings.core_settings.save_profile"),
        13.5 * u,
        Face::Bold,
        c.on_accent,
    );
    hits.push((save_r, Hit::CoreSettings(CoreSettingsHit::PromptSubmit(true))));

    // Compact on-screen keyboard (always on mobile; also shown on desktop when navigating with gamepad)
    if show_osk {
        let mut ky = y + btn_h + 12.0 * u;
        let kh = 30.0 * u;
        let kg = 4.0 * u;
        for (ri, row) in PROMPT_OSK_ROWS.iter().enumerate() {
            let chars: Vec<char> = row.chars().collect();
            let extra = if ri == 3 { 1 } else { 0 };
            let kw = (modal.w - 36.0 * u - kg * (chars.len() + extra - 1) as f32)
                / (chars.len() + extra) as f32;
            let mut kx = modal.x + 18.0 * u;
            for (ci, ch) in chars.iter().copied().enumerate() {
                let kr = Rect::new(kx, ky, kw, kh);
                let focused = prompt.osk_cursor == Some((ri, ci));
                canvas.rounded(kr, 6.0 * u, if focused { c.accent } else { c.raised });
                if focused {
                    canvas.outline(kr, 6.0 * u, 1.5 * u, c.text);
                }
                let lbl = if ch == ' ' { "SPC".to_owned() } else { ch.to_string() };
                text.draw_centred(
                    canvas,
                    (kr.x + kr.w * 0.5, kr.y + kr.h * 0.68),
                    &lbl,
                    11.5 * u,
                    Face::Bold,
                    if focused { c.on_accent } else { c.text },
                );
                hits.push((kr, Hit::CoreSettings(CoreSettingsHit::PromptKey(ch))));
                kx += kw + kg;
            }
            if ri == 3 {
                let kr = Rect::new(kx, ky, kw, kh);
                let focused = prompt.osk_cursor == Some((3, 9));
                canvas.rounded(kr, 6.0 * u, if focused { c.danger } else { c.danger.alpha(45) });
                if focused {
                    canvas.outline(kr, 6.0 * u, 1.5 * u, c.text);
                }
                text.draw_centred(
                    canvas,
                    (kr.x + kr.w * 0.5, kr.y + kr.h * 0.68),
                    "DEL",
                    11.0 * u,
                    Face::Bold,
                    if focused { c.on_accent } else { c.danger },
                );
                hits.push((kr, Hit::CoreSettings(CoreSettingsHit::PromptKey('\x08'))));
            }
            ky += kh + kg;
        }
        // Row 4: Clear | Cancel | Save Profile (gamepad action row)
        let aw = (modal.w - 36.0 * u - kg * 2.0) / 3.0;
        let acts = [
            (
                crate::i18n::t("common.clear"),
                Hit::CoreSettings(CoreSettingsHit::PromptKey('\x15')),
                false,
            ),
            (
                crate::i18n::t("common.cancel"),
                Hit::CoreSettings(CoreSettingsHit::PromptSubmit(false)),
                false,
            ),
            (
                crate::i18n::t("common.save"),
                Hit::CoreSettings(CoreSettingsHit::PromptSubmit(true)),
                true,
            ),
        ];
        for (ci, (lbl, hit, accent)) in acts.into_iter().enumerate() {
            let kr = Rect::new(modal.x + 18.0 * u + ci as f32 * (aw + kg), ky, aw, kh);
            let focused = prompt.osk_cursor == Some((4, ci));
            canvas.rounded(kr, 6.0 * u, if accent || focused { c.accent } else { c.raised });
            if focused {
                canvas.outline(kr, 6.0 * u, 2.0 * u, c.text);
            }
            text.draw_centred(
                canvas,
                (kr.x + kr.w * 0.5, kr.y + kr.h * 0.68),
                lbl,
                12.0 * u,
                Face::Bold,
                if accent || focused { c.on_accent } else { c.text },
            );
            hits.push((kr, hit));
        }
    }
}

fn push_clipped(hits: &mut Vec<(Rect, Hit)>, clip: Rect, r: Rect, hit: Hit) {
    let y0 = r.y.max(clip.y);
    let y1 = (r.y + r.h).min(clip.y + clip.h);
    if y1 > y0 {
        hits.push((Rect::new(r.x, y0, r.w, y1 - y0), hit));
    }
}
