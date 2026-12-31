//! **The front end's screen**: the home screen ([`Home`]), and the categorized settings over it
//! ([`crate::setup`]) when the player opens them. Changes apply immediately and persist to
//! [`Settings`] (and `credentials.toml` for IGDB auth).

use std::path::PathBuf;

use forge_app::clock::Instant;

use forge_app::shell::{
    Button, DisplayMetrics, DragPhase, Ended, Flow, Game, GameMenu, InputSource, PadSnapshot,
    PickedFolder, Point, View, WindowCommand,
};
use forge_app::standalone::Waker;

use crate::controllers::ControlUiMode;
use crate::draw::{Canvas, Text};
use crate::home::Home;
use crate::meta::{Meta, ProviderChoice, creds::Credentials};
use crate::remote::{Save, SavedGame};
use crate::save_picker::SaveAsk;
use crate::settings::{Place, Settings};
use crate::setup::{Category, Effect, Facts, MobileCtrlTab, Part, Setup};
use crate::setup_view::{Hit, SetupView};
use crate::theme::{CustomTheme, DARK, EMULATOR_THEMES, LIGHT, ThemeMode};
use crate::{SYSTEMS, places};

#[cfg(not(target_family = "wasm"))]
#[path = "front_server.rs"]
mod server;
/// What an in-flight Android SAF folder picker is selecting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickTarget {
    /// A root ROM folder containing per-system subfolders.
    RomRoot,
    /// An explicit override folder for one console.
    System(usize),
}

/// The home screen, and the settings.
pub struct Front {
    /// The home screen.
    pub home: Home,
    /// The settings, as they are kept.
    pub settings: Settings,
    data: PathBuf,
    android: bool,
    display: DisplayMetrics,
    pub(crate) setup: Option<Setup>,
    view: SetupView,
    text: Text,
    changed: bool,
    fullscreen: Option<bool>,
    pick: Option<PickTarget>,
    /// Whether the camera is wanted, for a server's QR code.
    #[cfg(target_os = "android")]
    scan: bool,
    picking: Option<PickTarget>,
    last_input: InputSource,
    updater: crate::cores::CoreUpdater,
    last_updater_version: u64,
    last_loaded_gen: u64,
    switching_channel: Option<(String, crate::cores::Channel)>,
    restart_required: Vec<String>,
    wants_quit_for_restart: bool,
    window_cmd: Option<WindowCommand>,
    last_caret_visible: bool,
    last_spinner_tick: u64,
    rescan_notice: Option<crate::meta_ui::RescanNotice>,
    rescan_started: Option<Instant>,
    rescan_expires: Option<Instant>,
    last_rescan_tick: u64,
    #[cfg(not(target_family = "wasm"))]
    local_rescan: Option<std::sync::mpsc::Receiver<crate::library::LocalWalk>>,
    #[cfg(target_family = "wasm")]
    settings_dirty: bool,
    #[cfg(target_family = "wasm")]
    rescan_requested: bool,
    /// When `true`, Settings exposes the `Server` admin category (`emuserver`).
    pub server_mode: bool,
    /// Live `emuserver` status displayed inside Settings -> Server.
    pub server_info: crate::setup::ServerInfo,
    /// JSON actions queued by Settings -> Server / Metadata for the browser host to dispatch.
    pub pending_actions: Vec<String>,
    /// Shared serialized `hotkeys.txt` synced with `emuserver` (so Settings -> Controllers -> Hotkeys persists).
    pub hotkeys_text: String,
    /// Set when the user modifies a hotkey inside Settings -> Controllers -> Hotkeys.
    pub hotkeys_dirty: bool,
    was_on_server: bool,
    was_on_cores: bool,
    /// Set when the user explicitly clicks "Check for Updates" so completion updates `setup.said`.
    checking_cores_feedback: bool,
    /// The connection to a server, and what is done with it.
    #[cfg(not(target_family = "wasm"))]
    server: server::Server,
    #[cfg(not(target_family = "wasm"))]
    waker: Waker,
    /// Games cached from the active native `emuserver` session.
    #[cfg(not(target_family = "wasm"))]
    pub server_games: Vec<crate::remote::RemoteGame>,
    /// Background remote markdown documentation fetcher & cache (`Settings -> Docs`).
    #[cfg(not(target_family = "wasm"))]
    docs_worker: crate::docs_viewer::DocsWorker,
}

impl Front {
    /// Creates the combined view with persisted settings applied to the home screen.
    pub fn new(mut home: Home, settings: Settings, data: PathBuf, android: bool) -> Self {
        // What the app always decodes; with a server, it looks for more (`find_stream_decodes`).
        #[cfg(not(target_family = "wasm"))]
        crate::core_settings::set_stream_decodes(forge_stream::caps::Decodes::openh264());
        crate::i18n::apply(settings.language.as_deref());
        home.set_layout(settings.view);
        home.set_theme_spec(settings.theme.clone());
        home.set_provider(settings.provider);
        if let Some(meta) = &mut home.meta {
            meta.set_sgdb_options(settings.sgdb_options());
        }
        home.set_arcade(settings.arcade_provider, settings.arcade_art);
        home.set_regions(settings.regions.clone());
        home.set_favorites(settings.favorites.clone());
        home.set_kids_games(settings.kids_games.clone());
        home.search_limit_to_tab = settings.search_limit_to_tab;
        home.set_hide_unidentified(settings.hide_unidentified);
        home.set_sort_mode(settings.sort_mode);
        home.ask_version_on_launch = settings.ask_version_on_launch;
        home.pinned_versions = settings.pinned_versions.clone();
        home.wrap_navigation = settings.nav.wrap_navigation;
        home.is_fullscreen = settings.fullscreen;
        home.mobile_mode = settings.mobile_mode;
        home.ports = settings.port_tunings();
        #[cfg(not(target_family = "wasm"))]
        {
            home.room_devices = (settings.room_mic.clone(), settings.room_camera.clone());
        }
        home.frontend_data = data.clone();
        home.pending_reports = crate::report::load_pending(&data).len();
        #[cfg(not(target_family = "wasm"))]
        {
            let keep: Vec<&str> = settings.servers.iter().map(|s| s.id.as_str()).collect();
            let freed = crate::server_sync::prune_orphan_caches(&data, &keep);
            if freed > 0 {
                log::info!(
                    target: "server",
                    "pruned {} of orphaned server cache",
                    crate::saves::format_bytes(freed)
                );
            }
        }
        #[cfg(not(target_family = "wasm"))]
        if !settings.core_channels.is_empty() {
            let _ =
                crate::cores::reload_from_disk_with_channels(&data, &[], &settings.core_channels);
        }
        let updater = crate::cores::CoreUpdater::with_own_dirs(
            data.clone(),
            Vec::new(),
            settings.core_channels.clone(),
        );
        #[cfg(not(target_family = "wasm"))]
        let docs_worker = crate::docs_viewer::DocsWorker::new(data.clone());
        let last_updater_version = updater.version();
        home.core_phase = updater.snapshot().phase;
        let last_loaded_gen = crate::cores::loaded_generation();
        let display =
            DisplayMetrics { scale: 1.0, insets: [0.0; 4], touch: android, dark_mode: None };
        let mut view = SetupView::default();
        view.display = display;
        home.display = display;
        home.system_keyboard = android;
        Self {
            home,
            settings,
            data,
            android,
            display,
            setup: None,
            view,
            text: Text::new(),
            changed: true,
            fullscreen: None,
            pick: None,
            #[cfg(target_os = "android")]
            scan: false,
            picking: None,
            last_input: InputSource::MouseKeyboard,
            updater,
            last_updater_version,
            last_loaded_gen,
            switching_channel: None,
            restart_required: Vec::new(),
            wants_quit_for_restart: false,
            window_cmd: None,
            last_caret_visible: true,
            last_spinner_tick: 0,
            rescan_notice: None,
            rescan_started: None,
            rescan_expires: None,
            last_rescan_tick: 0,
            #[cfg(not(target_family = "wasm"))]
            local_rescan: None,
            #[cfg(target_family = "wasm")]
            settings_dirty: false,
            #[cfg(target_family = "wasm")]
            rescan_requested: false,
            server_mode: false,
            server_info: crate::setup::ServerInfo::default(),
            pending_actions: Vec::new(),
            hotkeys_text: forge_app::hotkeys::Hotkeys::default().text(),
            hotkeys_dirty: false,
            was_on_server: false,
            was_on_cores: false,
            checking_cores_feedback: false,
            #[cfg(not(target_family = "wasm"))]
            server: server::Server::default(),
            #[cfg(not(target_family = "wasm"))]
            waker: Waker::none(),
            #[cfg(not(target_family = "wasm"))]
            server_games: Vec::new(),
            #[cfg(not(target_family = "wasm"))]
            docs_worker,
        }
    }

    /// Loads persisted `hotkeys.txt` text from `emuserver` into `Front` and any open Settings view.
    pub fn set_hotkeys_text(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        let parsed = forge_app::hotkeys::Hotkeys::parse(text);
        self.hotkeys_text = parsed.text();
        if let Some(setup) = &mut self.setup {
            setup.controller_editor.hotkeys = parsed;
            setup.controller_editor.hotkeys_dirty = false;
        }
        self.changed = true;
    }

    /// Returns updated `hotkeys.txt` text whenever a hotkey changed in Settings -> Controllers -> Hotkeys.
    pub fn take_hotkeys_text(&mut self) -> Option<String> {
        if let Some(setup) = &mut self.setup
            && setup.controller_editor.hotkeys_dirty
        {
            setup.controller_editor.hotkeys_dirty = false;
            self.hotkeys_text = setup.controller_editor.hotkeys.text();
            self.hotkeys_dirty = true;
        }
        self.hotkeys_dirty.then(|| {
            self.hotkeys_dirty = false;
            self.hotkeys_text.clone()
        })
    }

    /// Updates live `emuserver` status inside the open Settings view (if open) and cache.
    pub fn set_server_info(&mut self, mut info: crate::setup::ServerInfo) {
        // The sign-in settings are asked for by themselves, and stay while it is the same server.
        let before = &mut self.server_info;
        let minted_new_key =
            info.last_created_key.is_some() && info.last_created_key != before.last_created_key;
        if info.signin.is_none() && info.is_admin && info.public_url == before.public_url {
            info.signin = before.signin.take();
        }
        if let Some(si) = &mut info.signin {
            for login in &mut si.logins {
                if let Some(prof) = info.profiles.iter().find(|p| p.id == login.profile_id) {
                    login.is_admin = prof.is_admin;
                    login.role = if prof.is_admin || login.provider_admin {
                        crate::access::AccessRole::Admin
                    } else {
                        prof.role
                    };
                }
            }
        }
        self.home.set_permissions(info.permissions.clone());
        self.home.set_kids_games(info.kids_games.clone());
        self.server_info = info.clone();
        if let Some(setup) = &mut self.setup {
            setup.facts.server_mode = self.server_mode;
            setup.facts.server_info = info;
            setup.note_server_accounts();
            if minted_new_key && setup.category == Category::Server {
                setup.qr_open = true;
            }
        }
        self.changed = true;
    }

    /// Shows the server's sign-in settings and logins, with what to say of what was done to them.
    pub fn set_server_signin(&mut self, view: crate::signin::SignInView, note: Option<String>) {
        let mut info = view.shown(&self.server_info.profiles);
        info.status = note.clone();
        self.server_info.signin = Some(info);
        if let Some(setup) = &mut self.setup {
            setup.facts.server_info = self.server_info.clone();
            if note.is_some() {
                setup.said = note;
            }
        }
        self.changed = true;
    }

    /// Drains queued JSON actions (scrape, credentials, server admin) for the host to execute.
    pub fn take_pending_actions(&mut self) -> Vec<String> {
        let asks = self.home.rooms.take_asks();
        let asks = asks.iter().filter_map(|ask| serde_json::to_string(ask).ok());
        self.pending_actions.extend(asks);
        std::mem::take(&mut self.pending_actions)
    }

    /// Delivers the result of an IGDB credential test executed remotely by `emuserver`.
    pub fn apply_igdb_test(&mut self, res: Result<String, String>) {
        if let Some(setup) = &mut self.setup {
            setup.apply_igdb_test(res);
        }
        self.changed = true;
    }

    /// Delivers a documentation markdown fetch result from an external host (such as the
    /// `emuserver` WASM browser bridge) back into `Settings -> Docs`.
    ///
    /// `cache` matches `emuserver`'s `X-Docs-Cache` header (`"hit"`, `"miss"`, `"stale"`, or `""`).
    pub fn apply_doc_fetch_result(
        &mut self,
        repo: &str,
        path: &str,
        is_summary: bool,
        result: Result<&str, &str>,
        cache: &str,
    ) {
        let reply = crate::docs_viewer::reply_from_result(repo, path, is_summary, result, cache);
        if let Some(setup) = &mut self.setup {
            setup.docs.apply_reply(reply);
        }
        self.changed = true;
    }

    #[cfg(any(target_family = "wasm", test))]
    fn queue_wasm_doc_fetch(&mut self, req: &crate::docs_viewer::DocsRequest) {
        let Some(clean_path) = crate::docs_viewer::sanitize_doc_path(&req.path) else {
            self.apply_doc_fetch_result(
                &req.repo,
                &req.path,
                req.is_summary,
                Err("Invalid documentation path"),
                "",
            );
            return;
        };
        let ask = serde_json::json!({
            "action": "docs_fetch",
            "repo": req.repo,
            "path": clean_path,
            "is_summary": req.is_summary,
            "refresh": req.force_refresh,
        });
        self.pending_actions.push(ask.to_string());
    }

    /// Delivers the result of a SteamGridDB credential test executed remotely by `emuserver`.
    pub fn apply_sgdb_test(&mut self, res: Result<String, String>) {
        if let Some(setup) = &mut self.setup {
            setup.apply_sgdb_test(res);
        }
        self.changed = true;
    }

    /// Returns updated `settings.txt` text whenever a setting changed in the browser.
    #[cfg(target_family = "wasm")]
    pub fn take_settings_text(&mut self) -> Option<String> {
        self.settings_dirty.then(|| {
            self.settings_dirty = false;
            self.settings.text()
        })
    }

    /// Returns `true` if the user triggered a library rescan from the UI on WebAssembly.
    #[cfg(target_family = "wasm")]
    pub fn take_rescan_requested(&mut self) -> bool {
        std::mem::take(&mut self.rescan_requested)
    }

    /// Opens or closes Settings (used by the Xbox / Guide button on controllers).
    pub fn toggle_settings(&mut self) {
        if self.setup.is_some() {
            self.setup = None;
            self.home.mark_changed();
        } else {
            self.open_settings(None);
        }
        self.changed = true;
    }

    /// What the screens of saves ask of the server (or local IndexedDB host on WASM).
    pub fn take_save_asks(&mut self) -> Vec<SaveAsk> {
        let mut all = std::mem::take(&mut self.home.save_asks);
        if let Some(setup) = &mut self.setup {
            all.append(&mut setup.saves.asks);
        }
        #[cfg(not(target_family = "wasm"))]
        if self.server_mode && !self.home.permissions.allow_save_sync {
            return Vec::new();
        }
        all
    }

    /// The saves of the game of a file on the server came, or why they did not.
    pub fn saves_came(&mut self, file: &str, saves: Result<Vec<Save>, String>) {
        let open = self.setup.as_mut().and_then(|setup| setup.saves.picker.as_mut());
        for picker in open.into_iter().chain(&mut self.home.save_picker) {
            if picker.file == file {
                picker.came(saves.clone());
            }
        }
        self.changed = true;
    }

    /// All saves on the server came, or why they did not.
    pub fn all_saves_came(&mut self, saves: Result<Vec<SavedGame>, String>) {
        if let Some(setup) = &mut self.setup {
            setup.saves.server = Some(saves);
        }
        self.changed = true;
    }

    /// Marks `Front` dirty so the browser host redraws on the next frame.
    #[cfg(target_family = "wasm")]
    pub fn mark_changed(&mut self) {
        self.changed = true;
        self.home.mark_changed();
    }

    /// The server has other cores now.
    #[cfg(target_family = "wasm")]
    pub fn cores_changed(&mut self) {
        if let Some(setup) = &mut self.setup {
            let cores = self.updater.snapshot();
            let waits = |all: &crate::cores::UpdateSnapshot| all.cores.values().any(|c| c.updating);
            if waits(&setup.facts.core_snapshot) && !waits(&cores) {
                setup.said = Some("The server has the core now.".into());
            }
            setup.facts.core_snapshot = cores;
            self.view.clear_core_summaries();
        }
        self.mark_changed();
    }

    /// Goes back one step that a person sees: to the settings' list of pages alone is none.
    pub fn back(&mut self) -> Flow {
        let in_page = |front: &Self| front.setup.as_ref().is_some_and(|s| !s.sidebar_focus);
        let was_in_page = in_page(self);
        let flow = self.press(Button::East);
        if was_in_page && self.setup.is_some() && !in_page(self) {
            return self.press(Button::East);
        }
        flow
    }

    /// Whether there is something to go back from: the settings, or what is open over the library.
    pub fn goes_back(&self) -> bool {
        self.setup.is_some() || self.home.goes_back()
    }

    /// What the QR code that is shown says, and whether it is the link for a browser.
    fn qr_text(&self) -> Option<(String, bool)> {
        let info = &self.server_info;
        let link = self.setup.as_ref().is_some_and(|setup| setup.qr_browser_mode);
        let link = link.then(|| info.last_created_browser_url.clone()).flatten();
        let browser = link.is_some();
        let text = link.or_else(|| info.last_created_qr.clone());
        Some((text.or_else(|| info.last_created_key.clone())?, browser))
    }

    /// Lists the app's own folders again, unless a server's library is shown.
    fn rescan_own(&mut self) {
        #[cfg(not(target_family = "wasm"))]
        if self.shows_server() || self.home.source.is_some() {
            self.sync_server();
            return;
        }
        let folders = places::folders(&self.settings, &self.data);
        self.home.rescan(&folders);
    }

    /// Marks a library rescan (local or server) as actively running, showing an immediate
    /// animated notification strip inside Settings and on the Rescan button/row.
    pub(crate) fn begin_rescan(&mut self, label: impl Into<String>) {
        let label = label.into();
        let notice = crate::meta_ui::RescanNotice::Running { label: label.clone() };
        self.rescan_notice = Some(notice.clone());
        self.rescan_started = Some(Instant::now());
        self.rescan_expires = None;
        self.last_rescan_tick = 0;
        if let Some(setup) = &mut self.setup {
            setup.facts.rescan_notice = Some(notice);
            setup.facts.rescan_phase_secs = 0.0;
            setup.said = Some(label);
        } else {
            self.home.say(label);
        }
        self.changed = true;
    }

    /// Records completion (or failure) of a library rescan, keeping the status notification strip
    /// visible for several seconds inside Settings and refreshing folder/game counts.
    pub(crate) fn finish_rescan(&mut self, message: String, is_error: bool) {
        const RESCAN_NOTICE_TTL: std::time::Duration = std::time::Duration::from_secs(6);
        let notice = crate::meta_ui::RescanNotice::Done { message: message.clone(), is_error };
        self.rescan_notice = Some(notice.clone());
        self.rescan_started = None;
        self.rescan_expires = Some(Instant::now() + RESCAN_NOTICE_TTL);
        if self.setup.is_some() {
            let facts = self.facts();
            if let Some(setup) = &mut self.setup {
                setup.facts = facts;
                setup.facts.rescan_notice = Some(notice);
                setup.said = Some(message);
            }
        } else {
            self.home.say(message);
        }
        self.changed = true;
    }

    /// Applies a server rescan status update from a WASM/browser host (`POST /api/server/rescan`
    /// response or SSE `"rescan"` event) or native SSE stream.
    ///
    /// `status` is `"scanning"`, `"complete"`, or `"error"`.
    pub fn apply_server_rescan_status(
        &mut self,
        status: &str,
        total: Option<usize>,
        added: Option<usize>,
        removed: Option<usize>,
        message: Option<String>,
    ) {
        let trimmed = message.as_deref().map(str::trim).filter(|m| !m.is_empty());
        match status {
            "scanning" => {
                self.begin_rescan(trimmed.unwrap_or("Rescanning server folders..."));
            }
            "error" => {
                let msg = trimmed.map_or_else(
                    || "Rescan failed".to_owned(),
                    |m| {
                        if m.to_ascii_lowercase().starts_with("rescan failed") {
                            m.to_owned()
                        } else {
                            format!("Rescan failed: {m}")
                        }
                    },
                );
                self.finish_rescan(msg, true);
            }
            _ => {
                let msg = if let Some(m) = trimmed {
                    m.to_owned()
                } else {
                    crate::library::RescanSummary {
                        total: total.unwrap_or(self.home.library.games.len()),
                        added: added.unwrap_or(0),
                        removed: removed.unwrap_or(0),
                        warnings: Vec::new(),
                    }
                    .format_message()
                };
                self.finish_rescan(msg, false);
            }
        }
    }

    /// Applies feedback from `POST /api/cores/refresh` or `POST /api/cores/check` delivered by
    /// the browser host (`emuserver`).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_server_cores_status(
        &mut self,
        kind: &str,
        ok: bool,
        manual: bool,
        online: bool,
        count: usize,
        added: usize,
        updated: usize,
        removed: usize,
        updated_names: &[String],
        error: Option<&str>,
    ) {
        let Some(setup) = &mut self.setup else { return };
        let msg = if kind == "refresh" {
            if !ok {
                let err = error.unwrap_or("request failed");
                Some(crate::i18n::tf("settings.cores.update_check_failed", &[("error", err)]))
            } else if manual || added + updated + removed > 0 {
                Some(crate::cores::format_disk_refresh_feedback(count, added, updated, removed))
            } else {
                None
            }
        } else if !ok {
            let err = error.unwrap_or("request failed");
            Some(crate::i18n::tf("settings.cores.update_check_failed", &[("error", err)]))
        } else if !online {
            Some(crate::i18n::t("settings.cores.updates_disabled").into())
        } else if !updated_names.is_empty() {
            Some(crate::i18n::tf(
                "settings.cores.updated_cores",
                &[("count", &updated_names.len().to_string()), ("list", &updated_names.join(", "))],
            ))
        } else if let Some(err) = error.filter(|e| !e.trim().is_empty()) {
            Some(crate::i18n::tf("settings.cores.update_check_failed", &[("error", err)]))
        } else {
            Some(crate::i18n::tf("settings.cores.all_up_to_date", &[("count", &count.to_string())]))
        };
        if let Some(msg) = msg {
            setup.said = Some(msg);
            self.changed = true;
        }
    }

    /// Starts a user-triggered local ROM folder rescan on a background thread so Settings shows
    /// immediate scanning feedback and reports exact added/removed/total counts on completion.
    fn start_local_rescan(&mut self) {
        #[cfg(target_family = "wasm")]
        {
            self.apply(Effect::ServerRescan);
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        {
            if self.shows_server() || self.home.source.is_some() {
                self.apply(Effect::ServerRescan);
                return;
            }
            if self.local_rescan.is_some() {
                return;
            }
            self.begin_rescan("Scanning game folders...");
            let folders = places::folders(&self.settings, &self.data);
            let mut check_roots: Vec<PathBuf> = self
                .settings
                .rom_roots
                .iter()
                .filter_map(places::root)
                .chain(self.settings.folders.iter().filter_map(|f| places::root(&f.place)))
                .collect();
            check_roots.sort();
            check_roots.dedup();
            let (tx, rx) = std::sync::mpsc::channel();
            let waker = self.waker.clone();
            let spawned =
                std::thread::Builder::new().name("local-rescan".into()).spawn(move || {
                    let walk = crate::library::walk_folders(&folders, &check_roots);
                    let _ = tx.send(walk);
                    waker.wake();
                });
            match spawned {
                Ok(_) => self.local_rescan = Some(rx),
                Err(e) => {
                    self.finish_rescan(format!("Rescan failed: {e}"), true);
                }
            }
        }
    }

    #[allow(dead_code)]
    fn note_restart_required(&mut self, setting: impl Into<String>) {
        let name = setting.into();
        if !self.restart_required.contains(&name) {
            self.restart_required.push(name);
        }
    }

    fn needed_emulators(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .home
            .library
            .games
            .iter()
            .filter_map(|g| SYSTEMS.get(g.system).and_then(|s| s.emulator_id()))
            .map(str::to_owned)
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn trigger_core_sync(&self) {
        if !self.android {
            self.updater.sync_async(self.needed_emulators(), self.settings.core_channels.clone());
        }
    }

    fn facts(&self) -> Facts {
        let folders = places::folders(&self.settings, &self.data);
        let games = &self.home.library.games;
        let counts: Vec<(PathBuf, usize)> = folders
            .iter()
            .map(|(system, root)| {
                let count =
                    games.iter().filter(|g| g.system == *system && g.path.starts_with(root));
                (root.clone(), count.count())
            })
            .collect();
        let count_of = |p: &std::path::Path| -> usize {
            counts.iter().find(|(r, _)| r == p).map_or(0, |(_, c)| *c)
        };
        let rom_root_summaries: Vec<(Place, String, String)> = self
            .settings
            .rom_roots
            .iter()
            .map(|place| {
                let label = places::name(place);
                let summary = if let Some(root_path) = places::root(place) {
                    let discovered = places::discover_in_root_named(&root_path, Some(&label));
                    let total: usize =
                        discovered.iter().map(|(_, sub)| count_of(sub.as_path())).sum();
                    let games_str = match total {
                        0 => "no games".to_owned(),
                        1 => "1 game".to_owned(),
                        n => format!("{} games", crate::library::format_count(n)),
                    };
                    if discovered.is_empty() {
                        "No console detected".to_owned()
                    } else if discovered.len() == 1 && discovered[0].1 == root_path {
                        format!("{}  -  {games_str}", SYSTEMS[discovered[0].0].name)
                    } else {
                        format!("{} systems  -  {games_str}", discovered.len())
                    }
                } else {
                    "Game folder".to_owned()
                };
                (place.clone(), label, summary)
            })
            .collect();
        let place_names: Vec<(Place, String)> = self
            .settings
            .folders
            .iter()
            .map(|f| (f.place.clone(), places::name(&f.place)))
            .collect();
        let mut system_counts = vec![0usize; SYSTEMS.len()];
        let mut game_titles = std::collections::HashMap::new();
        for g in games {
            if let Some(slot) = system_counts.get_mut(g.system) {
                *slot += 1;
            }
            let title = g.name();
            if let Some(id) = &g.identity {
                game_titles.insert(id.id.clone(), title.clone());
            }
            if let Some(stem) = g.path.file_stem().and_then(|s| s.to_str()) {
                game_titles.entry(stem.to_owned()).or_insert(title);
            }
        }
        let mut owned_systems: Vec<usize> = games.iter().map(|g| g.system).collect();
        owned_systems.sort_unstable();
        owned_systems.dedup();
        let regvault_today = self.home.meta.as_ref().map_or(0, Meta::regvault_today);
        let regvault_limit = self.home.meta.as_ref().map_or(1000, Meta::regvault_limit);
        let core_snapshot = self.updater.snapshot();
        let pending_reports = crate::report::load_pending(&self.data);
        #[cfg(not(target_family = "wasm"))]
        let server_info = {
            let mut info = self.server_info.clone();
            let stats = crate::server_sync::disk_cache_stats(&self.data, None);
            crate::server_sync::apply_cache_stats(&mut info, stats);
            info
        };
        #[cfg(target_family = "wasm")]
        let server_info = self.server_info.clone();
        Facts {
            data: self.data.clone(),
            android: self.android,
            is_fullscreen: self.home.is_fullscreen,
            is_maximized: self.home.is_maximized,
            counts,
            rom_root_summaries,
            place_names,
            system_counts,
            id_counts: self.home.library.id_counts(),
            owned_systems,
            regvault_today,
            regvault_limit,
            core_snapshot,
            scan_banner: crate::shells::scan_of(&self.home),
            rescan_notice: self.rescan_notice.clone(),
            rescan_phase_secs: self.rescan_started.map_or(0.0, |t| t.elapsed().as_secs_f32()),
            pending_reports,
            restart_required: self.restart_required.clone(),
            game_titles,
            server_mode: self.server_mode,
            server_info,
        }
    }

    pub(crate) fn open_settings(&mut self, category: Option<Category>) {
        self.home.wants_settings = false;
        self.home.wants_meta_settings = false;
        self.home.wants_add_rom_folder = false;
        let mode = match self.last_input {
            InputSource::Gamepad => ControlUiMode::Gamepad,
            InputSource::MouseKeyboard => ControlUiMode::Gui,
        };
        let mut setup = Setup::with_mode(self.facts(), mode);
        if self.server_mode && !self.hotkeys_text.is_empty() {
            setup.controller_editor.hotkeys =
                forge_app::hotkeys::Hotkeys::parse(&self.hotkeys_text);
            setup.controller_editor.hotkeys_dirty = false;
        }
        if let Some(cat) = category {
            setup.set_category(cat, &self.settings);
        }
        self.setup = Some(setup);
        self.view.reset_navigation();
        self.view.display = self.display;
        self.view.anim.trigger(self.home.gpu_accelerated);
        self.was_on_cores = category == Some(Category::Cores);
        if self.was_on_cores && !self.android {
            self.apply(Effect::RefreshCores { manual: false });
        }
        self.changed = true;
    }

    fn open_add_rom_root(&mut self) {
        self.home.wants_add_rom_folder = false;
        if self.server_mode {
            self.apply(Effect::ServerAddFolder(String::new()));
            return;
        }
        if self.android {
            self.pick = Some(PickTarget::RomRoot);
            self.changed = true;
            return;
        }
        self.open_settings(Some(Category::Library));
        if let Some(setup) = &mut self.setup {
            setup.open_browse_root();
        }
    }

    fn keep(&mut self) {
        #[cfg(target_family = "wasm")]
        {
            self.settings_dirty = true;
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        if let Err(e) = self.settings.write(&self.data) {
            let why = format!("The settings cannot be kept: {e}");
            log::error!(target: "app", "{why}");
            if let Some(setup) = &mut self.setup {
                setup.said = Some(why);
            }
        }
    }

    fn handle_igdb_test(&mut self, res: Result<String, String>) {
        let res = match res {
            Ok(msg) => {
                let switched = self.settings.provider != ProviderChoice::Igdb;
                self.settings.provider = ProviderChoice::Igdb;
                self.home.set_provider(ProviderChoice::Igdb);
                if switched {
                    self.keep();
                    Ok(format!("{msg}; set as default provider"))
                } else {
                    Ok(msg)
                }
            }
            Err(err) => Err(err),
        };
        if let Some(setup) = &mut self.setup {
            setup.apply_igdb_test(res);
        } else if let Ok(msg) = res {
            self.home.say(msg);
        }
        self.changed = true;
    }

    fn handle_sgdb_test(&mut self, res: Result<String, String>) {
        if let Some(setup) = &mut self.setup {
            setup.apply_sgdb_test(res);
        } else if let Ok(msg) = res {
            self.home.say(msg);
        }
        self.changed = true;
    }

    fn apply(&mut self, effect: Effect) {
        self.changed = true;
        match effect {
            Effect::None => return,
            Effect::Close => {
                self.setup = None;
                return;
            }
            Effect::PickRomRoot => {
                self.pick = Some(PickTarget::RomRoot);
                return;
            }
            Effect::PickFolder(system) => {
                self.pick = Some(PickTarget::System(system));
                return;
            }
            Effect::Folders => {
                self.rescan_own();
                self.trigger_core_sync();
                let facts = self.facts();
                if let Some(setup) = &mut self.setup {
                    setup.facts = facts;
                }
            }
            Effect::RescanLocal => {
                self.start_local_rescan();
                return;
            }
            Effect::View => self.home.set_layout(self.settings.view),
            Effect::Scheme => self.home.set_theme_spec(self.settings.theme.clone()),
            Effect::Language => {
                crate::i18n::apply(self.settings.language.as_deref());
                self.home.mark_changed();
            }
            Effect::Regions => self.home.set_regions(self.settings.regions.clone()),
            Effect::SearchLimit => {
                self.home.search_limit_to_tab = self.settings.search_limit_to_tab;
            }
            Effect::HideUnidentified => {
                self.home.set_hide_unidentified(self.settings.hide_unidentified);
            }
            Effect::SortMode => {
                self.home.set_sort_mode(self.settings.sort_mode);
            }
            Effect::AskVersionOnLaunch => {
                self.home.ask_version_on_launch = self.settings.ask_version_on_launch;
            }
            Effect::PinnedVersions => {
                self.home.pinned_versions = self.settings.pinned_versions.clone();
            }
            Effect::Fullscreen => {
                self.home.is_fullscreen = self.settings.fullscreen;
                self.fullscreen = Some(self.settings.fullscreen);
            }
            Effect::MobileMode => {
                self.home.mobile_mode = self.settings.mobile_mode;
                if !self.settings.mobile_mode {
                    self.home.touch = false;
                }
            }
            Effect::Online => self.home.set_online(self.settings.online),
            Effect::Provider => self.home.set_provider(self.settings.provider),
            Effect::Ports => {
                self.home.ports = self.settings.port_tunings();
            }
            Effect::Nav => {
                self.home.wrap_navigation = self.settings.nav.wrap_navigation;
            }
            Effect::SwitchCoreChannel(emu_id) => {
                let Some(next) = crate::cores::next_choice(&self.settings, &emu_id) else { return };
                if cfg!(target_family = "wasm") {
                    let action = "server_core_channel";
                    let ask = serde_json::json!({ "action": action, "id": emu_id, "channel": next.map_or("own", crate::cores::Channel::as_str) });
                    self.pending_actions.push(ask.to_string());
                    if let Some(setup) = &mut self.setup {
                        let what = crate::cores::choice_label(next);
                        setup.said = Some(format!("The server gets {emu_id} ({what})..."));
                    }
                    return;
                }
                match next {
                    None => {
                        self.settings.core_channels.remove(&emu_id);
                        self.switching_channel = None;
                        self.updater.switch_channel_or_own_async(emu_id.clone(), None);
                        self.home.refresh_system_icons();
                        crate::controllers::invalidate_dynamic_specs();
                        self.view.clear_art();
                        self.view.clear_core_summaries();
                        let facts = self.facts();
                        if let Some(setup) = &mut self.setup {
                            setup.facts = facts;
                            setup.said = Some(format!("Switched {emu_id} to Own Build live"));
                        }
                    }
                    Some(channel) => {
                        self.settings.core_channels.insert(emu_id.clone(), channel);
                        self.switching_channel = Some((emu_id.clone(), channel));
                        self.updater.switch_channel_or_own_async(emu_id.clone(), Some(channel));
                        let facts = self.facts();
                        if let Some(setup) = &mut self.setup {
                            setup.facts = facts;
                            setup.said = Some(format!(
                                "Switching {emu_id} to {} channel live...",
                                channel.label()
                            ));
                        }
                    }
                }
            }
            Effect::RestoreGeneralDefaults => {
                self.home.set_layout(self.settings.view);
                self.home.set_theme_spec(self.settings.theme.clone());
                self.home.set_regions(self.settings.regions.clone());
                self.home.ask_version_on_launch = self.settings.ask_version_on_launch;
                self.home.pinned_versions = self.settings.pinned_versions.clone();
                self.home.set_online(self.settings.online);
                self.home.set_provider(self.settings.provider);
                self.home.set_arcade(self.settings.arcade_provider, self.settings.arcade_art);
                self.home.is_fullscreen = self.settings.fullscreen;
                self.home.mobile_mode = self.settings.mobile_mode;
                self.home.ports = self.settings.port_tunings();
                self.home.wrap_navigation = self.settings.nav.wrap_navigation;
                self.fullscreen = Some(self.settings.fullscreen);
                self.trigger_core_sync();
            }
            Effect::RestoreGamepadDefaults => {
                self.home.ports = self.settings.port_tunings();
                self.home.wrap_navigation = self.settings.nav.wrap_navigation;
            }
            Effect::RestartApp => {
                self.keep();
                #[cfg(not(any(target_os = "android", target_os = "ios")))]
                if let Ok(exe) = std::env::current_exe() {
                    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
                    if let Err(e) = std::process::Command::new(exe).args(args).spawn() {
                        if let Some(setup) = &mut self.setup {
                            setup.said = Some(format!("Could not relaunch automatically: {e}"));
                        }
                        return;
                    }
                }
                self.wants_quit_for_restart = true;
                return;
            }
            Effect::RefreshCores { manual } => {
                if cfg!(target_family = "wasm") {
                    if manual && let Some(setup) = &mut self.setup {
                        setup.said = Some(crate::i18n::t("settings.cores.refreshing").into());
                    }
                    let ask =
                        serde_json::json!({ "action": "server_refresh_cores", "manual": manual });
                    self.pending_actions.push(ask.to_string());
                    return;
                }
                let scan = self.updater.refresh_from_disk();
                let snap = self.updater.snapshot();
                self.home.core_phase = snap.phase.clone();
                if scan.changed() {
                    self.home.refresh_system_icons();
                    crate::controllers::invalidate_dynamic_specs();
                    self.view.clear_art();
                }
                self.view.clear_core_summaries();
                if let Some(setup) = &mut self.setup {
                    setup.facts.core_snapshot = snap;
                    if manual || scan.changed() {
                        setup.said = Some(scan.format_feedback());
                    }
                }
                return;
            }
            Effect::CheckCoreUpdates => {
                if cfg!(target_family = "wasm") {
                    self.pending_actions.push(r#"{"action":"server_check_cores"}"#.into());
                    if let Some(setup) = &mut self.setup {
                        setup.said = Some(crate::i18n::t("settings.cores.checking_updates").into());
                    }
                    return;
                }
                self.checking_cores_feedback = true;
                self.trigger_core_sync();
                if let Some(setup) = &mut self.setup {
                    setup.said = Some(crate::i18n::t("settings.cores.checking_updates").into());
                }
                return;
            }
            Effect::FilePendingReport(idx) => {
                let pending = crate::report::load_pending(&self.data);
                if let Some(rep) = pending.get(idx).cloned() {
                    let _ = crate::report::remove_pending(&self.data, idx);
                    let url = crate::report::github_issue_url(&rep);
                    let opened = if cfg!(target_family = "wasm") {
                        let ask = serde_json::json!({ "action": "open", "url": url });
                        self.pending_actions.push(ask.to_string());
                        Ok(())
                    } else {
                        crate::report::open_browser(&url)
                    };
                    let msg = match opened {
                        Ok(()) => match rep.kind {
                            crate::report::ReportKind::Compatibility => {
                                format!("Opened compatibility report for {}", rep.game_title)
                            }
                            crate::report::ReportKind::Bug => {
                                format!("Opened bug report for {}", rep.game_title)
                            }
                        },
                        Err(e) => format!("Could not open browser: {e}"),
                    };
                    self.home.pending_reports = crate::report::load_pending(&self.data).len();
                    let facts = self.facts();
                    if let Some(setup) = &mut self.setup {
                        setup.facts = facts;
                        setup.said = Some(msg);
                    }
                }
                return;
            }
            Effect::OpenUrl(url) => {
                let opened = if cfg!(target_family = "wasm") {
                    if url.starts_with("https://") {
                        let ask = serde_json::json!({ "action": "open", "url": url });
                        self.pending_actions.push(ask.to_string());
                        Ok(())
                    } else {
                        Err("refusing to open non-HTTPS URL".into())
                    }
                } else {
                    crate::report::open_browser(&url)
                };
                let msg = match opened {
                    Ok(()) => format!("Opened {url}"),
                    Err(e) => format!("Visit {url} ({e})"),
                };
                if let Some(setup) = &mut self.setup {
                    setup.said = Some(msg);
                }
                return;
            }
            Effect::DocsScroll(cmd) => {
                self.view.apply_docs_scroll(cmd);
                self.changed = true;
                return;
            }
            Effect::FetchDoc(mut req) => {
                self.view.apply_docs_scroll(crate::docs_viewer::DocsScroll::Top);
                #[cfg(not(target_family = "wasm"))]
                {
                    if let Some(srv) = self.server() {
                        req.server =
                            Some(crate::docs_viewer::DocsServer { url: srv.url, key: srv.key });
                    }
                    self.docs_worker.fetch(req);
                }
                #[cfg(target_family = "wasm")]
                {
                    let _ = &mut req;
                    self.queue_wasm_doc_fetch(&req);
                }
                self.changed = true;
                return;
            }
            Effect::OpenFolder(path) => {
                let _ = std::fs::create_dir_all(&path);
                let res = open_local_folder(&path);
                if let Some(setup) = &mut self.setup {
                    setup.said = Some(match res {
                        Ok(()) => format!("Opened {}", path.display()),
                        Err(e) => format!("Folder: {} ({e})", path.display()),
                    });
                }
                return;
            }
            Effect::SaveCredentials => {
                if let Some(setup) = &self.setup {
                    let mut creds = Credentials::read(&self.data);
                    creds.igdb_client_id = setup.igdb_client_id.trim().to_owned();
                    creds.igdb_client_secret = setup.igdb_client_secret.trim().to_owned();
                    creds.steamgriddb_api_key = setup.sgdb_api_key.trim().to_owned();
                    let _ = creds.write(&self.data);
                    if let Some(meta) = &self.home.meta {
                        meta.reload_credentials();
                    }
                }
                return;
            }
            Effect::TestIgdb { client_id, client_secret } => {
                if let Some(meta) = &mut self.home.meta {
                    meta.test_igdb(client_id, client_secret);
                } else if let Some(setup) = &mut self.setup {
                    setup.apply_igdb_test(Err("Metadata worker is not active".into()));
                }
                return;
            }
            Effect::TestSteamGridDb { api_key } => {
                if let Some(meta) = &mut self.home.meta {
                    meta.test_steamgriddb(api_key);
                } else if let Some(setup) = &mut self.setup {
                    setup.apply_sgdb_test(Err("Metadata worker is not active".into()));
                }
                return;
            }
            Effect::SgdbOptions => {
                if let Some(meta) = &mut self.home.meta {
                    meta.set_sgdb_options(self.settings.sgdb_options());
                }
            }
            Effect::ArcadeProvider => {
                self.home.set_arcade(self.settings.arcade_provider, self.settings.arcade_art);
            }
            Effect::ArcadeArt => {
                self.home.set_arcade(self.settings.arcade_provider, self.settings.arcade_art);
                self.home.fetch_arcade_art();
            }
            Effect::ScrapeSystem(sys) => {
                self.home.scrape_system(sys, true);
                self.setup = None;
                return;
            }
            Effect::DeepScanLibrary => {
                let queued = self.home.deep_scan_library();
                if queued > 0 {
                    self.setup = None;
                } else {
                    let facts = self.facts();
                    if let Some(setup) = &mut self.setup {
                        setup.facts = facts;
                        setup.said =
                            Some("All games are already hash-verified or manually matched.".into());
                    }
                }
                return;
            }
            Effect::ServerRescan => {
                self.begin_rescan("Rescanning server folders...");
                #[cfg(not(target_family = "wasm"))]
                self.rescan_server();
                self.pending_actions.push(r#"{"action":"server_rescan"}"#.into());
                return;
            }
            Effect::ServerAddFolder(path) => {
                #[cfg(not(target_family = "wasm"))]
                self.on_the_servers_page();
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_add_folder", "path": path }).to_string(),
                );
                return;
            }
            Effect::ServerRemoveFolder(path) => {
                #[cfg(not(target_family = "wasm"))]
                {
                    let path = path.clone();
                    self.ask_server("Folder removed from the list", move |c| {
                        c.remove_folder(&path)
                    });
                }
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_remove_folder", "path": path })
                        .to_string(),
                );
                return;
            }
            Effect::ServerCreateKey(_) => {
                if let Some(setup) = &mut self.setup {
                    setup.open_create_app_key();
                }
                return;
            }
            Effect::ServerCreateKeyWith(req) => {
                #[cfg(not(target_family = "wasm"))]
                self.create_server_key(req.clone());
                let mut val = serde_json::to_value(&req).unwrap_or_else(|_| serde_json::json!({}));
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("action".into(), serde_json::json!("server_create_key"));
                }
                self.pending_actions.push(val.to_string());
                return;
            }
            Effect::ServerRevokeKey(id) => {
                #[cfg(not(target_family = "wasm"))]
                {
                    let id = id.clone();
                    self.ask_server("Key revoked", move |c| c.revoke_key(&id));
                }
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_revoke_key", "id": id }).to_string(),
                );
                return;
            }
            Effect::ServerScrapeMissing => {
                self.home.scrape_system(None, true);
                self.setup = None;
                return;
            }
            Effect::ServerOpenMetadata => {
                if let Some(setup) = &mut self.setup {
                    setup.set_category(Category::Metadata, &self.settings);
                }
                return;
            }
            Effect::ServerRefreshCache => {
                #[cfg(not(target_family = "wasm"))]
                {
                    let stats = crate::server_sync::disk_cache_stats(&self.data, None);
                    crate::server_sync::apply_cache_stats(&mut self.server_info, stats);
                    if let Some(setup) = &mut self.setup {
                        setup.facts.server_info = self.server_info.clone();
                    }
                    self.changed = true;
                }
                self.pending_actions.push(r#"{"action":"server_refresh_cache"}"#.into());
                return;
            }
            Effect::ServerClearCache => {
                let freed = self
                    .server_info
                    .cache_bytes
                    .max(self.setup.as_ref().map_or(0, |s| s.facts.server_info.cache_bytes));
                #[cfg(not(target_family = "wasm"))]
                let _ = crate::server_sync::clear_disk_cache(&self.data, None);
                self.server_info.cache_entries = 0;
                self.server_info.cache_bytes = 0;
                self.server_info.cache_cores_bytes = 0;
                self.server_info.cache_roms_bytes = 0;
                self.server_info.cache_art_bytes = 0;
                if let Some(setup) = &mut self.setup {
                    setup.facts.server_info = self.server_info.clone();
                    setup.said = Some(if freed > 0 {
                        format!("Cleared {} of server cache.", crate::saves::format_bytes(freed))
                    } else {
                        "Server cache is already empty.".into()
                    });
                }
                self.pending_actions.push(r#"{"action":"server_clear_cache"}"#.into());
                return;
            }
            Effect::ServerSignOut => {
                #[cfg(not(target_family = "wasm"))]
                {
                    self.settings.active_server = None;
                    let _ = self.settings.write(&self.data);
                    self.leave_server();
                }
                self.pending_actions.push(r#"{"action":"server_signout"}"#.into());
                return;
            }
            Effect::ServerPairWith(text) => {
                #[cfg(not(target_family = "wasm"))]
                self.pair(&text);
                #[cfg(target_family = "wasm")]
                let _ = text;
                return;
            }
            Effect::ServerPairScanQr => {
                #[cfg(target_os = "android")]
                {
                    if let Some(setup) = &mut self.setup {
                        setup.server_pair = None;
                    }
                    self.scan = true;
                }
                return;
            }
            Effect::ServerPairServer => {
                #[cfg(not(target_family = "wasm"))]
                {
                    if let Some(setup) = &mut self.setup {
                        setup.open_server_pair();
                    }
                }
                #[cfg(target_family = "wasm")]
                self.pending_actions.push(r#"{"action":"server_pair"}"#.into());
                return;
            }
            Effect::ServerSelectSource(id) => {
                #[cfg(not(target_family = "wasm"))]
                self.use_library(id.clone());
                #[cfg(target_family = "wasm")]
                {
                    self.settings.active_server = id.clone();
                }
                #[cfg(target_family = "wasm")]
                {
                    self.settings_dirty = true;
                }
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_select_source", "id": id }).to_string(),
                );
                if let Some(setup) = &mut self.setup {
                    setup.said = Some(match id {
                        None => "Switched to Local Library mode.".into(),
                        Some(sid) => format!("Connecting to server {sid}..."),
                    });
                }
                return;
            }
            Effect::ServerRemoveSaved(id) => {
                self.settings.servers.retain(|s| s.id != id);
                if self.settings.active_server.as_deref() == Some(id.as_str()) {
                    self.settings.active_server = None;
                    #[cfg(not(target_family = "wasm"))]
                    self.leave_server();
                }
                #[cfg(not(target_family = "wasm"))]
                {
                    let freed = crate::server_sync::disk_cache_stats(&self.data, Some(&id)).bytes;
                    let _ = crate::server_sync::clear_disk_cache(&self.data, Some(&id));
                    let stats = crate::server_sync::disk_cache_stats(&self.data, None);
                    crate::server_sync::apply_cache_stats(&mut self.server_info, stats);
                    if let Some(setup) = &mut self.setup {
                        setup.facts.server_info = self.server_info.clone();
                        if freed > 0 {
                            setup.said = Some(format!(
                                "Removed server and cleared {} of cached files.",
                                crate::saves::format_bytes(freed)
                            ));
                        }
                    }
                    let _ = self.settings.write(&self.data);
                }
                #[cfg(target_family = "wasm")]
                {
                    self.settings_dirty = true;
                }
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_remove_saved", "id": id }).to_string(),
                );
                return;
            }
            Effect::ServerCreateProfile => {
                if let Some(setup) = &mut self.setup {
                    setup.open_profile_edit(None);
                }
                return;
            }
            Effect::ServerCreateProfileWith(req) => {
                #[cfg(not(target_family = "wasm"))]
                self.create_server_profile(req.clone());
                let mut val = serde_json::to_value(&req).unwrap_or_else(|_| serde_json::json!({}));
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("action".into(), serde_json::json!("server_create_profile"));
                }
                self.pending_actions.push(val.to_string());
                return;
            }
            Effect::ServerUpdateProfile { id, req } => {
                #[cfg(not(target_family = "wasm"))]
                self.update_server_profile(id.clone(), req.clone());
                let mut val = serde_json::to_value(&req).unwrap_or_else(|_| serde_json::json!({}));
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("action".into(), serde_json::json!("server_patch_profile"));
                    obj.insert("id".into(), serde_json::json!(id));
                }
                self.pending_actions.push(val.to_string());
                return;
            }
            Effect::ServerRevokeProfileKeys(id) => {
                #[cfg(not(target_family = "wasm"))]
                self.revoke_server_profile_keys(id.clone());
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_revoke_profile_keys", "id": id })
                        .to_string(),
                );
                return;
            }
            Effect::ServerRegenerateProfileKey(id) => {
                #[cfg(not(target_family = "wasm"))]
                self.regenerate_server_profile_key(id.clone());
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_regenerate_profile_key", "id": id })
                        .to_string(),
                );
                return;
            }
            Effect::ServerDeleteProfile(id) => {
                #[cfg(not(target_family = "wasm"))]
                {
                    let id = id.clone();
                    self.ask_server("Profile deleted", move |c| c.delete_profile(&id));
                }
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_delete_profile", "id": id }).to_string(),
                );
                return;
            }
            Effect::ServerCopy(text) => {
                #[cfg(not(target_family = "wasm"))]
                let _ = forge_app::shell::write_clipboard(&text);
                self.pending_actions.push(
                    serde_json::json!({
                        "action": "server_copy",
                        "text": text,
                        "message": "Copied pairing key",
                    })
                    .to_string(),
                );
                if let Some(setup) = &mut self.setup {
                    setup.said = Some("Copied pairing string.".into());
                }
                return;
            }
            Effect::ServerDismissKey => {
                self.server_info.last_created_key = None;
                self.server_info.last_created_qr = None;
                self.server_info.last_created_browser_url = None;
                self.server_info.last_created_key_name = None;
                self.server_info.last_created_key_profile = None;
                if let Some(setup) = &mut self.setup {
                    setup.qr_open = false;
                    setup.facts.server_info = self.server_info.clone();
                }
                self.pending_actions.push(r#"{"action":"server_dismiss_key"}"#.into());
                return;
            }
            Effect::ServerRefreshSignIn => {
                #[cfg(not(target_family = "wasm"))]
                self.refresh_signin();
                self.pending_actions.push(r#"{"action":"server_refresh_signin"}"#.into());
                return;
            }
            Effect::LiveRooms => {
                if !self.home.allows_multiplayer() {
                    let msg = "Multiplayer rooms are disabled for this account".to_owned();
                    if let Some(setup) = &mut self.setup {
                        setup.said = Some(msg);
                    } else {
                        self.home.say(msg);
                    }
                    return;
                }
                self.setup = None;
                self.home.rooms.show();
                self.home.mark_changed();
                return;
            }
            Effect::ServerEditSignIn(key) => {
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_edit_signin", "key": key }).to_string(),
                );
                #[cfg(not(target_family = "wasm"))]
                if let Some(setup) = &mut self.setup {
                    setup.said = Some("This is written on the server's page, in a browser".into());
                }
                return;
            }
            Effect::ServerToggleSignIn(key) => {
                let next = self
                    .server_info
                    .signin
                    .as_ref()
                    .and_then(|s| s.settings.iter().find(|r| r.key == key))
                    .is_some_and(|r| !r.bool_val);
                let val = serde_json::Value::Bool(next);
                #[cfg(not(target_family = "wasm"))]
                self.save_signin(key.clone(), val.clone());
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_save_signin", "key": key, "value": val })
                        .to_string(),
                );
                return;
            }
            Effect::ServerSaveSignIn { key, value } => {
                #[cfg(not(target_family = "wasm"))]
                self.save_signin(key.clone(), value.clone());
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_save_signin", "key": key, "value": value })
                        .to_string(),
                );
                return;
            }
            Effect::ServerTestSignIn(mode) => {
                #[cfg(not(target_family = "wasm"))]
                self.test_signin(mode.clone());
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_test_signin", "mode": mode }).to_string(),
                );
                return;
            }
            Effect::ServerPatchProfile { id, action } => {
                #[cfg(not(target_family = "wasm"))]
                let mut patch = crate::server_client::ProfilePatch::default();
                let (done, payload) = match action.as_str() {
                    "approve" => {
                        #[cfg(not(target_family = "wasm"))]
                        {
                            patch.approve = true;
                        }
                        ("Login approved", serde_json::json!({ "approve": true }))
                    }
                    "unbind" => {
                        #[cfg(not(target_family = "wasm"))]
                        {
                            patch.unbind = true;
                        }
                        ("Account binding cleared", serde_json::json!({ "unbind": true }))
                    }
                    "disable" => {
                        let currently = self
                            .server_info
                            .signin
                            .as_ref()
                            .and_then(|s| s.logins.iter().find(|l| l.profile_id == id))
                            .is_some_and(|l| l.disabled);
                        let next = !currently;
                        #[cfg(not(target_family = "wasm"))]
                        {
                            patch.disabled = Some(next);
                        }
                        let msg = if next { "Login disabled" } else { "Login enabled" };
                        (msg, serde_json::json!({ "disabled": next }))
                    }
                    "admin" => {
                        let currently = self
                            .server_info
                            .profiles
                            .iter()
                            .find(|p| p.id == id)
                            .is_some_and(|p| p.is_admin);
                        let next = !currently;
                        #[cfg(not(target_family = "wasm"))]
                        {
                            patch.is_admin = Some(next);
                        }
                        let msg = if next { "Granted admin" } else { "Removed admin" };
                        (msg, serde_json::json!({ "is_admin": next }))
                    }
                    _ => return,
                };
                #[cfg(not(target_family = "wasm"))]
                self.patch_profile_login(id.clone(), patch, done);
                #[cfg(target_family = "wasm")]
                let _ = done;
                self.pending_actions.push(
                    serde_json::json!({ "action": "server_patch_profile", "id": id, "patch": payload })
                        .to_string(),
                );
                return;
            }
        }
        self.keep();
    }

    fn after_home(&mut self, flow: Flow) -> Flow {
        if let Some((text, message)) = self.home.pending_clipboard.take() {
            self.pending_actions.push(
                serde_json::json!({
                    "action": "server_copy",
                    "text": text,
                    "message": message,
                })
                .to_string(),
            );
        }
        if self.home.wants_fullscreen {
            self.home.wants_fullscreen = false;
            self.settings.fullscreen = !self.settings.fullscreen;
            self.home.is_fullscreen = self.settings.fullscreen;
            self.fullscreen = Some(self.settings.fullscreen);
            self.keep();
        }
        if self.home.wants_rescan {
            self.home.wants_rescan = false;
            if self.server_mode {
                self.apply(Effect::ServerRescan);
            } else {
                self.start_local_rescan();
            }
        }
        if std::mem::take(&mut self.home.wants_pair) {
            self.open_settings(Some(Category::Server));
            self.apply(Effect::ServerPairServer);
        }
        if std::mem::take(&mut self.home.wants_source) {
            self.open_settings(Some(Category::Server));
        }
        #[cfg(not(target_family = "wasm"))]
        if std::mem::take(&mut self.home.wants_retry) {
            self.home.source.iter_mut().for_each(|source| {
                source.why = None;
                source.started = Some(Instant::now());
            });
            self.sync_server();
        }
        if self.home.wants_add_rom_folder {
            self.open_add_rom_root();
        } else if self.home.wants_settings {
            let cat = self.home.wants_meta_settings.then_some(Category::Metadata);
            self.open_settings(cat);
        }
        if self.home.layout() != self.settings.view {
            self.settings.view = self.home.layout();
            self.keep();
        }
        if self.home.search_limit_to_tab != self.settings.search_limit_to_tab {
            self.settings.search_limit_to_tab = self.home.search_limit_to_tab;
            self.keep();
        }
        if self.home.sort_mode != self.settings.sort_mode {
            self.settings.sort_mode = self.home.sort_mode;
            self.keep();
        }
        if self.home.take_favorites_changed() {
            self.settings.favorites = self.home.favorites().to_vec();
            self.keep();
        }
        if let Some(toggle) = self.home.wants_kids_toggle.take() {
            if self.server_mode {
                #[cfg(not(target_family = "wasm"))]
                self.sync_kids_toggle(toggle.clone());
                self.pending_actions.push(
                    serde_json::json!({
                        "action": if toggle.add { "server_kids_add_game" } else { "server_kids_remove_game" },
                        "key": toggle.key,
                        "game_id": toggle.game_id,
                        "system": toggle.system,
                        "title": toggle.title,
                    })
                    .to_string(),
                );
            } else {
                self.settings.kids_games = self.home.kids_games().to_vec();
                self.keep();
            }
        }
        if self.home.take_pinned_versions_changed() {
            self.settings.pinned_versions = self.home.pinned_versions.clone();
            self.keep();
        }
        flow
    }
}

impl View for Front {
    fn shown(&mut self, waker: Waker) {
        self.updater.set_waker(waker.clone());
        #[cfg(not(target_family = "wasm"))]
        {
            self.docs_worker.set_waker(waker.clone());
            self.waker = waker.clone();
            crate::server_download::clean(&self.data);
            if !self.shows_server() {
                self.sync_server();
            }
        }
        self.trigger_core_sync();
        self.home.shown(waker);
    }

    fn changed(&self) -> bool {
        self.changed || (self.setup.is_none() && self.home.changed())
    }

    fn set_gpu_accelerated(&mut self, on: bool) {
        self.home.set_gpu_accelerated(on);
    }

    fn draw_gpu(&mut self, frame: &mut forge_app::ui_gpu::UiFrame) -> bool {
        self.changed = false;
        let theme = self.home.active_theme();
        match &self.setup {
            Some(setup) => {
                let mut canvas = Canvas::recording(frame);
                self.view.draw(&mut canvas, &mut self.text, &theme, setup, &self.settings);
                true
            }
            None => self.home.draw_gpu(frame),
        }
    }

    fn draw(&mut self, rgba: &mut [u8], size: (u32, u32)) {
        self.changed = false;
        let theme = self.home.active_theme();
        match &self.setup {
            Some(setup) => {
                let mut canvas = Canvas::new(rgba, size);
                self.view.draw(&mut canvas, &mut self.text, &theme, setup, &self.settings);
            }
            None => self.home.draw(rgba, size),
        }
    }

    fn press(&mut self, button: Button) -> Flow {
        let in_home_library =
            self.setup.is_none() && !self.home.has_modal() && self.home.search.keys.is_none();
        let Some(button) = self.settings.nav.translate_button(button, in_home_library) else {
            return Flow::Stay;
        };
        let Some(setup) = &mut self.setup else {
            let flow = self.home.press(button);
            return self.after_home(flow);
        };
        self.view.stop_flings();
        let was_sidebar = setup.sidebar_focus;
        let prev_cat = setup.category;
        let effect = setup.press(button, &mut self.settings);
        if setup.category != prev_cat {
            self.view.anim.trigger(self.home.gpu_accelerated);
        }
        if was_sidebar && !setup.sidebar_focus && setup.category == Category::Controllers {
            setup.controller_editor.mode = match self.last_input {
                InputSource::Gamepad => ControlUiMode::Gamepad,
                InputSource::MouseKeyboard => ControlUiMode::Gui,
            };
        }
        self.view.follow();
        self.apply(effect);
        Flow::Stay
    }

    fn point(&mut self, at: (f64, f64), how: Point) -> Flow {
        let Some(setup) = &mut self.setup else {
            let flow = self.home.point(at, how);
            return self.after_home(flow);
        };
        self.view.stop_flings();
        if self.view.handle_slider_drag(DragPhase::Start, at, setup) {
            self.view.handle_slider_drag(DragPhase::End, at, setup);
            self.changed = true;
            return Flow::Stay;
        }
        let Some(hit) = self.view.hit((at.0 as f32, at.1 as f32)) else { return Flow::Stay };
        let settings = &mut self.settings;
        let effect = match hit {
            Hit::Category(cat) => {
                let entering_server = cat == Category::Server && setup.category != Category::Server;
                let entering_cores = cat == Category::Cores && setup.category != Category::Cores;
                if setup.category != cat {
                    self.view.anim.trigger(self.home.gpu_accelerated);
                }
                setup.set_category(cat, settings);
                if cat == Category::Controllers {
                    setup.sidebar_focus = false;
                    setup.controller_editor.mode = ControlUiMode::Gui;
                }
                self.was_on_server = cat == Category::Server;
                self.was_on_cores = cat == Category::Cores;
                if entering_server {
                    Effect::ServerRefreshCache
                } else if entering_cores && !self.android {
                    Effect::RefreshCores { manual: false }
                } else {
                    Effect::None
                }
            }
            Hit::Row(row, part) => setup.point(row, part, settings),
            Hit::Back => setup.back_button(settings),
            Hit::Use => setup.browser_button(false, settings),
            Hit::Places => setup.browser_button(true, settings),
            Hit::Answer(yes) => {
                self.view.clear_state_thumbs();
                self.view.clear_core_summaries();
                setup.answer(yes, settings)
            }
            Hit::Outside => {
                if setup.server_pair.is_some() {
                    setup.server_pair = None;
                    Effect::None
                } else if setup.create_key.is_some() {
                    setup.create_key = None;
                    Effect::None
                } else if setup.profile_edit.is_some() {
                    setup.profile_edit = None;
                    Effect::None
                } else {
                    setup.answer(false, settings)
                }
            }
            Hit::Panel => Effect::None,
            Hit::IgdbField(f) => {
                setup.igdb_focus = Some(f);
                Effect::None
            }
            Hit::IgdbPaste(f) => {
                if let Some(clip) = forge_app::shell::read_clipboard() {
                    setup.paste_igdb(f, &clip);
                } else {
                    setup.said = Some("Clipboard is empty or unavailable".into());
                }
                Effect::None
            }
            Hit::IgdbReveal => {
                setup.show_secret = !setup.show_secret;
                Effect::None
            }
            Hit::IgdbTest => setup.trigger_igdb_test(),
            Hit::SgdbReveal => {
                setup.sgdb_show_key = !setup.sgdb_show_key;
                Effect::None
            }
            Hit::SgdbTest => setup.trigger_sgdb_test(),
            Hit::SgdbToggle(which) => {
                match which {
                    0 => settings.sgdb_heroes = !settings.sgdb_heroes,
                    1 => settings.sgdb_logos = !settings.sgdb_logos,
                    _ => settings.sgdb_grids = !settings.sgdb_grids,
                }
                Effect::SgdbOptions
            }
            Hit::IgdbKey(ch) => {
                if ch == '\r' {
                    setup.igdb_focus = None;
                } else {
                    let mut buf = [0u8; 4];
                    setup.text(ch.encode_utf8(&mut buf));
                }
                Effect::None
            }
            Hit::Ctrl(ch) => setup.apply_ctrl_hit(ch, how == Point::RightClick, settings),
            Hit::MobileCtrlTab(tab) => {
                if tab == MobileCtrlTab::Gamepad && setup.live_pads.is_empty() {
                    setup.said = Some("No gamepad detected (connect via Bluetooth or USB)".into());
                } else {
                    setup.mobile_ctrl_tab = tab;
                    setup.mobile_ctrl_tab_pinned = true;
                    setup.said = None;
                }
                Effect::None
            }
            Hit::TouchSystem(sys_idx) => {
                if setup.category != Category::CoreSettings {
                    setup.set_touch_system(sys_idx);
                }
                Effect::None
            }
            Hit::TouchMode(mode) => {
                setup.touch_layout.enabled = true;
                setup.set_touch_mode(mode);
                Effect::None
            }
            Hit::TouchPad(what) => {
                setup.next_touch_pad(what);
                Effect::None
            }
            Hit::TouchEnabled => {
                setup.touch_layout.enabled = !setup.touch_layout.enabled;
                setup.save_touch_layout();
                setup.said = Some(if setup.touch_layout.enabled {
                    format!("Touch controls enabled for {}", SYSTEMS[setup.touch_system].label)
                } else {
                    format!("Touch controls disabled for {}", SYSTEMS[setup.touch_system].label)
                });
                Effect::None
            }
            Hit::TouchOrient(orient) => {
                setup.touch_orient = orient;
                setup.touch_selected = None;
                Effect::None
            }
            Hit::TouchScale(delta) => {
                setup.step_touch_selected_scale(f32::from(delta) * 0.10);
                Effect::None
            }
            Hit::TouchOpacity(delta) => {
                setup.step_touch_opacity(f32::from(delta) * 0.05);
                Effect::None
            }
            Hit::TouchReset => {
                if setup.category == Category::CoreSettings {
                    setup.reset_profile_touch_layout();
                } else {
                    setup.reset_touch_orientation();
                }
                Effect::None
            }
            Hit::TouchFullscreen(on) => {
                setup.touch_fullscreen = on;
                setup.said = None;
                Effect::None
            }
            Hit::MobileGamepadScope(scope) => {
                setup.controller_editor.set_scope(scope);
                Effect::None
            }
            Hit::MobileGamepadPort(tab) => {
                setup.controller_tab = tab;
                Effect::None
            }
            Hit::MobileGamepadBind(idx) => {
                setup.controller_editor.focused = idx;
                setup.controller_editor.start_bind(idx);
                Effect::None
            }
            Hit::MobileGamepadCancelCapture => {
                setup.controller_editor.cancel_capture(Some("Binding cancelled"));
                Effect::None
            }
            Hit::MobileGamepadWizard => {
                setup.controller_editor.start_wizard();
                Effect::None
            }
            Hit::MobileGamepadResetAll => {
                setup.controller_editor.reset_console_defaults();
                Effect::None
            }
            Hit::PickStyle(style) => {
                settings.theme.style = style;
                // Jump to each shell's signature view so switching styles showcases its layout at once.
                settings.view = match style {
                    crate::theme::UiStyle::Deck | crate::theme::UiStyle::Folio => {
                        crate::home::Layout::Showcase
                    }
                    crate::theme::UiStyle::Kart => crate::home::Layout::Tiles,
                    crate::theme::UiStyle::Forge01 => crate::home::Layout::List,
                };
                self.home.set_layout(settings.view);
                Effect::Scheme
            }
            Hit::ToggleAmbientHero => {
                settings.theme.ambient_hero = !settings.theme.ambient_hero;
                Effect::Scheme
            }
            Hit::PickLayout(layout) => {
                settings.view = layout;
                Effect::View
            }
            Hit::PickThemeMode(mode) => {
                settings.theme.mode = Some(mode);
                if mode == ThemeMode::Custom {
                    setup.custom_theme_open = true;
                    setup.sync_custom_hsv(&settings.theme.custom);
                } else {
                    setup.custom_theme_open = false;
                }
                Effect::Scheme
            }
            Hit::PickEmulatorTheme(idx) => {
                if let Some(pal) = EMULATOR_THEMES.get(idx) {
                    let was_selected = settings.theme.emulator.as_deref() == Some(pal.id);
                    if settings.theme.mode == Some(ThemeMode::Custom) {
                        let base = if self.display.dark_mode == Some(false) {
                            ThemeMode::Light
                        } else {
                            ThemeMode::Dark
                        };
                        settings.theme.mode = Some(base);
                        settings.theme.emulator = Some(pal.id.to_owned());
                    } else if was_selected {
                        settings.theme.emulator = None;
                    } else {
                        settings.theme.emulator = Some(pal.id.to_owned());
                    }
                    Effect::Scheme
                } else {
                    Effect::None
                }
            }
            Hit::ClearEmulatorTheme => {
                settings.theme.emulator = None;
                if settings.theme.mode == Some(ThemeMode::Custom) {
                    let base = if self.display.dark_mode == Some(false) {
                        ThemeMode::Light
                    } else {
                        ThemeMode::Dark
                    };
                    settings.theme.mode = Some(base);
                }
                Effect::Scheme
            }
            Hit::PickLanguage(choice) => {
                settings.language = choice.map(|l| l.code().to_owned());
                setup.appearance_lang_idx = match choice {
                    None => 0,
                    Some(loc) => 1 + (loc as usize),
                };
                Effect::Language
            }
            Hit::ToggleDynamicTheme => {
                settings.theme.dynamic_emulator = !settings.theme.dynamic_emulator;
                Effect::Scheme
            }
            Hit::ToggleFullscreen => {
                settings.fullscreen = !settings.fullscreen;
                Effect::Fullscreen
            }
            Hit::ToggleMobileMode => {
                settings.mobile_mode = !settings.mobile_mode;
                Effect::MobileMode
            }
            Hit::CustomThemeSlot(slot) => {
                setup.custom_theme_slot = slot;
                setup.sync_custom_hsv(&settings.theme.custom);
                Effect::None
            }
            Hit::CustomThemeSeed(dark) => {
                settings.theme.custom = CustomTheme::from_theme(if dark { &DARK } else { &LIGHT });
                setup.sync_custom_hsv(&settings.theme.custom);
                Effect::Scheme
            }
            Hit::CustomThemeClose => {
                setup.custom_theme_open = false;
                Effect::None
            }
            Hit::SwitchCoreChannel(sys_idx) => SYSTEMS
                .get(sys_idx)
                .and_then(|s| s.emulator_id())
                .map_or(Effect::None, |id| Effect::SwitchCoreChannel(id.to_owned())),
            Hit::RefreshCores => Effect::RefreshCores { manual: true },
            Hit::CheckCoreUpdates => Effect::CheckCoreUpdates,
            Hit::CoreSettings(cs) => {
                self.view.clear_core_summaries();
                setup.apply_core_settings_hit(cs)
            }
            Hit::Saves(sh) => {
                let is_delete = matches!(
                    sh,
                    crate::setup::SavesHit::DeleteActiveSave
                        | crate::setup::SavesHit::DeleteBackup(_)
                        | crate::setup::SavesHit::DeleteState(_)
                        | crate::setup::SavesHit::ClearAllStates
                );
                if is_delete && !self.home.permissions.allows_save_delete() {
                    setup.said = Some("Deleting saves is disabled for this profile".into());
                    Effect::None
                } else {
                    self.view.clear_state_thumbs();
                    setup.apply_saves_hit(sh)
                }
            }
            Hit::Docs(dh) => setup.apply_docs_hit(dh, settings.online),
            Hit::FilePendingReport(idx) => Effect::FilePendingReport(idx),
            Hit::OpenUrl(url) => Effect::OpenUrl(url.to_owned()),
            Hit::RestartApp => Effect::RestartApp,
            Hit::RestoreGeneralDefaults => {
                setup.ask_restore_general_defaults();
                Effect::None
            }
            Hit::RestoreGamepadDefaults => {
                setup.ask_restore_gamepad_defaults();
                Effect::None
            }
            Hit::TitleBarDrag => {
                if how == Point::DoubleClick {
                    self.window_cmd = Some(WindowCommand::ToggleMaximize);
                } else if how == Point::Click {
                    self.window_cmd = Some(WindowCommand::DragMove);
                }
                return Flow::Stay;
            }
            Hit::WinMinimize => {
                self.window_cmd = Some(WindowCommand::Minimize);
                return Flow::Stay;
            }
            Hit::WinMaximize => {
                self.window_cmd = Some(WindowCommand::ToggleMaximize);
                return Flow::Stay;
            }
            Hit::WinClose => {
                self.window_cmd = Some(WindowCommand::Close);
                return Flow::Stay;
            }
            Hit::MobileNavSystems => {
                self.setup = None;
                self.home.systems_sheet = true;
                self.home.systems_sheet_scroll = 0.0;
                self.home.anim.on_overlay_open(self.home.gpu_accelerated);
                self.changed = true;
                return Flow::Stay;
            }
            Hit::MobileNavSearch => {
                self.setup = None;
                let _ = self.home.find();
                self.changed = true;
                return Flow::Stay;
            }
            Hit::ServerRescan => Effect::ServerRescan,
            Hit::ServerAddFolder => Effect::ServerAddFolder(String::new()),
            Hit::ServerRemoveFolder(i) => {
                if let Some(path) = self.server_info.folders.get(i).cloned() {
                    Effect::ServerRemoveFolder(path)
                } else {
                    Effect::None
                }
            }
            Hit::ServerCreateKey => {
                setup.open_create_app_key();
                Effect::None
            }
            Hit::CreateKeyField(field) => {
                if let Some(ck) = &mut setup.create_key {
                    ck.field = Some(field);
                    crate::draw::caret_reset();
                }
                Effect::None
            }
            Hit::CreateKeyRole(role) => {
                if let Some(ck) = &mut setup.create_key {
                    ck.set_role(role);
                }
                Effect::None
            }
            Hit::CreateKeyToggle(idx) => {
                if let Some(ck) = &mut setup.create_key {
                    ck.toggle(idx);
                }
                Effect::None
            }
            Hit::CreateKeySubmit => setup.submit_create_key(),
            Hit::CreateKeyCancel => {
                setup.create_key = None;
                Effect::None
            }
            Hit::ProfileEditField(field) => {
                if let Some(pe) = &mut setup.profile_edit {
                    pe.field = Some(field);
                    crate::draw::caret_reset();
                }
                Effect::None
            }
            Hit::ProfileEditRole(role) => {
                if let Some(pe) = &mut setup.profile_edit {
                    pe.set_role(role);
                }
                Effect::None
            }
            Hit::ProfileEditToggle(idx) => {
                if let Some(pe) = &mut setup.profile_edit {
                    pe.toggle(idx);
                }
                Effect::None
            }
            Hit::ProfileEditRevokeKeys => {
                if let Some((id, name, count)) = setup.profile_edit.as_ref().and_then(|pe| {
                    pe.profile_id().map(|id| (id.to_owned(), pe.name.clone(), pe.key_count))
                }) {
                    setup.ask_revoke_server_profile_keys(id, name, count);
                }
                Effect::None
            }
            Hit::ProfileEditResetDefault => setup.reset_new_user_policy(),
            Hit::ProfileEditSubmit => setup.submit_profile_edit(),
            Hit::ProfileEditCancel => {
                setup.profile_edit = None;
                Effect::None
            }
            Hit::ServerRevokeKey(i) => {
                if let Some(k) = self.server_info.keys.get(i) {
                    Effect::ServerRevokeKey(k.id.clone())
                } else {
                    Effect::None
                }
            }
            Hit::ServerScrapeMissing => Effect::ServerScrapeMissing,
            Hit::ServerOpenMetadata => Effect::ServerOpenMetadata,
            Hit::ServerSignOut => Effect::ServerSignOut,
            Hit::ServerPairServer => Effect::ServerPairServer,
            Hit::ServerPairField(field) => {
                if let Some(prompt) = &mut setup.server_pair
                    && !prompt.busy
                {
                    prompt.field = Some(field);
                    crate::draw::caret_reset();
                }
                Effect::None
            }
            Hit::ServerPairReveal => {
                if let Some(prompt) = &mut setup.server_pair {
                    prompt.reveal_key = !prompt.reveal_key;
                }
                Effect::None
            }
            Hit::ServerPairPaste => {
                if let Some(prompt) = &mut setup.server_pair
                    && !prompt.busy
                {
                    if let Some(clip) = forge_app::shell::read_clipboard() {
                        prompt.apply_paste(&clip);
                    } else {
                        prompt.error = Some("Clipboard is empty or unavailable.".into());
                    }
                }
                Effect::None
            }
            Hit::ServerPairScanQr => Effect::ServerPairScanQr,
            Hit::ServerPairSubmit => setup.submit_server_pair(),
            Hit::ServerPairCancel => {
                setup.server_pair = None;
                Effect::None
            }
            Hit::ServerUseLocal => Effect::ServerSelectSource(None),
            Hit::ServerSelectSaved(i) => {
                if let Some(srv) = self.settings.servers.get(i) {
                    Effect::ServerSelectSource(Some(srv.id.clone()))
                } else {
                    Effect::None
                }
            }
            Hit::ServerRemoveSaved(i) => {
                if let Some(srv) = self.settings.servers.get(i) {
                    Effect::ServerRemoveSaved(srv.id.clone())
                } else {
                    Effect::None
                }
            }
            Hit::ServerCreateProfile => {
                setup.open_profile_edit(None);
                Effect::None
            }
            Hit::ServerRegenerateProfileKey(i) => {
                if let Some(p) = self.server_info.profiles.get(i).cloned()
                    && p.id != "admin"
                {
                    setup.ask_regenerate_server_profile_key(p.id, p.name);
                }
                Effect::None
            }
            Hit::ServerEditProfile(i) => {
                setup.open_profile_edit(Some(i));
                Effect::None
            }
            Hit::ServerDeleteProfile(i) => {
                if let Some(p) = self.server_info.profiles.get(i).cloned() {
                    setup.ask_delete_server_profile(p.id, p.name, p.key_count);
                }
                Effect::None
            }
            Hit::ServerRefreshSignIn => Effect::ServerRefreshSignIn,
            Hit::LiveRooms => Effect::LiveRooms,
            Hit::ServerTestSignIn(mode) => Effect::ServerTestSignIn(mode.to_owned()),
            Hit::ServerEditSignIn(i) => {
                if let Some(s) = self.server_info.signin.as_ref().and_then(|si| si.settings.get(i))
                {
                    Effect::ServerEditSignIn(s.key.clone())
                } else {
                    Effect::None
                }
            }
            Hit::ServerToggleSignIn(i) => {
                if let Some(s) = self.server_info.signin.as_ref().and_then(|si| si.settings.get(i))
                {
                    Effect::ServerToggleSignIn(s.key.clone())
                } else {
                    Effect::None
                }
            }
            Hit::ServerEditNewUserPolicy => {
                setup.open_new_user_policy_edit();
                Effect::None
            }
            Hit::ServerEditLoginProfile(i) => {
                if let Some(pid) = self
                    .server_info
                    .signin
                    .as_ref()
                    .and_then(|si| si.logins.get(i))
                    .map(|l| l.profile_id.clone())
                {
                    setup.open_profile_edit_by_id(&pid);
                }
                Effect::None
            }
            Hit::ServerPatchProfile { index, action } => {
                if let Some(login) =
                    self.server_info.signin.as_ref().and_then(|s| s.logins.get(index))
                {
                    Effect::ServerPatchProfile {
                        id: login.profile_id.clone(),
                        action: action.to_owned(),
                    }
                } else {
                    Effect::None
                }
            }
            Hit::ServerOpenQr => {
                if let Some(setup) = &mut self.setup {
                    setup.qr_open = true;
                }
                Effect::None
            }
            Hit::ServerCloseQr => {
                if let Some(setup) = &mut self.setup {
                    setup.qr_open = false;
                }
                Effect::None
            }
            Hit::ServerQrMode(browser) => {
                if let Some(setup) = &mut self.setup {
                    setup.qr_browser_mode = browser;
                }
                Effect::None
            }
            Hit::ServerCopyQr => {
                self.qr_text().map_or(Effect::None, |(text, _)| Effect::ServerCopy(text))
            }
            Hit::ServerSaveQr => {
                if let Some((text, browser)) = self.qr_text() {
                    let name = self.server_info.last_created_key_name.clone().unwrap_or_default();
                    let action = "server_save_qr";
                    let ask = serde_json::json!({ "action": action, "text": text, "name": name, "browser": browser });
                    self.pending_actions.push(ask.to_string());
                }
                Effect::None
            }
            Hit::ServerDismissKey => Effect::ServerDismissKey,
            Hit::ServerClearCache => Effect::ServerClearCache,
            Hit::Scan(scan_hit) => {
                self.home.handle_scan_hit(scan_hit);
                let scan_now = crate::shells::scan_of(&self.home);
                let home_note = self.home.said.as_ref().map(|(s, _)| s.clone());
                if let Some(setup) = &mut self.setup {
                    setup.facts.scan_banner = scan_now;
                    if let Some(note) = home_note {
                        setup.said = Some(note);
                    }
                }
                Effect::None
            }
        };
        if !matches!(hit, Hit::Row(_, Part::Row)) {
            self.view.follow();
        }
        self.apply(effect);
        self.changed = true;
        if self.wants_quit_for_restart { Flow::Leave } else { Flow::Stay }
    }

    fn scroll(&mut self, by: f64) -> Flow {
        if self.setup.is_none() {
            return self.home.scroll(by);
        }
        self.view.scroll(by as f32);
        self.changed = true;
        Flow::Stay
    }

    fn scroll_x(&mut self, origin: (f64, f64), by: f64) -> Flow {
        if self.setup.is_none() {
            return self.home.scroll_x(origin, by);
        }
        if self.view.scroll_x(origin, by as f32) {
            self.changed = true;
        }
        Flow::Stay
    }

    fn scroll_end(&mut self) {
        if self.setup.is_none() {
            self.home.scroll_end();
        } else if self.view.scroll_end(self.home.gpu_accelerated) {
            self.changed = true;
        }
    }

    fn hover(&mut self, at: Option<(f64, f64)>) -> bool {
        if self.setup.is_none() {
            return self.home.hover(at);
        }
        let (interactive, changed) = self.view.set_hover(at);
        if changed {
            self.changed = true;
        }
        interactive
    }

    fn drag(&mut self, phase: DragPhase, at: (f64, f64)) -> bool {
        let Some(setup) = &mut self.setup else {
            if phase == DragPhase::Start {
                self.home.touch_down();
            }
            return false;
        };
        if phase == DragPhase::Start {
            self.view.touch_down();
        }
        if self.view.handle_slider_drag(phase, at, setup) {
            self.changed = true;
            return true;
        }
        if self.view.handle_touch_drag(phase, at, setup) {
            self.changed = true;
            return true;
        }
        if self.view.handle_custom_theme_drag(phase, at, setup, &mut self.settings) {
            self.home.set_theme_spec(self.settings.theme.clone());
            if phase == DragPhase::End {
                self.keep();
            }
            self.changed = true;
            return true;
        }
        false
    }

    fn display_metrics(&mut self, metrics: DisplayMetrics) {
        if self.display != metrics {
            self.display = metrics;
            self.view.display = metrics;
            self.home.display_metrics(metrics);
            self.changed = true;
        }
    }

    fn set_locale_hint(&mut self, tag: Option<&str>) {
        crate::i18n::set_host_hint(tag);
        crate::i18n::apply(self.settings.language.as_deref());
        self.home.mark_changed();
        self.changed = true;
    }

    fn woken(&mut self) -> Flow {
        let now = Instant::now();
        if self.typing() {
            let vis = crate::draw::caret_visible(now);
            if vis != self.last_caret_visible {
                self.last_caret_visible = vis;
                self.changed = true;
            }
        }
        if let Some(started) = self
            .setup
            .as_ref()
            .and_then(|s| s.server_pair.as_ref())
            .filter(|p| p.busy)
            .and_then(|p| p.started_at)
        {
            let step_ms = if self.home.gpu_accelerated { 50 } else { 140 };
            let tick = started.elapsed().as_millis() as u64 / step_ms;
            if tick != self.last_spinner_tick {
                self.last_spinner_tick = tick;
                self.changed = true;
            }
        }
        if let Some(started) = self.rescan_started {
            let step_ms = if self.home.gpu_accelerated { 50 } else { 140 };
            let tick = started.elapsed().as_millis() as u64 / step_ms;
            if tick != self.last_rescan_tick {
                self.last_rescan_tick = tick;
                self.changed = true;
            }
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(rx) = &self.local_rescan {
            match rx.try_recv() {
                Ok(walk) => {
                    self.local_rescan = None;
                    match self.home.apply_rescan_walk(walk) {
                        Ok(summary) => {
                            self.trigger_core_sync();
                            let has_warnings = !summary.warnings.is_empty();
                            self.finish_rescan(summary.format_message(), has_warnings);
                        }
                        Err(e) => {
                            self.finish_rescan(format!("Rescan failed: {e}"), true);
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.local_rescan = None;
                    self.finish_rescan("Rescan failed: scanner stopped unexpectedly".into(), true);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(exp) = self.rescan_expires
            && now >= exp
        {
            self.rescan_expires = None;
            self.rescan_notice = None;
            self.changed = true;
        }
        if self.setup.is_some() && self.view.tick(now, self.home.gpu_accelerated) {
            self.changed = true;
        }
        let on_server = self.setup.as_ref().is_some_and(|s| s.category == Category::Server);
        if on_server && !self.was_on_server {
            self.apply(Effect::ServerRefreshCache);
        }
        self.was_on_server = on_server;
        let on_cores = self.setup.as_ref().is_some_and(|s| s.category == Category::Cores);
        if on_cores && !self.was_on_cores && !self.android {
            self.apply(Effect::RefreshCores { manual: false });
        }
        self.was_on_cores = on_cores;
        self.home.rooms.still = self.setup.is_some();
        if let Some(setup) = &mut self.setup
            && setup.live_rooms != self.home.rooms.live()
        {
            setup.live_rooms = self.home.rooms.live();
            self.changed = true;
        }
        let flow = self.home.woken();
        let updater_ver = self.updater.version();
        let snap = if updater_ver != self.last_updater_version {
            self.last_updater_version = updater_ver;
            let s = self.updater.snapshot();
            if self.home.core_phase != s.phase {
                self.home.core_phase = s.phase.clone();
                self.changed = true;
            }
            Some(s)
        } else {
            None
        };
        let loaded_gen = crate::cores::loaded_generation();
        if loaded_gen != self.last_loaded_gen {
            self.last_loaded_gen = loaded_gen;
            self.home.refresh_system_icons();
            crate::controllers::invalidate_dynamic_specs();
            self.view.clear_art();
            self.view.clear_core_summaries();
            self.changed = true;
            if self.home.library.waits_for_core() {
                self.rescan_own();
            }
        }
        #[cfg(not(target_family = "wasm"))]
        self.server_woken();
        #[cfg(not(target_family = "wasm"))]
        for reply in self.docs_worker.drain() {
            if let Some(setup) = &mut self.setup {
                setup.docs.apply_reply(reply);
            }
            self.changed = true;
        }
        if let Some(res) = self.home.meta.as_mut().and_then(Meta::take_igdb_test) {
            self.handle_igdb_test(res);
        }
        if let Some(res) = self.home.meta.as_mut().and_then(Meta::take_sgdb_test) {
            self.handle_sgdb_test(res);
        }
        if let Some((ref emu_id, wanted)) = self.switching_channel.clone()
            && let Some(snap) = &snap
            && let Some(cs) = snap.cores.get(emu_id)
            && !cs.updating
            && !matches!(snap.phase, crate::cores::UpdatePhase::Checking)
        {
            self.switching_channel = None;
            let notice = if let Some(err) = &cs.error {
                format!("Could not switch {emu_id} to {}: {err}", wanted.label())
            } else if let Some(inst) = &cs.installed {
                if inst.channel == wanted {
                    format!("Switched {emu_id} to {} ({}) live", inst.channel.label(), inst.tag)
                } else {
                    format!(
                        "{emu_id} has no {} build yet; staying on {} ({})",
                        wanted.label(),
                        inst.channel.label(),
                        inst.tag
                    )
                }
            } else {
                format!("{emu_id} channel set to {}", wanted.label())
            };
            if let Some(setup) = &mut self.setup {
                setup.said = Some(notice);
            } else {
                self.home.say(notice);
            }
            self.changed = true;
        }
        if let Some(setup) = &mut self.setup {
            let regvault_today = self.home.meta.as_ref().map_or(0, Meta::regvault_today);
            let regvault_limit = self.home.meta.as_ref().map_or(1000, Meta::regvault_limit);
            if setup.facts.regvault_today != regvault_today
                || setup.facts.regvault_limit != regvault_limit
            {
                setup.facts.regvault_today = regvault_today;
                setup.facts.regvault_limit = regvault_limit;
                self.changed = true;
            }
            let scan_now = crate::shells::scan_of(&self.home);
            if setup.facts.scan_banner != scan_now {
                setup.facts.scan_banner = scan_now;
                self.changed = true;
            }
            if setup.facts.rescan_notice != self.rescan_notice {
                setup.facts.rescan_notice = self.rescan_notice.clone();
                self.changed = true;
            }
            if let Some(started) = self.rescan_started {
                setup.facts.rescan_phase_secs = started.elapsed().as_secs_f32();
            }
            let id_counts = self.home.library.id_counts();
            if setup.facts.id_counts != id_counts {
                setup.facts.id_counts = id_counts;
                self.changed = true;
            }
            if let Some(snap) = snap {
                if self.checking_cores_feedback {
                    match &snap.phase {
                        crate::cores::UpdatePhase::UpToDate { count } => {
                            self.checking_cores_feedback = false;
                            setup.said = Some(crate::i18n::tf(
                                "settings.cores.all_up_to_date",
                                &[("count", &count.to_string())],
                            ));
                            self.changed = true;
                        }
                        crate::cores::UpdatePhase::NeedsAttention { installed, issues } => {
                            self.checking_cores_feedback = false;
                            setup.said = Some(if *issues == 1 {
                                format!("{installed} installed, 1 core unavailable or failed")
                            } else {
                                format!(
                                    "{installed} installed, {issues} cores unavailable or failed"
                                )
                            });
                            self.changed = true;
                        }
                        crate::cores::UpdatePhase::Offline(why) => {
                            self.checking_cores_feedback = false;
                            setup.said = Some(crate::i18n::tf(
                                "settings.cores.update_check_failed",
                                &[("error", why)],
                            ));
                            self.changed = true;
                        }
                        crate::cores::UpdatePhase::Idle
                        | crate::cores::UpdatePhase::Checking
                        | crate::cores::UpdatePhase::Updating { .. } => {}
                    }
                }
                if setup.facts.core_snapshot != snap {
                    setup.facts.core_snapshot = snap;
                    self.changed = true;
                }
            }
        }
        flow
    }

    fn next(&self) -> Option<Instant> {
        let home = self.home.next();
        let setup_anim =
            self.setup.as_ref().and_then(|_| self.view.next_frame(self.home.gpu_accelerated));
        let caret = self.typing().then(|| crate::draw::next_caret_blink(Instant::now()));
        let auth_spinner =
            self.setup.as_ref().and_then(|s| s.server_pair.as_ref()).filter(|p| p.busy).map(|_| {
                Instant::now()
                    + std::time::Duration::from_millis(if self.home.gpu_accelerated {
                        50
                    } else {
                        140
                    })
            });
        #[cfg(not(target_family = "wasm"))]
        let server = self.server_next();
        #[cfg(target_family = "wasm")]
        let server = None;
        #[cfg(not(target_family = "wasm"))]
        let docs = self
            .docs_worker
            .is_busy()
            .then(|| Instant::now() + std::time::Duration::from_millis(150));
        #[cfg(target_family = "wasm")]
        let docs = None;
        let rescan_tick = if self.rescan_started.is_some() {
            Some(
                Instant::now()
                    + std::time::Duration::from_millis(if self.home.gpu_accelerated {
                        50
                    } else {
                        140
                    }),
            )
        } else {
            self.rescan_expires
        };
        [home, setup_anim, caret, auth_spinner, rescan_tick, server, docs]
            .into_iter()
            .flatten()
            .min()
    }

    fn close(&mut self) -> Flow {
        if self.android
            && let Some(setup) = &mut self.setup
        {
            let effect = setup.back_button(&mut self.settings);
            self.apply(effect);
            return Flow::Stay;
        }
        self.home.close()
    }

    fn light(&self) -> bool {
        View::light(&self.home)
    }

    fn keyboard(&self) -> Option<u32> {
        match &self.setup {
            Some(setup) => setup.keyboard(),
            None => self.home.keyboard(),
        }
    }

    fn typing(&self) -> bool {
        match &self.setup {
            Some(setup) => setup.typing(),
            None => self.home.typing(),
        }
    }

    fn text(&mut self, text: &str) -> Flow {
        crate::draw::caret_reset();
        self.last_caret_visible = true;
        match &mut self.setup {
            Some(setup) => {
                setup.text(text);
                self.view.follow();
                self.changed = true;
                Flow::Stay
            }
            None => self.home.text(text),
        }
    }

    fn find(&mut self) -> Flow {
        if self.setup.is_some() {
            return Flow::Stay;
        }
        self.home.find()
    }

    fn game(&mut self) -> Option<Game> {
        if self.setup.is_some() {
            return None;
        }
        self.home.game()
    }

    fn ended(&mut self, ended: Ended) {
        #[cfg(not(target_family = "wasm"))]
        self.server_game_ended();
        self.home.ended(ended);
        self.home.pending_reports = crate::report::load_pending(&self.data).len();
        self.changed = true;
    }

    fn game_menu(&mut self) -> Option<&mut dyn GameMenu> {
        self.home.game_menu()
    }

    fn game_bar(&mut self) -> Option<&mut dyn forge_app::shell::GameBar> {
        if self.setup.is_some() {
            return None;
        }
        #[cfg(not(target_family = "wasm"))]
        if let Some(chosen) = self.home.take_room_devices() {
            (self.settings.room_mic, self.settings.room_camera) = chosen;
            if let Err(e) = self.settings.write(&self.data) {
                log::warn!(target: "frontend", "the room's devices were not kept: {e}");
            }
        }
        self.home.game_bar()
    }

    fn fullscreen(&mut self) -> Option<bool> {
        self.fullscreen.take()
    }

    fn fullscreen_changed(&mut self, on: bool) {
        self.home.is_fullscreen = on;
        if let Some(setup) = &mut self.setup {
            setup.facts.is_fullscreen = on;
        }
        if self.settings.fullscreen != on {
            self.settings.fullscreen = on;
            self.keep();
        }
        self.changed = true;
    }

    fn custom_decorations(&self) -> bool {
        !self.android && !forge_app::shell::mouse_as_touch()
    }

    fn window_command(&mut self) -> Option<WindowCommand> {
        self.window_cmd.take().or_else(|| self.home.window_cmd.take())
    }

    fn maximized_changed(&mut self, maximized: bool) {
        if self.home.is_maximized != maximized {
            self.home.is_maximized = maximized;
            if let Some(setup) = &mut self.setup {
                setup.facts.is_maximized = maximized;
            }
            self.changed = true;
        }
    }

    #[cfg(target_os = "android")]
    fn scan_code(&mut self) -> Option<String> {
        std::mem::take(&mut self.scan).then(|| {
            "Scan the QR code of a key: on the server, Settings, Server, Create Key".into()
        })
    }

    #[cfg(target_os = "android")]
    fn scanned_code(&mut self, text: Option<String>) {
        if let Some(text) = text {
            self.pair(&text);
        }
        self.changed = true;
    }

    fn pick_folder(&mut self) -> bool {
        self.picking = self.pick.take();
        self.picking.is_some()
    }

    fn picked_folder(&mut self, folder: Option<PickedFolder>) {
        let (Some(target), Some(folder)) = (self.picking.take(), folder) else { return };
        #[cfg(target_os = "ios")]
        let place = Place::Path(std::path::PathBuf::from(&folder.tree));
        #[cfg(not(target_os = "ios"))]
        let place = Place::Tree(folder.tree.clone());
        match target {
            PickTarget::RomRoot => {
                log::info!(target: "app", "picked {} ({}) as ROMs root", folder.name, folder.tree);
                if let Some(setup) = &mut self.setup {
                    let effect = setup.add_rom_root(place, &mut self.settings);
                    self.apply(effect);
                } else {
                    let added = self.settings.add_rom_root(place);
                    if added {
                        self.apply(Effect::Folders);
                        self.home.say(format!("Added ROM folder: {}", folder.name));
                    } else {
                        self.home.say("That ROM folder is already added");
                        self.changed = true;
                    }
                }
            }
            PickTarget::System(system) => {
                log::info!(
                    target: "app",
                    "picked {} ({}) for {}",
                    folder.name,
                    folder.tree,
                    SYSTEMS[system].folder
                );
                let Some(setup) = &mut self.setup else { return };
                let effect = setup.add(system, place, &mut self.settings);
                self.apply(effect);
            }
        }
    }

    fn wants_pads(&self) -> bool {
        self.setup.as_ref().is_some_and(|s| {
            self.android
                || self.display.touch
                || s.category == Category::Controllers
                || s.capturing_input()
        })
    }

    fn pads(&mut self, pads: &[PadSnapshot]) {
        if let Some(setup) = &mut self.setup {
            if pads_meaningfully_changed(&setup.live_pads, pads) {
                setup.live_pads = pads.to_vec();
                if pads.is_empty() {
                    setup.mobile_ctrl_tab_pinned = false;
                } else if !setup.mobile_ctrl_tab_pinned
                    && !setup.touch_fullscreen
                    && setup.mobile_ctrl_tab != MobileCtrlTab::Gamepad
                {
                    setup.mobile_ctrl_tab = MobileCtrlTab::Gamepad;
                }
                self.changed = true;
            }
            if setup.tick_pad_capture(Instant::now()) {
                self.changed = true;
            }
        }
    }

    fn lock_gamepad_nav(&self) -> bool {
        if self.android || self.display.touch || self.home.mobile_mode {
            return false;
        }
        self.setup.as_ref().is_some_and(|s| {
            s.category == Category::Controllers
                && matches!(s.controller_tab, crate::setup::ControllerTab::Port(_))
                && !s.sidebar_focus
                && s.controller_editor.mode == ControlUiMode::Gui
        })
    }

    fn capturing_input(&self) -> bool {
        self.setup.as_ref().is_some_and(Setup::capturing_input)
    }

    fn captured_key(&mut self, key_name: &str) -> Flow {
        let mut save = false;
        if let Some(setup) = &mut self.setup {
            save = setup.captured_key(key_name, &mut self.settings);
            self.changed = true;
        }
        if save {
            self.keep();
        }
        Flow::Stay
    }

    fn captured_pad(&mut self, pad_name: &str) -> Flow {
        let mut save = false;
        if let Some(setup) = &mut self.setup {
            save = setup.captured_pad(pad_name, &mut self.settings);
            self.changed = true;
        }
        if save {
            self.keep();
        }
        Flow::Stay
    }

    fn input_source(&mut self, source: InputSource) {
        self.last_input = source;
        if source == InputSource::Gamepad
            && let Some(setup) = &mut self.setup
            && setup.category == Category::Controllers
            && !setup.live_pads.is_empty()
            && !setup.touch_fullscreen
        {
            setup.mobile_ctrl_tab = MobileCtrlTab::Gamepad;
            self.changed = true;
        }
    }

    fn inspect(&mut self, size: (u32, u32), out: &mut forge_app::ui_inspect::UiRecorder) {
        let theme = self.home.active_theme();
        match &self.setup {
            Some(setup) => {
                crate::inspect::inspect_setup(
                    &mut self.view,
                    &mut self.text,
                    &theme,
                    setup,
                    &self.settings,
                    size,
                    out,
                );
            }
            None => crate::inspect::inspect_home(&mut self.home, size, out),
        }
    }
}

/// Compares two gamepad snapshot lists while ignoring sub-2% analog stick/trigger noise so
/// resting controllers never trigger 60 fps full Settings / Pause Menu repaints.
pub(crate) fn pads_meaningfully_changed(a: &[PadSnapshot], b: &[PadSnapshot]) -> bool {
    if a.len() != b.len() {
        return true;
    }
    a.iter().zip(b.iter()).any(|(x, y)| {
        x.buttons != y.buttons
            || x.name != y.name
            || x.sticks.iter().zip(y.sticks.iter()).any(|(u, v)| (u - v).abs() > 0.025)
            || x.triggers.iter().zip(y.triggers.iter()).any(|(u, v)| (u - v).abs() > 0.025)
    })
}

fn open_local_folder(path: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        let _ = path;
        Err("file manager not available on this platform".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Library;

    #[test]
    fn the_settings_open_with_a_servers_library_too() {
        let data = tempfile::tempdir().expect("a folder");
        let home = Home::new(Library::from_entries(Vec::new()), Vec::new(), false, None);
        let mut front = Front::new(home, Settings::default(), data.path().into(), true);
        front.server_mode = true;
        front.toggle_settings();
        let setup = front.setup.as_mut().expect("the settings");
        setup.set_category(Category::Saves, &Settings::default());
        assert_eq!(front.take_save_asks(), [SaveAsk::All], "its saves are asked for");
        front.toggle_settings();
        // To add a folder is for the server, and not to choose one here.
        front.home.wants_add_rom_folder = true;
        front.after_home(Flow::Stay);
        assert!(front.setup.is_none());
        assert!(front.pending_actions.iter().any(|ask| ask.contains("server_add_folder")));
    }

    #[test]
    fn a_folder_added_in_the_settings_is_listed_at_once_and_kept() {
        let data = tempfile::tempdir().expect("a folder");
        let root = tempfile::tempdir().expect("a root");
        let nes_dir = root.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        let mut file = b"NES\x1a".to_vec();
        file.resize(16 + 64, 3);
        std::fs::write(nes_dir.join("Some Game (Japan).nes"), &file).expect("a game");
        let settings = Settings::read(data.path());
        let library =
            Library::in_memory(&places::folders(&settings, data.path())).expect("a library");
        let home = Home::new(library, Vec::new(), false, None);
        let mut front = Front::new(home, settings, data.path().to_owned(), false);
        assert!(front.home.library.games.is_empty());
        // Pressing A on empty landing opens the Root ROM folder browser directly
        front.press(Button::South);
        assert!(front.setup.is_some(), "South on empty landing opens Add ROM Folder");
        let setup = front.setup.as_mut().expect("open");
        let effect = setup.add_rom_root(Place::Path(root.path().to_owned()), &mut front.settings);
        front.apply(effect);
        assert_eq!(front.home.library.games.len(), 1, "auto-discovered NES game without restart");
        let kept = Settings::read(data.path());
        assert_eq!(kept.rom_roots, [Place::Path(root.path().to_owned())]);
        front.press(Button::Start);
        assert!(front.setup.is_none(), "Start closes settings");
    }

    #[test]
    fn android_add_rom_folder_uses_system_folder_picker_and_persists_tree() {
        let data = tempfile::tempdir().expect("a folder");
        let settings = Settings::read(data.path());
        let library =
            Library::in_memory(&places::folders(&settings, data.path())).expect("a library");
        let home = Home::new(library, Vec::new(), true, None);
        let mut front = Front::new(home, settings, data.path().to_owned(), true);

        // From empty Welcome screen on Android, Add ROM Folder opens SAF picker directly.
        front.press(Button::South);
        assert!(front.setup.is_none(), "Android Welcome CTA launches SAF picker directly");
        assert!(front.pick_folder(), "Android SAF folder picker requested");
        front.picked_folder(Some(PickedFolder {
            tree: "content://com.android.externalstorage.documents/tree/primary%3ARoms".into(),
            name: "Roms".into(),
        }));
        let kept = Settings::read(data.path());
        assert_eq!(
            kept.rom_roots,
            [Place::Tree(
                "content://com.android.externalstorage.documents/tree/primary%3ARoms".into()
            )]
        );

        // From Settings -> Library -> Add ROM Folder on Android, also requests SAF picker.
        front.open_settings(Some(Category::Library));
        let setup = front.setup.as_mut().expect("settings open");
        let rows = setup.rows(&front.settings);
        let add_row =
            rows.iter().position(|r| r.label == "Add ROM Folder").expect("Add ROM Folder row");
        let effect = setup.point(add_row, Part::Row, &mut front.settings);
        assert_eq!(effect, Effect::PickRomRoot);
        front.apply(effect);
        assert!(front.pick_folder(), "Settings Add ROM Folder triggers Android SAF picker");
    }

    #[test]
    fn successful_igdb_test_sets_igdb_as_default_provider_and_persists() {
        let data = tempfile::tempdir().expect("a folder");
        let settings = Settings::read(data.path());
        assert_eq!(settings.provider, ProviderChoice::RegVault);
        let library =
            Library::in_memory(&places::folders(&settings, data.path())).expect("a library");
        let home = Home::new(library, Vec::new(), false, None);
        let mut front = Front::new(home, settings, data.path().to_owned(), false);
        front.open_settings(Some(Category::Metadata));

        // A failed connection test must not switch the active provider.
        front.handle_igdb_test(Err("Invalid Twitch Client ID or Client Secret".into()));
        assert_eq!(front.settings.provider, ProviderChoice::RegVault);
        assert_eq!(Settings::read(data.path()).provider, ProviderChoice::RegVault);

        // A successful connection test switches the default provider to IGDB and persists it.
        front.handle_igdb_test(Ok("Connected to IGDB (token valid for ~60 days)".into()));
        assert_eq!(front.settings.provider, ProviderChoice::Igdb);
        assert_eq!(Settings::read(data.path()).provider, ProviderChoice::Igdb);
        let setup = front.setup.as_ref().expect("settings open");
        assert!(
            setup
                .igdb_status
                .as_ref()
                .is_some_and(|(ok, msg)| { *ok && msg.contains("set as default provider") }),
            "status should confirm IGDB became the default provider"
        );
    }

    #[test]
    fn os_theme_dynamic_emulator_theme_and_custom_color_wheel_work_together() {
        let data = tempfile::tempdir().expect("a folder");
        let root = tempfile::tempdir().expect("a root");
        let nes_dir = root.path().join("nes");
        std::fs::create_dir_all(&nes_dir).expect("nes dir");
        let mut rom = b"NES\x1a".to_vec();
        rom.resize(16 + 64, 1);
        std::fs::write(nes_dir.join("Demo.nes"), &rom).expect("rom");

        let mut settings = Settings::read(data.path());
        settings.add_rom_root(Place::Path(root.path().to_owned()));
        let library =
            Library::in_memory(&places::folders(&settings, data.path())).expect("library");
        let home = Home::new(library, Vec::new(), false, None);
        let mut front = Front::new(home, settings, data.path().to_owned(), false);

        // 1. OS light/dark detection works automatically before user override.
        front.display_metrics(DisplayMetrics {
            scale: 1.0,
            insets: [0.0; 4],
            touch: false,
            dark_mode: Some(false),
        });
        assert_eq!(front.home.active_theme().name, "light");
        front.display_metrics(DisplayMetrics {
            scale: 1.0,
            insets: [0.0; 4],
            touch: false,
            dark_mode: Some(true),
        });
        assert_eq!(front.home.active_theme().name, "dark");

        // 2. Enabling "Use emulator theme when selected" switches live when selecting NES tab.
        front.settings.theme.dynamic_emulator = true;
        front.apply(Effect::Scheme);
        assert_eq!(front.home.active_theme().name, "dark");
        // Tabs are [All, NES]; R1 moves to NES.
        front.press(Button::R1);
        assert_eq!(front.home.active_theme().name, "nesemu");

        // 3. Selecting Custom opens the color wheel editor and hard-overrides dynamic themes.
        front.open_settings(Some(Category::Appearance));
        let mut pixels = vec![0u8; 1024 * 720 * 4];
        front.draw(&mut pixels, (1024, 720));
        let custom_hit = front
            .view
            .hits
            .iter()
            .find(|(_, h)| *h == Hit::PickThemeMode(ThemeMode::Custom))
            .map(|(r, _)| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5)))
            .expect("Custom mode button rendered");
        front.point(custom_hit, Point::Click);
        assert!(front.setup.as_ref().expect("setup").custom_theme_open);
        assert_eq!(front.home.active_theme().name, "custom");

        // 4. Draw custom theme editor and drag the color wheel to update accent live.
        front.draw(&mut pixels, (1024, 720));
        let before = front.settings.theme.custom.accent;
        // Click near right rim of wheel (pure red hue ~0 deg)
        let setup_view_hits_exist =
            front.view.hits.iter().any(|(_, h)| *h == Hit::CustomThemeClose);
        assert!(setup_view_hits_exist, "Custom theme Done button rendered");
        // Drag near center-right of left panel where wheel is positioned.
        assert!(
            front.drag(DragPhase::Start, (360.0, 220.0))
                || front.drag(DragPhase::Start, (390.0, 240.0))
        );
        front.drag(DragPhase::End, (390.0, 240.0));
        assert_ne!(front.settings.theme.custom.accent, before, "color wheel updated custom color");
        assert_eq!(
            Settings::read(data.path()).theme.custom.accent,
            front.settings.theme.custom.accent
        );
    }

    #[test]
    fn confirm_dialog_over_mobile_controllers_does_not_click_through_to_touch_drag() {
        let data = tempfile::tempdir().expect("data");
        let settings = Settings::read(data.path());
        let library =
            Library::in_memory(&places::folders(&settings, data.path())).expect("library");
        let home = Home::new(library, Vec::new(), true, None);
        let mut front = Front::new(home, settings, data.path().to_owned(), true);
        front.display_metrics(DisplayMetrics {
            scale: 2.0,
            insets: [0.0; 4],
            touch: true,
            dark_mode: Some(true),
        });
        front.open_settings(Some(Category::Controllers));
        front.setup.as_mut().expect("setup").ask_restore_general_defaults();

        let size = (1180, 820);
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
        front.draw(&mut pixels, size);

        let cancel_pt = front
            .view
            .hits
            .iter()
            .rev()
            .find(|(_, h)| *h == Hit::Answer(false))
            .map(|(r, _)| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5)))
            .expect("confirm cancel button rendered");

        assert!(
            !front.drag(DragPhase::Start, cancel_pt),
            "drag must not capture touches while a confirm dialog is open"
        );
        front.point(cancel_pt, Point::Touch);
        assert!(
            front.setup.as_ref().expect("setup").confirm.is_none(),
            "tapping Cancel must dismiss the confirm dialog"
        );
    }

    #[test]
    fn mobile_controllers_defaults_to_gamepad_tab_when_pad_is_connected_and_respects_manual_switch()
    {
        let data = tempfile::tempdir().expect("data");
        let settings = Settings::read(data.path());
        let library =
            Library::in_memory(&places::folders(&settings, data.path())).expect("library");
        let home = Home::new(library, Vec::new(), true, None);
        let mut front = Front::new(home, settings, data.path().to_owned(), true);
        front.display_metrics(DisplayMetrics {
            scale: 2.0,
            insets: [0.0; 4],
            touch: true,
            dark_mode: Some(true),
        });
        front.open_settings(Some(Category::Library));
        assert!(front.wants_pads(), "mobile Settings should observe connected gamepads");

        let pad = PadSnapshot {
            name: "Xbox Wireless Controller".into(),
            buttons: 0,
            sticks: [0.0; 4],
            triggers: [0.0; 2],
        };
        front.pads(std::slice::from_ref(&pad));
        front.setup.as_mut().expect("setup").set_category(Category::Controllers, &front.settings);
        assert_eq!(
            front.setup.as_ref().expect("setup").mobile_ctrl_tab,
            MobileCtrlTab::Gamepad,
            "opening Controllers with a connected gamepad should show the Gamepad view"
        );

        let size = (1180, 820);
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
        front.draw(&mut pixels, size);
        let touch_tab = front
            .view
            .hits
            .iter()
            .rev()
            .find(|(_, h)| *h == Hit::MobileCtrlTab(MobileCtrlTab::Touch))
            .map(|(r, _)| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5)))
            .expect("Touch Controls tab rendered");
        front.point(touch_tab, Point::Touch);
        assert_eq!(front.setup.as_ref().expect("setup").mobile_ctrl_tab, MobileCtrlTab::Touch);

        // Subsequent gamepad snapshot updates must not override the player's explicit tab choice.
        let mut moved = pad.clone();
        moved.buttons = 1;
        front.pads(&[moved]);
        assert_eq!(front.setup.as_ref().expect("setup").mobile_ctrl_tab, MobileCtrlTab::Touch);
    }

    #[test]
    fn mobile_mode_toggle_in_appearance_enters_and_exits_mobile_layout_and_persists() {
        let data = tempfile::tempdir().expect("data");
        let settings = Settings::read(data.path());
        assert!(!settings.mobile_mode);
        let library =
            Library::in_memory(&places::folders(&settings, data.path())).expect("library");
        let home = Home::new(library, Vec::new(), false, None);
        let mut front = Front::new(home, settings, data.path().to_owned(), false);

        front.open_settings(Some(Category::Appearance));
        let size = (1280, 800);
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
        // Immediately visible at the top of Appearance without needing to scroll.
        front.draw(&mut pixels, size);
        let toggle_pt = front
            .view
            .hits
            .iter()
            .rev()
            .find(|(_, h)| *h == Hit::ToggleMobileMode)
            .map(|(r, _)| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5)))
            .expect("Mobile Mode toggle rendered in desktop Appearance");

        // Toggle Mobile Mode ON.
        front.point(toggle_pt, Point::Click);
        assert!(front.settings.mobile_mode);
        assert!(front.home.mobile_mode);
        assert!(Settings::read(data.path()).mobile_mode);

        // Draw in Mobile Mode and verify Mobile Mode toggle is STILL immediately reachable to turn it back OFF.
        front.draw(&mut pixels, size);
        let toggle_off_pt = front
            .view
            .hits
            .iter()
            .rev()
            .find(|(_, h)| *h == Hit::ToggleMobileMode)
            .map(|(r, _)| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5)))
            .expect("Mobile Mode toggle must remain reachable in Mobile Mode");
        front.point(toggle_off_pt, Point::Click);
        assert!(!front.settings.mobile_mode);
        assert!(!front.home.mobile_mode);
        assert!(!Settings::read(data.path()).mobile_mode);
    }

    #[test]
    fn deck_mobile_settings_bottom_nav_and_four_views_work() {
        let data = tempfile::tempdir().expect("data");
        let mut settings = Settings::read(data.path());
        settings.mobile_mode = true;
        settings.theme.style = crate::theme::UiStyle::Deck;
        let library =
            Library::in_memory(&places::folders(&settings, data.path())).expect("library");
        let home = Home::new(library, Vec::new(), false, None);
        let mut front = Front::new(home, settings, data.path().to_owned(), false);

        front.open_settings(Some(Category::Appearance));
        let size = (390, 844);
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
        front.draw(&mut pixels, size);

        // DECK Mobile Appearance shows all 4 DECK views including Hero Banner (Compact).
        for layout in [
            crate::home::Layout::Showcase,
            crate::home::Layout::Compact,
            crate::home::Layout::Tiles,
            crate::home::Layout::List,
        ] {
            assert!(
                front.view.hits.iter().any(|(_, h)| *h == Hit::PickLayout(layout)),
                "DECK mobile Appearance should render layout {layout:?}"
            );
        }

        // Bottom nav Systems button closes Settings and opens the Systems Touch Sheet.
        let sys_pt = front
            .view
            .hits
            .iter()
            .rev()
            .find(|(_, h)| *h == Hit::MobileNavSystems)
            .map(|(r, _)| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5)))
            .expect("bottom nav Systems tab rendered in DECK mobile Settings");
        front.point(sys_pt, Point::Touch);
        assert!(front.setup.is_none());
        assert!(front.home.systems_sheet);

        // Re-open Settings, then bottom nav Search button closes Settings and opens search.
        front.home.systems_sheet = false;
        front.open_settings(Some(Category::Appearance));
        front.draw(&mut pixels, size);
        let search_pt = front
            .view
            .hits
            .iter()
            .rev()
            .find(|(_, h)| *h == Hit::MobileNavSearch)
            .map(|(r, _)| (f64::from(r.x + r.w * 0.5), f64::from(r.y + r.h * 0.5)))
            .expect("bottom nav Search tab rendered in DECK mobile Settings");
        front.point(search_pt, Point::Touch);
        assert!(front.setup.is_none());
        assert!(front.home.search.open);
    }

    #[test]
    fn live_release_channel_switch_never_flags_restart_required() {
        let data = tempfile::tempdir().expect("temp data dir");
        let mut settings = Settings::default();
        assert_eq!(settings.channel_for("nesemu"), crate::cores::Channel::Stable);
        settings.core_channels.insert("nesemu".into(), crate::cores::Channel::Nightly);
        settings.write(data.path()).unwrap();
        let reloaded = Settings::read(data.path());
        assert_eq!(reloaded.channel_for("nesemu"), crate::cores::Channel::Nightly);

        let library = Library::from_entries(Vec::new());
        let home = Home::new(library, Vec::new(), false, None);
        let mut front = Front::new(home, Settings::default(), data.path().to_owned(), false);
        front.open_settings(Some(Category::Cores));
        // Even when core is not loaded, SwitchCoreChannel must never mark restart_required.
        front.apply(Effect::SwitchCoreChannel("nesemu".into()));
        assert!(front.restart_required.is_empty());
        assert!(front.setup.as_ref().unwrap().facts.restart_required.is_empty());
    }

    #[test]
    fn wasm_docs_bridge_queues_same_origin_action_and_applies_results() {
        let data = tempfile::tempdir().expect("temp data dir");
        let library = Library::from_entries(Vec::new());
        let home = Home::new(library, Vec::new(), false, None);
        let mut front = Front::new(home, Settings::default(), data.path().to_owned(), false);
        front.server_mode = true;
        front.open_settings(Some(Category::Docs));

        let req = crate::docs_viewer::DocsRequest {
            repo: "emuserver".into(),
            path: "SUMMARY.md".into(),
            is_summary: true,
            online: false,
            force_refresh: true,
            server: None,
        };
        front.queue_wasm_doc_fetch(&req);
        let actions = front.take_pending_actions();
        assert_eq!(actions.len(), 1);
        let parsed: serde_json::Value = serde_json::from_str(&actions[0]).unwrap();
        assert_eq!(parsed["action"], "docs_fetch");
        assert_eq!(parsed["repo"], "emuserver");
        assert_eq!(parsed["path"], "SUMMARY.md");
        assert_eq!(parsed["is_summary"], true);
        assert_eq!(parsed["refresh"], true);

        front.apply_doc_fetch_result(
            "emuserver",
            "SUMMARY.md",
            true,
            Ok("# Guide\n- [Install](install.md)\n"),
            "hit",
        );
        let setup = front.setup.as_ref().unwrap();
        assert!(matches!(
            setup.docs.tocs.get("emuserver"),
            Some(crate::docs_viewer::LoadState::Ready(items, crate::docs_viewer::DocSource::Cached))
            if items.len() == 2
        ));

        front.apply_doc_fetch_result(
            "emuserver",
            "install.md",
            false,
            Ok("# Install\n\nRun docker compose up."),
            "miss",
        );
        let setup = front.setup.as_ref().unwrap();
        assert!(matches!(
            setup.docs.docs.get("emuserver/install.md"),
            Some(crate::docs_viewer::LoadState::Ready(blocks, crate::docs_viewer::DocSource::Server))
            if blocks.len() == 2
        ));

        // Invalid path is rejected locally without queuing an action.
        let bad = crate::docs_viewer::DocsRequest {
            repo: "emuserver".into(),
            path: "../etc/passwd.md".into(),
            is_summary: false,
            online: true,
            force_refresh: false,
            server: None,
        };
        front.queue_wasm_doc_fetch(&bad);
        assert!(front.take_pending_actions().is_empty());
        assert!(matches!(
            front.setup.as_ref().unwrap().docs.docs.get("emuserver/../etc/passwd.md"),
            Some(crate::docs_viewer::LoadState::Error(_))
        ));
    }

    #[test]
    fn cores_page_has_refresh_and_check_buttons_with_gamepad_nav_and_feedback() {
        let data = tempfile::tempdir().expect("temp data dir");
        let library = Library::from_entries(Vec::new());
        let home = Home::new(library, Vec::new(), false, None);
        let mut front = Front::new(home, Settings::default(), data.path().to_owned(), false);
        front.open_settings(Some(Category::Cores));
        front.setup.as_mut().unwrap().sidebar_focus = false;

        let size = (1280, 720);
        let mut pixels = vec![0u8; (size.0 * size.1 * 4) as usize];
        front.draw(&mut pixels, size);
        assert!(
            front.view.hits.iter().any(|(_, h)| *h == Hit::RefreshCores),
            "Cores page must expose Refresh button"
        );
        assert!(
            front.view.hits.iter().any(|(_, h)| *h == Hit::CheckCoreUpdates),
            "Cores page must expose Check for Updates button"
        );

        // Col 0 = Refresh; pressing South gives disk refresh feedback.
        assert_eq!(front.setup.as_ref().unwrap().cores_selected, 0);
        assert_eq!(front.setup.as_ref().unwrap().cores_banner_col, 0);
        front.press(Button::South);
        let refresh_said = front.setup.as_ref().unwrap().said.clone().unwrap_or_default();
        assert!(
            refresh_said.contains("Refreshed"),
            "Refresh button must report feedback, got: {refresh_said:?}"
        );

        // Right moves to col 1 = Check for Updates; pressing South gives check feedback.
        front.press(Button::Right);
        assert_eq!(front.setup.as_ref().unwrap().cores_banner_col, 1);
        front.press(Button::South);
        let check_said = front.setup.as_ref().unwrap().said.clone().unwrap_or_default();
        assert!(
            check_said.contains("Checking"),
            "Check for Updates must report feedback, got: {check_said:?}"
        );

        // Left returns to col 0, and Left again returns to sidebar.
        front.press(Button::Left);
        assert_eq!(front.setup.as_ref().unwrap().cores_banner_col, 0);
        assert!(!front.setup.as_ref().unwrap().sidebar_focus);
        front.press(Button::Left);
        assert!(front.setup.as_ref().unwrap().sidebar_focus);

        // Server feedback helper surfaces both refresh and check outcomes cleanly.
        front.apply_server_cores_status("refresh", true, true, true, 5, 1, 0, 1, &[], None);
        let srv_ref = front.setup.as_ref().unwrap().said.clone().unwrap_or_default();
        assert!(
            srv_ref.contains("5") && srv_ref.contains("1 added") && srv_ref.contains("1 removed")
        );
        front.apply_server_cores_status("check", true, true, false, 5, 0, 0, 0, &[], None);
        assert!(
            front.setup.as_ref().unwrap().said.as_deref().unwrap_or_default().contains("disabled")
        );
    }
}
