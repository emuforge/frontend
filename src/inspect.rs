//! **Semantic UI inspection for emuforge's front end** across all four desktop shells (`DECK`,
//! `KART`, `FOLIO`, `FORGE-01`), mobile handheld mode, categorized Settings (`SetupView`), modals,
//! on-screen keyboard, and the in-game pause menu (`InGame`).
//!
//! Runs the exact active renderer into a zero-rasterization [`Canvas::inspecting`] pass (capturing
//! every painted panel and text run automatically), then translates the resulting `hits` list into
//! richly labeled [`UiElementMeta`] records and semantic [`UiRegionKind`] regions for
//! `forge_app::agent::AgentHost`.

use forge_app::ui_inspect::{
    InspectRect, UiElementMeta, UiRecorder, UiRegionKind, UiRole, UiStateSummary,
};
use serde_json::json;

use crate::SYSTEMS;
use crate::draw::{Canvas, Text, to_inspect_rect};
use crate::home::{FocusZone, Hit as HomeHit, Home, TabKind};
use crate::live_rooms::{self, RoomsHit};
use crate::meta_ui::{ArtHit, ContextHit, EditHit, ResearchHit, ScanHit};
use crate::save_picker::{SaveHit, SavePicker};
use crate::settings::Settings;
use crate::setup::{Category, Page as SetupPage, Part, Setup};
use crate::setup_view::{Hit as SetupHit, SetupView};
use crate::theme::Theme;

/// Runs a full inspection pass on [`Home`] for the given physical window `size`.
pub(crate) fn inspect_home(home: &mut Home, size: (u32, u32), out: &mut UiRecorder) {
    {
        let mut canvas = Canvas::inspecting(out, size);
        home.draw_all(&mut canvas);
    }

    let vp = InspectRect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
    let mut stack = vec!["home".to_owned()];
    if home.quit_confirm.is_some() {
        stack.push("quit_confirm".into());
    } else if home.art_modal.is_some() {
        stack.push("art_modal".into());
    } else if home.save_picker.is_some() {
        stack.push("saves".into());
    } else if home.research_modal.is_some() {
        stack.push("research_modal".into());
    } else if home.identify_modal.is_some() {
        stack.push("identify_modal".into());
    } else if home.edit_modal.is_some() {
        stack.push("edit_modal".into());
    } else if home.context.is_some() {
        stack.push("context_menu".into());
    } else if home.info_overlay.is_some() {
        stack.push("game_info".into());
    } else if home.start_menu.is_some() {
        stack.push("start_menu".into());
    } else if home.versions.is_some() {
        stack.push("versions_modal".into());
    } else if home.systems_sheet {
        stack.push("systems_sheet".into());
    } else if home.search.open {
        stack.push("search".into());
    }

    let focus_zone = match home.focus {
        FocusZone::Games => "games",
        FocusZone::TopBar(_) | FocusZone::Live => "top_bar",
        FocusZone::Details(_) | FocusZone::Launch(_) => "details",
        FocusZone::Filter(_) => "filters",
        FocusZone::Row(_) => "row_actions",
        FocusZone::Sidebar(_) => "sidebar",
    };

    let tabs = home.tabs();
    let visible = home.visible();
    let active_tab_label = tabs.get(home.tab).map(|t| tab_label(*t)).unwrap_or_default();

    out.set_state(UiStateSummary {
        mode: "frontend".into(),
        shell: Some(home.theme.style.key().into()),
        layout: Some(home.layout.key().into()),
        mobile_mode: home.is_mobile_mode(),
        screen_stack: stack,
        focus_zone: Some(focus_zone.into()),
        toast: home.said.as_ref().map(|(s, _)| s.clone()),
        typing: home.typing_active(),
        osk_open: home.search.keys.is_some(),
        capturing_input: false,
        extra: json!({
            "active_tab": active_tab_label,
            "visible_games": visible.len(),
            "total_games": home.library.games.len(),
            "identifying": home.library.progress().map(|p| json!({
                "done": p.done,
                "total": p.total,
                "system": p.system,
                "current": p.current,
            })),
            "search_query": home.search.query,
            "role": home.permissions.role.as_str(),
            "is_kids": home.permissions.is_kids(),
            "kids_games": home.kids_games().len(),
            "theme_mode": if crate::style::is_light(home.theme.colours.background) {
                "light"
            } else {
                "dark"
            },
            "locale": crate::i18n::current().code(),
        }),
    });

    // Derive semantic regions from hit clusters so every shell (DECK, KART, FOLIO, FORGE-01,
    // mobile, and future contributor shells) reports accurate spatial structure automatically.
    let mut tab_hull: Option<InspectRect> = None;
    let mut top_hull: Option<InspectRect> = None;
    let mut lib_hull: Option<InspectRect> = None;
    let mut det_hull: Option<InspectRect> = None;
    let mut bot_hull: Option<InspectRect> = None;
    let mut modal_hull: Option<InspectRect> = None;
    let mut filter_hull: Option<InspectRect> = None;

    let vh = size.1 as f32;
    for &(rect, hit) in &home.hits {
        let ir = to_inspect_rect(rect);
        match hit {
            HomeHit::Tab(_) | HomeHit::TabStep(_) | HomeHit::ToggleSidebar => {
                expand(&mut tab_hull, ir)
            }
            HomeHit::Search
            | HomeHit::ViewCycle
            | HomeHit::SetLayout(_)
            | HomeHit::StartMenu
            | HomeHit::FullscreenToggle
            | HomeHit::Rooms(RoomsHit::Light)
            | HomeHit::Settings => {
                if rect.y > vh * 0.6 {
                    expand(&mut bot_hull, ir);
                } else {
                    expand(&mut top_hull, ir);
                }
            }
            HomeHit::Game(_)
            | HomeHit::GamePlay(_)
            | HomeHit::RowFavorite(_)
            | HomeHit::RowMore(_)
            | HomeHit::CarouselStep(_)
            | HomeHit::EmptyAddFolder
            | HomeHit::EmptyPair
            | HomeHit::SwitchSource
            | HomeHit::RetrySource
            | HomeHit::CancelTransfer => expand(&mut lib_hull, ir),
            HomeHit::StageFilter(_) | HomeHit::SortCycle | HomeHit::SortBy(_) => {
                expand(&mut filter_hull, ir)
            }
            HomeHit::Hint(_) => expand(&mut bot_hull, ir),
            HomeHit::Rooms(RoomsHit::Outside) => {}
            HomeHit::PaletteJump(_) | HomeHit::PaletteCmd(_) => expand(&mut modal_hull, ir),
            HomeHit::DetailPlay
            | HomeHit::DetailStream
            | HomeHit::DetailMultiStream
            | HomeHit::DetailFavorite
            | HomeHit::DetailActions
            | HomeHit::DetailScrape
            | HomeHit::DetailResearch
            | HomeHit::DetailEdit
            | HomeHit::Versions => expand(&mut det_hull, ir),
            HomeHit::MobileLibraryTab | HomeHit::MobileSystemsSheet => expand(&mut bot_hull, ir),
            HomeHit::Version(_)
            | HomeHit::VersionPinToggle
            | HomeHit::StartItem(_)
            | HomeHit::InfoAction(_)
            | HomeHit::InfoPanel
            | HomeHit::Context(ContextHit::Item(_))
            | HomeHit::Edit(_)
            | HomeHit::Research(_)
            | HomeHit::Identify(_)
            | HomeHit::Saves(_)
            | HomeHit::Rooms(_)
            | HomeHit::Art(_)
            | HomeHit::QuitPanel
            | HomeHit::QuitConfirm(_)
            | HomeHit::MobileSystemPick(_) => expand(&mut modal_hull, ir),
            _ => {}
        }
    }

    if let Some(r) = top_hull {
        out.push_region(UiRegionKind::TopBar, "top_bar", "Toolbar", r);
    }
    if let Some(r) = tab_hull {
        out.push_region(UiRegionKind::TabStrip, "tabs", "Systems", r);
    }
    if let Some(r) = filter_hull {
        out.push_region(UiRegionKind::Other, "filters", "Library Filters", r);
    }
    if let Some(r) = lib_hull {
        out.push_region(UiRegionKind::Library, "library", "Game Library", r);
    }
    if let Some(r) = det_hull {
        out.push_region(UiRegionKind::Details, "details", "Game Details", r);
    }
    if let Some(r) = bot_hull {
        out.push_region(UiRegionKind::BottomBar, "bottom_bar", "Mobile Navigation", r);
    }

    let modal_open = home.quit_confirm.is_some()
        || home.art_modal.is_some()
        || home.research_modal.is_some()
        || home.edit_modal.is_some()
        || home.context.is_some()
        || home.info_overlay.is_some()
        || home.start_menu.is_some()
        || home.versions.is_some()
        || home.rooms.open()
        || home.systems_sheet;

    // Emit interactive elements in draw order so z-order and focus match real hit-testing.
    // When a modal overlay is open, its backdrop intercepts clicks on underlying Home elements,
    // so emit only the active top-most modal layer to avoid spurious overlap lints.
    let hits = home.hits.clone();
    for (rect, hit) in hits {
        if modal_open && !is_active_modal_hit(home, hit) {
            continue;
        }
        let ir = to_inspect_rect(rect);
        let mut meta = describe_home_hit(home, &tabs, &visible, hit, modal_open);
        if matches!(hit, HomeHit::MobileSystemsClose) && ir.w * ir.h > vp.w * vp.h * 0.5 {
            meta.role = UiRole::Backdrop;
            meta.label = "Backdrop".into();
            meta.pad_focusable = false;
        }
        out.push_element(ir, vp, meta);
    }

    // Push modal region after underlying elements if a modal is open, so occlusion checks see it.
    if modal_open && let Some(r) = modal_hull {
        let label = out.state_mut().screen_stack.last().cloned().unwrap_or_else(|| "modal".into());
        out.push_region(UiRegionKind::Modal, label.clone(), label, r);
    }
}

/// Whether `hit` belongs to the currently active top-most modal layer in [`Home`].
fn is_active_modal_hit(home: &Home, hit: HomeHit) -> bool {
    if home.quit_confirm.is_some() {
        matches!(hit, HomeHit::QuitConfirm(_) | HomeHit::QuitPanel | HomeHit::QuitOutside)
    } else if home.rooms.open() {
        matches!(hit, HomeHit::Rooms(hit) if hit != RoomsHit::Light)
    } else if home.art_modal.is_some() {
        matches!(hit, HomeHit::Art(_))
    } else if home.save_picker.is_some() {
        matches!(hit, HomeHit::Saves(_))
    } else if home.research_modal.is_some() {
        matches!(hit, HomeHit::Research(_))
    } else if home.identify_modal.is_some() {
        matches!(hit, HomeHit::Identify(_))
    } else if home.edit_modal.is_some() {
        matches!(hit, HomeHit::Edit(_))
    } else if home.context.is_some() {
        matches!(hit, HomeHit::Context(_))
    } else if home.info_overlay.is_some() {
        matches!(hit, HomeHit::InfoAction(_) | HomeHit::InfoPanel | HomeHit::InfoOutside)
    } else if home.start_menu.is_some() {
        matches!(hit, HomeHit::StartItem(_) | HomeHit::StartOutside)
    } else if home.versions.is_some() {
        matches!(hit, HomeHit::Version(_) | HomeHit::VersionPinToggle | HomeHit::Outside)
    } else if home.systems_sheet {
        matches!(hit, HomeHit::MobileSystemPick(_) | HomeHit::MobileSystemsClose | HomeHit::Outside)
    } else {
        true
    }
}

/// What is under the pointer in the list of saves.
fn save_element(m: &mut UiElementMeta, hit: SaveHit, picker: Option<&SavePicker>) {
    (m.role, m.label) = match hit {
        SaveHit::Row(at) => {
            m.focused = picker.is_some_and(|picker| picker.chosen == at);
            (UiRole::MenuItem, format!("Save {}", at + 1))
        }
        SaveHit::Use => (UiRole::Button, "Use This Save".into()),
        SaveHit::Delete => (UiRole::Button, "Delete Save".into()),
        SaveHit::Keep => (UiRole::Button, "Keep Save".into()),
        SaveHit::Close => (UiRole::Button, "Close".into()),
        SaveHit::Outside => (UiRole::Backdrop, "Backdrop".into()),
        SaveHit::Panel => (UiRole::Backdrop, "Saves".into()),
    };
    m.pad_focusable = m.role != UiRole::Backdrop;
}

/// Runs a full inspection pass on Settings ([`SetupView`] + [`Setup`]).
pub(crate) fn inspect_setup(
    view: &mut SetupView,
    text: &mut Text,
    theme: &Theme,
    setup: &Setup,
    settings: &Settings,
    size: (u32, u32),
    out: &mut UiRecorder,
) {
    {
        let mut canvas = Canvas::inspecting(out, size);
        view.draw(&mut canvas, text, theme, setup, settings);
    }

    let vp = InspectRect::new(0.0, 0.0, size.0 as f32, size.1 as f32);
    let mut stack = vec!["home".into(), format!("setup:{}", setup.category.label())];
    match &setup.page {
        SetupPage::Main => {}
        SetupPage::BrowseRoot(_) => stack.push("browse_rom_root".into()),
        SetupPage::Folders(s) => stack.push(format!("folder:{}", SYSTEMS[*s].folder)),
        SetupPage::Browse(s, _) => stack.push(format!("browse:{}", SYSTEMS[*s].folder)),
        SetupPage::Regions => stack.push("regions".into()),
    }
    if setup.confirm.is_some() {
        stack.push("confirm_dialog".into());
    } else if setup.server_pair.is_some() {
        stack.push("server_pair_modal".into());
    } else if setup.create_key.is_some() {
        stack.push("create_key_modal".into());
    } else if setup.profile_edit.is_some() {
        stack.push("profile_edit_modal".into());
    } else if setup.qr_open {
        stack.push("qr_modal".into());
    }

    let rows = setup.rows(settings);
    out.set_state(UiStateSummary {
        mode: "frontend".into(),
        shell: Some(theme.style.key().into()),
        layout: Some(settings.view.key().into()),
        mobile_mode: view.is_mobile_mode(),
        screen_stack: stack,
        focus_zone: Some(if setup.sidebar_focus { "sidebar".into() } else { "content".into() }),
        toast: setup.said.clone(),
        typing: setup.typing(),
        osk_open: false,
        capturing_input: setup.capturing_input(),
        extra: json!({
            "category": setup.category.label(),
            "chosen": setup.chosen,
            "row_count": rows.len(),
            "theme_mode": if crate::style::is_light(theme.colours.background) {
                "light"
            } else {
                "dark"
            },
            "locale": crate::i18n::current().code(),
        }),
    });

    let mut nav_hull: Option<InspectRect> = None;
    let mut body_hull: Option<InspectRect> = None;
    let mut top_hull: Option<InspectRect> = None;
    let mut modal_hull: Option<InspectRect> = None;

    for &(rect, hit) in &view.hits {
        let ir = to_inspect_rect(rect);
        match hit {
            SetupHit::Category(_) => expand(&mut nav_hull, ir),
            SetupHit::Back | SetupHit::RestartApp => expand(&mut top_hull, ir),
            SetupHit::Answer(_)
            | SetupHit::Panel
            | SetupHit::ServerPairField(_)
            | SetupHit::ServerPairReveal
            | SetupHit::ServerPairPaste
            | SetupHit::ServerPairScanQr
            | SetupHit::ServerPairSubmit
            | SetupHit::ServerPairCancel
            | SetupHit::CreateKeyField(_)
            | SetupHit::CreateKeyRole(_)
            | SetupHit::CreateKeyToggle(_)
            | SetupHit::CreateKeySubmit
            | SetupHit::CreateKeyCancel
            | SetupHit::ProfileEditField(_)
            | SetupHit::ProfileEditRole(_)
            | SetupHit::ProfileEditToggle(_)
            | SetupHit::ProfileEditRevokeKeys
            | SetupHit::ProfileEditSubmit
            | SetupHit::ProfileEditCancel => expand(&mut modal_hull, ir),
            SetupHit::Outside
            | SetupHit::TitleBarDrag
            | SetupHit::WinMinimize
            | SetupHit::WinMaximize
            | SetupHit::WinClose => {}
            _ => expand(&mut body_hull, ir),
        }
    }

    if let Some(r) = top_hull {
        out.push_region(UiRegionKind::TopBar, "settings_top", "Settings Header", r);
    }
    if let Some(r) = nav_hull {
        out.push_region(UiRegionKind::SettingsNav, "settings_nav", "Categories", r);
    }
    if let Some(r) = body_hull {
        out.push_region(UiRegionKind::SettingsBody, "settings_body", setup.category.label(), r);
    }

    let modal_open = setup.confirm.is_some()
        || setup.server_pair.is_some()
        || setup.create_key.is_some()
        || setup.profile_edit.is_some()
        || setup.qr_open;
    for &(rect, hit) in &view.hits {
        let ir = to_inspect_rect(rect);
        let meta = describe_setup_hit(setup, settings, &rows, hit);
        out.push_element(ir, vp, meta);
    }

    if modal_open && let Some(r) = modal_hull {
        let label = out.state_mut().screen_stack.last().cloned().unwrap_or_else(|| "modal".into());
        out.push_region(UiRegionKind::Modal, label.clone(), label, r);
    }
}

fn describe_home_hit(
    home: &Home,
    tabs: &[TabKind],
    visible: &[usize],
    hit: HomeHit,
    modal_open: bool,
) -> UiElementMeta {
    let mut m = UiElementMeta::default();
    match hit {
        HomeHit::TitleBarDrag => {
            m.role = UiRole::WindowControl;
            m.label = "Title bar".into();
        }
        HomeHit::WinMinimize => {
            m.role = UiRole::WindowControl;
            m.label = "Minimize".into();
        }
        HomeHit::WinMaximize => {
            m.role = UiRole::WindowControl;
            m.label = if home.is_maximized { "Restore" } else { "Maximize" }.into();
        }
        HomeHit::WinClose => {
            m.role = UiRole::WindowControl;
            m.label = "Close".into();
        }
        HomeHit::Tab(i) => {
            m.role = UiRole::Tab;
            m.group = Some("tab".into());
            m.label = tabs.get(i).map(|t| tab_label(*t)).unwrap_or_else(|| format!("Tab {i}"));
            m.selected = home.tab == i;
            m.pad_focusable = true;
        }
        HomeHit::TabStep(d) => {
            m.role = UiRole::Button;
            m.label = if d < 0 { "Previous System" } else { "Next System" }.into();
            m.pad_focusable = true;
        }
        HomeHit::Game(i) | HomeHit::GamePlay(i) => {
            m.role = if matches!(
                home.layout,
                crate::home::Layout::List | crate::home::Layout::Compact
            ) {
                UiRole::Row
            } else {
                UiRole::Card
            };
            m.group = Some("game".into());
            m.label = visible
                .get(i)
                .and_then(|&gi| home.groups.get(gi))
                .map(|g| g.plain.clone())
                .unwrap_or_else(|| format!("Game {i}"));
            m.focused = !modal_open
                && home.search.keys.is_none()
                && matches!(home.focus, FocusZone::Games)
                && home.chosen == i;
            m.selected = home.chosen == i;
            m.pad_focusable = true;
        }
        HomeHit::CarouselStep(d) => {
            m.role = UiRole::Button;
            m.label = if d < 0 { "Previous Game" } else { "Next Game" }.into();
            m.pad_focusable = true;
        }
        HomeHit::Versions => {
            m.role = UiRole::Button;
            m.label = "Versions".into();
            m.pad_focusable = true;
        }
        HomeHit::Version(i) => {
            m.role = UiRole::MenuItem;
            m.group = Some("version".into());
            m.label = format!("Version {}", i + 1);
            m.focused = !home.versions_focus_checkbox && home.versions == Some(i);
            m.pad_focusable = true;
        }
        HomeHit::VersionPinToggle => {
            m.role = UiRole::Toggle;
            m.group = Some("version".into());
            m.label = "Always launch this version".into();
            m.checked = Some(home.versions_pin_checked);
            m.focused = home.versions_focus_checkbox;
            m.pad_focusable = true;
        }
        HomeHit::Key(row, col) => {
            m.role = UiRole::Key;
            m.group = Some("osk".into());
            m.region = Some("osk".into());
            m.label = osk_key_label(row, col);
            m.focused = home.search.keys == Some((row, col));
            m.pad_focusable = true;
        }
        HomeHit::Search => {
            m.role = if home.search.open { UiRole::Input } else { UiRole::Button };
            m.label = "Search".into();
            m.value = (!home.search.query.is_empty()).then(|| home.search.query.clone());
            m.focused = !modal_open
                && (matches!(home.focus, FocusZone::TopBar(0))
                    || (home.search.open && home.search.keys.is_none()));
            m.pad_focusable = true;
        }
        HomeHit::SearchClose => {
            m.role = UiRole::Button;
            m.label = "Close Search".into();
            m.pad_focusable = true;
        }
        HomeHit::SearchLimitToggle => {
            m.role = UiRole::Toggle;
            m.label = "Limit Search to Tab".into();
            m.checked = Some(home.search_limit_to_tab);
            m.pad_focusable = false;
        }
        HomeHit::ViewCycle => {
            m.role = UiRole::Button;
            m.label = "Switch View".into();
            m.value = Some(home.layout.label().into());
            m.focused = !modal_open && matches!(home.focus, FocusZone::TopBar(1));
            m.pad_focusable = true;
        }
        HomeHit::SetLayout(l) => {
            m.role = UiRole::Tab;
            m.label = l.label().into();
            m.selected = home.layout == l;
            m.pad_focusable = true;
        }
        HomeHit::StartMenu => {
            m.role = UiRole::Button;
            m.label = "Menu".into();
            m.pad_focusable = true;
        }
        HomeHit::DetailActions => {
            m.role = UiRole::Button;
            m.label = "Game Actions".into();
            m.pad_focusable = true;
        }
        HomeHit::Settings => {
            m.role = UiRole::Button;
            m.label = "Settings".into();
            m.focused = !modal_open && matches!(home.focus, FocusZone::TopBar(2));
            m.pad_focusable = true;
        }
        HomeHit::FullscreenToggle => {
            m.role = UiRole::Toggle;
            m.label = "Fullscreen".into();
            m.checked = Some(home.is_fullscreen);
            m.focused = !modal_open && matches!(home.focus, FocusZone::TopBar(3));
            m.pad_focusable = true;
        }
        HomeHit::DetailPlay => {
            m.role = UiRole::Button;
            m.label = "Play".into();
            m.focused = !modal_open && matches!(home.focus, FocusZone::Details(0));
            m.pad_focusable = true;
        }
        HomeHit::DetailStream => {
            m.role = UiRole::Button;
            m.label = "Stream".into();
            m.focused = !modal_open && matches!(home.focus, FocusZone::Launch(1));
            m.pad_focusable = true;
        }
        HomeHit::DetailMultiStream => {
            m.role = UiRole::Button;
            m.label = "Co-op".into();
            m.focused = !modal_open && matches!(home.focus, FocusZone::Launch(2));
            m.pad_focusable = true;
        }
        HomeHit::DetailFavorite => {
            m.role = UiRole::Toggle;
            m.label = "Favorite".into();
            m.pad_focusable = true;
        }
        HomeHit::DetailScrape => {
            m.role = UiRole::Button;
            m.label = "Scrape Metadata".into();
            m.focused = !modal_open && matches!(home.focus, FocusZone::Details(1));
            m.pad_focusable = true;
        }
        HomeHit::DetailResearch => {
            m.role = UiRole::Button;
            m.label = "Re-search Metadata".into();
            m.focused = !modal_open && matches!(home.focus, FocusZone::Details(2));
            m.pad_focusable = true;
        }
        HomeHit::DetailEdit => {
            m.role = UiRole::Button;
            m.label = "Edit Metadata".into();
            m.focused = !modal_open && matches!(home.focus, FocusZone::Details(3));
            m.pad_focusable = true;
        }
        HomeHit::EmptyAddFolder => {
            m.role = UiRole::Button;
            m.label = "Add ROM Folder".into();
            m.focused = !modal_open && visible.is_empty();
            m.pad_focusable = true;
        }
        HomeHit::SwitchSource => {
            m.role = UiRole::Button;
            m.label = "Switch Source".into();
            m.focused = !modal_open;
            m.pad_focusable = true;
        }
        HomeHit::CancelTransfer => {
            m.role = UiRole::Button;
            m.label = "Cancel".into();
        }
        HomeHit::RetrySource => {
            m.role = UiRole::Button;
            m.label = "Try Again".into();
        }
        HomeHit::Rooms(hit) => {
            m.role = match hit {
                RoomsHit::Outside | RoomsHit::Panel => UiRole::Backdrop,
                _ => UiRole::Button,
            };
            m.label = live_rooms::describe(&home.rooms, hit);
            m.focused = match hit {
                RoomsHit::Light => !modal_open && home.focus == FocusZone::Live,
                _ => live_rooms::is_chosen(&home.rooms, hit),
            };
            m.pad_focusable = m.role != UiRole::Backdrop;
        }
        HomeHit::EmptyPair => {
            m.role = UiRole::Button;
            m.label = "Connect to Server".into();
            m.pad_focusable = true;
        }
        HomeHit::StartItem(i) => {
            m.role = UiRole::MenuItem;
            m.group = Some("start_menu".into());
            m.label = format!("Menu Item {}", i + 1);
            m.focused = home.start_menu == Some(i);
            m.pad_focusable = true;
        }
        HomeHit::InfoAction(i) => {
            m.role = UiRole::Button;
            m.group = Some("game_info".into());
            m.label = format!("Info Action {}", i + 1);
            m.focused = home.info_overlay == Some(i);
            m.pad_focusable = true;
        }
        HomeHit::QuitConfirm(yes) => {
            m.role = UiRole::Button;
            m.group = Some("quit_confirm".into());
            m.label = if yes { "Yes" } else { "Cancel" }.into();
            m.focused = home.quit_confirm == Some(yes);
            m.pad_focusable = true;
        }
        HomeHit::MobileLibraryTab => {
            m.role = UiRole::Tab;
            m.label = "Library".into();
            m.selected = !home.systems_sheet;
            m.pad_focusable = true;
        }
        HomeHit::MobileSystemsSheet => {
            m.role = UiRole::Button;
            m.label = "Systems".into();
            m.selected = home.systems_sheet;
            m.pad_focusable = true;
        }
        HomeHit::MobileSystemsClose => {
            m.role = UiRole::Button;
            m.label = "Close Systems".into();
            m.pad_focusable = true;
        }
        HomeHit::MobileSystemPick(i) => {
            m.role = UiRole::Row;
            m.label = tabs.get(i).map(|t| tab_label(*t)).unwrap_or_else(|| format!("System {i}"));
            m.selected = home.tab == i;
            m.focused = home.systems_sheet && home.tab == i;
            m.pad_focusable = true;
        }
        HomeHit::Scan(q) => {
            m.role = UiRole::Button;
            m.label = match q {
                ScanHit::Again => "Scan Again",
                ScanHit::Close => "Close Scan",
            }
            .into();
        }
        HomeHit::Context(c) => match c {
            ContextHit::Item(i) => {
                m.role = UiRole::MenuItem;
                m.label = home.context.as_ref().and_then(|ctx| ctx.items.get(i)).map_or_else(
                    || format!("Context Action {}", i + 1),
                    |(_, lbl, _, _)| format!("Context Action {}: {lbl}", i + 1),
                );
                m.focused = home.context.as_ref().is_some_and(|ctx| ctx.chosen == i);
                m.pad_focusable = true;
            }
            ContextHit::Outside => {
                m.role = UiRole::Backdrop;
                m.label = "Backdrop".into();
            }
        },
        HomeHit::Edit(e) => match e {
            EditHit::Field(i) => {
                m.role = UiRole::Input;
                m.label = format!("Field {}", i + 1);
                m.focused = home.edit_modal.as_ref().is_some_and(|ed| ed.field == i);
                m.pad_focusable = true;
            }
            EditHit::Save => {
                m.role = UiRole::Button;
                m.label = "Save".into();
                m.pad_focusable = true;
            }
            EditHit::ChangeArtwork => {
                m.role = UiRole::Button;
                m.label = "Change Artwork".into();
                m.pad_focusable = true;
            }
            EditHit::Cancel => {
                m.role = UiRole::Button;
                m.label = "Cancel".into();
                m.pad_focusable = true;
            }
            EditHit::Reset => {
                m.role = UiRole::Button;
                m.label = "Reset to Scraped".into();
                m.pad_focusable = true;
            }
            EditHit::Outside => {
                m.role = UiRole::Backdrop;
                m.label = "Modal".into();
            }
        },
        HomeHit::Saves(hit) => {
            save_element(&mut m, hit, home.save_picker.as_ref());
        }
        HomeHit::Research(r) => match r {
            ResearchHit::QueryBox => {
                m.role = UiRole::Input;
                m.label = "Re-search Query".into();
                m.pad_focusable = true;
            }
            ResearchHit::Provider(p) => {
                m.role = UiRole::Tab;
                m.label = format!("{p:?}");
                m.pad_focusable = true;
            }
            ResearchHit::SearchNow => {
                m.role = UiRole::Button;
                m.label = "Search".into();
                m.pad_focusable = true;
            }
            ResearchHit::Candidate(i) => {
                m.role = UiRole::Row;
                m.label = format!("Result {}", i + 1);
                m.focused = home.research_modal.as_ref().is_some_and(|rm| rm.chosen == i);
                m.pad_focusable = true;
            }
            ResearchHit::Close => {
                m.role = UiRole::Button;
                m.label = "Close".into();
                m.pad_focusable = true;
            }
            ResearchHit::Outside => {
                m.role = UiRole::Backdrop;
                m.label = "Modal".into();
            }
        },
        HomeHit::Identify(ih) => match ih {
            crate::meta_ui::IdentifyHit::QueryBox => {
                m.role = UiRole::Input;
                m.label = "Identify Search".into();
                m.pad_focusable = true;
            }
            crate::meta_ui::IdentifyHit::Candidate(i) => {
                m.role = UiRole::Row;
                m.label = format!("Match {}", i + 1);
                m.focused = home
                    .identify_modal
                    .as_ref()
                    .is_some_and(|im| im.footer_btn.is_none() && im.chosen == i);
                m.pad_focusable = true;
            }
            crate::meta_ui::IdentifyHit::DeepScan => {
                m.role = UiRole::Button;
                m.label = "Deep Scan File".into();
                m.focused = home.identify_modal.as_ref().is_some_and(|im| im.footer_btn == Some(0));
                m.pad_focusable = true;
            }
            crate::meta_ui::IdentifyHit::Clear => {
                m.role = UiRole::Button;
                m.label = "Clear Match".into();
                m.focused = home.identify_modal.as_ref().is_some_and(|im| im.footer_btn == Some(1));
                m.pad_focusable = true;
            }
            crate::meta_ui::IdentifyHit::Close => {
                m.role = UiRole::Button;
                m.label = "Close".into();
                m.focused = home
                    .identify_modal
                    .as_ref()
                    .is_some_and(|im| im.footer_btn == Some(im.footer_count().saturating_sub(1)));
                m.pad_focusable = true;
            }
            crate::meta_ui::IdentifyHit::Outside => {
                m.role = UiRole::Backdrop;
                m.label = "Modal".into();
            }
        },
        HomeHit::Art(a) => match a {
            ArtHit::Tab(s) => {
                m.role = UiRole::Tab;
                m.label = format!("{s:?}");
                m.pad_focusable = true;
            }
            ArtHit::MatchStep(d) => {
                m.role = UiRole::Button;
                m.label = if d < 0 { "Prev Match" } else { "Next Match" }.into();
                m.pad_focusable = true;
            }
            ArtHit::Candidate(i) => {
                m.role = UiRole::Card;
                m.label = format!("Artwork {}", i + 1);
                m.focused = home.art_modal.as_ref().is_some_and(|am| am.chosen == i);
                m.pad_focusable = true;
            }
            ArtHit::ApplySelected => {
                m.role = UiRole::Button;
                m.label = "Apply Artwork".into();
                m.pad_focusable = true;
            }
            ArtHit::LocalToggle => {
                m.role = UiRole::Button;
                m.label = "Import Local Image".into();
                m.pad_focusable = true;
            }
            ArtHit::LocalInput => {
                m.role = UiRole::Input;
                m.label = "Local Image Path".into();
                m.pad_focusable = true;
            }
            ArtHit::LocalApply => {
                m.role = UiRole::Button;
                m.label = "Apply Local Image".into();
                m.pad_focusable = true;
            }
            ArtHit::Hide => {
                m.role = UiRole::Button;
                m.label = "Hide Artwork".into();
                m.pad_focusable = true;
            }
            ArtHit::Reset => {
                m.role = UiRole::Button;
                m.label = "Reset Artwork".into();
                m.pad_focusable = true;
            }
            ArtHit::Close => {
                m.role = UiRole::Button;
                m.label = "Close".into();
                m.pad_focusable = true;
            }
            ArtHit::Outside => {
                m.role = UiRole::Backdrop;
                m.label = "Modal".into();
            }
        },
        HomeHit::StartOutside
        | HomeHit::InfoPanel
        | HomeHit::InfoOutside
        | HomeHit::QuitOutside
        | HomeHit::QuitPanel
        | HomeHit::Outside => {
            m.role = UiRole::Backdrop;
            m.label = "Backdrop".into();
        }
        HomeHit::RowFavorite(i) => {
            m.role = UiRole::Toggle;
            m.group = Some("row_action".into());
            m.label = format!("Favorite: {}", game_label(home, visible, i));
            m.checked = visible.get(i).map(|&g| home.is_group_favorite(&home.groups[g]));
            m.pad_focusable = true;
        }
        HomeHit::RowMore(i) => {
            m.role = UiRole::Button;
            m.group = Some("row_action".into());
            m.label = format!("Game Actions: {}", game_label(home, visible, i));
            m.pad_focusable = true;
        }
        HomeHit::StageFilter(i) => {
            m.role = UiRole::Tab;
            m.group = Some("filter".into());
            m.label =
                format!("Filter {}", crate::home::FORGE_FILTERS.get(i).copied().unwrap_or("?"));
            m.selected = home.stage_filter == i;
            m.pad_focusable = true;
        }
        HomeHit::SortCycle => {
            m.role = UiRole::Choice;
            m.group = Some("filter".into());
            m.label = "Sort".into();
            m.value = crate::home::FORGE_SORTS.get(home.sort_mode).map(|s| (*s).to_owned());
            m.pad_focusable = true;
        }
        HomeHit::SortBy(k) => {
            m.role = UiRole::Button;
            m.group = Some("table_sort".into());
            m.label =
                format!("Sort by {}", crate::home::FORGE_SORTS.get(k).copied().unwrap_or("?"));
            m.selected = home.sort_mode == k;
            m.pad_focusable = true;
        }
        HomeHit::PaletteJump(i) => {
            m.role = UiRole::MenuItem;
            m.group = Some("palette".into());
            m.label = format!("Jump: {}", game_label(home, visible, i));
            m.selected = home.chosen == i;
            m.pad_focusable = true;
        }
        HomeHit::PaletteCmd(i) => {
            m.role = UiRole::MenuItem;
            m.group = Some("palette".into());
            m.label = crate::home::FORGE_COMMANDS
                .get(i)
                .map_or("Apply as Library Filter", |c| c.0)
                .into();
            m.pad_focusable = true;
        }
        HomeHit::Hint(i) => {
            // Prompt bar shortcuts run the same action as the gamepad button they show.
            m.role = UiRole::Button;
            m.group = Some("prompt_bar".into());
            m.label = if i == 1 {
                let (_, short, _) = home.west_action_label();
                format!("Hint X: {}", short.to_ascii_uppercase())
            } else {
                crate::home::FORGE_HINTS
                    .get(i)
                    .map_or_else(|| "Hint".to_owned(), |(k, l)| format!("Hint {k}: {l}"))
            };
            m.pad_focusable = true;
        }
        HomeHit::ToggleSidebar => {
            m.role = UiRole::Toggle;
            m.group = Some("sidebar".into());
            m.label = if home.sidebar_collapsed { "Expand Rail" } else { "Collapse Rail" }.into();
            m.checked = Some(home.sidebar_collapsed);
            m.pad_focusable = true;
        }
    }
    if let Some(focused) = home.shell_focus_of(hit) {
        m.focused = !modal_open && home.search.keys.is_none() && focused;
    }
    m
}

fn game_label(home: &Home, visible: &[usize], i: usize) -> String {
    visible
        .get(i)
        .and_then(|&gi| home.groups.get(gi))
        .map(|g| g.plain.clone())
        .unwrap_or_else(|| format!("Game {i}"))
}

fn describe_setup_hit(
    setup: &Setup,
    settings: &Settings,
    rows: &[crate::setup::Row],
    hit: SetupHit,
) -> UiElementMeta {
    let mut m = UiElementMeta::default();
    match hit {
        SetupHit::Category(cat) => {
            m.role = UiRole::Tab;
            m.group = Some("category".into());
            m.label = cat.label().into();
            m.selected = setup.category == cat;
            m.focused = setup.sidebar_focus && setup.category == cat;
            m.pad_focusable = true;
        }
        SetupHit::Row(idx, part) => {
            m.role = UiRole::Row;
            m.group = Some("settings_row".into());
            if let Some(row) = rows.get(idx) {
                m.label = row.label.clone();
                if !row.value.is_empty() {
                    m.value = Some(row.value.clone());
                }
            } else {
                m.label = format!("Row {}", idx + 1);
            }
            if !matches!(part, Part::Row) {
                m.label = format!("{} ({part:?})", m.label);
            }
            m.focused = !setup.sidebar_focus
                && setup.meta_card.is_none()
                && setup.chosen == idx
                && matches!(part, Part::Row);
            m.pad_focusable = true;
        }
        SetupHit::Back => {
            m.role = UiRole::Button;
            m.label = "Back".into();
            m.pad_focusable = true;
        }
        SetupHit::Use => {
            m.role = UiRole::Button;
            m.label = "Use This Folder".into();
            m.pad_focusable = true;
        }
        SetupHit::Places => {
            m.role = UiRole::Button;
            m.label = "Places".into();
            m.pad_focusable = true;
        }
        SetupHit::Answer(yes) => {
            m.role = UiRole::Button;
            m.label = if yes { "Yes" } else { "No" }.into();
            m.pad_focusable = true;
        }
        SetupHit::PickStyle(style) => {
            m.role = UiRole::Card;
            m.group = Some("style".into());
            m.label = style.label().into();
            m.selected = settings.theme.style == style;
            m.pad_focusable = true;
        }
        SetupHit::PickLayout(layout) => {
            m.role = UiRole::Choice;
            m.label = layout.label().into();
            m.selected = settings.view == layout;
            m.pad_focusable = true;
        }
        SetupHit::PickThemeMode(mode) => {
            m.role = UiRole::Choice;
            m.label = format!("{mode:?}");
            m.selected = settings.theme.mode == Some(mode);
            m.pad_focusable = true;
        }
        SetupHit::PickLanguage(choice) => {
            m.role = UiRole::Choice;
            m.group = Some("language".into());
            m.label = match choice {
                None => crate::i18n::t("settings.appearance.auto_system").into(),
                Some(loc) => loc.autonym().into(),
            };
            m.selected = match choice {
                None => settings.language.is_none(),
                Some(loc) => settings.language.as_deref() == Some(loc.code()),
            };
            m.pad_focusable = true;
        }
        SetupHit::ToggleAmbientHero => {
            m.role = UiRole::Toggle;
            m.label = "Ambient Hero Backdrops".into();
            m.checked = Some(settings.theme.ambient_hero);
            m.pad_focusable = true;
        }
        SetupHit::ToggleDynamicTheme => {
            m.role = UiRole::Toggle;
            m.label = "Dynamic System Theme".into();
            m.checked = Some(settings.theme.dynamic_emulator);
            m.pad_focusable = true;
        }
        SetupHit::ToggleFullscreen => {
            m.role = UiRole::Toggle;
            m.label = "Fullscreen".into();
            m.checked = Some(settings.fullscreen);
            m.pad_focusable = true;
        }
        SetupHit::ToggleMobileMode => {
            m.role = UiRole::Toggle;
            m.label = "Mobile Mode".into();
            m.checked = Some(settings.mobile_mode);
            m.pad_focusable = true;
        }
        SetupHit::TitleBarDrag => {
            m.role = UiRole::WindowControl;
            m.label = "Title bar".into();
        }
        SetupHit::WinMinimize => {
            m.role = UiRole::WindowControl;
            m.label = "Minimize".into();
        }
        SetupHit::WinMaximize => {
            m.role = UiRole::WindowControl;
            m.label = "Maximize".into();
        }
        SetupHit::WinClose => {
            m.role = UiRole::WindowControl;
            m.label = "Close".into();
        }
        SetupHit::ServerPairField(field) => {
            m.role = UiRole::Input;
            m.label = match field {
                crate::setup::ServerPairField::Url => "Server Address".into(),
                crate::setup::ServerPairField::Key => "Server Key".into(),
            };
            m.focused =
                setup.server_pair.as_ref().is_some_and(|p| !p.busy && p.field == Some(field));
            m.pad_focusable = true;
        }
        SetupHit::ServerPairReveal => {
            m.role = UiRole::Toggle;
            m.label = "Show Server Key".into();
            m.checked = setup.server_pair.as_ref().map(|p| p.reveal_key);
            m.pad_focusable = true;
        }
        SetupHit::ServerPairPaste => {
            m.role = UiRole::Button;
            m.label = "Paste".into();
            m.focused = setup
                .server_pair
                .as_ref()
                .is_some_and(|p| !p.busy && p.field.is_none() && p.button == 0);
            m.pad_focusable = true;
        }
        SetupHit::ServerPairScanQr => {
            m.role = UiRole::Button;
            m.label = "Scan QR".into();
            m.focused = setup
                .server_pair
                .as_ref()
                .is_some_and(|p| !p.busy && p.field.is_none() && p.button == 3);
            m.pad_focusable = true;
        }
        SetupHit::ServerPairSubmit => {
            m.role = UiRole::Button;
            m.label = if setup.server_pair.as_ref().is_some_and(|p| p.busy) {
                "Signing in...".into()
            } else {
                "Sign In".into()
            };
            m.focused = setup
                .server_pair
                .as_ref()
                .is_some_and(|p| !p.busy && p.field.is_none() && p.button == 2);
            m.pad_focusable = true;
        }
        SetupHit::ServerPairCancel => {
            m.role = UiRole::Button;
            m.label = "Cancel".into();
            m.focused = setup
                .server_pair
                .as_ref()
                .is_some_and(|p| !p.busy && p.field.is_none() && p.button == 1);
            m.pad_focusable = true;
        }
        SetupHit::CreateKeyField(field) => {
            m.role = UiRole::Input;
            m.label = match field {
                crate::setup::CreateKeyField::Name => "Key Name".into(),
                crate::setup::CreateKeyField::Systems => "Allowed Systems".into(),
            };
            m.focused = setup.create_key.as_ref().is_some_and(|ck| ck.field == Some(field));
            m.pad_focusable = true;
        }
        SetupHit::CreateKeyRole(role) => {
            m.role = UiRole::Choice;
            m.label = format!("Role: {}", role.label());
            m.selected = setup.create_key.as_ref().is_some_and(|ck| ck.role == role);
            m.pad_focusable = true;
        }
        SetupHit::CreateKeyToggle(idx) => {
            m.role = UiRole::Toggle;
            m.label = match idx {
                0 => "Allow Stream",
                1 => "Allow Library Download",
                2 => "Allow Multiplayer",
                3 => "Allow Save Sync",
                6 => "Can Issue Keys",
                7 => "Allow Web",
                8 => "Allow App",
                9 => "Kids Allow Save States",
                10 => "Kids Allow Save Delete",
                11 => "Kids Edit List",
                _ => "Kids Allow Settings",
            }
            .into();
            m.pad_focusable = true;
        }
        SetupHit::CreateKeySubmit => {
            m.role = UiRole::Button;
            m.label = "Create App Key".into();
            m.pad_focusable = true;
        }
        SetupHit::ProfileEditField(field) => {
            m.role = UiRole::Input;
            m.label = match field {
                crate::setup::ProfileEditField::Name => "Profile Name".into(),
                crate::setup::ProfileEditField::Systems => "Allowed Systems".into(),
            };
            m.focused = setup.profile_edit.as_ref().is_some_and(|pe| pe.field == Some(field));
            m.pad_focusable = true;
        }
        SetupHit::ProfileEditRole(role) => {
            m.role = UiRole::Choice;
            m.label = format!("Role: {}", role.label());
            m.selected = setup.profile_edit.as_ref().is_some_and(|pe| pe.role == role);
            m.pad_focusable = true;
        }
        SetupHit::ProfileEditToggle(idx) => {
            m.role = UiRole::Toggle;
            m.label = match idx {
                0 => "Can Issue Keys",
                1 => "Allow Web",
                2 => "Allow App",
                3 => "Allow Stream",
                4 => "Allow Library Download",
                5 => "Allow Multiplayer",
                6 => "Allow Save Sync",
                9 => "Kids Allow Save States",
                10 => "Kids Allow Save Delete",
                11 => "Kids Edit List",
                _ => "Kids Allow Settings",
            }
            .into();
            m.pad_focusable = true;
        }
        SetupHit::ProfileEditRevokeKeys => {
            m.role = UiRole::Button;
            m.label = "Revoke Keys".into();
            m.pad_focusable = true;
        }
        SetupHit::ProfileEditResetDefault => {
            m.role = UiRole::Button;
            m.label = "Use Env Default".into();
            m.pad_focusable = true;
        }
        SetupHit::ProfileEditSubmit => {
            m.role = UiRole::Button;
            m.label = if setup.profile_edit.as_ref().is_some_and(|pe| pe.is_new_user_default()) {
                "Save Policy".into()
            } else if setup.profile_edit.as_ref().is_some_and(|pe| pe.profile_id().is_some()) {
                "Save Profile".into()
            } else {
                "Create Profile".into()
            };
            m.pad_focusable = true;
        }
        SetupHit::CreateKeyCancel | SetupHit::ProfileEditCancel => {
            m.role = UiRole::Button;
            m.label = "Cancel".into();
            m.pad_focusable = true;
        }
        SetupHit::Scan(q) => {
            m.role = UiRole::Button;
            m.group = Some("background_notice".into());
            m.label = match q {
                crate::meta_ui::ScanHit::Close => "Cancel Scan".into(),
                crate::meta_ui::ScanHit::Again => "Try Again".into(),
            };
            m.pad_focusable = true;
        }
        SetupHit::Outside | SetupHit::Panel => {
            m.role = UiRole::Backdrop;
            m.label = "Backdrop".into();
        }
        SetupHit::IgdbKey(c) => {
            m.role = UiRole::Key;
            m.label = match c {
                '\x08' => "Delete".into(),
                '\x15' => "Clear".into(),
                '\r' => "Done".into(),
                other => other.to_string(),
            };
            m.pad_focusable = true;
        }
        SetupHit::Docs(dh) => {
            use crate::docs_viewer::DocsHit;
            m.role = UiRole::Button;
            m.pad_focusable = true;
            match dh {
                DocsHit::Back => {
                    m.label = "Back".into();
                    m.focused = !setup.sidebar_focus && setup.docs.reader_btn == Some(0);
                }
                DocsHit::Refresh => {
                    m.label = "Refresh".into();
                    m.focused = !setup.sidebar_focus && setup.docs.reader_btn == Some(1);
                }
                DocsHit::OpenWeb => {
                    m.label = "GitHub".into();
                    m.focused = !setup.sidebar_focus && setup.docs.reader_btn == Some(2);
                }
                DocsHit::OpenRepo(idx) => {
                    m.role = UiRole::Row;
                    let repos = crate::docs_viewer::doc_repos();
                    m.label = repos
                        .get(idx)
                        .map_or_else(|| format!("Repo {idx}"), |r| r.title.to_owned());
                    m.focused = !setup.sidebar_focus && setup.docs.selected == idx;
                }
                DocsHit::OpenPage(idx) => {
                    m.role = UiRole::Row;
                    let pages = setup.docs.current_pages();
                    m.label =
                        pages.get(idx).map_or_else(|| format!("Doc {idx}"), |(t, _)| t.clone());
                    m.focused = !setup.sidebar_focus
                        && setup.docs.reader_btn.is_none()
                        && setup.docs.selected == idx;
                }
            }
        }
        SetupHit::Ctrl(ctrl) => {
            use crate::controllers_view::CtrlHit;
            use crate::settings::NavAction;
            use crate::setup::ControllerTab;
            let on_nav = !setup.sidebar_focus
                && setup.category == Category::Controllers
                && setup.controller_tab == ControllerTab::Navigation;
            match ctrl {
                CtrlHit::Tab(tab) => {
                    m.role = UiRole::Tab;
                    m.group = Some("controller_tab".into());
                    m.label = match tab {
                        ControllerTab::Port(i) => format!("Player {}", i + 1),
                        ControllerTab::Hotkeys => "Hotkeys".into(),
                        ControllerTab::Navigation => "Navigation".into(),
                    };
                    m.selected = setup.controller_tab == tab;
                    m.pad_focusable = true;
                }
                CtrlHit::NavToggle(idx) => {
                    m.role = UiRole::Toggle;
                    m.group = Some("nav_behavior".into());
                    m.label = match idx {
                        0 => "Swap Confirm / Back (A / B)".into(),
                        1 => "L2 / R2 Jump by Letter".into(),
                        2 => "Wrap System Tab Navigation".into(),
                        3 => "Choose Version Before Launch".into(),
                        other => format!("NavToggle({other})"),
                    };
                    m.checked = Some(match idx {
                        0 => settings.nav.swap_confirm_cancel,
                        1 => settings.nav.skip_letter_triggers,
                        2 => settings.nav.wrap_navigation,
                        3 => settings.ask_version_on_launch,
                        _ => false,
                    });
                    m.focused = on_nav && setup.nav_row == idx;
                    m.pad_focusable = true;
                }
                CtrlHit::NavBind(act) => {
                    m.role = UiRole::Button;
                    m.group = Some("nav_bind".into());
                    m.label = format!("Bind {}", act.label());
                    let idx = NavAction::ALL.iter().position(|&a| a == act).unwrap_or(0);
                    m.focused = on_nav && setup.nav_row == 4 + idx;
                    m.pad_focusable = true;
                }
                CtrlHit::NavUnbind(act) => {
                    m.role = UiRole::Button;
                    m.group = Some("nav_unbind".into());
                    m.label = format!("Unbind {}", act.label());
                    m.pad_focusable = true;
                }
                CtrlHit::NavReset => {
                    m.role = UiRole::Button;
                    m.group = Some("nav_actions".into());
                    m.label = "Reset Navigation Defaults".into();
                    m.pad_focusable = true;
                }
                other => {
                    m.role = UiRole::Button;
                    m.label = format!("Ctrl({other:?})");
                    m.pad_focusable = true;
                }
            }
        }
        SetupHit::RefreshCores => {
            m.role = UiRole::Button;
            m.label = crate::i18n::t("settings.cores.refresh").into();
            m.focused = !setup.sidebar_focus
                && setup.category == Category::Cores
                && setup.cores_selected == 0
                && setup.cores_banner_col == 0;
            m.pad_focusable = true;
        }
        SetupHit::CheckCoreUpdates => {
            m.role = UiRole::Button;
            m.label = crate::i18n::t("settings.cores.check_updates").into();
            m.focused = !setup.sidebar_focus
                && setup.category == Category::Cores
                && setup.cores_selected == 0
                && setup.cores_banner_col == 1;
            m.pad_focusable = true;
        }
        SetupHit::SwitchCoreChannel(sys_idx) => {
            m.role = UiRole::Button;
            let name = crate::SYSTEMS.get(sys_idx).map_or("Core", |s| s.name);
            m.label = format!("Switch Channel: {name}");
            m.focused = !setup.sidebar_focus
                && setup.category == Category::Cores
                && setup.cores_selected > 0
                && setup
                    .ordered_core_indices()
                    .get(setup.cores_selected - 1)
                    .is_some_and(|&idx| idx == sys_idx);
            m.pad_focusable = true;
        }
        other => {
            m.role = UiRole::Button;
            m.label = format!("{other:?}");
            let server_act = match other {
                SetupHit::ServerSignOut => Some(crate::setup::ServerAction::SignOut),
                SetupHit::ServerPairServer => Some(crate::setup::ServerAction::PairServer),
                SetupHit::ServerUseLocal => Some(crate::setup::ServerAction::UseLocal),
                SetupHit::ServerSelectSaved(i) => Some(crate::setup::ServerAction::SelectSaved(i)),
                SetupHit::ServerRemoveSaved(i) => Some(crate::setup::ServerAction::RemoveSaved(i)),
                SetupHit::ServerCreateProfile => Some(crate::setup::ServerAction::CreateProfile),
                SetupHit::ServerRegenerateProfileKey(i) => {
                    Some(crate::setup::ServerAction::RegenerateProfileKey(i))
                }
                SetupHit::ServerEditProfile(i) => Some(crate::setup::ServerAction::EditProfile(i)),
                SetupHit::ServerDeleteProfile(i) => {
                    Some(crate::setup::ServerAction::DeleteProfile(i))
                }
                SetupHit::ServerCreateKey => Some(crate::setup::ServerAction::CreateKey),
                SetupHit::ServerOpenQr => Some(crate::setup::ServerAction::OpenQr),
                SetupHit::ServerCopyQr => Some(crate::setup::ServerAction::CopyQr),
                SetupHit::ServerDismissKey => Some(crate::setup::ServerAction::DismissKey),
                SetupHit::ServerRevokeKey(i) => Some(crate::setup::ServerAction::RevokeKey(i)),
                SetupHit::ServerAddFolder => Some(crate::setup::ServerAction::AddFolder),
                SetupHit::ServerRescan => Some(crate::setup::ServerAction::Rescan),
                SetupHit::ServerRemoveFolder(i) => {
                    Some(crate::setup::ServerAction::RemoveFolder(i))
                }
                SetupHit::ServerOpenMetadata => Some(crate::setup::ServerAction::OpenMetadata),
                SetupHit::ServerScrapeMissing => Some(crate::setup::ServerAction::ScrapeMissing),
                SetupHit::ServerClearCache => Some(crate::setup::ServerAction::ClearCache),
                SetupHit::LiveRooms => Some(crate::setup::ServerAction::LiveRooms),
                SetupHit::ServerTestSignIn("oidc") => Some(crate::setup::ServerAction::TestOidc),
                SetupHit::ServerTestSignIn("proxy") => Some(crate::setup::ServerAction::TestProxy),
                SetupHit::ServerRefreshSignIn => Some(crate::setup::ServerAction::RefreshSignIn),
                SetupHit::ServerToggleSignIn(i) => {
                    Some(crate::setup::ServerAction::ToggleSignIn(i))
                }
                SetupHit::ServerEditSignIn(i) => Some(crate::setup::ServerAction::EditSignIn(i)),
                SetupHit::ServerEditNewUserPolicy => {
                    Some(crate::setup::ServerAction::EditNewUserPolicy)
                }
                SetupHit::ServerEditLoginProfile(i) => {
                    Some(crate::setup::ServerAction::EditLoginProfile(i))
                }
                SetupHit::ServerPatchProfile { index, action } => {
                    Some(crate::setup::ServerAction::PatchProfile { index, action })
                }
                _ => None,
            };
            if let Some(act) = server_act {
                m.pad_focusable = true;
                m.focused = !setup.sidebar_focus
                    && setup.category == Category::Server
                    && setup.focused_server_action(settings) == Some(act);
            } else {
                m.pad_focusable = matches!(
                    setup.category,
                    Category::Library
                        | Category::Appearance
                        | Category::Cores
                        | Category::Metadata
                        | Category::Server
                );
            }
        }
    }
    m
}

fn osk_key_label(row: usize, col: u32) -> String {
    match row {
        0 => "ABCDEFGHIJKLM"
            .chars()
            .nth(col as usize)
            .map_or_else(|| format!("Key {row}:{col}"), |c| c.to_string()),
        1 => "NOPQRSTUVWXYZ"
            .chars()
            .nth(col as usize)
            .map_or_else(|| format!("Key {row}:{col}"), |c| c.to_string()),
        2 => "0123456789-'&"
            .chars()
            .nth(col as usize)
            .map_or_else(|| format!("Key {row}:{col}"), |c| c.to_string()),
        3 => match col {
            0..=4 => "Space".into(),
            5..=8 => "Del".into(),
            _ => "Done".into(),
        },
        _ => format!("Key {row}:{col}"),
    }
}

fn tab_label(tab: TabKind) -> String {
    match tab {
        TabKind::Favorites => "Favorites".into(),
        TabKind::All => "All".into(),
        TabKind::System(i) => {
            SYSTEMS.get(i).map_or_else(|| format!("System {i}"), |s| s.label.into())
        }
    }
}

fn expand(acc: &mut Option<InspectRect>, r: InspectRect) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    *acc = Some(match *acc {
        None => r,
        Some(prev) => {
            let x0 = prev.x.min(r.x);
            let y0 = prev.y.min(r.y);
            let x1 = prev.right().max(r.right());
            let y1 = prev.bottom().max(r.bottom());
            InspectRect::new(x0, y0, x1 - x0, y1 - y0)
        }
    });
}

#[cfg(test)]
mod tests {
    use forge_app::agent::AgentHost;
    use serde_json::json;

    use crate::front::Front;
    use crate::home::Home;
    use crate::library::Library;
    use crate::places;
    use crate::settings::{Place, Settings};
    use crate::theme::UiStyle;

    fn write_dummy_rom(dir: &std::path::Path, sub: &str, name: &str, magic: &[u8]) {
        let folder = dir.join(sub);
        std::fs::create_dir_all(&folder).unwrap();
        let mut bytes = magic.to_vec();
        bytes.resize(64, name.len() as u8);
        bytes.extend_from_slice(name.as_bytes());
        std::fs::write(folder.join(name), bytes).unwrap();
    }

    fn make_front() -> (tempfile::TempDir, Front) {
        make_front_with(false, 0)
    }

    fn make_front_with(android: bool, extra_nes: usize) -> (tempfile::TempDir, Front) {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let roms = tmp.path().join("roms");
        std::fs::create_dir_all(&data).unwrap();
        write_dummy_rom(&roms, "nes", "Super Mario Bros.nes", b"NES\x1a");
        write_dummy_rom(&roms, "nes", "The Legend of Zelda.nes", b"NES\x1a");
        write_dummy_rom(&roms, "nes", "Metroid.nes", b"NES\x1a");
        write_dummy_rom(&roms, "nes", "Contra.nes", b"NES\x1a");
        for i in 0..extra_nes {
            write_dummy_rom(&roms, "nes", &format!("Arcade Classic {i:02}.nes"), b"NES\x1a");
        }
        write_dummy_rom(&roms, "snes", "Super Metroid.sfc", b"SNES");
        write_dummy_rom(&roms, "md", "Sonic the Hedgehog.md", b"SEGA");

        let mut settings = Settings::default();
        settings.online = false;
        settings.add_rom_root(Place::Path(roms));
        let folders = places::folders(&settings, &data);
        let library = Library::open(&data.join("library.sqlite"), &folders).unwrap();
        let home = Home::new(library, vec![], false, None);
        let front = Front::new(home, settings, data, android);
        (tmp, front)
    }

    #[test]
    fn agent_drives_all_inputs_shells_mobile_matrix_and_png() {
        let (tmp, mut front) = make_front();
        let mut host = AgentHost::new(&mut front);

        // 1. Initial layout snapshot sees games, focus, real-estate metrics, and ASCII grid.
        let r = host.handle(&json!({ "cmd": "layout" }));
        assert_eq!(r["ok"]["mode"], "frontend");
        let ascii = r["ok"]["ascii_grid"].as_str().unwrap();
        assert!(ascii.contains("VIEW: frontend"));
        assert!(r["ok"]["real_estate"]["density"]["elements"].as_u64().unwrap() > 0);

        // 2. Gamepad directional navigation returns a geometric FocusDelta.
        let r = host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        assert_eq!(r["ok"]["mode"], "frontend");
        assert!(r["ok"]["focus_delta"]["direction_match"].is_string());

        // 3. Keyboard search ('/' -> type_text -> filter -> Escape).
        let r = host.handle(&json!({ "cmd": "key_press", "key": "/" }));
        assert_eq!(r["ok"]["typing"], true);
        let r = host.handle(&json!({ "cmd": "type_text", "text": "Zelda" }));
        assert_eq!(r["ok"]["typing"], true);
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(snap["ok"]["state"]["extra"]["visible_games"], 1);
        let _ = host.handle(&json!({ "cmd": "key_press", "key": "Escape" }));

        // 4. Gamepad North opens Search + On-Screen Keyboard (OSK).
        let r = host.handle(&json!({ "cmd": "pad_press", "button": "north" }));
        assert_eq!(r["ok"]["osk_open"], true);
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        assert!(snap["ok"]["regions"].as_array().unwrap().iter().any(|reg| reg["kind"] == "osk"));
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        // 5. Mouse click_ref on Settings opens Settings, and all 4 shells inspect cleanly.
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        let settings_ref = snap["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Settings")
            .and_then(|e| e["id"].as_str())
            .expect("Settings button in snapshot")
            .to_owned();
        let r = host.handle(&json!({ "cmd": "click_ref", "ref": settings_ref }));
        assert!(
            r["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str().is_some_and(|v| v.starts_with("setup:")))
        );
        // Close Settings with East.
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        // Verify all 4 desktop UI shells + multi-viewport audit_matrix.
        drop(host);
        for style in UiStyle::ALL {
            front.settings.theme.style = style;
            front.home.set_theme_spec(front.settings.theme.clone());
            let mut style_host = AgentHost::new(&mut front);
            let snap = style_host.handle(&json!({ "cmd": "snapshot" }));
            assert_eq!(snap["ok"]["state"]["shell"], style.key());
            front_style_check(&mut style_host, style);
        }

        let mut host = AgentHost::new(&mut front);
        // 6. Mobile portrait touch swipe + tap_ref + annotated PNG export.
        let r = host.handle(&json!({ "cmd": "resize", "preset": "mobile-portrait", "grid": true }));
        assert_eq!(r["ok"]["state"]["mobile_mode"], true);
        let r = host.handle(&json!({
            "cmd": "swipe",
            "from": [195.0, 600.0],
            "to": [195.0, 260.0],
            "steps": 8
        }));
        assert_eq!(r["ok"]["swipe_gesture"], "vertical");

        let raw_png = tmp.path().join("mobile_raw.png");
        let ann_png = tmp.path().join("mobile_annotated.png");
        let r1 = host.handle(&json!({
            "cmd": "render_png",
            "path": raw_png.to_str().unwrap(),
            "annotate": false
        }));
        let r2 = host.handle(&json!({
            "cmd": "render_png",
            "path": ann_png.to_str().unwrap(),
            "annotate": true
        }));
        assert!(raw_png.exists() && std::fs::metadata(&raw_png).unwrap().len() > 200);
        assert!(ann_png.exists() && std::fs::metadata(&ann_png).unwrap().len() > 200);
        assert_ne!(r1["ok"]["frame_hash"], r2["ok"]["frame_hash"]);
    }

    fn front_style_check(host: &mut AgentHost<'_>, style: UiStyle) {
        // Resize to desktop-720p and run audit_matrix across desktop + handheld + mobile.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
        let r = host.handle(&json!({
            "cmd": "audit_matrix",
            "presets": ["desktop-1080p", "desktop-720p", "handheld-800p", "mobile-portrait"]
        }));
        assert_eq!(
            r["ok"]["matrix"].as_array().unwrap().len(),
            4,
            "matrix failed for style {:?}",
            style
        );
    }

    #[test]
    fn forge01_desktop_mobile_and_all_inputs() {
        let (_tmp, mut front) = make_front();
        front.settings.theme.style = UiStyle::Forge01;
        front.home.set_theme_spec(front.settings.theme.clone());
        front.home.set_layout(crate::home::Layout::List);

        let mut host = AgentHost::new(&mut front);
        let presets = [
            "desktop-1080p",
            "desktop-720p",
            "handheld-800p",
            "mobile-portrait",
            "mobile-landscape",
        ];

        // 1. Zero structural/touch lints across all 5 viewports in FORGE-01 Split Deck.
        let m = host.handle(&json!({ "cmd": "audit_matrix", "presets": presets }));
        for row in m["ok"]["matrix"].as_array().unwrap() {
            assert_eq!(
                row["lints"].as_array().unwrap().len(),
                0,
                "unexpected lints on {}: {:?}",
                row["preset"],
                row["lints"]
            );
        }

        // 2. Gamepad 4-way navigation: Games -> Details (Play -> Versions) -> East; Select opens game_info.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
        let nav = host.handle(&json!({ "cmd": "audit_nav", "probe_directions": true }));
        assert_eq!(nav["ok"]["counts"]["mouse_only"], 0);
        // REG-VAULT quota pill must be hidden when idle (no active scrape).
        let snap_txt = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
        let has_quota = snap_txt["ok"]["texts"]
            .as_array()
            .is_some_and(|arr| arr.iter().any(|t| t["text"] == "REG-VAULT"));
        assert!(!has_quota, "REG-VAULT quota pill should be hidden when idle");

        let r = host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        assert_eq!(r["ok"]["focus_delta"]["after_label"], "Play");
        let r = host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        assert_eq!(r["ok"]["focus_delta"]["after_label"], "Versions");
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        // Select opens the standard title details/options overlay (not view cycling).
        let r_sel = host.handle(&json!({ "cmd": "pad_press", "button": "select" }));
        assert!(
            r_sel["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("game_info")),
            "Select should open game_info overlay: {:?}",
            r_sel["ok"]["screen_stack"]
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        // Gamepad view switching remains reachable via TopBar view switcher (Up -> Up -> Right -> South).
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "up" }));
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "up" }));
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "south" }));
        let after_view = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(after_view["ok"]["state"]["layout"], "showcase");
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        // 3. Keyboard search + filter + Command Palette + OSK.
        let r = host.handle(&json!({ "cmd": "key_press", "key": "/" }));
        assert_eq!(r["ok"]["typing"], true);
        let _ = host.handle(&json!({ "cmd": "type_text", "text": "Zelda" }));
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(snap["ok"]["state"]["extra"]["visible_games"], 1);
        let close_ref = snap["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Close Search")
            .and_then(|e| e["id"].as_str())
            .expect("Close Search button")
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "click_ref", "ref": close_ref }));
        let r = host.handle(&json!({ "cmd": "pad_press", "button": "north" }));
        assert_eq!(r["ok"]["osk_open"], true);
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "north" }));

        // 4. Switch across all 4 FORGE-01 views (Hero, Wall, Table, Split) with 0 lints.
        for label in ["Hero Showcase", "Box Art Grid", "Compact Table", "List & Details"] {
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let id = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == label)
                .and_then(|e| e["id"].as_str())
                .unwrap_or_else(|| panic!("missing view tab {label}"))
                .to_owned();
            let _ = host.handle(&json!({ "cmd": "click_ref", "ref": id }));
            let after = host.handle(&json!({ "cmd": "snapshot" }));
            assert_eq!(
                after["ok"]["lints"].as_array().unwrap().len(),
                0,
                "lints in FORGE-01 {label}: {:?}",
                after["ok"]["lints"]
            );
        }

        // 5. Mobile portrait & landscape touch swipe + tap_ref.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-portrait" }));
        let sw = host.handle(&json!({
            "cmd": "swipe",
            "from": [195.0, 420.0],
            "to": [195.0, 220.0],
            "steps": 6
        }));
        assert_eq!(sw["ok"]["swipe_gesture"], "vertical");
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-landscape" }));
        let ml = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(
            ml["ok"]["lints"].as_array().unwrap().len(),
            0,
            "unexpected DECK mobile-landscape lints: {:?}",
            ml["ok"]["lints"]
        );

        // 6. Mobile Wall view in both portrait and landscape (compact multi-column grid, 0 lints).
        let wall_id = ml["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Box Art Grid")
            .and_then(|e| e["id"].as_str())
            .expect("Box Art Grid button")
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "tap_ref", "ref": wall_id }));
        let wall_m = host.handle(&json!({
            "cmd": "audit_matrix",
            "presets": ["mobile-portrait", "mobile-landscape"]
        }));
        for row in wall_m["ok"]["matrix"].as_array().unwrap() {
            assert_eq!(
                row["lints"].as_array().unwrap().len(),
                0,
                "unexpected mobile Wall lints on {}: {:?}",
                row["preset"],
                row["lints"]
            );
        }
    }

    #[test]
    fn deck_desktop_mobile_and_all_inputs() {
        let (_tmp, mut front) = make_front();
        front.settings.theme.style = UiStyle::Deck;
        front.home.set_theme_spec(front.settings.theme.clone());
        front.home.set_layout(crate::home::Layout::Showcase);

        let mut host = AgentHost::new(&mut front);
        let presets = [
            "desktop-1080p",
            "desktop-720p",
            "handheld-800p",
            "mobile-portrait",
            "mobile-landscape",
        ];

        // 1. All 4 DECK views (Carousel, Hero Banner, Big Grid, Couch List) x all 5 presets = 0 lints.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
        for expected_layout in ["showcase", "compact", "tiles", "list"] {
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            assert_eq!(snap["ok"]["state"]["layout"], expected_layout);
            let mat = host.handle(&json!({ "cmd": "audit_matrix", "presets": presets }));
            for row in mat["ok"]["matrix"].as_array().unwrap() {
                assert_eq!(
                    row["lints"].as_array().unwrap().len(),
                    0,
                    "unexpected DECK {expected_layout} lints on {}: {:?}",
                    row["preset"],
                    row["lints"]
                );
            }
            let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let switch_ref = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Switch View")
                .and_then(|e| e["id"].as_str())
                .expect("Switch View button")
                .to_owned();
            let _ = host.handle(&json!({ "cmd": "click_ref", "ref": switch_ref }));
        }
        // Back on Showcase; DECK uses a single Switch View pill (no separate Hero View toggle).
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(snap["ok"]["state"]["layout"], "showcase");
        let elems = snap["ok"]["elements"].as_array().unwrap();
        assert!(
            !elems.iter().any(|e| e["label"] == "Toggle Hero View"),
            "DECK top bar must use one view-cycling button, not a split Hero View toggle"
        );
        let switch_ref = elems
            .iter()
            .find(|e| e["label"] == "Switch View")
            .and_then(|e| e["id"].as_str())
            .expect("Switch View pill")
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "click_ref", "ref": switch_ref }));
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(snap["ok"]["state"]["layout"], "compact");

        // 2. Idle REG-Vault quota pill must not appear when no scrape is active.
        let snap_txt = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
        let has_quota = snap_txt["ok"]["texts"].as_array().is_some_and(|arr| {
            arr.iter().any(|t| {
                t["text"].as_str().is_some_and(|s| {
                    let lo = s.to_ascii_lowercase();
                    lo.contains("reg-vault") || lo.contains("quota") || lo.contains("/day")
                })
            })
        });
        assert!(!has_quota, "REG-Vault quota indicator must be hidden when idle");

        // 3. Gamepad 4-way navigation audit + TopBar <-> Details <-> Games + L1/R1 + Select/Start/Y.
        let nav = host.handle(&json!({ "cmd": "audit_nav", "probe_directions": true }));
        assert_eq!(nav["ok"]["counts"]["mouse_only"], 0);
        let reversed_count = nav["ok"]["direction_probes"]
            .as_array()
            .map_or(0, |a| a.iter().filter(|p| p["direction_match"] == "reversed").count());
        assert_eq!(reversed_count, 0, "DECK gamepad nav must have no reversed jumps");

        // Up from Games -> Details (Play) -> Up -> TopBar -> Down -> Details -> Down -> Games.
        let r = host.handle(&json!({ "cmd": "pad_press", "button": "up" }));
        assert_eq!(r["ok"]["focus_delta"]["after_label"], "Play");
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "up" }));
        let snap_top = host.handle(&json!({ "cmd": "snapshot" }));
        assert!(
            snap_top["ok"]["state"]["focus_zone"]
                .as_str()
                .is_some_and(|z| z.starts_with("top_bar")),
            "expected top_bar focus zone, got {:?}",
            snap_top["ok"]["state"]["focus_zone"]
        );
        let r = host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
        assert_eq!(r["ok"]["focus_delta"]["after_label"], "Play");
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(snap["ok"]["state"]["focus_zone"], "games");

        // L1/R1 switch system capsules.
        let tab0 = snap["ok"]["state"]["extra"]["active_tab"].as_str().unwrap().to_owned();
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "r1" }));
        let tab1 = host.handle(&json!({ "cmd": "snapshot" }))["ok"]["state"]["extra"]["active_tab"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_ne!(tab0, tab1);
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "l1" }));
        let tab2 = host.handle(&json!({ "cmd": "snapshot" }))["ok"]["state"]["extra"]["active_tab"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(tab0, tab2);

        // Select opens game_info, Start opens start_menu, North opens Search + OSK.
        let r_sel = host.handle(&json!({ "cmd": "pad_press", "button": "select" }));
        assert!(
            r_sel["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("game_info"))
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        let r_start = host.handle(&json!({ "cmd": "pad_press", "button": "start" }));
        assert!(
            r_start["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("start_menu"))
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        let r_osk = host.handle(&json!({ "cmd": "pad_press", "button": "north" }));
        assert_eq!(r_osk["ok"]["osk_open"], true);
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        // 4. Keyboard input: '/' search -> type_text -> filter -> Escape.
        let r = host.handle(&json!({ "cmd": "key_press", "key": "/" }));
        assert_eq!(r["ok"]["typing"], true);
        let _ = host.handle(&json!({ "cmd": "type_text", "text": "Zelda" }));
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(snap["ok"]["state"]["extra"]["visible_games"], 1);
        let _ = host.handle(&json!({ "cmd": "key_press", "key": "Escape" }));

        // 5. Mouse input: right_click context menu + scroll + click Settings (0 lints across all 5 presets).
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        let card = snap["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["group"] == "game")
            .expect("game card in DECK");
        let rect = card["rect"].as_array().unwrap();
        let cx = rect[0].as_f64().unwrap() + rect[2].as_f64().unwrap() * 0.5;
        let cy = rect[1].as_f64().unwrap() + rect[3].as_f64().unwrap() * 0.5;
        let rc = host.handle(&json!({ "cmd": "right_click", "x": cx, "y": cy }));
        assert!(
            rc["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("context_menu"))
        );
        let _ = host.handle(&json!({ "cmd": "key_press", "key": "Escape" }));
        let _ = host.handle(&json!({ "cmd": "scroll", "x": cx, "y": cy, "by": -2.0 }));

        let settings_ref = snap["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Settings")
            .and_then(|e| e["id"].as_str())
            .expect("Settings button")
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "click_ref", "ref": settings_ref }));
        let set_mat = host.handle(&json!({ "cmd": "audit_matrix", "presets": presets }));
        for row in set_mat["ok"]["matrix"].as_array().unwrap() {
            assert_eq!(
                row["lints"].as_array().unwrap().len(),
                0,
                "unexpected DECK Settings lints on {}: {:?}",
                row["preset"],
                row["lints"]
            );
        }
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        // 6. Touch input on mobile-portrait and mobile-landscape: swipe, drag, and Systems touch sheet.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-portrait" }));
        let sw_h = host.handle(&json!({
            "cmd": "swipe",
            "from": [320.0, 620.0],
            "to": [70.0, 620.0],
            "steps": 6
        }));
        assert_eq!(sw_h["ok"]["swipe_gesture"], "horizontal");
        let sw_v = host.handle(&json!({
            "cmd": "swipe",
            "from": [195.0, 620.0],
            "to": [195.0, 320.0],
            "steps": 6
        }));
        assert_eq!(sw_v["ok"]["swipe_gesture"], "vertical");
        let mob = host.handle(&json!({ "cmd": "snapshot" }));
        let sys_ref = mob["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Systems")
            .and_then(|e| e["id"].as_str())
            .expect("Mobile Systems dock button")
            .to_owned();
        let tap = host.handle(&json!({ "cmd": "tap_ref", "ref": sys_ref }));
        assert!(
            tap["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("systems_sheet"))
        );
        let sheet_snap = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(
            sheet_snap["ok"]["lints"].as_array().unwrap().len(),
            0,
            "unexpected FOLIO mobile Systems sheet lints: {:?}",
            sheet_snap["ok"]["lints"]
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-landscape" }));
        let ml = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(
            ml["ok"]["lints"].as_array().unwrap().len(),
            0,
            "unexpected DECK mobile-landscape lints: {:?}",
            ml["ok"]["lints"]
        );
    }

    #[test]
    fn folio_desktop_mobile_and_all_inputs() {
        let (_tmp, mut front) = make_front();
        front.settings.theme.style = UiStyle::Folio;
        front.settings.theme.mode = None;
        front.home.set_theme_spec(front.settings.theme.clone());
        front.home.set_layout(crate::home::Layout::Showcase);

        let mut host = AgentHost::new(&mut front);
        let presets = [
            "desktop-1080p",
            "desktop-720p",
            "handheld-800p",
            "mobile-portrait",
            "mobile-landscape",
        ];

        // 1. All 4 FOLIO views (Gallery, Hero Showcase, Index & Dossier, Table) x all 5 presets
        //    in BOTH Dark (Gallery Charcoal Ink) and Light (Warm Archival Paper) = 0 lints.
        let view_labels = [
            ("showcase", "Hero Showcase"),
            ("tiles", "Box Art Grid"),
            ("list", "List & Details"),
            ("compact", "Compact Table"),
        ];
        for (dark_flag, expected_mode) in [(true, "dark"), (false, "light")] {
            for (expected_layout, tab_label) in view_labels {
                let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
                let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": dark_flag }));
                let snap = host.handle(&json!({ "cmd": "snapshot" }));
                let tab_ref = snap["ok"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|e| e["label"] == tab_label)
                    .and_then(|e| e["id"].as_str())
                    .unwrap_or_else(|| panic!("missing FOLIO view tab {tab_label}"))
                    .to_owned();
                let _ = host.handle(&json!({ "cmd": "click_ref", "ref": tab_ref }));

                for preset in presets {
                    let _ = host.handle(&json!({ "cmd": "resize", "preset": preset }));
                    let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": dark_flag }));
                    let s = host.handle(&json!({ "cmd": "snapshot" }));
                    assert_eq!(s["ok"]["state"]["layout"], expected_layout);
                    assert_eq!(s["ok"]["state"]["extra"]["theme_mode"], expected_mode);
                    assert_eq!(
                        s["ok"]["lints"].as_array().unwrap().len(),
                        0,
                        "unexpected FOLIO {expected_layout} ({expected_mode}) lints on {preset}: {:?}",
                        s["ok"]["lints"]
                    );
                }
            }
        }

        // Return to Gallery + Spotlight in 1080p dark mode.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
        let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": true }));
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        let gal_ref = snap["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Hero Showcase")
            .and_then(|e| e["id"].as_str())
            .expect("Gallery view tab")
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "click_ref", "ref": gal_ref }));

        // 2. Idle REG-Vault quota & clean product copy check (Gallery + Hero + Start Menu):
        //    no idle REG-Vault quota, no mockup-note labels, and primary launch says "Play".
        let forbidden = [
            "reg-vault",
            "quota",
            "/day",
            "hero showcase",
            "index & dossier",
            "exhibition filmstrip",
            "curated collection shelf",
            "hero + logo",
            "hero exhibition",
            "exhibition placard",
            "emuforge archive",
            "continue",
        ];
        for view_tab in ["Hero Showcase", "Box Art Grid"] {
            let s0 = host.handle(&json!({ "cmd": "snapshot" }));
            let tref = s0["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == view_tab)
                .and_then(|e| e["id"].as_str())
                .unwrap()
                .to_owned();
            let _ = host.handle(&json!({ "cmd": "click_ref", "ref": tref }));
            let snap_txt = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            for t in snap_txt["ok"]["texts"].as_array().unwrap() {
                if let Some(s) = t["text"].as_str() {
                    let lo = s.to_ascii_lowercase();
                    for bad in forbidden {
                        assert!(
                            !lo.contains(bad),
                            "FOLIO {view_tab} rendered forbidden mockup/quota copy '{s}' (matched '{bad}')"
                        );
                    }
                }
            }
        }
        // Verify Hero view Start Menu renders cleanly with 0 lints in BOTH dark & light modes,
        // displays "Hero" (not "Box Art Grid"), and hides idle REG-Vault quota.
        for dark_flag in [true, false] {
            let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": dark_flag }));
            let _ = host.handle(&json!({ "cmd": "pad_press", "button": "start" }));
            let sm = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            assert_eq!(
                sm["ok"]["lints"].as_array().unwrap().len(),
                0,
                "unexpected FOLIO Hero Start Menu lints dark={dark_flag}: {:?}",
                sm["ok"]["lints"]
            );
            let menu_texts: Vec<&str> = sm["ok"]["texts"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|t| t["text"].as_str())
                .collect();
            assert!(
                menu_texts.contains(&"Hero"),
                "Start Menu Switch View must show 'Hero': {menu_texts:?}"
            );
            assert!(
                !menu_texts.iter().any(|s| s.to_ascii_lowercase().contains("reg-vault")),
                "Start Menu must not show idle REG-Vault quota: {menu_texts:?}"
            );
            let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));
        }
        // Return to Gallery 1080p dark for nav checks.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
        let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": true }));
        let s_back = host.handle(&json!({ "cmd": "snapshot" }));
        let gal_back = s_back["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Hero Showcase")
            .and_then(|e| e["id"].as_str())
            .unwrap()
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "click_ref", "ref": gal_back }));

        // 3. Gamepad 4-way nav: audit_nav (0 mouse_only, 0 reversed), Atelier Rail collapse/expand,
        //    Atelier Rail <-> TopBar <-> Details <-> Games, L1/R1, Select, Start, North, West.
        let nav = host.handle(&json!({ "cmd": "audit_nav", "probe_directions": true }));
        assert_eq!(nav["ok"]["counts"]["mouse_only"], 0);
        let reversed = nav["ok"]["direction_probes"]
            .as_array()
            .map_or(0, |a| a.iter().filter(|p| p["direction_match"] == "reversed").count());
        assert_eq!(reversed, 0, "FOLIO gamepad nav must have no reversed jumps");

        // Games -> Left -> Atelier Rail -> Up -> Collapse Rail -> South -> Expand Rail -> Right -> TopBar -> Down -> Details -> Down -> Games.
        let r_left = host.handle(&json!({ "cmd": "pad_press", "button": "left" }));
        assert_eq!(r_left["ok"]["focus_delta"]["direction_match"], "aligned");
        let r_up = host.handle(&json!({ "cmd": "pad_press", "button": "up" }));
        assert_eq!(r_up["ok"]["focus_delta"]["after_label"], "Collapse Rail");
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "south" }));
        let collapsed = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(collapsed["ok"]["lints"].as_array().unwrap().len(), 0);
        assert!(
            collapsed["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["label"] == "Expand Rail")
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "south" }));
        let r_right = host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        assert_eq!(r_right["ok"]["focus_delta"]["direction_match"], "aligned");
        let r_dn1 = host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
        assert_eq!(r_dn1["ok"]["focus_delta"]["after_label"], "Play");
        let r_det_r = host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        assert_eq!(r_det_r["ok"]["focus_delta"]["after_label"], "Favorite");
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
        assert_eq!(
            host.handle(&json!({ "cmd": "snapshot" }))["ok"]["state"]["focus_zone"],
            "games"
        );

        // L1/R1 switch tabs, Select opens game_info, Start opens start_menu, North opens Search + OSK.
        let tab0 = host.handle(&json!({ "cmd": "snapshot" }))["ok"]["state"]["extra"]["active_tab"]
            .as_str()
            .unwrap()
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "r1" }));
        let tab1 = host.handle(&json!({ "cmd": "snapshot" }))["ok"]["state"]["extra"]["active_tab"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_ne!(tab0, tab1);
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "l1" }));

        let r_sel = host.handle(&json!({ "cmd": "pad_press", "button": "select" }));
        assert!(
            r_sel["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("game_info"))
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        let r_start = host.handle(&json!({ "cmd": "pad_press", "button": "start" }));
        assert!(
            r_start["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("start_menu"))
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        let r_osk = host.handle(&json!({ "cmd": "pad_press", "button": "north" }));
        assert_eq!(r_osk["ok"]["osk_open"], true);
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "north" }));

        // 4. Keyboard input: '/' -> type_text -> 0 search lints -> Escape closes cleanly.
        let r_k = host.handle(&json!({ "cmd": "key_press", "key": "/" }));
        assert_eq!(r_k["ok"]["typing"], true);
        let _ = host.handle(&json!({ "cmd": "type_text", "text": "Zelda" }));
        let sq = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(sq["ok"]["state"]["extra"]["visible_games"], 1);
        assert_eq!(sq["ok"]["lints"].as_array().unwrap().len(), 0);
        let _ = host.handle(&json!({ "cmd": "key_press", "key": "Escape" }));
        let sq_done = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(sq_done["ok"]["state"]["extra"]["search_query"], "");

        // 5. Mouse input: right_click -> context_menu, scroll, and click Settings (Dark + Light, 0 lints).
        let card = sq_done["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["group"] == "game")
            .expect("FOLIO game card");
        let rect = card["rect"].as_array().unwrap();
        let cx = rect[0].as_f64().unwrap() + rect[2].as_f64().unwrap() * 0.5;
        let cy = rect[1].as_f64().unwrap() + rect[3].as_f64().unwrap() * 0.5;
        let rc = host.handle(&json!({ "cmd": "right_click", "x": cx, "y": cy }));
        assert!(
            rc["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("context_menu"))
        );
        let _ = host.handle(&json!({ "cmd": "key_press", "key": "Escape" }));
        let _ = host.handle(&json!({ "cmd": "scroll", "x": cx, "y": cy, "by": 80.0 }));

        let set_ref = sq_done["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Settings")
            .and_then(|e| e["id"].as_str())
            .expect("FOLIO Settings button")
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "click_ref", "ref": set_ref }));
        for dark_flag in [true, false] {
            for preset in presets {
                let _ = host.handle(&json!({ "cmd": "resize", "preset": preset }));
                let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": dark_flag }));
                let s = host.handle(&json!({ "cmd": "snapshot" }));
                assert_eq!(
                    s["ok"]["lints"].as_array().unwrap().len(),
                    0,
                    "unexpected FOLIO Settings lints on {preset} dark={dark_flag}: {:?}",
                    s["ok"]["lints"]
                );
            }
        }
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        // 6. Touch input on mobile-portrait & mobile-landscape: swipe + Systems sheet tap_ref.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-portrait" }));
        let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": false }));
        let sw_v = host.handle(&json!({
            "cmd": "swipe",
            "from": [195.0, 560.0],
            "to": [195.0, 260.0],
            "steps": 6
        }));
        assert_eq!(sw_v["ok"]["swipe_gesture"], "vertical");
        let mob = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(mob["ok"]["lints"].as_array().unwrap().len(), 0);
        let sys_ref = mob["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Systems")
            .and_then(|e| e["id"].as_str())
            .expect("FOLIO mobile Systems button")
            .to_owned();
        let tap = host.handle(&json!({ "cmd": "tap_ref", "ref": sys_ref }));
        assert!(
            tap["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("systems_sheet"))
        );
        let sheet_snap = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(
            sheet_snap["ok"]["lints"].as_array().unwrap().len(),
            0,
            "unexpected FOLIO mobile Systems sheet lints: {:?}",
            sheet_snap["ok"]["lints"]
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-landscape" }));
        let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": false }));
        let ml = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(
            ml["ok"]["lints"].as_array().unwrap().len(),
            0,
            "unexpected FOLIO mobile-landscape light lints: {:?}",
            ml["ok"]["lints"]
        );
    }

    #[test]
    fn kart_desktop_mobile_and_all_inputs() {
        let (_tmp, mut front) = make_front();
        front.settings.theme.style = UiStyle::Kart;
        front.settings.theme.mode = None;
        front.home.set_theme_spec(front.settings.theme.clone());
        front.home.set_layout(crate::home::Layout::Tiles);

        let mut host = AgentHost::new(&mut front);
        let presets = [
            "desktop-1080p",
            "desktop-720p",
            "handheld-800p",
            "mobile-portrait",
            "mobile-landscape",
        ];

        // 1. All 4 KART collector views (Rack, Marquee, Spines, Catalog) x all 5 presets
        //    in BOTH Dark (Charcoal-Walnut Arcade) and Light (1990 Famicom ABS Ivory) = 0 lints.
        let view_labels = [
            ("tiles", "Box Art Grid"),
            ("showcase", "Hero Showcase"),
            ("list", "List & Details"),
            ("compact", "Compact Table"),
        ];
        for (dark_flag, expected_mode) in [(true, "dark"), (false, "light")] {
            for (expected_layout, tab_label) in view_labels {
                let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
                let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": dark_flag }));
                let snap = host.handle(&json!({ "cmd": "snapshot" }));
                let tab_ref = snap["ok"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|e| e["label"] == tab_label)
                    .and_then(|e| e["id"].as_str())
                    .unwrap_or_else(|| panic!("missing KART view tab {tab_label}"))
                    .to_owned();
                let _ = host.handle(&json!({ "cmd": "click_ref", "ref": tab_ref }));

                for preset in presets {
                    let _ = host.handle(&json!({ "cmd": "resize", "preset": preset }));
                    let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": dark_flag }));
                    let s = host.handle(&json!({ "cmd": "snapshot" }));
                    assert_eq!(s["ok"]["state"]["layout"], expected_layout);
                    assert_eq!(s["ok"]["state"]["extra"]["theme_mode"], expected_mode);
                    assert_eq!(
                        s["ok"]["lints"].as_array().unwrap().len(),
                        0,
                        "unexpected KART {expected_layout} ({expected_mode}) lints on {preset}: {:?}",
                        s["ok"]["lints"]
                    );
                }
            }
        }

        // Return to Rack in 1080p dark mode.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
        let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": true }));
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        let rack_ref = snap["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Box Art Grid")
            .and_then(|e| e["id"].as_str())
            .expect("KART Rack view tab")
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "click_ref", "ref": rack_ref }));

        // 2. Clean product copy check: no idle REG-Vault quota, no mockup copy, primary CTA is Play.
        let forbidden = [
            "reg-vault",
            "quota",
            "/day",
            "15khz",
            "pvm-20m4u",
            "0.0% cpu",
            "collector vault",
            "steamgriddb hero",
            "insert & play",
            "shelf 01",
        ];
        for view_tab in ["Box Art Grid", "Hero Showcase", "List & Details", "Compact Table"] {
            let s0 = host.handle(&json!({ "cmd": "snapshot" }));
            let tref = s0["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == view_tab)
                .and_then(|e| e["id"].as_str())
                .unwrap()
                .to_owned();
            let _ = host.handle(&json!({ "cmd": "click_ref", "ref": tref }));
            let snap_txt = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            for t in snap_txt["ok"]["texts"].as_array().unwrap() {
                if let Some(s) = t["text"].as_str() {
                    let lo = s.to_ascii_lowercase();
                    for bad in forbidden {
                        assert!(
                            !lo.contains(bad),
                            "KART {view_tab} rendered forbidden mockup/quota copy '{s}' (matched '{bad}')"
                        );
                    }
                }
            }
            // Also verify audit_nav across all 4 desktop views: 0 mouse_only, 0 reversed.
            let nav = host.handle(&json!({ "cmd": "audit_nav", "probe_directions": true }));
            assert_eq!(nav["ok"]["counts"]["mouse_only"], 0, "KART {view_tab} mouse_only controls");
            let reversed = nav["ok"]["direction_probes"]
                .as_array()
                .map_or(0, |a| a.iter().filter(|p| p["direction_match"] == "reversed").count());
            assert_eq!(reversed, 0, "KART {view_tab} must have no reversed jumps");
        }

        // Return to Rack for Start Menu, 4-way walk, and all-input checks.
        let s_back = host.handle(&json!({ "cmd": "snapshot" }));
        let rack_back = s_back["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Box Art Grid")
            .and_then(|e| e["id"].as_str())
            .unwrap()
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "click_ref", "ref": rack_back }));

        // Start Menu renders cleanly in Dark & Light with "Rack" label and no idle quota.
        for dark_flag in [true, false] {
            let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": dark_flag }));
            let _ = host.handle(&json!({ "cmd": "pad_press", "button": "start" }));
            let sm = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            assert_eq!(
                sm["ok"]["lints"].as_array().unwrap().len(),
                0,
                "unexpected KART Start Menu lints dark={dark_flag}: {:?}",
                sm["ok"]["lints"]
            );
            let menu_texts: Vec<&str> = sm["ok"]["texts"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|t| t["text"].as_str())
                .collect();
            assert!(
                menu_texts.contains(&"Rack"),
                "KART Start Menu Switch View must show 'Rack': {menu_texts:?}"
            );
            assert!(
                !menu_texts.iter().any(|s| s.to_ascii_lowercase().contains("reg-vault")),
                "KART Start Menu must not show idle REG-Vault quota: {menu_texts:?}"
            );
            let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));
        }

        // 3. Gamepad 4-way nav: Rack -> TopBar -> Rack -> PVM Bay -> Manual tools -> Console Deck -> Rack.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
        let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": true }));
        let r_up = host.handle(&json!({ "cmd": "pad_press", "button": "up" }));
        assert_eq!(r_up["ok"]["focus_delta"]["after_label"], "Box Art Grid");
        let r_tb_r = host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        assert_eq!(r_tb_r["ok"]["focus_delta"]["after_label"], "Hero Showcase");
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
        assert_eq!(
            host.handle(&json!({ "cmd": "snapshot" }))["ok"]["state"]["focus_zone"],
            "games"
        );
        // Step right across shelf items until reaching PVM Bay Play.
        let mut reached_play = false;
        for _ in 0..6 {
            let r = host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
            if r["ok"]["focus_delta"]["after_label"] == "Play" {
                reached_play = true;
                break;
            }
        }
        assert!(reached_play, "KART Rack right nav must enter PVM Bay Play button");
        let r_pvm_dn = host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
        assert_eq!(r_pvm_dn["ok"]["focus_delta"]["after_label"], "Scrape Metadata");
        let r_deck = host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
        assert_eq!(
            host.handle(&json!({ "cmd": "snapshot" }))["ok"]["state"]["focus_zone"],
            "sidebar"
        );
        let _ = r_deck;
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "up" }));
        assert_eq!(
            host.handle(&json!({ "cmd": "snapshot" }))["ok"]["state"]["focus_zone"],
            "games"
        );

        // L1/R1 console switching, Select -> game_info, North -> OSK (0 lints).
        let tab0 = host.handle(&json!({ "cmd": "snapshot" }))["ok"]["state"]["extra"]["active_tab"]
            .as_str()
            .unwrap()
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "r1" }));
        let tab1 = host.handle(&json!({ "cmd": "snapshot" }))["ok"]["state"]["extra"]["active_tab"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_ne!(tab0, tab1);
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "l1" }));

        let r_sel = host.handle(&json!({ "cmd": "pad_press", "button": "select" }));
        assert!(
            r_sel["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("game_info"))
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        let r_osk = host.handle(&json!({ "cmd": "pad_press", "button": "north" }));
        assert_eq!(r_osk["ok"]["osk_open"], true);
        assert_eq!(
            r_osk["ok"]["lints"].as_array().unwrap().len(),
            0,
            "unexpected KART OSK lints: {:?}",
            r_osk["ok"]["lints"]
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "north" }));

        // 4. Keyboard input: '/' -> type_text -> 0 lints -> Escape closes cleanly.
        let r_k = host.handle(&json!({ "cmd": "key_press", "key": "/" }));
        assert_eq!(r_k["ok"]["typing"], true);
        let _ = host.handle(&json!({ "cmd": "type_text", "text": "Zelda" }));
        let sq = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(sq["ok"]["state"]["extra"]["visible_games"], 1);
        assert_eq!(sq["ok"]["lints"].as_array().unwrap().len(), 0);
        let _ = host.handle(&json!({ "cmd": "key_press", "key": "Escape" }));
        let sq_done = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(sq_done["ok"]["state"]["extra"]["search_query"], "");

        // 5. Mouse input: right_click -> context_menu, scroll, and Settings (Dark + Light, 0 lints).
        let card = sq_done["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["group"] == "game")
            .expect("KART game cartridge");
        let rect = card["rect"].as_array().unwrap();
        let cx = rect[0].as_f64().unwrap() + rect[2].as_f64().unwrap() * 0.5;
        let cy = rect[1].as_f64().unwrap() + rect[3].as_f64().unwrap() * 0.5;
        let rc = host.handle(&json!({ "cmd": "right_click", "x": cx, "y": cy }));
        assert!(
            rc["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("context_menu"))
        );
        let _ = host.handle(&json!({ "cmd": "key_press", "key": "Escape" }));
        let _ = host.handle(&json!({ "cmd": "scroll", "x": cx, "y": cy, "by": 80.0 }));

        let set_ref = sq_done["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Settings")
            .and_then(|e| e["id"].as_str())
            .expect("KART Settings button")
            .to_owned();
        let _ = host.handle(&json!({ "cmd": "click_ref", "ref": set_ref }));
        for dark_flag in [true, false] {
            for preset in presets {
                let _ = host.handle(&json!({ "cmd": "resize", "preset": preset }));
                let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": dark_flag }));
                let s = host.handle(&json!({ "cmd": "snapshot" }));
                assert_eq!(
                    s["ok"]["lints"].as_array().unwrap().len(),
                    0,
                    "unexpected KART Settings lints on {preset} dark={dark_flag}: {:?}",
                    s["ok"]["lints"]
                );
            }
        }
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));

        // 6. Touch input on mobile-portrait & mobile-landscape: swipe + Systems sheet + audit_nav.
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-portrait" }));
        let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": false }));
        let nav_mp = host.handle(&json!({ "cmd": "audit_nav", "probe_directions": true }));
        assert_eq!(nav_mp["ok"]["counts"]["mouse_only"], 0);
        let sw_v = host.handle(&json!({
            "cmd": "swipe",
            "from": [195.0, 560.0],
            "to": [195.0, 260.0],
            "steps": 6
        }));
        assert_eq!(sw_v["ok"]["swipe_gesture"], "vertical");
        let mob = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(mob["ok"]["lints"].as_array().unwrap().len(), 0);
        let sys_ref = mob["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["label"] == "Systems")
            .and_then(|e| e["id"].as_str())
            .expect("KART mobile Systems button")
            .to_owned();
        let tap = host.handle(&json!({ "cmd": "tap_ref", "ref": sys_ref }));
        assert!(
            tap["ok"]["screen_stack"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s.as_str() == Some("systems_sheet"))
        );
        let sheet_snap = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(
            sheet_snap["ok"]["lints"].as_array().unwrap().len(),
            0,
            "unexpected KART mobile Systems sheet lints: {:?}",
            sheet_snap["ok"]["lints"]
        );
        let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));
        let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-landscape" }));
        let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": false }));
        let ml = host.handle(&json!({ "cmd": "snapshot" }));
        assert_eq!(
            ml["ok"]["lints"].as_array().unwrap().len(),
            0,
            "unexpected KART mobile-landscape light lints: {:?}",
            ml["ok"]["lints"]
        );
        let nav_ml = host.handle(&json!({ "cmd": "audit_nav", "probe_directions": true }));
        assert_eq!(nav_ml["ok"]["counts"]["mouse_only"], 0);
    }

    #[test]
    fn forge01_placeholder_list_scroll_clips_cleanly_under_header() {
        let (_tmp, mut front) = make_front_with(false, 12);
        front.settings.theme.style = UiStyle::Forge01;
        front.home.set_theme_spec(front.settings.theme.clone());
        front.home.layout = crate::home::Layout::List;
        for preset in ["desktop-1080p", "mobile-portrait"] {
            front.home.top = 1.45;
            let mut host = AgentHost::new(&mut front);
            let _ = host.handle(&json!({ "cmd": "resize", "preset": preset }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            assert_eq!(
                snap["ok"]["lints"].as_array().unwrap().len(),
                0,
                "unexpected FORGE-01 placeholder list scroll lints on {preset}: {:?}",
                snap["ok"]["lints"]
            );
        }
    }

    #[test]
    fn mobile_bottom_row_horizontal_touch_scroll_works_across_shells() {
        let cases = [
            (UiStyle::Folio, crate::home::Layout::Tiles, "FOLIO Hero bottom row"),
            (UiStyle::Forge01, crate::home::Layout::Showcase, "FORGE-01 Hero bottom strip"),
            (UiStyle::Deck, crate::home::Layout::Showcase, "DECK carousel"),
            (UiStyle::Kart, crate::home::Layout::Showcase, "KART marquee"),
        ];
        for (style, layout, label) in cases {
            let (_tmp, mut front) = make_front_with(false, 10);
            front.settings.theme.style = style;
            front.home.set_theme_spec(front.settings.theme.clone());
            front.home.layout = layout;
            {
                let mut host = AgentHost::new(&mut front);
                let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-portrait" }));
                let snap = host.handle(&json!({ "cmd": "snapshot" }));
                assert_eq!(
                    snap["ok"]["lints"].as_array().unwrap().len(),
                    0,
                    "unexpected initial lints on {label}: {:?}",
                    snap["ok"]["lints"]
                );
            }
            let strip = front.home.mobile_carousel_rect;
            assert!(
                strip.w > 80.0 && strip.h > 40.0,
                "{label} should record mobile_carousel_rect, got {strip:?}"
            );
            let y = strip.y + strip.h * 0.5;
            let from_x = strip.x + strip.w * 0.85;
            let to_x = strip.x + strip.w * 0.15;
            {
                let mut host = AgentHost::new(&mut front);
                let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-portrait" }));
                let sw = host.handle(&json!({
                    "cmd": "swipe",
                    "from": [from_x, y],
                    "to": [to_x, y],
                    "steps": 6
                }));
                assert_eq!(sw["ok"]["swipe_gesture"], "horizontal", "{label} swipe axis");
                let after = host.handle(&json!({ "cmd": "snapshot" }));
                assert_eq!(
                    after["ok"]["lints"].as_array().unwrap().len(),
                    0,
                    "unexpected post-swipe lints on {label}: {:?}",
                    after["ok"]["lints"]
                );
            }
            assert!(
                front.home.top > 0.1,
                "{label} should scroll horizontally on touch drag, top={}",
                front.home.top
            );
        }
    }

    #[test]
    fn mobile_bundled_hides_cores_and_settings_exposes_metadata_scan() {
        use crate::setup::Category;

        assert!(!Category::visible(true).contains(&Category::Cores));
        assert!(Category::visible(false).contains(&Category::Cores));

        // Bundled mobile platform (Android/iOS): no Cores category in any shell's Settings.
        for style in UiStyle::ALL {
            let (_tmp, mut front) = make_front_with(true, 4);
            front.settings.theme.style = style;
            front.home.set_theme_spec(front.settings.theme.clone());
            let mut host = AgentHost::new(&mut front);
            let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-portrait" }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let set_ref = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Settings")
                .and_then(|e| e["id"].as_str())
                .expect("Settings button")
                .to_owned();
            let _ = host.handle(&json!({ "cmd": "tap_ref", "ref": set_ref }));
            let set_snap = host.handle(&json!({ "cmd": "snapshot" }));
            let has_cores = set_snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["label"] == "Cores");
            assert!(!has_cores, "bundled mobile Settings should hide Cores on {style:?}");
            assert_eq!(
                set_snap["ok"]["lints"].as_array().unwrap().len(),
                0,
                "unexpected mobile bundled Settings lints on {style:?}: {:?}",
                set_snap["ok"]["lints"]
            );
        }

        // Desktop (including desktop Mobile Mode preview): Cores stays visible, and
        // Library, per-system folder page, and Metadata all expose Scan Missing Metadata.
        let (_tmp, mut front) = make_front_with(false, 2);
        {
            let mut host = AgentHost::new(&mut front);
            let _ = host.handle(&json!({ "cmd": "resize", "preset": "mobile-portrait" }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let set_ref = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Settings")
                .and_then(|e| e["id"].as_str())
                .expect("Settings button")
                .to_owned();
            let _ = host.handle(&json!({ "cmd": "tap_ref", "ref": set_ref }));
            let mobile_desktop_snap = host.handle(&json!({ "cmd": "snapshot" }));
            assert!(
                mobile_desktop_snap["ok"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["label"] == "Cores"),
                "desktop Mobile Mode preview should keep Cores visible"
            );

            // Check Settings -> Library has Scan Missing Title Metadata on both mobile and desktop.
            let lib_ref = mobile_desktop_snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Library")
                .and_then(|e| e["id"].as_str())
                .expect("Library category")
                .to_owned();
            let _ = host.handle(&json!({ "cmd": "tap_ref", "ref": lib_ref }));
            let lib_mobile = host.handle(&json!({ "cmd": "snapshot" }));
            assert!(
                lib_mobile["ok"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["label"] == "Scan Missing Title Metadata"),
                "mobile Settings -> Library should expose Scan Missing Title Metadata"
            );
            assert_eq!(lib_mobile["ok"]["lints"].as_array().unwrap().len(), 0);

            // Drill into NES folder page and verify per-system scan row (scroll if needed).
            let find_nes = |snap: &serde_json::Value| {
                snap["ok"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|e| e["label"] == "NES / Famicom")
                    .and_then(|e| e["id"].as_str())
                    .map(str::to_owned)
            };
            let nes_ref = match find_nes(&lib_mobile) {
                Some(id) => id,
                None => {
                    let _ = host.handle(&json!({
                        "cmd": "swipe",
                        "from": [195, 680],
                        "to": [195, 320]
                    }));
                    let scrolled = host.handle(&json!({ "cmd": "snapshot" }));
                    find_nes(&scrolled).expect("NES library row")
                }
            };
            let _ = host.handle(&json!({ "cmd": "tap_ref", "ref": nes_ref }));
            let nes_snap = host.handle(&json!({ "cmd": "snapshot" }));
            assert!(
                nes_snap["ok"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["label"] == "Scan Missing NES Metadata"),
                "Settings -> Library -> NES should expose Scan Missing NES Metadata"
            );
            assert_eq!(nes_snap["ok"]["lints"].as_array().unwrap().len(), 0);

            // Return from NES folder subpage and check Settings -> Metadata on both desktop and mobile (Dark & Light).
            let _ = host.handle(&json!({ "cmd": "pad_press", "button": "east" }));
            let _ = host.handle(&json!({ "cmd": "resize", "preset": "desktop-1080p" }));
            let desk_snap = host.handle(&json!({ "cmd": "snapshot" }));
            let meta_ref = desk_snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Metadata")
                .and_then(|e| e["id"].as_str())
                .expect("Metadata category")
                .to_owned();
            let _ = host.handle(&json!({ "cmd": "click_ref", "ref": meta_ref }));
            for dark_flag in [true, false] {
                for preset in ["desktop-1080p", "mobile-portrait"] {
                    let _ = host.handle(&json!({ "cmd": "resize", "preset": preset }));
                    let _ = host.handle(&json!({ "cmd": "resize", "dark_mode": dark_flag }));
                    let meta_snap = host.handle(&json!({ "cmd": "snapshot" }));
                    assert!(
                        meta_snap["ok"]["elements"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|e| e["label"] == "Scan Missing Title Metadata"),
                        "Settings -> Metadata ({preset} dark={dark_flag}) should expose Scan Missing Title Metadata"
                    );
                    assert_eq!(
                        meta_snap["ok"]["lints"].as_array().unwrap().len(),
                        0,
                        "unexpected Metadata lints on {preset} dark={dark_flag}: {:?}",
                        meta_snap["ok"]["lints"]
                    );
                }
            }
        }
    }

    #[test]
    fn gpu_home_touch_fling_coasts_and_catches_on_touch_down() {
        use forge_app::shell::View;

        let (_tmp, mut front) = make_front_with(false, 24);
        front.home.mobile_mode = true;
        front.home.gpu_accelerated = true;
        front.home.layout = crate::home::Layout::List;
        front.home.games_max_top = 20.0;
        front.home.scroll_step_px = 64.0;
        front.home.mobile_tab_strip = crate::draw::Rect::new(0.0, 0.0, 390.0, 48.0);
        // Simulate a fast upward swipe on the list (positive scroll delta advances down the list).
        front.home.touch_down();
        for _ in 0..4 {
            let _ = View::scroll(&mut front.home, 36.0);
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        let at_release = front.home.top;
        View::scroll_end(&mut front.home);
        assert!(front.home.games_over.is_animating(), "fast drag should enter fling coast");
        for _ in 0..12 {
            std::thread::sleep(std::time::Duration::from_millis(12));
            let _ = View::woken(&mut front.home);
        }
        let after_coast = front.home.top;
        assert!(
            after_coast > at_release + 0.5,
            "fling should coast list forward: at_release={at_release}, after_coast={after_coast}"
        );
        // Touching down immediately stops the coasting motion.
        front.home.touch_down();
        assert!(!front.home.games_over.is_animating(), "touch_down should catch fling");
    }

    /// The sizes that every button has to be seen at: phones either way up, and small windows.
    const SMALL: [(u32, u32, bool); 6] = [
        (360, 740, true),
        (844, 390, true),
        (560, 600, false),
        (720, 560, false),
        (960, 600, false),
        (1280, 720, false),
    ];

    /// The places of the buttons with these labels: each is there, on the screen and not over
    /// another.
    fn assert_buttons(host: &mut AgentHost<'_>, size: (u32, u32, bool), want: &[&str], on: &str) {
        let snap = host.handle(&json!({ "cmd": "snapshot" }));
        let elements = snap["ok"]["elements"].as_array().unwrap();
        let places: Vec<(&str, Vec<f64>)> = want
            .iter()
            .map(|label| {
                let found = elements.iter().find(|e| e["label"] == *label);
                let found = found.unwrap_or_else(|| {
                    let there: Vec<_> = elements.iter().map(|e| &e["label"]).collect();
                    panic!("{on} {size:?}: no {label} in {there:?}")
                });
                let rect = found["rect"].as_array().unwrap();
                (*label, rect.iter().map(|v| v.as_f64().unwrap()).collect())
            })
            .collect();
        for (i, (label, a)) in places.iter().enumerate() {
            let seen = a[0] > -1.0
                && a[1] > -1.0
                && a[0] + a[2] < f64::from(size.0) + 1.0
                && a[1] + a[3] < f64::from(size.1) + 1.0;
            assert!(seen, "{on} {size:?}: {label} is off the screen: {a:?}");
            for (other, b) in &places[i + 1..] {
                let apart = a[0] + a[2] <= b[0] + 1.0
                    || b[0] + b[2] <= a[0] + 1.0
                    || a[1] + a[3] <= b[1] + 1.0
                    || b[1] + b[3] <= a[1] + 1.0;
                assert!(apart, "{on} {size:?}: {label} is over {other}");
            }
        }
    }

    /// A phone upright and on its side, with what its camera and its gesture bar take.
    const PHONES: [(u32, u32, [u32; 4]); 2] =
        [(1344, 2992, [0, 151, 0, 144]), (2992, 1344, [151, 0, 144, 0])];

    #[test]
    fn the_menus_of_a_phone_are_clear_of_its_edges_and_high_enough_for_a_thumb() {
        let styles = [UiStyle::Deck, UiStyle::Folio, UiStyle::Kart, UiStyle::Forge01];
        let menus = ["Menu Item", "Context Action"];
        for (style, (width, height, insets), rows) in styles
            .into_iter()
            .flat_map(|style| PHONES.map(|phone| (style, phone)))
            .flat_map(|(style, phone)| menus.map(|rows| (style, phone, rows)))
        {
            let (_tmp, mut front) = make_front();
            front.home.theme.style = style;
            if rows == "Menu Item" {
                front.home.start_menu = Some(0);
            } else {
                front.home.open_game_context((9000.0, 9000.0));
            }
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({
                "cmd": "resize", "width": width, "height": height, "touch": true,
                "scale": 3.0, "insets": insets,
            }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let on = format!("{style:?} {width}x{height} {rows}");
            let rect = |of: &serde_json::Value| -> [f64; 4] {
                std::array::from_fn(|i| of["rect"][i].as_f64().unwrap())
            };
            let regions = snap["ok"]["regions"].as_array().unwrap();
            let modal = regions.iter().rfind(|r| r["kind"] == "modal");
            let [x, y, w, h] = rect(modal.unwrap_or_else(|| panic!("{on}: no menu")));
            let [left, top, right, bottom] = insets.map(f64::from);
            let clear = x >= left
                && y >= top
                && x + w <= f64::from(width) - right + 1.0
                && y + h <= f64::from(height) - bottom + 1.0;
            assert!(clear, "{on}: {:?}", [x, y, w, h]);
            let elements = snap["ok"]["elements"].as_array().unwrap();
            let rows: Vec<_> = elements
                .iter()
                .filter(|e| e["label"].as_str().is_some_and(|label| label.starts_with(rows)))
                .collect();
            assert!(rows.len() > 4, "{on}: {} rows", rows.len());
            for row in rows {
                assert!(rect(row)[3] >= 40.0 * 3.0, "{on}: {row}");
            }
        }
    }

    #[test]
    fn the_server_page_of_a_phone_has_buttons_for_a_thumb() {
        let (_tmp, mut front) = make_front();
        front.settings.servers.push(crate::settings::ServerProfile {
            id: "one".into(),
            name: "Living room".into(),
            ..Default::default()
        });
        front.open_settings(Some(crate::setup::Category::Server));
        let mut host = AgentHost::new(&mut front);
        for (width, height, insets) in PHONES {
            host.handle(&json!({
                "cmd": "resize", "width": width, "height": height, "touch": true,
                "scale": 3.0, "insets": insets,
            }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let labels = snap["ok"]["elements"].to_string();
            assert!(labels.contains("ServerRemoveSaved"), "{labels}");
            assert_eq!(snap["ok"]["lints"], json!([]), "{width}x{height}");
        }
    }

    #[test]
    fn the_live_rooms_of_a_phone_are_clear_of_its_edges_and_for_a_thumb() {
        use crate::home::Hit as HomeHit;
        use crate::live_rooms::{Asking, RoomsHit};
        use forge_app::shell::{Flow, View};
        let certificate = Asking::Certificate {
            server: "https://192.168.1.20:8443".into(),
            sha256: "ab".repeat(32),
        };
        for style in [UiStyle::Deck, UiStyle::Folio, UiStyle::Kart, UiStyle::Forge01] {
            // The second is a small phone.
            for (width, height, insets, scale) in PHONES
                .into_iter()
                .map(|(w, h, i)| (w, h, i, 3.0))
                .chain([(720, 1280, [0, 48, 0, 48], 2.0), (1280, 720, [48, 0, 48, 0], 2.0)])
            {
                let resize = json!({
                    "cmd": "resize", "width": width, "height": height, "touch": true,
                    "scale": scale, "insets": insets,
                });
                for (rooms, asking) in [
                    (3, None),
                    (0, None),
                    (0, Some(certificate.clone())),
                    (3, Some(certificate.clone())),
                ] {
                    let on = format!("{style:?} {width}x{height}, {rooms} rooms, {asking:?}");
                    let (_tmp, mut front) = make_front();
                    front.home.theme.style = style;
                    let all = (0..rooms)
                        .map(|at| live_room(&format!("r{at}"), "Ann", "Thwaite"))
                        .collect();
                    front.home.rooms.came("", "", all);
                    let snap = |front: &mut Front| {
                        let mut host = AgentHost::new(front);
                        host.handle(&resize);
                        host.handle(&json!({ "cmd": "snapshot" }))["ok"].clone()
                    };
                    let tall = |snap: &serde_json::Value, label: &str| -> f64 {
                        let elements = snap["elements"].as_array().unwrap();
                        let found = elements.iter().find(|e| e["label"].as_str() == Some(label));
                        let found =
                            found.unwrap_or_else(|| panic!("{on}: no {label}: {elements:?}"));
                        found["rect"][3].as_f64().unwrap()
                    };
                    if rooms > 0 {
                        assert!(
                            tall(&snap(&mut front), "LIVE 3") >= 40.0 * scale,
                            "{on}: the light"
                        );
                    }
                    front.home.rooms.show();
                    front.home.rooms.told(asking.clone());
                    let snap = snap(&mut front);
                    let is_panel = |hit| matches!(hit, HomeHit::Rooms(RoomsHit::Panel));
                    let hits = &front.home.hits;
                    let (panel, _) = hits.iter().rfind(|(_, hit)| is_panel(*hit)).expect("a panel");
                    let [x, y, w, h] = [panel.x, panel.y, panel.w, panel.h].map(f64::from);
                    let [left, top, right, bottom] = insets.map(f64::from);
                    let clear = x >= left
                        && y >= top
                        && x + w <= f64::from(width) - right + 1.0
                        && y + h <= f64::from(height) - bottom + 1.0;
                    assert!(clear, "{on}: {:?}", [x, y, w, h]);
                    assert!(tall(&snap, "Close") >= 40.0 * scale, "{on}");
                    if asking.is_some() {
                        assert!(tall(&snap, "Trust it and come in") >= 40.0 * scale, "{on}");
                    } else if rooms > 0 {
                        assert!(tall(&snap, "Ask to play: Thwaite") >= 40.0 * scale, "{on}");
                    }
                    assert_eq!(snap["lints"], json!([]), "{on}");
                    // Back takes back what was asked first, and then closes the screen.
                    for _ in 0..1 + usize::from(asking.is_some()) {
                        assert!(front.home.rooms.open(), "{on}");
                        assert!(matches!(View::close(&mut front.home), Flow::Stay), "{on}");
                    }
                    assert!(!front.home.rooms.open(), "{on}: Back closes it");
                }
            }
        }
    }

    #[test]
    fn the_back_of_a_phone_closes_what_is_open_before_it_leaves() {
        use forge_app::shell::{Flow, View};
        let (_tmp, mut front) = make_front();
        let (width, height, insets) = PHONES[0];
        AgentHost::new(&mut front).handle(&json!({
            "cmd": "resize", "width": width, "height": height, "touch": true,
            "scale": 3.0, "insets": insets,
        }));
        front.home.systems_sheet = true;
        assert!(matches!(View::close(&mut front.home), Flow::Stay));
        assert!(!front.home.systems_sheet);
        front.home.search.open = true;
        assert!(matches!(View::close(&mut front.home), Flow::Stay));
        assert!(!front.home.search.open);
        assert!(matches!(View::close(&mut front.home), Flow::Leave));
    }

    #[test]
    fn no_button_is_hidden_by_a_small_screen() {
        use crate::home::Layout;
        for style in [UiStyle::Deck, UiStyle::Folio, UiStyle::Kart, UiStyle::Forge01] {
            for layout in [Layout::Showcase, Layout::List, Layout::Tiles, Layout::Compact] {
                let (_tmp, mut front) = make_front();
                front.home.theme.style = style;
                let mut spec = front.settings.theme.clone();
                spec.style = style;
                front.home.set_theme_spec(spec);
                front.home.set_layout(layout);
                let mut host = AgentHost::new(&mut front);
                // What a view has where there is room for all of it, it has everywhere.
                let want: &[&str] = match (style, layout) {
                    (UiStyle::Deck, Layout::Tiles) => &["Play", "Favorite", "Game Actions"],
                    (UiStyle::Kart | UiStyle::Forge01, _) => &["Play", "Favorite", "Versions"],
                    _ => &["Play", "Favorite", "Versions", "Game Actions"],
                };
                for size in SMALL {
                    let (width, height, touch) = size;
                    host.handle(&json!({
                        "cmd": "resize", "width": width, "height": height, "touch": touch,
                    }));
                    assert_buttons(&mut host, size, want, &format!("{style:?} {layout:?}"));
                }
            }
        }
    }

    fn live_room(id: &str, host: &str, title: &str) -> crate::live_rooms::Room {
        crate::live_rooms::Room {
            id: id.into(),
            title: title.into(),
            system: "nes".into(),
            host: host.into(),
            players: 2,
            seats: 4,
            people: 3,
            viewers: 1,
            running_for: 754,
            listed: true,
            ..Default::default()
        }
    }

    #[test]
    fn the_light_of_the_live_rooms_is_seen_and_reached_everywhere() {
        use crate::home::Layout;
        let sizes = SMALL.into_iter().chain([(412, 915, true), (1920, 1080, false)]);
        let sizes: Vec<_> = sizes.collect();
        for style in [UiStyle::Deck, UiStyle::Folio, UiStyle::Kart, UiStyle::Forge01] {
            for layout in [Layout::Showcase, Layout::List, Layout::Tiles, Layout::Compact] {
                let (_tmp, mut front) = make_front();
                front.home.theme.style = style;
                let mut spec = front.settings.theme.clone();
                spec.style = style;
                front.home.set_theme_spec(spec);
                front.home.set_layout(layout);
                front.home.server_streaming = true;
                for &size in &sizes {
                    let on = format!("{style:?} {layout:?} {size:?}");
                    let (width, height, touch) = size;
                    front.home.rooms.came("", "", Vec::new());
                    let mut host = AgentHost::new(&mut front);
                    host.handle(&json!({
                        "cmd": "resize", "width": width, "height": height, "touch": touch,
                    }));
                    let snap = host.handle(&json!({ "cmd": "snapshot" })).to_string();
                    assert!(!snap.contains("LIVE"), "{on}: no light without a room");
                    drop(host);

                    let rooms = vec![
                        live_room("a", "Ann", "Contra"),
                        live_room("b", "Ben", "Super Mario Bros"),
                    ];
                    front.home.rooms.came("", "", rooms);
                    let mut host = AgentHost::new(&mut front);
                    host.handle(&json!({
                        "cmd": "resize", "width": width, "height": height, "touch": touch,
                    }));
                    assert_buttons(&mut host, size, &["LIVE 2", "Play"], &on);
                    let snap = host.handle(&json!({ "cmd": "snapshot" }));
                    let elements = snap["ok"]["elements"].as_array().unwrap();
                    let labels: Vec<&str> = (elements.iter())
                        .filter(|e| !matches!(e["role"].as_str(), Some("window_control")))
                        .filter(|e| !matches!(e["role"].as_str(), Some("backdrop")))
                        .filter_map(|e| e["label"].as_str())
                        .filter(|label| *label != "LIVE 2")
                        .collect();
                    for label in labels {
                        assert_buttons_apart(&snap, "LIVE 2", label, &on);
                    }

                    // The gamepad gets there from the games, and to each room.
                    let mut there = false;
                    let mut way = Vec::new();
                    for _ in 0..12 {
                        let snap = host.handle(&json!({ "cmd": "snapshot" }));
                        way.push(snap["ok"]["state"]["focus_zone"].to_string());
                        there = snap["ok"]["focus"]["label"] == "LIVE 2";
                        if there {
                            break;
                        }
                        host.handle(&json!({ "cmd": "pad_press", "button": "up" }));
                    }
                    assert!(there, "{on}: the gamepad does not reach the light: {way:?}");
                    host.handle(&json!({ "cmd": "pad_press", "button": "south" }));
                    let want =
                        ["Ask to play: Contra", "Ask to watch: Contra", "Join by link", "Close"];
                    assert_buttons(&mut host, size, &want, &on);
                    host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
                    let want = ["Ask to play: Super Mario Bros", "Ask to watch: Super Mario Bros"];
                    assert_buttons(&mut host, size, &want, &on);
                    host.handle(&json!({ "cmd": "pad_press", "button": "east" }));
                    host.handle(&json!({ "cmd": "pad_press", "button": "east" }));
                    drop(host);
                    assert!(!front.home.rooms.open());
                    front.home.quit_confirm = None;
                }
            }
        }
    }

    /// Whether two of the elements are beside each other.
    fn assert_buttons_apart(snap: &serde_json::Value, one: &str, other: &str, on: &str) {
        let place = |label: &str| -> Vec<f64> {
            let elements = snap["ok"]["elements"].as_array().unwrap();
            let found = elements.iter().find(|e| e["label"] == label).unwrap();
            found["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect()
        };
        let (a, b) = (place(one), place(other));
        let apart = a[0] + a[2] <= b[0] + 1.0
            || b[0] + b[2] <= a[0] + 1.0
            || a[1] + a[3] <= b[1] + 1.0
            || b[1] + b[3] <= a[1] + 1.0;
        assert!(apart, "{on}: {one} {a:?} is over {other} {b:?}");
    }

    /// Where a server streams, a game has two more ways to start: they are there in every view at
    /// every size, with room for their words, and over nothing else.
    #[test]
    fn stream_and_coop_are_beside_the_other_buttons_at_any_size() {
        use crate::home::Layout;
        let pictures = std::env::var("LANDING_PICTURES").ok();
        let mut wrong = Vec::new();
        for style in [UiStyle::Deck, UiStyle::Folio, UiStyle::Kart, UiStyle::Forge01] {
            for (layout, live) in [Layout::Showcase, Layout::List, Layout::Tiles, Layout::Compact]
                .into_iter()
                .flat_map(|layout| [(layout, false), (layout, true)])
            {
                let (_tmp, mut front) = make_front();
                let mut spec = front.settings.theme.clone();
                spec.style = style;
                front.home.set_theme_spec(spec);
                front.home.set_layout(layout);
                front.home.server_streaming = true;
                if live {
                    let room = live_room("a", "Ann", "Contra");
                    front.home.rooms.came("", "", vec![room]);
                }
                let mut host = AgentHost::new(&mut front);
                for size in SMALL.into_iter().chain([(1600, 900, false), (1920, 1080, false)]) {
                    let (width, height, touch) = size;
                    host.handle(&json!({
                        "cmd": "resize", "width": width, "height": height, "touch": touch,
                    }));
                    let lit = if live { " LIVE" } else { "" };
                    let on = format!("{style:?} {layout:?} {width}x{height}{lit}");
                    if let Some(folder) = &pictures {
                        let path = format!("{folder}/{}.png", on.replace(' ', "-"));
                        host.handle(&json!({ "cmd": "render_png", "path": path }));
                    }
                    let ask = json!({ "cmd": "snapshot", "include_text": true });
                    let snap = host.handle(&ask);
                    let texts = snap["ok"]["texts"].as_array().unwrap();
                    let elements = snap["ok"]["elements"].as_array().unwrap();
                    let wants = ["Play", "Stream", "Co-op", "Favorite", "Versions", "Game Actions"];
                    let places: Vec<(&str, Vec<f64>)> = elements
                        .iter()
                        .filter_map(|e| {
                            let label = wants.into_iter().find(|w| e["label"] == *w)?;
                            let rect = e["rect"].as_array().unwrap();
                            Some((label, rect.iter().map(|v| v.as_f64().unwrap()).collect()))
                        })
                        .collect();
                    for want in ["Play", "Stream", "Co-op"] {
                        let Some((_, r)) = places.iter().find(|(label, _)| *label == want) else {
                            wrong.push(format!("{on}: no {want}"));
                            continue;
                        };
                        // Its words are in it, whole.
                        let whole = texts.iter().any(|t| {
                            let words = t["text"].as_str().unwrap().to_ascii_uppercase();
                            let at = t["rect"].as_array().unwrap();
                            let at: Vec<f64> = at.iter().map(|v| v.as_f64().unwrap()).collect();
                            words.ends_with(&want.to_ascii_uppercase())
                                && at[0] >= r[0]
                                && at[0] + at[2] <= r[0] + r[2]
                                && at[1] >= r[1] - 2.0
                                && at[1] + at[3] <= r[1] + r[3] + 2.0
                        });
                        if !whole {
                            wrong.push(format!("{on}: {want} is cut off in {:.0}", r[2]));
                        }
                    }
                    // On a phone they are ways to play like Play, and not small print under it.
                    let size = |want: &str| {
                        places.iter().find(|(label, _)| *label == want).map(|(_, r)| (r[2], r[3]))
                    };
                    if let (true, Some(play)) = (touch, size("Play")) {
                        for want in ["Stream", "Co-op"] {
                            if size(want).is_some_and(|b| b.0 < play.0 * 0.6 || b.1 < play.1 * 0.9)
                            {
                                wrong.push(format!("{on}: {want} is small beside Play"));
                            }
                        }
                    }
                    for (i, (label, a)) in places.iter().enumerate() {
                        if a[0] < -1.0
                            || a[1] < -1.0
                            || a[0] + a[2] > f64::from(width) + 1.0
                            || a[1] + a[3] > f64::from(height) + 1.0
                        {
                            wrong.push(format!("{on}: {label} is off the screen: {a:?}"));
                        }
                        for (other, b) in &places[i + 1..] {
                            let apart = a[0] + a[2] <= b[0] + 1.0
                                || b[0] + b[2] <= a[0] + 1.0
                                || a[1] + a[3] <= b[1] + 1.0
                                || b[1] + b[3] <= a[1] + 1.0;
                            if !apart {
                                wrong.push(format!("{on}: {label} is over {other}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    /// A controller goes from Play over Stream and Co-op on to Versions, in one row or in two.
    #[test]
    fn a_controller_reaches_stream_and_coop_in_every_view() {
        use crate::home::{FocusZone, Layout};
        for style in [UiStyle::Deck, UiStyle::Folio, UiStyle::Kart, UiStyle::Forge01] {
            for layout in [Layout::Showcase, Layout::List, Layout::Tiles, Layout::Compact] {
                for (width, height, touch) in [(1280, 720, false), (360, 740, true)] {
                    let (_tmp, mut front) = make_front();
                    let mut spec = front.settings.theme.clone();
                    spec.style = style;
                    front.home.set_theme_spec(spec);
                    front.home.set_layout(layout);
                    front.home.server_streaming = true;
                    front.home.focus = FocusZone::Details(0);
                    let mut host = AgentHost::new(&mut front);
                    host.handle(&json!({
                        "cmd": "resize", "width": width, "height": height, "touch": touch,
                    }));
                    let mut go = |to: &str| {
                        for (there, back) in [("right", "left"), ("down", "up")] {
                            host.handle(&json!({ "cmd": "snapshot" }));
                            host.handle(&json!({ "cmd": "pad_press", "button": there }));
                            let snap = host.handle(&json!({ "cmd": "snapshot" }));
                            if snap["ok"]["focus"]["label"] == to {
                                return true;
                            }
                            host.handle(&json!({ "cmd": "pad_press", "button": back }));
                        }
                        false
                    };
                    for to in ["Stream", "Co-op"] {
                        assert!(go(to), "{style:?} {layout:?} {width}x{height}: no way to {to}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_edit_menu_has_all_of_its_buttons_and_fields_at_any_size() {
        let (_tmp, mut front) = make_front();
        front.home.edit_modal = Some(crate::meta_ui::EditModal::new("A Game", None, None));
        let mut host = AgentHost::new(&mut front);
        for size in SMALL {
            let (width, height, touch) = size;
            host.handle(&json!({
                "cmd": "resize", "width": width, "height": height, "touch": touch,
            }));
            for field in 1..=7 {
                let label = format!("Field {field}");
                let want = ["Reset to Scraped", "Change Artwork", "Cancel", "Save", &label];
                assert_buttons(&mut host, size, &want, "the edit menu");
                host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
            }
            // From the buttons back to the first field.
            host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
        }
    }

    #[test]
    fn the_metadata_page_scrolls_as_one_list_and_the_gamepad_reaches_all_of_it() {
        use crate::setup::{CARD_STOPS, Category};
        let (_tmp, mut front) = make_front();
        front.open_settings(Some(Category::Metadata));
        let rows = front.setup.as_ref().unwrap().rows(&front.settings);
        let choosable = rows.iter().filter(|r| r.choosable()).count();
        {
            // The provider is the first thing on the page, with nothing pinned over the rows.
            let mut host = AgentHost::new(&mut front);
            let want = ["Active Provider", "Allow Online Metadata", "Scan Missing Title Metadata"];
            assert_buttons(&mut host, (1280, 720, false), &want, "the Metadata page");
            host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        }
        let place = |front: &Front| {
            let setup = front.setup.as_ref().unwrap();
            (setup.meta_card, setup.chosen)
        };
        let start = place(&front);
        let mut seen = std::collections::HashSet::new();
        for _ in 0..choosable + CARD_STOPS {
            let (card, row) = place(&front);
            seen.insert((card, if card.is_some() { 0 } else { row }));
            AgentHost::new(&mut front).handle(&json!({ "cmd": "pad_press", "button": "down" }));
        }
        assert_eq!(seen.len(), choosable + CARD_STOPS);
        assert_eq!(place(&front), start, "and round again");
    }

    #[test]
    fn identify_progress_banner_renders_cleanly_across_shells_and_themes() {
        let n64 = crate::system("n64").unwrap_or(0);
        for style in [UiStyle::Deck, UiStyle::Kart, UiStyle::Folio, UiStyle::Forge01] {
            for dark_mode in [true, false] {
                for (width, height, touch) in
                    [(1280, 720, false), (390, 844, true), (844, 390, true)]
                {
                    let (_tmp, mut front) = make_front();
                    let mut spec = front.settings.theme.clone();
                    spec.style = style;
                    spec.mode = None;
                    front.home.set_theme_spec(spec);
                    front.home.library.set_working_for_test(480, 18_500, n64, "Hydro Thunder");
                    let mut host = AgentHost::new(&mut front);
                    host.handle(&json!({
                        "cmd": "resize",
                        "width": width,
                        "height": height,
                        "touch": touch,
                        "dark_mode": dark_mode,
                    }));
                    let snap = host.handle(&json!({
                        "cmd": "snapshot",
                        "include_text": true,
                    }));
                    let extra = &snap["ok"]["state"]["extra"];
                    assert_eq!(extra["identifying"]["done"], 480);
                    assert_eq!(extra["identifying"]["total"], 18_500);
                    let texts: Vec<&str> = snap["ok"]["texts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(|t| t["text"].as_str())
                        .collect();
                    assert!(
                        texts.iter().any(|t| t.to_ascii_lowercase().contains("identifying")),
                        "{style:?} dark={dark_mode} {width}x{height}: missing identifying banner text; got {texts:?}"
                    );
                    assert!(
                        texts.contains(&"3%"),
                        "{style:?} dark={dark_mode} {width}x{height}: missing percentage badge; got {texts:?}"
                    );
                    let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|l| {
                            matches!(
                                l["kind"].as_str(),
                                Some("low_contrast" | "modal_cutoff" | "insets_collision")
                            )
                        })
                        .collect();
                    assert!(
                        bad_lints.is_empty(),
                        "{style:?} dark={dark_mode} {width}x{height}: unexpected lints: {bad_lints:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn server_cache_is_visible_and_clearable_even_when_disconnected() {
        let (tmp, mut front) = make_front();
        let data = tmp.path().join("data");
        let rom_dir =
            crate::server_sync::cache_root(&data, Some("old-server")).join("roms").join("g1");
        std::fs::create_dir_all(&rom_dir).unwrap();
        std::fs::write(rom_dir.join("game.bin"), vec![1u8; 2 * 1024 * 1024]).unwrap();

        // 1. Settings -> Library shows the server cache row while disconnected and in local mode.
        front.open_settings(Some(crate::setup::Category::Library));
        {
            let mut host = AgentHost::new(&mut front);
            for dark_mode in [true, false] {
                for (width, height, touch) in [(1280, 720, false), (390, 844, true)] {
                    host.handle(&json!({
                        "cmd": "resize",
                        "width": width,
                        "height": height,
                        "touch": touch,
                        "dark_mode": dark_mode,
                    }));
                    let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                    let texts: Vec<&str> = snap["ok"]["texts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(|t| t["text"].as_str())
                        .collect();
                    assert!(
                        texts.iter().any(|t| t.contains("Clear Server Cache")),
                        "Library settings should show Clear Server Cache when cache exists; got {texts:?}"
                    );
                    assert!(
                        texts.iter().any(|t| t.contains("2.0 MB")),
                        "Library settings should show server cache size; got {texts:?}"
                    );
                }
            }
        }

        // 2. Settings -> Server also shows Local Server Cache card & Clear Cache while disconnected.
        front.open_settings(Some(crate::setup::Category::Server));
        let clear_ref = {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({
                "cmd": "resize",
                "width": 1280,
                "height": 720,
                "touch": false,
                "dark_mode": true,
            }));
            let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            let texts: Vec<&str> = snap["ok"]["texts"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|t| t["text"].as_str())
                .collect();
            assert!(
                texts.iter().any(|t| t.contains("Local Server Cache")),
                "Server settings should show Local Server Cache even when disconnected; got {texts:?}"
            );
            assert!(
                texts.iter().any(|t| t.contains("2.0 MB")),
                "Server settings should show 2.0 MB cache size; got {texts:?}"
            );
            let btn = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| {
                    e["label"]
                        .as_str()
                        .is_some_and(|l| l.contains("ServerClearCache") || l == "Clear Cache")
                })
                .expect("Clear Cache button in Server settings");
            let r = btn["id"].as_str().unwrap().to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": r }));
            r
        };
        assert!(!clear_ref.is_empty());
        assert_eq!(
            crate::server_sync::disk_cache_stats(&data, None).bytes,
            0,
            "clicking Clear Cache removes cached server files on disk"
        );
        // After clearing, Library settings no longer shows the Clear Server Cache row.
        front.open_settings(Some(crate::setup::Category::Library));
        let rows = front.setup.as_ref().unwrap().rows(&front.settings);
        assert!(
            !rows.iter().any(|r| r.label == "Clear Server Cache"),
            "Clear Server Cache row hides once cache is empty"
        );

        // 3. Removing a saved server automatically deletes its cached files on disk.
        front.settings.servers.push(crate::settings::ServerProfile {
            id: "home-nas".into(),
            name: "Home NAS".into(),
            url: "https://nas.local".into(),
            profile: "Player".into(),
            key: "efk_test".into(),
        });
        let nas_rom = crate::server_sync::cache_root(&data, Some("home-nas")).join("roms");
        std::fs::create_dir_all(&nas_rom).unwrap();
        std::fs::write(nas_rom.join("big.rom"), vec![9u8; 1024 * 1024]).unwrap();
        front.open_settings(Some(crate::setup::Category::Server));
        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({
                "cmd": "resize",
                "width": 1280,
                "height": 720,
                "touch": false,
                "dark_mode": true,
            }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let remove_btn = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| {
                    e["label"].as_str().is_some_and(|l| {
                        l.contains("ServerRemoveSaved") || l.starts_with("Remove ")
                    })
                })
                .expect("Remove button for saved server");
            let r = remove_btn["id"].as_str().unwrap().to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": r }));
        }
        assert!(
            !crate::server_sync::cache_root(&data, Some("home-nas")).exists(),
            "removing a saved server deletes its local cache directory"
        );
    }

    #[test]
    fn identify_modal_searches_and_links_manual_match_across_shells() {
        for style in [UiStyle::Deck, UiStyle::Kart, UiStyle::Folio, UiStyle::Forge01] {
            for dark_mode in [true, false] {
                let (_tmp, mut front) = make_front();
                let mut spec = front.settings.theme.clone();
                spec.style = style;
                spec.mode = None;
                front.home.set_theme_spec(spec);
                front.home.open_identify_modal();
                let mut host = AgentHost::new(&mut front);
                host.handle(&json!({
                    "cmd": "resize",
                    "width": 1280,
                    "height": 720,
                    "touch": false,
                    "dark_mode": dark_mode,
                }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                assert!(
                    snap["ok"]["state"]["screen_stack"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|s| s == "identify_modal"),
                    "{style:?}: identify_modal should be on screen_stack"
                );
                let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["kind"].as_str(),
                            Some("low_contrast" | "modal_cutoff" | "insets_collision")
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "{style:?} dark={dark_mode}: unexpected lints in Identify modal: {bad_lints:?}"
                );
            }
        }

        // Verify clicking a match inside Identify Game applies IdKind::Manual and closes the modal.
        let (_tmp, mut front) = make_front();
        front.home.open_identify_modal();
        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "width": 1280, "height": 720 }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let first_match = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"].as_str() == Some("Match 1"))
                .expect("at least one catalog match for test ROM");
            let id = first_match["id"].as_str().unwrap().to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": id }));
        }
        assert!(front.home.identify_modal.is_none());
        assert!(
            front.home.library.games.iter().any(|g| g.id_kind == crate::library::IdKind::Manual),
            "selecting a catalog match marks the game as IdKind::Manual"
        );
    }

    #[test]
    fn server_key_manual_entry_and_loading_spinner_clean_across_viewports() {
        let shots_dir = std::env::var_os("EMUFORGE_LANE1_SHOTS_DIR").map(std::path::PathBuf::from);
        for (preset, w, h, touch) in
            [("desktop", 1280u32, 720u32, false), ("mobile", 412, 915, true)]
        {
            for dark_mode in [true, false] {
                let (_tmp, mut front) = make_front();
                front.open_settings(Some(crate::setup::Category::Server));
                front.setup.as_mut().unwrap().open_server_pair();
                let mut host = AgentHost::new(&mut front);
                host.handle(&json!({
                    "cmd": "resize",
                    "width": w,
                    "height": h,
                    "touch": touch,
                    "dark_mode": dark_mode,
                }));

                // Manual URL + Server Key entry without clipboard paste.
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                assert!(
                    snap["ok"]["state"]["screen_stack"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|s| s == "server_pair_modal"),
                    "{preset} dark={dark_mode}: server_pair_modal should be active"
                );
                let url_ref = snap["ok"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|e| e["label"] == "Server Address")
                    .and_then(|e| e["id"].as_str())
                    .expect("Server Address input")
                    .to_owned();
                let key_ref = snap["ok"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|e| e["label"] == "Server Key")
                    .and_then(|e| e["id"].as_str())
                    .expect("Server Key input")
                    .to_owned();

                host.handle(&json!({ "cmd": "click_ref", "ref": url_ref }));
                host.handle(&json!({ "cmd": "type_text", "text": "http://192.168.1.50:8080" }));
                host.handle(&json!({ "cmd": "click_ref", "ref": key_ref }));
                host.handle(&json!({ "cmd": "type_text", "text": "efr_demo_server_key_1234" }));

                let snap_filled = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let bad_lints: Vec<&serde_json::Value> = snap_filled["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["kind"].as_str(),
                            Some(
                                "low_contrast"
                                    | "modal_cutoff"
                                    | "insets_collision"
                                    | "hit_overlap"
                            )
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "{preset} dark={dark_mode}: unexpected lints in server_pair_modal: {bad_lints:?}"
                );
                if preset == "desktop"
                    && dark_mode
                    && let Some(dir) = &shots_dir
                {
                    let out = dir.join("server-key-modal.png");
                    host.handle(&json!({
                        "cmd": "render_png",
                        "path": out.display().to_string(),
                        "annotate": false,
                    }));
                }
            }
        }

        // Verify loading spinner state during initial key authentication.
        let (_tmp, mut front) = make_front();
        front.open_settings(Some(crate::setup::Category::Server));
        {
            let setup = front.setup.as_mut().unwrap();
            setup.open_server_pair();
            let prompt = setup.server_pair.as_mut().unwrap();
            prompt.url = "http://192.168.1.50:8080".into();
            prompt.key = "efr_demo_server_key_1234".into();
            assert_eq!(
                prompt.pairing_string().unwrap(),
                "efr_demo_server_key_1234@http://192.168.1.50:8080"
            );
            prompt.begin_auth("Signing in with server key...");
        }
        let mut host = AgentHost::new(&mut front);
        host.handle(&json!({
            "cmd": "resize",
            "width": 1280,
            "height": 720,
            "touch": false,
            "dark_mode": true,
        }));
        let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
        let has_spinner_text =
            snap["ok"]["texts"].as_array().unwrap().iter().any(|t| {
                t["text"].as_str().is_some_and(|s| s.contains("Signing in with server key"))
            });
        assert!(has_spinner_text, "auth loading state should display spinner status text");
        if let Some(dir) = &shots_dir {
            let out = dir.join("server-key-loading.png");
            host.handle(&json!({
                "cmd": "render_png",
                "path": out.display().to_string(),
                "annotate": false,
            }));
        }
    }

    #[test]
    fn subsystems_format_badges_and_sort_by_system_render_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let roms = tmp.path().join("roms");
        std::fs::create_dir_all(&data).unwrap();
        write_dummy_rom(&roms, "atari2600", "Pitfall (USA).a26", b"A260");
        write_dummy_rom(&roms, "atari5200", "Pac-Man (USA).a52", b"A520");
        write_dummy_rom(&roms, "atari7800", "Centipede (USA).a78", b"\x01ATARI7800");
        write_dummy_rom(&roms, "md", "Sonic the Hedgehog (USA).md", b"SEGA");
        write_dummy_rom(&roms, "segacd", "Lunar (USA).cue", b"FILE \"Lunar.bin\" BINARY\n");
        write_dummy_rom(&roms, "sega32x", "Knuckles Chaotix (USA).32x", b"SEGA");
        write_dummy_rom(&roms, "gb", "Tetris (World).gb", b"GB01");
        write_dummy_rom(&roms, "gbc", "Pokemon Crystal (USA).gbc", b"GBC1");
        write_dummy_rom(&roms, "pcengine", "Bonk (USA).pce", b"PCE1");
        write_dummy_rom(&roms, "pcenginecd", "Rondo of Blood (Japan).chd", b"MComprHD");
        write_dummy_rom(&roms, "nx2", "Sample Switch 2 Title.nx", b"NX20");

        let mut settings = Settings::default();
        settings.online = false;
        settings.sort_mode = 3; // Sort by System
        settings.add_rom_root(Place::Path(roms));
        let folders = places::folders(&settings, &data);
        let library = Library::open(&data.join("library.sqlite"), &folders).unwrap();
        let home = Home::new(library, vec![], false, None);
        let mut front = Front::new(home, settings, data, false);

        for style in [UiStyle::Forge01, UiStyle::Deck, UiStyle::Folio, UiStyle::Kart] {
            let mut spec = front.settings.theme.clone();
            spec.style = style;
            spec.mode = None;
            front.home.set_theme_spec(spec);
            let mut host = AgentHost::new(&mut front);
            for dark_mode in [true, false] {
                host.handle(&json!({
                    "cmd": "resize",
                    "width": 1280,
                    "height": 720,
                    "touch": false,
                    "dark_mode": dark_mode,
                }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["kind"].as_str(),
                            Some("low_contrast" | "modal_cutoff" | "insets_collision")
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "{style:?} dark={dark_mode}: unexpected lints: {bad_lints:?}"
                );
                if style == UiStyle::Forge01 {
                    let texts: Vec<&str> = snap["ok"]["texts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter_map(|t| t["text"].as_str())
                        .collect();
                    assert!(
                        texts.iter().any(|t| t.contains("SYSTEM")),
                        "FORGE-01 should show active SYSTEM sort chip; got {texts:?}"
                    );
                    assert!(
                        texts.iter().any(|t| t.contains("BIN/CUE")
                            || t.contains("CHD")
                            || t.contains("A52")),
                        "FORGE-01 should display file format details; got {texts:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn settings_docs_viewer_supports_gamepad_mouse_and_touch_scrolling() {
        let (_tmp, mut front) = make_front();
        front.open_settings(Some(crate::setup::Category::Docs));
        if let Some(setup) = &mut front.setup {
            setup.sidebar_focus = false;
            // Preload deterministic TOC and long markdown document (simulating completed fetch).
            setup.docs.set_toc(
                "at00emu",
                crate::docs_viewer::LoadState::Ready(
                    crate::docs_viewer::parse_summary(
                        "# Design\n- [How it was made](how-it-was-made.md)\n# Hardware\n- [TIA](hw/tia.md)\n",
                    ),
                    crate::docs_viewer::DocSource::Remote,
                ),
            );
            let mut long_md = String::from(
                "# How it was made\n\n> [!NOTE]\n> Fetched remotely from GitHub docs/.\n\n",
            );
            for i in 1..=40 {
                long_md.push_str(&format!(
                    "## Section {i}\n\nParagraph {i} describing Atari 2600, 5200, and 7800 hardware timing.\n\n- Bullet A for section {i}\n- Bullet B for section {i}\n\n"
                ));
            }
            setup.docs.set_doc(
                "at00emu",
                "how-it-was-made.md",
                crate::docs_viewer::LoadState::Ready(
                    crate::docs_viewer::parse_markdown(&long_md),
                    crate::docs_viewer::DocSource::Remote,
                ),
            );
        }

        let at00_idx = crate::docs_viewer::doc_repos()
            .iter()
            .position(|r| r.repo == "at00emu")
            .expect("at00emu in doc_repos");

        // Navigate Systems -> Topics -> Reader via DocsHit / gamepad and verify scrolling.
        if let Some(setup) = &mut front.setup {
            let _ = setup.apply_docs_hit(crate::docs_viewer::DocsHit::OpenRepo(at00_idx), false);
            let _ = setup.apply_docs_hit(crate::docs_viewer::DocsHit::OpenPage(0), false);
        }

        for (width, height, touch) in [(1280, 720, false), (390, 844, true)] {
            for dark_mode in [true, false] {
                let mut host = AgentHost::new(&mut front);
                host.handle(&json!({
                    "cmd": "resize",
                    "width": width,
                    "height": height,
                    "touch": touch,
                    "dark_mode": dark_mode,
                }));
                let snap_top = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts_top: Vec<&str> = snap_top["ok"]["texts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|t| t["text"].as_str())
                    .collect();
                assert!(
                    texts_top.iter().any(|t| t.contains("How it was made")),
                    "Docs reader should display document heading"
                );
                let bad_lints: Vec<&serde_json::Value> = snap_top["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["kind"].as_str(),
                            Some("low_contrast" | "modal_cutoff" | "insets_collision")
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "Docs viewer ({width}x{height} dark={dark_mode}) unexpected lints: {bad_lints:?}"
                );

                // Gamepad scroll (Down + R2) advances reader content.
                host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
                host.handle(&json!({ "cmd": "pad_press", "button": "r2" }));
                let snap_scrolled =
                    host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts_after: Vec<&str> = snap_scrolled["ok"]["texts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|t| t["text"].as_str())
                    .collect();
                assert_ne!(
                    texts_top, texts_after,
                    "gamepad scrolling should move visible markdown content"
                );

                // Mouse wheel or touch swipe scrolls smoothly as well.
                if touch {
                    host.handle(&json!({ "cmd": "swipe", "from": [195, 620], "to": [195, 240] }));
                } else {
                    host.handle(&json!({ "cmd": "scroll", "by": 240.0 }));
                }
                let snap_more = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts_more: Vec<&str> = snap_more["ok"]["texts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|t| t["text"].as_str())
                    .collect();
                assert_ne!(
                    texts_after, texts_more,
                    "mouse/touch scrolling should advance markdown content further"
                );

                // Reset back to top for next viewport pass.
                host.handle(&json!({ "cmd": "pad_press", "button": "l2" }));
                host.handle(&json!({ "cmd": "pad_press", "button": "l2" }));
                host.handle(&json!({ "cmd": "pad_press", "button": "l2" }));
            }
        }

        // Verify audit_matrix reports 0 lints across all 5 presets in Reader and Topics views.
        {
            let mut host = AgentHost::new(&mut front);
            let mat = host.handle(&json!({ "cmd": "audit_matrix" }));
            for row in mat["ok"]["matrix"].as_array().unwrap() {
                assert_eq!(
                    row["lints"].as_array().unwrap().len(),
                    0,
                    "Docs Reader should have 0 lints on {}: {:?}",
                    row["preset"],
                    row["lints"]
                );
            }
            host.handle(&json!({ "cmd": "pad_press", "button": "east" }));
            let mat_topics = host.handle(&json!({ "cmd": "audit_matrix" }));
            for row in mat_topics["ok"]["matrix"].as_array().unwrap() {
                assert_eq!(
                    row["lints"].as_array().unwrap().len(),
                    0,
                    "Docs Topics should have 0 lints on {}: {:?}",
                    row["preset"],
                    row["lints"]
                );
            }
        }
        assert!(matches!(
            front.setup.as_ref().unwrap().docs.page,
            crate::docs_viewer::DocsPage::Topics { .. }
        ));
        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "pad_press", "button": "east" }));
        }
        assert!(matches!(
            front.setup.as_ref().unwrap().docs.page,
            crate::docs_viewer::DocsPage::Systems
        ));
    }

    #[test]
    fn server_tab_gamepad_focus_and_library_hints_are_accurate() {
        let (_tmp, mut front) = make_front();
        front.settings.servers.push(crate::settings::ServerProfile {
            id: "nas".into(),
            name: "Home NAS".into(),
            url: "http://192.168.1.10:8080".into(),
            profile: "Admin".into(),
            key: "efk_test".into(),
        });
        front.open_settings(Some(crate::setup::Category::Server));
        let mut host = AgentHost::new(&mut front);
        host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));

        // Step into Server pane from sidebar and navigate down/right across saved server buttons
        let is_focused = |e: &&serde_json::Value| {
            e["flags"].as_array().is_some_and(|f| f.iter().any(|v| v == "focused"))
        };
        host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        let snap1 = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
        let focused1 = snap1["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(is_focused)
            .expect("Pair Server button should be focused");
        assert_eq!(focused1["label"], "ServerPairServer");

        host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
        let snap2 = host.handle(&json!({ "cmd": "snapshot" }));
        let focused2 = snap2["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(is_focused)
            .expect("SelectSaved should be focused");
        assert_eq!(focused2["label"], "ServerSelectSaved(0)");

        host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        let snap3 = host.handle(&json!({ "cmd": "snapshot" }));
        let focused3 = snap3["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(is_focused)
            .expect("RemoveSaved should be focused");
        assert_eq!(focused3["label"], "ServerRemoveSaved(0)");

        // Verify Library hints accurately reflect X Remove Folder on a ROM root row
        drop(host);
        front
            .settings
            .rom_roots
            .push(crate::settings::Place::Path(std::path::PathBuf::from("/tmp/test-roms")));
        front.open_settings(Some(crate::setup::Category::Library));
        if let Some(setup) = &mut front.setup {
            setup.sidebar_focus = false;
            setup.chosen = 1; // first ROM root row after GAME FOLDERS heading
        }
        let mut host2 = AgentHost::new(&mut front);
        host2.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
        let lib_snap = host2.handle(&json!({ "cmd": "snapshot", "include_text": true }));
        let text_dump = lib_snap["ok"]["texts"].to_string();
        assert!(
            text_dump.contains("Remove Folder"),
            "ROM root row should show X Remove Folder hint, got: {text_dump}"
        );
        assert!(
            !text_dump.contains("Select / Change"),
            "ROM root row must not show mismatched Select / Change hint, got: {text_dump}"
        );
    }

    #[test]
    fn settings_renders_background_notifications_for_rescan_and_artwork() {
        for style in [UiStyle::Deck, UiStyle::Forge01] {
            let (_tmp, mut front) = make_front();
            let mut spec = front.settings.theme.clone();
            spec.style = style;
            front.home.set_theme_spec(spec);
            front.open_settings(Some(crate::setup::Category::Library));

            // 1. Background library rescan / identification progress banner
            front.setup.as_mut().unwrap().facts.scan_banner =
                Some(crate::meta_ui::ScanBanner::Identify(crate::library::IdentifyProgress {
                    done: 42,
                    total: 100,
                    system: "SNES",
                    current: "Super Metroid".into(),
                }));
            {
                let mut host = AgentHost::new(&mut front);
                host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts = snap["ok"]["texts"].to_string();
                assert!(
                    texts.contains("Super Metroid") && texts.contains("42%"),
                    "{style:?}: Identify banner missing in Settings: {texts}"
                );
                assert!(
                    snap["ok"]["regions"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|r| r["id"] == "settings_bg_notice"),
                    "{style:?}: settings_bg_notice region missing"
                );
            }

            // 2. Background artwork / metadata scrape progress banner with Cancel button
            front.setup.as_mut().unwrap().facts.scan_banner =
                Some(crate::meta_ui::ScanBanner::Scrape(crate::meta::ScrapeProgress {
                    label: "Library".into(),
                    done: 5,
                    total: 20,
                    matched: 5,
                    now: "Chrono Trigger".into(),
                    active: true,
                    ..Default::default()
                }));
            {
                let mut host = AgentHost::new(&mut front);
                host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts = snap["ok"]["texts"].to_string();
                assert!(
                    texts.contains("Chrono Trigger"),
                    "{style:?}: Scrape banner missing in Settings: {texts}"
                );
                assert!(
                    snap["ok"]["elements"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|e| e["label"] == "Cancel Scan"),
                    "{style:?}: Cancel Scan button missing in Settings scrape banner"
                );
            }
        }
    }

    #[test]
    fn copy_game_info_works_from_context_menu_and_info_overlay() {
        let (_tmp, mut front) = make_front();
        // Verify formatted game info includes Title, System, Identity, and File
        let info = front.home.format_chosen_game_info().expect("chosen game info");
        assert!(info.contains("Title:"), "missing Title line: {info}");
        assert!(info.contains("System:"), "missing System line: {info}");
        assert!(info.contains("File:"), "missing File line: {info}");

        // Open game context menu and trigger Copy Game Info via AgentHost click_ref
        front.home.open_game_context((200.0, 200.0));
        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            let copy_info = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"].as_str().is_some_and(|l| l.contains("Copy Game Info")))
                .expect("Copy Game Info in context menu");
            let id = copy_info["id"].as_str().unwrap().to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": id }));
        }
        let copied = front.home.last_copied.as_deref().expect("copied game info payload");
        assert!(
            copied.contains("Title:") && copied.contains("System:") && copied.contains("File:")
        );

        // Verify Game Info overlay shows Copy Info and Copy Title with 0 structural lints
        front.home.open_game_info();
        let mut host = AgentHost::new(&mut front);
        host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
        let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
        let texts = snap["ok"]["texts"].to_string();
        assert!(texts.contains("Copy Info"), "Copy Info button missing in Game Info overlay");
        assert!(texts.contains("Copy Title"), "Copy Title button missing in Game Info overlay");
        let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| {
                matches!(
                    l["kind"].as_str(),
                    Some("low_contrast" | "modal_cutoff" | "insets_collision")
                )
            })
            .collect();
        assert!(bad_lints.is_empty(), "unexpected lints in Game Info overlay: {bad_lints:?}");
    }

    #[test]
    fn multi_version_indicator_dynamic_x_label_and_launch_pin_work() {
        let dir = tempfile::tempdir().unwrap();
        let roms = dir.path().join("roms");
        let nes = roms.join("nes");
        std::fs::create_dir_all(&nes).unwrap();
        let mut rom = b"NES\x1a".to_vec();
        rom.resize(16 + 64, 7);
        // Single-version title + multi-version title (USA & Europe)
        std::fs::write(nes.join("Alpha Solo (USA).nes"), &rom).unwrap();
        std::fs::write(nes.join("Beta Multi (USA).nes"), &rom).unwrap();
        std::fs::write(nes.join("Beta Multi (Europe).nes"), &rom).unwrap();

        let mut settings = Settings::default();
        settings.rom_roots.push(crate::settings::Place::Path(roms));
        settings.ask_version_on_launch = true;
        settings.theme.style = UiStyle::Folio;
        let folders = crate::places::folders(&settings, dir.path());
        let lib = crate::library::Library::in_memory(&folders).unwrap();
        let home = crate::home::Home::new(lib, settings.regions.clone(), false, None);
        let mut front = Front::new(home, settings, dir.path().to_owned(), false);

        // 1. Single-version title (Alpha Solo): X label must say "Actions", NOT "Versions & Core"
        let mut host = AgentHost::new(&mut front);
        host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
        let snap_single = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
        let single_texts = snap_single["ok"]["texts"].to_string();
        assert!(
            single_texts.contains("Actions"),
            "Single-version title should show dynamic Actions X label: {single_texts}"
        );
        assert!(
            !single_texts.contains("Versions & Core"),
            "Single-version title must not show Versions & Core: {single_texts}"
        );
        // Multi-version card indicator ("2 VER") is visible on the Beta Multi card
        assert!(
            single_texts.contains("2 VER"),
            "Multi-version title card should display 2 VER badge: {single_texts}"
        );

        // 2. Move selection to Beta Multi (2 versions): X label updates dynamically to Versions (2)
        host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
        let snap_multi = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
        let multi_texts = snap_multi["ok"]["texts"].to_string();
        assert!(
            multi_texts.contains("Versions (2)"),
            "Multi-version title should show dynamic Versions (2) label: {multi_texts}"
        );

        // 3. Pressing A with ask_version_on_launch=true opens the Versions picker first
        host.handle(&json!({ "cmd": "pad_press", "button": "south" }));
        let snap_picker = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
        let picker_texts = snap_picker["ok"]["texts"].to_string();
        assert!(
            picker_texts.contains("Always launch this version"),
            "Versions picker should show 'Always launch this version' checkbox: {picker_texts}"
        );
        let has_cb = snap_picker["ok"]["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["label"] == "Always launch this version");
        assert!(has_cb, "Always launch this version checkbox should be inspectable");

        // 4. Toggle checkbox with Y (North) and select second version + launch -> pins version!
        host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
        host.handle(&json!({ "cmd": "pad_press", "button": "north" }));
        host.handle(&json!({ "cmd": "pad_press", "button": "south" }));
        drop(host);
        assert_eq!(
            front.settings.pinned_versions.len(),
            1,
            "Launching with checkbox checked must pin the chosen version in settings"
        );
        let persisted = Settings::read(dir.path());
        assert!(persisted.ask_version_on_launch);
        assert_eq!(persisted.pinned_versions, front.settings.pinned_versions);
    }

    #[test]
    fn frontend_navigation_settings_bind_unbind_swap_and_persist() {
        let (_tmp, mut front) = make_front();
        front.open_settings(Some(crate::setup::Category::Controllers));
        if let Some(setup) = &mut front.setup {
            setup.sidebar_focus = false;
            setup.controller_tab = crate::setup::ControllerTab::Navigation;
        }

        // 1. Render Navigation tab via AgentHost and verify 0 structural/contrast lints
        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            let texts = snap["ok"]["texts"].to_string();
            assert!(texts.contains("FRONTEND NAVIGATION BEHAVIOR"), "{texts}");
            assert!(texts.contains("Swap Confirm / Back"), "{texts}");
            assert!(texts.contains("FRONTEND INPUT BINDINGS"), "{texts}");
            let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|l| {
                    matches!(
                        l["kind"].as_str(),
                        Some("low_contrast" | "modal_cutoff" | "insets_collision")
                    )
                })
                .collect();
            assert!(bad_lints.is_empty(), "unexpected lints on Navigation tab: {bad_lints:?}");

            // Toggle "Swap Confirm / Back" (row 0) via gamepad South
            host.handle(&json!({ "cmd": "pad_press", "button": "south" }));
        }
        assert!(front.settings.nav.swap_confirm_cancel);

        // 2. Unbind Search via gamepad (navigate to row 7 = Search, press West/X)
        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            // 4 behavior toggles (rows 0..=3) + Confirm(4), Back(5), Versions(6), Search(7)
            for _ in 0..7 {
                host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
            }
            host.handle(&json!({ "cmd": "pad_press", "button": "west" }));
        }
        assert_eq!(front.settings.nav.binding(crate::settings::NavAction::Search), None);

        // 3. Rebind Search to L2 via capture_pad
        if let Some(setup) = &mut front.setup {
            setup.nav_capture = Some(crate::settings::NavAction::Search);
        }
        assert!(forge_app::shell::View::capturing_input(&front));
        forge_app::shell::View::captured_pad(&mut front, "l2");
        assert_eq!(
            front.settings.nav.binding(crate::settings::NavAction::Search),
            Some(forge_app::shell::Button::L2)
        );

        // 4. Verify persistence in settings.txt and live translate_button behavior
        let reloaded = Settings::read(&front.home.frontend_data);
        assert!(reloaded.nav.swap_confirm_cancel);
        assert_eq!(
            reloaded.nav.binding(crate::settings::NavAction::Search),
            Some(forge_app::shell::Button::L2)
        );
        assert_eq!(
            reloaded.nav.translate_button(forge_app::shell::Button::East, true),
            Some(forge_app::shell::Button::South)
        );
        assert_eq!(
            reloaded.nav.translate_button(forge_app::shell::Button::South, true),
            Some(forge_app::shell::Button::East)
        );
        assert_eq!(
            reloaded.nav.translate_button(forge_app::shell::Button::L2, true),
            Some(forge_app::shell::Button::North)
        );
        // Unbound North returns None (ignored!)
        assert_eq!(reloaded.nav.translate_button(forge_app::shell::Button::North, true), None);
    }

    #[test]
    fn rescan_all_folders_shows_immediate_status_and_completion_counts_in_settings() {
        let (tmp, mut front) = make_front();
        front.open_settings(Some(crate::setup::Category::Library));

        // 1. Trigger local "Rescan All Folders" via click_ref inside Settings -> Library.
        let rescan_ref = {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p", "dark_mode": true }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Rescan All Folders")
                .and_then(|e| e["id"].as_str())
                .expect("Rescan All Folders row")
                .to_owned()
        };
        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "click_ref", "ref": rescan_ref }));
        }
        // Wait briefly for the background walk thread to finish and apply in woken().
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            let _ = forge_app::shell::View::woken(&mut front);
            if matches!(
                front.setup.as_ref().and_then(|s| s.facts.rescan_notice.as_ref()),
                Some(crate::meta_ui::RescanNotice::Done { .. })
            ) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }

        // Verify no-change completion notice renders cleanly in Settings with 0 lints.
        {
            let mut host = AgentHost::new(&mut front);
            for dark_mode in [true, false] {
                host.handle(&json!({
                    "cmd": "resize",
                    "preset": "desktop-720p",
                    "dark_mode": dark_mode,
                }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts = snap["ok"]["texts"].to_string();
                assert!(
                    texts.contains("Rescan complete: 6 games (no changes)"),
                    "dark={dark_mode}: expected completion count in Settings: {texts}"
                );
                assert!(
                    snap["ok"]["regions"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|r| r["id"] == "settings_bg_notice"),
                    "settings_bg_notice region missing"
                );
                assert_eq!(
                    snap["ok"]["lints"].as_array().unwrap().len(),
                    0,
                    "dark={dark_mode}: unexpected lints: {:?}",
                    snap["ok"]["lints"]
                );
            }
        }

        // 2. Add a new ROM file on disk and trigger Rescan All Folders again -> reports "1 added, 0 removed".
        write_dummy_rom(&tmp.path().join("roms"), "nes", "Metroid (USA).nes", b"NES\x1aMETROID");
        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p", "dark_mode": true }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let id = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Rescan All Folders")
                .and_then(|e| e["id"].as_str())
                .unwrap()
                .to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": id }));
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            let _ = forge_app::shell::View::woken(&mut front);
            if matches!(
                front.setup.as_ref().and_then(|s| s.facts.rescan_notice.as_ref()),
                Some(crate::meta_ui::RescanNotice::Done { message, .. })
                    if message.contains("7 games")
            ) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        {
            let mut host = AgentHost::new(&mut front);
            let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            let texts = snap["ok"]["texts"].to_string();
            assert!(
                texts.contains("Rescan complete: 7 games (1 added, 0 removed)"),
                "expected updated diff counts after adding ROM: {texts}"
            );
        }

        // 3. Server rescan flow (immediate scanning status + WASM/SSE completion & error updates).
        front.server_mode = true;
        front.server_info.is_admin = true;
        front.pending_actions.clear();
        front.open_settings(Some(crate::setup::Category::Server));
        front.apply_server_rescan_status("scanning", None, None, None, None);
        {
            let mut host = AgentHost::new(&mut front);
            for dark_mode in [true, false] {
                host.handle(&json!({
                    "cmd": "resize",
                    "preset": "desktop-720p",
                    "dark_mode": dark_mode,
                }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts = snap["ok"]["texts"].to_string();
                assert!(
                    texts.contains("Rescanning server folders...") && texts.contains("Scanning..."),
                    "dark={dark_mode}: expected live scanning banner + button state: {texts}"
                );
                assert_eq!(
                    snap["ok"]["lints"].as_array().unwrap().len(),
                    0,
                    "dark={dark_mode}: unexpected lints while scanning: {:?}",
                    snap["ok"]["lints"]
                );
            }
        }
        front.apply_server_rescan_status("complete", Some(1435), Some(3), Some(0), None);
        {
            let mut host = AgentHost::new(&mut front);
            let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            let texts = snap["ok"]["texts"].to_string();
            assert!(
                texts.contains("Rescan complete: 1,435 games (3 added, 0 removed)"),
                "expected server rescan completion summary: {texts}"
            );
            assert_eq!(snap["ok"]["lints"].as_array().unwrap().len(), 0);
        }
        front.apply_server_rescan_status(
            "error",
            None,
            None,
            None,
            Some("ROM folder unavailable".into()),
        );
        {
            let mut host = AgentHost::new(&mut front);
            let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            let texts = snap["ok"]["texts"].to_string();
            assert!(
                texts.contains("Rescan failed: ROM folder unavailable"),
                "expected server rescan error banner: {texts}"
            );
            assert_eq!(snap["ok"]["lints"].as_array().unwrap().len(), 0);
        }

        // 4. Missing/unreadable configured ROM root surfaces a clear warning.
        let missing = tmp.path().join("does-not-exist-roms");
        let walk = crate::library::walk_folders(&[], std::slice::from_ref(&missing));
        assert_eq!(walk.warnings.len(), 1);
        assert!(walk.warnings[0].contains("folder not found"), "{:?}", walk.warnings);
    }

    #[test]
    fn virtual_user_profiles_direct_key_and_edit_modal_flow() {
        let shots_dir =
            std::env::var_os("EMUFORGE_PROFILE_KEYS_SHOTS_DIR").map(std::path::PathBuf::from);
        let (_tmp, mut front) = make_front();

        let mut kids_perms = crate::access::KeyPermissions::kids_default();
        kids_perms.allow_multiplayer = true;
        kids_perms.allowed_systems = Some(vec!["nes".into(), "snes".into()]);

        let mut alex_perms = crate::access::KeyPermissions::standard_user();
        alex_perms.can_issue_keys = true;

        front.server_mode = true;
        front.server_info = crate::setup::ServerInfo {
            version: "0.2.0".into(),
            public_url: "http://192.168.1.50:8080".into(),
            games: 142,
            cores: 8,
            is_admin: true,
            can_issue_keys: true,
            role: crate::access::AccessRole::Admin,
            permissions: crate::access::KeyPermissions::unrestricted(),
            current_profile: "admin".into(),
            current_profile_name: "Admin".into(),
            profiles: vec![
                crate::setup::ServerProfileSummary {
                    id: "admin".into(),
                    name: "Admin".into(),
                    is_admin: true,
                    role: crate::access::AccessRole::Admin,
                    can_issue_keys: true,
                    permissions: crate::access::KeyPermissions::unrestricted(),
                    key_count: 1,
                },
                crate::setup::ServerProfileSummary {
                    id: "kids-1".into(),
                    name: "Kids".into(),
                    is_admin: false,
                    role: crate::access::AccessRole::Kids,
                    can_issue_keys: false,
                    permissions: kids_perms.clone(),
                    key_count: 2,
                },
                crate::setup::ServerProfileSummary {
                    id: "alex-1".into(),
                    name: "Alex".into(),
                    is_admin: false,
                    role: crate::access::AccessRole::User,
                    can_issue_keys: true,
                    permissions: alex_perms.clone(),
                    key_count: 2,
                },
            ],
            keys: vec![
                crate::setup::ServerKeyInfo {
                    id: "key-prof-1".into(),
                    name: "Kids Profile Key".into(),
                    prefix: "efk_kids01".into(),
                    profile: "Kids".into(),
                    state: "active".into(),
                    role: crate::access::AccessRole::Kids,
                    can_issue_keys: false,
                    is_profile_key: true,
                    permissions: kids_perms.clone(),
                    ..crate::setup::ServerKeyInfo::default()
                },
                crate::setup::ServerKeyInfo {
                    id: "key-app-1".into(),
                    name: "Alex Steam Deck".into(),
                    prefix: "efk_alex22".into(),
                    profile: "Alex".into(),
                    state: "active".into(),
                    role: crate::access::AccessRole::User,
                    can_issue_keys: false,
                    is_profile_key: false,
                    permissions: alex_perms.clone(),
                    ..crate::setup::ServerKeyInfo::default()
                },
            ],
            ..crate::setup::ServerInfo::default()
        };

        front.open_settings(Some(crate::setup::Category::Server));
        if let Some(setup) = &mut front.setup {
            setup.sidebar_focus = false;
            let rows = setup.server_action_rows(&front.settings);
            // Built-in Admin row has Edit only (no Regen Key, no Delete).
            assert!(
                !rows
                    .iter()
                    .any(|r| r.contains(&crate::setup::ServerAction::RegenerateProfileKey(0))),
                "built-in admin must not expose Regen Key"
            );
            if let Some(idx) = rows
                .iter()
                .position(|r| r.contains(&crate::setup::ServerAction::RegenerateProfileKey(1)))
            {
                setup.server_row = idx.saturating_sub(1);
                setup.server_col = 0;
            }
        }

        // 1. Verify Profile rows (Regen Key, Edit, Delete; zero Switch/Active/Kiosk/Passkey)
        //    and Keys labels ([Profile Key] vs [App Key]) across desktop & mobile, Dark & Light.
        {
            let mut host = AgentHost::new(&mut front);
            // Trigger follow-scroll onto Kids profile row's "Regen Key" via real gamepad press.
            host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
            for (preset, dark_mode) in [
                ("desktop-720p", true),
                ("desktop-720p", false),
                ("mobile-portrait", true),
                ("mobile-portrait", false),
            ] {
                host.handle(&json!({ "cmd": "resize", "preset": preset }));
                let (w, h, touch) =
                    if preset == "mobile-portrait" { (390, 844, true) } else { (1280, 720, false) };
                host.handle(&json!({
                    "cmd": "resize",
                    "width": w,
                    "height": h,
                    "touch": touch,
                    "dark_mode": dark_mode,
                }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts = snap["ok"]["texts"].to_string();
                assert!(texts.contains("Kids"), "{preset}: missing Kids profile row");
                assert!(texts.contains("Regen Key"), "{preset}: missing Regen Key button");
                assert!(texts.contains("Edit"), "{preset}: missing Edit button");
                let has_switch_profile = snap["ok"]["elements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["label"].as_str().is_some_and(|s| s.contains("SwitchProfile")));
                assert!(!has_switch_profile, "{preset}: Switch profile button must be gone");
                assert!(!texts.contains("Passkey"), "{preset}: Kids passkey card must be gone");
                assert!(!texts.contains("Kiosk"), "{preset}: Kiosk text must be gone");
                let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["code"].as_str().or_else(|| l["kind"].as_str()),
                            Some(
                                "low_contrast"
                                    | "modal_cutoff"
                                    | "insets_collision"
                                    | "hit_overlap"
                            )
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "{preset} dark={dark_mode}: unexpected lints on Settings -> Server: {bad_lints:?}"
                );
                if preset == "desktop-720p"
                    && dark_mode
                    && let Some(dir) = &shots_dir
                {
                    let out = dir.join("server-profiles-regen-key.png");
                    host.handle(&json!({
                        "cmd": "render_png",
                        "path": out.display().to_string(),
                        "annotate": false,
                    }));
                }
            }

            // 2. Gamepad audit_nav on Settings -> Server verifies 0 mouse-only controls and 4-way nav
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let nav = host.handle(&json!({ "cmd": "audit_nav" }));
            assert_eq!(nav["ok"]["counts"]["mouse_only"].as_u64(), Some(0), "nav audit: {nav}");
            assert_eq!(nav["ok"]["focus"]["occluded"].as_bool(), Some(false), "nav audit: {nav}");
            assert_eq!(
                nav["ok"]["focus"]["label"].as_str(),
                Some("ServerRegenerateProfileKey(1)"),
                "nav audit: {nav}"
            );
            // Step Right across Profile row: Regen Key -> Edit -> Delete (no Switch!)
            host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
            let nav_edit = host.handle(&json!({ "cmd": "audit_nav" }));
            assert_eq!(nav_edit["ok"]["focus"]["label"].as_str(), Some("ServerEditProfile(1)"));
            host.handle(&json!({ "cmd": "pad_press", "button": "right" }));
            let nav_del = host.handle(&json!({ "cmd": "audit_nav" }));
            assert_eq!(nav_del["ok"]["focus"]["label"].as_str(), Some("ServerDeleteProfile(1)"));

            // Step Down to the Keys card and verify [Profile Key] vs [App Key] labels + "+ Create App Key".
            for _ in 0..4 {
                host.handle(&json!({ "cmd": "pad_press", "button": "down" }));
            }
            let keys_snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            let keys_texts = keys_snap["ok"]["texts"].to_string();
            assert!(
                keys_texts.contains("+ Create App Key"),
                "missing + Create App Key on Keys card"
            );
            assert!(
                keys_texts.contains("[Profile Key"),
                "missing [Profile Key label on Keys card: {keys_texts}"
            );
            assert!(
                keys_texts.contains("[App Key"),
                "missing [App Key label on Keys card: {keys_texts}"
            );
            // Step back up onto Kids profile row's Regen Key.
            for _ in 0..4 {
                host.handle(&json!({ "cmd": "pad_press", "button": "up" }));
            }

            // 3. Clicking Regen Key opens confirmation dialog; confirming emits server_regenerate_profile_key.
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let regen_ref = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "ServerRegenerateProfileKey(1)")
                .and_then(|e| e["id"].as_str())
                .expect("Regen Key button")
                .to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": regen_ref }));
            let confirm_snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            assert!(
                confirm_snap["ok"]["state"]["screen_stack"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|s| s == "confirm_dialog")
            );
            let yes_ref = confirm_snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Yes")
                .and_then(|e| e["id"].as_str())
                .expect("Confirm Yes button")
                .to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": yes_ref }));
        }
        {
            let act: serde_json::Value = serde_json::from_str(
                front.pending_actions.last().expect("server_regenerate_profile_key action"),
            )
            .unwrap();
            assert_eq!(act["action"], "server_regenerate_profile_key");
            assert_eq!(act["id"], "kids-1");
        }

        // 4. Delivering a newly minted Profile Key via set_server_info auto-opens the QR modal.
        {
            let mut minted = front.server_info.clone();
            minted.last_created_key = Some("efk_kidsnew_secret123".into());
            minted.last_created_qr = Some("efk_kidsnew_secret123@http://192.168.1.50:8080".into());
            minted.last_created_browser_url =
                Some("http://192.168.1.50:8080/#key=efk_kidsnew_secret123".into());
            minted.last_created_key_name = Some("Kids Profile Key".into());
            minted.last_created_key_profile = Some("Kids".into());
            front.set_server_info(minted);
            assert!(
                front.setup.as_ref().is_some_and(|s| s.qr_open),
                "newly minted profile key must auto-open the QR modal"
            );
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            assert!(
                snap["ok"]["state"]["screen_stack"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|s| s == "qr_modal")
            );
            let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|l| {
                    matches!(
                        l["code"].as_str().or_else(|| l["kind"].as_str()),
                        Some("low_contrast" | "modal_cutoff" | "insets_collision" | "hit_overlap")
                    )
                })
                .collect();
            assert!(bad_lints.is_empty(), "auto-opened qr_modal lints: {bad_lints:?}");
            if let Some(dir) = &shots_dir {
                let out = dir.join("profile-key-qr-modal.png");
                host.handle(&json!({
                    "cmd": "render_png",
                    "path": out.display().to_string(),
                    "annotate": false,
                }));
            }
        }
        front.setup.as_mut().unwrap().qr_open = false;

        // 5. Open Profile Settings modal via Edit on Kids profile (index 1)
        front.setup.as_mut().unwrap().open_profile_edit(Some(1));
        {
            let mut host = AgentHost::new(&mut front);
            for (preset, dark_mode) in
                [("desktop-720p", true), ("desktop-720p", false), ("mobile-portrait", true)]
            {
                host.handle(&json!({ "cmd": "resize", "preset": preset }));
                let (w, h, touch) =
                    if preset == "mobile-portrait" { (390, 844, true) } else { (1280, 720, false) };
                host.handle(&json!({
                    "cmd": "resize",
                    "width": w,
                    "height": h,
                    "touch": touch,
                    "dark_mode": dark_mode,
                }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                assert!(
                    snap["ok"]["state"]["screen_stack"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|s| s == "profile_edit_modal")
                );
                let texts = snap["ok"]["texts"].to_string();
                assert!(texts.contains("Profile Settings"));
                assert!(texts.contains("Save States: On"));
                assert!(texts.contains("Co-op: On"));
                assert!(texts.contains("Revoke Keys (2)"));
                assert!(!texts.contains("Kiosk"));
                let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["code"].as_str().or_else(|| l["kind"].as_str()),
                            Some(
                                "low_contrast"
                                    | "modal_cutoff"
                                    | "insets_collision"
                                    | "hit_overlap"
                            )
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "{preset} dark={dark_mode}: unexpected lints in profile_edit_modal: {bad_lints:?}"
                );
            }
        }
        // Submit updated Kids profile policy via real Save Profile click and verify pending action JSON
        {
            let pe = front.setup.as_mut().unwrap().profile_edit.as_mut().unwrap();
            pe.toggle(11); // kids_allow_favorites_edit -> On
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let save_ref = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Save Profile")
                .and_then(|e| e["id"].as_str())
                .expect("Save Profile button")
                .to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": save_ref }));
            drop(host);
            let act: serde_json::Value = serde_json::from_str(
                front.pending_actions.last().expect("server_patch_profile action"),
            )
            .unwrap();
            assert_eq!(act["action"], "server_patch_profile");
            assert_eq!(act["id"], "kids-1");
            assert_eq!(act["role"], "kids");
            assert_eq!(act["allow_multiplayer"], true);
            assert_eq!(act["kids"]["allow_favorites_edit"], true);
            assert_eq!(act["kids"]["allow_save_states"], true);
        }

        // 6. Level 2 "+ Create App Key" opens scoped modal for current profile with NO profile switcher.
        front.setup.as_mut().unwrap().open_create_app_key();
        {
            let ck = front.setup.as_mut().unwrap().create_key.as_mut().unwrap();
            assert_eq!(ck.profile_name, "Admin");
            ck.set_role(crate::access::AccessRole::Kids);
            ck.name = "Living Room Tablet".into();
            let req = ck.build_request().unwrap();
            assert_eq!(req.profile_id, None);
            assert_eq!(req.role, Some(crate::access::AccessRole::Kids));
            assert_eq!(req.allow_download, Some(false));
            assert!(req.kids.as_ref().unwrap().allow_save_states);
        }
        {
            let mut host = AgentHost::new(&mut front);
            for preset in ["desktop-720p", "mobile-portrait"] {
                host.handle(&json!({ "cmd": "resize", "preset": preset }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts = snap["ok"]["texts"].to_string();
                assert!(texts.contains("Create App Key"));
                assert!(texts.contains("For profile: Admin"));
                assert!(texts.contains("Save States: On"));
                assert!(!texts.contains("Kiosk"));
                let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["code"].as_str().or_else(|| l["kind"].as_str()),
                            Some(
                                "low_contrast"
                                    | "modal_cutoff"
                                    | "insets_collision"
                                    | "hit_overlap"
                            )
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "{preset}: unexpected lints in create_key_modal: {bad_lints:?}"
                );
                if preset == "desktop-720p"
                    && let Some(dir) = &shots_dir
                {
                    let out = dir.join("create-app-key-modal.png");
                    host.handle(&json!({
                        "cmd": "render_png",
                        "path": out.display().to_string(),
                        "annotate": false,
                    }));
                }
            }
        }

        // 7. Delete profile asks confirmation warning about revoking its key chain
        front.setup.as_mut().unwrap().create_key = None;
        front.setup.as_mut().unwrap().ask_delete_server_profile("kids-1".into(), "Kids".into(), 2);
        let confirm = front.setup.as_ref().unwrap().confirm.as_ref().expect("delete confirm");
        assert!(confirm.detail.contains("2 keys"));
    }

    #[test]
    fn external_signin_login_edit_and_new_user_default_policy_modals_are_clean() {
        let (_tmp, mut front) = make_front();
        let mut kid_perms = crate::access::KeyPermissions::standard_user();
        kid_perms.role = crate::access::AccessRole::Kids;
        kid_perms.allow_download = false;
        kid_perms.allow_multiplayer = false;
        kid_perms.allowed_systems = Some(vec!["nes".into()]);
        kid_perms.kids = Some(crate::access::KidsConfig::default());

        let signin_info = crate::setup::ServerSignInInfo {
            root_sign_in: true,
            admins_from_provider: true,
            public_url: "https://games.example.com".into(),
            oidc_redirect: "https://games.example.com/api/auth/oidc/callback".into(),
            proxy_check_url: "https://games.example.com/api/auth/proxy".into(),
            proxy_state: "off".into(),
            new_user_policy: crate::access::KeyPermissions::standard_user(),
            new_user_policy_from: "page".into(),
            settings: vec![crate::setup::ServerSignInSetting {
                key: "create_users".into(),
                label: "Create New Users".into(),
                value: "on".into(),
                is_bool: true,
                bool_val: true,
                from: "environment".into(),
                writable: true,
                secret: false,
            }],
            logins: vec![crate::setup::ServerSignInLogin {
                profile_id: "p_maya".into(),
                login: "maya".into(),
                via: "oidc".into(),
                bound: true,
                held: true,
                disabled: false,
                provider_admin: false,
                is_admin: false,
                role: crate::access::AccessRole::Kids,
            }],
            ..crate::setup::ServerSignInInfo::default()
        };

        front.server_mode = true;
        front.server_info = crate::setup::ServerInfo {
            version: "0.2.0".into(),
            public_url: "https://games.example.com".into(),
            games: 40,
            cores: 4,
            is_admin: true,
            current_profile: "admin".into(),
            current_profile_name: "Admin".into(),
            profiles: vec![
                crate::setup::ServerProfileSummary {
                    id: "admin".into(),
                    name: "Admin".into(),
                    is_admin: true,
                    role: crate::access::AccessRole::Admin,
                    can_issue_keys: true,
                    permissions: crate::access::KeyPermissions::unrestricted(),
                    key_count: 1,
                },
                crate::setup::ServerProfileSummary {
                    id: "p_maya".into(),
                    name: "maya".into(),
                    is_admin: false,
                    role: crate::access::AccessRole::Kids,
                    can_issue_keys: false,
                    permissions: kid_perms,
                    key_count: 0,
                },
            ],
            signin: Some(signin_info),
            ..crate::setup::ServerInfo::default()
        };
        front.open_settings(Some(crate::setup::Category::Server));
        {
            let setup = front.setup.as_mut().unwrap();
            setup.facts.server_mode = true;
            setup.facts.server_info = front.server_info.clone();
            setup.sidebar_focus = false;
        }

        // 1. Sign-in card shows New User Default Policy row + Edit button on external login row
        {
            let mut host = AgentHost::new(&mut front);
            for (preset, dark_mode) in
                [("desktop-720p", true), ("desktop-720p", false), ("mobile-portrait", true)]
            {
                let (w, h, touch) =
                    if preset == "mobile-portrait" { (390, 844, true) } else { (1280, 720, false) };
                host.handle(&json!({
                    "cmd": "resize",
                    "width": w,
                    "height": h,
                    "touch": touch,
                    "dark_mode": dark_mode,
                }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["code"].as_str().or_else(|| l["kind"].as_str()),
                            Some(
                                "low_contrast"
                                    | "modal_cutoff"
                                    | "insets_collision"
                                    | "hit_overlap"
                            )
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "{preset} dark={dark_mode}: unexpected lints on Server/Sign-in view: {bad_lints:?}"
                );
            }
        }

        // 2. Opening profile edit by external login ID edits maya's profile and emits server_patch_profile
        front.setup.as_mut().unwrap().open_profile_edit_by_id("p_maya");
        {
            let pe = front.setup.as_mut().unwrap().profile_edit.as_mut().unwrap();
            assert_eq!(pe.profile_id(), Some("p_maya"));
            assert_eq!(pe.role, crate::access::AccessRole::Kids);
            pe.set_role(crate::access::AccessRole::User);
            pe.toggle(4); // allow_download -> Off
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let save_ref = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Save Profile")
                .and_then(|e| e["id"].as_str())
                .expect("Save Profile button")
                .to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": save_ref }));
            drop(host);
            let act: serde_json::Value = serde_json::from_str(
                front.pending_actions.last().expect("server_patch_profile action"),
            )
            .unwrap();
            assert_eq!(act["action"], "server_patch_profile");
            assert_eq!(act["id"], "p_maya");
            assert_eq!(act["role"], "user");
            assert_eq!(act["allow_download"], false);
        }

        // 3. Opening New User Default Policy modal renders cleanly, blocks Admin role, and emits server_save_signin
        front.setup.as_mut().unwrap().open_new_user_policy_edit();
        {
            let pe = front.setup.as_mut().unwrap().profile_edit.as_mut().unwrap();
            assert!(pe.is_new_user_default());
            pe.set_role(crate::access::AccessRole::Admin);
            assert_eq!(
                pe.role,
                crate::access::AccessRole::User,
                "Admin is disallowed for new user default"
            );
            pe.set_role(crate::access::AccessRole::Kids);
            pe.systems = "nes, snes".into();
        }
        {
            let mut host = AgentHost::new(&mut front);
            for (preset, dark_mode) in
                [("desktop-720p", true), ("desktop-720p", false), ("mobile-portrait", true)]
            {
                let (w, h, touch) =
                    if preset == "mobile-portrait" { (390, 844, true) } else { (1280, 720, false) };
                host.handle(&json!({
                    "cmd": "resize",
                    "width": w,
                    "height": h,
                    "touch": touch,
                    "dark_mode": dark_mode,
                }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts = snap["ok"]["texts"].to_string();
                assert!(texts.contains("New User Default Policy"));
                assert!(texts.contains("Use Env Default"));
                assert!(texts.contains("Save Policy"));
                let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["code"].as_str().or_else(|| l["kind"].as_str()),
                            Some(
                                "low_contrast"
                                    | "modal_cutoff"
                                    | "insets_collision"
                                    | "hit_overlap"
                            )
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "{preset} dark={dark_mode}: unexpected lints in new_user_policy modal: {bad_lints:?}"
                );
            }
            // Click Save Policy and verify pending server_save_signin action
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let save_ref = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Save Policy")
                .and_then(|e| e["id"].as_str())
                .expect("Save Policy button")
                .to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": save_ref }));
            drop(host);
            let act: serde_json::Value = serde_json::from_str(
                front.pending_actions.last().expect("server_save_signin action"),
            )
            .unwrap();
            assert_eq!(act["action"], "server_save_signin");
            assert_eq!(act["key"], "new_user_policy");
            assert_eq!(act["value"]["role"], "kids");
            assert_eq!(act["value"]["allow_download"], false);
            assert_eq!(act["value"]["allowed_systems"], json!(["nes", "snes"]));
        }

        // 4. Resetting New User Default Policy sends null to revert to env default
        front.setup.as_mut().unwrap().open_new_user_policy_edit();
        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot" }));
            let reset_ref = snap["ok"]["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["label"] == "Use Env Default")
                .and_then(|e| e["id"].as_str())
                .expect("Use Env Default button")
                .to_owned();
            host.handle(&json!({ "cmd": "click_ref", "ref": reset_ref }));
            drop(host);
            let act: serde_json::Value = serde_json::from_str(
                front.pending_actions.last().expect("server_save_signin reset action"),
            )
            .unwrap();
            assert_eq!(act["action"], "server_save_signin");
            assert_eq!(act["key"], "new_user_policy");
            assert!(act["value"].is_null());
        }
    }

    #[test]
    fn non_admin_can_issue_keys_shows_own_keys_and_hides_admin_profiles() {
        let (_tmp, mut front) = make_front();
        let mut alex_perms = crate::access::KeyPermissions::standard_user();
        alex_perms.can_issue_keys = true;
        alex_perms.allow_download = false;
        alex_perms.allowed_systems = Some(vec!["nes".into(), "snes".into()]);

        front.server_mode = true;
        front.server_info = crate::setup::ServerInfo {
            version: "0.2.0".into(),
            public_url: "http://192.168.1.50:8080".into(),
            games: 60,
            cores: 4,
            is_admin: false,
            can_issue_keys: true,
            role: crate::access::AccessRole::User,
            permissions: alex_perms.clone(),
            current_profile: "alex-1".into(),
            current_profile_name: "Alex".into(),
            keys: vec![
                crate::setup::ServerKeyInfo {
                    id: "k-alex-prof".into(),
                    name: "Alex Login Key".into(),
                    prefix: "efk_alex00".into(),
                    profile: "Alex".into(),
                    state: "active".into(),
                    role: crate::access::AccessRole::User,
                    can_issue_keys: true,
                    is_profile_key: true,
                    permissions: alex_perms.clone(),
                    ..crate::setup::ServerKeyInfo::default()
                },
                crate::setup::ServerKeyInfo {
                    id: "k-alex-1".into(),
                    name: "Alex Steam Deck".into(),
                    prefix: "efk_alex99".into(),
                    profile: "Alex".into(),
                    state: "active".into(),
                    role: crate::access::AccessRole::User,
                    can_issue_keys: false,
                    is_profile_key: false,
                    permissions: alex_perms.clone(),
                    ..crate::setup::ServerKeyInfo::default()
                },
            ],
            ..crate::setup::ServerInfo::default()
        };

        front.open_settings(Some(crate::setup::Category::Server));
        if let Some(setup) = &mut front.setup {
            setup.sidebar_focus = false;
        }

        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            let texts = snap["ok"]["texts"].to_string();
            assert!(
                texts.contains("My App Keys (QR)"),
                "non-admin with can_issue_keys must see My App Keys: {texts}"
            );
            assert!(texts.contains("+ Create App Key"));
            assert!(texts.contains("Alex Steam Deck"));
            assert!(
                !texts.contains("Alex Login Key"),
                "non-admin must not see primary Profile Key in My App Keys list"
            );
            assert!(
                !texts.contains("+ New Profile"),
                "non-admin must not see admin profile controls"
            );
            assert!(
                !texts.contains("Read-Only ROM Folders"),
                "non-admin must not see ROM folder controls"
            );
        }

        // Opening Create App Key bounds strictly to Alex's profile policy with zero escalation.
        front.setup.as_mut().unwrap().open_create_app_key();
        let ck = front.setup.as_mut().unwrap().create_key.as_mut().unwrap();
        assert_eq!(ck.profile_name, "Alex");
        assert!(!ck.allows_role(crate::access::AccessRole::Admin));
        ck.set_role(crate::access::AccessRole::Admin);
        assert_eq!(ck.role, crate::access::AccessRole::User);
        ck.toggle(1); // allow_download disallowed by Alex's policy
        assert!(!ck.allow_download);
        ck.name = "Alex Phone".into();
        let req = ck.build_request().unwrap();
        assert_eq!(req.profile_id, None);
        assert_eq!(req.role, Some(crate::access::AccessRole::User));
        assert_eq!(req.allow_download, Some(false));
    }

    #[test]
    fn kids_profile_configurable_capabilities_gate_coop_download_and_settings() {
        let (_tmp, mut front) = make_front();
        front.home.server_streaming = true;
        front.home.server_stream_cores.insert("nesemu".into());
        assert_eq!(front.home.visible().len(), 6);

        // Admin tags one game for Kids via Add to Kids.
        front.home.toggle_kids_chosen();
        assert_eq!(front.home.kids_games().len(), 1);

        // 1. Default locked Kids profile: filters to Kids games, blocks co-op, downloads, edit kids, and settings.
        let locked_kids = crate::access::KeyPermissions::kids_default();
        front.home.set_permissions(locked_kids);
        assert_eq!(front.home.visible().len(), 1);
        assert!(!front.home.allows_multiplayer());
        assert!(!front.home.allows_download());
        assert!(!front.home.can_manage_kids());
        assert!(!front.home.extra_launch_buttons().iter().any(|(lbl, _, _)| *lbl == "Co-op"));
        front.home.request_settings();
        assert!(!front.home.wants_settings, "locked Kids profile must block Settings");

        // 2. Kids profile with Co-op, Downloads, Edit Kids, and Settings explicitly enabled.
        let mut open_kids = crate::access::KeyPermissions::kids_default();
        open_kids.allow_multiplayer = true;
        open_kids.allow_download = true;
        if let Some(k) = open_kids.kids.as_mut() {
            k.allow_favorites_edit = true;
            k.allow_settings = true;
            k.allow_save_states = true;
        }
        front.home.set_permissions(open_kids);
        assert_eq!(front.home.visible().len(), 1);
        assert!(front.home.allows_multiplayer());
        assert!(front.home.allows_download());
        assert!(front.home.can_manage_kids());
        assert!(front.home.extra_launch_buttons().iter().any(|(lbl, _, _)| *lbl == "Co-op"));
        front.home.request_settings();
        assert!(
            front.home.wants_settings,
            "Kids profile with allow_settings=true must open Settings"
        );
    }

    #[test]
    fn trust_boundaries_save_sync_download_and_multiplayer_scoping() {
        let shots_dir = std::env::var_os("EMUFORGE_TRUST_SHOTS_DIR").map(std::path::PathBuf::from);
        let (_tmp, mut front) = make_front();

        let mut perms = crate::access::KeyPermissions::standard_user();
        perms.can_issue_keys = true;
        perms.allow_stream = false;
        perms.allow_download = false;
        perms.allow_multiplayer = false;
        perms.allow_save_sync = false;

        front.server_mode = true;
        front.home.server_streaming = true;
        front.home.set_permissions(perms.clone());
        front.server_info = crate::setup::ServerInfo {
            version: "0.2.0".into(),
            public_url: "http://192.168.1.50:8080".into(),
            games: 48,
            cores: 6,
            is_admin: false,
            can_issue_keys: true,
            role: crate::access::AccessRole::User,
            permissions: perms.clone(),
            current_profile: "guest-1".into(),
            current_profile_name: "Guest".into(),
            ..crate::setup::ServerInfo::default()
        };

        // 1. Streaming, Co-op, Library Download, and Save Sync are all cleanly gated.
        assert!(!front.home.allows_download());
        assert!(!front.home.allows_multiplayer());
        assert!(!front.home.allows_save_sync());
        let (can_local, can_stream) = front.home.chosen_launch_caps();
        assert!(can_local);
        assert!(!can_stream, "allow_stream=false must hide Stream launch actions");
        assert!(front.home.extra_launch_buttons().is_empty());

        // Opening Saves in Settings must NOT ask the server when allow_save_sync is false.
        front.open_settings(Some(crate::setup::Category::Saves));
        assert!(
            front.take_save_asks().is_empty(),
            "allow_save_sync=false must not request server saves"
        );
        assert!(!front.setup.as_ref().unwrap().uses_server_saves());

        // 2. Settings -> Server shows "Local saves only", hides Live Rooms, and passes UI lints & audit_nav.
        front.open_settings(Some(crate::setup::Category::Server));
        if let Some(setup) = &mut front.setup {
            setup.sidebar_focus = false;
        }
        {
            let mut host = AgentHost::new(&mut front);
            for (preset, dark_mode) in
                [("desktop-720p", true), ("desktop-720p", false), ("mobile-portrait", true)]
            {
                let (w, h, touch) =
                    if preset == "mobile-portrait" { (390, 844, true) } else { (1280, 720, false) };
                host.handle(&json!({
                    "cmd": "resize",
                    "width": w,
                    "height": h,
                    "touch": touch,
                    "dark_mode": dark_mode,
                }));
                let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
                let texts = snap["ok"]["texts"].to_string();
                assert!(
                    texts.contains("Local saves only") || texts.contains("local saves"),
                    "{preset}: missing local saves indicator: {texts}"
                );
                assert!(
                    !texts.contains("Live Rooms"),
                    "{preset}: Live Rooms card must be hidden when allow_multiplayer=false"
                );
                let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["code"].as_str().or_else(|| l["kind"].as_str()),
                            Some(
                                "low_contrast"
                                    | "modal_cutoff"
                                    | "insets_collision"
                                    | "hit_overlap"
                            )
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "{preset} dark={dark_mode}: unexpected lints: {bad_lints:?}"
                );
                if preset == "desktop-720p"
                    && dark_mode
                    && let Some(dir) = &shots_dir
                {
                    let out = dir.join("trust-boundaries-local-saves.png");
                    host.handle(&json!({
                        "cmd": "render_png",
                        "path": out.display().to_string(),
                        "annotate": false,
                    }));
                }
            }
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let nav = host.handle(&json!({ "cmd": "audit_nav" }));
            assert_eq!(nav["ok"]["counts"]["mouse_only"].as_u64(), Some(0), "nav audit: {nav}");
        }

        // 3. Create App Key modal exposes Save Sync & Lib Download and prevents re-enabling allow_save_sync.
        front.setup.as_mut().unwrap().open_create_app_key();
        {
            let ck = front.setup.as_mut().unwrap().create_key.as_mut().unwrap();
            assert!(!ck.allow_save_sync);
            ck.toggle(3); // attempt to escalate allow_save_sync -> must stay false!
            assert!(!ck.allow_save_sync, "child key must not re-enable save sync");
            ck.name = "Guest Tablet".into();
            let req = ck.build_request().unwrap();
            assert_eq!(req.allow_save_sync, Some(false));
            assert_eq!(req.allow_download, Some(false));
            assert_eq!(req.allow_stream, Some(false));
            assert_eq!(req.allow_multiplayer, Some(false));
        }
        {
            let mut host = AgentHost::new(&mut front);
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            let texts = snap["ok"]["texts"].to_string();
            assert!(texts.contains("Save Sync: Off"));
            assert!(texts.contains("Lib Download: Off"));
            let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|l| {
                    matches!(
                        l["code"].as_str().or_else(|| l["kind"].as_str()),
                        Some("low_contrast" | "modal_cutoff" | "insets_collision" | "hit_overlap")
                    )
                })
                .collect();
            assert!(bad_lints.is_empty(), "create_key_modal trust lints: {bad_lints:?}");
            if let Some(dir) = &shots_dir {
                let out = dir.join("trust-boundaries-create-key.png");
                host.handle(&json!({
                    "cmd": "render_png",
                    "path": out.display().to_string(),
                    "annotate": false,
                }));
            }
        }
    }

    #[test]
    fn locale_switch_updates_appearance_and_keeps_layouts_lint_free() {
        let (_tmp, mut front) = make_front();
        front.open_settings(Some(crate::setup::Category::Appearance));
        let mut host = AgentHost::new(&mut front);

        for (tag, expected_code, expected_cat) in [
            ("es-MX", "es", "Apariencia"),
            ("de-DE", "de", "Darstellung"),
            ("ja-JP", "ja", "外観"),
            ("zh-Hant-TW", "zh-TW", "外觀"),
            ("en-US", "en", "Appearance"),
        ] {
            let reply = host.handle(&json!({ "cmd": "set_locale", "locale": tag }));
            assert_eq!(reply["ok"]["state"]["extra"]["locale"], expected_code, "tag={tag}");
            assert_eq!(reply["ok"]["state"]["extra"]["category"], expected_cat, "tag={tag}");
            for preset in ["desktop-720p", "mobile-portrait"] {
                let snap = host.handle(&json!({ "cmd": "resize", "preset": preset }));
                let bad_lints: Vec<&serde_json::Value> = snap["ok"]["lints"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|l| {
                        matches!(
                            l["code"].as_str().or_else(|| l["kind"].as_str()),
                            Some(
                                "low_contrast"
                                    | "modal_cutoff"
                                    | "insets_collision"
                                    | "hit_overlap"
                            )
                        )
                    })
                    .collect();
                assert!(
                    bad_lints.is_empty(),
                    "locale={tag} preset={preset} had unexpected lints: {bad_lints:?}"
                );
            }
        }
    }

    #[test]
    fn locale_translates_settings_chrome_and_categories() {
        let (_tmp, mut front) = make_front();
        front.open_settings(Some(crate::setup::Category::Library));
        let mut host = AgentHost::new(&mut front);

        for (tag, expected_back, expected_footer_cat, expected_row) in [
            ("es-MX", "Volver a la biblioteca", "Categorías", "Añadir carpeta de ROM"),
            ("ja-JP", "ライブラリに戻る", "カテゴリー", "ROMフォルダーを追加"),
        ] {
            host.handle(&json!({ "cmd": "set_locale", "locale": tag }));
            host.handle(&json!({ "cmd": "resize", "preset": "desktop-720p" }));
            let snap = host.handle(&json!({ "cmd": "snapshot", "include_text": true }));
            let texts: Vec<&str> = snap["ok"]["texts"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|t| t["text"].as_str())
                .collect();
            assert!(
                texts.contains(&expected_back),
                "locale={tag} missing localized back label '{expected_back}' in {texts:?}"
            );
            assert!(
                texts.contains(&expected_footer_cat),
                "locale={tag} missing localized footer '{expected_footer_cat}' in {texts:?}"
            );
            assert!(
                texts.contains(&expected_row),
                "locale={tag} missing localized library row '{expected_row}' in {texts:?}"
            );
        }
    }
}
